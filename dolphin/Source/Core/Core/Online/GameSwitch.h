// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Game switch (prototype): another Brawl build put into the running machine, from a state made at
// that build's character select, without a boot.
//
// Every Brawl build we play is the same disc (RSBE01) with another SD card and, for some, another
// launcher .dol: the launcher, the codes and the files are all in the machine's memory once the
// game runs. So a state made in a Dolphin that booted Cobalt, loaded into a Dolphin that runs
// Project+ with Cobalt's card in the slot, is Cobalt: the harness ran the same inputs from the
// same Cobalt state in both and their memory came out the same (docs/design/game-switch.md).
//
// Around the load: the SD card path changes first (the slot opens the new card as the state
// loads, SDIOSlot0Device::DoState), and what Dolphin keeps of the running build outside the
// machine is forgotten after it (GameBuild's key and boot file, GameBridge's plugin block, the
// card's Special Versus assets), as a boot forgets them. The online connection stays; Rooms
// connects again under the new build's key once the plugin is found.
//
// Not with a session of any kind running (netplay, a whole-machine session, a gameplay session):
// their frames are shared with other machines.

#pragma once

#include <functional>
#include <string>

namespace Core
{
class System;
}

namespace Online::GameSwitch
{
struct Timings
{
  double read_ms = 0;   // reading and decompressing the state file (0 when prepared)
  double undo_ms = 0;   // the running machine, kept to go back to if the load fails
  double load_ms = 0;   // the load itself (the slot opening the new card included)
  double total_ms = 0;  // all of it, the CPU thread held for undo + load
};

// Reads `state_file` into memory for a later Switch to it: its read and decompression are then
// not part of the switch. Checked as a state load checks it (this game, this Dolphin's state
// version), so a game must be running. Kept until Forget or a new Prepare of the same path.
bool Prepare(const std::string& state_file, std::string* error);
void Forget();

// Puts the build whose card is `card` (an SD card image) and whose boot file is `boot_file` into
// the running machine from `state_file`. On failure the machine and the card are put back as
// they were and `error` says why. Not on the CPU thread.
// `after_load`: run once the state is in, before the CPU thread goes on (no frame of the new game
// has run yet).
bool Switch(Core::System& system, const std::string& card, const std::string& state_file,
            const std::string& boot_file, Timings* timings, std::string* error,
            const std::function<void()>& after_load = {});

// ---- A search of several games (docs/design/game-switch.md §4.3) ----
//
// Kept snapshots (where, whether current, the card: core's Online/GameSwitchKept): each build this
// Dolphin ran keeps one, saved the first time it sat idle at its menus for 2 s (AtMenus).

// The running build (`key`) sits idle at its menus: keeps a snapshot of it if it has none that is
// current. The engine's AtMenus; CPU thread.
void AtMenus(Core::System& system, const std::string& key);

// mm found the opponent in build `key`: the switch to it from its kept snapshot, with the black
// card naming it (`name`). False (nothing changed): no current snapshot of it. The engine's
// SwitchGame; not on the CPU thread.
bool SwitchToKept(Core::System& system, const std::string& key, const std::string& name,
                  const std::string& card, const std::string& boot);

// No snapshot of build `key` yet: Dolphin boots it in its own window (the engine's RebootGame). The
// card naming it (`name`) fades in and stays; the game stops; `card` goes into the slot and `boot`
// boots through the frontend's handler (SetRebootHandler) once the old game has stopped; the card
// fades out on the new game's online character select. False (nothing changed): no handler, a
// session running, or a missing card or boot file. Not on the CPU thread.
bool RebootInto(Core::System& system, const std::string& key, const std::string& name,
                const std::string& card, const std::string& boot);
// The frontend's boot of `boot` (a file) in the window the game ran in, on the host thread.
void SetRebootHandler(std::function<bool(const std::string& boot)> handler);
// A reboot is on its way: a frontend that closes when its game stops does not.
bool RebootPending();
}  // namespace Online::GameSwitch
