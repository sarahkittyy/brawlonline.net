// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/GameSetup.h"

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdlib>
#include <mutex>
#include <random>

#include <fmt/format.h>
#include <fmt/ranges.h>

#include "Common/Logging/Log.h"
#include "BrawlOnline/Online/GameBuild.h"
#include "BrawlOnline/Rollback/GameplaySession.h"
#include "BrawlOnline/Rollback/PeerData.h"

namespace Online::GameSetup
{
namespace
{
using Clock = std::chrono::steady_clock;
constexpr u16 NO_STAGE = 0xFFFF;
// A player's actions for one game (at most a striking pattern's: 8 steps of up to 8, or the bans
// and the pick); bound what a peer sends.
constexpr size_t MAX_ACTIONS = 64;
// Slippi's GameSetup.h: a step's own time is over GRACE_SECONDS after its timer shows 0, and the
// opponent's WAIT_TIMEOUT_SECONDS after that. Its character steps have 45 s.
constexpr int GRACE_SECONDS = 3;
constexpr int WAIT_TIMEOUT_SECONDS = 15;
constexpr int CHAR_SECONDS = 45;
// Timer ids of the character steps (after the stage steps' indices), and of the ready-up before a
// desynced game starts again.
constexpr int TIMER_WINNER_CHAR = 100;
constexpr int TIMER_LOSER_CHAR = 101;
constexpr int TIMER_RESUME = 102;
constexpr int TIMER_BOTH_CHARS = 103;

// Lock order: never call into Gprb::Session while holding s_mutex (the session calls the stage
// decider with its own lock held).
std::mutex s_mutex;
bool s_active = false;
int s_local = 0;       // this player's side
int s_local_port = 0;  // this player's in-game port
Format s_format;
// Ranked: the set's game 1 starts with both players choosing characters, blind (CharOrder).
bool s_both_pick_first = false;
SetState s_set;
// A room's set: the set's game of the session's game 1, and each side's in-game port.
u32 s_first_game = 1;
std::array<u8, 2> s_side_ports{0, 1};  // each side's first port
std::array<std::vector<u8>, 2> s_members{std::vector<u8>{0}, std::vector<u8>{1}};
// The session host's in-game port: in a set of two-player sides its machine decides which presses
// count (SetFormat.h TakePresses).
int s_host_port = 0;
std::array<std::string, MAX_PORTS> s_names;  // by in-game port (SetPortNames)
// The session's game 1's actions so far, per side (the ticket's: a session started again).
std::array<std::vector<u8>, 2> s_seed;
// The last TakeStepReport.
std::optional<StepReport> s_reported;
u32 s_act_game = 0;
std::vector<u8> s_actions;  // 1v1: this player's actions for s_act_game, in order
// The room's ruleset plays P+'s alternate stages: a pick's held L/R/Z. This player's last pick's
// buttons for s_act_game (published as `gs.l`).
bool s_alternates = false;
u16 s_pick_asl = 0;  // Gprb::Session::AslWord
// Sides of two: this player's presses for s_act_game; on the host, its lists for s_host_game; on
// the others, how many of their presses the host has answered, and when it last dropped one.
std::vector<Press> s_presses;
SharedSteps s_host;
u32 s_host_game = 0;
u32 s_seen_taken = 0;
std::optional<Clock::time_point> s_overruled;
std::string s_last_extra;  // the extra last published
u32 s_timer_game = 0;
int s_timer_step = -1;
Clock::time_point s_timer_start;
u64 s_auto_actions = 0;
bool s_opponent_stalled = false;
// A desynced game starts again (OnGameRestarting): the session game that plays it, 0 none, and
// its stage.
u32 s_resume_game = 0;
u16 s_resume_stage = NO_STAGE;
u16 s_resume_asl = 0;
View s_last_view;  // the last Current() (harness)
// The character clauses (Format::mk_clause, ics_clause): the last game they were logged for, and
// the game's clauses then.
u32 s_mk_logged_game = 0;
Clauses s_mk_clauses;
std::mt19937 s_rng{std::random_device{}()};

// Ranked's ping check (GameSetup.h). The round trip is measured from the first Current() with the
// players connected, for up to PING_MEASURE_SECONDS once a ping has come back (all
// Gprb::Session::PING_CHECK_SAMPLES sooner), PING_GIVE_UP_SECONDS with none (then 0: unknown,
// the other machine's decides). A peer that has not answered PING_ANSWER_SECONDS plus Slippi's
// WAIT_TIMEOUT_SECONDS after the popup opened declined (its game never showed it).
constexpr double PING_CHECK_MS = Gprb::PeerData::QUALITY_PING_MILD_MS;
constexpr double PING_MEASURE_SECONDS = 3;
constexpr double PING_GIVE_UP_SECONDS = 8;
constexpr auto PING_DECLINE_LINGER = std::chrono::milliseconds(1500);
enum class PingResult
{
  Pending,   // measuring, or asking both players
  Clear,     // under the abort's round trip: no question
  Play,      // both chose to play
  Declined,  // either cancelled (or did not answer)
};
struct PingCheck
{
  bool on = false;  // Ranked's set
  Clock::time_point connected_at;  // the set began (the players are connected)
  std::optional<bool> lost_link_ends_it;  // LostLinkEndsPingCheck's answer, once asked
  bool started = false;
  Clock::time_point since;    // measuring since
  int own_ms = -1;            // this machine's, published (0: none measured)
  int ms = -1;                // the set's (both known)
  Clock::time_point open_at;  // the popup opened (ms at PING_CHECK_MS or more)
  PingAnswer answer = PingAnswer::None;  // this player's
  bool timed_out = false;     // this player did not answer in time
  PingResult result = PingResult::Pending;
  Clock::time_point decided_at;
  std::string end_text;  // a decline's line
  bool end_taken = false;
};
PingCheck s_ping;

// gmCharacterKind -> the name the game shows (P+ v3.2's roster), else the running build's own
// (a BrawlEx mod's, read from its card: GameBuild::CharacterName), else "a character".
std::string CharName(u8 kind)
{
  switch (kind)
  {
  case 0x00: return "Mario";
  case 0x01: return "Donkey Kong";
  case 0x02: return "Link";
  case 0x03: return "Samus";
  case 0x04: return "Zero Suit Samus";
  case 0x05: return "Yoshi";
  case 0x06: return "Kirby";
  case 0x07: return "Fox";
  case 0x08: return "Pikachu";
  case 0x09: return "Luigi";
  case 0x0A: return "Captain Falcon";
  case 0x0B: return "Ness";
  case 0x0C: return "Bowser";
  case 0x0D: return "Peach";
  case 0x0E: return "Zelda";
  case 0x0F: return "Sheik";
  case 0x10: case 0x11: return "Ice Climbers";
  case 0x13: return "Marth";
  case 0x14: return "Mr. Game & Watch";
  case 0x15: return "Falco";
  case 0x16: return "Ganondorf";
  case 0x17: return "Wario";
  case 0x18: return "Meta Knight";
  case 0x19: return "Pit";
  case 0x1A: return "Olimar";
  case 0x1B: return "Lucas";
  case 0x1C: return "Diddy Kong";
  case 0x1D: case 0x1F: case 0x21: return "Pokemon Trainer";
  case 0x1E: return "Charizard";
  case 0x20: return "Squirtle";
  case 0x22: return "Ivysaur";
  case 0x23: return "King Dedede";
  case 0x24: return "Lucario";
  case 0x25: return "Ike";
  case 0x26: return "R.O.B.";
  case 0x27: return "Jigglypuff";
  case 0x28: return "Toon Link";
  case 0x29: return "Wolf";
  case 0x2A: return "Snake";
  case 0x2B: return "Sonic";
  case 0x32: return "Roy";
  case 0x33: return "Mewtwo";
  case 0x35: return "Knuckles";
  default: break;
  }
  std::string name = GameBuild::CharacterName(kind);
  return name.empty() ? "a character" : name;
}

using Extras = std::array<picojson::object, MAX_PORTS>;

// Every port's extra (Gprb::Session::GetPlayerExtra: what that player's machine sends; {} for
// this player). Called without s_mutex.
Extras PlayerExtras()
{
  Extras out;
  for (int p = 0; p < MAX_PORTS; ++p)
    out[p] = Gprb::Session::GetPlayerExtra(p);
  return out;
}

// The extra's `gs` for the session's `game`, or nullptr.
const picojson::object* GsOf(const picojson::object& extra, u32 game)
{
  const auto gs = extra.find("gs");
  if (gs == extra.end() || !gs->second.is<picojson::object>())
    return nullptr;
  const auto& o = gs->second.get<picojson::object>();
  const auto g = o.find("g");
  if (g == o.end() || !g->second.is<double>() || g->second.get<double>() != static_cast<double>(game))
    return nullptr;
  return &o;
}

// A list of stage kinds (1-255), at most MAX_ACTIONS; anything else ends it.
std::vector<u8> KindsFrom(const picojson::value* v)
{
  std::vector<u8> out;
  if (!v || !v->is<picojson::array>())
    return out;
  for (const auto& x : v->get<picojson::array>())
  {
    if (out.size() >= MAX_ACTIONS || !x.is<double>())
      break;
    const double d = x.get<double>();
    if (!(d >= 1 && d <= 0xFF && d == static_cast<double>(static_cast<int>(d))))
      break;
    out.push_back(static_cast<u8>(d));
  }
  return out;
}

const picojson::value* Field(const picojson::object& o, const char* key)
{
  const auto it = o.find(key);
  return it == o.end() ? nullptr : &it->second;
}

// 1v1: the player's own actions (`gs.a`).
std::vector<u8> ActionsFrom(const picojson::object& extra, u32 game)
{
  const picojson::object* gs = GsOf(extra, game);
  return gs ? KindsFrom(Field(*gs, "a")) : std::vector<u8>{};
}

// Sides of two: the player's presses (`gs.p`: step, stage, step, stage...).
std::vector<Press> PressesFrom(const picojson::object& extra, u32 game)
{
  std::vector<Press> out;
  const picojson::object* gs = GsOf(extra, game);
  const picojson::value* p = gs ? Field(*gs, "p") : nullptr;
  if (!p || !p->is<picojson::array>())
    return out;
  const auto& arr = p->get<picojson::array>();
  for (size_t i = 0; i + 1 < arr.size() && out.size() < MAX_ACTIONS; i += 2)
  {
    if (!arr[i].is<double>() || !arr[i + 1].is<double>())
      break;
    const double step = arr[i].get<double>(), kind = arr[i + 1].get<double>();
    if (step < 0 || step > 63 || kind < 1 || kind > 0xFF)
      break;
    out.push_back({static_cast<u8>(step), static_cast<u8>(kind)});
  }
  return out;
}

// Sides of two: the host's lists (`gs.h`) and how many presses of each port it took (`gs.n`).
std::optional<SharedSteps> HostStepsFrom(const picojson::object& extra, u32 game)
{
  const picojson::object* gs = GsOf(extra, game);
  const picojson::value* h = gs ? Field(*gs, "h") : nullptr;
  const picojson::value* n = gs ? Field(*gs, "n") : nullptr;
  if (!h || !h->is<picojson::array>() || h->get<picojson::array>().size() != 2 || !n ||
      !n->is<picojson::array>() || n->get<picojson::array>().size() != MAX_PORTS)
  {
    return std::nullopt;
  }
  SharedSteps out;
  for (int side = 0; side < 2; ++side)
    out.actions[side] = KindsFrom(&h->get<picojson::array>()[side]);
  for (int p = 0; p < MAX_PORTS; ++p)
  {
    const picojson::value& x = n->get<picojson::array>()[p];
    out.taken[p] = x.is<double>() && x.get<double>() >= 0 && x.get<double>() <= MAX_ACTIONS ?
                       static_cast<u32>(x.get<double>()) :
                       0;
  }
  return out;
}

// Under s_mutex: each side has two players (2v2): either teammate strikes, bans and picks, and the
// session host's machine decides which presses count (SetFormat.h).
bool Shared()
{
  return s_members[0].size() > 1 || s_members[1].size() > 1;
}

bool IsHost()
{
  return s_local_port == s_host_port;
}

using Locks = std::array<std::optional<Gprb::Session::LockIn>, MAX_PORTS>;

// Every port's lock-in. Called without s_mutex.
Locks PlayerLocks()
{
  Locks out;
  for (int p = 0; p < MAX_PORTS; ++p)
    out[p] = Gprb::Session::GetPlayerLock(p);
  return out;
}

// Under s_mutex: the character clauses of the session's `game` (SetFormat.h CharacterClauses:
// none without them); nullopt while a player's character for the
// game is not known yet, when the stage steps wait. Every machine has the same lock-ins, so every
// machine finds the same steps. A player's character is their lock-in for the game (the
// characters come before the stages: a room's game 1 readied with them, games 2+ chose them in
// the character step); after a draw the last game's, which are kept (the CSS locks in again only
// once the stage is decided). A team with a Meta Knight is a Meta Knight side.
std::optional<Clauses> GameClauses(u32 game, const Locks& locks)
{
  if (!s_format.mk_clause && !s_format.ics_clause)
    return Clauses{};
  std::array<std::vector<u8>, 2> chars;
  for (int side = 0; side < 2; ++side)
  {
    for (const u8 port : s_members[side])
    {
      if (port >= MAX_PORTS || !locks[port] || locks[port]->char_kind == 0xFF)
        return std::nullopt;
      const Gprb::Session::LockIn& l = *locks[port];
      const bool this_game = l.ready && l.game == game;
      const bool kept = s_set.last_winner == 0xFE && l.game + 1 == game;
      if (!this_game && !kept)
        return std::nullopt;
      chars[side].push_back(l.char_kind);
    }
  }
  return CharacterClauses(s_format, chars);
}

// Under s_mutex: the session's `game` is the one this player acts in (its own actions start over;
// 1v1: from the ticket's for the session's first game). True when they changed.
bool EnterGame(u32 game)
{
  if (s_act_game == game)
    return false;
  s_act_game = game;
  s_actions = game == 1 && !Shared() ? s_seed[s_local] : std::vector<u8>{};
  s_pick_asl = 0;
  s_presses.clear();
  s_seen_taken = 0;
  s_overruled.reset();
  return true;
}

// Under s_mutex, host of a set of two-player sides: takes every player's new presses for `game`
// (`clauses`: GameClauses'; none yet: the presses wait).
void HostTake(u32 game, const Extras& extras, std::optional<Clauses> clauses)
{
  if (s_host_game != game)
  {
    s_host_game = game;
    s_host = {};
    if (game == 1)
      s_host.actions = s_seed;
  }
  if (!clauses)
    return;
  std::array<std::vector<Press>, MAX_PORTS> presses;
  std::array<int, MAX_PORTS> side_of{-1, -1, -1, -1};
  for (int side = 0; side < 2; ++side)
  {
    for (const u8 p : s_members[side])
    {
      if (p < MAX_PORTS)
        side_of[p] = side;
    }
  }
  for (int p = 0; p < MAX_PORTS; ++p)
  {
    presses[p] = p == s_local_port ? (s_act_game == game ? s_presses : std::vector<Press>{}) :
                                     PressesFrom(extras[p], game);
  }
  for (const auto& [port, press] :
       TakePresses(s_format, s_set, s_first_game - 1 + game, side_of, presses, s_host, *clauses))
  {
    INFO_LOG_FMT(NETPLAY, "GameSetup: game {}: P{}'s {:#x} for step {} dropped", game, port + 1,
                 press.stage, press.step);
    if (port == s_local_port)
      s_overruled = Clock::now();
  }
}

// Under s_mutex: side `side`'s actions in the session's `game` (1v1): this player's own for its
// side, else what the other player's machine sends; the session's first game has at least the
// ticket's.
std::vector<u8> SideActions(int side, u32 game, const Extras& extras)
{
  std::vector<u8> a = side == s_local ? (s_act_game == game ? s_actions : std::vector<u8>{}) :
                                        ActionsFrom(extras[s_side_ports[side]], game);
  if (game == 1 && s_seed[side].size() > a.size())
    a = s_seed[side];
  return a;
}

// Under s_mutex: the lists every machine plays for the session's `game`: 1v1 each player's own;
// sides of two the host's (the host takes the new presses first; `clauses` as HostTake's).
std::array<std::vector<u8>, 2> SideLists(u32 game, const Extras& extras, std::optional<Clauses> clauses)
{
  if (!Shared())
    return {SideActions(0, game, extras), SideActions(1, game, extras)};
  std::array<std::vector<u8>, 2> lists;
  if (IsHost())
  {
    HostTake(game, extras, clauses);
    lists = s_host.actions;
  }
  else if (const auto h = HostStepsFrom(extras[s_host_port], game))
  {
    lists = h->actions;
  }
  for (int side = 0; side < 2 && game == 1; ++side)
  {
    if (s_seed[side].size() > lists[side].size())
      lists[side] = s_seed[side];
  }
  return lists;
}

// Under s_mutex: what this player shows: the lists played, and (sides of two, not the host) its
// own presses the host has not answered yet on top. A press the host answered without playing
// its stage was overruled (the partner was first): noted for the status line.
std::array<std::vector<u8>, 2> ShownLists(u32 game, const Extras& extras, Clauses clauses)
{
  std::array<std::vector<u8>, 2> lists = SideLists(game, extras, clauses);
  if (!Shared() || IsHost() || s_act_game != game)
    return lists;
  const auto h = HostStepsFrom(extras[s_host_port], game);
  const u32 taken = std::min<u32>(h ? h->taken[s_local_port] : 0, static_cast<u32>(s_presses.size()));
  for (u32 i = s_seen_taken; i < taken; ++i)
  {
    const auto& mine = lists[s_local];
    if (std::find(mine.begin(), mine.end(), s_presses[i].stage) == mine.end())
    {
      s_overruled = Clock::now();
      INFO_LOG_FMT(NETPLAY, "GameSetup: game {}: our {:#x} for step {} was overruled", game,
                   s_presses[i].stage, s_presses[i].step);
    }
  }
  s_seen_taken = std::max(s_seen_taken, taken);
  const std::vector<Press> pending(s_presses.begin() + taken, s_presses.end());
  return WithPending(s_format, s_set, s_first_game - 1 + game, s_local, lists, pending, clauses);
}

// Under s_mutex. The steps of the session's `game` as played (SetFormat.cpp): the set's game
// number decides striking and the first striker; `clauses` are the character clauses
// (GameClauses).
Steps Evaluate(u32 game, const Extras& extras, Clauses clauses)
{
  const auto lists = SideLists(game, extras, clauses);
  return EvaluateSteps(s_format, s_set, s_first_game - 1 + game, {&lists[0], &lists[1]}, clauses);
}

// Under s_mutex. The steps as this player shows them (its pending presses included).
Steps EvaluateShown(u32 game, const Extras& extras, Clauses clauses)
{
  const auto lists = ShownLists(game, extras, clauses);
  return EvaluateSteps(s_format, s_set, s_first_game - 1 + game, {&lists[0], &lists[1]}, clauses);
}

picojson::value KindsJson(const std::vector<u8>& kinds)
{
  picojson::array a;
  for (const u8 k : kinds)
    a.emplace_back(static_cast<double>(k));
  return picojson::value(a);
}

// Under s_mutex: this player's extra for `game` when it changed since the last one published.
// 1v1: `gs.a`, its actions. Sides of two: `gs.p`, its presses; the host also `gs.h` (the lists
// played) and `gs.n` (the presses it took per port).
std::optional<picojson::object> ToPublish(u32 game)
{
  picojson::object gs;
  gs["g"] = picojson::value(static_cast<double>(game));
  // `l`: the pick's asl byte; `lh`: the buttons above it (Gprb::Session::AslWord), which a peer
  // from before ignores (only the host's setup plays them, GameplaySession.h).
  if (s_act_game == game && s_pick_asl)
    gs["l"] = picojson::value(static_cast<double>(Gprb::Session::AslLow(s_pick_asl)));
  if (s_act_game == game && Gprb::Session::AslHigh(s_pick_asl))
    gs["lh"] = picojson::value(static_cast<double>(Gprb::Session::AslHigh(s_pick_asl)));
  if (!Shared())
  {
    gs["a"] = KindsJson(s_act_game == game ? s_actions : std::vector<u8>{});
  }
  else
  {
    picojson::array p;
    for (const Press& x : s_act_game == game ? s_presses : std::vector<Press>{})
    {
      p.emplace_back(static_cast<double>(x.step));
      p.emplace_back(static_cast<double>(x.stage));
    }
    gs["p"] = picojson::value(p);
    if (IsHost() && s_host_game == game)
    {
      gs["h"] = picojson::value(picojson::array{KindsJson(s_host.actions[0]), KindsJson(s_host.actions[1])});
      picojson::array n;
      for (const u32 t : s_host.taken)
        n.emplace_back(static_cast<double>(t));
      gs["n"] = picojson::value(n);
    }
  }
  picojson::object o;
  o["gs"] = picojson::value(gs);
  if (s_ping.on && s_ping.own_ms >= 0)
  {
    picojson::object pg;
    pg["r"] = picojson::value(static_cast<double>(s_ping.own_ms));
    pg["a"] = picojson::value(static_cast<double>(s_ping.answer));
    o["pg"] = picojson::value(pg);
  }
  std::string text = picojson::value(o).serialize();
  if (text == s_last_extra)
    return std::nullopt;
  s_last_extra = std::move(text);
  return o;
}

// Under s_mutex.
bool SetOver()
{
  return GameSetup::SetOver(s_format, s_set);
}

// Under s_mutex: whole seconds since timer `step` of `game` started on this machine (it starts
// the first time it is asked for).
int Elapsed(u32 game, int step)
{
  if (s_timer_game != game || s_timer_step != step)
  {
    s_timer_game = game;
    s_timer_step = step;
    s_timer_start = Clock::now();
  }
  return static_cast<int>(
      std::chrono::duration_cast<std::chrono::seconds>(Clock::now() - s_timer_start).count());
}

// Under s_mutex: the seconds a timer of `seconds` shows after `elapsed`; notes an opponent's step
// that ran out long ago.
u8 TimerShown(int seconds, int elapsed, bool mine)
{
  if (!mine && elapsed > seconds + GRACE_SECONDS + WAIT_TIMEOUT_SECONDS && !s_opponent_stalled)
  {
    s_opponent_stalled = true;
    WARN_LOG_FMT(NETPLAY, "GameSetup: the opponent's step ran out {} s ago", elapsed - seconds);
  }
  return static_cast<u8>(std::clamp(seconds - elapsed, 0, 99));
}

// The distinct stage kinds of a list that a stage step can use.
size_t Usable(const std::vector<u16>& list)
{
  std::vector<u16> seen;
  for (const u16 k : list)
  {
    if (k != 0 && k <= 0xFF && std::find(seen.begin(), seen.end(), k) == seen.end())
      seen.push_back(k);
  }
  return seen.size();
}

// Under s_mutex: side `side`'s players by name ("alice", "alice & bo"), "" when not known.
std::string SideNames(int side)
{
  std::string out;
  for (const u8 p : s_members[side])
  {
    if (p >= MAX_PORTS || s_names[p].empty())
      return "";
    out += (out.empty() ? "" : " & ") + s_names[p];
  }
  return out;
}

// Under s_mutex: every player of `side` is locked in for the session's `game`.
bool SideLocked(int side, u32 game, const Locks& locks)
{
  for (const u8 p : s_members[side])
  {
    if (p >= MAX_PORTS)
      return false;
    const auto& l = locks[p];
    if (!l || !l->ready || l->game != game || l->char_kind == 0xFF)
      return false;
  }
  return true;
}

// How the session's `game` chooses its characters, before its stages (P+ is character first, the
// user's, 2026-10-19).
enum class CharOrder
{
  None,         // chosen before (a room's game 1, readied on the room's CSS), or kept (a draw)
  WinnerFirst,  // after a win: the winner's side, then the loser's, seeing it (Slippi's order)
  Together,     // Ranked's game 1: both at once, blind, once the opponent's name shows
};

// Under s_mutex.
CharOrder CharOrderOf(u32 game)
{
  const u32 set_game = s_first_game - 1 + game;
  if (s_format.strike_every_game)
    return CharOrder::None;
  if (set_game > 1 && s_set.last_winner <= 1)
    return CharOrder::WinnerFirst;
  if (s_both_pick_first && set_game <= 1 && s_set.last_winner == 0xFF)
    return CharOrder::Together;
  return CharOrder::None;
}

// Under s_mutex: the session's `game` still waits for characters before its stage steps.
bool CharsPending(u32 game, const Locks& locks)
{
  return CharOrderOf(game) != CharOrder::None &&
         !(SideLocked(0, game, locks) && SideLocked(1, game, locks));
}


// A player's alternate-stage buttons on their pick of `game` (`gs.l` and `gs.lh`; 0: none).
u16 AslFrom(const picojson::object& extra, u32 game)
{
  const picojson::object* gs = GsOf(extra, game);
  const auto byte = [gs](const char* key) -> u8 {
    const picojson::value* v = gs ? Field(*gs, key) : nullptr;
    return v && v->is<double>() && v->get<double>() >= 0 && v->get<double>() <= 0xFF ?
               static_cast<u8>(v->get<double>()) :
               0;
  };
  return Gprb::Session::AslWord(byte("l"), byte("lh"));
}

// Under s_mutex: the alternate-stage buttons of the pick that decided `e`'s stage: the picking
// side's player's (sides of two: the teammate whose press of it the host took); 0 without
// alternate stages or without a pick (a struck game 1).
u16 PickAsl(u32 game, const Extras& extras, const Steps& e)
{
  if (!s_alternates)
    return 0;
  int pick_idx = -1;
  for (size_t i = 0; i < e.steps.size(); ++i)
  {
    if (e.steps[i].type == StepType::Pick)
      pick_idx = static_cast<int>(i);
  }
  if (pick_idx < 0)
    return 0;
  const int side = e.steps[pick_idx].player;
  if (side < 0 || side > 1)
    return 0;
  for (const u8 port : s_members[side])
  {
    if (port >= MAX_PORTS)
      continue;
    const bool local = port == s_local_port;
    if (Shared())
    {
      const Press made{static_cast<u8>(pick_idx), static_cast<u8>(e.stage)};
      const std::vector<Press> presses = local ? (s_act_game == game ? s_presses : std::vector<Press>{}) :
                                                 PressesFrom(extras[port], game);
      if (std::find(presses.begin(), presses.end(), made) == presses.end())
        continue;
    }
    return local ? (s_act_game == game ? s_pick_asl : 0) : AslFrom(extras[port], game);
  }
  return 0;
}

// The other player's ping check as its extra says (`pg`: {r: its round trip in ms, 0 none
// measured; a: its PingAnswer}); ms -1 while it has not sent one. Another machine's bytes: checked.
struct PeerPing
{
  int ms = -1;
  PingAnswer answer = PingAnswer::None;
};
PeerPing PeerPingFrom(const picojson::object& extra)
{
  PeerPing out;
  const auto pg = extra.find("pg");
  if (pg == extra.end() || !pg->second.is<picojson::object>())
    return out;
  const auto& o = pg->second.get<picojson::object>();
  const picojson::value* r = Field(o, "r");
  const picojson::value* a = Field(o, "a");
  if (r && r->is<double>() && r->get<double>() >= 0 && r->get<double>() <= 9999)
    out.ms = static_cast<int>(r->get<double>());
  if (a && a->is<double>() && (a->get<double>() == 1 || a->get<double>() == 2))
    out.answer = static_cast<PingAnswer>(static_cast<int>(a->get<double>()));
  return out;
}

double SecondsSince(Clock::time_point t)
{
  return std::chrono::duration<double>(Clock::now() - t).count();
}

// Under s_mutex: Ranked's ping check before the session's `game` (GameSetup.h). True while it holds
// the set's steps back, with `v` filled in for it; `*play` when both players have just chosen to
// play (the caller tells the session, without s_mutex). `link`: this machine's measurement.
bool PingCheckHolds(u32 game, const Extras& extras, const Gprb::Session::LinkRoundTrip& link, View& v,
                    bool* play)
{
  PingCheck& pc = s_ping;
  if (!pc.on || game != 1 || pc.result == PingResult::Clear || pc.result == PingResult::Play)
    return false;
  if (!pc.started)
  {
    pc.started = true;
    pc.since = Clock::now();
  }
  const std::string peer_name = SideNames(1 - s_local);
  if (pc.own_ms < 0)
  {
    const double waited = SecondsSince(pc.since);
    if (link.samples >= Gprb::Session::PING_CHECK_SAMPLES ||
        (link.samples >= 1 && waited >= PING_MEASURE_SECONDS) || waited >= PING_GIVE_UP_SECONDS)
    {
      // Tests: PPR_PING_CHECK_TEST_MS=<ms> is this machine's round trip.
      static const char* test_ms = std::getenv("PPR_PING_CHECK_TEST_MS");
      const double game_rtt =
          test_ms ? std::strtod(test_ms, nullptr) :
          link.samples && link.median_ms >= 0 ? Gprb::Session::GameRoundTrip(link.median_ms) : 0.0;
      pc.own_ms = std::clamp(static_cast<int>(std::lround(game_rtt)), 0, 9999);
      NOTICE_LOG_FMT(NETPLAY, "GameSetup: ping check: our round trip {} ms ({} ping(s), median {:.0f} "
                              "ms, after {:.1f} s){}",
                     pc.own_ms, link.samples, link.median_ms, waited, test_ms ? " (test)" : "");
    }
  }
  const PeerPing peer = PeerPingFrom(extras[s_side_ports[1 - s_local]]);
  if (pc.ms < 0 && pc.own_ms >= 0 && peer.ms >= 0)
  {
    pc.ms = std::max(pc.own_ms, peer.ms);
    if (pc.ms < PING_CHECK_MS)
    {
      pc.result = PingResult::Clear;
      NOTICE_LOG_FMT(NETPLAY, "GameSetup: ping check: {} ms (ours {}, theirs {}): playing", pc.ms,
                     pc.own_ms, peer.ms);
      return false;
    }
    pc.open_at = Clock::now();
    NOTICE_LOG_FMT(NETPLAY, "GameSetup: ping check: {} ms (ours {}, theirs {}): asking both players",
                   pc.ms, pc.own_ms, peer.ms);
  }
  v.type = StepType::PingCheck;
  v.may_lock = false;
  if (pc.ms < 0)
  {
    // (No name here: it comes with the character step.)
    v.text = "Checking the connection...";
    return true;
  }
  const double elapsed = SecondsSince(pc.open_at);
  if (pc.answer == PingAnswer::None && elapsed >= PING_ANSWER_SECONDS)
  {
    pc.answer = PingAnswer::Cancel;
    pc.timed_out = true;
    NOTICE_LOG_FMT(NETPLAY, "GameSetup: ping check: no answer in {} s: cancelled",
                   PING_ANSWER_SECONDS);
  }
  const bool peer_stuck =
      peer.answer == PingAnswer::None && elapsed >= PING_ANSWER_SECONDS + WAIT_TIMEOUT_SECONDS;
  const std::string who = peer_name.empty() ? "Opponent" : peer_name;
  if (pc.result == PingResult::Pending)
  {
    if (pc.answer == PingAnswer::Cancel || peer.answer == PingAnswer::Cancel || peer_stuck)
    {
      pc.result = PingResult::Declined;
      pc.decided_at = Clock::now();
      if (pc.answer == PingAnswer::Cancel)
        pc.end_text = pc.timed_out ? fmt::format("No answer: not played at {} ms", pc.ms) :
                                     fmt::format("You cancelled ({} ms ping)", pc.ms);
      else if (peer.answer == PingAnswer::Cancel)
        pc.end_text = fmt::format("{} chose not to play at {} ms", who, pc.ms);
      else
        pc.end_text = fmt::format("{} did not answer", who);
      NOTICE_LOG_FMT(NETPLAY, "GameSetup: ping check: declined ({}; ours {}, theirs {})",
                     pc.end_text, static_cast<int>(pc.answer), static_cast<int>(peer.answer));
    }
    else if (pc.answer == PingAnswer::Play && peer.answer == PingAnswer::Play)
    {
      pc.result = PingResult::Play;
      *play = true;
      NOTICE_LOG_FMT(NETPLAY, "GameSetup: ping check: both play at {} ms", pc.ms);
      return false;
    }
  }
  v.ping_ms = static_cast<u16>(std::min(pc.ms, 0xFFFF));
  v.my_answer = static_cast<u8>(pc.answer);
  v.peer_answer = static_cast<u8>(peer.answer);
  v.my_turn = pc.answer == PingAnswer::None && pc.result == PingResult::Pending;
  v.seconds = static_cast<u8>(std::clamp(PING_ANSWER_SECONDS - static_cast<int>(elapsed), 0, 99));
  if (pc.result == PingResult::Declined)
    v.text = pc.end_text;
  else if (v.my_turn)
    v.text = fmt::format("High ping: {} ms - Play anyway? ({})", pc.ms, v.seconds);
  else
    v.text = fmt::format("Waiting for {} ({})", peer_name.empty() ? "opponent" : peer_name, v.seconds);
  return true;
}

Gprb::Session::StageDecision Decide(u32 game)
{
  // Called by the session with its lock held: read the players' extras first, then take ours.
  const Extras extras = PlayerExtras();
  const Locks locks = PlayerLocks();
  std::lock_guard lk(s_mutex);
  Gprb::Session::StageDecision d;
  if (!s_active)
    return d;
  d.applies = true;
  if (SetOver())
  {
    // The set is decided: no game after it (the connection closes on the CSS).
    d.wait = true;
    return d;
  }
  if (s_resume_game == game)
  {
    // A desynced game played again: its stage.
    d.stage = s_resume_stage;
    d.asl = s_resume_asl;
    return d;
  }
  const std::optional<Clauses> clauses = GameClauses(game, locks);
  if (!clauses)
  {
    d.wait = true;
    return d;
  }
  const Steps e = Evaluate(game, extras, *clauses);
  if (e.step_idx >= 0 || e.stage == NO_STAGE)
  {
    d.wait = true;
    return d;
  }
  d.stage = e.stage;
  d.asl = PickAsl(game, extras, e);
  return d;
}
}  // namespace

const std::vector<u16>& DefaultStarters()
{
  static const std::vector<u16> starters{0x01, 0x02, 0x21, 0x2D, 0x2E};
  return starters;
}

namespace
{
// Whether this is Project+ itself (or a build not known yet), whose stage numbers P+'s own lists
// are. A mod's numbers are its own: P+'s starters are other stages there (vBrawl's 0x09 is
// Pirate Ship), so a mod never falls back to them.
bool PPlusStages()
{
  const std::string key = Online::GameBuild::Key();
  return key.empty() || key.rfind("Project+:", 0) == 0;
}

// A mod's lists when the server's cannot be played as they are (fewer than five starters its
// stage select has, too few counterpicks): its own stages, the starters first and topped up to
// five from the counterpicks, every one of them to counterpick. nullopt: fewer than five stages.
// mm checks every build's lists against its stage select (server/config/games.json
// `stageSelect`), so this is only for a list with a stage the build has not.
std::optional<Format> OwnFallback(const std::vector<u16>& starters,
                                  const std::vector<u16>& counterpicks)
{
  std::vector<u16> all;
  for (const auto* list : {&starters, &counterpicks})
  {
    for (const u16 k : *list)
    {
      if (k != 0 && k <= 0xFF && std::find(all.begin(), all.end(), k) == all.end())
        all.push_back(k);
    }
  }
  if (all.size() < 5)
    return std::nullopt;
  const bool five = starters.size() == 5 && Usable(starters) == 5;
  return RankedFormat(five ? starters : std::vector<u16>(all.begin(), all.begin() + 5),
                      Usable(counterpicks) >= 4 ? counterpicks : all);
}
}  // namespace

void Begin(int local_port, std::vector<u16> starters, std::vector<u16> counterpicks, bool mk_clause,
           bool ics_clause, bool mk_ics_strikes, std::optional<u8> bans)
{
  // Striking 1-2-1 leaves one of exactly five; a game 2+ needs a stage after the two bans and
  // Dave's rule. Both machines get the same lists from the server, so both fall back alike.
  if (!PPlusStages() &&
      (starters.size() != 5 || Usable(starters) != 5 || Usable(counterpicks) < 4))
  {
    const auto own = OwnFallback(starters, counterpicks);
    if (!own)
    {
      ERROR_LOG_FMT(NETPLAY,
                    "GameSetup: {} starters and {} counterpicks from the server for {}: no set",
                    starters.size(), counterpicks.size(), Online::GameBuild::Key());
      End();
      return;
    }
    WARN_LOG_FMT(NETPLAY,
                 "GameSetup: {} starters and {} counterpicks from the server; the build's own {} "
                 "and {}",
                 starters.size(), counterpicks.size(), fmt::join(own->starters, ","),
                 fmt::join(own->counterpicks, ","));
    starters = own->starters;
    counterpicks = own->counterpicks;
  }
  if (!starters.empty() && (starters.size() != 5 || Usable(starters) != 5))
  {
    WARN_LOG_FMT(NETPLAY, "GameSetup: {} starters from the server; using P+'s five",
                 starters.size());
    starters.clear();
  }
  if (!counterpicks.empty() && Usable(counterpicks) < 4)
  {
    WARN_LOG_FMT(NETPLAY, "GameSetup: {} counterpick stages from the server; using P+'s list",
                 counterpicks.size());
    counterpicks.clear();
  }
  Format format = RankedFormat(starters.empty() ? DefaultStarters() : std::move(starters),
                               counterpicks.empty() ? Gprb::Session::DefaultStages() :
                                                      std::move(counterpicks));
  format.mk_clause = mk_clause;
  format.ics_clause = ics_clause;
  format.mk_ics_strikes = mk_ics_strikes;
  if (bans)
    format.bans = *bans;
  Begin(local_port, std::move(format));
  std::lock_guard lk(s_mutex);
  s_both_pick_first = true;
  s_ping.on = true;
  s_ping.connected_at = Clock::now();
}

void Begin(int local_port, const SetTicket& ticket, int host_port, bool alternate_stages)
{
  const int side =
      std::find(ticket.members[1].begin(), ticket.members[1].end(), local_port) != ticket.members[1].end() ? 1 : 0;
  Begin(side, ticket.format);
  std::lock_guard lk(s_mutex);
  s_local_port = local_port;
  s_set = ticket.state;
  s_first_game = ticket.first_game;
  s_side_ports = ticket.side_ports;
  s_members = ticket.members;
  s_seed = ticket.actions;
  s_host_port = host_port;
  s_alternates = alternate_stages;
  NOTICE_LOG_FMT(NETPLAY,
                 "GameSetup: from the set's game {} ({}-{}), sides on ports {} and {}, {} and {} "
                 "steps made{}{}",
                 s_first_game, s_set.wins[0], s_set.wins[1], fmt::join(s_members[0], "+"),
                 fmt::join(s_members[1], "+"), s_seed[0].size(), s_seed[1].size(),
                 Shared() ? fmt::format(", either teammate presses, P{} decides", host_port + 1) : "",
                 alternate_stages ? ", alternate stages on" : "");
}

void SetPortNames(const std::array<std::string, MAX_PORTS>& names)
{
  std::lock_guard lk(s_mutex);
  s_names = names;
}

u32 SetGameOf(u32 session_game)
{
  std::lock_guard lk(s_mutex);
  return s_first_game - 1 + session_game;
}

std::optional<u8> SideOfPort(u8 port)
{
  std::lock_guard lk(s_mutex);
  if (port == 0xFE)
    return port;
  for (u8 side = 0; side < 2; ++side)
  {
    if (std::find(s_members[side].begin(), s_members[side].end(), port) != s_members[side].end())
      return side;
  }
  return std::nullopt;
}

std::optional<StepReport> TakeStepReport()
{
  const Gprb::Session::Lobby lobby = Gprb::Session::GetLobby();
  const Extras extras = PlayerExtras();
  const Locks locks = PlayerLocks();
  std::lock_guard lk(s_mutex);
  if (!s_active || s_format.best_of == 0 || !lobby.active || SetOver())
    return std::nullopt;
  StepReport r;
  r.set_game = s_first_game - 1 + lobby.game;
  r.actions = SideLists(lobby.game, extras, GameClauses(lobby.game, locks));
  r.match_started = lobby.in_match;
  if (s_reported && s_reported->set_game == r.set_game && s_reported->actions == r.actions &&
      s_reported->match_started == r.match_started)
  {
    return std::nullopt;
  }
  s_reported = r;
  return r;
}

bool SetDone()
{
  std::lock_guard lk(s_mutex);
  return !s_active || SetOver();
}

void Begin(int local_port, Format format)
{
  const bool mk_clause = format.mk_clause;  // (kept by a fallback below)
  const bool ics_clause = format.ics_clause;
  const bool mk_ics_strikes = format.mk_ics_strikes;
  if (const auto why = CheckFormat(format))
  {
    WARN_LOG_FMT(NETPLAY, "GameSetup: the set's format cannot be played ({}); Ranked's instead",
                 *why);
    if (PPlusStages())
    {
      format = RankedFormat(DefaultStarters(), Gprb::Session::DefaultStages());
    }
    else if (auto own = OwnFallback(format.starters, format.counterpicks))
    {
      format = std::move(*own);
    }
    else
    {
      ERROR_LOG_FMT(NETPLAY, "GameSetup: no stages of {} to play a set on", Online::GameBuild::Key());
      End();
      return;
    }
  }
  format.mk_clause = mk_clause;
  format.ics_clause = ics_clause;
  format.mk_ics_strikes = mk_ics_strikes;
  const int best_of = format.best_of;
  {
    std::lock_guard lk(s_mutex);
    s_active = true;
    s_local = local_port == 1 ? 1 : 0;
    s_local_port = s_local;
    s_format = std::move(format);
    s_both_pick_first = false;
    s_set = SetState{};
    s_first_game = 1;
    s_side_ports = {0, 1};
    s_members = {std::vector<u8>{0}, std::vector<u8>{1}};
    s_host_port = 0;
    s_names = {};
    s_seed = {};
    s_reported.reset();
    s_act_game = 0;
    s_actions.clear();
    s_presses.clear();
    s_host = {};
    s_host_game = 0;
    s_seen_taken = 0;
    s_overruled.reset();
    s_last_extra.clear();
    s_timer_step = -1;
    s_auto_actions = 0;
    s_opponent_stalled = false;
    s_resume_game = 0;
    s_resume_stage = NO_STAGE;
    s_resume_asl = 0;
    s_alternates = false;
    s_pick_asl = 0;
    s_ping = PingCheck{};
    s_mk_logged_game = 0;
    s_mk_clauses = {};
  }
  Gprb::Session::SetLocalExtra({});
  Gprb::Session::SetStageDecider(Decide);
  NOTICE_LOG_FMT(NETPLAY, "GameSetup: set (best of {}), player {}{}{}{}", best_of, local_port + 1,
                 mk_clause ? ", MK stage clause" : "", ics_clause ? ", Ice Climbers clause" : "",
                 ics_clause && mk_ics_strikes ? " (not against Meta Knight)" : "");
}

void End()
{
  {
    std::lock_guard lk(s_mutex);
    if (!s_active)
      return;
    s_active = false;
  }
  Gprb::Session::SetStageDecider(nullptr);
  Gprb::Session::SetLocalExtra({});
}

bool IsActive()
{
  std::lock_guard lk(s_mutex);
  return s_active;
}

void OnGameResult(u8 winner, u16 stage)
{
  std::lock_guard lk(s_mutex);
  if (!s_active)
    return;
  // The winner's side (Ranked: ports 0 and 1 are the sides; teams: the winning team's lowest port).
  if (winner != 0xFE)
  {
    const auto in = [winner](const std::vector<u8>& m) {
      return std::find(m.begin(), m.end(), winner) != m.end();
    };
    winner = in(s_members[0]) ? 0 : in(s_members[1]) ? 1 : 0xFF;
  }
  s_set.last_winner = winner;
  if (winner < 2)
  {
    ++s_set.wins[winner];
    s_set.last_win_stage[winner] = stage;
  }
  s_resume_game = 0;
}

void OnGameNotCounted()
{
  std::lock_guard lk(s_mutex);
  if (!s_active)
    return;
  --s_first_game;  // u32: SetGameOf's s_first_game - 1 + session_game stays right modulo 2^32
  s_reported.reset();
  s_resume_game = 0;  // a quit of a restarted game: the set game from its first step
}

void OnGameRestarting(u32 session_game, u16 stage, u16 asl)
{
  std::lock_guard lk(s_mutex);
  if (!s_active)
    return;
  --s_first_game;  // the same set game again (as OnGameNotCounted)
  s_reported.reset();
  s_resume_game = session_game + 1;
  s_resume_stage = stage;
  s_resume_asl = asl;
  NOTICE_LOG_FMT(NETPLAY, "GameSetup: set game {} desynced: it starts again (session game {}) on "
                          "stage {:#x} (alternate {:#x}), once every player is ready",
                 s_first_game - 1 + s_resume_game, s_resume_game, stage, asl);
}

bool Act(u8 kind, u16 asl)
{
  const Gprb::Session::Lobby lobby = Gprb::Session::GetLobby();
  const Extras extras = PlayerExtras();
  const Locks locks = PlayerLocks();
  std::optional<picojson::object> publish;
  if (kind == PING_ACT_PLAY || kind == PING_ACT_CANCEL)
  {
    // The ping check's popup: this player's answer, once, while it is asked.
    {
      std::lock_guard lk(s_mutex);
      if (!s_active || !lobby.active || lobby.in_match || !s_ping.on || s_ping.ms < 0 ||
          s_ping.result != PingResult::Pending || s_ping.answer != PingAnswer::None)
      {
        return false;
      }
      s_ping.answer = kind == PING_ACT_PLAY ? PingAnswer::Play : PingAnswer::Cancel;
      NOTICE_LOG_FMT(NETPLAY, "GameSetup: ping check: we {} at {} ms",
                     kind == PING_ACT_PLAY ? "play" : "cancel", s_ping.ms);
      publish = ToPublish(lobby.game);
    }
    if (publish)
      Gprb::Session::SetLocalExtra(*publish);
    return true;
  }
  {
    std::lock_guard lk(s_mutex);
    if (!s_active || !lobby.active || lobby.in_match || lobby.setup_ready)
      return false;
    const u32 game = lobby.game;
    // No stage before the characters (a stage select still open from before).
    if (CharsPending(game, locks))
      return false;
    const std::optional<Clauses> clauses = GameClauses(game, locks);
    if (!clauses)
      return false;
    EnterGame(game);
    const Steps e = EvaluateShown(game, extras, *clauses);
    if (e.step_idx < 0 || e.steps[e.step_idx].player != s_local ||
        std::find(e.remaining.begin(), e.remaining.end(), kind) == e.remaining.end() ||
        (Shared() ? s_presses.size() : s_actions.size()) >= MAX_ACTIONS)
    {
      return false;
    }
    const bool pick = e.steps[e.step_idx].type == StepType::Pick;
    if (pick)
      s_pick_asl = asl;
    if (Shared())
    {
      // Shown at once; it counts once the host's machine takes it (the host's own at once).
      s_presses.push_back({static_cast<u8>(e.step_idx), kind});
      if (IsHost())
        HostTake(game, extras, *clauses);
    }
    else
    {
      s_actions.push_back(kind);
    }
    INFO_LOG_FMT(NETPLAY, "GameSetup: game {}: {} {:#x}{}", game, pick ? "picked" : "struck", kind,
                 pick && asl ? fmt::format(" (alternate-stage buttons {:#x})", asl) : "");
    publish = ToPublish(game);
  }
  if (publish)
    Gprb::Session::SetLocalExtra(*publish);
  return true;
}

View Current()
{
  const Gprb::Session::Lobby lobby = Gprb::Session::GetLobby();
  const Extras extras = PlayerExtras();
  const Locks locks = PlayerLocks();
  const Gprb::Session::LinkRoundTrip link = Gprb::Session::GetLinkRoundTrip();
  View v;
  bool play_at_ping = false;
  std::optional<picojson::object> publish;
  {
    std::lock_guard lk(s_mutex);
    if (!s_active || !lobby.active || !lobby.connected || lobby.in_match || lobby.disconnected ||
        lobby.setup_ready)
    {
      s_last_view = v;
      return v;
    }
    const u32 game = lobby.game;
    EnterGame(game);
    v.active = true;
    v.game = game;
    if (SetOver())
    {
      // The set is decided: nothing more to choose (the connection closes on the CSS).
      v.type = StepType::Done;
      v.may_lock = false;
      v.text = "Set complete";
      s_last_view = v;
      return v;
    }
    if (s_resume_game == game)
    {
      // A desynced game starts again (the user's, 2026-10-13): no steps, the characters stay;
      // every player readies up with START within RESUME_SECONDS, else this machine readies its
      // player itself (time_up), as Slippi's character step takes the character on the CSS.
      const auto locked = [&](u8 port) {
        const auto& l = locks[port];
        return l && l->ready && l->game == game && l->char_kind != 0xFF;
      };
      const bool mine = !locked(static_cast<u8>(s_local_port));
      const int elapsed = Elapsed(game, TIMER_RESUME);
      v.type = StepType::Resume;
      v.stage = s_resume_stage;
      v.my_turn = mine;
      v.may_lock = mine;
      v.seconds = TimerShown(RESUME_SECONDS, elapsed, true);
      v.time_up = mine && elapsed >= RESUME_SECONDS;
      if (mine)
      {
        v.text = fmt::format("Desync: press START ({})", v.seconds);
      }
      else
      {
        // Who is not ready yet, by name when known ("alice", "alice & bo"), else "opponent".
        std::string waiting;
        int unnamed = 0;
        for (u8 side = 0; side < 2; ++side)
        {
          for (const u8 p : s_members[side])
          {
            if (p >= MAX_PORTS || p == s_local_port || locked(p))
              continue;
            if (s_names[p].empty())
              ++unnamed;
            else
              waiting += (waiting.empty() ? "" : " & ") + s_names[p];
          }
        }
        if (waiting.empty())
          waiting = unnamed > 1 ? "opponents" : "opponent";
        v.text = fmt::format("Waiting on {} ({})", waiting, v.seconds);
      }
      s_last_view = v;
      return v;
    }
    // P+ is character first (the user's, 2026-10-19): the characters on the CSS, then the stage
    // steps on the stage select.
    const CharOrder order = CharOrderOf(game);
    if (PingCheckHolds(game, extras, link, v, &play_at_ping))
    {
      // Ranked's ping check (GameSetup.h): no characters or stages until it is decided.
    }
    else if (order != CharOrder::None && !(SideLocked(0, game, locks) && SideLocked(1, game, locks)))
    {
      const bool pair = s_members[0].size() > 1;
      v.type = StepType::Char;
      if (order == CharOrder::Together)
      {
        // Ranked's game 1: the opponent's name, never their character (blind, as Slippi's game 1);
        // both choose at once, 45 s, then the character on the CSS is taken.
        const bool mine = !SideLocked(s_local, game, locks);
        const int elapsed = Elapsed(game, TIMER_BOTH_CHARS);
        v.my_turn = mine;
        v.seconds = TimerShown(CHAR_SECONDS, elapsed, mine);
        v.time_up = mine && elapsed >= CHAR_SECONDS + GRACE_SECONDS;
        const std::string names = SideNames(1 - s_local);
        const std::string who =
            names.empty() ? (pair ? "Opponents found" : "Opponent found") :
                            fmt::format("{}: {}", pair ? "Opponents" : "Opponent", names);
        v.text = fmt::format("{} - {} ({})", who, mine ? "Press START" : "Waiting", v.seconds);
      }
      else
      {
        // Slippi: the winner chooses a character first, then the loser, seeing it; 45 s each,
        // then the character on the CSS is taken. In 2v2 each side's players together.
        const u8 winner_side = s_set.last_winner <= 1 ? s_set.last_winner : 0;
        const bool winner = winner_side == s_local;
        const bool winner_locked = SideLocked(winner_side, game, locks);
        const auto& peer_lock = locks[s_side_ports[winner_side]];
        // Who is picking, by name ("alice is picking", "alice & bo are picking").
        const auto picking = [&](int side) {
          const std::string names = SideNames(side);
          if (names.empty())
            return std::string(pair ? "Opponents are picking" : "Opponent is picking");
          return names + (pair ? " are picking" : " is picking");
        };
        const bool mine = winner != winner_locked;  // the winner's step, then the loser's
        const int elapsed = Elapsed(game, winner_locked ? TIMER_LOSER_CHAR : TIMER_WINNER_CHAR);
        v.my_turn = mine;
        v.seconds = TimerShown(CHAR_SECONDS, elapsed, mine);
        v.time_up = mine && elapsed >= CHAR_SECONDS + GRACE_SECONDS;
        if (mine && winner)
          v.text = fmt::format("Press START to lock in ({})", v.seconds);
        else if (mine && pair)
          v.text = fmt::format("Your turn: they locked in ({})", v.seconds);
        else if (mine)
          // A winner on RANDOM sees only RANDOM until the match: so does the loser.
          v.text = fmt::format("Your turn: {} picked {} ({})",
                               SideNames(winner_side).empty() ? "they" : SideNames(winner_side),
                               peer_lock && peer_lock->css == Gprb::PeerData::CSS_RANDOM ?
                                   "Random" :
                                   CharName(peer_lock ? peer_lock->char_kind : 0xFF),
                               v.seconds);
        else if (!winner)
          // The loser waits for the winner's character (Slippi's order), then picks.
          v.text = fmt::format("{}, then you ({})", picking(winner_side), v.seconds);
        else
          v.text = fmt::format("{} ({})", picking(1 - winner_side), v.seconds);
      }
      v.may_lock = v.my_turn;
    }
    else if (const std::optional<Clauses> clauses = GameClauses(game, locks); !clauses)
    {
      // The MK stage clause decides the steps from the characters: until every player is locked
      // in for this game (a room's game played again after a quit: each START), no stage steps.
      const bool known = s_local_port >= 0 && s_local_port < MAX_PORTS;
      const auto own = known ? locks[s_local_port] : std::nullopt;
      const bool mine = known && !(own && own->ready && own->game == game && own->char_kind != 0xFF);
      v.type = StepType::Char;
      v.my_turn = mine;
      v.may_lock = mine;
      v.text = mine ? "Press START to lock in" :
                      s_members[1 - s_local].size() > 1 ? "Waiting on opponents" : "Waiting on opponent";
    }
    else
    {
      if (*clauses != s_mk_clauses || s_mk_logged_game != game)
      {
        s_mk_logged_game = game;
        s_mk_clauses = *clauses;
        if (clauses->free_picker >= 0)
          NOTICE_LOG_FMT(NETPLAY, "GameSetup: game {}: MK stage clause, side {} picks any stage", game,
                         clauses->free_picker);
        if (clauses->fd_side >= 0)
          NOTICE_LOG_FMT(NETPLAY,
                         "GameSetup: game {}: Ice Climbers clause, side {} strikes Final Destination",
                         game, clauses->fd_side);
      }
      Steps e = EvaluateShown(game, extras, *clauses);
      if (e.step_idx >= 0)
      {
        const StepInfo& st = e.steps[e.step_idx];
        // Slippi: a step whose time runs out is completed with a random selection, by the player
        // whose step it is (1v1), or for sides of two by the host's machine, which decides them.
        const bool decides = Shared() ? IsHost() : st.player == s_local;
        std::vector<u8>& list = Shared() ? s_host.actions[st.player] : s_actions;
        if (decides && Elapsed(game, e.step_idx) >= st.seconds + GRACE_SECONDS &&
            !e.remaining.empty() && list.size() < MAX_ACTIONS)
        {
          std::uniform_int_distribution<size_t> pick(0, e.remaining.size() - 1);
          const u8 k = e.remaining[pick(s_rng)];
          list.push_back(k);
          ++s_auto_actions;
          NOTICE_LOG_FMT(NETPLAY, "GameSetup: game {}: time is up, {} {:#x} for side {}", game,
                         st.type == StepType::Pick ? "picked" : "struck", k, st.player);
          e = EvaluateShown(game, extras, *clauses);
        }
      }
      v.selectable = e.remaining;
      for (const std::vector<u16>* list : {&s_format.counterpicks, &s_format.starters})
      {
        for (const u16 k : *list)
        {
          if (k != 0 && k <= 0xFF && std::find(v.page.begin(), v.page.end(), k) == v.page.end())
            v.page.push_back(static_cast<u8>(k));
        }
      }
      if (e.step_idx >= 0)
      {
        const StepInfo& st = e.steps[e.step_idx];
        // Sides of two: either teammate presses for the side.
        const bool mine = st.player == s_local;
        v.type = st.type;
        v.my_turn = mine;
        v.count = static_cast<u8>(e.left);
        v.to_sss = true;
        v.may_lock = false;
        v.seconds = TimerShown(st.seconds, Elapsed(game, e.step_idx), mine);
        const char* who = s_members[1 - s_local].size() > 1 ? "Opponents are" : "Opponent is";
        std::string what;
        if (st.type == StepType::Pick)
          what = mine ? "Pick a stage" : fmt::format("{} picking", who);
        else if (!e.striking && mine)
          what = e.left == 1 ? "Ban 1 stage" : fmt::format("Ban {} stages", e.left);
        else if (!e.striking)
          what = fmt::format("{} banning", who);
        else if (mine)
          what = e.left == 1 ? "Strike 1 stage" : fmt::format("Strike {} stages", e.left);
        else
          what = fmt::format("{} striking", who);
        // A press of ours the host's machine dropped (the partner was first): said for 2 s, while
        // the stage it showed goes back (the step has usually gone on to the other team).
        if (s_overruled && Clock::now() - *s_overruled < std::chrono::seconds(2))
          what = "Partner was first";
        v.text = fmt::format("{} ({})", what, v.seconds);
      }
      else
      {
        // The stage is decided and the characters are locked in (after a draw: the last game's,
        // as Slippi strikes again without a character step, so the CSS locks in again at once).
        v.stage = e.stage;
        v.type = StepType::Done;
        v.time_up = true;
      }
    }
  }
  {
    std::lock_guard lk(s_mutex);
    s_last_view = v;
    publish = ToPublish(v.game);
  }
  if (publish)
    Gprb::Session::SetLocalExtra(*publish);
  if (play_at_ping)
    Gprb::Session::SetQualityIgnorePing(true);
  return v;
}

// Under s_mutex: a leave of either player now is free (GameSetup.h LeaveIsFree).
static bool LeaveIsFreeLocked()
{
  const PingCheck& pc = s_ping;
  if (!s_active || !pc.on || pc.result == PingResult::Declined)
    return true;
  if (pc.result != PingResult::Pending)
    return false;
  return LeaveIsFreeInPingCheck(SecondsSince(pc.connected_at), Gprb::Session::PeerAnswered(),
                                std::max(pc.own_ms, pc.ms) >= PING_CHECK_MS);
}

// Under s_mutex.
static bool LostLinkEndsPingCheckLocked()
{
  PingCheck& pc = s_ping;
  if (!s_active || !pc.on || pc.end_taken ||
      (pc.result != PingResult::Pending && pc.result != PingResult::Declined))
  {
    return false;
  }
  if (!pc.lost_link_ends_it)
    pc.lost_link_ends_it = LeaveIsFreeLocked();
  return *pc.lost_link_ends_it;
}

std::optional<std::string> TakePingCheckEnd(bool link_lost)
{
  std::lock_guard lk(s_mutex);
  PingCheck& pc = s_ping;
  if (!s_active || !pc.on || pc.end_taken)
    return std::nullopt;
  if (pc.result == PingResult::Declined &&
      (link_lost || Clock::now() - pc.decided_at >= PING_DECLINE_LINGER))
  {
    pc.end_taken = true;
    return pc.end_text;
  }
  if (pc.result == PingResult::Pending && link_lost && LostLinkEndsPingCheckLocked())
  {
    pc.end_taken = true;
    pc.result = PingResult::Declined;
    const std::string who = SideNames(1 - s_local);
    pc.end_text = fmt::format("{} left", who.empty() ? "Opponent" : who);
    NOTICE_LOG_FMT(NETPLAY, "GameSetup: ping check: the other player left before it was decided");
    return pc.end_text;
  }
  return std::nullopt;
}

bool LostLinkEndsPingCheck()
{
  std::lock_guard lk(s_mutex);
  return LostLinkEndsPingCheckLocked();
}

bool LeaveIsFree()
{
  std::lock_guard lk(s_mutex);
  return LeaveIsFreeLocked();
}

bool OpponentStalled()
{
  std::lock_guard lk(s_mutex);
  return s_active && s_opponent_stalled;
}

picojson::object Status()
{
  std::lock_guard lk(s_mutex);
  picojson::object o;
  o["active"] = picojson::value(s_active);
  o["local_port"] = picojson::value(static_cast<double>(s_local));
  o["last_winner"] = picojson::value(static_cast<double>(s_set.last_winner));
  o["wins"] = picojson::value(picojson::array{picojson::value(static_cast<double>(s_set.wins[0])),
                                              picojson::value(static_cast<double>(s_set.wins[1]))});
  o["best_of"] = picojson::value(static_cast<double>(s_format.best_of));
  o["game"] = picojson::value(static_cast<double>(s_act_game));
  picojson::array a;
  for (const u8 k : s_actions)
    a.emplace_back(static_cast<double>(k));
  o["actions"] = picojson::value(a);
  o["auto_actions"] = picojson::value(static_cast<double>(s_auto_actions));
  o["shared"] = picojson::value(Shared());
  o["presses"] = picojson::value(static_cast<double>(s_presses.size()));
  o["host_lists"] = picojson::value(picojson::array{KindsJson(s_host.actions[0]), KindsJson(s_host.actions[1])});
  o["opponent_stalled"] = picojson::value(s_opponent_stalled);
  o["mk_clause"] = picojson::value(s_format.mk_clause);
  o["mk_picker"] = picojson::value(static_cast<double>(s_mk_clauses.free_picker));
  o["ics_clause"] = picojson::value(s_format.ics_clause);
  o["fd_side"] = picojson::value(static_cast<double>(s_mk_clauses.fd_side));
  picojson::object ping;
  ping["on"] = picojson::value(s_ping.on);
  ping["own_ms"] = picojson::value(static_cast<double>(s_ping.own_ms));
  ping["ms"] = picojson::value(static_cast<double>(s_ping.ms));
  ping["answer"] = picojson::value(static_cast<double>(s_ping.answer));
  ping["result"] = picojson::value(static_cast<double>(s_ping.result));
  ping["end_text"] = picojson::value(s_ping.end_text);
  o["ping_check"] = picojson::value(ping);
  picojson::array st;
  for (const u16 k : s_format.starters)
    st.emplace_back(static_cast<double>(k));
  o["starters"] = picojson::value(st);
  picojson::object view;
  view["active"] = picojson::value(s_last_view.active);
  view["game"] = picojson::value(static_cast<double>(s_last_view.game));
  view["type"] = picojson::value(static_cast<double>(s_last_view.type));
  view["my_turn"] = picojson::value(s_last_view.my_turn);
  view["count"] = picojson::value(static_cast<double>(s_last_view.count));
  view["to_sss"] = picojson::value(s_last_view.to_sss);
  view["may_lock"] = picojson::value(s_last_view.may_lock);
  view["time_up"] = picojson::value(s_last_view.time_up);
  view["seconds"] = picojson::value(static_cast<double>(s_last_view.seconds));
  view["stage"] = picojson::value(static_cast<double>(s_last_view.stage));
  view["text"] = picojson::value(s_last_view.text);
  view["ping_ms"] = picojson::value(static_cast<double>(s_last_view.ping_ms));
  view["my_answer"] = picojson::value(static_cast<double>(s_last_view.my_answer));
  view["peer_answer"] = picojson::value(static_cast<double>(s_last_view.peer_answer));
  picojson::array sel;
  for (const u8 k : s_last_view.selectable)
    sel.emplace_back(static_cast<double>(k));
  view["selectable"] = picojson::value(sel);
  o["view"] = picojson::value(view);
  return o;
}

std::string CharacterName(u8 kind)
{
  return CharName(kind);
}

// ---- 3-4 player matches ----

const char* SetupErrorText(SetupError error)
{
  switch (error)
  {
  case SetupError::SameTeam:
    return "Pick different teams";
  case SetupError::NoTeam:
    return "Pick a team";
  case SetupError::TooFewPlayers:
    return "Waiting for players";
  case SetupError::None:
  default:
    return "";
  }
}

TeamSetup DecideTeams(bool teams_on, const std::array<Seat, MAX_PORTS>& seats)
{
  TeamSetup t;
  int present = 0;
  for (const Seat& s : seats)
    present += s.present ? 1 : 0;
  if (present < 2)
  {
    t.error = SetupError::TooFewPlayers;
    return t;
  }
  // Two players: a 1v1 whatever the switch says.
  if (!teams_on || present == 2)
    return t;
  u8 first = NO_TEAM;
  bool two_colours = false;
  for (int i = 0; i < MAX_PORTS; ++i)
  {
    if (!seats[i].present)
      continue;
    const u8 team = seats[i].team;
    if (team >= NUM_TEAMS)
    {
      t.error = SetupError::NoTeam;
      return t;
    }
    if (first == NO_TEAM)
      first = team;
    else if (team != first)
      two_colours = true;
    t.team[i] = team;
  }
  if (!two_colours)
  {
    t.error = SetupError::SameTeam;
    t.team.fill(NO_TEAM);
    return t;
  }
  t.teams = true;
  return t;
}

Outcome DecideOutcome(bool teams, const std::array<PortEnd, MAX_PORTS>& ports)
{
  // The sides: one per player, or one per team colour.
  struct Side
  {
    u8 ports = 0;  // bits
    bool in = false;
    s64 stocks = 0;
    double damage = 0;
    u8 last_out = 0;     // the latest elimination of its players
    u8 score_place = 0;  // the best of its players' (0: none)
    bool over = false;   // a player of it over the ledge grab limit at a time-out
  };
  std::array<Side, MAX_PORTS> sides{};
  std::array<int, MAX_PORTS> side_of{-1, -1, -1, -1};
  int n = 0;
  for (int i = 0; i < MAX_PORTS; ++i)
  {
    const PortEnd& p = ports[i];
    if (!p.present)
      continue;
    int s = -1;
    if (teams && p.team < NUM_TEAMS)
    {
      for (int j = 0; j < i; ++j)
      {
        if (ports[j].present && side_of[j] >= 0 && ports[j].team == p.team)
          s = side_of[j];
      }
    }
    if (s < 0)
      s = n++;
    side_of[i] = s;
    Side& side = sides[s];
    side.ports |= static_cast<u8>(1u << i);
    if (p.out == 0)
    {
      side.in = true;
      side.stocks += std::max<s32>(p.stocks, 0);
      // A damage the game cannot show (NaN, huge) ranks last.
      side.damage += (p.damage >= 0 && p.damage < 100000.0f) ? p.damage : 100000.0;
      if (p.score_place != 0 && (side.score_place == 0 || p.score_place < side.score_place))
        side.score_place = p.score_place;
    }
    side.last_out = std::max(side.last_out, p.out);
    side.over = side.over || p.over_ledge_grabs;
  }
  Outcome o;
  if (n == 0)
    return o;
  // -1: a ranks before b, 1: after, 0: tied.
  const auto compare = [](const Side& a, const Side& b) {
    if (a.in != b.in)
      return a.in ? -1 : 1;
    if (a.in)
    {
      // A time-out: a side with a player over the ledge grab limit loses to one without.
      if (a.over != b.over)
        return a.over ? 1 : -1;
      if (a.score_place != 0 && b.score_place != 0)
      {
        // On the clock: the game's own place by score; a tie on it stays a tie (as on the game's
        // results screen) unless a sudden death's stocks tell its players apart.
        if (a.score_place != b.score_place)
          return a.score_place < b.score_place ? -1 : 1;
        if (a.stocks != b.stocks)
          return a.stocks > b.stocks ? -1 : 1;
        return 0;
      }
      if (a.stocks != b.stocks)
        return a.stocks > b.stocks ? -1 : 1;
      if (a.damage != b.damage)
        return a.damage < b.damage ? -1 : 1;
      return 0;
    }
    if (a.last_out != b.last_out)
      return a.last_out > b.last_out ? -1 : 1;
    return 0;
  };
  std::array<u8, MAX_PORTS> side_place{};
  u8 worst = 0;
  for (int s = 0; s < n; ++s)
  {
    int better = 0;
    for (int t = 0; t < n; ++t)
      better += compare(sides[t], sides[s]) < 0 ? 1 : 0;
    side_place[s] = static_cast<u8>(better + 1);
    worst = std::max(worst, side_place[s]);
  }
  int first_sides = 0;
  int first_side = -1;
  for (int s = 0; s < n; ++s)
  {
    if (side_place[s] == 1)
    {
      ++first_sides;
      first_side = s;
    }
  }
  const auto lowest_port = [](u8 bits) {
    for (int i = 0; i < MAX_PORTS; ++i)
    {
      if (bits & (1u << i))
        return i;
    }
    return 0;
  };
  o.winner = first_sides == 1 ? static_cast<u8>(lowest_port(sides[first_side].ports)) : 0xFE;
  for (int i = 0; i < MAX_PORTS; ++i)
    o.place[i] = side_of[i] >= 0 ? side_place[side_of[i]] : 0;
  if (worst == 1)
  {
    // Everyone tied: each side's lowest port picks (a 1v1 draw: both, as Direct).
    for (int s = 0; s < n; ++s)
      o.pickers |= static_cast<u8>(1u << lowest_port(sides[s].ports));
  }
  else
  {
    u8 losers = 0;
    for (int s = 0; s < n; ++s)
    {
      if (side_place[s] == worst)
        losers |= sides[s].ports;
    }
    o.pickers = static_cast<u8>(1u << lowest_port(losers));
  }
  return o;
}

int StagePickPort(u8 pickers, const std::array<u16, MAX_PORTS>& picks)
{
  constexpr u16 NONE = 0xFFFF;
  for (int i = 0; i < MAX_PORTS; ++i)
  {
    if ((pickers & (1u << i)) && picks[i] != NONE)
      return i;
  }
  return -1;
}
}  // namespace Online::GameSetup
