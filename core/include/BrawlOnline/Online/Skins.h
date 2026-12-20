// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Skins in online matches (card 2202, docs/design/skins-sync.md): what the launcher leaves for the
// game in <User>/Online/skins.json, read again whenever it changes:
//
//   {"version": 1, "show": true,
//    "own": [{"kind": 37, "slot": 18, "baseSlot": 3, "catalogId": 12, "online": true}, ...],
//    "ready": [{"catalogId": 12, "kind": 37, "baseSlot": 3}, ...]}
//
// `own`: this machine's extra CSS slots (the skin library's, past the stock list), each standing
// in for a stock slot (`baseSlot`), with the id of a skin of our server's catalog or 0 for a skin
// only this player has. The game's lock-in carries the stock slot and the catalog id (the plugin's
// SKINS map, GameBridge). `online` false (a skin only this player has that did not pass the
// launcher's online checks): the slot still locks in as its stock slot, and shows that online.
// `ready`: the catalog skins whose files this machine has on its card (the launcher's overlay)
// and checked, each for one fighter and stock slot. Only these are said to be had ("ska" in the
// session's state messages), and the session's host gives a port its catalog skin only when every
// machine said so (GameplaySession). `show` false: nothing is had.
//
// All of it is Project+'s: in another game (GameBuild's key names another folder) there are no
// extra slots and nothing is had.

#pragma once

#include <vector>

#include "BrawlOnline/CommonTypes.h"

namespace Online::Skins
{
// Catalog ids are below this (the plugin's marker name holds 24 bits).
constexpr u32 MAX_CATALOG_ID = 0xFFFFFF;
// The plugin's SKINS map holds this many.
constexpr size_t MAX_OWN = 64;

struct Own
{
  u8 kind = 0;
  u8 slot = 0;
  u8 base_slot = 0;
  u32 catalog_id = 0;  // 0: a skin only this player has
  bool online = true;  // a skin only this player has that may show on their port online
};

// The file read again when it changed (at most once a second). Any thread.
void Refresh();
// This machine's extra CSS slots (at most MAX_OWN), and a counter bumped when they change.
std::vector<Own> OwnSlots(u32* serial = nullptr);
// This machine has catalog skin `id` for `kind`'s stock slot `base_slot`, checked, on its card.
bool Ready(u32 id, u8 kind, u8 base_slot);
// This machine has catalog skin `id` on its card (for any fighter).
bool Have(u32 id);
// Another machine locked in catalog skin `id`: when this one lacks it (and shows others' skins),
// the launcher is asked for it (game-status.json "skinsWanted"), for the next games.
void Want(u32 id);
// The skins asked for in the last 10 minutes, oldest first (at most 16).
std::vector<u32> Wanted();
// For tests and the harness: replaces what the file said.
void SetForTest(const std::vector<Own>& own, const std::vector<Own>& ready, bool show);
}  // namespace Online::Skins
