// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Which build of the game this Dolphin runs in the P+ online flow (docs/design/pplus-mods.md §2).
// P+ and its mods (Cobalt, P+Ex) boot from the same launcher files and differ in their folder on
// the SD card, so a build is named by what decides its code: that folder, the file Dolphin booted
// and the codesets in the folder (NETPLAY.GCT, NETBOOST.GCT, RSBE01.GCT, BOOST.GCT). The key goes
// to mm in `hello` and in every ticket (`game`): mm pairs and admits to a room only players of one
// build, and names the mods it lets play (server/config/games.json).
//
// The folder is the one the running game loads its files from (the File Patch Code's path), so the
// key is known once the game's plugin is up, a few seconds after boot. The online connection waits
// for it (Rooms.cpp), so that nothing a game asks of mm comes before mm knows its build.

#pragma once

#include <array>
#include <string>
#include <string_view>
#include <vector>

#include "BrawlOnline/CommonTypes.h"

namespace Online::GameBuild
{
// The codesets of a build's folder, in the key's order.
inline constexpr std::array<std::string_view, 4> CODESETS = {"NETPLAY.GCT", "NETBOOST.GCT",
                                                             "RSBE01.GCT", "BOOST.GCT"};
// How long the online connection waits for the game's plugin to come up before it says `hello`
// without a build (a game without the plugin asks mm for nothing).
inline constexpr int HELLO_WAIT_SECONDS = 45;
// The same while a create or join the launcher handed over is waiting: the request is for the
// game's own menus, so it waits for the build itself, and mm never takes a mod's request as P+'s
// because its card was slow to boot. After this the request goes as before (and times out).
inline constexpr int REQUEST_WAIT_SECONDS = 180;

// A boot: forgets the last game's key and notes the file being booted.
void OnBoot(std::string boot_file);
// The game is up (GameBridge found the plugin's block): `game_path` is the File Patch Code's path
// ("/Project+/", "/Cobalt/./"), `card_image` the SD card image. Reads the codesets and the boot
// file once per boot; later calls do nothing.
void Resolve(std::string_view game_path, const std::string& card_image);
// The key ("Cobalt:0123..."), or empty: not known yet, or the game has no folder on the card.
std::string Key();
// True once the key is known or need not be waited for any longer (no plugin `wait_seconds`
// after the boot, or a session that has no plugin: `no_plugin`).
bool ReadyForHello(bool no_plugin, int wait_seconds = HELLO_WAIT_SECONDS);

// Where the plugin's own things go on this build's screens, for a build whose menu art is not
// P+'s (the plugin's layout.h): numbers of the build's entry of mm's games table (`layout`), which
// mm sends in the hello-resp that answers this build's `hello`. GameBridge writes them into the
// plugin's LAYOUT (ppom.h). `set`: which groups the entry has (the plugin keeps P+'s for the
// others); the values in LAYOUT's order: the stage select's turn line (5), the cards' name
// plates (3), the character select's bar (14), its word buttons (4 x 7), Ranked's stage select
// cards (5; 2026-12-07, after the 0xD0 bytes an older plugin's LAYOUT has), the room's lines'
// colour and column on the character select (5; 2026-12-08, after the 0xE4 bytes of the one
// before), what the build's stages do with hazards (1: 0 P+'s per-stage switch, 1 none; 2026-12-08,
// after the 0xF8 bytes), where the stage select's "(X) STRIKE" goes (3: its middle x, y and the
// button's height; 2026-12-09, after the 0xFC bytes), whether the build plays auto L-cancel
// before a match has its rules (1: 1 on, 0 off; mm's, from the build's Unranked rules: the waiting
// room; 2026-12-10, after the 0x108 bytes), the hand's rects on a room's card where the cards are
// not in P+'s row (3 x 4: the card, its name plate and its team flag, each x0 x1 y0 y1 from the
// card's place in its own units; 2026-12-12, Combo Mode, after the 0x10C bytes), whether the
// rules menu's DAMAGE GAUGE line is the MK stage clause (1: vBrawl's, the rules' mkStageClause;
// 2026-12-13, after the 0x13C bytes), whether a fighter without a Final Smash is kept from going
// from a taunt to its Final Smash status 0x116 (1: Combo Mode's Marth; 2026-12-17, after the 0x140
// bytes).
struct Layout
{
  static constexpr u32 SSS_LINE = 1, CARD_PLATES = 2, CSS_BAR = 4, CSS_BUTTONS = 8, SSS_CARDS = 16,
                       CSS_TEXT = 32, HAZARDS = 64, SSS_HINT = 128, AUTO_L_CANCEL = 256, CARD_RECTS = 512,
                       MK_CLAUSE = 1024, FINAL_SMASH_GUARD = 2048;
  static constexpr size_t SSS_LINE_AT = 0, CARD_PLATES_AT = 5, CSS_BAR_AT = 8, CSS_BUTTONS_AT = 22,
                          SSS_CARDS_AT = 50, CSS_TEXT_AT = 55, HAZARDS_AT = 60,
                          SSS_HINT_AT = 61, AUTO_L_CANCEL_AT = 64, CARD_RECTS_AT = 65,
                          MK_CLAUSE_AT = 77, FINAL_SMASH_GUARD_AT = 78;
  static constexpr size_t VALUES = 79;
  u32 set = 0;
  std::array<float, VALUES> values{};
  bool operator==(const Layout&) const = default;
};
// The layout mm gave for this build (an empty one, `set` 0, from an mm that says none).
void SetLayout(const Layout& layout);
// The layout and a serial that changes whenever it does (never 0).
Layout GetLayout(u32* serial);

// The characters this build does not play online, past those the plugin refuses on every build
// (mm's games table, `bannedCharacters`, in the hello-resp: REX's Metal Mario): a bit per
// gmCharacterKind (bit kind & 7 of byte kind >> 3). GameBridge writes them into the plugin's
// BUILD (`bannedKinds`), whose character select then plays the slot's own character for such an
// L-load and refuses one from another machine.
using BannedKinds = std::array<u8, 32>;
void SetBannedKinds(const BannedKinds& kinds);
// The banned kinds and a serial that changes whenever they do (never 0).
BannedKinds GetBannedKinds(u32* serial);

// The key of a build (pure): "<folder>:<32 hex digits>", the digits from the SHA-256 of
// "boot=<sha256>\n" and "<NAME>=<sha256>\n" per codeset in CODESETS' order ("-" for a file that
// is not there), all lowercase hex. Empty for an empty folder.
std::string MakeKey(std::string_view folder, std::string_view boot_sha256,
                    const std::array<std::string, 4>& codeset_sha256);
// Where a build's codesets may be, first to last (pure): its folder, then each folder above it
// ("ComboMode+/rsbe", "ComboMode+"). The key takes the first that has any of CODESETS: P+ and the
// mods before Combo Mode keep their codes in the folder their files load from; Combo Mode loads its
// files from "/ComboMode+/rsbe/" and its codes from "/ComboMode+/". The launcher
// (dolphin_mods/src/plus_family.rs code_folders) and tools/gamecode/game_key.py follow the same
// rule.
std::vector<std::string> CodeFolders(std::string_view folder);
// SHA-256 as lowercase hex.
std::string Sha256Hex(const unsigned char* data, size_t size);

// ---- A mod's own characters' names (bug report #723) ----
// A BrawlEx build (REX, Raturdays, Cobalt, Combo Mode) has characters P+'s roster has not, and
// the character select names them from the build's card: pf/BrawlEx/CosmeticConfig/CosmeticXX.dat
// ("COSC", the name at 0x20, NUL-ended, at most 0x20 bytes). From kind 0x40 a gmCharacterKind is
// its cosmetic's id (REX's 0x4F Cloud); below it a mod's own kind (REX's 0x34 Lyn, 0x36 Dr. Mario,
// 0x37-0x3A Mega Man X, Ridley, Waluigi, Isaac) has the cosmetic its CSS slot names:
// pf/BrawlEx/CSSSlotConfig/CSSSlotXX.dat ("CSSC", the kind at 0x10, the cosmetic at 0x13), for a
// CSS slot below 0x40 (one from 0x40 is the kind itself, and its 0x10 is the records' character).
// REX's card has no CSSSlot36/38/39/3A, and prod's REX games have those kinds: 0x10 is the kind.
// A kind from 0x32 that no CSS slot plays (an L-load: REX's 0x3F Young Link) is its cosmetic's.
using CharacterNames = std::array<std::string, 256>;
struct ConfigFile
{
  std::string name;  // "Cosmetic4F.dat", "CSSSlot2A.dat" (any case)
  std::vector<u8> bytes;
};
// The names of a build's characters from its two folders' files (pure): "" for a kind with none.
// A name keeps only printable ASCII (what the character select's text draws).
CharacterNames MakeCharacterNames(const std::vector<ConfigFile>& css_slots,
                                  const std::vector<ConfigFile>& cosmetics);
// The running build's name for a character (read from its card by Resolve), "" when it names none
// (P+, vBrawl: no BrawlEx; a kind of P+'s roster is P+'s, GameSetup::CharacterName).
std::string CharacterName(u8 kind);
}  // namespace Online::GameBuild
