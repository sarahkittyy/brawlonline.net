// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/ChosenAdapter.h"

#include <chrono>
#include <condition_variable>
#include <mutex>
#include <string>
#include <thread>

#include "BrawlOnline/Config/OnlineSettings.h"
#include "BrawlOnline/Online/ServerAddress.h"
#include "Common/ENet.h"
#include "Common/Logging/Log.h"
#include "Common/Thread.h"
#include "Common/Timer.h"
#include "Common/UPnP.h"

namespace Online::ChosenAdapter
{
namespace
{
// An adapter the server did not answer through is asked again this long after, in the background.
constexpr u64 ASK_AGAIN_MS = 60 * 1000;

struct State
{
  std::mutex mutex;  // guards everything below
  std::condition_variable changed;
  // What the answer is about.
  Adapter adapter;
  enet_uint32 server = 0;
  std::optional<bool> reaches;
  u64 asked_ms = 0;
  bool asking = false;
  std::string said;  // the last line logged, not repeated for every search
};

// Never destroyed: a background check may still run when the process exits.
State& GetState()
{
  static State* const state = new State;
  return *state;
}

void Say(const std::string& line)
{
  State& s = GetState();
  std::lock_guard lk(s.mutex);
  if (s.said == line)
    return;
  s.said = line;
  NOTICE_LOG_FMT(NETPLAY, "Network for online games: {}", line);
}

// This machine's address toward `server` as the system routes it (nothing is sent).
std::string SystemAddressToward(const ENetAddress& server)
{
  const ENetSocket s = enet_socket_create(ENET_SOCKET_TYPE_DATAGRAM);
  if (s == ENET_SOCKET_NULL)
    return {};
  ENetAddress local{};
  const bool ok = enet_socket_connect(s, &server) == 0 && enet_socket_get_address(s, &local) == 0;
  enet_socket_destroy(s);
  return ok ? Common::ENet::HostText(local) : std::string();
}

void Finish(const Adapter& adapter, enet_uint32 server, std::optional<bool> reaches)
{
  State& s = GetState();
  std::lock_guard lk(s.mutex);
  s.asking = false;
  if (s.adapter == adapter && s.server == server)
  {
    s.reaches = reaches;
    s.asked_ms = Common::Timer::NowMs();
  }
  s.changed.notify_all();
}

// The answer for this adapter and server, asked for if it is not known.
bool KnownToReach(const Adapter& adapter, const ENetAddress& server,
                  const std::function<bool()>& cancelled)
{
  State& s = GetState();
  std::unique_lock lk(s.mutex);
  if (s.adapter != adapter || s.server != server.host)
  {
    s.adapter = adapter;
    s.server = server.host;
    s.reaches.reset();
  }
  while (!s.reaches && s.asking)
  {
    if (cancelled && cancelled())
      return false;
    s.changed.wait_for(lk, std::chrono::milliseconds(50));
  }
  if (s.adapter != adapter || s.server != server.host)
    return false;  // another call's settings meanwhile
  if (s.reaches)
  {
    if (!*s.reaches && !s.asking && Common::Timer::NowMs() - s.asked_ms >= ASK_AGAIN_MS)
    {
      s.asking = true;
      std::thread([adapter, server] {
        Common::SetCurrentThreadName("Chosen adapter");
        Finish(adapter, server.host, Reaches(adapter, server));
      }).detach();
    }
    return *s.reaches;
  }
  s.asking = true;
  lk.unlock();
  const bool reaches = Reaches(adapter, server, cancelled);
  // Cancelled: nothing is known.
  const bool known = reaches || !cancelled || !cancelled();
  Finish(adapter, server.host, known ? std::optional(reaches) : std::nullopt);
  return reaches;
}

std::optional<Adapter> Choose(const std::function<bool()>& cancelled)
{
  const std::string address = Config::GetChosenAdapterAddress();
  if (address.empty())
    return std::nullopt;
  ENetAddress server{};
  if (!ServerAddress::Resolve(Config::GetMatchmakingHost(), &server))
    return std::nullopt;  // the search says that the server can't be reached
  server.port = static_cast<enet_uint16>(Config::GetMatchmakingPort());
  // A server on this machine (the tests): no adapter is in the way.
  if (reinterpret_cast<const u8*>(&server.host)[0] == 127)
    return std::nullopt;
  if (SystemAddressToward(server) == address)
  {
    Say(fmt::format("{} is the adapter toward the internet already", address));
    return std::nullopt;
  }
  const std::optional<Adapter> adapter = Common::NetworkAdapter::Find(address);
  if (!adapter)
  {
    Say(fmt::format("{} is not connected: online play goes out as this PC routes it", address));
    return std::nullopt;
  }
  if (!KnownToReach(*adapter, server, cancelled))
  {
    if (!cancelled || !cancelled())
    {
      Say(fmt::format("{} ({}) does not lead to the server: online play goes out as this PC routes "
                      "it, and to friends who chose the same network over that network",
                      address, adapter->name));
    }
    return std::nullopt;
  }
  Say(fmt::format("online play goes out of {} ({}), not of the adapter this PC sends other traffic "
                  "from",
                  address, adapter->name));
  return adapter;
}
}  // namespace

bool Reaches(const Adapter& adapter, const ENetAddress& server,
             const std::function<bool()>& cancelled)
{
  const Common::ENet::ENetHostPtr host{enet_host_create(nullptr, 1, 1, 0, 0)};
  if (!host || !Common::NetworkAdapter::SendFrom(host->socket, adapter))
    return false;
  ENetPeer* const peer = enet_host_connect(host.get(), &server, 1, 0);
  if (!peer)
    return false;
  const u64 start = Common::Timer::NowMs();
  while (Common::Timer::NowMs() - start < CHECK_MS && !(cancelled && cancelled()))
  {
    ENetEvent event;
    // Below 0: the system has no route from this adapter right now.
    if (enet_host_service(host.get(), &event, 50) < 0)
      std::this_thread::sleep_for(std::chrono::milliseconds(50));
    else if (event.type == ENET_EVENT_TYPE_CONNECT)
    {
      enet_peer_disconnect_now(peer, 0);
      return true;
    }
    else if (event.type == ENET_EVENT_TYPE_DISCONNECT)
      return false;
  }
  return false;
}

std::optional<Adapter> Current(const std::function<bool()>& cancelled)
{
  const std::optional<Adapter> adapter = Choose(cancelled);
#ifdef USE_UPNP
  if (!cancelled || !cancelled())
    Common::UPnP::SetAdapter(adapter);
#endif
  return adapter;
}

void Forget()
{
  State& s = GetState();
  std::lock_guard lk(s.mutex);
  s.reaches.reset();
}

void Use(ENetSocket socket, const std::optional<Adapter>& adapter, bool ipv6)
{
  if (adapter && !Common::NetworkAdapter::SendFrom(socket, *adapter, ipv6))
  {
    WARN_LOG_FMT(NETPLAY, "Network for online games: the system refused to send from {} ({}){}",
                 adapter->address, adapter->name, ipv6 ? " over IPv6" : "");
  }
}
}  // namespace Online::ChosenAdapter
