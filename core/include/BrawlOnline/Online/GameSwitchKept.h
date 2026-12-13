// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// What both engines share of a game switch (docs/design/game-switch.md §4.3, §6): the snapshots they
// keep of each build they ran, the launcher-Play counter that goes back with one, and the black card
// that names the game over the picture while the switch runs.
//
// Each engine makes and loads its own snapshots (Dolphin a save state, EmissaryRecomp its splice of
// the guest state: Engine::AtMenus / SwitchGame); this says where they go, whether one is still
// current, and keeps what goes with it.
//
//   <User>/Online/game-switch/<engine>/<key>.sav    the engine's snapshot
//   <User>/Online/game-switch/<engine>/<key>.json   {key, fingerprint, directSeq}
//
// The fingerprint: the engine and its version, the build's key, its SD card's size and time, and what
// of the Brawl save the engine plays with a snapshot holds (its bytes, without the counters and online
// rules every session writes). One that is not now's is not used (and the engine makes a new one at the
// build's menus).

#pragma once

#include <optional>
#include <string>

#include "BrawlOnline/CommonTypes.h"

namespace Online::GameSwitchKept
{
// The snapshot's file (`ext` ".sav") or its notes (".json") for build `key`, in this engine's folder.
std::string Path(const std::string& key, const char* ext);

// What the snapshot of build `key` must have been made from to be loaded now: its SD card `card` and
// the folder of the Brawl save (`save_dir`, the NAND's title/00010000/52534245/data) as they are now.
std::string Fingerprint(const std::string& key, const std::string& card, const std::string& save_dir);

// Whether build `key` has a snapshot made from what `fingerprint` names.
bool Current(const std::string& key, const std::string& fingerprint);

// The notes of a snapshot just made of build `key`: its fingerprint and the launcher-Play counter of
// now (Rooms::DirectSeq), which the switch puts back.
void Noted(const std::string& key, const std::string& fingerprint);

// A snapshot maker (docs/design/game-switch.md §4.4): an engine the launcher starts hidden, signed out, with its own
// user folder, to keep the snapshot of one build for the player's engine before a switch needs it.
// BRAWL_ONLINE_SNAPSHOT_MAKER names the player's Brawl save folder, which goes into the fingerprint (the maker plays a
// copy of it). Once the snapshot is kept (Noted), the maker's game stops; the launcher moves the snapshot into the
// player's folder.
bool Maker();

// The build `key` sits at its menus (Engine::AtMenus, twice a second): true once, when it has been
// there for 2 s in a row; the engine then makes its snapshot unless Current. Any thread.
bool LongAtMenus(const std::string& key);

// A switch to build `key` is about to load its snapshot: the game in it has seen the launcher-Play
// counter of when it was made, so Rooms gets that one back when the core forgets the old build
// (GameBridge::OnGameSwitched, before the new game's first frame ends). Else the game took the last
// launcher Play (unpaired) and built its character select before the switch's own paired one came.
void BeforeLoad(const std::string& key);
// GameBridge::OnGameSwitched's: the counter BeforeLoad kept, once.
std::optional<u8> TakeDirectSeq();

// ---- The card ----
// From before the switch until the new game is on its online character select (at most 4 s after
// the switch): BeginCard brings it in (150 ms; the caller waits CARD_IN_MS before it loads), Switched
// notes the switch, Failed sends it out at once. Drawn by both engines' overlays
// (BrawlOnline::UI, OSD::DrawGameSwitchCard): a banner with the game's picture swipes in from the
// left and out to the right (docs/design/game-switch.md §4.8). Its picture and colour are those of
// the search list's game of that name (SearchGames::FindByName), if any.
constexpr int CARD_IN_MS = 150;
constexpr int CARD_OUT_MS = 260;
void BeginCard(const std::string& name);
void Switched();
void Failed();
// Instead of Switched: the engine boots the new game in its window (Engine::RebootGame). The card stays
// over the boot until the new game is on its online character select (at most REBOOT_HOLD_MAX_S).
constexpr int REBOOT_HOLD_MAX_S = 60;
void Rebooting();
// A boot started (Rooms::OnBoot): a rebooting card now waits for this boot's character select.
void OnBoot();
// A reboot's card is up (until the new game is on its online character select): nothing of the game
// shows, so the engine boots it as fast as it can (its load fast-forward).
bool RebootHolding();
// A reboot's card is up and the new game has not started booting yet (OnBoot): the old game is
// still stopping. Rooms holds the switch's own Play (QueueSelf) meanwhile: the old game's screen
// (its search's) would refuse it as busy. Any thread, under Rooms' lock too (so nothing here takes
// Rooms' lock under the card's).
bool RebootBeforeBoot();
// The new game was handed the switch's own paired Play (Rooms, at once after the switch: the game
// is at its menus): its plugin plays the confirm sound as it takes it, and the card's picture
// slams then (Card::landed). Once per card. Any thread but under no Rooms lock.
void Landed();
bool HasLanded();
struct Card
{
  float alpha = 0.0f;  // 0 none .. 1 opaque (in, then 1 - out)
  std::string name;
  std::string art;          // the game's picture, a PNG ("" none)
  u32 color = 0;            // the game's colour, 0xRRGGBB (has_color)
  bool has_color = false;
  float in = 0.0f;          // 0 .. 1: its way in (CARD_IN_MS)
  float out = 0.0f;         // 0 .. 1: its way out once released (CARD_OUT_MS); 0 before
  float held = 0.0f;        // seconds since BeginCard
  // Seconds since the new game was handed its paired Play (Landed: the picture slams then, as that
  // game's plugin plays its confirm sound), else since it showed its online CSS; < 0 not yet.
  float landed = -1.0f;
};
Card GetCard();
// The card is up (from BeginCard until it is out): the engine keeps drawing frames meanwhile, a
// repeated picture too (Dolphin skips presenting those), so the banner is seen moving. Any thread.
bool CardShown();
}  // namespace Online::GameSwitchKept
