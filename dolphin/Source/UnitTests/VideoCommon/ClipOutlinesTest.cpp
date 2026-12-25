// SPDX-License-Identifier: GPL-2.0-or-later

#include <map>
#include <gtest/gtest.h>

#include "VideoCommon/ClipOutlines.h"

TEST(ClipOutlines, OnlyLiveFighterModelArrays)
{
  // A fighter, its shadow and a non-fighter task sharing a render list.
  std::map<u32, u32> ram{
      {0x805A0068, 0x80001000}, {0x800010F8, 0x80002000}, {0x8000202C, 10 << 7},
      {0x80002060, 0x80003000}, {0x800030D8, 0x80004000}, {0x80004004, 0x80005000},
      {0x80005000, 0x80006000}, {0x800060E8, 0x90100000}, {0x90100000, 0x4D444C30},
      {0x90100004, 0x1000},     {0x800050B4, 0x80007000}, {0x800070E8, 0x90200000},
      {0x90200000, 0x4D444C30}, {0x90200004, 0x1000},     {0x80002018, 0x80008000},
      {0x8000802C, 2 << 7},     {0x80008060, 0x80009000}, {0x800090D8, 0x8000A000},
      {0x8000A004, 0x8000B000}, {0x8000B000, 0x8000C000}, {0x8000C0E8, 0x90300000},
      {0x90300000, 0x4D444C30}, {0x90300004, 0x1000}};
  const auto read = [&](u32 address) { return ram[address]; };
  ClipOutlines::State state;
  for (u8 style : {1, 2, 0})
  {
    state.SetStyle(style);
    EXPECT_EQ(state.ForArray(0x10100040), 0);
    state.Refresh(read);
    EXPECT_EQ(state.ForArray(0x10100040), style);
    EXPECT_EQ(state.ForArray(0x10101000), 0);
    EXPECT_EQ(state.ForArray(0x10200040), 0);
    EXPECT_EQ(state.ForArray(0x10300040), 0);
  }
  state.SetStyle(2);
  ram[0x90100004] = 0xFFFFFFFF;
  state.Refresh(read);
  EXPECT_EQ(state.ForArray(0x10100040), 0);
}
