// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// "Manual Port Forward"'s check that the port is open (BrawlOnline/Online/PortCheck), against a
// stand-in for the matchmaking server on this machine.

#include <atomic>
#include <string>
#include <thread>

#include <enet/enet.h>
#include <gtest/gtest.h>

#include "BrawlOnline/Online/PortCheck.h"
#include "Common/Timer.h"

using namespace Online;
using PortCheck::Result;

namespace
{
constexpr enet_uint32 LOOPBACK = 0x0100007f;  // 127.0.0.1, network order

ENetSocket Bound(u16* port)
{
  const ENetSocket s = enet_socket_create(ENET_SOCKET_TYPE_DATAGRAM);
  ENetAddress a{};
  a.host = LOOPBACK;
  a.port = *port;
  if (enet_socket_bind(s, &a) != 0)
  {
    enet_socket_destroy(s);
    return ENET_SOCKET_NULL;
  }
  enet_socket_get_address(s, &a);
  *port = a.port;
  return s;
}

// server/crates/mm/src/port_check.rs's part. `answers`, `probes`: what gets through;
// `ignored`: how many requests are lost first.
struct Server
{
  bool answers = true;
  bool probes = true;
  int ignored = 0;
  bool wrong_token = false;
  u16 port = 0;
  ENetSocket s = Bound(&port);
  std::atomic<bool> run{true};
  std::thread thread;

  void Start()
  {
    enet_socket_set_option(s, ENET_SOCKOPT_NONBLOCK, 1);
    thread = std::thread([this] {
      while (run)
      {
        char data[256];
        ENetBuffer buf{};
        buf.data = data;
        buf.dataLength = sizeof(data);
        ENetAddress from{};
        const int n = enet_socket_receive(s, &from, &buf, 1);
        if (n <= 0)
        {
          std::this_thread::sleep_for(std::chrono::milliseconds(1));
          continue;
        }
        const std::string got(data, n);
        if (n != 128 || got.substr(0, 5) != std::string("BOPC\x01", 5) || ignored-- > 0)
          continue;
        ENetAddress to = from;
        to.port = static_cast<u16>(static_cast<u8>(got[5]) << 8 | static_cast<u8>(got[6]));
        const std::string token = got.substr(8, static_cast<u8>(got[7]));
        if (probes)
          Send(to, "BOPC\x82" + (wrong_token ? std::string(token.size(), 'x') : token));
        if (answers)
          Send(from, "BOPC\x81" + token.substr(0, 16));
      }
    });
  }
  void Send(const ENetAddress& to, std::string text)
  {
    ENetBuffer buf{};
    buf.data = text.data();
    buf.dataLength = text.size();
    enet_socket_send(s, &to, &buf, 1);
  }
  ~Server()
  {
    run = false;
    if (thread.joinable())
      thread.join();
    enet_socket_destroy(s);
  }
};

class PortCheckTest : public testing::Test
{
protected:
  void SetUp() override
  {
    ASSERT_EQ(enet_initialize(), 0);
    const ENetSocket s = Bound(&m_port);
    ASSERT_NE(s, ENET_SOCKET_NULL);
    enet_socket_destroy(s);
  }
  void TearDown() override { enet_deinitialize(); }

  Result Check(const Server& server)
  {
    ENetAddress a{};
    a.host = LOOPBACK;
    a.port = server.port;
    return PortCheck::Check(m_port, a, [] { return false; });
  }

  u16 m_port = 0;
};
}  // namespace

TEST_F(PortCheckTest, OpenWhenTheServersPacketArrives)
{
  Server server;
  server.Start();
  EXPECT_EQ(Check(server), Result::Open);
  // The port is free again, for the search.
  const ENetSocket s = Bound(&m_port);
  EXPECT_NE(s, ENET_SOCKET_NULL);
  enet_socket_destroy(s);
}

TEST_F(PortCheckTest, OpenWhenTheFirstRequestsAreLost)
{
  Server server;
  server.ignored = 2;
  server.Start();
  EXPECT_EQ(Check(server), Result::Open);
}

TEST_F(PortCheckTest, ClosedWhenOnlyTheAnswerArrives)
{
  Server server;
  server.probes = false;
  server.Start();
  const u64 start = Common::Timer::NowMs();
  EXPECT_EQ(Check(server), Result::Closed);
  EXPECT_LT(Common::Timer::NowMs() - start, 1500u);
}

TEST_F(PortCheckTest, AnotherTokenIsNoProof)
{
  Server server;
  server.wrong_token = true;
  server.Start();
  EXPECT_EQ(Check(server), Result::Closed);
}

TEST_F(PortCheckTest, UnknownWithoutTheServer)
{
  // As a server from before the check, which says nothing to it.
  Server server;
  server.probes = server.answers = false;
  server.Start();
  EXPECT_EQ(Check(server), Result::Unknown);
}

TEST_F(PortCheckTest, InUse)
{
  Server server;
  server.Start();
  const ENetSocket other = enet_socket_create(ENET_SOCKET_TYPE_DATAGRAM);
  ENetAddress any{};
  any.host = ENET_HOST_ANY;
  any.port = m_port;
  ASSERT_EQ(enet_socket_bind(other, &any), 0);
  EXPECT_EQ(Check(server), Result::InUse);
  enet_socket_destroy(other);
}

TEST_F(PortCheckTest, CancelledEndsAtOnce)
{
  Server server;
  server.probes = server.answers = false;
  server.Start();
  ENetAddress a{};
  a.host = LOOPBACK;
  a.port = server.port;
  const u64 start = Common::Timer::NowMs();
  EXPECT_EQ(PortCheck::Check(m_port, a, [] { return true; }), Result::Unknown);
  EXPECT_LT(Common::Timer::NowMs() - start, 500u);
}
