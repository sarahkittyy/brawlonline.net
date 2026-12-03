// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include <array>
#include <string>

#include <gtest/gtest.h>

#include "Common/CommonTypes.h"
#include "Common/IniFile.h"
#include "InputCommon/ControllerEmu/Control/Control.h"
#include "InputCommon/ControllerEmu/ControlGroup/MixedTriggers.h"

namespace
{
constexpr std::array<u16, 2> BITMASKS{0x40, 0x20};  // L, R (as GCPad's)

// A GCPad-shaped Triggers group loaded from an ini section's lines, with the digital L and R and
// the analog L and R set to literal values (no device needed).
struct Triggers
{
  explicit Triggers(const std::string& threshold, const std::string& l, const std::string& r)
      : group("Triggers")
  {
    for (const char* name : {"L", "R", "L-Analog", "R-Analog"})
      group.AddInput(ControllerEmu::Translatability::DoNotTranslate, name);
    Common::IniFile ini;
    Common::IniFile::Section* sec = ini.GetOrCreateSection("GCPad1");
    if (!threshold.empty())
      sec->Set("Triggers/Threshold", threshold);
    sec->Set("Triggers/L", l);
    sec->Set("Triggers/R", r);
    sec->Set("Triggers/L-Analog", "0");
    sec->Set("Triggers/R-Analog", "0");
    group.LoadConfig(sec, "");
  }

  u16 Digital() const
  {
    u16 digital = 0;
    std::array<ControlState, 2> analog{};
    group.GetState(&digital, BITMASKS.data(), analog.data());
    return digital;
  }

  ControllerEmu::MixedTriggers group;
};
}  // namespace

// Bug report #441 (B0XX, Dolphin's Sys/Profiles/GCPad/B0XX_PM.ini): a saved threshold of 0 held
// L and R on every frame with the buttons released. Older Dolphins tested `>` the threshold, so 0
// meant "any press".
TEST(MixedTriggers, ZeroThresholdLeavesReleasedButtonsReleased)
{
  EXPECT_EQ(Triggers("0.", "0", "0").Digital(), 0);
  EXPECT_EQ(Triggers("0.00000000000000000", "0", "0").Digital(), 0);
}

TEST(MixedTriggers, ZeroThresholdPressesOnAnyPress)
{
  EXPECT_EQ(Triggers("0.", "1", "0").Digital(), BITMASKS[0]);
  EXPECT_EQ(Triggers("0.", "0", "0.01").Digital(), BITMASKS[1]);
}

TEST(MixedTriggers, ThresholdIsInclusive)
{
  // The default threshold is 90%.
  EXPECT_EQ(Triggers("", "0.9", "0.89").Digital(), BITMASKS[0]);
  EXPECT_EQ(Triggers("100", "1", "0.99").Digital(), BITMASKS[0]);
}
