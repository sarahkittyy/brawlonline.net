// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/PortCheck.h"

#include <array>
#include <chrono>
#include <string>
#include <string_view>
#include <thread>

#include "BrawlOnline/Config/OnlineSettings.h"
#include "BrawlOnline/Online/Ipv6.h"
#include "BrawlOnline/Online/ServerAddress.h"
#include "Common/Logging/Log.h"
#include "Common/Timer.h"
#include "VideoCommon/OnScreenDisplay.h"

namespace Online::PortCheck
{
namespace
{
constexpr std::string_view MAGIC = "BOPC";
constexpr char VERSION = 1;
constexpr char ANSWER_KIND = static_cast<char>(0x81);
constexpr char PROBE_KIND = static_cast<char>(0x82);
constexpr size_t REQUEST_LEN = 128;
constexpr size_t ANSWER_TOKEN = 16;
constexpr int PORT_MIN = 1024;

// When the server is asked, after the start: again in case a datagram is lost.
constexpr std::array<u64, 4> ASK_AT_MS{0, 250, 500, 1000};
// No answer from the server by then: unknown.
constexpr u64 ANSWER_WAIT_MS = 2000;
// The probe leaves with the answer: not here this long after the first answer (two more asks
// later), it is not coming.
constexpr u64 PROBE_WAIT_MS = 900;
// The session a match just ended may still hold the port for a moment.
constexpr u64 IN_USE_WAIT_MS = 500;

struct Socket
{
  ENetSocket s = enet_socket_create(ENET_SOCKET_TYPE_DATAGRAM);
  Socket()
  {
    if (s != ENET_SOCKET_NULL)
      enet_socket_set_option(s, ENET_SOCKOPT_NONBLOCK, 1);
  }
  ~Socket()
  {
    if (s != ENET_SOCKET_NULL)
      enet_socket_destroy(s);
  }
  Socket(const Socket&) = delete;
  Socket& operator=(const Socket&) = delete;

  bool Bind(u16 port)
  {
    ENetAddress any{};
    any.host = ENET_HOST_ANY;
    any.port = port;
    return s != ENET_SOCKET_NULL && enet_socket_bind(s, &any) == 0;
  }

  // Whether `want` is among the datagrams waiting.
  bool Got(std::string_view want)
  {
    std::array<char, 256> data;
    for (int i = 0; i < 64; ++i)
    {
      ENetBuffer buf{};
      buf.data = data.data();
      buf.dataLength = data.size();
      ENetAddress from{};
      const int n = enet_socket_receive(s, &from, &buf, 1);
      if (n <= 0)
        return false;
      if (std::string_view(data.data(), static_cast<size_t>(n)) == want)
        return true;
    }
    return false;
  }
};

std::string Tagged(char kind, std::string_view token)
{
  std::string out(MAGIC);
  out += kind;
  out += token;
  return out;
}
}  // namespace

std::optional<u16> ManualPort()
{
  if (!Config::Get(Config::ONLINE_FORCE_NETPLAY_PORT))
    return std::nullopt;
  const int port = Config::Get(Config::ONLINE_NETPLAY_PORT);
  if (port < PORT_MIN || port > 65535)
    return std::nullopt;
  return static_cast<u16>(port);
}

Result Check(u16 port, const ENetAddress& server, const std::function<bool()>& cancelled,
             const std::optional<ChosenAdapter::Adapter>& adapter)
{
  const auto sleep = [] { std::this_thread::sleep_for(std::chrono::milliseconds(5)); };
  const u64 bind_start = Common::Timer::NowMs();
  Socket forwarded;
  while (!forwarded.Bind(port))
  {
    if (cancelled())
      return Result::Unknown;
    if (Common::Timer::NowMs() - bind_start >= IN_USE_WAIT_MS)
      return Result::InUse;
    sleep();
  }
  Socket asks;
  if (!asks.Bind(0))
    return Result::Unknown;
  ChosenAdapter::Use(asks.s, adapter);

  const std::string token = Ipv6::NewToken();
  std::string request(MAGIC);
  request += VERSION;
  request += static_cast<char>(port >> 8);
  request += static_cast<char>(port & 0xff);
  request += static_cast<char>(token.size());
  request += token;
  request.resize(REQUEST_LEN, '\0');
  const std::string probe = Tagged(PROBE_KIND, token);
  const std::string answer = Tagged(ANSWER_KIND, std::string_view(token).substr(0, ANSWER_TOKEN));

  const u64 start = Common::Timer::NowMs();
  size_t asked = 0;
  std::optional<u64> answered;
  while (!cancelled())
  {
    const u64 now = Common::Timer::NowMs() - start;
    if (asked < ASK_AT_MS.size() && now >= ASK_AT_MS[asked])
    {
      ++asked;
      ENetBuffer buf{};
      buf.data = request.data();
      buf.dataLength = request.size();
      enet_socket_send(asks.s, &server, &buf, 1);
    }
    if (forwarded.Got(probe))
      return Result::Open;
    if (!answered && asks.Got(answer))
      answered = now;
    if (answered ? now >= *answered + PROBE_WAIT_MS : now >= ANSWER_WAIT_MS)
      return answered ? Result::Closed : Result::Unknown;
    sleep();
  }
  return Result::Unknown;
}

std::optional<u16> OpenManualPort(const std::function<bool()>& cancelled)
{
  const std::optional<u16> port = ManualPort();
  if (!port)
    return std::nullopt;
  ENetAddress server{};
  if (!ServerAddress::Resolve(Config::GetMatchmakingHost(), &server))
    return std::nullopt;  // the search says that the server can't be reached
  server.port = static_cast<enet_uint16>(Config::GetMatchmakingPort());
  switch (Check(*port, server, cancelled, ChosenAdapter::Current(cancelled)))
  {
  case Result::Open:
    INFO_LOG_FMT(NETPLAY, "Manual port {}: open from the outside, used", *port);
    return port;
  case Result::Closed:
    WARN_LOG_FMT(NETPLAY,
                 "Manual port {}: the server's packet did not reach it (the router does not "
                 "forward it to this PC, or a firewall drops it); going on without it",
                 *port);
    break;
  case Result::InUse:
    WARN_LOG_FMT(NETPLAY, "Manual port {}: set but in use by another program; going on without it",
                 *port);
    OSD::AddMessage("Manual port set but in use", OSD::Duration::NORMAL, OSD::Color::YELLOW);
    break;
  case Result::Unknown:
    INFO_LOG_FMT(NETPLAY, "Manual port {}: not checked (no answer from the server); going on "
                          "without it",
                 *port);
    break;
  }
  return std::nullopt;
}
}  // namespace Online::PortCheck
