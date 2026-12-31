// Copyright 2017 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#ifdef USE_UPNP

#include "Common/UPnP.h"

#include "Common/Logging/Log.h"
#include "Common/NatPmp.h"

#include <algorithm>
#include <array>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <miniupnpc.h>
#include <miniwget.h>
#include <mutex>
#include <optional>
#include <string>
#include <thread>
#include <upnpcommands.h>
#include <upnperrors.h>

static UPNPUrls s_urls;
static IGDdatas s_data;
static std::array<char, 20> s_our_ip;
static u16 s_mapped = 0;
static std::thread s_thread;

// called from ---UPnP--- thread
// discovers the IGD
static bool InitUPnP()
{
  static bool s_inited = false;
  static bool s_error = false;

  // Don't init if already inited
  if (s_inited)
    return true;

  // Don't init if it failed before
  if (s_error)
    return false;

  s_urls = {};
  s_data = {};

  // Find all UPnP devices
  int upnperror = 0;
  std::unique_ptr<UPNPDev, decltype(&freeUPNPDevlist)> devlist(nullptr, freeUPNPDevlist);
#if MINIUPNPC_API_VERSION >= 14
  devlist.reset(upnpDiscover(2000, nullptr, nullptr, 0, 0, 2, &upnperror));
#else
  devlist.reset(upnpDiscover(2000, nullptr, nullptr, 0, 0, &upnperror));
#endif
  if (!devlist)
  {
    if (upnperror == UPNPDISCOVER_SUCCESS)
    {
      WARN_LOG_FMT(NETPLAY, "No UPnP devices could be found.");
    }
    else
    {
      WARN_LOG_FMT(NETPLAY, "An error occurred trying to discover UPnP devices: {}",
                   strupnperror(upnperror));
    }

    s_error = true;

    return false;
  }

  // Look for the IGD
  bool found_valid_igd = false;
  for (UPNPDev* dev = devlist.get(); dev; dev = dev->pNext)
  {
    if (!std::strstr(dev->st, "InternetGatewayDevice"))
      continue;

    int desc_xml_size = 0;
    std::unique_ptr<char, decltype(&std::free)> desc_xml(nullptr, std::free);
    int statusCode = 200;
#if MINIUPNPC_API_VERSION >= 16
    desc_xml.reset(
        static_cast<char*>(miniwget_getaddr(dev->descURL, &desc_xml_size, s_our_ip.data(),
                                            static_cast<int>(s_our_ip.size()), 0, &statusCode)));
#else
    desc_xml.reset(static_cast<char*>(miniwget_getaddr(
        dev->descURL, &desc_xml_size, s_our_ip.data(), static_cast<int>(s_our_ip.size()), 0)));
#endif
    if (desc_xml && statusCode == 200)
    {
      parserootdesc(desc_xml.get(), desc_xml_size, &s_data);
      GetUPNPUrls(&s_urls, &s_data, dev->descURL, 0);

      found_valid_igd = true;
      NOTICE_LOG_FMT(NETPLAY, "Got info from IGD at {}.", dev->descURL);
      break;
    }
    else
    {
      WARN_LOG_FMT(NETPLAY, "Error getting info from IGD at {}.", dev->descURL);
    }
  }

  if (!found_valid_igd)
    WARN_LOG_FMT(NETPLAY, "Could not find a valid IGD in the discovered UPnP devices.");

  s_inited = true;

  return true;
}

// called from ---UPnP--- thread
// Attempt to stop portforwarding.
// --
// NOTE: It is important that this happens! A few very crappy routers
// apparently do not delete UPnP mappings on their own, so if you leave them
// hanging, the NVRAM will fill with portmappings, and eventually all UPnP
// requests will fail silently, with the only recourse being a factory reset.
// --
static bool UnmapPort(const u16 port)
{
  std::string port_str = std::to_string(port);
  UPNP_DeletePortMapping(s_urls.controlURL, s_data.first.servicetype, port_str.c_str(), "UDP",
                         nullptr);

  return true;
}

// called from ---UPnP--- thread
// Attempt to portforward!
static bool MapPort(const char* addr, const u16 port)
{
  if (s_mapped > 0)
    UnmapPort(s_mapped);

  std::string port_str = std::to_string(port);
  int result = UPNP_AddPortMapping(
      s_urls.controlURL, s_data.first.servicetype, port_str.c_str(), port_str.c_str(), addr,
      (std::string("dolphin-emu UDP on ") + addr).c_str(), "UDP", nullptr, nullptr);

  if (result != 0)
    return false;

  s_mapped = port;

  return true;
}

// UPnP thread: try to map a port
static void MapPortThread(const u16 port)
{
  if (InitUPnP() && MapPort(s_our_ip.data(), port))
  {
    NOTICE_LOG_FMT(NETPLAY, "Successfully mapped port {} to {}.", port, s_our_ip.data());
    return;
  }

  WARN_LOG_FMT(NETPLAY, "Failed to map port {} to {}.", port, s_our_ip.data());
}

// UPnP thread: try to unmap a port
static void UnmapPortThread()
{
  if (s_mapped > 0)
    UnmapPort(s_mapped);
}

void Common::UPnP::TryPortmapping(u16 port)
{
  if (s_thread.joinable())
    s_thread.join();
  s_thread = std::thread(&MapPortThread, port);
}

void Common::UPnP::StopPortmapping()
{
  if (s_thread.joinable())
    s_thread.join();
  s_thread = std::thread(&UnmapPortThread);
  s_thread.join();
}

// Online play's mapping. A router that changes the source port of every new destination
// (endpoint-dependent mapping, "symmetric NAT") breaks the hole punch against players whose
// router only lets in replies from the exact address and port it sent to: the peers send to the
// port the matchmaking server saw, which the router only keeps open for the server. A UPnP
// mapping of the port makes the router forward it, and with it most routers also keep the port
// for what the machine sends from it (miniupnpd adds a MASQUERADE --to-ports rule), so the
// server sees the port the peers can reach. A router that does not answer UPnP (it has only
// NAT-PMP on, or a firewall on this machine drops the routers' UPnP answers, which come back to a
// multicast search) is asked over NAT-PMP instead: miniupnpd adds the same rules for both.
namespace
{
struct OnlineState
{
  std::mutex mutex;  // guards everything below
  std::condition_variable discovered;
  // SetAdapter's, and how often it changed: a search started for another one is ignored.
  std::optional<Common::NetworkAdapter::Adapter> adapter;
  int generation = 0;
  bool started = false;
  bool done = false;
  bool have_igd = false;
  std::string external;  // the router's internet address, as it reported it ("" if none)
  UPNPUrls urls{};
  IGDdatas data{};
  std::string lan_addr;  // this machine's address toward the router
  // NAT-PMP's probe runs beside UPnP's discovery, which takes 8 s when no router answers it
  // (miniupnpc asks for four device types, 2 s each): a search can use NAT-PMP before that.
  u32 natpmp_gateway = 0;       // the router, if it answered NAT-PMP (s_addr, 0 none)
  std::string natpmp_external;  // its internet address over NAT-PMP
  std::array<u16, Common::UPnP::MAP_SLOTS> mapped{};          // by MapUdpPort's slot, 0 none
  std::array<bool, Common::UPnP::MAP_SLOTS> mapped_natpmp{};  // mapped over NAT-PMP, not UPnP
  std::array<std::chrono::steady_clock::time_point, Common::UPnP::MAP_SLOTS> mapped_at{};
  int losses = 0;             // UPnP mappings the router lost, in a row (CountLoss)
  std::string losing_router;  // LosingRouter's
};

// A router that loses the mappings it took. Bug report #1215 (TAU#436; a router at
// :5431/control/WANIPConnection): removing a mapping older than 40 s always failed, though we ask
// for 2 hours, and 7 of the 10 matches that began 61-86 s after the mapping went silent both ways
// 14-24 s in, none of the 16 that began earlier or later. That router keeps the port by itself, so
// it needs no mapping. One loss can be a router that restarted.
constexpr int LOSSES_TO_STOP = 2;
// A mapping still there after this long: the router keeps them (#1215's was gone by 44 s).
constexpr std::chrono::seconds KEPT_AFTER{120};
constexpr std::chrono::seconds UPNP_LEASE{7200};

// NAT-PMP's retries: 250, 500 and 1000 ms.
constexpr int NATPMP_TRIES = 3;
// A lease, as UPnP's (7200 s).
constexpr u32 NATPMP_LIFETIME = 7200;

// Never destroyed: the discovery thread is detached and may still run when the process exits.
OnlineState& GetOnlineState()
{
  static auto* const state = new OnlineState;
  return *state;
}

// strupnperror() is null for codes it does not know.
const char* ErrorText(int code)
{
  const char* text = strupnperror(code);
  return text ? text : "unknown error";
}

bool IsPrivateIPv4(const char* addr)
{
  unsigned a = 0, b = 0;
  if (std::sscanf(addr, "%u.%u", &a, &b) != 2)
    return false;
  return a == 10 || (a == 172 && b >= 16 && b <= 31) || (a == 192 && b == 168) ||
         (a == 100 && b >= 64 && b <= 127);
}

void ProbeNatPmp(std::optional<Common::NetworkAdapter::Adapter> adapter, int generation)
{
  const std::optional<u32> gateway = Common::NatPmp::DefaultGateway(adapter ? adapter->index : 0);
  if (!gateway)
  {
    NOTICE_LOG_FMT(NETPLAY, "NAT-PMP: no default gateway found");
    return;
  }
  const std::string gw = Common::NatPmp::AddressToString(*gateway);
  const Common::NatPmp::Answer a = Common::NatPmp::ExternalAddress(*gateway, NATPMP_TRIES);
  if (!a.answered)
  {
    NOTICE_LOG_FMT(NETPLAY, "NAT-PMP: router at {}: {}", gw, a.error);
    return;
  }
  if (a.result != 0)
  {
    NOTICE_LOG_FMT(NETPLAY, "NAT-PMP: router at {} answers: {} ({})", gw,
                   Common::NatPmp::ResultText(a.result), a.result);
    return;
  }
  const std::string external = Common::NatPmp::AddressToString(a.external_address);
  if (IsPrivateIPv4(external.c_str()))
  {
    WARN_LOG_FMT(NETPLAY,
                 "NAT-PMP: router at {}; its internet address {} is private (another NAT above it)",
                 gw, external);
  }
  else
  {
    NOTICE_LOG_FMT(NETPLAY, "NAT-PMP: router at {}, internet address {}", gw, external);
  }
  OnlineState& state = GetOnlineState();
  std::lock_guard lk(state.mutex);
  if (state.generation != generation)
    return;
  state.natpmp_gateway = *gateway;
  state.natpmp_external = external;
  state.discovered.notify_all();
}

void DiscoverOnlineIGD(std::optional<Common::NetworkAdapter::Adapter> adapter, int generation)
{
  // The search is a multicast: it leaves from one adapter, the system's choice or this one.
  const char* const from = adapter ? adapter->address.c_str() : nullptr;
  int error = 0;
  std::unique_ptr<UPNPDev, decltype(&freeUPNPDevlist)> devlist(nullptr, freeUPNPDevlist);
#if MINIUPNPC_API_VERSION >= 14
  devlist.reset(upnpDiscover(2000, from, nullptr, 0, 0, 2, &error));
#else
  devlist.reset(upnpDiscover(2000, from, nullptr, 0, 0, &error));
#endif

  UPNPUrls urls{};
  IGDdatas data{};
  std::array<char, 64> lan_addr{};
  int result = 0;
  if (devlist)
  {
#if MINIUPNPC_API_VERSION >= 18
    std::array<char, 64> wan_addr{};
    result = UPNP_GetValidIGD(devlist.get(), &urls, &data, lan_addr.data(),
                              static_cast<int>(lan_addr.size()), wan_addr.data(),
                              static_cast<int>(wan_addr.size()));
    // 1 connected, 2 connected with a private internet address, 3 not connected (some routers
    // say so wrongly), 4 not an IGD.
    const bool igd = result >= 1 && result <= 3;
#else
    result = UPNP_GetValidIGD(devlist.get(), &urls, &data, lan_addr.data(),
                              static_cast<int>(lan_addr.size()));
    // 1 connected, 2 not connected (some routers say so wrongly), 3 not an IGD.
    const bool igd = result >= 1 && result <= 2;
#endif
    if (!igd && result != 0)
      FreeUPNPUrls(&urls);
    if (!igd)
      result = 0;
  }

  std::array<char, 64> external{};
  if (result != 0 &&
      UPNP_GetExternalIPAddress(urls.controlURL, data.first.servicetype, external.data()) != 0)
  {
    external[0] = '\0';
  }

  if (result == 0)
  {
    if (!devlist && error != UPNPDISCOVER_SUCCESS)
      NOTICE_LOG_FMT(NETPLAY, "UPnP: discovery failed: {}", ErrorText(error));
    else
      NOTICE_LOG_FMT(NETPLAY, "UPnP: no router with UPnP found");
  }
  else if (IsPrivateIPv4(external.data()))
  {
    // Another NAT above the router (the ISP's, a building's): its mapping does not reach the
    // internet, but costs nothing.
    WARN_LOG_FMT(NETPLAY,
                 "UPnP: router at {} for {}; its internet address {} is private (another NAT "
                 "above it)",
                 urls.controlURL, lan_addr.data(), external.data());
  }
  else
  {
    NOTICE_LOG_FMT(NETPLAY, "UPnP: router at {} for {}, internet address {}", urls.controlURL,
                   lan_addr.data(), external.data());
  }

  OnlineState& state = GetOnlineState();
  std::lock_guard lk(state.mutex);
  if (state.generation != generation)
  {
    if (result != 0)
      FreeUPNPUrls(&urls);
    return;
  }
  state.have_igd = result != 0;
  state.urls = urls;
  state.data = data;
  state.lan_addr = adapter ? adapter->address : std::string(lan_addr.data());
  state.external = result != 0 ? external.data() : "";
  state.done = true;
  state.discovered.notify_all();
}

void StartDiscoveryLocked(OnlineState& state)
{
  if (state.started)
    return;
  state.started = true;
  std::thread(&DiscoverOnlineIGD, state.adapter, state.generation).detach();
  std::thread(&ProbeNatPmp, state.adapter, state.generation).detach();
}

// What the router said to removing a mapping it had taken `age` ago.
void CountLoss(OnlineState& state, int result, std::chrono::steady_clock::duration age)
{
  if (result == UPNPCOMMAND_SUCCESS)
  {
    if (age >= KEPT_AFTER)
      state.losses = 0;
    return;
  }
  // 714 NoSuchEntryInArray, or a number of the router's own, as #1215's gives (strupnperror's
  // "UnknownError"). Other codes (402 Invalid Args, which some routers always give) say nothing
  // about the mapping, nor does no answer (miniupnpc's own errors, below 0).
  const bool gone = result == 714 ||
                    (result > 0 && std::strcmp(ErrorText(result), "UnknownError") == 0);
  if (!gone || age >= UPNP_LEASE)
    return;
  if (++state.losses < LOSSES_TO_STOP || !state.losing_router.empty())
    return;
  state.losing_router = state.urls.controlURL;
  WARN_LOG_FMT(NETPLAY,
               "UPnP: the router lost {} mappings in a row: no more are made on it (a connection "
               "can break when it drops one)",
               state.losses);
}

void UnmapLocked(OnlineState& state, int slot)
{
  u16& mapped = state.mapped[slot];
  if (mapped == 0)
    return;
  if (state.mapped_natpmp[slot])
  {
    const Common::NatPmp::Answer a = Common::NatPmp::MapUdp(state.natpmp_gateway, mapped, 0, 0, 1);
    if (a.answered && a.result == 0)
      INFO_LOG_FMT(NETPLAY, "NAT-PMP: removed the mapping of UDP port {}", mapped);
    else
      WARN_LOG_FMT(NETPLAY, "NAT-PMP: removing the mapping of UDP port {} failed: {}", mapped,
                   a.answered ? Common::NatPmp::ResultText(a.result) : a.error);
    mapped = 0;
    state.mapped_natpmp[slot] = false;
    return;
  }
  const std::string port = std::to_string(mapped);
  const int r = UPNP_DeletePortMapping(state.urls.controlURL, state.data.first.servicetype,
                                       port.c_str(), "UDP", nullptr);
  if (r == UPNPCOMMAND_SUCCESS)
    INFO_LOG_FMT(NETPLAY, "UPnP: removed the mapping of UDP port {}", mapped);
  else
    WARN_LOG_FMT(NETPLAY, "UPnP: removing the mapping of UDP port {} failed: {} ({})", mapped,
                 ErrorText(r), r);
  CountLoss(state, r, std::chrono::steady_clock::now() - state.mapped_at[slot]);
  mapped = 0;
}

// Under the state's lock, with the router's UPnP found.
bool MapUpnpLocked(OnlineState& state, u16 port, int slot)
{
  const std::string port_str = std::to_string(port);
  const std::string desc = "Brawl Online UDP " + port_str;
  // A lease, so that a mapping left behind by a crash goes away. Some routers only take
  // permanent ones (0).
  int r = UPNP_AddPortMapping(state.urls.controlURL, state.data.first.servicetype, port_str.c_str(),
                              port_str.c_str(), state.lan_addr.c_str(), desc.c_str(), "UDP",
                              nullptr, "7200");
  if (r == 725)
  {
    r = UPNP_AddPortMapping(state.urls.controlURL, state.data.first.servicetype, port_str.c_str(),
                            port_str.c_str(), state.lan_addr.c_str(), desc.c_str(), "UDP", nullptr,
                            "0");
  }
  if (r != UPNPCOMMAND_SUCCESS)
  {
    WARN_LOG_FMT(NETPLAY, "UPnP: the router refused to map UDP port {} to {}: {} ({})", port,
                 state.lan_addr, ErrorText(r), r);
    return false;
  }
  state.mapped[slot] = port;
  state.mapped_at[slot] = std::chrono::steady_clock::now();
  NOTICE_LOG_FMT(NETPLAY, "UPnP: mapped UDP port {} to {}", port, state.lan_addr);
  return true;
}
}  // namespace

void Common::UPnP::StartDiscovery()
{
  OnlineState& state = GetOnlineState();
  std::lock_guard lk(state.mutex);
  StartDiscoveryLocked(state);
}

void Common::UPnP::SetAdapter(const std::optional<NetworkAdapter::Adapter>& adapter)
{
  OnlineState& state = GetOnlineState();
  std::lock_guard lk(state.mutex);
  if (state.adapter == adapter)
    return;
  for (int slot = 0; slot < MAP_SLOTS; ++slot)
    UnmapLocked(state, slot);
  if (state.have_igd)
    FreeUPNPUrls(&state.urls);
  state.have_igd = false;
  state.urls = {};
  state.data = {};
  state.lan_addr.clear();
  state.external.clear();
  state.natpmp_gateway = 0;
  state.natpmp_external.clear();
  state.done = false;
  state.adapter = adapter;
  ++state.generation;
  if (state.started)
  {
    state.started = false;
    StartDiscoveryLocked(state);
  }
}

bool Common::UPnP::MapUdpPort(u16 port, std::chrono::milliseconds wait, int slot)
{
  slot = std::clamp(slot, 0, MAP_SLOTS - 1);
  OnlineState& state = GetOnlineState();
  std::unique_lock lk(state.mutex);
  StartDiscoveryLocked(state);
  if (!state.discovered.wait_for(lk, wait, [&] { return state.done || state.natpmp_gateway != 0; }))
  {
    NOTICE_LOG_FMT(NETPLAY, "UPnP: still looking for the router; UDP port {} is not mapped", port);
    return false;
  }
  if (!state.have_igd && state.natpmp_gateway == 0)
    return false;

  UnmapLocked(state, slot);
  // Nor over NAT-PMP, which reaches the same router's mappings.
  if (state.have_igd && !state.losing_router.empty() &&
      state.losing_router == state.urls.controlURL)
  {
    NOTICE_LOG_FMT(NETPLAY, "UPnP: UDP port {} is not mapped: this router loses its mappings",
                   port);
    return false;
  }
  if (state.have_igd && MapUpnpLocked(state, port, slot))
    return true;
  if (state.natpmp_gateway == 0)
    return false;

  const Common::NatPmp::Answer a =
      Common::NatPmp::MapUdp(state.natpmp_gateway, port, port, NATPMP_LIFETIME, NATPMP_TRIES);
  if (!a.answered || a.result != 0 || a.external_port == 0)
  {
    WARN_LOG_FMT(NETPLAY, "NAT-PMP: the router did not map UDP port {}: {}", port,
                 a.answered ? Common::NatPmp::ResultText(a.result) : a.error);
    return false;
  }
  state.mapped[slot] = port;
  state.mapped_natpmp[slot] = true;
  if (a.external_port == port)
  {
    NOTICE_LOG_FMT(NETPLAY, "NAT-PMP: mapped UDP port {} ({} s)", port, a.lifetime);
  }
  else
  {
    NOTICE_LOG_FMT(NETPLAY, "NAT-PMP: mapped UDP port {} to the router's port {} ({} s)", port,
                   a.external_port, a.lifetime);
  }
  return true;
}

std::string Common::UPnP::ExternalAddress()
{
  OnlineState& state = GetOnlineState();
  std::lock_guard lk(state.mutex);
  return state.have_igd ? state.external : state.natpmp_external;
}

bool Common::UPnP::RouterHasNoIPv4Address()
{
  OnlineState& state = GetOnlineState();
  std::lock_guard lk(state.mutex);
  return state.done && state.have_igd && state.external.empty();
}

std::string Common::UPnP::LosingRouter()
{
  OnlineState& state = GetOnlineState();
  std::lock_guard lk(state.mutex);
  return state.losing_router;
}

void Common::UPnP::SetLosingRouter(const std::string& control_url)
{
  OnlineState& state = GetOnlineState();
  std::lock_guard lk(state.mutex);
  if (state.losing_router == control_url)
    return;
  state.losing_router = control_url;
  state.losses = 0;
}

void Common::UPnP::UnmapUdpPort(u16 only_port)
{
  OnlineState& state = GetOnlineState();
  std::lock_guard lk(state.mutex);
  for (int slot = 0; slot < MAP_SLOTS; ++slot)
  {
    if (only_port == 0 || state.mapped[slot] == only_port)
      UnmapLocked(state, slot);
  }
}

#endif
