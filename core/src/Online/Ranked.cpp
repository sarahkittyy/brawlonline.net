// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/Ranked.h"

#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <deque>
#include <functional>
#include <mutex>
#include <string>
#include <thread>
#include <utility>

#include <fmt/format.h>

#include "Common/Config/Config.h"
#include "Common/FileUtil.h"
#include "Common/HookableEvent.h"
#include "Common/HttpRequest.h"
#include "Common/Logging/Log.h"
#include "Common/Thread.h"
#include "BrawlOnline/Config/OnlineSettings.h"
#include "BrawlOnline/Engine.h"
#include "Core/Core.h"
#include "BrawlOnline/Online/GameSetup.h"
#include "BrawlOnline/Online/OnlineClient.h"
#include "BrawlOnline/Online/OnlineSession.h"
#include "BrawlOnline/Online/Rooms.h"
#include "BrawlOnline/Online/User.h"
#include "BrawlOnline/Rollback/GameplaySession.h"
#include "BrawlOnline/Rollback/PeerData.h"

namespace Online::Ranked
{
namespace
{
using Clock = std::chrono::steady_clock;

// Matchmaking::Mode::Ranked (Slippi's mode numbers).
constexpr int MODE_RANKED = 0;
constexpr int MODE_DIRECT = 2;
// A room's game is a Teams (mode 3) match (docs/rooms-protocol.md §3).
constexpr int MODE_TEAMS = 3;
// The 2v2 queue (docs/design/2v2.md).
constexpr int MODE_TWOS = 5;
constexpr int MAX_PLAYERS = Gprb::Session::MAX_LOBBY_PLAYERS;
// Best of three.
constexpr int WINS_NEEDED = 2;
// A set is cancelled at its third desync, void (the server's common::ranked::DESYNC_LIMIT; Sarah's
// board, card 1012).
constexpr u32 DESYNC_LIMIT = 3;
constexpr u8 DRAW = 0xFE;
// Reports: Slippi's game-reporter tries 5 times, backing off.
constexpr int REPORT_ATTEMPTS = 5;
// The result: polled until the server has decided the set. It waits up to its grace period
// (2 minutes) for a missing report, so poll a little longer than that.
constexpr auto RESULT_POLL_INTERVAL = std::chrono::seconds(2);
constexpr int RESULT_POLLS = 150;
constexpr auto HTTP_TIMEOUT = std::chrono::seconds(5);
// At exit, how long the reports still to send (a leave above all) may hold the process up.
constexpr auto EXIT_REPORT_WAIT = std::chrono::seconds(2);

enum class Outcome
{
  Done,
  Retry,
  Fail,
};

struct Job
{
  std::string what;
  std::function<Outcome()> run;
  int max_attempts = REPORT_ATTEMPTS;
  // Delay before attempt n+1 (n >= 1).
  std::function<Clock::duration(int)> backoff;
  int attempts = 0;
  Clock::time_point not_before{};
};

std::mutex s_mutex;  // guards everything below
std::condition_variable s_cv;
std::deque<Job> s_jobs;
std::thread s_worker;
bool s_stop = false;
bool s_job_running = false;   // the worker is running a job (outside s_mutex)
std::condition_variable s_idle_cv;  // a job finished
Common::EventHook s_stop_hook;

// The current ranked set.
bool s_active = false;     // a ranked set is tracked
// The games of this match are reported: a 1v1 of Ranked, Unranked or Direct, or a room's game.
bool s_reporting = false;
bool s_room = false;  // a room's game: 2-4 players, each on their slot
// A 2v2 match (docs/design/2v2.md): four players on their server ports; every game reported with
// each player's team, and a leaver's stocks (the 2v2 rating's leaver rule).
bool s_twos = false;
std::string s_match_id;
// By in-game port: a 1v1's host is 0, the joiner 1; a room's players are on their slots. Empty:
// nobody on that port.
std::array<std::string, MAX_PLAYERS> s_uids;
int s_local_port = 0;
std::array<int, 2> s_wins{};
bool s_set_over = false;
bool s_peer_gone = false;
bool s_left_reported = false;
// The game was aborted for its match quality (OnQualityAbort).
bool s_quality_aborted = false;
// The set was cancelled at its last desync (Gprb::Session::SetDesyncLimit).
bool s_desync_cancelled = false;
// What the CSS still has to say about how the set ended (TakeEndNotice), or nullptr.
const char* s_end_notice = nullptr;
// The game has been sent to the stage select in this set (GP_FETCH_STEP answered with a stage
// step) or shown its character step. Leaving before that does not count (bug report #37) where
// GameSetup::LeaveIsFree says so: the "left" says so.
bool s_stage_select = false;
// The last ranked match left before its session started (OnCleanup): reported once.
std::string s_left_before_session;

// Counters and the last result (harness, GET_RANK).
u64 s_reports_sent = 0;
u64 s_reports_failed = 0;
bool s_result_pending = false;
std::optional<float> s_rating;  // newer than the user's, once a result arrived
std::optional<u32> s_sets_played;
std::optional<u8> s_rank;  // the rank badge a result gave (User.h RankBadge), with s_rating
std::optional<float> s_change;
// A set whose result was still on its way when a search started (OnSearch): its change is not
// shown when it arrives.
std::string s_change_dropped;
std::string s_last_status;

Clock::duration ReportBackoff(int attempt)
{
  return std::chrono::seconds(1 << std::min(attempt - 1, 4));  // 1, 2, 4, 8, 16 s
}

std::string Url(const std::string& path)
{
  std::string base = Config::GetAccountsUrl();
  while (!base.empty() && base.back() == '/')
    base.pop_back();
  return base + path;
}

// Parses a JSON object response; nullopt if it is not one (or too deep to parse safely).
std::optional<picojson::object> ParseObject(const Common::HttpRequest::Response& response)
{
  if (!response)
    return std::nullopt;
  const std::string body(response->begin(), response->end());
  picojson::value v;
  if (!Gprb::PeerData::JsonSafeToParse(body, 16) || !picojson::parse(v, body).empty() ||
      !v.is<picojson::object>())
  {
    return std::nullopt;
  }
  return v.get<picojson::object>();
}

// 2xx: done. 429, 5xx and no answer: try again. Other 4xx: the request itself is wrong.
Outcome Classify(s32 code)
{
  if (code >= 200 && code < 300)
    return Outcome::Done;
  if (code == 0 || code == 429 || code >= 500)
    return Outcome::Retry;
  return Outcome::Fail;
}

std::optional<double> Number(const picojson::object& o, const char* key)
{
  const auto it = o.find(key);
  if (it == o.end() || !it->second.is<double>() || !std::isfinite(it->second.get<double>()))
    return std::nullopt;
  return std::clamp(it->second.get<double>(), -1e6, 1e6);
}

// Adds the play-key credentials (read when the request runs, so a re-login is honoured).
bool AddCredentials(picojson::object* body)
{
  const UserInfo info = Client::GetUser().GetUserInfo();
  if (info.uid.empty() || info.play_key.empty())
    return false;
  (*body)["uid"] = picojson::value(info.uid);
  (*body)["playKey"] = picojson::value(info.play_key);
  return true;
}

Outcome Post(const std::string& what, const std::string& path, picojson::object body)
{
  if (!AddCredentials(&body))
  {
    WARN_LOG_FMT(NETPLAY, "Ranked: {}: not logged in", what);
    return Outcome::Fail;
  }
  // Which engine played (report-game, report-leave): the servers split numbers by it.
  const BrawlOnline::EngineIdentity engine = BrawlOnline::ThisEngine();
  body["engine"] = picojson::value(engine.name);
  body["engineVersion"] = picojson::value(engine.version);
  Common::HttpRequest request(HTTP_TIMEOUT);
  const auto response =
      request.Post(Url(path), picojson::value(body).serialize(),
                   {{"Content-Type", "application/json"}}, Common::HttpRequest::AllowedReturnCodes::All);
  const s32 code = response ? request.GetLastResponseCode() : 0;
  const Outcome outcome = Classify(code);
  if (outcome == Outcome::Done)
  {
    if (const auto o = ParseObject(response))
    {
      const auto it = o->find("status");
      std::lock_guard lk(s_mutex);
      if (it != o->end() && it->second.is<std::string>())
        s_last_status = it->second.get<std::string>();
    }
    NOTICE_LOG_FMT(NETPLAY, "Ranked: {} reported", what);
  }
  else
  {
    WARN_LOG_FMT(NETPLAY, "Ranked: {}: HTTP {}{}", what, code,
                 outcome == Outcome::Retry ? " (will retry)" : "");
  }
  return outcome;
}

// The set's result for this player: Retry while the server has not decided it.
Outcome FetchResult(const std::string& match_id)
{
  const std::string uid = Client::GetUser().GetUserInfo().uid;
  if (uid.empty())
    return Outcome::Fail;
  Common::HttpRequest request(HTTP_TIMEOUT);
  const std::string url = Url(fmt::format("/v1/ranked/result?matchId={}&uid={}",
                                          request.EscapeComponent(match_id),
                                          request.EscapeComponent(uid)));
  const auto response = request.Get(url, {}, Common::HttpRequest::AllowedReturnCodes::All);
  const s32 code = response ? request.GetLastResponseCode() : 0;
  if (Classify(code) != Outcome::Done)
    return Classify(code);
  const auto o = ParseObject(response);
  if (!o)
    return Outcome::Retry;
  const auto status_it = o->find("status");
  const std::string status =
      status_it != o->end() && status_it->second.is<std::string>() ? status_it->second.get<std::string>() : "";
  if (status == "ASSIGNED")
    return Outcome::Retry;

  std::optional<float> after, change;
  std::optional<u32> sets;
  u8 rank = 0;
  if (const auto r = o->find("rating"); r != o->end() && r->second.is<picojson::object>())
  {
    const auto& ro = r->second.get<picojson::object>();
    if (const auto v = Number(ro, "after"))
      after = static_cast<float>(*v);
    if (const auto v = Number(ro, "change"))
      change = static_cast<float>(*v);
    if (const auto v = Number(ro, "setsPlayed"); v && *v >= 0)
      sets = static_cast<u32>(*v);
    // `rank` (a server before it has none: no badge until the next /user read)
    if (const auto k = ro.find("rank"); k != ro.end() && k->second.is<picojson::object>())
    {
      const auto& ko = k->second.get<picojson::object>();
      const auto tier = ko.find("tier");
      const auto division = Number(ko, "division");
      if (tier != ko.end() && tier->second.is<std::string>())
        rank = RankBadge(tier->second.get<std::string>(),
                         division && *division >= 1 && *division <= 3 ? static_cast<int>(*division) : 0);
    }
  }
  {
    std::lock_guard lk(s_mutex);
    s_last_status = status;
    s_result_pending = false;
    if (match_id != s_change_dropped)
      s_change = change.value_or(0.0f);
    if (after)
    {
      s_rating = after;
      s_rank = rank;
    }
    if (sets)
      s_sets_played = sets;
  }
  if (after && sets)
    Client::GetUser().SetRankedRating(*after, static_cast<int>(*sets), rank);
  NOTICE_LOG_FMT(NETPLAY, "Ranked: set {} {}: rating {} ({:+.1f})", match_id, status,
                 after ? fmt::format("{:.1f}", *after) : std::string("unchanged"),
                 change.value_or(0.0f));
  return Outcome::Done;
}

void WorkerLoop()
{
  Common::SetCurrentThreadName("Online ranked reports");
  std::unique_lock lk(s_mutex);
  while (!s_stop)
  {
    if (s_jobs.empty())
    {
      s_cv.wait(lk);
      continue;
    }
    // Strictly in order: a set's result is fetched after its reports.
    Job& front = s_jobs.front();
    if (Clock::now() < front.not_before)
    {
      s_cv.wait_until(lk, front.not_before);
      continue;
    }
    Job job = std::move(front);
    s_jobs.pop_front();
    s_job_running = true;
    lk.unlock();
    const Outcome outcome = job.run();
    lk.lock();
    s_job_running = false;
    s_idle_cv.notify_all();
    ++job.attempts;
    if (outcome == Outcome::Retry && job.attempts < job.max_attempts && !s_stop)
    {
      job.not_before = Clock::now() + job.backoff(job.attempts);
      s_jobs.push_front(std::move(job));
    }
    else if (outcome != Outcome::Done)
    {
      ++s_reports_failed;
      if (job.what.starts_with("result"))
        s_result_pending = false;
      WARN_LOG_FMT(NETPLAY, "Ranked: gave up on {} after {} attempt(s)", job.what, job.attempts);
    }
  }
}

// Under s_mutex.
void Enqueue(Job job)
{
  if (!job.backoff)
    job.backoff = ReportBackoff;
  s_jobs.push_back(std::move(job));
  if (!s_worker.joinable())
  {
    s_stop = false;
    s_worker = std::thread(WorkerLoop);
  }
  s_cv.notify_all();
}

// Under s_mutex. `before_stage_select`: this player leaves before their game was sent to the
// set's stage select (only with "left"); with no game played the server does not rate the set.
// `early` (opponent_left, match_quality): in the set's first seconds; `cause` (match_quality):
// whose end this machine saw the poor quality on.
void EnqueueLeave(const std::string& match_id, const char* kind, bool before_stage_select = false,
                  std::optional<bool> early = std::nullopt, const char* cause = nullptr)
{
  picojson::object body;
  body["matchId"] = picojson::value(match_id);
  body["kind"] = picojson::value(kind);
  if (before_stage_select)
    body["beforeStageSelect"] = picojson::value(true);
  if (early)
    body["early"] = picojson::value(*early);
  if (cause)
    body["cause"] = picojson::value(cause);
  ++s_reports_sent;
  Enqueue({fmt::format("leave '{}' of {}{}", kind, match_id,
                       before_stage_select ? " (before the stage select)" : ""),
           [body] { return Post("leave", "/v1/ranked/report-leave", body); }});
}

// Under s_mutex.
void EnqueueResult()
{
  s_result_pending = true;
  const std::string id = s_match_id;
  Job job{fmt::format("result of {}", id), [id] { return FetchResult(id); }, RESULT_POLLS,
          [](int) -> Clock::duration { return RESULT_POLL_INTERVAL; }};
  Enqueue(std::move(job));
}

// Under s_mutex. This player leaves a set that is not over: Slippi counts that as abandoning it.
// Reported once, whichever way the player leaves (the menus, the game window closing, the app
// quitting). Returns whether it was reported now. `leave_free`: GameSetup::LeaveIsFree() as it left.
bool LeaveUnfinishedSet(const char* how, bool leave_free)
{
  if (!s_active || s_set_over || s_peer_gone || s_left_reported)
    return false;
  s_left_reported = true;
  NOTICE_LOG_FMT(NETPLAY, "Ranked: leaving set {} before it is over ({}{})", s_match_id, how,
                 s_stage_select ? "" :
                 leave_free     ? ", before the stage select" :
                                  ", before the stage select but with the opponent's name shown");
  EnqueueLeave(s_match_id, "left", !s_stage_select && leave_free);
  return true;
}
}  // namespace

void OnSessionStart(const Match& match)
{
  // The gameplay session tells us about every game; only ranked sets are tracked.
  Gprb::Session::SetGameResultCallback(OnGameResult);
  // Closing the game window (or quitting the app) mid-set abandons it at once: without a leave
  // of its own the set waited for the opponent's "opponent left" and the server's 2-minute grace,
  // and with no report from the opponent either it went void after 30 minutes, the quitter's
  // loss with it (the user's, 2026-10-14). Core::Stop notifies Stopping before the CPU stops.
  if (!s_stop_hook)
  {
    s_stop_hook = Core::AddOnStateChangedCallback([](Core::State state) {
      if (state != Core::State::Stopping)
        return;
      std::lock_guard lk(s_mutex);
      LeaveUnfinishedSet("the game is closing", GameSetup::LeaveIsFree());
    });
  }
  // Ranked's stage striking (GameSetup.h). Outside s_mutex: it talks to the session, which calls
  // OnGameResult with its own lock held.
  const bool ranked = match.mode == MODE_RANKED && match.players.size() == 2;
  // Ranked: a pause-screen quit (a runback too) loses the game; elsewhere it does not count, and a
  // runback plays the same match again (docs/game-code.md §11, the quit per mode). Ranked has no
  // pause since 2026-10-14 (the plugin's noRankedPause), so there it is only a safeguard.
  Gprb::Session::SetQuitLoses(ranked);
  // Ranked: a game that runs badly (too slowly, or at too high a round trip) for too long is
  // aborted and the set voided, nobody rated (the user's, 2026-10-29, as Slippi does since 3.6.3).
  Gprb::Session::SetQualityAbort(ranked);
  // Ranked and a room's set: a desync plays the game again from the state every machine agreed on
  // (the user's, 2026-10-13); elsewhere it only ends the game (docs/game-code.md, desync recovery).
  const bool room_set = match.set && match.set->format.best_of > 0 &&
                        match.players.size() == match.set->members[0].size() + match.set->members[1].size();
  Gprb::Session::SetDesyncRecovery(ranked || room_set);
  // Ranked: its third desync cancels the set instead (card 1012).
  Gprb::Session::SetDesyncLimit(ranked ? DESYNC_LIMIT : 0);
  // The rules' MK stage clause and Ice Climbers clause (SetFormat.h Format::mk_clause,
  // ics_clause): a set's steps, Ranked's or a room's.
  const bool mk_clause = match.rules && match.rules->mk_stage_clause;
  const bool ics_clause = match.rules && match.rules->ics_fd_clause;
  int room_local_port = -1;
  for (const auto& p : match.players)
  {
    if (p.is_local)
      room_local_port = p.port - 1;
  }
  if (match.set && match.players.size() == match.set->members[0].size() + match.set->members[1].size())
  {
    // A room's set (docs/design/room-rules.md §5; 1v1 or 2v2): in-game ports are the room's slots.
    GameSetup::SetTicket set = *match.set;
    set.format.mk_clause = mk_clause;
    set.format.ics_clause = ics_clause;
    set.format.mk_ics_strikes = match.mk_ics_strikes;
    GameSetup::Begin(room_local_port, set, match.room_host_port - 1, match.alternate_stages);
    std::array<std::string, GameSetup::MAX_PORTS> names;
    for (const auto& p : match.players)
    {
      if (p.port >= 1 && p.port <= GameSetup::MAX_PORTS)
        names[p.port - 1] = p.display_name;
    }
    GameSetup::SetPortNames(names);
    Rooms::SetSetSession(match.set->format.best_of > 0);
  }
  else if (ranked)
  {
    int local_port = 0;
    for (const auto& p : match.players)
    {
      if (p.is_local)
        local_port = p.is_local == match.is_host ? 0 : 1;
    }
    GameSetup::Begin(local_port, match.starters, match.stages, mk_clause, ics_clause,
                     match.mk_ics_strikes, match.bans);
    // Ranked's in-game ports: the host 0, the joiner 1.
    // (Blind: the opponent's name is "????" in the steps' lines: "Opponent: ???? - Press START".)
    std::array<std::string, GameSetup::MAX_PORTS> names;
    for (const auto& p : match.players)
      names[p.is_local ? local_port : 1 - local_port] = ShownName(match, p);
    GameSetup::SetPortNames(names);
  }
  else
  {
    GameSetup::End();
  }
  std::lock_guard lk(s_mutex);
  if (s_active && !s_set_over)
    WARN_LOG_FMT(NETPLAY, "Ranked: set {} replaced before it ended", s_match_id);
  s_active = ranked;
  // Every online 1v1 game and every room game is reported (Slippi's reportOnlineGame), for the
  // players' match history; only Ranked's are rated. A room's game has every player's place.
  // (A 2v2 party's pair room is no game: nothing of it is reported.)
  s_room = !match.pair_room && match.mode == MODE_TEAMS && match.room_host_port >= 1 &&
           match.room_host_port <= MAX_PLAYERS && match.players.size() >= 2 &&
           match.players.size() <= MAX_PLAYERS;
  s_twos = match.mode == MODE_TWOS && match.players.size() == 4 && !match.twos_splits.empty();
  s_reporting = !match.pair_room && (s_room || s_twos ||
                                     (match.players.size() == 2 && match.mode >= MODE_RANKED &&
                                      match.mode <= MODE_DIRECT));
  if (!s_reporting)
    return;
  s_match_id = match.match_id;
  s_uids = {};
  for (const auto& p : match.players)
  {
    // In-game ports, as in the gameplay session: a room's slots and a 2v2 match's server ports,
    // else the decider (host) is port 0.
    const int port = s_room || s_twos ? p.port - 1 : (p.is_local == match.is_host ? 0 : 1);
    if (port < 0 || port >= MAX_PLAYERS)
      continue;
    s_uids[port] = p.uid;
    if (p.is_local)
      s_local_port = port;
  }
  s_wins = {};
  s_set_over = false;
  s_peer_gone = false;
  s_left_reported = false;
  s_quality_aborted = false;
  s_desync_cancelled = false;
  s_end_notice = nullptr;
  s_stage_select = false;
  s_change.reset();
  s_last_status = "ASSIGNED";
  if (s_active)
    NOTICE_LOG_FMT(NETPLAY, "Ranked: set {} started (best of {})", s_match_id, WINS_NEEDED * 2 - 1);
  else
    NOTICE_LOG_FMT(NETPLAY, "Ranked: reporting the games of {}", s_match_id);
}

void OnSessionStartFailed()
{
  GameSetup::End();
  std::lock_guard lk(s_mutex);
  if (s_active)
    NOTICE_LOG_FMT(NETPLAY, "Ranked: set {} not started (the session did not start)", s_match_id);
  s_active = false;
  s_reporting = false;
}

void OnGameResult(const Gprb::Session::GameResult& r)
{
  std::lock_guard lk(s_mutex);
  if (!s_reporting || (s_active && s_set_over))
    return;
  if (r.end == Gprb::Session::GameEnd::Desync && r.cancelled && s_active)
  {
    // Ranked's last desync allowed (card 1012): the set is cancelled, void on the server whatever
    // was won before. Over here: GameBridge closes the connection once the game is back on the CSS,
    // whose status line then says so. No "left" or "opponent left" after it.
    s_set_over = true;
    s_desync_cancelled = true;
    s_end_notice = Gprb::Session::DESYNC_CANCEL_TEXT;
    NOTICE_LOG_FMT(NETPLAY, "Ranked: set {} cancelled at game {}: its desync {}", s_match_id, r.game,
                   DESYNC_LIMIT);
    EnqueueLeave(s_match_id, "desync");
    EnqueueResult();
    return;
  }
  if (r.end == Gprb::Session::GameEnd::Desync)
  {
    // A desync in Ranked or a room's set (SetDesyncRecovery): no result; the session plays the
    // same set game again, on its stage with its characters, from the agreed state.
    if (GameSetup::IsActive())
      GameSetup::OnGameRestarting(r.game, r.stage, r.asl);
    NOTICE_LOG_FMT(NETPLAY, "Ranked: game {} desynced: it starts again", r.game);
    return;
  }
  if (r.end != Gprb::Session::GameEnd::GameSet && !s_active)
  {
    // A quit outside Ranked did not count (no history either). A room's set plays that game
    // again: a quit from its first step (the server's agreement on SIDE_VOID clears its steps),
    // a runback on the same stage (the session set it up again; nothing to report).
    if (s_room && GameSetup::IsActive())
    {
      const u32 set_game = GameSetup::SetGameOf(r.game);
      GameSetup::OnGameNotCounted();
      if (r.end == Gprb::Session::GameEnd::Quit)
        Rooms::ReportSetGame(set_game, Rooms::SIDE_VOID, r.stage == Gprb::Session::NO_STAGE ? 0 : r.stage);
      NOTICE_LOG_FMT(NETPLAY, "Ranked: room set game {} {} by P{}: played again", set_game,
                     r.end == Gprb::Session::GameEnd::Runback ? "run back" : "quit", r.quitter + 1);
    }
    return;
  }
  picojson::object body;
  body["matchId"] = picojson::value(s_match_id);
  // Ranked: the set's game, which a desynced game played again keeps (the server counts a set's
  // games in order and stops at a game nobody reported).
  const u32 game_index = s_active && GameSetup::IsActive() ? GameSetup::SetGameOf(r.game) : r.game;
  body["gameIndex"] = picojson::value(static_cast<double>(game_index));
  const size_t ports = s_room || s_twos ? MAX_PLAYERS : 2;
  body["winner"] = r.winner < ports && !s_uids[r.winner].empty() ? picojson::value(s_uids[r.winner]) :
                                                                   picojson::value();
  if (r.stage != Gprb::Session::NO_STAGE)
    body["stageId"] = picojson::value(static_cast<double>(r.stage));
  body["durationFrames"] = picojson::value(static_cast<double>(r.frames));
  picojson::array players;
  for (size_t i = 0; i < ports; ++i)
  {
    if (s_uids[i].empty())
      continue;
    picojson::object p;
    p["uid"] = picojson::value(s_uids[i]);
    if (s_room || s_twos)
    {
      // The history shows a room game's places (and teams), from what most players report.
      p["port"] = picojson::value(static_cast<double>(i + 1));
      if (!r.present[i])
      {
        // Left during the game: not placed. 2v2: their team, and whether they were out of
        // stocks then (the rating gives them their team's result; else a loss).
        p["left"] = picojson::value(true);
        if (s_twos && r.team[i] != Gprb::Session::NO_TEAM)
        {
          p["team"] = picojson::value(static_cast<double>(r.team[i]));
          if (!((r.left_with_stocks >> i) & 1))
            p["eliminated"] = picojson::value(true);
        }
        players.emplace_back(p);
        continue;
      }
      // 3-4 players: the game's places; a 1v1 has none (the winner first, both after a draw).
      const u8 place = r.place[i] ? r.place[i] : (r.winner == i || r.winner == DRAW ? 1 : 2);
      p["place"] = picojson::value(static_cast<double>(place));
      if (r.team[i] != Gprb::Session::NO_TEAM)
        p["team"] = picojson::value(static_cast<double>(r.team[i]));
    }
    p["characterId"] = picojson::value(static_cast<double>(r.char_kind[i]));
    p["stocksRemaining"] = picojson::value(static_cast<double>(r.stocks[i]));
    p["damage"] = picojson::value(std::isfinite(r.damage[i]) ? static_cast<double>(r.damage[i]) : 0.0);
    players.emplace_back(p);
  }
  body["players"] = picojson::value(players);
  ++s_reports_sent;
  Enqueue({fmt::format("game {} of {}", r.game, s_match_id),
           [body] { return Post("game", "/v1/ranked/report-game", body); }});
  if (s_room && GameSetup::IsActive())
  {
    // A room's set: the server keeps the score (room-result); GameSetup the next game's steps.
    const u32 set_game = GameSetup::SetGameOf(r.game);
    const auto side = GameSetup::SideOfPort(r.winner);
    GameSetup::OnGameResult(r.winner, r.stage);
    if (side)
      Rooms::ReportSetGame(set_game, *side, r.stage == Gprb::Session::NO_STAGE ? 0 : r.stage);
    return;
  }
  if (!s_active)
    return;

  if (r.winner < 2)
    ++s_wins[r.winner];
  GameSetup::OnGameResult(r.winner, r.stage);
  NOTICE_LOG_FMT(NETPLAY, "Ranked: game {} {} ({}-{})", r.game,
                 r.winner == DRAW ? "drawn" :
                 r.winner == s_local_port ? "won" : "lost",
                 s_wins[s_local_port], s_wins[1 - s_local_port]);
  if (std::ranges::any_of(s_wins, [](int w) { return w >= WINS_NEEDED; }))
  {
    s_set_over = true;
    NOTICE_LOG_FMT(NETPLAY, "Ranked: set {} over, {}", s_match_id,
                   s_wins[s_local_port] >= WINS_NEEDED ? "won" : "lost");
    EnqueueResult();
  }
}

void OnPeerGone(bool early)
{
  std::lock_guard lk(s_mutex);
  if (!s_active || s_set_over || s_peer_gone || s_left_reported)
    return;
  s_peer_gone = true;
  NOTICE_LOG_FMT(NETPLAY, "Ranked: the opponent left set {}{}", s_match_id,
                 early ? " (in its first seconds)" : "");
  EnqueueLeave(s_match_id, "opponent_left", false, early);
  EnqueueResult();
}

void OnQualityAbort(Gprb::PeerData::QualityCause cause, bool early)
{
  std::lock_guard lk(s_mutex);
  if (!s_active || s_set_over || s_peer_gone || s_left_reported)
    return;
  // No "left" or "opponent left" after it: the set ends here for both players.
  s_peer_gone = true;
  s_quality_aborted = true;
  s_end_notice = Gprb::Session::QUALITY_ABORT_TEXT;
  const char* name = Gprb::PeerData::QualityCauseName(cause);
  NOTICE_LOG_FMT(NETPLAY, "Ranked: set {} aborted, its match quality is low (seen here: {}{})",
                 s_match_id, name, early ? ", in its first seconds" : "");
  EnqueueLeave(s_match_id, "match_quality", false, early, name);
  EnqueueResult();
}

void OnPingDeclined()
{
  std::lock_guard lk(s_mutex);
  if (!s_active || s_set_over || s_peer_gone || s_left_reported)
    return;
  s_peer_gone = true;
  NOTICE_LOG_FMT(NETPLAY, "Ranked: set {} not played: declined at its ping check", s_match_id);
  EnqueueLeave(s_match_id, "ping_declined");
  EnqueueResult();
}

bool InSet()
{
  std::lock_guard lk(s_mutex);
  return s_active && !s_set_over && !s_peer_gone && !s_left_reported;
}

const char* TakeEndNotice()
{
  std::lock_guard lk(s_mutex);
  return std::exchange(s_end_notice, nullptr);
}

void OnSearch()
{
  std::lock_guard lk(s_mutex);
  s_end_notice = nullptr;
  s_change.reset();
  if (s_result_pending)
    s_change_dropped = s_match_id;
}

void OnStageSelect()
{
  std::lock_guard lk(s_mutex);
  if (s_active && !s_stage_select)
  {
    s_stage_select = true;
    NOTICE_LOG_FMT(NETPLAY, "Ranked: set {} reached the stage select", s_match_id);
  }
}

void OnCleanup(const Match* found)
{
  const bool leave_free = GameSetup::LeaveIsFree();
  GameSetup::End();
  std::lock_guard lk(s_mutex);
  s_reporting = false;
  if (s_active)
  {
    if (LeaveUnfinishedSet("left the connection", leave_free))
      EnqueueResult();
    s_active = false;
    return;
  }
  // A ranked match the server made but whose session never started here: the search was
  // cancelled as the match was made (bug report #37, 2026-10-16: START 0.2 s after it), the
  // connection was still being made, or the session failed to start. Without a report the
  // opponent's "opponent left" counted it as this player's abandon; it is left before the stage
  // select, which the server does not rate.
  if (!found || found->mode != MODE_RANKED || found->match_id.empty() ||
      found->match_id == s_left_before_session)
  {
    return;
  }
  s_left_before_session = found->match_id;
  NOTICE_LOG_FMT(NETPLAY, "Ranked: leaving set {} before its session started", found->match_id);
  EnqueueLeave(found->match_id, "left", true);
}

bool IsSetOver()
{
  std::lock_guard lk(s_mutex);
  return s_active && s_set_over;
}

u32 GameIndexOf(u32 session_game)
{
  std::lock_guard lk(s_mutex);
  return s_active && GameSetup::IsActive() ? GameSetup::SetGameOf(session_game) : session_game;
}

RankInfo GetRankInfo()
{
  RankInfo info;
  User& user = Client::GetUser();
  const UserInfo ui = user.GetUserInfo();
  std::lock_guard lk(s_mutex);
  if (ui.uid.empty())
    return info;
  info.rating = s_rating.value_or(ui.ranked_rating);
  info.sets_played = s_sets_played.value_or(static_cast<u32>(std::max(ui.ranked_update_count, 0)));
  info.change = s_change;
  info.rank = s_rating ? s_rank.value_or(0) : ui.ranked_rank;
  if (s_result_pending || user.GetFetchStatus() == UserFetchStatus::Fetching)
    info.state = RankInfo::State::Fetching;
  else if (s_rating || user.GetFetchStatus() == UserFetchStatus::Fetched)
    info.state = RankInfo::State::Ready;
  return info;
}

void PollLauncherFile(const std::string& online_dir)
{
  const std::string path = online_dir + "rank-display.json";
  if (!File::Exists(path))
    return;
  std::string text;
  const bool read = File::GetSize(path) <= 4096 && File::ReadFileToString(path, text);
  File::Delete(path, File::IfAbsentBehavior::NoConsoleWarning);
  picojson::value v;
  if (!read || !picojson::parse(v, text).empty() || !v.is<picojson::object>())
  {
    WARN_LOG_FMT(BRAWLBACK, "rank-display.json unreadable or not a JSON object: ignored");
    return;
  }
  const auto& o = v.get<picojson::object>();
  const auto version = o.find("version");
  const auto shown = o.find("shown");
  const auto opponent = o.find("opponent");
  const bool has_shown = shown != o.end() && shown->second.is<bool>();
  const bool has_opponent = opponent != o.end() && opponent->second.is<std::string>();
  if (version == o.end() || !version->second.is<double>() || version->second.get<double>() != 1 ||
      (!has_shown && !has_opponent))
  {
    WARN_LOG_FMT(BRAWLBACK, "rank-display.json: not version 1 with shown or opponent: ignored");
    return;
  }
  if (has_shown)
  {
    INFO_LOG_FMT(BRAWLBACK, "launcher: rank {}", shown->second.get<bool>() ? "shown" : "hidden");
    Config::SetBaseOrCurrent(Config::ONLINE_SHOW_RANK, shown->second.get<bool>());
  }
  if (has_opponent)
  {
    INFO_LOG_FMT(BRAWLBACK, "launcher: Ranked opponent {}", opponent->second.get<std::string>());
    Config::SetBaseOrCurrent(Config::ONLINE_RANKED_OPPONENT, opponent->second.get<std::string>());
  }
}

OpponentView GetOpponentView()
{
  const std::string v = Config::Get(Config::ONLINE_RANKED_OPPONENT);
  return v == "Blind" ? OpponentView::Blind : v == "NameOnly" ? OpponentView::NameOnly : OpponentView::Full;
}

static bool IsRankedMatch(const Match& match)
{
  return match.mode == static_cast<int>(Matchmaking::Mode::Ranked) && !match.set;
}

bool NameHidden(const Match& match, const PlayerInfo& p)
{
  return IsRankedMatch(match) && !p.is_local && GetOpponentView() == OpponentView::Blind;
}

std::string ShownName(const Match& match, const PlayerInfo& p)
{
  return NameHidden(match, p) ? std::string(BLIND_NAME) : p.display_name;
}

u8 ShownBadge(const Match& match, const PlayerInfo& p)
{
  if (!IsRankedMatch(match) || GetOpponentView() != OpponentView::Full)
    return 0;
  if (p.is_local && !Config::Get(Config::ONLINE_SHOW_RANK))
    return 0;
  return p.ranked_badge;
}

picojson::object Status()
{
  std::lock_guard lk(s_mutex);
  picojson::object o;
  o["active"] = picojson::value(s_active);
  o["reporting"] = picojson::value(s_reporting);
  o["room"] = picojson::value(s_room);
  o["match_id"] = picojson::value(s_match_id);
  o["wins"] = picojson::value(picojson::array{picojson::value(static_cast<double>(s_wins[0])),
                                              picojson::value(static_cast<double>(s_wins[1]))});
  o["local_port"] = picojson::value(static_cast<double>(s_local_port));
  o["set_over"] = picojson::value(s_set_over);
  o["peer_gone"] = picojson::value(s_peer_gone);
  o["left_reported"] = picojson::value(s_left_reported);
  o["quality_aborted"] = picojson::value(s_quality_aborted);
  o["desync_cancelled"] = picojson::value(s_desync_cancelled);
  o["stage_select"] = picojson::value(s_stage_select);
  o["left_before_session"] = picojson::value(s_left_before_session);
  o["reports_sent"] = picojson::value(static_cast<double>(s_reports_sent));
  o["reports_failed"] = picojson::value(static_cast<double>(s_reports_failed));
  o["pending_jobs"] = picojson::value(static_cast<double>(s_jobs.size()));
  o["result_pending"] = picojson::value(s_result_pending);
  o["last_status"] = picojson::value(s_last_status);
  o["rating"] = s_rating ? picojson::value(static_cast<double>(*s_rating)) : picojson::value();
  o["change"] = s_change ? picojson::value(static_cast<double>(*s_change)) : picojson::value();
  o["setup"] = picojson::value(GameSetup::Status());
  return o;
}

void Shutdown()
{
  Gprb::Session::SetGameResultCallback(nullptr);
  std::thread worker;
  {
    std::unique_lock lk(s_mutex);
    // The app quits mid-set (Cmd-Q, the main window closed without a stop first): leave it too.
    LeaveUnfinishedSet("the app is quitting", GameSetup::LeaveIsFree());
    // The reports still to send get a short wait (a set's result is for the CSS: not fetched).
    std::erase_if(s_jobs, [](const Job& job) { return job.what.starts_with("result"); });
    if ((!s_jobs.empty() || s_job_running) && s_worker.joinable())
    {
      const bool sent = s_idle_cv.wait_for(lk, EXIT_REPORT_WAIT,
                                           [] { return s_jobs.empty() && !s_job_running; });
      NOTICE_LOG_FMT(NETPLAY, "Ranked: reports at exit {}", sent ? "sent" : "still waiting, dropped");
    }
    s_stop = true;
    if (!s_jobs.empty())
      WARN_LOG_FMT(NETPLAY, "Ranked: {} report(s) not sent at exit", s_jobs.size());
    s_jobs.clear();
    worker = std::move(s_worker);
    s_cv.notify_all();
  }
  if (worker.joinable())
    worker.join();
}
}  // namespace Online::Ranked
