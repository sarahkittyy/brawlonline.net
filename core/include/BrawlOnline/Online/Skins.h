// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The player's own skins in online matches (docs/design/skins-library.md §8): what the launcher
// leaves for the game in <User>/Online/skins.json, read again whenever it changes:
//
//   {"version": 1,
//    "own": [{"kind": 37, "slot": 18, "baseSlot": 3, "online": true,
//             "ids": "0a1b2c3d4e5f", "pictures": "C:/.../skins/pictures/<sha256>.brres"}, ...],
//    "replaced": [{"kind": 7, "slot": 128, "costumes": [6], "baseSlot": 1, "ids": "5f4e3d2c1b0a"}, ...]}
//
// `own`: this machine's extra CSS slots (the skin library's, past the stock list), each standing
// in for a stock slot (`baseSlot`), which the lock-in carries (the plugin's SKINS map, GameBridge):
// no other machine ever hears of the slot. `online` false (a skin that did not pass the launcher's
// online checks): this machine shows the stock slot online too.
//
// `replaced`: its skins in the place of costumes of the game's own (the CSS slots `costumes`), each with
// its file under the marker of `slot` too, which no CSS slot has. With a `baseSlot` the lock-in carries that
// costume instead of the one picked, as for an extra slot, and this player's port has the skin by its marker.
//
// `ids` (Gprb::PeerData::SkinIds): what a skin is known by. The lock-in carries those of the skin picked
// (IdsForPick), and a machine that has the same skin on shows it on that player's port (Find), from
// its own file and with its own pictures; any other shows the stock costume (§8.1). No file is sent.
//
// `pictures` (optional): the skin's pictures file (the launcher's online::pictures: battle portrait
// and stock icon), which GameBridge copies into the game's memory for a port that plays the skin
// (PicturesFor).
//
// All of it is Project+'s: in another game (GameBuild's key names another folder) there are no
// extra slots.

#pragma once

#include <optional>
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
  u8 marker = 0;       // the slot of its file's marker, 0 `slot` itself (SlotMap: a replaced costume's)
  std::string ids;       // what other machines know it by, "" nothing (a launcher from before)
  std::string pictures;  // its pictures file, if the launcher made one
};

// A skin in the place of costumes.
struct Replaced
{
  u8 kind = 0;
  u8 slot = 0;  // its marker's
  std::vector<u8> costumes;
  std::optional<u8> base_slot;  // what the other players see, nullopt the costume picked
  std::string ids;
  std::string pictures;
};

// How this machine shows another player's skin.
struct Shown
{
  int css_slot = -1;  // the CSS slot of this machine that has its portrait, -1 no skin
  u8 marker = 0;      // the marker slot of its file for the match; 0: the costume itself shows it here
  u8 look = 0;        // the slot that skin has in skins.json: two players with the same one look the same here
};

// The plugin's key of a skin's pictures (SKINS picsWant): this flag | the fighter's kind << 8 | the
// skin's CSS slot (each fighter's slots are counted on their own).
constexpr u32 OWN_PICTURES = 0x80000000u;

// The CSS slots of this machine whose lock-in carries another slot's costume (at most MAX_OWN): the extra ones, then
// the replaced costumes with a base slot. And a counter bumped when they change. The file is read again when it
// changed (at most once a second). Any thread.
std::vector<Own> SlotMap(u32* serial = nullptr);
// The ids of the skin a player of this machine picked: fighter `kind` with the lock-in's `costume`, from the
// slot `own_slot` of SlotMap (its marker, 0 none). "" when it is no skin, or one that may not show online.
std::string IdsForPick(u8 kind, u8 costume, u8 own_slot);
// This machine's skin that is the one of `ids`, picked by a player with fighter `kind` in `costume` (the
// lock-in's, a stock one), or nullopt: not on here. The skeleton must be that costume's: it is when
// the file is the very same, or this machine's stands for the same costume.
std::optional<Shown> Find(u8 kind, u8 costume, const std::string& ids);
// The look (Shown) of whoever plays fighter `kind` in the stock costume `costume` here: that of the skin in its
// place, 0 none.
u8 LookOfCostume(u8 kind, u8 costume);
// The pictures file of `key` (OWN_PICTURES | kind << 8 | an own slot), "" when there is none.
std::string PicturesFor(u32 key);
// The skin in `slot` of fighter `kind` (0: the one in the place of costume `costume`) for the log: "0x16 slot 18
// (159923262718)", with the first part of its ids, which the launcher's log names; and whether it plays offline only.
std::string Describe(u8 kind, u8 slot, u8 costume);
}  // namespace Online::Skins
