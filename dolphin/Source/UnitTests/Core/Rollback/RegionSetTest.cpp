// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// BrawlOnline/Rollback/GameplayRollback: SharedGranuleEdges (the bytes beside a range that a load of
// whole 64-byte granules would put back along with it) and TaskIdCounterFrom.

#include <gtest/gtest.h>

#include <utility>
#include <vector>

#include "BrawlOnline/Rollback/GameplayRollback.h"

namespace
{
std::vector<std::pair<u32, u32>> Edges(const std::vector<Gprb::Range>& parts,
                                       const std::vector<Gprb::Range>& set)
{
  std::vector<std::pair<u32, u32>> out;
  for (const auto& r : Gprb::SharedGranuleEdges(parts, set))
    out.emplace_back(r.addr, r.size);
  return out;
}
using Pairs = std::vector<std::pair<u32, u32>>;
}  // namespace

// P+'s group address table (580 groups) and the SeqSound slot right after it (bug report #961).
TEST(RegionSet, SoundSlotAfterTheGroupTableIsLeftAlone)
{
  const Gprb::Range table{0x9033D840, 4 + 8 * 580, "table"};
  EXPECT_EQ(Edges({table}, {table}), (Pairs{{0x9033EA64, 0x1C}}));
}

TEST(RegionSet, WholeGranulesHaveNoEdges)
{
  const Gprb::Range r{0x90000040, 0x80, "r"};
  EXPECT_TRUE(Edges({r}, {r}).empty());
}

// Two parts in one granule: the hole between them, but neither part.
TEST(RegionSet, EdgesLeaveOutTheRestOfTheSet)
{
  const Gprb::Range a{0x90000000, 0x10, "a"}, b{0x90000028, 0x18, "b"};
  EXPECT_EQ(Edges({a, b}, {a, b}), (Pairs{{0x90000010, 0x18}, {0x90000010, 0x18}}));
}

// The game's task id counter at a match's start barrier. Bug report #1064: Halberd's last object, the
// hitbox of its claw, had 0x1007C in the live game (the counter then 0x1007D) and 0x1007D in the
// replay, played as the first match after the game's boot.
TEST(TaskIdCounter, TheHostsWhenNoObjectHasItsIds)
{
  EXPECT_EQ(Gprb::TaskIdCounterFrom(0x1007D, std::vector<u32>{0x15, 0x10000, 0x1007C}), 0x1007Du);
  EXPECT_EQ(Gprb::TaskIdCounterFrom(0x1007D, std::vector<u32>{}), 0x1007Du);
}

TEST(TaskIdCounter, AboveThisMatchsObjects)
{
  EXPECT_EQ(Gprb::TaskIdCounterFrom(0x1007D, std::vector<u32>{0x1007C, 0x1007D, 0x10012}), 0x1007Eu);
  EXPECT_EQ(Gprb::TaskIdCounterFrom(0x1007D, std::vector<u32>{0x10080, 0x1007D}), 0x10081u);
}

// Tasks of earlier matches (0x7FFF0000 up) and the game's own renamed ones (0x80000000 up) are not
// in the counter's way.
TEST(TaskIdCounter, NotAboveTheKeptAndRenamedOnes)
{
  EXPECT_EQ(Gprb::TaskIdCounterFrom(0x1007D, std::vector<u32>{0x7FFF0000, 0x80000007, 0x1007C}),
            0x1007Du);
}
