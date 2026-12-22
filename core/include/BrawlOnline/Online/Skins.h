// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The player's own skins in online matches (docs/design/skins-library.md §8): what the launcher
// leaves for the game in <User>/Online/skins.json, read again whenever it changes:
//
//   {"version": 1,
//    "own": [{"kind": 37, "slot": 18, "baseSlot": 3, "online": true,
//             "pictures": "C:/.../skins/pictures/<sha256>.brres"}, ...]}
//
// `own`: this machine's extra CSS slots (the skin library's, past the stock list), each standing
// in for a stock slot (`baseSlot`), which the lock-in carries (the plugin's SKINS map, GameBridge):
// no other machine ever hears of the skin. `online` false (a skin that did not pass the launcher's
// online checks): this machine shows the stock slot online too.
//
// `pictures` (optional): the skin's pictures file (the launcher's online::pictures: battle portrait
// and stock icon), which GameBridge copies into the game's memory for a port that plays the skin
// (PicturesFor).
//
// All of it is Project+'s: in another game (GameBuild's key names another folder) there are no
// extra slots.

#pragma once

#include <string>
#include <vector>

#include "BrawlOnline/CommonTypes.h"

namespace Online::Skins
{
// The plugin's SKINS map holds this many.
constexpr size_t MAX_OWN = 64;

struct Own
{
  u8 kind = 0;
  u8 slot = 0;
  u8 base_slot = 0;
  bool online = true;  // it may show on this player's port online
  std::string pictures;  // its pictures file, if the launcher made one
};

// The plugin's key of a skin's pictures (SKINS picsWant): this flag | the fighter's kind << 8 | the
// skin's CSS slot (each fighter's slots are counted on their own).
constexpr u32 OWN_PICTURES = 0x80000000u;

// This machine's extra CSS slots (at most MAX_OWN), and a counter bumped when they change. The file
// is read again when it changed (at most once a second). Any thread.
std::vector<Own> OwnSlots(u32* serial = nullptr);
// The pictures file of `key` (OWN_PICTURES | kind << 8 | an own slot), "" when there is none.
std::string PicturesFor(u32 key);
}  // namespace Online::Skins
