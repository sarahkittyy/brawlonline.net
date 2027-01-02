// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include <algorithm>
#include <bit>
#include <cmath>

#include <gtest/gtest.h>

#include "BrawlOnline/Rollback/InputEquivalence.h"
#include "Common/FloatUtils.h"

using namespace Gprb;
using namespace Gprb::InputEquivalence;

TEST(InputEquivalence, OnlyKnownGameCubeAnalogInputs)
{
  PadSlots a{}, b{};
  EXPECT_TRUE(Same({}, a, b));
  Reader reader{true, true, true};
  for (size_t i = 0; i < b.size(); ++i)
  {
    b[i] = 1;
    const size_t off = i % Addr::PAD_STRIDE;
    EXPECT_FALSE(Same({}, a, b)) << i;
    EXPECT_EQ(Same(reader, a, b), off >= 0x30 && off <= 0x35 && off != 0x33) << i;
    b[i] = 0;
  }
  b[0x30] = 1;
  for (const size_t off : {Addr::PAD_TYPE_OFF, Addr::PAD_ERROR_OFF})
  {
    a[off] = b[off] = 1;
    EXPECT_FALSE(Same(reader, a, b));
    a[off] = b[off] = 0;
  }
}

TEST(InputEquivalence, Sticks)
{
  PadSlots a{}, b{};
  Reader reader{true, true, false};
  b[0x30] = 27;
  EXPECT_TRUE(Same(reader, a, b));
  b[0x30] = 28;
  EXPECT_FALSE(Same(reader, a, b));
  a[0x30] = 98;
  b[0x30] = 100;
  EXPECT_TRUE(Same(reader, a, b));
  a[0x30] = b[0x30] = 0;
  b[0x32] = 42;
  EXPECT_TRUE(Same(reader, a, b));
  b[0x32] = 43;
  EXPECT_FALSE(Same(reader, a, b));
  a[0x33] = 1;
  b[0x32] = 40;
  b[0x33] = 25;
  EXPECT_TRUE(Same(reader, a, b));
  b[0x33] = 0xff;
  EXPECT_FALSE(Same(reader, a, b));
  // Both axes inside 42, outside the circle of 50.
  a[0x33] = 0xff;
  b[0x33] = static_cast<u8>(-29);
  EXPECT_TRUE(Same(reader, a, b));
  b[0x33] = static_cast<u8>(-30);
  EXPECT_FALSE(Same(reader, a, b));
}

// Bug report #1274: the C-stick let go as Toon Link left the ground out of shield, guessed at 41 and at 12 in
// truth. From 26 on the jump is a full hop, below it a short one.
TEST(InputEquivalence, CStickShortHop)
{
  PadSlots a{}, b{};
  const Reader reader{true, true, true};
  a[0x33] = 41;
  b[0x33] = 12;
  EXPECT_FALSE(Same(reader, a, b));
  EXPECT_FALSE(Same(reader, b, a));
  a[0x33] = 26;
  b[0x33] = 25;
  EXPECT_FALSE(Same(reader, a, b));
  a[0x33] = 1;
  EXPECT_TRUE(Same(reader, a, b));
}

TEST(InputEquivalence, AllMainStickPositions)
{
  // Follow the guest's divisions and float thresholds. Each input must match its
  // representative inside the circle, and differ from the next distinct position.
  const auto axis = [](float raw) {
    const float value = raw * std::bit_cast<float>(0x3c292a30u);
    if (std::abs(value) <= 0.28f)
      return 0;
    if (std::abs(value) >= 1.0f)
      return value < 0 ? -97 : 97;
    return static_cast<int>(raw);
  };
  const Reader reader{true, false, false};
  PadSlots a{}, b{};
  for (int x = -128; x <= 127; ++x)
  {
    for (int y = -128; y <= 127; ++y)
    {
      const int squared = x * x + y * y;
      float scale = 1;
      if (squared > 10000)
      {
        const float radius = static_cast<float>(1.0 / Common::ApproximateReciprocalSquareRoot(squared));
        scale = static_cast<float>(100.0 / radius);
      }
      const int cx = axis(std::trunc(x * scale));
      const int cy = axis(std::trunc(y * scale));
      a[0x30] = static_cast<u8>(x);
      a[0x31] = static_cast<u8>(y);
      b[0x30] = static_cast<u8>(cx);
      b[0x31] = static_cast<u8>(cy);
      ASSERT_TRUE(Same(reader, a, b)) << x << ", " << y;
      if (cx != 0)
        b[0x30] = static_cast<u8>(cx + (cx < 0 ? 1 : -1));
      else if (cy != 0)
        b[0x31] = static_cast<u8>(cy + (cy < 0 ? 1 : -1));
      else
        b[0x30] = 28;
      ASSERT_FALSE(Same(reader, a, b)) << x << ", " << y;
    }
  }
}

TEST(InputEquivalence, ShieldUsesThePlayersOwnBinding)
{
  Reader reader{false, false, true};
  reader.actions[1][1] = Addr::PAD_ACTION_SHIELD;
  PadSlots a{}, b{};
  b[0x35] = 255;
  b[Addr::PAD_STRIDE + 0x34] = 255;
  b[Addr::PAD_STRIDE + 0x35] = 44;
  EXPECT_TRUE(Same(reader, a, b));
  b[Addr::PAD_STRIDE + 0x35] = 45;
  EXPECT_FALSE(Same(reader, a, b));
  a[Addr::PAD_STRIDE + 0x35] = 255;
  EXPECT_TRUE(Same(reader, a, b));
  b[3] ^= 1;
  EXPECT_FALSE(Same(reader, a, b));
}

TEST(InputEquivalence, OnlyTestedBuilds)
{
  EXPECT_TRUE(TestedBuild("Project+:bc298983bc1e2e55afc2156e77069341"));
  EXPECT_TRUE(TestedBuild("Cobalt:ebd84436bb4cfa166beb80d998d6f602"));
  EXPECT_TRUE(TestedBuild("rex_:747b3fc31200c2aea36293fa91b2c657"));
  // R+ and Raturdays (REX's folder), Combo Mode, vBrawl, Brawl Minus, P+Ex, and no build known.
  for (const char* build :
       {"rex_:23a1af0d61ecd591701d437d4bbf65af", "rex_:e63ae1cefbd553d066dc045ac945e209",
        "ComboMode+/rsbe:8ba7f4796a8ea25e189bae6bf45a381c", "vBrawl:0", "Minusery:0", "P+Ex:0", ""})
  {
    EXPECT_FALSE(TestedBuild(build)) << build;
  }
}
