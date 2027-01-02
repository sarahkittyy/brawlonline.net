// Copyright 2027 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The match setup of an offline game in its replay (docs/design/replays.md, "Offline games").
//
// An online match is made from SESSION, which says all of it: an offline one has what the game's own
// menus allow on top, CPUs, handicaps, items, any rules, the Code Menu as the player left it. So its
// file holds the game's own match setup as the match started (SETP "offline"), and playback puts the
// fields of it over the match the plugin makes from the file's SESSION, before anything loads.
//
// A replay is a stranger's file: nothing of it is copied into the game as it is. Merge* take the
// fields they know, each in the range the game's own menus can give, and leave the rest as the game
// has it here.

#pragma once

#include <array>
#include <optional>
#include <span>
#include <string>
#include <vector>

#include <picojson.h>

#include "Common/CommonTypes.h"

namespace Gprb::OfflineMatch
{
constexpr int PORTS = 4;
constexpr size_t MODE_MELEE_SIZE = 0x320;  // gmGlobalModeMelee
constexpr size_t SET_RULE_SIZE = 0x20;     // gmSetRule, its first bytes
constexpr size_t PAD_CONFIG_SIZE = 0xB9;   // ipPadConfig (Addr::PAD_CONFIG)
constexpr size_t PAD_SIZE = 0x40;

constexpr u32 MM_PLAYERS = 0x98, MM_PLAYER_SIZE = 0x5C;
constexpr u32 PI_KIND = 0x00, PI_STATE = 0x01, PI_STOCKS = 0x04, PI_COLOR_FILE = 0x05, PI_COLOR_NO = 0x06,
              PI_CONTROLLER = 0x07, PI_TEAM = 0x0B, PI_CPU_TYPE = 0x1E, PI_CPU_RANK = 0x1F;
constexpr u8 STATE_HUMAN = 0, STATE_CPU = 1, STATE_NONE = 3;

struct Setup
{
  std::vector<u8> mode_melee;  // MODE_MELEE_SIZE
  std::vector<u8> set_rule;    // SET_RULE_SIZE
  std::vector<u8> pad_config;  // PAD_CONFIG_SIZE
  std::array<u8, PORTS> alts{};  // P+'s alternate costumes (the low byte of its four words)
  u16 asl = 0;                 // the alternate stage's buttons, as the game keeps them
  bool standard_camera = false;  // the match was framed for a 4:3 screen
  u64 clock = 0;               // the time the stage was told (ppom.h Skins::stageTime)
  // The pads the game read in the countdown, one record of PORTS pads a frame from game frame
  // COUNTDOWN_FROM on (a live countdown, which an online game's SETP keeps the buttons of).
  std::vector<std::array<u8, PORTS * PAD_SIZE>> countdown;
  // All-Star's rosters, {gmCharacterKind, P+'s colour, the CSS's costume, CSS id} each, for the file's
  // SESSION, which has them as an online match's (not in "offline").
  std::array<std::vector<std::array<u8, 4>>, PORTS> rosters;
};
constexpr u32 COUNTDOWN_FROM = 2;
constexpr size_t MAX_COUNTDOWN = 600;

// The ports with a fighter (a player or a CPU) and those with a player.
u32 FighterPorts(std::span<const u8> mode_melee);
u32 HumanPorts(std::span<const u8> mode_melee);

picojson::value ToJson(const Setup& setup);
// None: damaged, or not a Versus match any build could have recorded.
std::optional<Setup> FromJson(const picojson::value* v);
// The running game's menus have its stage and every fighter. Not part of FromJson: a replay is opened while
// the game still boots, and the list its plugin gives first may lack most of its stages.
bool InThisGame(const Setup& setup);

// The game's own `mine` with the recording's fields over it. `kept` (if given) lists the offsets that
// differ and are not taken, for the log.
std::vector<u8> MergeModeMelee(std::span<const u8> mine, const Setup& setup, std::string* kept = nullptr);
std::vector<u8> MergeSetRule(std::span<const u8> mine, const Setup& setup);
std::vector<u8> MergePadConfig(std::span<const u8> mine, const Setup& setup);
}  // namespace Gprb::OfflineMatch
