// Copyright 2027 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// An offline game's match setup in its replay (Core/Rollback/OfflineMatch): what is written is read
// back, and a stranger's file changes only the fields it may, each in the game's own range.

#include <gtest/gtest.h>

#include "BrawlOnline/Rollback/OfflineMatch.h"
#include "BrawlOnline/Rollback/PeerData.h"

using namespace Gprb::OfflineMatch;

// (A test's own Setup is gtest's.)
using Recorded = Gprb::OfflineMatch::Setup;

namespace
{
constexpr u32 At(int port, u32 field)
{
  return MM_PLAYERS + port * MM_PLAYER_SIZE + field;
}

// P1 a player on a Wii Remote (controller 5), P3 a CPU, on Battlefield.
Recorded Match()
{
  Recorded s;
  s.mode_melee.assign(MODE_MELEE_SIZE, 0);
  s.set_rule.assign(SET_RULE_SIZE, 0);
  s.pad_config.assign(PAD_CONFIG_SIZE, 0);
  s.mode_melee[0x1B] = 1;
  for (int i = 0; i < PORTS; ++i)
    s.mode_melee[At(i, PI_STATE)] = STATE_NONE;
  s.mode_melee[At(0, PI_STATE)] = STATE_HUMAN;
  s.mode_melee[At(0, PI_CONTROLLER)] = 5;
  s.mode_melee[At(2, PI_STATE)] = STATE_CPU;
  s.mode_melee[At(2, PI_KIND)] = 7;
  s.mode_melee[At(2, PI_CPU_RANK)] = 60;
  s.alts = {1, 0, 2, 0};
  s.asl = 0x0210;
  s.clock = 0x0123456789ABCDEF;
  // A button for a frame, then a stick alone, then both back.
  s.countdown.resize(6);
  s.countdown[1][PAD_SIZE + 3] = s.countdown[2][PAD_SIZE + 3] = s.countdown[3][PAD_SIZE + 3] = 0x40;
  s.countdown[2][PAD_SIZE + 0x30] = 0x7F;
  s.countdown[4][3 * PAD_SIZE + 0x3F] = 2;
  return s;
}

std::optional<Recorded> Read(const Recorded& s)
{
  const auto v = ToJson(s);
  return FromJson(&v);
}
}  // namespace

TEST(OfflineMatch, IsReadBackAsWritten)
{
  const Recorded s = Match();
  EXPECT_EQ(FighterPorts(s.mode_melee), 0b0101u);
  EXPECT_EQ(HumanPorts(s.mode_melee), 0b0001u);
  const auto back = Read(s);
  ASSERT_TRUE(back);
  EXPECT_EQ(back->mode_melee, s.mode_melee);
  EXPECT_EQ(back->set_rule, s.set_rule);
  EXPECT_EQ(back->pad_config, s.pad_config);
  EXPECT_EQ(back->alts, s.alts);
  EXPECT_EQ(back->asl, s.asl);
  EXPECT_EQ(back->clock, s.clock);
  EXPECT_EQ(back->countdown, s.countdown);
  EXPECT_FALSE(back->standard_camera);
}

TEST(OfflineMatch, RefusesWhatNoMenuGives)
{
  EXPECT_FALSE(FromJson(nullptr));
  const picojson::value text("x");
  EXPECT_FALSE(FromJson(&text));
  Recorded nobody = Match();
  nobody.mode_melee[At(0, PI_STATE)] = nobody.mode_melee[At(2, PI_STATE)] = STATE_NONE;
  EXPECT_FALSE(Read(nobody));
  Recorded fighter = Match();
  fighter.mode_melee[At(0, PI_KIND)] = 0xFF;
  EXPECT_FALSE(Read(fighter));
  Recorded state = Match();
  state.mode_melee[At(1, PI_STATE)] = 2;
  EXPECT_FALSE(Read(state));
  Recorded stage = Match();
  stage.mode_melee[0x1A] = 0xFF;
  EXPECT_FALSE(Read(stage));
  Recorded longer = Match();
  longer.mode_melee.push_back(0);
  EXPECT_FALSE(Read(longer));
  Recorded countdown = Match();
  countdown.countdown.resize(MAX_COUNTDOWN + 1);
  EXPECT_FALSE(Read(countdown));
}

TEST(OfflineMatch, IsReadBeforeTheGameHasGivenItsLists)
{
  // A mod's fighter and stage (Cobalt's 0x40, REX's 0x8A), past Project+'s own.
  Recorded s = Match();
  s.mode_melee[0x1B] = 0x8A;
  s.mode_melee[At(2, PI_KIND)] = 0x40;
  ASSERT_TRUE(Read(s));
  EXPECT_FALSE(InThisGame(s));
  // The plugin's first list while the game boots: every fighter, one stage.
  std::array<u8, Gprb::PeerData::BUILD_CHAR_KINDS_SIZE> chars{};
  std::array<u8, Gprb::PeerData::BUILD_STAGE_KINDS_SIZE> stages{};
  chars[0] = 1;
  chars[0x40 >> 3] |= 1;
  stages[0] = 1 << 2;
  Gprb::PeerData::SetBuildCharKinds(chars);
  Gprb::PeerData::SetBuildStageKinds(stages);
  EXPECT_TRUE(Read(s));
  EXPECT_FALSE(InThisGame(s));
  stages[0x8A >> 3] |= 1 << (0x8A & 7);
  Gprb::PeerData::SetBuildStageKinds(stages);
  EXPECT_TRUE(InThisGame(s));
  Gprb::PeerData::ClearBuildCharKinds();
  Gprb::PeerData::ClearBuildStageKinds();
  // No build has these.
  s.mode_melee[0x1B] = 0x28;
  EXPECT_FALSE(Read(s));
  s = Match();
  s.mode_melee[At(2, PI_KIND)] = 0x2C;
  EXPECT_FALSE(Read(s));
}

TEST(OfflineMatch, TakesItsFieldsInTheirRangeAndNothingElse)
{
  Recorded s = Match();
  s.mode_melee[0x00] = 0xAA;                 // no field: a word of the game's own
  s.mode_melee[At(2, PI_STOCKS)] = 3;
  s.mode_melee[At(0, PI_STOCKS)] = 200;      // out of range
  s.mode_melee[At(0, 0x1B)] = 0x41;          // metal, and that machine's rumble
  s.mode_melee[At(0, 0x4D)] = 1;             // auto L-cancel
  s.mode_melee[0x50] = 0x7F;
  s.mode_melee[0x51] = 0xC0;                 // the game's speed: not a number
  std::vector<u8> mine(MODE_MELEE_SIZE, 0);
  mine[At(0, PI_STOCKS)] = 4;
  const auto out = MergeModeMelee(mine, s);
  ASSERT_EQ(out.size(), MODE_MELEE_SIZE);
  EXPECT_EQ(out[0x00], 0);
  EXPECT_EQ(out[0x50], 0);
  EXPECT_EQ(out[At(0, PI_STOCKS)], 4);
  EXPECT_EQ(out[At(0, 0x1B)], 0x01);
  EXPECT_EQ(out[At(0, 0x4D)], 1);
  EXPECT_EQ(out[At(2, PI_STOCKS)], 3);
  EXPECT_EQ(out[At(2, PI_STATE)], STATE_CPU);
  EXPECT_EQ(out[At(2, PI_CPU_RANK)], 60);
  // Playback gives each port's pads to the port's own controller, of the recorded kind.
  EXPECT_EQ(out[At(0, PI_CONTROLLER)], 5);
  EXPECT_EQ(out[At(2, PI_CONTROLLER)], 0);

  s.set_rule[4] = 8;
  s.set_rule[5] = 0xFF;
  const auto rule = MergeSetRule(std::vector<u8>(SET_RULE_SIZE, 1), s);
  EXPECT_EQ(rule[0], 1);
  EXPECT_EQ(rule[4], 8);
  EXPECT_EQ(rule[5], 1);
}

TEST(OfflineMatch, ControlsGoToThePortsOwnPad)
{
  Recorded s = Match();
  // P1 played on the third GameCube controller, P3 on the first Wii Remote.
  s.mode_melee[At(0, PI_CONTROLLER)] = 3;
  s.mode_melee[At(2, PI_STATE)] = STATE_HUMAN;
  s.mode_melee[At(2, PI_CONTROLLER)] = 5;
  s.pad_config[2 * 12 + 1] = 0x05;
  s.pad_config[2 * 12 + 2] = 0x55;           // no action
  s.pad_config[2 * 12 + 0x0B] = 0x83;        // tap jump; the low bits are no flag
  s.pad_config[4 * 12 + 0x13] = 0xFF;
  s.pad_config[4 * 12 + 0x20] = 0x8E;
  const auto out = MergePadConfig(std::vector<u8>(PAD_CONFIG_SIZE, 0x0E), s);
  EXPECT_EQ(out[1], 0x05);
  EXPECT_EQ(out[2], 0x0E);
  EXPECT_EQ(out[0x0B], 0x80);
  const size_t remote = 4 * 12 + 2 * 0x21;
  EXPECT_EQ(out[remote + 0x13], 0xC3);
  EXPECT_EQ(out[remote + 0x20], 0x80);
  EXPECT_EQ(out[0xB5], 0);
  EXPECT_EQ(out[0xB5 + 2], 6);
  EXPECT_EQ(out[0xB5 + 1], 0x0E);            // nobody plays P2: left as it is here
}
