// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Who sends first when two players' P2P connect is tried again (BrawlOnline/Online/ConnectOrder.h).

#include <gtest/gtest.h>

#include <fmt/format.h>

#include "BrawlOnline/Online/ConnectOrder.h"

using namespace Online;

namespace
{
PlayerInfo Player(const char* code, const char* seen, const char* lan)
{
  PlayerInfo p;
  p.connect_code = code;
  p.ip_address = seen;
  p.ip_address_lan = lan;
  return p;
}

// Bug report #990's pair: a home router that keeps the port, and a carrier NAT.
const PlayerInfo KEPT = Player("VELV#391", "192.0.2.7:44348", "192.168.1.2:44348");
const PlayerInfo CHANGED = Player("RAV#65", "198.51.100.222:64735", "192.168.1.8:44311");
}  // namespace

TEST(ConnectOrder, FirstTryIsAsBefore)
{
  EXPECT_FALSE(LetsPeerSendFirst("m", KEPT, CHANGED, 0));
  EXPECT_FALSE(LetsPeerSendFirst("m", CHANGED, KEPT, 0));
}

TEST(ConnectOrder, KeptPortWaitsFirstThenTheOther)
{
  EXPECT_TRUE(LetsPeerSendFirst("m", KEPT, CHANGED, 1));
  EXPECT_FALSE(LetsPeerSendFirst("m", CHANGED, KEPT, 1));
  EXPECT_FALSE(LetsPeerSendFirst("m", KEPT, CHANGED, 2));
  EXPECT_TRUE(LetsPeerSendFirst("m", CHANGED, KEPT, 2));
}

TEST(ConnectOrder, ExactlyOneWaits)
{
  const PlayerInfo other_kept = Player("AAA#1", "203.0.113.9:42000", "10.0.0.4:42000");
  const PlayerInfo no_lan = Player("BBB#2", "203.0.113.10:42000", "");
  for (const PlayerInfo& peer : {CHANGED, other_kept, no_lan})
  {
    int kept_waits = 0;
    for (u32 i = 0; i < 200; i++)
    {
      const std::string id = fmt::format("mode.room-CVBV-2026-12-23T11:54:{:02}.112Z-{:x}", i % 60,
                                         0x8578 + i);
      for (const u32 failures : {1u, 2u, 3u, 9u})
      {
        EXPECT_NE(LetsPeerSendFirst(id, KEPT, peer, failures),
                  LetsPeerSendFirst(id, peer, KEPT, failures));
      }
      // Counts that differ (one game restarted) still agree once both are past two.
      EXPECT_NE(LetsPeerSendFirst(id, KEPT, peer, 3), LetsPeerSendFirst(id, peer, KEPT, 7));
      kept_waits += LetsPeerSendFirst(id, KEPT, peer, 3);
    }
    // Each gets its turn.
    EXPECT_GT(kept_waits, 50);
    EXPECT_LT(kept_waits, 150);
  }
}
