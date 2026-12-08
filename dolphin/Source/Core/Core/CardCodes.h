// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// A Gecko codeset from the game's SD card, installed at boot as Gecko OS and the Brawl mod loaders
// did, so a mod that is only an SD card (its .gct and gameconfig.txt / gc.txt) plays without a
// launcher: Dolphin's own code handler (Sys/codehandler.bin) at 0x80001800 reading the code list
// where the config says, the card's codes there, the config's pokes, a branch to the handler at
// the hook the config's hooktype names (found by Gecko OS's byte patterns, so any revision or
// region of a game works), and one run of the handler before the game's first instruction.
// docs/design/sd-only-mods.md.

#pragma once

#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include "Common/CommonTypes.h"

namespace Core
{
class CPUThreadGuard;
}
namespace Gecko
{
class GeckoCode;
}

namespace CardCodes
{
struct Poke
{
  u32 address = 0;
  u32 value = 0;
  // pokeifequal(if_address, if_value, address, value): only when the word at if_address is if_value.
  std::optional<u32> if_address;
  u32 if_value = 0;
};

// gameconfig.txt / gc.txt (Gecko OS's format): the lines before any "<game ID>:" header and those
// under a header that matches the game ('?' is any character).
struct GameConfig
{
  u32 list_start = 0x800022A8;
  u32 list_end = 0x80003000;
  int hook_type = 1;
  std::vector<Poke> pokes;
};

GameConfig ParseGameConfig(std::string_view text, std::string_view game_id);

// The bytes of a .gct up to and with its end line (F0000000 00000000); 0 when it is not a code list.
size_t CodeListSize(std::span<const u8> gct);

// The blr that Gecko OS's hook of this type patches, in `words` (big-endian words as read from
// memory, the first at `base`); none when the hook's pattern is not there.
std::optional<u32> FindHook(std::span<const u32> words, u32 base, int hook_type);

// MAIN_CARD_CODES is set: the boot is to install a codeset from the card.
bool IsConfigured();

// Forgets the last boot's codeset (every boot starts here).
void Reset();

// At a Wii disc boot, after the apploader (PC is the game's entry): installs the codeset and points
// PC at the handler with LR at the entry, so the handler runs once before the game.
void InstallAtBoot(const Core::CPUThreadGuard& guard, std::string_view game_id);

// The card's codeset is installed: Dolphin's own code handler is not, and Dolphin does not run it
// at VI (the card's hook does).
bool IsInstalled();

// Dolphin's active codes (a room's codes) after the card's, in the card's list. False when none of
// it could be written.
bool AppendCodes(const Core::CPUThreadGuard& guard, std::span<const Gecko::GeckoCode> codes);
}  // namespace CardCodes
