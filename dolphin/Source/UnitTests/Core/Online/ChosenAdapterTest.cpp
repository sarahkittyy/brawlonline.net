// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The adapter chosen in the launcher (BrawlOnline/Online/ChosenAdapter, Common/NetworkAdapter),
// with this machine's own adapters and an ENet server on it.

#include <atomic>
#include <chrono>
#include <string>
#include <thread>

#include <enet/enet.h>
#include <gtest/gtest.h>

#include "BrawlOnline/Config/OnlineSettings.h"
#include "BrawlOnline/Online/ChosenAdapter.h"
#include "Common/Config/Config.h"
#include "Common/NetworkAdapter.h"
#include "Common/Timer.h"

using namespace Online;
using Common::NetworkAdapter::Adapter;

namespace
{
constexpr enet_uint32 LOOPBACK = 0x0100007f;  // 127.0.0.1, network order

// The matchmaking server's part: it takes the connect.
struct Server
{
  ENetHost* host = nullptr;
  ENetAddress address{};
  std::atomic<bool> run{true};
  std::thread thread;

  Server()
  {
    address.host = LOOPBACK;
    host = enet_host_create(&address, 4, 1, 0, 0);
    enet_socket_get_address(host->socket, &address);
    thread = std::thread([this] {
      ENetEvent event;
      while (run)
        enet_host_service(host, &event, 10);
    });
  }
  ~Server()
  {
    run = false;
    thread.join();
    enet_host_destroy(host);
  }
};

class ChosenAdapterTest : public testing::Test
{
protected:
  void SetUp() override
  {
    ASSERT_EQ(enet_initialize(), 0);
    Config::Init();
  }
  void TearDown() override
  {
    Config::Shutdown();
    enet_deinitialize();
  }
  static void Choose(const std::string& lan_ip, bool on = true)
  {
    Config::SetCurrent(Config::ONLINE_FORCE_LAN_IP, on);
    Config::SetCurrent(Config::ONLINE_LAN_IP, lan_ip);
  }
};
}  // namespace

TEST_F(ChosenAdapterTest, FindsAnAdapterByItsAddress)
{
  const auto loopback = Common::NetworkAdapter::Find("127.0.0.1");
  ASSERT_TRUE(loopback);
  EXPECT_EQ(loopback->address, "127.0.0.1");
  EXPECT_NE(loopback->index, 0u);
  EXPECT_FALSE(loopback->name.empty());
  EXPECT_FALSE(Common::NetworkAdapter::Find("203.0.113.77"));
  EXPECT_FALSE(Common::NetworkAdapter::Find("not an address"));
  EXPECT_FALSE(Common::NetworkAdapter::Find(""));
}

// Only what the launcher writes: a hand-set Force LAN IP only changes the address told to others.
TEST_F(ChosenAdapterTest, OnlyTheLaunchersChoiceCounts)
{
  Choose("192.168.1.5/24");
  EXPECT_EQ(Config::GetChosenAdapterAddress(), "192.168.1.5");
  Choose("10.0.0.1/32");
  EXPECT_EQ(Config::GetChosenAdapterAddress(), "10.0.0.1");
  Choose("192.168.1.5/24", false);
  EXPECT_EQ(Config::GetChosenAdapterAddress(), "");
  Choose("192.168.1.5");
  EXPECT_EQ(Config::GetChosenAdapterAddress(), "");
  Choose("nonsense/24");
  EXPECT_EQ(Config::GetChosenAdapterAddress(), "");
}

TEST_F(ChosenAdapterTest, ReachesAServerThroughItsAdapter)
{
  const auto loopback = Common::NetworkAdapter::Find("127.0.0.1");
  ASSERT_TRUE(loopback);
  Server server;
  EXPECT_TRUE(ChosenAdapter::Reaches(*loopback, server.address));
}

// A server nobody answers for: false after CHECK_MS, or as soon as the search is cancelled.
TEST_F(ChosenAdapterTest, GivesUpOnASilentServer)
{
  const auto loopback = Common::NetworkAdapter::Find("127.0.0.1");
  ASSERT_TRUE(loopback);
  // Bound, never answering.
  const ENetSocket silent = enet_socket_create(ENET_SOCKET_TYPE_DATAGRAM);
  ENetAddress address{};
  address.host = LOOPBACK;
  ASSERT_EQ(enet_socket_bind(silent, &address), 0);
  ASSERT_EQ(enet_socket_get_address(silent, &address), 0);
  const u64 start = Common::Timer::NowMs();
  EXPECT_FALSE(ChosenAdapter::Reaches(*loopback, address,
                                      [&] { return Common::Timer::NowMs() - start >= 200; }));
  EXPECT_LT(Common::Timer::NowMs() - start, 1500u);
  enet_socket_destroy(silent);
}

TEST_F(ChosenAdapterTest, AnAdapterThatIsNotThereIsNotUsed)
{
  Config::SetCurrent(Config::ONLINE_USE_DEV_SERVER, false);
  Config::SetCurrent(Config::ONLINE_MM_HOST, std::string("192.0.2.1"));
  Choose("203.0.113.77/24");
  EXPECT_FALSE(ChosenAdapter::Current());
  Choose("", false);
  EXPECT_FALSE(ChosenAdapter::Current());
}

// A server on this machine (the harness's tests) is reached without any adapter.
TEST_F(ChosenAdapterTest, NotForAServerOnThisMachine)
{
  Config::SetCurrent(Config::ONLINE_USE_DEV_SERVER, false);
  Config::SetCurrent(Config::ONLINE_MM_HOST, std::string("127.0.0.1"));
  Choose("203.0.113.77/24");
  EXPECT_FALSE(ChosenAdapter::Current());
}
