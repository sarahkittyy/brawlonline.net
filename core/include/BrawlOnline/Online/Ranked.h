// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Ranked sets: what Slippi's game-reporter and rank fetcher do for a ranked match
// (slippi-rust-extensions game-reporter, user/src/rank_fetcher; docs/backend-design.md 1.6-1.7).
//
// Every online 1v1 game (Ranked, Unranked, Direct) and every room game (1v1, free-for-all, teams;
// each player's place and team too) is reported to the accounts service as it ends, for the
// players' match history; only Ranked's are rated.
// A ranked match (search mode 0) is a best-of-three set. This module
// - reports every game to the accounts service as it ends (POST /v1/ranked/report-game: the
//   winner, stage, characters, stocks and damage, from the state both peers ended on), both
//   players' clients doing so independently, as on Slippi;
// - counts the wins and says when the set is over (two wins), so the session ends once the game
//   is back on the character select (GameBridge, GET_MATCH_STATE), as Slippi's ranked set does;
// - reports a set that ends early (POST /v1/ranked/report-leave): "left" when this player leaves
//   (CLEANUP_CONNECTION before the set is over, also a match found whose session never started),
//   with beforeStageSelect when game 1's setup had not begun yet (its character step or the stage
//   select) and leaving was still free (GameSetup::LeaveIsFree: not once the players had been
//   connected a second, the opponent's name on screen; the server does not rate such a set if no
//   game was played); "opponent_left" when the opponent
//   disconnects or goes silent;
// - then fetches the set's result (GET /v1/ranked/result) for the rating change, which the game
//   reads with GET_RANK.
//
// The server decides the set from both clients' reports (server/crates/common/src/ranked.rs);
// nothing here is trusted beyond being this player's report. Requests run on a worker thread with
// retries (Slippi's reporter tries 5 times with backoff), never on the CPU thread.
//
// The rating is an Elo number on Slippi's scale; there are no rank tiers.

#pragma once

#include <optional>
#include <string>

#include <picojson.h>

#include "Common/CommonTypes.h"

namespace Gprb::Session
{
struct GameResult;
}
namespace Gprb::PeerData
{
enum class QualityCause : u8;
}

namespace Online
{
struct Match;
struct PlayerInfo;

namespace Ranked
{
// The hand-off of a connected match to the session (any mode; only ranked ones are tracked).
// Called before the session starts: its game setup must be in place before game 1.
void OnSessionStart(const Match& match);
// The session did not start after OnSessionStart: nothing of that match is tracked.
void OnSessionStartFailed();
// CPU thread: a game of the session ended with GAME SET (the gameplay session's callback).
void OnGameResult(const Gprb::Session::GameResult& result);
// The opponent disconnected or went silent (GameBridge sees the lobby's disconnected flag).
// `early`: the lobby's, in the set's first seconds (the server does not make it anyone's loss).
void OnPeerGone(bool early);
// The game was aborted for its match quality (the lobby's quality_aborted, with its disconnected;
// Gprb::Session::SetQualityAbort), by either player: the set is reported so, with whose end this
// machine saw it on (`cause`, the lobby's) and `early`. The server makes it the loss of the player
// whose own PC or connection it was, when that is known for a fact and not early; else the set is
// void, nobody rated.
void OnQualityAbort(Gprb::PeerData::QualityCause cause, bool early);
// The set ended in its ping check (GameSetup.h: either player cancelled at a high round trip, or
// left before it was decided): reported as `ping_declined`, which the server voids with nobody
// rated or at fault. No "left" or "opponent left" after it.
void OnPingDeclined();
// The CSS's status line after a set ended early (GameBridge's match state after the cleanup), once:
// Gprb::Session::QUALITY_ABORT_TEXT after OnQualityAbort, DESYNC_CANCEL_TEXT after a set cancelled
// at its last desync (Gprb::Session::SetDesyncLimit); nullptr with none. Cleared by a search and a
// new session.
const char* TakeEndNotice();
// A Ranked set is under way here (Rooms' thread: `game-alive` goes out every
// GameAlive::RANKED_EVERY, for mm's record of whose connection went).
bool InSet();
// A search starts (any mode): the last set's change is no longer shown, also one still on its
// way. Back on the CSS after a cancelled search it read as the cost of cancelling (bug report
// #159).
void OnSearch();
// GP_FETCH_STEP answered with a character step (the CSS shows the opponent's name) or a stage
// step (the game goes to, or is on, the set's stage select): from here leaving is rated.
void OnStageSelect();
// Client::Cleanup(): this player leaves the connection, or the finished set is being closed.
// `found`: the match the search had found, if any (also one not handed off to a session).
void OnCleanup(const Match* found);
// True from the game that decides the set until the cleanup after it.
bool IsSetOver();
// The set's game a session game is, as its result report numbers it (`gameIndex`: a desynced
// game played again keeps its number); the session game itself outside a ranked set.
u32 GameIndexOf(u32 session_game);

// What GET_RANK shows: this player's rating and the change of the last ranked set, until the
// next search.
struct RankInfo
{
  enum class State : u8
  {
    Unknown = 0,  // not logged in, or the rating could not be read
    Fetching = 1,  // a set's result is on its way
    Ready = 2,
  };
  State state = State::Unknown;
  float rating = 0;
  u32 sets_played = 0;
  std::optional<float> change;  // the last set's change, once known
  u8 rank = 0;  // the rank badge (User.h RankBadge): 0 none (placing, or not known)
};
RankInfo GetRankInfo();
// rank-display.json in the launcher's online folder (Settings > Appearance > Show Ranking and
// Settings > Game > Ranked Opponent, changed while the game runs): {"version": 1, "shown": bool,
// "opponent": "Full" | "NameOnly" | "Blind"}, either key alone. Taken into [Online] ShowRank and
// RankedOpponent (Dolphin.ini, which the launcher writes too) and deleted. Rooms' file poll calls
// it.
void PollLauncherFile(const std::string& online_dir);

// What a Ranked set shows of the opponent (the launcher's Ranked Opponent, [Online]
// RankedOpponent; card 2177). Only this player's view: SESSION (the names under the damage, the
// replay's) stays the same on both machines, and the game hides the name there itself.
enum class OpponentView : u8
{
  Full = 0,      // their name, and both players' badges on the stage select
  NameOnly = 1,  // their name; no badge, neither theirs nor this player's
  Blind = 2,     // no badge; their name "????" (BLIND_NAME), "[Hidden]" under their damage
};
OpponentView GetOpponentView();
inline constexpr const char* BLIND_NAME = "????";
// `p`'s name as this player is shown it in the game's lines and on the stage select: BLIND_NAME
// for the opponent of a Ranked match in Blind, else the account's.
std::string ShownName(const Match& match, const PlayerInfo& p);
// The badge (User.h RankBadge, 0 none) the stage select shows for `p`: a Ranked match's held rank
// in Full; this player's own only with Show Ranking on.
u8 ShownBadge(const Match& match, const PlayerInfo& p);
// `p` is a Ranked match's opponent whose name this player does not see (Blind).
bool NameHidden(const Match& match, const PlayerInfo& p);

// JSON for the harness (online_status "ranked").
picojson::object Status();
// Process exit: stops the worker (pending reports are dropped after a short wait).
void Shutdown();
}  // namespace Ranked
}  // namespace Online
