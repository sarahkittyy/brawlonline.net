// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The games an Unranked or Ranked search plays (docs/design/game-switch.md §4.6): the list the
// launcher leaves for the game in <User>/Online/search-games.json, and the player's choice on the
// character select between that list and this game only.
//
//   {"version": 1, "games": [{"key": "Cobalt:ee8a...", "name": "Cobalt X", "card": "C:/.../sd.raw",
//                             "boot": "C:/.../Cobalt Launcher.dol"}, ...], "onlyThis": false}
//
// `card` and `boot` (the build's SD card image and the file Dolphin boots it from) let the game
// switch to that build when a match is found there (docs/design/game-switch.md §4.3). `art` (a PNG
// the launcher keeps of the game's picture, as its chip shows it) and `color` ("#rrggbb", its
// chip's) are what the switch's banner shows (GameSwitchKept's card); either may be missing.
//
// The launcher writes it when Play starts a search of several games (those games) and when a
// Launch starts one game (that game alone), and the game keeps it for every later search: search
// again, out to the menus and back, after a Ranked set. The character select shows it, and its
// games button switches between the list and this game only (`onlyThis`, written back to the file
// so the launcher shows the same). The running game is always searched; the list's other games go
// into the ticket's `search.games` (mm, game-switch.md §4.2).

#pragma once

#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace Online::SearchGames
{
struct Game
{
  std::string key;   // the build's key (Online/GameBuild.h: "<folder>:<hash>")
  std::string name;  // what the player reads ("Cobalt X")
  std::string card;  // its SD card image ("" not given)
  std::string boot;  // the file it boots from ("" not given)
  std::string art;    // its picture, a PNG ("" none)
  std::string color;  // its colour, "#rrggbb" ("" none)
};

struct List
{
  std::vector<Game> games;  // the launcher's list, in its order
  bool only_this = false;   // the player chose this game only
};

// The list as the file has it now (read again at most once a second). Any thread.
List Get();

// The keys of the list's games but the running one (`running`: GameBuild::Key(); a game is the
// running one when its key is, or, when no game of the list has that key, its folder, the key's
// part before ':'), none with only_this: what
// a ticket names in `search.games`. Any thread.
std::vector<std::string> TicketGames(std::string_view running);

// What the character select shows: the list's games with the running one first (its name from the
// list, else its folder), joined with ", ", whatever only_this is; their count; and the running
// one's name alone (`own`). Any thread.
std::string Names(std::string_view running, size_t* count, std::string* own);

// The games button: this game only, or the list. Written to the file at once. Any thread.
void SetOnlyThis(bool only_this);

// The list's entry with this key (as a ticket named it, so as mm's `playIn` names it back).
std::optional<Game> Find(std::string_view key);
// The list's game named `name` (the name a switch's card shows), if any.
std::optional<Game> FindByName(std::string_view name);

// For tests: the file's path.
std::string FilePath();
}  // namespace Online::SearchGames
