// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/Rooms.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <ctime>
#include <deque>
#include <mutex>
#include <optional>
#include <random>
#include <set>
#include <thread>
#include <utility>

#include <enet/enet.h>
#include <fmt/format.h>
#include <fmt/ranges.h>

#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"
#include "Common/Thread.h"
#include "BrawlOnline/Config/OnlineSettings.h"
#include "BrawlOnline/Rollback/GameplayRollback.h"
#include "BrawlOnline/Engine.h"
#include "Core/Core.h"
#include "BrawlOnline/Online/Chat.h"
#include "BrawlOnline/Online/ChosenAdapter.h"
#include "BrawlOnline/Online/GameAlive.h"
#include "BrawlOnline/Online/GameBuild.h"
#include "BrawlOnline/Online/GameBridge.h"
#include "BrawlOnline/Online/GameSetup.h"
#include "BrawlOnline/Online/GameSwitchKept.h"
#include "BrawlOnline/Online/InputView.h"
#include "BrawlOnline/Online/QuickChat.h"
#include "BrawlOnline/Online/Matchmaking.h"
#include "Core/Online/ModsRoom.h"
#include "BrawlOnline/Online/OnlineClient.h"
#include "BrawlOnline/Online/SearchGames.h"
#include "BrawlOnline/Online/ServerAddress.h"
#include "BrawlOnline/Online/Ranked.h"
#include "BrawlOnline/Online/RoomWatch.h"
#include "Core/Online/SpeedCheck.h"
#include "BrawlOnline/Online/Spectate.h"
#include "BrawlOnline/Online/User.h"
#include "BrawlOnline/Rollback/GameplaySession.h"
#include "BrawlOnline/Rollback/ReplayRecorder.h"
#include "Core/Rollback/MachineSession.h"
#include "VideoCommon/OnScreenDisplay.h"

#ifdef _WIN32
#include <windows.h>
#else
#include <unistd.h>
#endif

namespace Online::Rooms
{
namespace
{
using Clock = std::chrono::steady_clock;
using namespace std::chrono_literals;

constexpr int MM_CHANNELS = 3;
constexpr auto TICK_MS = 10;
constexpr auto CONNECT_TIMEOUT = 5s;     // ENet connect to mm
constexpr auto HELLO_TIMEOUT = 5s;       // hello-resp
constexpr auto BACKOFF_MAX = 30s;
constexpr auto BACKOFF_ROOM = 2s;        // ... with a room to go back to: mm keeps the slot 60 s
constexpr auto STABLE_ONLINE = 60s;      // online this long: the backoff starts over
constexpr auto PENDING_TIMEOUT = 20s;    // a create/join waiting for the connection or answer
constexpr auto ERROR_SHOWN = 5s;         // an error's time on the line while in a room
constexpr auto CONNECT_ERROR_SHOWN = 15s;  // ... one that names who could not connect
constexpr auto AWAY_LEAVE = 5s;          // the game away from the room CSS: leave the room
// ... on the online stage select or a loading screen, where a room's set game leaves the game
// when its session ends (the game goes back to the room CSS from there).
constexpr auto AWAY_LEAVE_BUSY = 30s;
constexpr auto FILE_POLL = 500ms;
constexpr auto STATUS_EVERY = 5s;
constexpr auto READY_RETRY = 1s;         // a room-ready not answered yet
constexpr auto READY_REFUSED = 3s;
// A coin placed on the CSS goes to the others once it has stayed put this long (a player sweeping
// the coin across the grid sends one pick, not one per portrait).
constexpr auto PICK_SETTLE = 250ms;
constexpr auto MATCH_SCENE_GRACE = 5s;   // after a match, with no screen reported by the game
constexpr auto START_GUARD = 90s;        // room-start .. session connected
constexpr auto GAME_GUARD = 30min;       // a room game that never ends
constexpr s64 REQUEST_MAX_AGE_MS = 3 * 60 * 1000;
constexpr size_t MAX_REQUEST_FILE = 4096;

constexpr char TEXT_BUSY[] = "Finish your current game first.";
constexpr char TEXT_NOT_MENUS[] = "Go back to the menus first.";
constexpr char TEXT_LOGIN[] = "Log in in the launcher.";
constexpr char TEXT_NO_SERVER[] = "Can't reach the server.";
constexpr char TEXT_LOST[] = "Lost the connection to the server.";
constexpr char TEXT_PLAYERS_LOST[] = "Lost the connection to the other players.";
constexpr char TEXT_NOT_FOUND[] = "Room not found.";

enum class Conn
{
  Down,
  Connecting,
  Hello,
  Online,
};

const char* ConnName(Conn c)
{
  switch (c)
  {
  case Conn::Down:
    return "down";
  case Conn::Connecting:
    return "connecting";
  case Conn::Hello:
    return "hello";
  case Conn::Online:
    return "online";
  }
  return "?";
}

struct RoomGame
{
  bool active = false;
  std::string code;
  std::string match_id;
  int host = 0;
  bool teams = false;
  bool team_colors = false;  // View::team_colors
  bool tournament = false;   // View::tournament
  Clock::time_point started{};
  bool saw_session = false;
  bool saw_match = false;
  std::optional<Clock::time_point> match_ended;
  // Who picks the next stage, read when the match ended (the other players' cleanup may end
  // this session before this game leaves the match scene).
  std::optional<u8> pickers;
  // The games each in-game port won in the session (Lobby::session_wins), sent with room-back;
  // none once this player left a 3-4 player match with the pause screen's quit (its session did
  // not see the others' games end: mm takes the lowest count it hears).
  std::optional<std::array<u8, 4>> wins;
  bool quit_left = false;
  bool abort = false;  // the player left the room: end the room's game (no room-back)
  bool set = false;    // the session plays a set: it goes on after a game until the set is won
  u32 games = 0;       // the matches it played
};

enum class LaunchKind
{
  Room,    // kind absent or "room": join the room `code`
  Direct,  // kind "direct": a Direct invite, `code` is the other player's connect code
  Create,  // kind "create": a new room, as WITH FRIENDS > Create Room (no code)
  Queue,   // kind "queue": the Unranked or Ranked CSS, `code` is "unranked" or "ranked"
};

const char* LaunchKindName(LaunchKind k)
{
  return k == LaunchKind::Direct ? "direct" :
         k == LaunchKind::Create ? "create" :
         k == LaunchKind::Queue  ? "queue" :
                                   "room";
}

struct Launch
{
  std::string id;
  LaunchKind kind = LaunchKind::Room;
  std::string code;       // the room code (Room), the connect code (Direct, canonical), "" (Create),
                          // "unranked" or "ranked" (Queue)
  std::string ruleset;    // Create: the launcher box's ruleset code (normalised), "" none
  bool is_public = true;  // Create: false for a private room ("public": false)
  bool paired = false;    // Queue: a launcher search found the opponent ("paired": true)
  u8 char_kind = 0xFF;    // Queue from QueueSelf: the character to place (0xFF none)
  s64 created_ms = 0;     // its createdAt
  bool answered = false;  // "accepted" already (held during the game's boot)
  bool game_switch = false;  // QueueSelf's (a game switch's own Play)
  bool friends = false;   // Create, not public: friends only ("friends": true)
  bool invite = false;    // Create, not public: invite only ("invite": true), over `friends`
};

struct State
{
  // The online connection (the thread's ENet host; these are its published state).
  Conn conn = Conn::Down;
  std::string conn_error;
  bool conn_hold = false;  // "Signed in from another game.": wait for the game to ask again
  int attempts = 0;
  Clock::time_point next_attempt{};
  Clock::time_point online_since{};
  // The connection's mm takes `game-alive` (hello-resp): an older one answers it with a
  // room-error, which would be shown.
  bool mm_game_alive = false;
  std::string conn_uid;
  // mm's emissary-update: the newer release, and when Update Now was pressed (ISO time, empty
  // before), both in game-status.json for the launcher. `status_busy`: game-status's last state.
  std::string emissary_update;
  std::string update_requested;
  bool status_busy = false;
  u64 connects = 0, hellos = 0, drops = 0, sent = 0, received = 0, invalid = 0;

  // The room.
  Phase phase = Phase::None;
  std::optional<View> view;
  std::optional<Request> pending;  // a create or join not answered yet
  bool pending_sent = false;
  Clock::time_point pending_since{};
  std::string pending_launch;      // the launcher request id that join answers
  std::string rejoin;              // the room the connection dropped out of
  bool rejoin_twos = false;        // `rejoin` is a 2v2 party
  bool rejoining_twos = false;     // the pending join is that party's: refused, a new party
  std::deque<Request> outbox;

  // The line.
  std::string error;
  bool error_timed = false;
  Clock::time_point error_until{};
  u32 serial = 1;
  std::string shown;  // text + error of the last snapshot

  // The room's games: `game` is the next one's number, counted from 1 in the room `game_room`.
  u32 game = 1;
  std::string game_room;
  u8 pickers = 0;
  RoomGame rg;
  // Snapshot::unsettled_wins: the wins sent with the last room-back, until the room's game is over.
  std::optional<std::array<u8, 4>> back_wins;
  u64 games_started = 0, games_done = 0, games_failed = 0;
  std::string last_game_end;
  std::string last_match_id;  // the last room game's, once it ended
  // The pairs of players (match id and slots) named already: each is shown once.
  std::set<std::string> unreachable_shown;

  // The game.
  u8 screen = 0;
  // The game has reported a menu screen (menus, an idle online CSS, the room CSS) since it booted.
  // Before that (the boot, the title, the boot redirect) nothing it reports means "busy".
  bool reached_menus = false;
  std::optional<Clock::time_point> away_since;
  bool lock_ready = false;
  u32 lock_game = 0;
  u8 lock_char = 0xFF, lock_costume = 0, lock_stocks = 0;
  u16 lock_hp = 0;
  std::string lock_skin;
  // The skin of the last room-ready sent in this room: sent again when the pick's is another one. (Not
  // compared with what the server shows: an mm from before keeps none.)
  std::string sent_skin;
  Clock::time_point pick_changed{};  // the lock-in's character or costume last changed
  // On the results screen (SetResults), and what this connection's room was told of it.
  bool results = false, results_sent = false;
  bool harness_lock = false;
  bool harness_screen = false;  // tests: the harness's screen, not the game's
  Clock::time_point next_ready{};
  Clock::time_point next_back{};  // a room-back not answered yet

  // The launcher.
  std::optional<Launch> launch;
  u8 join_seq = 0;
  u8 direct_seq = 0;        // bumped on an accepted Direct invite (LOCAL.directJoin)
  std::string direct_code;  // its connect code (LOCAL.directPrefix / directNumber)
  // Or the launcher's Play unranked / Play ranked (join-room.json kind "queue"), with direct_seq
  // and no code: 1 Unranked, 2 Ranked, 0 a Direct invite (LOCAL.directNumber, zero prefix);
  // DIRECT_QUEUE_PAIRED added when a launcher search found the opponent ("paired": true).
  u8 direct_queue = 0;
  u8 direct_kind = 0;   // QueueSelf's character (kind + 1)
  u8 create_seq = 0;        // bumped on an accepted launcher create (LOCAL.roomCreate)
  // A launcher create from a room: room-leave goes out right before the pending create (the
  // outbox would send it after, and leave the new room).
  bool leave_before_pending = false;
  std::string create_left;  // the room a launcher create left: its late pushes are not the answer
  // The Ruleset line's list (room-rulesets): what mm last sent, and when it was asked for.
  ListState list_state = ListState::None;
  u32 list_serial = 0;
  std::vector<RulesetEntry> list;
  std::optional<Clock::time_point> list_asked;
  picojson::value last_request;  // null or {id, result, message}
  std::string delay_request;     // the id of the last input-delay.json taken
  std::string status_written;
  // A search of several games (docs/design/game-switch.md §4.4): when the running search started
  // (game-status `search`, "" none), and the build a match was found in that this Dolphin could not
  // switch to by itself (game-status `switchTo`, null none): the launcher starts it.
  std::string search_since;
  picojson::value switch_to;
  picojson::value make_snapshot;   // game-status `makeSnapshot` (AskLauncherSnapshot), null none
  Clock::time_point status_at{};
  u64 requests_seen = 0;

  std::deque<std::string> log;
};

std::mutex s_mutex;
State s;
// s.screen, for readers that must not wait for s_mutex (OnlineScreen).
std::atomic<u8> s_screen_now{0};
std::thread s_thread;
std::atomic<bool> s_run{false};
std::mutex s_start_mutex;
std::once_flag s_stop_hook_once;
Common::EventHook s_stop_hook;

void Log(std::string line)
{
  // under s_mutex
  NOTICE_LOG_FMT(NETPLAY, "Rooms: {}", line);
  s.log.push_back(std::move(line));
  while (s.log.size() > 40)
    s.log.pop_front();
}

bool AwayScreen(u8 screen)
{
  return screen == static_cast<u8>(Screen::Menus) || screen == static_cast<u8>(Screen::OnlineCss) ||
         screen == static_cast<u8>(Screen::OnlineBusy) || screen == static_cast<u8>(Screen::Offline);
}

// The game away from the room CSS (menus, another CSS, offline) counts from now.
void RestartAway()
{
  // under s_mutex
  if (AwayScreen(s.screen))
    s.away_since = Clock::now();
  else
    s.away_since.reset();
}

void SetError(std::string text, std::chrono::seconds shown = ERROR_SHOWN)
{
  // under s_mutex
  s.error = std::move(text);
  s.error_timed = s.phase == Phase::In;
  s.error_until = Clock::now() + shown;
  ++s.serial;
}

void ClearRoom()
{
  // under s_mutex
  s.view.reset();
  s.sent_skin.clear();
  s.back_wins.reset();
  s.phase = s.pending ? Phase::Joining : Phase::None;
  RestartAway();
  ++s.serial;
}

void AnswerLaunch(const std::string& id, const char* result, const std::string& message)
{
  // under s_mutex
  picojson::object o;
  o["id"] = picojson::value(id);
  o["result"] = picojson::value(result);
  if (!message.empty())
    o["message"] = picojson::value(message);
  s.last_request = picojson::value(o);
  Log(fmt::format("launcher request {}: {}{}", id, result, message.empty() ? "" : " (" + message + ")"));
}

// ---- Time ----

s64 UnixMs()
{
  return std::chrono::duration_cast<std::chrono::milliseconds>(
             std::chrono::system_clock::now().time_since_epoch())
      .count();
}

std::string IsoUtcNow()
{
  const s64 ms = UnixMs();
  const std::time_t t = static_cast<std::time_t>(ms / 1000);
  std::tm tm{};
#ifdef _WIN32
  gmtime_s(&tm, &t);
#else
  gmtime_r(&t, &tm);
#endif
  return fmt::format("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", tm.tm_year + 1900, tm.tm_mon + 1,
                     tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec, static_cast<int>(ms % 1000));
}

u32 Pid()
{
#ifdef _WIN32
  return static_cast<u32>(GetCurrentProcessId());
#else
  return static_cast<u32>(getpid());
#endif
}

// ---- The line ----

std::pair<std::string, bool> Line(Clock::time_point now)
{
  // under s_mutex
  // An error stays until the next request; in a room, only for ERROR_SHOWN.
  if (!s.error.empty() && (!(s.error_timed && s.phase == Phase::In) || now < s.error_until))
    return {s.error, true};
  if (s.phase == Phase::Joining && s.pending)
  {
    const bool up = s.conn == Conn::Online && s.pending_sent;
    if (s.pending->op == Op::Create)
      return {up ? "Creating a room" : "Connecting to the server", false};
    return {(up ? "Joining room " : "Connecting to room ") + s.pending->code, false};
  }
  if (s.phase == Phase::In && s.view)
    return {s.view->status_text, false};
  return {std::string(), false};
}

// ---- The connection ----

void Send(ENetPeer* peer, const std::string& json)
{
  ENetPacket* packet =
      enet_packet_create(json.data(), json.size(), ENET_PACKET_FLAG_RELIABLE);
  if (enet_peer_send(peer, 0, packet) != 0)
    enet_packet_destroy(packet);
}

// Reliable bytes to mm not acknowledged yet: on the wire (reliableDataInTransit) or still queued
// in ENet (its outgoing lists), which the spectate uploader keeps small.
size_t UnackedBytes(ENetPeer* peer)
{
  size_t n = peer->reliableDataInTransit;
  for (ENetList* list : {&peer->outgoingCommands, &peer->outgoingSendReliableCommands})
  {
    for (ENetListIterator it = enet_list_begin(list); it != enet_list_end(list);
         it = enet_list_next(it))
    {
      const auto* c = reinterpret_cast<const ENetOutgoingCommand*>(it);
      if (c->packet)
        n += c->fragmentLength ? c->fragmentLength : c->packet->dataLength;
    }
  }
  return n;
}

// A spectate data packet (docs/spectate-protocol.md §1): reliable, on channel 1.
constexpr enet_uint8 SPECTATE_CHANNEL = 1;
void SendData(ENetPeer* peer, const std::vector<u8>& data)
{
  ENetPacket* packet = enet_packet_create(data.data(), data.size(), ENET_PACKET_FLAG_RELIABLE);
  if (enet_peer_send(peer, SPECTATE_CHANNEL, packet) != 0)
    enet_packet_destroy(packet);
}

// What a message asks the thread to do outside the lock.
struct Actions
{
  bool start_game = false;
  RoomGame start;
  u8 pickers = 0;
  bool abort_game = false;  // the server cancelled the start
  bool drop = false;        // fatal error: close the connection
  std::string fail_game;    // the room's game cannot start: end it with this text (room-back)
  std::vector<std::string> notices;  // the room chat's system lines (added outside the lock)
  std::string twos_off;     // a 2v2 match is off (`twos-off`): its session ends (outside the lock)
};

// The CSS line's name for slot 1-4 of the room (its player's, else "P<slot>").
std::string SlotName(int slot)
{
  // under s_mutex
  if (s.view && slot >= 1 && slot <= ROOM_SLOTS && s.view->slots[slot - 1].player &&
      !s.view->slots[slot - 1].player->name.empty())
  {
    return s.view->slots[slot - 1].player->name;
  }
  return fmt::format("P{}", slot);
}

void Handle(const Message& m, Actions* a, Clock::time_point now)
{
  // under s_mutex
  ++s.received;
  switch (m.kind)
  {
  case Message::Kind::HelloResp:
    if (!m.error.empty())
    {
      Log(fmt::format("hello refused: {}", m.error));
      s.conn_error = m.error;
      if (!m.latest_version.empty())
        Client::GetUser().OverwriteLatestVersion(m.latest_version);
      if (s.pending)
      {
        s.pending.reset();
        s.phase = s.view ? Phase::In : Phase::None;
        SetError(m.error);
      }
      a->drop = true;
      return;
    }
    s.conn = Conn::Online;
    s.online_since = now;
    s.mm_game_alive = m.game_alive;
    GameBuild::SetLayout(m.layout);
    GameBuild::SetBannedKinds(m.banned_kinds);
    Client::GetUser().SetRankedGame(m.game);
    s.conn_error.clear();
    ++s.serial;
    Log("online");
    // Back into the room the connection dropped out of (once).
    if (!s.rejoin.empty() && !s.pending && s.phase == Phase::None)
    {
      Request r;
      r.op = Op::Join;
      r.code = s.rejoin;
      s.pending = r;
      s.pending_sent = false;
      s.pending_since = now;
      s.phase = Phase::Joining;
      s.rejoining_twos = s.rejoin_twos;
      Log(fmt::format("joining {} again after the connection dropped", s.rejoin));
    }
    s.rejoin.clear();
    s.rejoin_twos = false;
    return;
  case Message::Kind::RoomState:
  {
    const View& v = *m.view;
    s.rejoining_twos = false;
    if (s.pending && s.pending->op == Op::Create && !s.create_left.empty() && v.code == s.create_left)
    {
      Log(fmt::format("room-state for {} (left for the launcher's create): ignored", v.code));
      return;
    }
    s.create_left.clear();
    const bool new_room = !s.view || s.view->code != v.code;
    s.view = v;
    // The room's game is over: mm has added its wins to the members'.
    if (new_room || v.status != Status::InGame)
      s.back_wins.reset();
    s.phase = Phase::In;
    if (s.pending)
    {
      if (!s.pending_launch.empty() && s.pending->op == Op::Join && s.pending->code != v.code)
        Log(fmt::format("joined {} (asked for {})", v.code, s.pending->code));
      s.pending.reset();
      s.pending_launch.clear();
      s.error.clear();
    }
    if (new_room)
    {
      // A new room: its games start over (no stage pick carried from another room). The count
      // too, unless it is the same room again (back after the connection dropped): it went on
      // from the last room's, so a player who came from another room numbered the room's games
      // differently from the others (prod 2026-10-14, room TLSZ: 4 against 1), and the number is
      // in the game's id (replays, spectating).
      s.pickers = 0;
      if (v.code != s.game_room)
      {
        s.game = 1;
        s.game_room = v.code;
      }
      RestartAway();
      Log(fmt::format("in room {} (slot {}, host {})", v.code, v.you, v.host));
    }
    // The server's ready is the truth: a send is due only if it differs from the game's.
    s.next_ready = std::min(s.next_ready, now + 100ms);
    ++s.serial;
    return;
  }
  case Message::Kind::RulesetList:
    s.list = m.rulesets;
    s.list_state = ListState::Ready;
    ++s.list_serial;
    Log(fmt::format("ruleset list: {} rulesets", s.list.size()));
    return;
  case Message::Kind::RoomError:
    Log(fmt::format("room-error {}: {}", m.op, m.error));
    if (m.op == "room-rulesets")
    {
      s.list_state = ListState::Failed;
      ++s.list_serial;
      return;
    }
    if (m.op == "room-join" && s.rejoining_twos && s.pending && s.pending->op == Op::Join && !s.view)
    {
      // The player's own 2v2 party, gone with the connection (mm deletes a party nobody is in):
      // a new one, as the 2V2 CSS made the first (its new code shows on the CSS).
      s.rejoining_twos = false;
      Request r;
      r.op = Op::Create;
      r.twos = true;
      s.pending = r;
      s.pending_sent = false;
      s.pending_since = now;
      s.phase = Phase::Joining;
      Log(fmt::format("the 2v2 party is gone ({}): a new one", m.error));
      return;
    }
    s.rejoining_twos = false;
    if (m.op == "room-create" || m.op == "room-join")
    {
      if (s.pending)
      {
        if (!s.pending_launch.empty())
          AnswerLaunch(s.pending_launch, "failed", m.error);
        s.pending.reset();
        s.pending_launch.clear();
      }
      s.phase = s.view ? Phase::In : Phase::None;
    }
    if (m.op == "room-ready")
      s.next_ready = now + READY_REFUSED;
    if (m.op == "room-start" && s.rg.active && !s.rg.saw_match)
      a->abort_game = true;
    SetError(m.error);
    return;
  case Message::Kind::RoomLeft:
    Log(fmt::format("room-left {}{}", m.code, m.reason.empty() ? "" : ": " + m.reason));
    if (s.view && (m.code.empty() || m.code == s.view->code))
    {
      ClearRoom();
      if (!m.reason.empty())
        SetError(m.reason);
    }
    return;
  case Message::Kind::RoomStart:
    Log(fmt::format("room-start {} {}", m.code, m.match_id));
    if (!s.view || s.view->code != m.code || s.phase != Phase::In)
    {
      Log("room-start for another room: ignored");
      return;
    }
    if (s.rg.active)
    {
      Log("room-start while a room game runs: ignored");
      return;
    }
    // Sitting this game out (SIT OUT): no ticket; the room's line says it plays. (mm sends
    // room-start only to the players; an older mm names none, and everyone plays.)
    if (!m.start_players.empty() &&
        std::find(m.start_players.begin(), m.start_players.end(), s.view->you) ==
            m.start_players.end())
    {
      Log("room-start: sitting this game out");
      return;
    }
    s.rg = RoomGame{};
    s.rg.active = true;
    s.rg.code = m.code;
    s.rg.match_id = m.match_id;
    // The game's host is one of its players: the room's host, or another when they sit out.
    s.rg.host = m.start_host ? m.start_host : s.view->host;
    s.rg.teams = s.view->teams;
    s.rg.team_colors = s.view->team_colors;
    s.rg.tournament = s.view->tournament;
    s.rg.started = now;
    ++s.games_started;
    a->start_game = true;
    a->start = s.rg;
    // The server's pickers (the loser, or a player drawn when the loser sits out), else this
    // machine's own (an older mm).
    a->pickers = m.start_pickers ? *m.start_pickers :
                 s.view && !s.view->ruleset.LoserPicks() ? 0 :
                                                           s.pickers;
    ++s.serial;
    return;
  case Message::Kind::RoomUnreachable:
  {
    // Players of the room's game that could not connect to each other (one of them told the
    // server). Every member sees who, on the line and in the room's chat, once per pair: the
    // others' game cannot start either, and should not look broken.
    std::string first;
    for (const auto& pair : m.pairs)
    {
      if (!s.unreachable_shown.insert(fmt::format("{} {} {}", m.match_id, pair[0], pair[1])).second)
        continue;
      const std::string a_name = SlotName(pair[0]), b_name = SlotName(pair[1]);
      Log(fmt::format("room-unreachable {}: P{} ({}) and P{} ({})", m.match_id, pair[0], a_name,
                      pair[1], b_name));
      a->notices.push_back(fmt::format("{} and {} couldn't connect to each other. A VPN or "
                                       "firewall can block it.",
                                       a_name, b_name));
      if (first.empty())
        first = fmt::format("No connection between {} and {}.", a_name, b_name);
    }
    if (first.empty())
      return;
    if (s.rg.active && s.rg.match_id == m.match_id && !s.rg.saw_match)
    {
      if (a->fail_game.empty())  // (several messages in one pass: the first pair named)
        a->fail_game = first;
    }
    else if (!s.rg.active && s.last_match_id == m.match_id)
      SetError(first, CONNECT_ERROR_SHOWN);
    return;
  }
  case Message::Kind::Error:
    Log(fmt::format("error: {}", m.error));
    s.conn_error = m.error;
    if (m.error == "Signed in from another game.")
    {
      s.conn_hold = true;
      ModsRoom::OnSignedInElsewhere();
    }
    else if (m.error == "This account is banned.")
    {
      // mm's BANNED (`pp-admin user ban`): mm already took this account out of its room, queue
      // and chat. The game closes, as when its window closes (a Ranked set is abandoned, the
      // match's session and a mod room are left on the way), and the connection is not tried
      // again: the play key is no longer valid, and the launcher logs the account out.
      s.conn_hold = true;
      OSD::AddMessage("This account is banned.", 10000, OSD::Color::RED);
      Core::QueueHostJob([](Core::System& system) { Core::Stop(system); }, false);
    }
    SetError(m.error.empty() ? std::string(TEXT_LOST) : m.error);
    a->drop = true;
    return;
  case Message::Kind::CreateTicketResp:
    Log(fmt::format("create-ticket-resp on the online connection: {}", m.error));
    return;
  case Message::Kind::EmissaryUpdate:
    if (m.version != s.emissary_update)
      Log(fmt::format("emissary-update {}", m.version));
    s.emissary_update = m.version;
    return;
  case Message::Kind::TwosOff:
    // Another player of this 2v2 match could not connect to someone and searches again: its
    // session ends here too, to search again (Gprb::Session::TwosMatchOff).
    Log(fmt::format("twos-off {}", m.match_id));
    a->twos_off = m.match_id;
    return;
  case Message::Kind::Invalid:
    ++s.invalid;
    Log(fmt::format("invalid {} from mm: {}", m.type.empty() ? "message" : m.type, m.why));
    return;
  case Message::Kind::Unknown:
    return;
  }
}

// The connection dropped (or was closed): the server took us out of any room.
void OnDropped(Clock::time_point now, const std::string& why, bool count)
{
  // under s_mutex
  if (s.conn == Conn::Online && now - s.online_since > STABLE_ONLINE)
    s.attempts = 0;
  const bool was_online = s.conn == Conn::Online;
  s.conn = Conn::Down;
  if (count)
    ++s.drops;
  if (!why.empty())
    s.conn_error = why;
  const int shift = std::min(s.attempts, 5);
  auto delay = std::chrono::duration_cast<Clock::duration>(1s * (1 << shift));
  const Clock::duration most = s.view || !s.rejoin.empty() ? BACKOFF_ROOM : BACKOFF_MAX;
  if (delay > most)
    delay = most;
  static std::mt19937 rng{std::random_device{}()};
  delay += std::chrono::milliseconds(rng() % 1000);
  s.next_attempt = now + delay;
  ++s.attempts;
  if (s.view)
  {
    s.rejoin = s.view->code;
    s.rejoin_twos = s.view->twos;
    ClearRoom();
    if (was_online && s.error.empty())
      SetError(TEXT_LOST);
  }
  if (s.pending)
    s.pending_sent = false;
  s.leave_before_pending = false;  // the server took us out of the room with the connection
  s.outbox.clear();
  Chat::OnConnectionLost();
  Spectate::OnConnectionLost();
  ++s.serial;
  Log(fmt::format("connection down ({}); next try in {} ms", why,
                  std::chrono::duration_cast<std::chrono::milliseconds>(delay).count()));
}

// ---- The launcher hand-off ----

std::string OnlineDir()
{
  return File::GetUserPath(D_ONLINE_IDX);
}

// join-room.json: read it, delete it, keep the request if it is valid and fresh.
void PollJoinRequest()
{
  const std::string path = OnlineDir() + "join-room.json";
  if (!File::Exists(path))
    return;
  std::string text;
  const u64 size = File::GetSize(path);
  const bool read = size <= MAX_REQUEST_FILE && File::ReadFileToString(path, text);
  File::Delete(path, File::IfAbsentBehavior::NoConsoleWarning);
  std::lock_guard lk(s_mutex);
  ++s.requests_seen;
  if (!read)
  {
    Log("join-room.json unreadable or too large: ignored");
    return;
  }
  picojson::value v;
  if (!picojson::parse(v, text).empty() || !v.is<picojson::object>())
  {
    Log("join-room.json is not a JSON object: ignored");
    return;
  }
  const auto& o = v.get<picojson::object>();
  const auto get = [&](const char* k) -> const picojson::value* {
    const auto it = o.find(k);
    return it == o.end() ? nullptr : &it->second;
  };
  const picojson::value* version = get("version");
  const picojson::value* id = get("id");
  const picojson::value* kind = get("kind");
  const picojson::value* created = get("createdAt");
  if (!version || !version->is<double>() || version->get<double>() != 1 || !id ||
      !id->is<std::string>() || id->get<std::string>().empty() ||
      id->get<std::string>().size() > 100 || !created || !created->is<std::string>())
  {
    Log("join-room.json: not version 1 with an id and createdAt: ignored");
    return;
  }
  // "kind": absent or "room" is a room to join ("code"); "direct" a Direct invite
  // ("connectCode", the other player's connect code); "create" a new room (no code); "queue"
  // the Unranked or Ranked CSS ("queue": "unranked" or "ranked"; "paired": true when a launcher
  // search found the opponent, docs/design/every-game.md §6). docs/rooms-protocol.md §5.
  if (kind && (!kind->is<std::string>() ||
               (kind->get<std::string>() != "room" && kind->get<std::string>() != "direct" &&
                kind->get<std::string>() != "create" && kind->get<std::string>() != "queue")))
  {
    Log("join-room.json: kind is not \"room\", \"direct\", \"create\" or \"queue\": ignored");
    return;
  }
  LaunchKind launch_kind = LaunchKind::Room;
  if (kind && kind->get<std::string>() == "direct")
    launch_kind = LaunchKind::Direct;
  else if (kind && kind->get<std::string>() == "create")
    launch_kind = LaunchKind::Create;
  else if (kind && kind->get<std::string>() == "queue")
    launch_kind = LaunchKind::Queue;
  std::optional<std::string> target;
  std::string ruleset;
  bool is_public = true;
  bool friends = false;
  bool invite = false;
  bool paired = false;
  if (launch_kind == LaunchKind::Create)
  {
    target = std::string();
    // The website's CREATE PRIVATE ROOM (brawlonline://room/create?private=1): "public": false.
    if (const picojson::value* pub = get("public"); pub && pub->is<bool>())
      is_public = pub->get<bool>();
    // The launcher's Create room menu (docs/design/rooms.md §1.6): friends only or invite only.
    if (const picojson::value* f = get("friends"); f && f->is<bool>() && !is_public)
      friends = f->get<bool>();
    if (const picojson::value* i = get("invite"); i && i->is<bool>() && !is_public)
      invite = i->get<bool>();
    // The launcher's ruleset box (docs/rooms-game-interface.md): the room plays it.
    if (const picojson::value* rs = get("ruleset"); rs && !rs->is<picojson::null>())
    {
      const auto code = rs->is<std::string>() ? NormalizeRulesetCode(rs->get<std::string>()) :
                                                std::nullopt;
      if (!code)
      {
        Log("join-room.json: a create with a ruleset that is not a ruleset code: ignored");
        return;
      }
      ruleset = *code;
    }
  }
  else if (launch_kind == LaunchKind::Queue)
  {
    const picojson::value* q = get("queue");
    if (q && q->is<std::string>() &&
        (q->get<std::string>() == "unranked" || q->get<std::string>() == "ranked" ||
         q->get<std::string>() == "twos"))
      target = q->get<std::string>();
    if (!target)
    {
      Log("join-room.json: a queue request without \"unranked\", \"ranked\" or \"twos\": ignored");
      return;
    }
    // The opponent is held for this player already: the game searches from the CSS, not from the
    // waiting room (2v2 keeps its party's CSS either way).
    if (const picojson::value* p = get("paired"); p && p->is<bool>() && *target != "twos")
      paired = p->get<bool>();
  }
  else if (launch_kind == LaunchKind::Direct)
  {
    const picojson::value* cc = get("connectCode");
    if (cc && cc->is<std::string>())
      target = NormalizeConnectCode(cc->get<std::string>());
    if (!target)
    {
      Log("join-room.json: a direct request without a valid connectCode: ignored");
      return;
    }
  }
  else
  {
    const picojson::value* code = get("code");
    if (!code || !code->is<std::string>())
    {
      Log("join-room.json: a room request without a code: ignored");
      return;
    }
    target = NormalizeRoomCode(code->get<std::string>());
    if (!target)
    {
      Log("join-room.json: not a room code: ignored");
      return;
    }
  }
  const auto at = ParseIsoUtc(created->get<std::string>());
  const s64 age = at ? UnixMs() - *at : REQUEST_MAX_AGE_MS + 1;
  if (age > REQUEST_MAX_AGE_MS)
  {
    Log(fmt::format("join-room.json ({} {}) is {} s old: ignored", LaunchKindName(launch_kind),
                    *target, age / 1000));
    return;
  }
  s.launch = Launch{CleanText(id->get<std::string>(), 100), launch_kind, *target, ruleset, is_public,
                    paired, 0xFF, *at};
  s.launch->friends = friends && !invite;
  s.launch->invite = invite;
  const char* what = launch_kind == LaunchKind::Direct ? "play Direct with " :
                     launch_kind == LaunchKind::Create ? "create a room" :
                     launch_kind == LaunchKind::Queue  ? "go to the CSS of " :
                                                         "join ";
  Log(fmt::format("launcher asks to {}{}{} (request {})", what, *target, paired ? " (paired)" : "",
                  s.launch->id));
}

// input-delay.json (docs/rooms-protocol.md §5): the player changed the launcher's Input Delay
// while this Dolphin runs. The setting is Dolphin's from now on (Dolphin.ini, which the launcher
// writes too: Dolphin's own save of its settings keeps it), and a running game takes it from its
// next frame, a P+ game or an Other Games room's session alike. With `offlineDelay` (0-9 frames,
// optional) the offline input delay too, from the controllers' next read. Read and deleted.
void PollInputDelayRequest()
{
  const std::string path = OnlineDir() + "input-delay.json";
  if (!File::Exists(path))
    return;
  std::string text;
  const bool read = File::GetSize(path) <= MAX_REQUEST_FILE && File::ReadFileToString(path, text);
  File::Delete(path, File::IfAbsentBehavior::NoConsoleWarning);
  std::unique_lock lk(s_mutex);
  picojson::value v;
  if (!read || !picojson::parse(v, text).empty() || !v.is<picojson::object>())
  {
    Log("input-delay.json unreadable or not a JSON object: ignored");
    return;
  }
  const auto& o = v.get<picojson::object>();
  const auto get = [&](const char* k) -> const picojson::value* {
    const auto it = o.find(k);
    return it == o.end() ? nullptr : &it->second;
  };
  const picojson::value* version = get("version");
  const picojson::value* id = get("id");
  const picojson::value* delay = get("inputDelay");
  const picojson::value* offline = get("offlineDelay");
  if (offline && (!offline->is<double>() ||
                  offline->get<double>() != static_cast<int>(offline->get<double>()) ||
                  offline->get<double>() < 0 ||
                  offline->get<double>() > Gprb::Session::MAX_INPUT_DELAY))
  {
    Log("input-delay.json: an offlineDelay that is not 0-9 frames: ignored");
    offline = nullptr;
  }
  // `inputDelay` may be left out when `offlineDelay` is there: the offline delay alone changed
  // (the online delay a running game plays is not touched).
  const bool delay_ok = delay && delay->is<double>() &&
                        delay->get<double>() == static_cast<int>(delay->get<double>()) &&
                        delay->get<double>() >= Gprb::Session::MIN_DELAY_SETTING &&
                        delay->get<double>() <= Gprb::Session::MAX_INPUT_DELAY;
  if (!version || !version->is<double>() || version->get<double>() != 1 || !id ||
      !id->is<std::string>() || id->get<std::string>().empty() ||
      id->get<std::string>().size() > 100 || !(delay_ok || (!delay && offline)))
  {
    Log("input-delay.json: not version 1 with an id and an inputDelay of -3-9 (or an "
        "offlineDelay of 0-9 alone): ignored");
    return;
  }
  s.delay_request = CleanText(id->get<std::string>(), 100);
  // 1-9 frames or -3 for 0, else a profile: 0 Normal, -1 Aggressive, -2 Smooth
  // (Gprb::Session::DELAY_*).
  const std::optional<int> setting =
      delay ? std::optional<int>(static_cast<int>(delay->get<double>())) : std::nullopt;
  if (setting)
  {
    const std::optional<int> frames = Gprb::Session::DelayFramesFromSetting(*setting);
    Log(!frames ? fmt::format("launcher: input delay {} (request {})",
                              Gprb::Session::DelayLevelName(Gprb::Session::DelayLevel(*setting)),
                              s.delay_request) :
                  fmt::format("launcher: input delay {} (request {})", *frames, s.delay_request));
  }
  const std::optional<int> offline_frames =
      offline ? std::optional<int>(static_cast<int>(offline->get<double>())) : std::nullopt;
  if (offline_frames)
  {
    Log(fmt::format("launcher: offline input delay {} (request {})", *offline_frames,
                    s.delay_request));
  }
  // Outside s_mutex: the config's change callbacks run here.
  lk.unlock();
  if (offline_frames)
    Config::SetBaseOrCurrent(Config::ONLINE_OFFLINE_INPUT_DELAY, *offline_frames);
  if (!setting)
    return;
  Config::SetBaseOrCurrent(Config::ONLINE_INPUT_DELAY, *setting);
  Gprb::Session::SetInputDelay(*setting);
  Machine::SetInputDelay(Machine::DelayFromSetting(*setting));
}

bool BusyScreen(u8 screen)
{
  return screen >= static_cast<u8>(Screen::OnlineBusy);
}

// Dolphin's own view: a search, a session or a room game make the game busy.
struct DolphinBusy
{
  bool searching = false;
  bool in_match = false;
  bool session = false;
};

DolphinBusy QueryBusy()
{
  DolphinBusy b;
  const Client::MatchState ms = Client::GetMatchState();
  b.searching = ms.state == Matchmaking::State::Initializing ||
                ms.state == Matchmaking::State::Matchmaking ||
                ms.state == Matchmaking::State::OpponentConnecting;
  const Gprb::Session::Lobby lobby = Gprb::Session::GetLobby();
  b.session = lobby.active || (ms.state == Matchmaking::State::ConnectionSuccess);
  // A 2v2 party's pair room is the search's waiting room played together, no match (the
  // launcher's "searching": Sarah's, 2026-11-03, it counts only in the queue).
  b.in_match = lobby.in_match && !lobby.pair_room;
  return b;
}

// A game switch's own Play was handed to the game (DecideLaunch, under s_mutex): the loop tells
// GameSwitchKept after the lock (Landed: the card's picture slams as the game's plugin plays its
// confirm sound taking it).
bool s_switch_play_handed = false;

void DecideLaunch(const DolphinBusy& busy, bool logged_in, const std::string& own_code,
                  Clock::time_point now)
{
  // under s_mutex
  if (!s.launch)
    return;
  const Launch l = *s.launch;
  const Screen screen = static_cast<Screen>(s.screen);
  const bool dolphin_busy = busy.searching || busy.session || busy.in_match || s.rg.active;
  // A game switch's reboot: its own Play waits for the new game's boot (the old game, still
  // stopping, shows its search's screen, which would refuse it; board card 1403, 2026-12-09).
  if (l.game_switch && GameSwitchKept::RebootBeforeBoot())
    return;
  // The game is still booting (docs/rooms-protocol.md §5 step 2, a click that launched the game,
  // or one during its boot): the request is accepted at once and kept until the game first shows
  // its menus, at most REQUEST_MAX_AGE_MS from its createdAt. What the game reports before that
  // (the boot's scenes) is not "busy".
  if (!s.reached_menus && !dolphin_busy)
  {
    if (UnixMs() - l.created_ms > REQUEST_MAX_AGE_MS)
    {
      s.launch.reset();
      AnswerLaunch(l.id, "failed", "The game did not reach its menus in time.");
    }
    else if (!l.answered)
    {
      s.launch->answered = true;
      AnswerLaunch(l.id, "accepted", "");
    }
    return;
  }
  // Watching the room's game is not busy (the user's, 2026-10-19): the watch ends first, and the
  // click goes ahead once the game is back on the room CSS.
  if (RoomWatch::Watching())
  {
    RoomWatch::Abort();
    if (!l.answered)
    {
      s.launch->answered = true;
      AnswerLaunch(l.id, "accepted", "");
    }
    return;
  }
  if (dolphin_busy || BusyScreen(s.screen))
  {
    s.launch.reset();
    AnswerLaunch(l.id, "refused",
                 screen == Screen::Other && !dolphin_busy ? TEXT_NOT_MENUS : TEXT_BUSY);
    return;
  }
  // Kept until the user is read (user.json at start-up).
  if (screen == Screen::Unknown || !logged_in)
    return;
  s.launch.reset();
  if (l.kind == LaunchKind::Direct || l.kind == LaunchKind::Queue)
  {
    if (l.kind == LaunchKind::Direct && !own_code.empty() &&
        NormalizeConnectCode(own_code) == l.code)
    {
      AnswerLaunch(l.id, l.answered ? "failed" : "refused", "That's your own code.");
      return;
    }
    if (!l.answered)
      AnswerLaunch(l.id, "accepted", "");
    // A Direct invite: out of any room first (as a room join from a room), then the game goes to
    // the Direct CSS with the code and searches it on lock-in (LOCAL.directJoin). Play unranked /
    // Play ranked the same way, to that mode's CSS (no code; LOCAL.directNumber says the mode).
    s.error.clear();
    s.rejoin.clear();
    if (s.view || s.pending)
    {
      s.pending.reset();
      s.pending_launch.clear();
      if (s.view)
      {
        Request leave;
        leave.op = Op::Leave;
        s.outbox.push_back(leave);
      }
      ClearRoom();
      Log(l.kind == LaunchKind::Queue ? "left the room for the launcher's Play" :
                                        "left the room for the Direct invite");
    }
    if (l.kind == LaunchKind::Queue)
    {
      s.direct_code.clear();
      // LOCAL.directNumber (ppom.h DirectQueue): 1 Unranked, 2 Ranked, 4 the 2V2 CSS;
      // DIRECT_QUEUE_PAIRED with it: its search skips the waiting room.
      s.direct_queue = l.code == "ranked" ? 2 : l.code == "twos" ? 4 : 1;
      if (l.paired)
        s.direct_queue |= DIRECT_QUEUE_PAIRED;
      s.direct_kind = l.paired && l.char_kind < 0xFF ? static_cast<u8>(l.char_kind + 1) : 0;
      ++s.direct_seq;
      if (l.game_switch)
        s_switch_play_handed = true;
      Log(fmt::format("launcher Play: the game goes to the {} CSS{} (direct {})", l.code,
                      l.paired ? ", its search paired" : "", s.direct_seq));
      ++s.serial;
      return;
    }
    s.direct_code = l.code;
    s.direct_queue = 0;
    s.direct_kind = 0;
    ++s.direct_seq;
    Log(fmt::format("Direct invite: the game plays {} (direct {})", l.code, s.direct_seq));
    ++s.serial;
    return;
  }
  if (!l.answered)
    AnswerLaunch(l.id, "accepted", "");
  if (l.kind == LaunchKind::Create)
  {
    // As WITH FRIENDS > Create Room (public, the in-game default, unless the request says
    // friends only, invite only or private): out of any room first, then room-create; the game
    // goes to the new room's CSS (LOCAL.roomCreate) and does not send a create of its own. mm's
    // refusal ("Too many rooms. Wait a moment.", "No rooms free. Try later.") answers the request
    // `failed` (Handle, RoomError).
    Request r;
    r.op = Op::Create;
    r.flag = l.is_public;
    r.friends = l.friends;
    r.invite = l.invite;
    r.ruleset = l.ruleset;
    s.error.clear();
    s.rejoin.clear();
    s.leave_before_pending = s.view.has_value() && s.conn == Conn::Online;
    s.create_left = s.view ? s.view->code : std::string();
    if (s.view)
      Log(fmt::format("leaving {} for the launcher's create", s.view->code));
    s.pending = r;
    s.pending_sent = false;
    s.pending_since = now;
    s.pending_launch = l.id;
    s.conn_hold = false;
    ClearRoom();  // phase Joining (the pending create)
    ++s.create_seq;
    RestartAway();
    ++s.serial;
    return;
  }
  Request r;
  r.op = Op::Join;
  r.code = l.code;
  s.error.clear();
  s.pending = r;
  s.pending_sent = false;
  s.pending_since = now;
  s.pending_launch = l.id;
  s.conn_hold = false;
  if (s.phase != Phase::In)
    s.phase = Phase::Joining;
  ++s.join_seq;
  RestartAway();
  ++s.serial;
}

// SetScene / SetGame: their own lock, taken last (inside s_mutex here, alone from the CPU thread),
// so the session's callers never wait on the rooms thread.
std::mutex s_activity_mutex;
std::string s_scene;
picojson::value s_game;

void WriteGameStatus(const DolphinBusy& busy, Clock::time_point now, bool force)
{
  picojson::object o;
  std::string content_key;
  const int delay_setting = Config::Get(Config::ONLINE_INPUT_DELAY);
  const int offline_setting = Config::Get(Config::ONLINE_OFFLINE_INPUT_DELAY);
  const int offline_now = Gprb::OfflineInputDelayFrames();
  const int machine_delay = Machine::CurrentInputDelay();
  const int current = machine_delay >= 0 ? machine_delay : Gprb::Session::CurrentInputDelay();
  const std::optional<bool> focused = BrawlOnline::GetEngine().WindowFocused();
  // The running Unranked / Ranked search, for the launcher's queue box (asked before s_mutex: the
  // client and the build have locks of their own): its mode, the games it plays (SearchGames: the
  // list's, this game first; this game alone with "this game only").
  const auto search_mode = busy.searching ? Client::SearchMode() : std::nullopt;
  const bool searching_queue =
      search_mode == Matchmaking::Mode::Unranked || search_mode == Matchmaking::Mode::Ranked;
  picojson::array search_games;
  if (searching_queue)
  {
    size_t count = 0;
    std::string own;
    const std::string all = SearchGames::Names(GameBuild::Key(), &count, &own);
    if (SearchGames::Get().only_this)
    {
      search_games.emplace_back(own);
    }
    else
    {
      size_t at = 0;
      while (at <= all.size())
      {
        const size_t comma = std::min(all.find(", ", at), all.size());
        search_games.emplace_back(all.substr(at, comma - at));
        at = comma + 2;
      }
    }
  }
  {
    std::lock_guard lk(s_mutex);
    const Screen screen = static_cast<Screen>(s.screen);
    const char* name = "other";
    switch (screen)
    {
    case Screen::Menus:
      name = "menus";
      break;
    case Screen::OnlineCss:
      name = "online-css";
      break;
    case Screen::Room:
      name = "room";
      break;
    case Screen::OnlineBusy:
      name = "searching";
      break;
    case Screen::Match:
      name = "match";
      break;
    case Screen::Offline:
      name = "single-player";
      break;
    default:
      break;
    }
    // Booting (no menu seen yet): idle for the launcher, whose click is then held (DecideLaunch).
    bool is_busy = s.reached_menus && (screen == Screen::Unknown || BusyScreen(s.screen));
    if (!s.reached_menus)
      name = "other";
    if (busy.in_match)
      name = "match", is_busy = true;
    else if (busy.searching || s.rg.active)
      name = "searching", is_busy = true;
    else if (busy.session)
      is_busy = true;
    o["version"] = picojson::value(1.0);
    o["state"] = picojson::value(is_busy ? "busy" : "idle");
    o["screen"] = picojson::value(name);
    o["room"] = s.phase == Phase::In && s.view ? picojson::value(s.view->code) : picojson::value();
    o["pid"] = picojson::value(static_cast<double>(Pid()));
    if (focused)
      o["focused"] = picojson::value(*focused);
    o["lastRequest"] = s.last_request;
    // (and when it started)
    if (searching_queue)
    {
      if (s.search_since.empty())
        s.search_since = IsoUtcNow();
      picojson::object search;
      search["mode"] = picojson::value(search_mode == Matchmaking::Mode::Ranked ? "ranked" : "unranked");
      search["games"] = picojson::value(search_games);
      search["startedAt"] = picojson::value(s.search_since);
      o["search"] = picojson::value(search);
    }
    else
    {
      s.search_since.clear();
    }
    if (!s.switch_to.is<picojson::null>())
      o["switchTo"] = s.switch_to;
    if (!s.make_snapshot.is<picojson::null>())
      o["makeSnapshot"] = s.make_snapshot;
    // The Input Delay setting this Dolphin plays with (0: automatic), the running game's delay
    // (null: none runs), the offline input delay's frames and those its controllers have now (0
    // while anything online runs), and the last input-delay.json taken.
    picojson::object delay;
    delay["setting"] = picojson::value(static_cast<double>(delay_setting));
    delay["current"] = current >= 0 ? picojson::value(static_cast<double>(current)) : picojson::value();
    delay["offline"] = picojson::value(static_cast<double>(offline_setting));
    delay["offlineNow"] = picojson::value(static_cast<double>(offline_now));
    delay["request"] = s.delay_request.empty() ? picojson::value() : picojson::value(s.delay_request);
    o["inputDelay"] = picojson::value(delay);
    // EmissaryRecomp only (mm tells no other engine): the release to update to, and when the
    // player pressed Update Now in game (null before).
    s.status_busy = is_busy;
    if (!s.emissary_update.empty())
    {
      picojson::object update;
      update["version"] = picojson::value(s.emissary_update);
      update["requested"] = s.update_requested.empty() ? picojson::value() :
                                                         picojson::value(s.update_requested);
      o["emissaryUpdate"] = picojson::value(update);
    }
    {
      std::lock_guard alk(s_activity_mutex);
      o["scene"] = s_scene.empty() ? picojson::value() : picojson::value(s_scene);
      o["game"] = busy.in_match ? s_game : picojson::value();
    }
    content_key = picojson::value(o).serialize();
    if (!force && content_key == s.status_written && now - s.status_at < STATUS_EVERY)
      return;
    s.status_written = content_key;
    s.status_at = now;
  }
  o["updatedAt"] = picojson::value(IsoUtcNow());
  const std::string dir = OnlineDir();
  File::CreateFullPath(dir);
  const std::string tmp = dir + "game-status.json.tmp";
  const std::string path = dir + "game-status.json";
  if (!File::WriteStringToFile(tmp, picojson::value(o).serialize(true)) || !File::Rename(tmp, path))
    WARN_LOG_FMT(NETPLAY, "Rooms: cannot write {}", path);
}

// ---- A room's game ----

void StartGame(const RoomGame& g, u8 pickers)
{
  Client::SearchOptions o;
  o.settings.mode = Matchmaking::Mode::Teams;
  o.settings.connect_code = g.code;
  o.hand_off = true;
  o.room_host_port = g.host;
  o.room_teams = g.teams;
  o.room_team_colors = g.teams && g.team_colors;
  o.room_tournament = g.tournament;
  o.room_pickers = pickers;
  o.room_code = g.code;
  NOTICE_LOG_FMT(NETPLAY,
                 "Rooms: room {} starts: ticket in mode 3, host P{}, teams {}{}, pickers {:#x}",
                 g.code, g.host, g.teams, g.teams && g.team_colors ? " (team colours)" : "", pickers);
  auto error = Client::FindMatch(o);
  if (error)
  {
    // A search or connection left over (Direct): the room's game replaces it.
    Client::Cleanup();
    error = Client::FindMatch(o);
  }
  if (error)
  {
    std::lock_guard lk(s_mutex);
    Log(fmt::format("cannot start the room's game: {}", *error));
  }
}

// The room's game is over (played, or failed): the session ends, mm hears room-back.
void EndGame(bool played, const std::string& error, std::optional<u8> pickers, bool back,
             std::chrono::seconds shown = ERROR_SHOWN)
{
  Client::Cleanup();
  std::lock_guard lk(s_mutex);
  if (!s.rg.active)
    return;
  // A set's session played several games: the room's game numbers go on after all of them.
  const u32 games = std::max<u32>(1, s.rg.games);
  const auto wins = played ? s.rg.wins : std::nullopt;
  s.last_match_id = s.rg.match_id;
  s.rg = RoomGame{};
  // The time away from the room CSS counts from the game's end (a set's session can end with
  // the game on the stage select).
  RestartAway();
  s.game += games;
  if ((s.game & 0xFF) == 0)  // the game's lock-in carries the number in a byte; 0 is none
    ++s.game;
  if (pickers)
    s.pickers = *pickers & 0x0F;
  // A ruleset that strikes, draws or plays a set leaves no stage to the last game's loser.
  if (s.view && !s.view->ruleset.LoserPicks())
    s.pickers = 0;
  if (played)
    ++s.games_done;
  else
    ++s.games_failed;
  if (back)
  {
    Request r;
    r.op = Op::Back;
    // Who picks the next stage as this game saw it end: mm carries it to the next game's
    // players, who may not have played this one.
    r.pickers = s.pickers;
    r.wins = wins;
    s.back_wins = wins;
    s.outbox.push_back(r);
    s.next_back = Clock::now() + READY_RETRY;
  }
  if (!error.empty())
    SetError(error, shown);
  s.last_game_end = played ? "played" : error;
  ++s.serial;
  Log(fmt::format("room game {} ({}); next game {}, pickers {:#x}", played ? "over" : "failed",
                  error.empty() ? "ok" : error, s.game, s.pickers));
}

void ReportSetSteps(const GameSetup::StepReport& step)
{
  Request r;
  r.op = Op::Step;
  r.game = step.set_game;
  r.actions = step.actions;
  r.flag = step.match_started;
  std::lock_guard lk(s_mutex);
  if (!s.view || !RequestJson(r))
    return;
  s.outbox.push_back(r);
  Log(fmt::format("set game {} steps: {}+{}{}", step.set_game, step.actions[0].size(),
                  step.actions[1].size(), step.match_started ? ", match started" : ""));
}

void SuperviseGame(Clock::time_point now)
{
  RoomGame g;
  u8 screen;
  bool results;
  {
    std::lock_guard lk(s_mutex);
    if (!s.rg.active)
      return;
    g = s.rg;
    screen = s.screen;
    results = s.results;
  }
  if (g.abort)
  {
    EndGame(false, "", std::nullopt, false);
    return;
  }
  const Client::MatchState ms = Client::GetMatchState();
  const Gprb::Session::Lobby lobby = Gprb::Session::GetLobby();
  if (!g.saw_session && ms.state == Matchmaking::State::ErrorEncountered)
  {
    // The players this one could not reach: the server names each pair to the whole room.
    // (PPR_TEST_ROOM_NO_UNREACHABLE: tests of the others' own timeout.)
    if (ms.match && ms.match->match_id == g.match_id && !ms.match->unreachable_ports.empty() &&
        !std::getenv("PPR_TEST_ROOM_NO_UNREACHABLE"))
    {
      Request r;
      r.op = Op::Unreachable;
      r.match_id = g.match_id;
      r.ports = ms.match->unreachable_ports;
      std::lock_guard lk(s_mutex);
      if (s.view && RequestJson(r))
      {
        s.outbox.push_back(r);
        Log(fmt::format("could not connect to slot(s) {}", fmt::join(r.ports, ", ")));
      }
    }
    EndGame(false, ms.error.empty() ? std::string("Could not connect to players.") : ms.error,
            std::nullopt, true, CONNECT_ERROR_SHOWN);
    return;
  }
  if (!g.saw_session && ms.handoff == "failed")
  {
    EndGame(false, "Could not start the game.", std::nullopt, true);
    return;
  }
  if (lobby.active)
    g.saw_session = true;
  if (lobby.in_match)
    g.saw_match = true;
  // The room's win stars (bug report #196): the session counts every game it saw end.
  if (lobby.active && lobby.quit_left)
    g.quit_left = true;
  if (g.quit_left)
    g.wins.reset();
  else if (lobby.active)
    g.wins = lobby.session_wins;
  // A set's steps so far, kept by the server for a session that starts again (room-rules.md A).
  if (g.set)
  {
    if (const auto step = GameSetup::TakeStepReport())
      ReportSetSteps(*step);
  }
  // The host ended the set (RULES > SET > End set) between its games: the set is gone from the
  // room's state. The session ends with it and everyone is back on the room's CSS (never in a
  // match: the server refuses End set once the game's match started).
  // A tournament set's room does the same when the tournament's count of the set changed (a game
  // its players reported, staff's word) or staff held it: the next game starts from the room's
  // CSS with the tournament's score, and the room's status line says what holds it. Nobody's
  // host did anything there, so nothing says so.
  bool set_ended = false;
  bool tournament = false;
  {
    std::lock_guard lk(s_mutex);
    set_ended = g.set && s.view && !s.view->set && s.rg.active && s.rg.match_id == g.match_id;
    tournament = s.view && s.view->tournament;
  }
  if (set_ended && !lobby.in_match)
  {
    {
      std::lock_guard lk(s_mutex);
      Log(tournament ? "the tournament changed the set: the session ends" :
                       "the host ended the set: the session ends");
    }
    EndGame(true, tournament ? std::string() : std::string("The host ended the set."), std::nullopt,
            true);
    return;
  }
  // The match is over once the game has left its scene (the game shows DISCONNECTED or DESYNC
  // DETECTED from LOCAL, which the cleanup would clear).
  const bool match_over =
      g.saw_match && !lobby.in_match && !(lobby.active && lobby.after_match);
  if (match_over && !g.match_ended)
    g.match_ended = now;
  if (g.saw_match && !lobby.in_match && lobby.active && !g.pickers)
    g.pickers = lobby.stage_pickers;
  // This player quit the match (the pause screen's quit, 3-4 players) and left before the game
  // ended: it is not placed, so it never picks the next stage, and the others' result (which this
  // machine does not see) decides who does.
  if (lobby.quit_left && !g.pickers)
    g.pickers = 0;
  // The results screen after it is the match's for the launcher and the room's AWAY_LEAVE, but the
  // room's game is over: the others need not wait for it.
  const bool scene_left =
      results ? true :
      screen == static_cast<u8>(Screen::Unknown) ?
          (g.match_ended && now - *g.match_ended > MATCH_SCENE_GRACE) :
          screen != static_cast<u8>(Screen::Match);
  {
    std::lock_guard lk(s_mutex);
    if (s.rg.active && s.rg.match_id == g.match_id)
    {
      s.rg.saw_session = g.saw_session;
      s.rg.saw_match = g.saw_match;
      s.rg.match_ended = g.match_ended;
      s.rg.pickers = g.pickers;
      s.rg.wins = g.wins;
      s.rg.quit_left = g.quit_left;
    }
  }
  if (match_over && scene_left && g.set && !GameSetup::SetDone() && lobby.active)
  {
    // A set's game is over and the set is not: the session goes on to the next game (its steps,
    // then the match), watched like the first.
    std::lock_guard lk(s_mutex);
    if (s.rg.active && s.rg.match_id == g.match_id)
    {
      ++s.rg.games;
      s.rg.saw_match = false;
      s.rg.match_ended.reset();
      s.rg.pickers.reset();
      Log(fmt::format("set game over; the set goes on ({} played)", s.rg.games));
    }
    return;
  }
  if (match_over && scene_left && !g.set && lobby.active && lobby.setup_ready)
  {
    // A 1v1's salty runback (L+R+Y with the quit) outside a set: the session has set its next
    // game up as the same match on every machine, and the game goes from the match straight into
    // it (docs/game-code.md §11). The session goes on, watched like the first game; ending it
    // here left both games playing the runback alone, each local pad driving P1 (prod
    // 2026-10-13). Nothing else sets a next game up in a room game without a set.
    std::lock_guard lk(s_mutex);
    if (s.rg.active && s.rg.match_id == g.match_id)
    {
      ++s.rg.games;
      s.rg.saw_match = false;
      s.rg.match_ended.reset();
      s.rg.pickers.reset();
      Log(fmt::format("game run back: the session plays it again ({} played)", s.rg.games));
    }
    return;
  }
  if (match_over && scene_left)
  {
    {
      std::lock_guard lk(s_mutex);
      if (s.rg.active)
        ++s.rg.games;
    }
    EndGame(true, "", g.pickers, true);
    return;
  }
  if (g.saw_session && !g.saw_match && !lobby.active)
  {
    // The session gave up on players it never heard from (their own connect to another player
    // failed; the server's room-unreachable, which names the pair, normally comes first).
    std::string text = TEXT_PLAYERS_LOST;
    if (lobby.unheard != 0)
    {
      std::lock_guard lk(s_mutex);
      std::vector<std::string> names;
      for (int port = 0; port < ROOM_SLOTS; ++port)
      {
        if (lobby.unheard & (1 << port))
          names.push_back(SlotName(port + 1));
      }
      text = fmt::format("Could not connect to players: {}", fmt::join(names, ", "));
    }
    EndGame(false, text, std::nullopt, true, lobby.unheard != 0 ? CONNECT_ERROR_SHOWN : ERROR_SHOWN);
    return;
  }
  if ((!g.saw_session && now - g.started > START_GUARD) || now - g.started > GAME_GUARD)
    EndGame(false, "Could not connect to players.", std::nullopt, true);
}

// ---- The thread ----

void Thread()
{
  Common::SetCurrentThreadName("Rooms");
  if (enet_initialize() != 0)
  {
    ERROR_LOG_FMT(NETPLAY, "Rooms: enet_initialize failed");
    return;
  }
  ENetHost* host = nullptr;
  ENetPeer* peer = nullptr;
  Clock::time_point conn_started{};
  // The build of the game the connection's `hello` named (Online/GameBuild.h).
  std::string hello_game;
  Clock::time_point next_file{};
  bool was_logged_in = false;
  bool was_twos_busy = false;
  // The chat identity (docs/chat-protocol.md §1), read or made once, before any lock is held.
  const std::string chat_key = Chat::IdentityPublicKeyHex();

  const auto close = [&](bool polite) {
    if (!host)
      return;
    if (peer && polite)
    {
      enet_peer_disconnect(peer, 0);
      ENetEvent ev;
      const auto until = Clock::now() + 300ms;
      while (Clock::now() < until && enet_host_service(host, &ev, 20) >= 0)
      {
        if (ev.type == ENET_EVENT_TYPE_RECEIVE)
          enet_packet_destroy(ev.packet);
        if (ev.type == ENET_EVENT_TYPE_DISCONNECT)
          break;
      }
    }
    enet_host_destroy(host);
    host = nullptr;
    peer = nullptr;
  };

  while (s_run)
  {
    const auto now = Clock::now();
    User& user = Client::GetUser();
    const UserInfo info = user.GetUserInfo();
    const bool logged_in = user.IsLoggedIn() && !info.uid.empty() && !info.play_key.empty();

    // The connection waits for the game's build (known once its plugin is up, a few seconds
    // after boot): `hello` names it, so nothing the game or the launcher asks comes before mm
    // knows it. A whole-machine session's game has no plugin and is not waited for.
    bool build_ready = false;

    // Logged out (or another account): close; the room is gone with the connection.
    bool want = false;
    {
      std::lock_guard lk(s_mutex);
      // A create or join the launcher handed over waits for the build itself (a slow boot is
      // not a game without the plugin), and does not time out meanwhile.
      build_ready = GameBuild::ReadyForHello(Machine::IsArmed(),
                                             s.pending ? GameBuild::REQUEST_WAIT_SECONDS :
                                                         GameBuild::HELLO_WAIT_SECONDS);
      if (!build_ready && s.pending)
        s.pending_since = now;
      // The game's build is not the one `hello` named (another game was booted in this Dolphin,
      // or this one's plugin came up after the wait): a new connection, unless a room would go
      // with it. A request that is still pending goes again on the new one, under the right
      // build. Never under a whole-machine session, whose connection names no build.
      if (host && s.conn == Conn::Online && !s.view && s.rejoin.empty() && !Machine::IsArmed())
      {
        const std::string game = GameBuild::Key();
        if (!game.empty() && game != hello_game)
        {
          Log(fmt::format("the game is now {}: connecting again", game));
          OnDropped(now, "another game", false);
          s.attempts = 0;
          s.next_attempt = now;
          close(true);
        }
      }
      if (host && (!logged_in || info.uid != s.conn_uid))
      {
        OnDropped(now, logged_in ? "another account" : "logged out", false);
        s.rejoin.clear();
        s.attempts = 0;
        s.next_attempt = now;
        if (!logged_in && s.rg.active)
          Log("logged out during a room game");
        close(true);
      }
      if (!logged_in && was_logged_in)
      {
        s.pending.reset();
        s.pending_launch.clear();
        ClearRoom();
      }
      want = logged_in && !s.conn_hold;
      // A create/join that waited too long for the connection: tell the player why.
      if (s.pending && now - s.pending_since > PENDING_TIMEOUT)
      {
        const std::string why = !logged_in              ? TEXT_LOGIN :
                                !s.conn_error.empty() && s.conn != Conn::Online ? s.conn_error :
                                                          std::string(TEXT_NO_SERVER);
        if (!s.pending_launch.empty())
          AnswerLaunch(s.pending_launch, "failed", why);
        s.pending.reset();
        s.pending_launch.clear();
        s.phase = s.view ? Phase::In : Phase::None;
        SetError(why);
      }
    }
    was_logged_in = logged_in;

    // Connect.
    if (want && !host && build_ready)
    {
      bool due;
      {
        std::lock_guard lk(s_mutex);
        due = now >= s.next_attempt;
      }
      if (due)
      {
        ENetAddress addr{};
        const std::string mm_host = Config::GetMatchmakingHost();
        host = enet_host_create(nullptr, 1, MM_CHANNELS, 0, 0);
        if (host)
        {
          host->maximumPacketSize = 64 * 1024;
          host->maximumWaitingData = 256 * 1024;
        }
        // Outside the lock: it can take seconds while the player's DNS is broken, and the first
        // check of the adapter chosen in the launcher (Online/ChosenAdapter.h).
        const bool resolved = host && ServerAddress::Resolve(mm_host, &addr);
        if (resolved)
          ChosenAdapter::Use(host->socket, ChosenAdapter::Current([] { return !s_run.load(); }));
        std::lock_guard lk(s_mutex);
        if (!resolved)
        {
          close(false);
          OnDropped(now, TEXT_NO_SERVER, false);
        }
        else
        {
          addr.port = static_cast<enet_uint16>(Config::GetMatchmakingPort());
          peer = enet_host_connect(host, &addr, MM_CHANNELS, 0);
          if (!peer)
          {
            close(false);
            OnDropped(now, TEXT_NO_SERVER, false);
          }
          else
          {
            enet_peer_timeout(peer, 32, 5000, 10000);
            s.conn = Conn::Connecting;
            s.conn_uid = info.uid;
            ++s.connects;
            conn_started = now;
            Log(fmt::format("connecting to {}:{}", mm_host, Config::GetMatchmakingPort()));
          }
        }
      }
    }

    // A 2v2 search or group runs (docs/design/2v2.md): the party's readies are then the
    // session's, and the party is not left for the screens it shows meanwhile.
    const bool twos_busy = Client::SearchMode() == Matchmaking::Mode::Twos || Gprb::Session::GetLobby().active;
    if (was_twos_busy && !twos_busy)
    {
      // The time away from the party's CSS counts from the search's or group's end (the game is
      // on its way back from the group's CSS or the waiting room).
      std::lock_guard lk(s_mutex);
      RestartAway();
    }
    was_twos_busy = twos_busy;

    // Network.
    if (host)
    {
      ENetEvent ev;
      int n;
      Actions actions;
      while (host && (n = enet_host_service(host, &ev, 0)) > 0)
      {
        std::unique_lock lk(s_mutex);
        if (ev.type == ENET_EVENT_TYPE_CONNECT)
        {
          const BrawlOnline::EngineIdentity engine = BrawlOnline::ThisEngine();
          hello_game = GameBuild::Key();
          Send(peer, HelloJson(info.uid, info.play_key, APP_VERSION, APP_PLATFORM, chat_key,
                               engine.name, engine.version, hello_game));
          s.conn = Conn::Hello;
          ++s.hellos;
          conn_started = now;
        }
        else if (ev.type == ENET_EVENT_TYPE_RECEIVE && ev.channelID == RoomWatch::CHANNEL)
        {
          // The room's game this player watches (Online/RoomWatch.h): binary, outside the lock.
          const std::vector<u8> data(ev.packet->data, ev.packet->data + ev.packet->dataLength);
          enet_packet_destroy(ev.packet);
          ++s.received;
          lk.unlock();
          RoomWatch::OnPacket(data);
          lk.lock();
        }
        else if (ev.type == ENET_EVENT_TYPE_RECEIVE)
        {
          const std::string text(reinterpret_cast<const char*>(ev.packet->data),
                                 ev.packet->dataLength);
          enet_packet_destroy(ev.packet);
          // Chat checks and decrypts outside the room lock (the CPU thread reads the room);
          // spectating and Brawl Mods rooms (ModsRoom.h) take their own messages there too.
          lk.unlock();
          const bool chat = Chat::OnServerMessage(text) || Spectate::OnServerMessage(text) ||
                            ModsRoom::OnServerMessage(text);
          lk.lock();
          if (chat)
          {
            ++s.received;
            continue;
          }
          Handle(Parse(text), &actions, now);
          if (actions.drop)
            break;
        }
        else if (ev.type == ENET_EVENT_TYPE_DISCONNECT)
        {
          close(false);
          OnDropped(now, s.conn_error.empty() ? TEXT_LOST : s.conn_error, true);
        }
      }
      if (actions.drop && host)
      {
        close(true);
        std::lock_guard lk(s_mutex);
        OnDropped(now, s.conn_error, true);
      }
      if (actions.start_game)
        StartGame(actions.start, actions.pickers);
      if (actions.abort_game)
        EndGame(false, "", std::nullopt, false);
      if (!actions.fail_game.empty())
        EndGame(false, actions.fail_game, std::nullopt, true, CONNECT_ERROR_SHOWN);
      for (const std::string& line : actions.notices)
        Chat::AddNotice(line);
      if (!actions.twos_off.empty())
        Gprb::Session::TwosMatchOff(actions.twos_off);

      // Chat's outgoing messages, signed and encrypted outside the room lock; a Brawl Mods
      // room's requests; the waiting room's speed checks.
      bool online;
      bool game_alive;
      u64 connection;
      {
        std::lock_guard lk(s_mutex);
        online = host && s.conn == Conn::Online;
        game_alive = online && s.mm_game_alive;
        connection = s.connects;
      }
      std::vector<std::string> chat_out =
          online ? Chat::TakeOutbox() : std::vector<std::string>{};
      if (online)
      {
        for (std::string& m : ModsRoom::TakeOutbox(connection))
          chat_out.push_back(std::move(m));
        for (std::string& m : SpeedCheck::TakeOutbox())
          chat_out.push_back(std::move(m));
      }
      // While the game runs (Online/GameAlive.h); none once it froze, with this thread still up.
      if (auto alive = GameAlive::Service(now, game_alive, connection, Ranked::InSet()))
        chat_out.push_back(std::move(*alive));
      // Spectating's upload (Online/Spectate.h): it backs off on the game's health and on what
      // is still unacknowledged to mm, before the game feels anything. The round trip is ENet's
      // smoothed one (roundTripTime); lastRoundTripTime is the lowest of the last 5 s throttle
      // window and lags a queue that builds.
      const Gprb::Session::LinkHealth lh = Gprb::Session::GetLinkHealth();
      const Spectate::Outgoing spectate_out = Spectate::Service(
          now, online, online && peer ? UnackedBytes(peer) : 0,
          Spectate::Health{lh.running, lh.late_frames, lh.rollback_avg, lh.ping_ms,
                           online && peer ? static_cast<double>(peer->roundTripTime) : -1.0});
      // Watching the room's game from the room CSS (Online/RoomWatch.h).
      RoomWatch::RoomInfo watch;
      {
        std::lock_guard lk(s_mutex);
        watch.online = online;
        watch.connection = connection;
        // (A 2v2 party has no game to watch: its players play theirs in the queue; mm refuses
        // room-watch there, "Not in a 2v2 party.")
        watch.in_room = s.phase == Phase::In && s.view.has_value() && !s.view->twos;
        if (watch.in_room)
        {
          const View& v = *s.view;
          watch.room_in_game = v.status == Status::InGame;
          const auto& me = v.slots[v.you - 1].player;
          watch.me_in_game = me && me->in_game;
        }
        watch.own_game = s.rg.active;
        watch.screen = s.screen;
      }
      const std::vector<std::string> watch_out = RoomWatch::Service(now, watch);

      std::lock_guard lk(s_mutex);
      if (host && (s.conn == Conn::Connecting || s.conn == Conn::Hello) &&
          now - conn_started > (s.conn == Conn::Connecting ? CONNECT_TIMEOUT : HELLO_TIMEOUT))
      {
        close(false);
        OnDropped(now, TEXT_NO_SERVER, false);
        ChosenAdapter::Forget();
      }
      if (host && s.conn == Conn::Online)
      {
        // A create or join waiting for the connection goes first; then the queued ops.
        if (s.pending && !s.pending_sent)
        {
          if (s.leave_before_pending)
          {
            Request leave;
            leave.op = Op::Leave;
            Send(peer, *RequestJson(leave));
            ++s.sent;
            Log("sent room-leave (before the launcher's create)");
            s.leave_before_pending = false;
          }
          if (const auto json = RequestJson(*s.pending))
          {
            Send(peer, *json);
            ++s.sent;
            Log(fmt::format("sent {} {}", OpName(s.pending->op), s.pending->code));
          }
          s.pending_sent = true;
          s.pending_since = now;
          ++s.serial;
        }
        for (const std::string& json : chat_out)
        {
          Send(peer, json);
          ++s.sent;
        }
        for (const std::string& json : spectate_out.json)
        {
          Send(peer, json);
          ++s.sent;
        }
        for (const std::vector<u8>& data : spectate_out.data)
          SendData(peer, data);
        for (const std::string& json : watch_out)
        {
          Send(peer, json);
          ++s.sent;
          Log(fmt::format("sent {}", json));
        }
        while (!s.outbox.empty())
        {
          const Request r = s.outbox.front();
          s.outbox.pop_front();
          if (const auto json = RequestJson(r))
          {
            Send(peer, *json);
            ++s.sent;
            Log(fmt::format("sent {}", *json));
          }
        }
        // The results screen, told when it comes and goes: after the game's room-back (outbox above),
        // so the room is between games and shows this player there.
        if (s.phase != Phase::In || !s.view)
          s.results_sent = false;
        else if (s.results != s.results_sent && !s.rg.active)
        {
          Request r;
          r.op = Op::Results;
          r.flag = s.results;
          const auto json = RequestJson(r);
          Send(peer, *json);
          ++s.sent;
          s.results_sent = s.results;
          Log(fmt::format("sent {}", *json));
        }
        // The lock-in -> room-ready, when it differs from what the server shows. A 2v2 party:
        // only on the party's CSS, never while its 2v2 search or group runs (the lock-ins are then
        // the 2v2 session's own; mm takes the search's ticket as the ready).
        if (s.phase == Phase::In && s.view && !s.rg.active && now >= s.next_ready &&
            !(s.view->twos && twos_busy))
        {
          const View& v = *s.view;
          const auto& me = v.slots[v.you - 1].player;
          const bool may = v.status == Status::Waiting || (v.twos && v.status == Status::Searching) ||
                           (v.status == Status::InGame && me && !me->in_game);
          // Never a ready while sitting out: mm would take it as playing again, and the host's SIT
          // OUT on a ready player would be undone by the lock-in the game has not taken back yet.
          const bool want_ready = s.lock_ready && s.lock_game == (s.game & 0xFF) &&
                                  s.lock_char != 0xFF && !(me && me->sitting_out);
          // Not ready: the coin placed on the CSS (the game's lock-in without its ready), shown to
          // the others; none while it is in the hand. Only to an mm that shows it (an older one
          // keeps no pick, so it would be sent again and again).
          const bool placed = s.lock_game == (s.game & 0xFF) && s.lock_char != 0xFF &&
                              (want_ready || v.sit_out_known);
          const std::optional<u8> want_char =
              placed ? std::optional<u8>(s.lock_char) : std::nullopt;
          const std::optional<u8> want_costume =
              placed ? std::optional<u8>(s.lock_costume) : std::nullopt;
          const std::string want_skin = placed ? s.lock_skin : std::string();
          const bool pick_differs = me && (me->character != want_char ||
                                           (want_char && me->costume != want_costume) ||
                                           want_skin != s.sent_skin);
          const bool pick_settled = want_ready || now - s.pick_changed >= PICK_SETTLE;
          // The picked stock count, only under the room's stock control (the server shows it
          // only then, so anything else would be sent again and again).
          const std::optional<u8> stocks =
              v.rules && v.rules->stock_control && s.lock_stocks >= 1 &&
                      s.lock_stocks <= MAX_PICKED_STOCKS ?
                  std::optional<u8>(s.lock_stocks) :
                  std::nullopt;
          // The picked HP, only in the room's stamina matches (as the stocks).
          const std::optional<u16> hp =
              v.rules && v.rules->special[0] == 2 && s.lock_hp >= 1 && s.lock_hp <= MAX_PICKED_HP ?
                  std::optional<u16>(s.lock_hp) :
                  std::nullopt;
          if (may && me &&
              (want_ready != me->ready || (want_ready && (me->stocks != stocks || me->hp != hp)) ||
               (pick_differs && (want_ready || v.sit_out_known) && pick_settled)))
          {
            Request r;
            r.op = Op::Ready;
            r.flag = want_ready;
            r.character = want_char;
            r.costume = want_costume;
            r.skin = want_skin;
            r.stocks = want_ready ? stocks : std::nullopt;
            r.hp = want_ready ? hp : std::nullopt;
            if (const auto json = RequestJson(r))
            {
              Send(peer, *json);
              ++s.sent;
              s.sent_skin = want_skin;
              Log(fmt::format("sent {}", *json));
            }
            s.next_ready = now + READY_RETRY;
          }
        }
        // A 2v2 party whose group ended for this player: back on the party's CSS (no search, no
        // session), the party is told (mm took this player as in the match). A room the same: mm
        // keeps a dropped player's slot as it was, and the room-back can go with the connection
        // (bug report #1102), which would leave the room in the game.
        if (s.phase == Phase::In && s.view && !twos_busy && !s.rg.active &&
            s.screen == static_cast<u8>(Screen::Room) && now >= s.next_back)
        {
          const auto& me = s.view->slots[s.view->you - 1].player;
          if (me && me->in_game)
          {
            Request r;
            r.op = Op::Back;
            Send(peer, *RequestJson(r));
            ++s.sent;
            s.next_back = now + READY_RETRY;
            Log("back on the room's CSS: sent room-back");
          }
        }
        // The game left the room CSS without leaving the room: leave for it. Not a 2v2 party
        // while its search or group runs: the game shows the group's CSS and the waiting room
        // meanwhile, and the party can be Waiting then (a player searching again after the group
        // ended, the partner not), where leaving it failed the search ("You are not in this
        // party.", bug #262).
        if (s.phase == Phase::In && s.view && !s.rg.active && s.view->status == Status::Waiting &&
            !(s.view->twos && twos_busy) && s.away_since &&
            now - *s.away_since >
                (s.screen == static_cast<u8>(Screen::OnlineBusy) ? AWAY_LEAVE_BUSY : AWAY_LEAVE))
        {
          Request r;
          r.op = Op::Leave;
          Send(peer, *RequestJson(r));
          ++s.sent;
          RestartAway();
          Log("the game is away from the room CSS: left the room");
        }
      }
    }

    SuperviseGame(now);

    // Files. A game switch's own Play is decided every tick, not every FILE_POLL: the switched-to
    // game takes it at once (docs/design/game-switch.md §4.8, the card's picture slams then).
    bool switch_play = false;
    {
      std::lock_guard lk(s_mutex);
      switch_play = s.launch && s.launch->game_switch;
    }
    if (switch_play && now < next_file)
    {
      const DolphinBusy busy = QueryBusy();
      bool handed = false;
      {
        std::lock_guard lk(s_mutex);
        DecideLaunch(busy, logged_in, info.connect_code, now);
        handed = std::exchange(s_switch_play_handed, false);
      }
      if (handed)
        GameSwitchKept::Landed();
    }
    if (now >= next_file)
    {
      next_file = now + FILE_POLL;
      PollJoinRequest();
      PollInputDelayRequest();
      InputView::PollLauncherFile(OnlineDir());
      Chat::PollLauncherFile(OnlineDir());
      Ranked::PollLauncherFile(OnlineDir());
      Gprb::Replay::PollLauncherFile(OnlineDir());
      GameBridge::PollLauncherFile(OnlineDir());
      QuickChat::PollFile(OnlineDir());
      ModsRoom::Files(OnlineDir());
      // Room watch's clips: the kept games' files, the clips for the launcher (Online/RoomWatch.h).
      RoomWatch::Files(OnlineDir());
      const DolphinBusy busy = QueryBusy();
      bool handed = false;
      {
        std::lock_guard lk(s_mutex);
        DecideLaunch(busy, logged_in, info.connect_code, now);
        handed = std::exchange(s_switch_play_handed, false);
      }
      if (handed)
        GameSwitchKept::Landed();
      WriteGameStatus(busy, now, false);
    }

    std::this_thread::sleep_for(std::chrono::milliseconds(TICK_MS));
  }

  // Exit: closing the connection takes us out of the room (mm drops a member whose connection
  // is gone).
  close(true);
  enet_deinitialize();
}
}  // namespace

void Start()
{
  // The game window closed (emulation stops): the player leaves the room. The connection is kept
  // while Dolphin runs, so the room kept a member whose game was gone until Dolphin's main window
  // closed too (the user's, 2026-10-19): the game's last screen was the room CSS, so the away
  // leave never came, and the others waited on a player who could not ready up. A room game
  // stopping is left as well (its session leaves on the same stop, GameplayOnlineBackend).
  // Not the whole-machine backend's room game: it stops the menus' game to boot the match.
  // Outside s_mutex, which the hook takes.
  std::call_once(s_stop_hook_once, [] {
    s_stop_hook = Core::AddOnStateChangedCallback([](Core::State state) {
      if (state != Core::State::Stopping)
        return;
      {
        std::lock_guard lk(s_mutex);
        if (s.phase == Phase::None && !s.pending && s.rejoin.empty())
          return;
        if (s.rg.active && Config::Get(Config::ONLINE_SESSION_BACKEND) == "netplay")
          return;
        Log("the game was closed: leaving the room");
      }
      Request r;
      r.op = Op::Leave;
      Submit(r);
    });
  });
  std::lock_guard lk(s_start_mutex);
  if (s_run)
    return;
  s_run = true;
  s_thread = std::thread(Thread);
}

void OnBoot()
{
  GameSwitchKept::OnBoot();
  {
    std::lock_guard lk(s_mutex);
    s.reached_menus = false;
    s.screen = static_cast<u8>(Screen::Unknown);
    s_screen_now.store(s.screen, std::memory_order_relaxed);
    s.away_since.reset();
  }
  std::lock_guard alk(s_activity_mutex);
  s_scene.clear();
  s_game = picojson::value();
}

void Shutdown()
{
  {
    std::lock_guard lk(s_start_mutex);
    if (!s_run)
      return;
    s_run = false;
    if (s_thread.joinable())
      s_thread.join();
  }
  File::Delete(OnlineDir() + "game-status.json", File::IfAbsentBehavior::NoConsoleWarning);
}

void SetSetSession(bool set)
{
  std::lock_guard lk(s_mutex);
  if (s.rg.active)
    s.rg.set = set;
}

void SetScene(const std::string& scene)
{
  // A scene's name is an identifier ("scSelCharacter"); anything else is a read mid-change.
  const bool ok = scene.size() <= 32 && std::all_of(scene.begin(), scene.end(), [](char c) {
                    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_';
                  });
  std::lock_guard lk(s_activity_mutex);
  s_scene = ok ? scene : std::string();
}

void SetGame(const std::string& info_json)
{
  picojson::value v;
  const std::string err = picojson::parse(v, info_json);
  std::lock_guard lk(s_activity_mutex);
  s_game = err.empty() && v.is<picojson::object>() ? v : picojson::value();
}

void ReportSetGame(u32 set_game, u8 winner_side, u16 stage)
{
  Request r;
  r.op = Op::Result;
  r.game = set_game;
  r.winner_side = winner_side;
  r.stage = stage;
  std::lock_guard lk(s_mutex);
  if (!s.view || !RequestJson(r))
    return;
  s.outbox.push_back(r);
  Log(fmt::format("set game {}: side {} on {:#x}", set_game, winner_side, stage));
}

RulesetListSnapshot RulesetList()
{
  std::lock_guard lk(s_mutex);
  const auto now = Clock::now();
  // Asked again after 5 s (the player may have published or used one meanwhile); one at a time.
  if (s.view && s.conn == Conn::Online && (!s.list_asked || now - *s.list_asked > 5s))
  {
    Request r;
    r.op = Op::RulesetList;
    s.outbox.push_back(r);
    s.list_asked = now;
    if (s.list_state != ListState::Ready)
      s.list_state = ListState::Loading;
  }
  RulesetListSnapshot snap;
  snap.state = s.list_state;
  snap.serial = s.list_serial;
  snap.rulesets = s.list;
  return snap;
}

void Submit(const Request& request)
{
  if (request.op == Op::Poll)
    return;
  std::lock_guard lk(s_mutex);
  const auto now = Clock::now();
  // A new request: the last error goes.
  s.error.clear();
  ++s.serial;
  switch (request.op)
  {
  case Op::Create:
  case Op::Join:
  {
    s.leave_before_pending = false;  // the player's own create / join replaces the launcher's
    if (request.op == Op::Join && !NormalizeRoomCode(request.code))
    {
      Log(fmt::format("join '{}': not a room code", request.code));
      SetError(TEXT_NOT_FOUND);
      return;
    }
    Request r = request;
    if (r.op == Op::Join)
      r.code = *NormalizeRoomCode(request.code);
    s.pending = r;
    s.pending_sent = false;
    s.pending_since = now;
    s.pending_launch.clear();
    s.conn_hold = false;  // the player asks: try again even after "Signed in from another game."
    s.rejoin.clear();
    if (s.phase != Phase::In)
      s.phase = Phase::Joining;
    Log(fmt::format("game asks to {} {}", OpName(r.op), r.code));
    return;
  }
  case Op::Leave:
    s.leave_before_pending = false;
    if (s.rg.active)
      s.rg.abort = true;
    s.pending.reset();
    s.pending_launch.clear();
    s.rejoin.clear();
    if (s.view)
      s.outbox.push_back(request);
    ClearRoom();
    Log("game leaves the room");
    return;
  default:
    if (!s.view || s.conn != Conn::Online)
    {
      SetError("You are not in a room.");
      return;
    }
    s.outbox.push_back(request);
    return;
  }
}

namespace
{
void SetScreenLocked(u8 screen);
}

void SetScreen(u8 screen)
{
  std::lock_guard lk(s_mutex);
  if (s.harness_screen)
    return;
  SetScreenLocked(screen);
}

namespace
{
// under s_mutex
void SetScreenLocked(u8 screen)
{
  const u8 v = screen <= static_cast<u8>(Screen::Other) ? screen : static_cast<u8>(Screen::Other);
  if (v == static_cast<u8>(Screen::Menus) || v == static_cast<u8>(Screen::OnlineCss) ||
      v == static_cast<u8>(Screen::Room))
  {
    s.reached_menus = true;
  }
  if (v != s.screen)
  {
    s.screen = v;
    s_screen_now.store(v, std::memory_order_relaxed);
    RestartAway();
  }
}
}  // namespace

void SetLocalLock(bool ready, u32 game, u8 char_kind, u8 costume, u8 stocks, u16 hp, const std::string& skin)
{
  std::lock_guard lk(s_mutex);
  if (s.harness_lock)
    return;
  if (char_kind != s.lock_char || costume != s.lock_costume || skin != s.lock_skin)
    s.pick_changed = Clock::now();
  s.lock_ready = ready;
  s.lock_game = game;
  s.lock_char = char_kind;
  s.lock_costume = costume;
  s.lock_stocks = stocks;
  s.lock_hp = hp;
  s.lock_skin = skin;
}

void SetResults(bool on)
{
  std::lock_guard lk(s_mutex);
  s.results = on;
}

Snapshot GetSnapshot()
{
  std::lock_guard lk(s_mutex);
  Snapshot snap;
  snap.phase = s.phase;
  snap.view = s.view;
  snap.game = s.game;
  // The server's (who picks when the last game's loser sits out), else this machine's own.
  snap.pickers = s.view && s.view->pickers          ? *s.view->pickers :
                 s.view && !s.view->ruleset.LoserPicks() ? 0 :
                                                           s.pickers;
  snap.join_seq = s.join_seq;
  snap.direct_seq = s.direct_seq;
  snap.direct_code = s.direct_code;
  snap.direct_queue = s.direct_queue;
  snap.direct_kind = s.direct_kind;
  snap.create_seq = s.create_seq;
  snap.game_active = s.rg.active;
  if (s.back_wins)
    snap.unsettled_wins = *s.back_wins;
  auto [text, error] = Line(Clock::now());
  const std::string shown = text + (error ? "\x01" : "\x02");
  if (shown != s.shown)
  {
    s.shown = shown;
    ++s.serial;
  }
  snap.text = std::move(text);
  snap.error = error;
  snap.serial = s.serial;
  return snap;
}

void AskLauncherSwitch(const std::string& key, const std::string& name, const std::string& mode)
{
  std::lock_guard lk(s_mutex);
  picojson::object o;
  o["game"] = picojson::value(key);
  o["name"] = picojson::value(name);
  o["mode"] = picojson::value(mode);
  o["at"] = picojson::value(IsoUtcNow());
  s.switch_to = picojson::value(o);
  Log(fmt::format("game switch: no snapshot of {} here: the launcher starts it", name));
}

void AskLauncherSnapshot(const std::string& key, const std::string& name, const std::string& card,
                         const std::string& boot)
{
  std::lock_guard lk(s_mutex);
  if (key.empty())
  {
    s.make_snapshot = picojson::value();
    return;
  }
  picojson::object o;
  o["game"] = picojson::value(key);
  o["name"] = picojson::value(name);
  o["card"] = picojson::value(card);
  o["boot"] = picojson::value(boot);
  o["at"] = picojson::value(IsoUtcNow());
  s.make_snapshot = picojson::value(o);
  Log(fmt::format("game switch: no snapshot of {} here: the launcher makes one", name));
}

u8 DirectSeq()
{
  std::lock_guard lk(s_mutex);
  return s.direct_seq;
}

void SetDirectSeq(u8 seq)
{
  std::lock_guard lk(s_mutex);
  s.direct_seq = seq;
  ++s.serial;
}

void QueueSelf(const std::string& mode, u8 char_kind)
{
  std::lock_guard lk(s_mutex);
  Launch l;
  l.id = fmt::format("game-switch-{}", UnixMs());
  l.kind = LaunchKind::Queue;
  l.code = mode == "ranked" ? "ranked" : "unranked";
  l.paired = true;
  l.game_switch = true;
  l.char_kind = char_kind;
  l.created_ms = UnixMs();
  l.answered = true;   // (no launcher waits for an answer)
  s.launch = l;
  Log(fmt::format("game switch: the game goes to the {} CSS, its search paired (character {})", l.code,
                  char_kind < 0xFF ? fmt::format("{:#x}", char_kind) : std::string("none")));
}

Screen GetScreen()
{
  std::lock_guard lk(s_mutex);
  return static_cast<Screen>(s.screen);
}

bool OnlineScreen()
{
  const u8 screen = s_screen_now.load(std::memory_order_relaxed);
  return screen == static_cast<u8>(Screen::OnlineCss) || screen == static_cast<u8>(Screen::Room) ||
         screen == static_cast<u8>(Screen::OnlineBusy);
}

EmissaryUpdate GetEmissaryUpdate()
{
  std::lock_guard lk(s_mutex);
  return {s.emissary_update, s.status_busy, !s.update_requested.empty()};
}

void RequestEmissaryUpdate()
{
  std::lock_guard lk(s_mutex);
  if (s.emissary_update.empty())
    return;
  s.update_requested = IsoUtcNow();
  Log(fmt::format("Update Now ({})", s.emissary_update));
}

picojson::object Status()
{
  std::lock_guard lk(s_mutex);
  const auto now = Clock::now();
  picojson::object o;
  o["running"] = picojson::value(s_run.load());
  o["watch"] = picojson::value(RoomWatch::Status());
  o["connection"] = picojson::value(ConnName(s.conn));
  o["connection_error"] = picojson::value(s.conn_error);
  o["emissary_update"] = picojson::value(s.emissary_update);
  o["connection_hold"] = picojson::value(s.conn_hold);
  o["attempts"] = picojson::value(static_cast<double>(s.attempts));
  o["connects"] = picojson::value(static_cast<double>(s.connects));
  o["hellos"] = picojson::value(static_cast<double>(s.hellos));
  o["drops"] = picojson::value(static_cast<double>(s.drops));
  o["sent"] = picojson::value(static_cast<double>(s.sent));
  o["received"] = picojson::value(static_cast<double>(s.received));
  o["invalid"] = picojson::value(static_cast<double>(s.invalid));
  o["phase"] = picojson::value(static_cast<double>(s.phase));
  o["pending"] = s.pending ? picojson::value(fmt::format("{} {}", OpName(s.pending->op),
                                                         s.pending->code)) :
                             picojson::value();
  const auto [text, error] = Line(now);
  o["text"] = picojson::value(text);
  o["error"] = picojson::value(error);
  o["serial"] = picojson::value(static_cast<double>(s.serial));
  o["game"] = picojson::value(static_cast<double>(s.game));
  o["pickers"] = picojson::value(static_cast<double>(s.pickers));
  // What the game shows (picksStage): the server's when it sends them.
  o["next_pickers"] = picojson::value(static_cast<double>(
      s.view && s.view->pickers ? *s.view->pickers :
      s.view && !s.view->ruleset.LoserPicks() ? 0 :
                                                s.pickers));
  if (s.view)
  {
    picojson::object rs;
    rs["code"] = picojson::value(s.view->ruleset.code);
    rs["name"] = picojson::value(s.view->ruleset.name);
    rs["version"] = picojson::value(static_cast<double>(s.view->ruleset.version));
    rs["based_on"] = picojson::value(s.view->ruleset.based_on);
    rs["best_of"] = picojson::value(static_cast<double>(s.view->ruleset.best_of));
    o["ruleset"] = picojson::value(rs);
    if (const auto& st = s.view->set)
    {
      picojson::object so;
      so["best_of"] = picojson::value(static_cast<double>(st->best_of));
      so["game"] = picojson::value(static_cast<double>(st->game));
      so["score"] = picojson::value(picojson::array{picojson::value(static_cast<double>(st->score[0])),
                                                    picojson::value(static_cast<double>(st->score[1]))});
      so["paused"] = picojson::value(st->paused);
      so["can_resume"] = picojson::value(st->can_resume);
      so["finished"] = picojson::value(st->finished);
      so["waiting_for"] = picojson::value(st->waiting_for);
      so["winner"] = picojson::value(static_cast<double>(st->winner));
      so["side_slots"] = picojson::value(picojson::array{picojson::value(static_cast<double>(st->side_slots[0])),
                                                         picojson::value(static_cast<double>(st->side_slots[1]))});
      o["set"] = picojson::value(so);
    }
  }
  o["join_seq"] = picojson::value(static_cast<double>(s.join_seq));
  o["screen"] = picojson::value(static_cast<double>(s.screen));
  o["reached_menus"] = picojson::value(s.reached_menus);
  picojson::object lock;
  lock["ready"] = picojson::value(s.lock_ready);
  lock["game"] = picojson::value(static_cast<double>(s.lock_game));
  lock["char_kind"] = picojson::value(static_cast<double>(s.lock_char));
  lock["costume"] = picojson::value(static_cast<double>(s.lock_costume));
  lock["stocks"] = picojson::value(static_cast<double>(s.lock_stocks));
  lock["hp"] = picojson::value(static_cast<double>(s.lock_hp));
  lock["harness"] = picojson::value(s.harness_lock);
  o["screen_harness"] = picojson::value(s.harness_screen);
  o["lock"] = picojson::value(lock);
  picojson::object rg;
  rg["active"] = picojson::value(s.rg.active);
  rg["code"] = picojson::value(s.rg.code);
  rg["match_id"] = picojson::value(s.rg.match_id);
  rg["host"] = picojson::value(static_cast<double>(s.rg.host));
  rg["teams"] = picojson::value(s.rg.teams);
  rg["team_colors"] = picojson::value(s.rg.team_colors);
  rg["saw_session"] = picojson::value(s.rg.saw_session);
  rg["saw_match"] = picojson::value(s.rg.saw_match);
  rg["started"] = picojson::value(static_cast<double>(s.games_started));
  rg["done"] = picojson::value(static_cast<double>(s.games_done));
  rg["failed"] = picojson::value(static_cast<double>(s.games_failed));
  rg["last_end"] = picojson::value(s.last_game_end);
  o["room_game"] = picojson::value(rg);
  if (s.view)
  {
    const View& v = *s.view;
    picojson::object vo;
    vo["code"] = picojson::value(v.code);
    vo["public"] = picojson::value(v.is_public);
    vo["invite"] = picojson::value(v.invite);
    vo["teams"] = picojson::value(v.teams);
    vo["team_colors"] = picojson::value(v.team_colors);
    vo["random_teams"] = picojson::value(v.random_teams);
    vo["mode"] = picojson::value(ModeName(v.mode));
    vo["status"] = picojson::value(StatusName(v.status));
    vo["you"] = picojson::value(static_cast<double>(v.you));
    vo["host"] = picojson::value(static_cast<double>(v.host));
    vo["status_text"] = picojson::value(v.status_text);
    picojson::array slots;
    for (const Slot& sl : v.slots)
    {
      picojson::object so;
      so["open"] = picojson::value(sl.open);
      so["host"] = picojson::value(sl.host);
      if (sl.player)
      {
        picojson::object p;
        p["name"] = picojson::value(sl.player->name);
        p["code"] = picojson::value(sl.player->code);
        p["ready"] = picojson::value(sl.player->ready);
        p["team"] = picojson::value(static_cast<double>(sl.player->team));
        p["character"] = sl.player->character ?
                             picojson::value(static_cast<double>(*sl.player->character)) :
                             picojson::value();
        p["costume"] = sl.player->costume ?
                           picojson::value(static_cast<double>(*sl.player->costume)) :
                           picojson::value();
        p["skin"] = picojson::value(sl.player->skin);
        p["stocks"] = sl.player->stocks ? picojson::value(static_cast<double>(*sl.player->stocks)) :
                                          picojson::value();
        p["hp"] = sl.player->hp ? picojson::value(static_cast<double>(*sl.player->hp)) :
                                  picojson::value();
        p["in_game"] = picojson::value(sl.player->in_game);
        p["sitting_out"] = picojson::value(sl.player->sitting_out);
        p["watching"] = picojson::value(sl.player->watching);
        so["player"] = picojson::value(p);
      }
      else
      {
        so["player"] = picojson::value();
      }
      slots.emplace_back(so);
    }
    vo["slots"] = picojson::value(slots);
    o["view"] = picojson::value(vo);
  }
  else
  {
    o["view"] = picojson::value();
  }
  o["launch_pending"] = s.launch ? picojson::value(s.launch->code) : picojson::value();
  o["launch_pending_kind"] =
      s.launch ? picojson::value(LaunchKindName(s.launch->kind)) : picojson::value();
  o["create_seq"] = picojson::value(static_cast<double>(s.create_seq));
  o["direct_seq"] = picojson::value(static_cast<double>(s.direct_seq));
  o["direct_code"] = picojson::value(s.direct_code);
  o["direct_queue"] = picojson::value(static_cast<double>(s.direct_queue));
  o["last_request"] = s.last_request;
  o["requests_seen"] = picojson::value(static_cast<double>(s.requests_seen));
  picojson::array log;
  for (const auto& l : s.log)
    log.emplace_back(l);
  o["log"] = picojson::value(log);
  return o;
}

std::optional<std::string> HarnessRequest(const picojson::object& args)
{
  const auto str = [&](const char* k) -> std::string {
    const auto it = args.find(k);
    return it != args.end() && it->second.is<std::string>() ? it->second.get<std::string>() : "";
  };
  const auto num = [&](const char* k, double def) -> double {
    const auto it = args.find(k);
    return it != args.end() && it->second.is<double>() ? it->second.get<double>() : def;
  };
  const auto flag = [&](const char* k, bool def) -> bool {
    const auto it = args.find(k);
    return it != args.end() && it->second.is<bool>() ? it->second.get<bool>() : def;
  };
  const std::string op = str("op");
  Request r;
  if (op == "create")
  {
    r.op = Op::Create;
    r.flag = flag("public", true);
  }
  else if (op == "join")
  {
    r.op = Op::Join;
    r.code = str("code");
  }
  else if (op == "leave")
  {
    r.op = Op::Leave;
  }
  else if (op == "slot")
  {
    r.op = Op::Slot;
    r.slot = static_cast<int>(num("slot", 0));
    r.flag = flag("open", true);
    if (r.slot < 1 || r.slot > ROOM_SLOTS)
      return "slot must be 1-4";
  }
  else if (op == "teams")
  {
    r.op = Op::Teams;
    r.flag = flag("on", true);
    r.colors = flag("colors", false);
    r.random = flag("random", false);
  }
  else if (op == "public")
  {
    r.op = Op::Public;
    r.flag = flag("public", true);
  }
  else if (op == "team")
  {
    r.op = Op::Team;
    const double t = num("team", -1);
    if (t < 0 || t > 2)
      return "team must be 0-2";
    r.team = static_cast<u8>(t);
  }
  else if (op == "ready")
  {
    // Not ready, a character is a placed coin; none, the coin is in the hand.
    std::lock_guard lk(s_mutex);
    s.harness_lock = true;
    s.lock_ready = flag("ready", true);
    s.lock_game = s.game & 0xFF;
    const u8 c = static_cast<u8>(num("character", s.lock_ready ? 0 : 0xFF));
    const u8 costume = static_cast<u8>(num("costume", 0));
    if (c != s.lock_char || costume != s.lock_costume)
      s.pick_changed = Clock::now();
    s.lock_char = c;
    s.lock_costume = costume;
    s.lock_stocks = static_cast<u8>(num("stocks", 0));
    s.lock_hp = static_cast<u16>(num("hp", 0));
    return std::nullopt;
  }
  else if (op == "sit_out")
  {
    r.op = Op::SitOut;
    r.slot = static_cast<int>(num("slot", 0));
    r.flag = flag("sit_out", true);
    if (r.slot < 1 || r.slot > ROOM_SLOTS)
      return "slot must be 1-4";
  }
  else if (op == "watch_leave")
  {
    // As START / B while watching the room's game (Online/RoomWatch.h).
    RoomWatch::Abort();
    return std::nullopt;
  }
  else if (op == "watch_hold")
  {
    // The watched game's frames stop coming, as when the players' upload pauses.
    RoomWatch::HoldFeed(flag("hold", true));
    return std::nullopt;
  }
  else if (op == "release_lock")
  {
    std::lock_guard lk(s_mutex);
    s.harness_lock = false;
    return std::nullopt;
  }
  else if (op == "screen")
  {
    // Stands in for the game's LOCAL.screen until `release_screen`.
    std::lock_guard lk(s_mutex);
    s.harness_screen = true;
    SetScreenLocked(static_cast<u8>(num("screen", 0)));
    return std::nullopt;
  }
  else if (op == "release_screen")
  {
    std::lock_guard lk(s_mutex);
    s.harness_screen = false;
    return std::nullopt;
  }
  else if (op == "emissary_update")
  {
    // Stands in for mm's emissary-update (mm tells only EmissaryRecomp): `version` ("" clears it).
    std::lock_guard lk(s_mutex);
    s.emissary_update = str("version");
    s.update_requested.clear();
    return std::nullopt;
  }
  else
  {
    return "op must be create, join, leave, slot, teams, public, team, ready, sit_out, "
           "watch_leave, release_lock, screen, release_screen or emissary_update";
  }
  Submit(r);
  return std::nullopt;
}
}  // namespace Online::Rooms
