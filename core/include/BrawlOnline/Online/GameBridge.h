// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The game <-> Dolphin channel of docs/backend-design.md 5.2: Dolphin's side of the PPOM mailbox
// that our game plugin (game-code/PPOnline, include/ppom.h) keeps in its own .data. It is what
// Slippi's EXI device does with the game's DMA commands (GET_ONLINE_STATUS, FIND_OPPONENT,
// GET_MATCH_STATE, CLEANUP_CONNECTION), done with memory instead of EXI so that nothing reaches
// the simulation except at one frame boundary:
//
// - Locate: the plugin is a REL with a fixed module id (PPOM_MODULE_ID). Its block is found by
//   walking the game's own OSModuleInfo list (0x800030C8) to that module and checking its data
//   sections for the "PPOM" header. That happens once per boot (retried every 30 frames until the
//   plugin is loaded); after that each frame checks one word (the magic) at the known address.
// - Service: OnFrameEnd() runs from the BrawlbackGekkoNetFrameEnd HLE hook on the CPU thread, once
//   per game frame. It consumes requests in order and writes at most one response per frame, and
//   only after the game has taken the previous one (respSeen == respCount), so no response is
//   ever overwritten unread.
// - Rollback: the mailbox is excluded from rollback state (RollbackManager::SetMailboxRegion), and
//   it is never serviced while a netplay session runs: during a session nothing that differs
//   between the machines may reach game memory.
//
// Requests map onto Online::Client: 0xB9 -> the User (name, code, app state), 0xB4 ->
// Client::FindMatch (mode + code, hand-off to the session backend), 0xB3 -> the matchmaking state
// (Slippi's ProcessState, peer name and code, the server's error text, session phase), 0xBA ->
// Client::Cleanup.

#pragma once

#include <picojson.h>

#include "Common/CommonTypes.h"
#include "BrawlOnline/Rollback/OfflineMatch.h"

namespace Core
{
class CPUThreadGuard;
}

namespace Online::GameBridge
{
// Our plugin's REL module id (game-code/PPOnline/Makefile RELID).
constexpr u32 PPOM_MODULE_ID = 20560;

// 3-4 player matches (docs/nplayer/setup.md). Offsets in SESSION (ppom.h Session), which is part
// of the rolled-back state:
// - SESSION_GONE: u8[4] by in-game port. The session writes 1 for a player who dropped out of a
//   running match at the start of every frame from the agreed frame on (resimulated frames too,
//   like an input; never cleared during the match). The game then removes that fighter.
// - player i's elimination order at SESSION_PLAYERS_OFF + i * SESSION_PLAYER_SIZE +
//   SESSION_PLAYER_OUT (u8, game-written every frame: 1 = first out, shared by ports out on the
//   same frame, 0 = still in), read at the end of a game for the placings (GameSetup::Outcome).
constexpr u32 SESSION_GONE = 0x20C;
constexpr u32 SESSION_PLAYERS_OFF = 0x0C;
constexpr u32 SESSION_PLAYER_SIZE = 0x80;
constexpr u32 SESSION_PLAYER_OUT = 0x37;
// - SESSION_QUIT_PORTS: u8, bit p = port p left the match with the pause screen's quit
//   (L+R+A+START), game-written in the frame of the quit; SESSION_QUIT_STAYS: the quits that left
//   one player or team in (the game set ends the session for everyone, the quitter included).
constexpr u32 SESSION_QUIT_PORTS = 0x21B;
constexpr u32 SESSION_QUIT_STAYS = 0x21C;
// - SESSION_QUIT_BY: u8, the in-game port + 1 of the player whose pause-screen quit ended the
//   match for everyone (a 1v1, a 2v2 set), 0 none; SESSION_QUIT_RUNBACK: 1 when L+R+Y were held
//   with it or up to 10 frames after (P+'s salty runback). Game-written in the frame of the quit
//   (quitRunback up to 10 frames later), rolled back with the match, cleared at its setup.
// - SESSION_LEFT_WITH_STOCKS: u8, bit p = port p was taken out of the match while it still had
//   stocks (a dropped player's or a quit's removal; game-written, rolled back with the match,
//   cleared at its setup): a 2v2 leaver who was already out of stocks is not (their team's result,
//   docs/design/2v2.md). RoomPlay's first reserved byte.
constexpr u32 SESSION_LEFT_WITH_STOCKS = 0x277;
// - SESSION_LEDGE_GRAB_LIMIT: u8, the rules' ledge grab limit (MatchRules::ledge_grab_limit, 0 off;
//   ppom.h Special.ledgeGrabLimit), written by Dolphin with the rules: the gameplay session reads
//   it from the match's own state at a time-out, so a replay or a spectator decides the same.
constexpr u32 SESSION_LEDGE_GRAB_LIMIT = 0x2E9;
// - SESSION_NO_MAX_AURA: u8, 1 = Lucario's 999% taunt is off (MatchInfo::no_max_aura; ppom.h
//   Special.noMaxAura), written by Dolphin with the rules and read by the game (final_smash.cpp).
constexpr u32 SESSION_NO_MAX_AURA = 0x2EA;
constexpr u32 SESSION_QUIT_BY = 0x21D;
constexpr u32 SESSION_QUIT_RUNBACK = 0x21E;
// A game played again after a desync (Gprb::Session::Restore; docs/game-code.md, desync
// recovery), from the setup, the same on every machine: SESSION_RESTORE u8 1, then per player its
// stocks (u8, 0 out of the game) and damage (f32) and the match's time limit in frames (u32 in the
// rules, 0 the rules' own).
constexpr u32 SESSION_RESTORE = 0x21F;
constexpr u32 SESSION_PLAYER_RESTORE_STOCKS = 0x3C;
constexpr u32 SESSION_PLAYER_RESTORE_DAMAGE = 0x7C;
constexpr u32 SESSION_RESTORE_FRAMES = 0x234;
// SESSION's sizes: the oldest plugin's (PPOM v4/v5) and the newest's (v13). A replay's recorded
// SESSION is any size in between (the recorder's plugin's).
constexpr u32 SESSION_MIN_SIZE = 0x220;
constexpr u32 SESSION_MAX_SIZE = 0x640;
// SESSION's address in game memory, 0 before the plugin's block is found, and its size (the
// plugin's PPOM version's).
u32 SessionAddress();
u32 SessionSize();
// Where the plugin says which song it drew last (ppom.h songPicked, a u32), 0 without one.
u32 SongPickedAddress();
// Where the plugin says what time it told the match's stage (ppom.h Skins.stageTime, a u64), 0 without one.
u32 StageTimeAddress();
// SESSION for an offline match's replay, as the plugin's own version has it: who plays what on which
// stage, by the plain rules of it. Playback puts the match's own setup over what comes of it.
std::vector<u8> OfflineSession(const Gprb::OfflineMatch::Setup& setup, bool special);

// From the frame-end HLE hook (CPU thread), every game frame.
void OnFrameEnd(const Core::CPUThreadGuard& guard);

// The launcher's Music setting off ([Online] Music), on any build whose plugin this bridge found
// (P+, its mods, vBrawl): 0 into the music's share of Brawl's Sound Balance (sndSystem +0x714,
// which scales every song's volume), as P+'s "[P+] Music Off" patch writes it at 0x90E60F34 on
// P+. Found through g_sndSystem, so a build that boots from its own launcher (REX, vBrawl), whose
// game settings have no P+ patch, goes quiet too (board card 2026-12-11). The game writes the
// share only when the save's options load or change, so the engine calls this every frame, in
// sessions too (the sound system is outside the rollback region set: only this PC goes quiet).
// Never while a whole-machine session runs (its memory is the same on every machine).
void ApplyMusicOff(const Core::CPUThreadGuard& guard);

// Any screen shape (docs/game-code.md): true while the game draws for the window's own shape
// (Graphics > Aspect Ratio > Stretch to Window, told to a v12 plugin every frame). A screenshot or
// frame dump of that picture has the window's shape. Any thread.
bool DrawsForWindow();
// True while the game draws for the shape the picture is shown at (a v12 plugin told it, any
// Aspect Ratio): Dolphin's Widescreen Hack is then left out, or it would widen the picture twice.
// Any thread.
bool DrawsForScreen();
// True while the game draws Brawl's Options > Screen > Standard 4:3 picture as this player chose
// it (Config::ONLINE_SCREEN_STANDARD, told to a v12 plugin every frame): Graphics > Aspect Ratio
// is then only the box it is shown in, and Auto's box is 4:3, as offline. Any thread.
bool DrawsStandard();
// A new boot: forget the block.
void Reset();
// Another build was loaded into the running machine from a state (Online/GameSwitch.h): forget
// the block and the build, as a boot does, but keep the online connection and the login (Rooms
// connects again under the new build's key once the plugin is found). CPU thread, or with it held.
void OnGameSwitched();

// Servicing on/off (on by default; the harness can turn it off to play Dolphin's part itself).
void SetEnabled(bool enabled);
// Whether FIND_OPPONENT hands the connected match to the session backend (default true).
void SetHandOff(bool hand_off);

// The character (gmCharacterKind) of the player's last lock-in, 0xFF none: a game switch places it
// on the new game's character select (docs/design/game-switch.md §4.3). Any thread.
u8 LastLockKind();

// waiting-room.json in the launcher's online folder (Settings > Game > Waiting Room, changed while the
// game runs): {"version": 1, "cpuLevel": -1..9, "cpuCharacter": n}, as [Online] WaitingRoomCpuLevel and
// WaitingRoomCpuCharacter (OnlineSettings.h). Taken into the config and deleted; the next room has it.
// Rooms' file poll calls it.
void PollLauncherFile(const std::string& online_dir);

// For the harness (`game_bridge_status`).
picojson::object Status();
}  // namespace Online::GameBridge
