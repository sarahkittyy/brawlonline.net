// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The matchmaking server's address while DNS fails (BrawlOnline/Online/ServerAddress, bug #1047).

#include <optional>
#include <string>

#include <enet/enet.h>
#include <gtest/gtest.h>

#include "BrawlOnline/Online/ServerAddress.h"
#include "Common/CommonPaths.h"
#include "Common/FileUtil.h"

using namespace Online;

namespace
{
constexpr char HOST[] = "mm.example.net";

class ServerAddressTest : public testing::Test
{
protected:
  void SetUp() override
  {
    ASSERT_EQ(enet_initialize(), 0);
    m_old_user = File::GetUserPath(D_USER_IDX);
    m_dir = File::CreateTempDir();
    ASSERT_FALSE(m_dir.empty());
    File::SetUserPath(D_USER_IDX, m_dir + DIR_SEP);
    NewGame();
  }

  void TearDown() override
  {
    ServerAddress::SetLookupForTesting(nullptr);
    File::SetUserPath(D_USER_IDX, m_old_user);
    File::DeleteDirRecursively(m_dir);
    enet_deinitialize();
  }

  // Nothing in memory, as after the game was closed and started again.
  void NewGame()
  {
    ServerAddress::SetLookupForTesting([this](const std::string&, ENetAddress* a) {
      ++m_lookups;
      return m_dns && enet_address_set_host_ip(a, m_dns->c_str()) == 0;
    });
  }

  // The address as text, "" when there is none.
  static std::string Resolve(const std::string& host = HOST)
  {
    ENetAddress a{};
    a.port = 43113;
    if (!ServerAddress::Resolve(host, &a))
      return "";
    EXPECT_EQ(a.port, 43113);
    char text[64]{};
    enet_address_get_host_ip(&a, text, sizeof(text));
    return text;
  }

  static std::string KeptFile() { return File::GetUserPath(D_ONLINE_IDX) + "server-address.json"; }

  std::optional<std::string> m_dns;  // what DNS answers; none: it fails
  int m_lookups = 0;

private:
  std::string m_old_user;
  std::string m_dir;
};
}  // namespace

TEST_F(ServerAddressTest, FailedLookupUsesTheLastAnswer)
{
  m_dns = "192.0.2.1";
  EXPECT_EQ(Resolve(), "192.0.2.1");
  EXPECT_EQ(ServerAddress::TextFor(HOST), HOST);
  m_dns.reset();
  EXPECT_EQ(Resolve(), "192.0.2.1");
  EXPECT_EQ(ServerAddress::TextFor(HOST), "192.0.2.1");
}

TEST_F(ServerAddressTest, KeptAcrossGames)
{
  m_dns = "192.0.2.1";
  EXPECT_EQ(Resolve(), "192.0.2.1");
  m_dns.reset();
  NewGame();
  EXPECT_EQ(Resolve(), "192.0.2.1");
}

TEST_F(ServerAddressTest, AServerThatMovedIsFoundOnceDnsAnswers)
{
  m_dns = "192.0.2.1";
  Resolve();
  m_dns.reset();
  Resolve();
  m_dns = "192.0.2.2";
  EXPECT_EQ(Resolve(), "192.0.2.2");
  EXPECT_EQ(ServerAddress::TextFor(HOST), HOST);
  m_dns.reset();
  NewGame();
  EXPECT_EQ(Resolve(), "192.0.2.2");
}

TEST_F(ServerAddressTest, NothingKeptFailsAsBefore)
{
  EXPECT_EQ(Resolve(), "");
  EXPECT_EQ(ServerAddress::TextFor(HOST), HOST);
}

TEST_F(ServerAddressTest, AnotherNameDoesNotGetTheKeptAddress)
{
  m_dns = "192.0.2.1";
  Resolve();
  m_dns.reset();
  EXPECT_EQ(Resolve("other.example.net"), "");
}

TEST_F(ServerAddressTest, AnAddressIsNeitherLookedUpNorKept)
{
  EXPECT_EQ(Resolve("127.0.0.1"), "127.0.0.1");
  EXPECT_EQ(m_lookups, 0);
  EXPECT_FALSE(File::Exists(KeptFile()));
}

TEST_F(ServerAddressTest, ADamagedFileIsIgnored)
{
  ASSERT_TRUE(File::CreateFullPath(KeptFile()));
  for (const char* text : {"", "{", "[]", R"({"host":"mm.example.net"})",
                           R"({"host":"mm.example.net","address":"0.0.0.0"})",
                           R"({"host":"mm.example.net","address":"nonsense"})",
                           R"({"host":7,"address":"192.0.2.1"})"})
  {
    ASSERT_TRUE(File::WriteStringToFile(KeptFile(), text));
    NewGame();
    EXPECT_EQ(Resolve(), "") << text;
  }
}
