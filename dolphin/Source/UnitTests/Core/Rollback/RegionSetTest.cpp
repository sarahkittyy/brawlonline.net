// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Gprb::SharedGranuleEdges (BrawlOnline/Rollback/GameplayRollback): the bytes beside a range that a
// load of whole 64-byte granules would put back along with it.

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
