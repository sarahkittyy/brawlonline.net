// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Core/Online/ModsRoom.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <utility>
#include <chrono>
#include <cstdlib>
#include <ctime>
#include <deque>
#include <mutex>

#include <fmt/format.h>

#include "Common/FileUtil.h"
#include "Common/HookableEvent.h"
#include "Common/Logging/Log.h"
#include "Common/Timer.h"
#include "Core/Core.h"
#include "BrawlOnline/Config/OnlineSettings.h"
#include "BrawlOnline/Online/Ipv6.h"
#include "BrawlOnline/Online/OnlineClient.h"
#include "BrawlOnline/Online/Rooms.h"
#include "BrawlOnline/Online/ServerAddress.h"
#include "BrawlOnline/Online/User.h"
#include "Core/Rollback/MachineSession.h"

#ifdef _WIN32
#include <windows.h>
#else
#include <unistd.h>
#endif

namespace Online::ModsRoom
{
namespace
{
constexpr size_t MAX_MESSAGE = 16 * 1024;
constexpr size_t BUILD_HASH_LEN = 64;
// The code names a room lists (docs/design/room-codes.md): mm's MAX_CODES and MAX_CODE_NAME.
constexpr size_t MAX_CODE_NAMES = 64;
constexpr size_t MAX_CODE_NAME = 48;
constexpr char NOT_FOUND[] = "Room not found.";

struct Member
{
  std::string name;
  std::string code;
  std::string controller;
  std::string host;
  u16 port = 0;
  std::string lan_host;
  u16 lan_port = 0;
  std::string host6;  // its IPv6 endpoint (Online/Ipv6.h), if its session probed over IPv6
  u16 port6 = 0;
  bool starter = false;  // a lobby's member that boots with the others at its start
};

struct View
{
  std::string code;
  bool is_public = false;
  std::string build_hash, build_name;
  // The names of the host's codes (none: an older launcher, or no codes).
  std::vector<std::string> codes;
  int host = 0;  // slot 1-4
  int you = 0;   // slot 1-4
  std::string token;
  std::array<bool, 4> open{};
  std::array<std::optional<Member>, 4> slots;
  // docs/design/room-lobby.md: a lobby; its game runs (always, but for a lobby before its start);
  // the slots (1-4) that booted together at a lobby's start.
  bool lobby = false;
  bool started = true;
  std::optional<std::vector<int>> start;
  // The start's session clock (its host's, through mm); none from an older mm.
  std::optional<u64> start_rtc;
};

enum class Kind
{
  None,
  Host,
  Join,
};

struct Room
{
  Kind kind = Kind::None;
  std::string build_hash, build_name;
  // The build's parts as rooms compare them (docs/design/brawl-mods.md §6.5): the disc's SHA-1,
  // what it is ("RSBE01 Rev 1"), and the SD card's root ("" for none).
  std::string build_disc, build_disc_label, build_sd;
  // The host's codes' names, for the room's listing (the codes go P2P, in the machine image), and
  // their keys (docs/design/room-lobby.md; the launcher's).
  std::vector<std::string> code_names;
  std::vector<std::string> code_keys;
  // The key of the save a lobby's game starts from (the launcher's, room-lobby.md), for the room's
  // listing: members start with the host only with the same one. Empty: no save.
  std::string build_save;
  // The host's start save is its store's as it is (the launcher's start_save_is_store): a host who
  // starts alone plays the store itself (bug report #485).
  bool start_save_is_store = false;
  // docs/design/room-lobby.md. A lobby's host; a joiner that can boot with a lobby's players.
  bool lobby = false;
  bool starter = false;
  // The boot waits (DefersBoot) until the room says how this player plays: the session's options
  // as the launcher gave them (a joiner's, or the host's), and a starter's own codes.
  bool deferred = false;
  std::optional<Machine::Options> pending;
  std::vector<Gecko::GeckoCode> starter_gecko;
  std::vector<ActionReplay::ARCode> starter_ar;
  bool armed = false;
  std::string join_code;
  bool is_public = true;
  // The tournament set this room is hosted for ("<code>/<event>/<set>", the launcher's; a
  // host only): mm lets one of the set's players open it, and only its players and the
  // tournament's staff in (docs/design/tournaments.md section 19).
  std::string tournament;
  std::string controller = "gc";
  u64 sent_on = 0;  // the connection the create or join went on
  // The room this player is in (for a rejoin on a new connection: the same code and slot).
  std::string room_code;
  int room_slot = 0;
  bool rejoining = false;
  bool leaving = false;
  // When the launcher's Leave was sent: Dolphin closes once mm says the player left, or after
  // LEAVE_WAIT without an answer.
  std::chrono::steady_clock::time_point leave_at{};
  bool done = false;  // out of the room for good (left, removed, could not join)
  // Was in the room (a mods-state came): a joiner that never was has nothing to play.
  bool ever_in = false;
  // Close Dolphin once mods-room.json says why (a join that failed before the game was shared).
  bool quit_after_write = false;
  // This player's session ran (past its start barrier) at some point.
  bool ever_ran = false;
  std::optional<View> view;
  std::string error;
  u64 states = 0;
  std::deque<std::string> outbox;
  std::vector<std::string> log;
  // The launcher's hand-off (Files).
  picojson::value last_request;
  std::string status_written;
  std::chrono::steady_clock::time_point status_at{};
};

struct State : Room
{
  std::mutex mutex;
};

State s;
constexpr auto LEAVE_WAIT = std::chrono::seconds(3);
std::string s_command_line;  // --mods-room (before boot, then read once)
Common::EventHook s_stop_hook;

void Log(std::string line)
{
  INFO_LOG_FMT(NETPLAY, "ModsRoom: {}", line);
  if (s.log.size() >= 64)
    s.log.erase(s.log.begin());
  s.log.push_back(std::move(line));
}

bool ValidHash(const std::string& h)
{
  if (h.size() != BUILD_HASH_LEN)
    return false;
  for (char c : h)
  {
    if (!((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f')))
      return false;
  }
  return true;
}

std::string Str(const picojson::object& o, const char* key, size_t max)
{
  const auto it = o.find(key);
  if (it == o.end() || !it->second.is<std::string>())
    return {};
  return it->second.get<std::string>().substr(0, max);
}

double Num(const picojson::object& o, const char* key, double def)
{
  const auto it = o.find(key);
  return it != o.end() && it->second.is<double>() ? it->second.get<double>() : def;
}

bool Flag(const picojson::object& o, const char* key, bool def)
{
  const auto it = o.find(key);
  return it != o.end() && it->second.is<bool>() ? it->second.get<bool>() : def;
}

const picojson::object* Obj(const picojson::object& o, const char* key)
{
  const auto it = o.find(key);
  return it != o.end() && it->second.is<picojson::object>() ? &it->second.get<picojson::object>() :
                                                              nullptr;
}

// A session clock (Machine::Options::rtc) in `o[key]`: seconds since 1970, 2000 to 2100.
std::optional<u64> Clock(const picojson::object& o, const char* key)
{
  const double v = Num(o, key, 0);
  if (v < 946684800.0 || v > 4102444800.0)
    return std::nullopt;
  return static_cast<u64>(v);
}

// This PC's clock as Dolphin's emulated RTC reads it outside a session (local time): a room's game
// gets a clock of its own each time it starts, so what the game seeds from it (Brawl's random
// generators) differs from one game to the next, and its players see their own time of day.
u64 LocalClock()
{
  return static_cast<u64>(Common::Timer::GetLocalTimeSinceJan1970());
}

// An endpoint {host, port}; false when it is missing or not valid.
bool EndpointOf(const picojson::object& o, const char* key, std::string* host, u16* port)
{
  const picojson::object* e = Obj(o, key);
  if (!e)
    return false;
  const std::string h = Str(*e, "host", 64);
  const double p = Num(*e, "port", 0);
  if (h.empty() || p < 1 || p > 65535)
    return false;
  *host = h;
  *port = static_cast<u16>(p);
  return true;
}

std::optional<View> ParseState(const picojson::object& o)
{
  View v;
  v.code = Str(o, "code", 16);
  v.is_public = Flag(o, "public", false);
  if (const picojson::object* b = Obj(o, "build"))
  {
    v.build_hash = Str(*b, "hash", BUILD_HASH_LEN);
    v.build_name = Str(*b, "name", 64);
    if (const auto c = b->find("codes"); c != b->end() && c->second.is<picojson::array>())
    {
      for (const auto& n : c->second.get<picojson::array>())
      {
        if (n.is<std::string>() && v.codes.size() < MAX_CODE_NAMES)
          v.codes.push_back(n.get<std::string>().substr(0, MAX_CODE_NAME * 4));
      }
    }
  }
  v.host = static_cast<int>(Num(o, "host", 0));
  v.you = static_cast<int>(Num(o, "you", 0));
  v.token = Str(o, "token", 128);
  v.lobby = Flag(o, "lobby", false);
  v.started = Flag(o, "started", true);
  if (const picojson::object* st = Obj(o, "start"))
  {
    std::vector<int> slots;
    if (const auto sl = st->find("slots"); sl != st->end() && sl->second.is<picojson::array>())
    {
      for (const auto& n : sl->second.get<picojson::array>())
      {
        if (n.is<double>() && n.get<double>() >= 1 && n.get<double>() <= 4 && slots.size() < 4)
          slots.push_back(static_cast<int>(n.get<double>()));
      }
    }
    v.start = std::move(slots);
    v.start_rtc = Clock(*st, "rtc");
  }
  if (v.code.empty() || v.you < 1 || v.you > 4 || v.host < 1 || v.host > 4)
    return std::nullopt;
  const auto sl = o.find("slots");
  if (sl == o.end() || !sl->second.is<picojson::array>())
    return std::nullopt;
  for (const auto& e : sl->second.get<picojson::array>())
  {
    if (!e.is<picojson::object>())
      continue;
    const auto& so = e.get<picojson::object>();
    const int slot = static_cast<int>(Num(so, "slot", 0));
    if (slot < 1 || slot > 4)
      continue;
    v.open[slot - 1] = Flag(so, "open", false);
    const picojson::object* po = Obj(so, "player");
    if (!po)
      continue;
    Member m;
    m.name = Str(*po, "displayName", 64);
    m.code = Str(*po, "connectCode", 16);
    m.controller = Str(*po, "controller", 16);
    m.starter = Flag(*po, "starter", false);
    EndpointOf(*po, "endpoint", &m.host, &m.port);
    EndpointOf(*po, "lan", &m.lan_host, &m.lan_port);
    // IPv6: only a usable IPv6 address (anything else is left out).
    if (EndpointOf(*po, "endpoint6", &m.host6, &m.port6) &&
        !Ipv6::ParseEndpoint(fmt::format("[{}]:{}", m.host6, m.port6)))
    {
      m.host6.clear();
      m.port6 = 0;
    }
    v.slots[slot - 1] = std::move(m);
  }
  if (!v.slots[v.you - 1])
    return std::nullopt;
  return v;
}

std::string IsoUtcNow()
{
  const std::time_t t = std::time(nullptr);
  std::tm tm{};
#ifdef _WIN32
  gmtime_s(&tm, &t);
#else
  gmtime_r(&t, &tm);
#endif
  return fmt::format("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", tm.tm_year + 1900, tm.tm_mon + 1,
                     tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec);
}

picojson::object RoomJson(const View& v)
{
  picojson::object r;
  r["code"] = picojson::value(v.code);
  r["public"] = picojson::value(v.is_public);
  picojson::object build;
  build["hash"] = picojson::value(v.build_hash);
  build["name"] = picojson::value(v.build_name);
  if (!v.codes.empty())
  {
    picojson::array codes;
    for (const std::string& n : v.codes)
      codes.emplace_back(n);
    build["codes"] = picojson::value(codes);
  }
  r["build"] = picojson::value(build);
  r["host"] = picojson::value(static_cast<double>(v.host));
  r["you"] = picojson::value(static_cast<double>(v.you));
  r["lobby"] = picojson::value(v.lobby);
  r["started"] = picojson::value(v.started);
  picojson::array slots;
  for (int i = 0; i < 4; ++i)
  {
    picojson::object so;
    so["slot"] = picojson::value(static_cast<double>(i + 1));
    so["open"] = picojson::value(v.open[i]);
    if (const auto& m = v.slots[i])
    {
      picojson::object p;
      p["displayName"] = picojson::value(m->name);
      p["connectCode"] = picojson::value(m->code);
      p["controller"] = picojson::value(m->controller);
      p["connected"] = picojson::value(!m->host.empty());
      p["starter"] = picojson::value(m->starter);
      so["player"] = picojson::value(p);
    }
    slots.emplace_back(so);
  }
  r["slots"] = picojson::value(slots);
  return r;
}

// The parts the launcher gave (an older launcher gives none: mm then compares the build hash).
void AddParts(picojson::object* build)
{
  if (s.build_disc.empty())
    return;
  (*build)["disc"] = picojson::value(s.build_disc);
  (*build)["discLabel"] = picojson::value(s.build_disc_label);
  (*build)["sd"] = picojson::value(s.build_sd);
}

std::string CreateJson()
{
  picojson::object build;
  build["hash"] = picojson::value(s.build_hash);
  build["name"] = picojson::value(s.build_name);
  AddParts(&build);
  if (!s.code_names.empty())
  {
    picojson::array codes;
    for (const std::string& n : s.code_names)
      codes.emplace_back(n);
    build["codes"] = picojson::value(codes);
    if (s.code_keys.size() == s.code_names.size())
    {
      picojson::array keys;
      for (const std::string& k : s.code_keys)
        keys.emplace_back(k);
      build["codeKeys"] = picojson::value(keys);
    }
  }
  if (!s.build_save.empty())
    build["save"] = picojson::value(s.build_save);
  picojson::object m;
  m["type"] = picojson::value("mods-create");
  m["build"] = picojson::value(build);
  m["public"] = picojson::value(s.is_public);
  m["controller"] = picojson::value(s.controller);
  if (!s.tournament.empty())
    m["tournament"] = picojson::value(s.tournament);
  if (s.lobby)
    m["lobby"] = picojson::value(true);
  return picojson::value(m).serialize();
}

std::string JoinJson(const std::string& code, int slot)
{
  picojson::object build;
  build["hash"] = picojson::value(s.build_hash);
  AddParts(&build);
  picojson::object m;
  m["type"] = picojson::value("mods-join");
  m["code"] = picojson::value(code);
  m["build"] = picojson::value(build);
  m["controller"] = picojson::value(s.controller);
  if (slot > 0)
    m["slot"] = picojson::value(static_cast<double>(slot));
  if (s.starter)
    m["starter"] = picojson::value(true);
  return picojson::value(m).serialize();
}

// docs/design/room-lobby.md. The options to arm this player's session with now that the room says
// how it plays, if it waited (DefersBoot) and the room says so: none while a lobby waits for its
// start. A lobby's starter boots with the start's other players, from the host's save (a host
// alone: its own), on its own codes (the host's are its own; a joiner's came from its
// own launcher's lists); anyone else joins the running game (its machine, codes included, from the
// players' image).
std::optional<Machine::Options> ArmNowLocked()
{
  if (!s.deferred || s.armed || s.done || s.leaving || !s.view || !s.pending)
    return std::nullopt;
  const View& v = *s.view;
  if (!v.started)
    return std::nullopt;
  Machine::Options opts = *s.pending;
  const bool own_codes = s.kind == Kind::Host || s.starter;
  const bool in_start = v.start && std::ranges::find(*v.start, v.you) != v.start->end();
  if (in_start && own_codes)
  {
    opts.join = false;
    opts.local_slot = v.you - 1;
    // A host who starts alone with no save to start from, or with its store's as it is: no other
    // machine boots with this one, so its game plays the build's own saves (Wii save, Mii data,
    // memory card, Brawl's collect.vff) and keeps what it writes, as a room's host did before
    // lobbies (bug report #485: "save files in other games are being ignored"). Anyone who joins
    // after the start loads this machine, as a joiner of any started game. A start save that is not
    // the store's (a Brawl game's catalog or P+ save, the store having none) is played as with
    // others.
    const bool host_alone = s.kind == Kind::Host && v.start->size() == 1;
    opts.fresh_saves = !(host_alone && (opts.start_save.empty() || s.start_save_is_store));
    // Every starter boots on the start's clock (its host's, which mm hands to all of them); an
    // older mm has none: then the default one, the same on every starter.
    opts.rtc = v.start_rtc.value_or(Machine::Options{}.rtc);
    if (s.kind != Kind::Host)
    {
      opts.gecko_codes = s.starter_gecko;
      opts.ar_codes = s.starter_ar;
    }
    opts.peers.clear();
    for (const int slot : *v.start)
    {
      const auto& m = v.slots[slot - 1];
      if (slot == v.you || !m)
        continue;
      Machine::Peer p;
      p.slot = slot - 1;
      p.code = m->code;
      p.name = m->name;
      p.controller = m->controller == "wiimote" ? Machine::Controller::WiiRemote :
                                                  Machine::Controller::GameCube;
      opts.peers.push_back(std::move(p));
    }
    Log(fmt::format("the lobby started: booting with {} other player(s), {}", opts.peers.size(),
                    !opts.fresh_saves      ? "from its own saves" :
                    opts.start_save.empty() ? "no save" :
                                              "from the host's save"));
  }
  else
  {
    // The running game's machine comes from its players, codes included.
    opts.join = true;
    opts.local_slot = 0;
    opts.gecko_codes.clear();
    opts.ar_codes.clear();
    opts.fresh_saves = false;
    opts.start_save.clear();
    opts.keep_save = false;
    opts.peers.clear();
    Log("the room's game runs: joining it");
  }
  return opts;
}

std::atomic<bool> s_boot_requested{false};

// Arms the session (outside the room's lock, which Machine's calls may not hold).
void ArmFromRoom(Machine::Options opts)
{
  std::string why;
  const bool ok = Machine::Arm(opts, &why);
  std::lock_guard lk(s.mutex);
  if (ok)
  {
    s.armed = true;
    s_boot_requested = true;
    return;
  }
  Log(fmt::format("could not start the session: {}", why));
  s.error = fmt::format("Could not start the game: {}", why);
  s.done = true;
  s.quit_after_write = true;
}
}  // namespace

void SetCommandLine(std::string json)
{
  s_command_line = std::move(json);
  // Read at the next IsArmed even if something asked it before main read its options.
  Machine::RecheckEnvironment();
}

std::optional<Machine::Options> FromEnvironment(std::string* error)
{
  error->clear();
  const char* env = !s_command_line.empty() ? s_command_line.c_str() : std::getenv("PPR_MODS_ROOM");
  if (!env || !*env)
    return std::nullopt;
  picojson::value v;
  const std::string text = env;
  if (const std::string err = picojson::parse(v, text); !err.empty() || !v.is<picojson::object>())
  {
    *error = fmt::format("the room ({} bytes, \"{}\") is not a JSON object: {}", text.size(),
                         text.substr(0, 60), err.substr(0, 80));
    return std::nullopt;
  }
  const auto& o = v.get<picojson::object>();
  const picojson::object* build = Obj(o, "build");
  const std::string hash = build ? Str(*build, "hash", BUILD_HASH_LEN + 1) : "";
  if (!ValidHash(hash))
  {
    *error = "PPR_MODS_ROOM: build.hash must be 64 lowercase hex digits";
    return std::nullopt;
  }
  const bool host = Flag(o, "host", false);
  const std::string join = Str(o, "join", 16);
  if (host == !join.empty())
  {
    *error = "PPR_MODS_ROOM: either \"host\": true or \"join\": \"<code>\"";
    return std::nullopt;
  }
  const std::string controller = o.count("controller") ? Str(o, "controller", 16) : "gc";
  // The input delay: the room's "delay" (the harness), else the player's setting, as on Play
  // ([Online] InputDelay, the launcher's): 1-9 frames, else 0 frames (-3) or its profile
  // (Machine::DelayFromSetting).
  const int setting = Config::Get(Config::ONLINE_INPUT_DELAY);
  const double delay = Num(o, "delay", setting > 0 && setting <= 9 ? setting : 0);
  const double port = Num(o, "port", 0), pad = Num(o, "pad", 0);
  if ((controller != "gc" && controller != "wiimote") || delay < 0 || delay > 9 || port < 0 ||
      port > 65535 || pad < 0 || pad > 3)
  {
    *error = "PPR_MODS_ROOM: controller, delay, port or pad out of range";
    return std::nullopt;
  }
  // A joiner whose SD card differs: the launcher asks its player ("ask"); the harness may answer.
  const auto sd_sync = Machine::ParseSDSyncChoice(o.count("sd_sync") ? Str(o, "sd_sync", 16) : "ask");
  if (!sd_sync)
  {
    *error = "PPR_MODS_ROOM: sd_sync must be ask, yes, overwrite or no";
    return std::nullopt;
  }
  Machine::Options opts;
  // The host's codes (docs/design/room-codes.md): its session runs them; a joiner's come with the
  // machine image. A lobby's starter (docs/design/room-lobby.md) runs the room's codes as its own
  // launcher has them, if the lobby starts with it.
  const bool lobby = host && Flag(o, "lobby", false);
  const bool starter = !host && Flag(o, "starter", false);
  Machine::Options starter_codes;
  if (const auto c = o.find("codes"); (host || starter) && c != o.end())
  {
    if (!Machine::ParseCodes(c->second, host ? &opts : &starter_codes, error))
    {
      *error = "PPR_MODS_ROOM: " + *error;
      return std::nullopt;
    }
  }
  // The codes' keys for the room's listing: one per code, each 64 lowercase hex digits (else none).
  std::vector<std::string> code_keys;
  if (const auto k = o.find("codeKeys"); host && k != o.end() && k->second.is<picojson::array>())
  {
    for (const auto& e : k->second.get<picojson::array>())
    {
      if (e.is<std::string>() && ValidHash(e.get<std::string>()))
        code_keys.push_back(e.get<std::string>());
    }
    if (code_keys.size() != k->second.get<picojson::array>().size() ||
        code_keys.size() != opts.gecko_codes.size() + opts.ar_codes.size())
      code_keys.clear();
  }
  opts.room = true;
  opts.join = !host;
  opts.sd_sync = *sd_sync;
  // A room's game runs on its host's clock (the room's "rtc", for the harness, else this PC's): a
  // joiner takes it from the players' hellos, a lobby's starters from its start (ArmNowLocked).
  if (host)
    opts.rtc = Clock(o, "rtc").value_or(LocalClock());
  // The save a lobby's game starts from on this machine (room-lobby.md): the host's, the launcher
  // gives the folder of its files, and the host its key for the room's listing (the starters'
  // launchers fetch it by that). Only a lobby's start uses it (fresh_saves): a game joined while it
  // runs has the host's machine.
  std::string build_save;
  if (host || starter)
  {
    opts.start_save = Str(o, "start_save", 4096);
    // The host keeps its game's save: one it started from, or a store with none yet (the
    // launcher's start_save_is_store without a start_save), whose first save would otherwise be
    // thrown away at every start with others (bug report #725: Kirby Air Ride never saved).
    opts.keep_save = host && (!opts.start_save.empty() || Flag(o, "start_save_is_store", false));
    build_save = build ? Str(*build, "save", BUILD_HASH_LEN + 1) : "";
    if (!ValidHash(build_save) || opts.start_save.empty())
      build_save.clear();
  }
  // The room card's listing the launcher fetched for its question (a file it writes for each
  // join): the session checks it against the room's root before it uses it. One that cannot be
  // read only costs the wait for the players' list.
  if (const std::string listing = Str(o, "sd_listing", 4096); !host && !listing.empty())
  {
    constexpr u64 MAX_LISTING = 64ull << 20;
    std::string bytes;
    if (File::GetSize(listing) <= MAX_LISTING && File::ReadFileToString(listing, bytes))
      opts.sd_listing.assign(bytes.begin(), bytes.end());
    else
      Log(fmt::format("the SD card listing {} could not be read", listing));
  }
  opts.local_slot = 0;  // a joiner's comes with the room
  opts.local_port = static_cast<u16>(port);
  opts.delay =
      delay == 0 ? Machine::DelayFromSetting(std::min(setting, 0)) : static_cast<int>(delay);
  opts.local_pad = static_cast<int>(pad);
  // No "pad": the first plugged-in controller of the kind (the launcher's way).
  opts.auto_pad = o.count("pad") == 0;
  opts.controller =
      controller == "wiimote" ? Machine::Controller::WiiRemote : Machine::Controller::GameCube;
  opts.name = Client::GetUser().GetUserInfo().display_name.substr(0, 64);
  {
    std::lock_guard lk(s.mutex);
    static_cast<Room&>(s) = Room{};
    s.kind = host ? Kind::Host : Kind::Join;
    s.build_hash = hash;
    s.build_name = Str(*build, "name", 64);
    // Only well-formed parts: mm checks them too.
    const std::string disc = Str(*build, "disc", 41);
    const std::string sd = Str(*build, "sd", 65);
    auto hex = [](const std::string& h, size_t n) {
      return h.size() == n && std::ranges::all_of(h, [](char c) {
               return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
             });
    };
    if (hex(disc, 40) && (sd.empty() || hex(sd, 64)))
    {
      s.build_disc = disc;
      s.build_sd = sd;
      s.build_disc_label = Str(*build, "discLabel", 32);
    }
    for (const auto& c : opts.gecko_codes)
      s.code_names.push_back(c.name);
    for (const auto& c : opts.ar_codes)
      s.code_names.push_back(c.name);
    for (std::string& n : s.code_names)
    {
      // At most MAX_CODE_NAME characters (UTF-8: not cut inside one).
      size_t chars = 0, end = 0;
      while (end < n.size() && chars < MAX_CODE_NAME)
      {
        ++end;
        while (end < n.size() && (static_cast<u8>(n[end]) & 0xC0) == 0x80)
          ++end;
        ++chars;
      }
      n.resize(end);
    }
    if (s.code_names.size() > MAX_CODE_NAMES)
      s.code_names.resize(MAX_CODE_NAMES);
    // Keys in the codes' order (Gecko, then AR, as the names), all or none.
    if (code_keys.size() == s.code_names.size())
      s.code_keys = std::move(code_keys);
    if (host)
      s.build_save = std::move(build_save);
    s.start_save_is_store = host && Flag(o, "start_save_is_store", false);
    s.join_code = join;
    s.is_public = Flag(o, "public", true);
    const std::string set = Str(o, "tournament", 41);
    const bool set_key = !set.empty() && set.size() <= 40 && std::ranges::all_of(set, [](char c) {
      return (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '/';
    });
    s.tournament = host && set_key ? set : std::string();
    s.controller = controller;
    s.lobby = lobby;
    s.starter = starter;
    s.starter_gecko = std::move(starter_codes.gecko_codes);
    s.starter_ar = std::move(starter_codes.ar_codes);
    // docs/design/room-lobby.md: a lobby's host boots at its start; a joiner once the room says
    // whether its game runs.
    s.deferred = lobby || !host;
    if (s.deferred)
      s.pending = opts;
    Log(host ? fmt::format("will open a {} for build {}", lobby ? "lobby" : "room", hash.substr(0, 8)) :
               fmt::format("will join room {} (build {}{})", join, hash.substr(0, 8),
                           starter ? ", can start with a lobby" : ""));
  }
  // The game window closed (emulation stops): this player leaves the room and Dolphin closes. A
  // member whose game is gone stayed in the room: the room outlived everyone's game, and a
  // joiner waited on it with a black screen.
  if (!s_stop_hook)
  {
    s_stop_hook = Core::AddOnStateChangedCallback([](Core::State state) {
      if (state == Core::State::Stopping)
        OnGameStopping();
    });
  }
  {
    // The session is armed once the room says how (ArmNowLocked), not before boot.
    std::lock_guard lk(s.mutex);
    if (s.deferred)
      return std::nullopt;
  }
  return opts;
}

bool BootWaits()
{
  // Reads the room's options (Machine's environment check) if nothing did yet.
  Machine::IsArmed();
  std::lock_guard lk(s.mutex);
  return s.deferred && !s.armed;
}

bool DefersBoot()
{
  if (!BootWaits())
    return false;
  // The online connection a boot starts otherwise (GameBridge::Reset): the room opens now.
  Client::GetUser();
  Rooms::Start();
  return true;
}

bool TakeBootRequest()
{
  return s_boot_requested.exchange(false);
}

bool OnServerMessage(const std::string& text)
{
  // Cheap test first: every other message on the connection goes elsewhere.
  if (text.size() > MAX_MESSAGE || text.find("\"mods-") == std::string::npos)
    return false;
  picojson::value v;
  if (!picojson::parse(v, text).empty() || !v.is<picojson::object>())
    return false;
  const auto& o = v.get<picojson::object>();
  const std::string type = Str(o, "type", 32);
  if (type.rfind("mods-", 0) != 0)
    return false;

  std::optional<View> view;
  std::optional<Machine::Options> arm;
  bool stop = false;
  {
    std::lock_guard lk(s.mutex);
    if (type == "mods-state")
    {
      view = ParseState(o);
      if (!view)
      {
        Log("a mods-state that is not valid");
        return true;
      }
      if (!s.view || s.view->code != view->code || s.view->you != view->you)
        Log(fmt::format("in room {} (slot {}, host slot {}{})", view->code, view->you, view->host,
                        view->started ? "" : ", a lobby waiting for its start"));
      s.view = view;
      arm = ArmNowLocked();
      s.ever_in = true;
      s.room_code = view->code;
      s.room_slot = view->you;
      s.rejoining = false;
      s.error.clear();
      ++s.states;
    }
    else if (type == "mods-left")
    {
      Log(s.leaving ? "left the room" : "removed from the room");
      // Out of the room either way: the game is the room's, so Dolphin closes (Leave, a kick).
      s.quit_after_write = true;
      if (!s.leaving)
      {
        // Kicked by the host (or its slot closed): the game is the room's, so Dolphin closes,
        // with the reason in mods-room.json for the launcher.
        const std::string why = Str(o, "reason", 200);
        s.error = why.empty() ? "You were removed from the room." : why;
      }
      s.view.reset();
      s.room_code.clear();
      s.done = true;
      stop = true;
    }
    else if (type == "mods-error")
    {
      const std::string op = Str(o, "op", 32);
      const std::string why = Str(o, "error", 200);
      Log(fmt::format("{}: {}", op, why));
      s.error = why;
      if (op == "mods-join" && s.rejoining && why == NOT_FOUND && Machine::IsRunning())
      {
        // Back after the connection dropped, and the room is gone: this player's session still
        // runs, so it opens a new room for it.
        s.rejoining = false;
        s.room_code.clear();
        s.kind = Kind::Host;
        s.outbox.push_back(CreateJson());
        Log("the room is gone: opening a new one");
      }
      else if ((op == "mods-create" || op == "mods-join") && !s.view)
      {
        s.done = true;
        // Never in the room: no game was shared with this player. Dolphin closes (it would sit on
        // a black screen); the launcher shows why.
        if (!s.ever_in)
        {
          s.quit_after_write = true;
          stop = true;
        }
      }
    }
  }
  if (stop)
  {
    Machine::Stop();
    return true;
  }
  if (!view)
    return true;
  // Before the room's members go to the session (SetRoom only takes them once it is armed).
  if (arm)
    ArmFromRoom(std::move(*arm));

  std::vector<Machine::RoomMember> members;
  bool probed = false;
  for (int i = 0; i < 4; ++i)
  {
    const auto& m = view->slots[i];
    if (!m)
      continue;
    Machine::RoomMember rm;
    rm.slot = i;
    rm.code = m->code;
    rm.name = m->name;
    rm.host = m->host;
    rm.port = m->port;
    rm.lan_host = m->lan_host;
    rm.lan_port = m->lan_port;
    rm.host6 = m->host6;
    rm.port6 = m->port6;
    members.push_back(std::move(rm));
    if (i == view->you - 1)
      probed = !m->host.empty();
  }
  Machine::SetRoom(view->you - 1, members);
  Machine::ProbeEndpoint(ServerAddress::TextFor(Config::GetMatchmakingHost()),
                         static_cast<u16>(Config::GetMatchmakingPort()), view->token, probed);
  return true;
}

std::vector<std::string> TakeOutbox(u64 connection)
{
  std::lock_guard lk(s.mutex);
  std::vector<std::string> out;
  if (s.kind == Kind::None || s.done)
  {
    s.outbox.clear();
    return out;
  }
  if (s.sent_on != connection)
  {
    // A new connection: mm forgot this player's membership with the old one.
    s.sent_on = connection;
    s.outbox.clear();
    s.view.reset();
    if (!s.room_code.empty())
    {
      s.rejoining = true;
      out.push_back(JoinJson(s.room_code, s.room_slot));
      Log(fmt::format("joining room {} again (slot {})", s.room_code, s.room_slot));
    }
    else if (s.kind == Kind::Host)
    {
      out.push_back(CreateJson());
      Log("opening the room");
    }
    else
    {
      out.push_back(JoinJson(s.join_code, 0));
      Log(fmt::format("joining room {}", s.join_code));
    }
  }
  while (!s.outbox.empty())
  {
    out.push_back(std::move(s.outbox.front()));
    s.outbox.pop_front();
  }
  return out;
}

picojson::object InputJson();

std::atomic<bool> s_configure_requested{false};
std::atomic<bool> s_quit_requested{false};

bool TakeQuitRequest()
{
  return s_quit_requested.exchange(false);
}

std::string BuildHash()
{
  std::lock_guard lk(s.mutex);
  return s.kind == Kind::None ? std::string{} : s.build_hash;
}

void OnGameStopping()
{
  {
    std::lock_guard lk(s.mutex);
    if (s.kind == Kind::None || s.done || s.leaving)
      return;
    Log("the game was closed: leaving the room");
    if (s.view)
    {
      picojson::object m;
      m["type"] = picojson::value("mods-leave");
      s.outbox.push_back(picojson::value(m).serialize());
    }
    else
    {
      // No room yet (it opens as the game boots): nothing to tell mm, and the room files may
      // never be written again (the online connection starts with the game), so Dolphin closes
      // as soon as the game has stopped.
      s.done = true;
      s_quit_requested = true;
    }
    s.leaving = true;
    s.quit_after_write = true;
  }
  Machine::Stop();
}

void OnSignedInElsewhere()
{
  bool stop = false;
  {
    std::lock_guard lk(s.mutex);
    if (s.kind == Kind::None || s.done)
      return;
    Log("this account signed in from another game: out of the room");
    s.error = "This account signed in from another game, so you are out of the room. Use a "
              "different account on each computer.";
    s.view.reset();
    s.room_code.clear();
    s.done = true;
    s.quit_after_write = !s.ever_in;
    stop = true;
  }
  if (stop)
    Machine::Stop();
}

bool TakeConfigureRequest()
{
  return s_configure_requested.exchange(false);
}

void Files(const std::string& dir)
{
  // A slot move this player asked for took effect in the session: the room follows.
  if (const auto moved = Machine::TakeMoveDone())
  {
    std::lock_guard lk(s.mutex);
    if (s.view)
    {
      picojson::object m;
      m["type"] = picojson::value("mods-move");
      m["from"] = picojson::value(static_cast<double>(moved->first + 1));
      m["to"] = picojson::value(static_cast<double>(moved->second + 1));
      s.outbox.push_back(picojson::value(m).serialize());
      Log(fmt::format("slots {} and {} swapped: telling the room", moved->first + 1, moved->second + 1));
    }
  }
  bool leave_now = false;
  {
    std::lock_guard lk(s.mutex);
    if (s.kind == Kind::None && s.log.empty())
      return;
    // Leave sent and no answer from mm (the connection is down): close anyway.
    if (s.leaving && !s.done && std::chrono::steady_clock::now() - s.leave_at > LEAVE_WAIT)
    {
      Log("no answer to the leave: closing");
      s.view.reset();
      s.room_code.clear();
      s.done = true;
      s.quit_after_write = true;
      leave_now = true;
    }
  }
  if (leave_now)
    Machine::Stop();
  // The launcher's request, if any: read, deleted, answered in the status.
  const std::string req_path = dir + "mods-request.json";
  if (File::Exists(req_path))
  {
    std::string text;
    const bool read = File::GetSize(req_path) <= 4096 && File::ReadFileToString(req_path, text);
    File::Delete(req_path, File::IfAbsentBehavior::NoConsoleWarning);
    picojson::value v;
    picojson::object answer;
    if (read && picojson::parse(v, text).empty() && v.is<picojson::object>())
    {
      const auto& o = v.get<picojson::object>();
      const std::string id = Str(o, "id", 100);
      answer["id"] = picojson::value(id);
      if (Num(o, "version", 0) != 1 || id.empty())
      {
        answer["result"] = picojson::value("failed");
        answer["error"] = picojson::value("not version 1 with an id");
      }
      else if (const auto error = Request(o))
      {
        answer["result"] = picojson::value("failed");
        answer["error"] = picojson::value(*error);
        std::lock_guard lk(s.mutex);
        Log(fmt::format("the launcher's {}: {}", Str(o, "op", 16), *error));
      }
      else
      {
        answer["result"] = picojson::value("ok");
        std::lock_guard lk(s.mutex);
        Log(fmt::format("the launcher's {}", Str(o, "op", 16)));
      }
    }
    else
    {
      answer["result"] = picojson::value("failed");
      answer["error"] = picojson::value("not a JSON object");
    }
    std::lock_guard lk(s.mutex);
    s.last_request = picojson::value(answer);
  }

  // The session as the launcher shows it.
  picojson::object session;
  const picojson::value ms = Machine::Status();
  if (ms.is<picojson::object>())
  {
    const auto& m = ms.get<picojson::object>();
    // With how the session runs (passes with no frame to run while it waits for the others, how
    // far ahead of them it is and the speed that sets, rollbacks), so a slow room says why while
    // it is slow.
    for (const char* key : {"phase", "error", "players", "epoch", "frame", "slot", "stall_polls",
                            "frames_ahead", "speed", "rollbacks", "frames_resimulated", "desyncs",
                            "sd_sync"})
    {
      if (const auto it = m.find(key); it != m.end())
        session[key] = it->second;
    }
    picojson::array peers;
    if (const auto it = m.find("peers"); it != m.end() && it->second.is<picojson::array>())
    {
      for (const auto& pv : it->second.get<picojson::array>())
      {
        if (!pv.is<picojson::object>())
          continue;
        const auto& po = pv.get<picojson::object>();
        picojson::object p;
        p["slot"] = picojson::value(Num(po, "slot", -1) + 1);
        p["connected"] = picojson::value(Flag(po, "connected", false));
        p["rttMs"] = picojson::value(Num(po, "rtt_ms", -1));
        peers.emplace_back(p);
      }
    }
    session["peers"] = picojson::value(peers);
  }

  {
    // A joiner whose session ended before it ever ran (nobody let it in: the room's players are
    // gone, or their games): nothing to play, so it leaves and Dolphin closes, saying why.
    const auto phase = session.find("phase");
    const auto why = session.find("error");
    std::lock_guard lk(s.mutex);
    if (Machine::IsRunning())
      s.ever_ran = true;
    if (s.kind == Kind::Join && !s.ever_ran && !s.done && !s.leaving && phase != session.end() &&
        phase->second.is<std::string>() && phase->second.get<std::string>() == "error")
    {
      const std::string text = why != session.end() && why->second.is<std::string>() ?
                                   why->second.get<std::string>() :
                                   "";
      s.error = text.empty() ? "Could not join the game." :
                               fmt::format("Could not join the game: {}", text);
      Log(s.error);
      if (s.view)
      {
        picojson::object m;
        m["type"] = picojson::value("mods-leave");
        s.outbox.push_back(picojson::value(m).serialize());
      }
      s.leaving = true;
      s.quit_after_write = true;
    }
  }

  picojson::object o;
  std::string key;
  {
    std::lock_guard lk(s.mutex);
    o["version"] = picojson::value(1.0);
    o["kind"] = picojson::value(s.kind == Kind::Host ? "host" : s.kind == Kind::Join ? "join" : "none");
    o["state"] = picojson::value(s.done ? "left" : s.view ? "in" : "joining");
    o["error"] = picojson::value(s.error);
    o["room"] = s.view ? picojson::value(RoomJson(*s.view)) : picojson::value();
    o["session"] = picojson::value(session);
    o["input"] = picojson::value(InputJson());
    o["lastRequest"] = s.last_request;
#ifdef _WIN32
    o["pid"] = picojson::value(static_cast<double>(GetCurrentProcessId()));
#else
    o["pid"] = picojson::value(static_cast<double>(getpid()));
#endif
    // The frame counts up all the time: not a change by itself.
    picojson::object keyed = o;
    picojson::object ks = session;
    ks.erase("frame");
    keyed["session"] = picojson::value(ks);
    key = picojson::value(keyed).serialize();
    const auto now = std::chrono::steady_clock::now();
    if (key == s.status_written && now - s.status_at < std::chrono::seconds(5))
    {
      // The file already says it.
      if (std::exchange(s.quit_after_write, false))
        s_quit_requested = true;
      return;
    }
    s.status_written = key;
    s.status_at = now;
  }
  o["updatedAt"] = picojson::value(IsoUtcNow());
  File::CreateFullPath(dir);
  const std::string tmp = dir + "mods-room.json.tmp";
  const std::string path = dir + "mods-room.json";
  if (!File::WriteStringToFile(tmp, picojson::value(o).serialize(true)) || !File::Rename(tmp, path))
    WARN_LOG_FMT(NETPLAY, "ModsRoom: cannot write {}", path);
  std::lock_guard lk(s.mutex);
  if (std::exchange(s.quit_after_write, false))
    s_quit_requested = true;
}

picojson::object Status()
{
  std::lock_guard lk(s.mutex);
  picojson::object o;
  o["kind"] = picojson::value(s.kind == Kind::Host ? "host" : s.kind == Kind::Join ? "join" : "none");
  o["error"] = picojson::value(s.error);
  o["done"] = picojson::value(s.done);
  o["states"] = picojson::value(static_cast<double>(s.states));
  o["deferred"] = picojson::value(s.deferred);
  o["armed"] = picojson::value(s.armed);
  o["probe"] = picojson::value(Machine::ProbeState());
  if (s.view)
  {
    const View& v = *s.view;
    picojson::object r;
    r["code"] = picojson::value(v.code);
    r["public"] = picojson::value(v.is_public);
    r["build"] = picojson::value(v.build_hash);
    r["build_name"] = picojson::value(v.build_name);
    r["host"] = picojson::value(static_cast<double>(v.host));
    r["you"] = picojson::value(static_cast<double>(v.you));
    r["lobby"] = picojson::value(v.lobby);
    r["started"] = picojson::value(v.started);
    if (v.start)
    {
      picojson::array started;
      for (const int slot : *v.start)
        started.emplace_back(static_cast<double>(slot));
      r["start"] = picojson::value(started);
    }
    picojson::array slots;
    for (int i = 0; i < 4; ++i)
    {
      picojson::object so;
      so["slot"] = picojson::value(static_cast<double>(i + 1));
      so["open"] = picojson::value(v.open[i]);
      if (const auto& m = v.slots[i])
      {
        so["starter"] = picojson::value(m->starter);
        so["name"] = picojson::value(m->name);
        so["code"] = picojson::value(m->code);
        so["controller"] = picojson::value(m->controller);
        so["endpoint"] = picojson::value(m->host.empty() ? "" : fmt::format("{}:{}", m->host, m->port));
        so["endpoint6"] =
            picojson::value(m->host6.empty() ? "" : fmt::format("[{}]:{}", m->host6, m->port6));
        so["lan"] = picojson::value(m->lan_host.empty() ? "" :
                                                          fmt::format("{}:{}", m->lan_host, m->lan_port));
      }
      slots.emplace_back(so);
    }
    r["slots"] = picojson::value(slots);
    o["room"] = picojson::value(r);
  }
  picojson::array log;
  for (const auto& l : s.log)
    log.emplace_back(l);
  o["log"] = picojson::value(log);
  return o;
}

// What this player plays with now (Machine::GetLocalControllerInfo), for the launcher.
picojson::object InputJson()
{
  const Machine::LocalControllerInfo p = Machine::GetLocalControllerInfo();
  picojson::object o;
  o["controller"] =
      picojson::value(p.controller == Machine::Controller::WiiRemote ? "wiimote" : "gc");
  o["index"] = picojson::value(static_cast<double>(p.index + 1));
  o["device"] = picojson::value(p.device);
  o["plugged"] = picojson::value(p.plugged);
  o["real"] = picojson::value(p.real);
  return o;
}

std::optional<std::string> Request(const picojson::object& args)
{
  const std::string op = Str(args, "op", 16);
  picojson::object m;
  if (op == "leave")
  {
    m["type"] = picojson::value("mods-leave");
    bool close_now = false;
    {
      std::lock_guard lk(s.mutex);
      // Leave again, or with no room (yet, or any more): nothing to tell mm, Dolphin just closes.
      if (s.leaving || !s.view)
      {
        if (!s.leaving || s.done)
        {
          s.done = true;
          s.quit_after_write = true;
          close_now = true;
        }
        s.leaving = true;
      }
    }
    if (close_now)
    {
      Machine::Stop();
      return std::nullopt;
    }
    {
      std::lock_guard lk(s.mutex);
      if (s.leaving)
        return std::nullopt;
    }
  }
  else if (op == "kick" || op == "slot")
  {
    const double slot = Num(args, "slot", 0);
    if (slot < 1 || slot > 4)
      return "slot must be 1 to 4";
    m["type"] = picojson::value(op == "kick" ? "mods-kick" : "mods-slot");
    m["slot"] = picojson::value(slot);
    if (op == "slot")
      m["open"] = picojson::value(Flag(args, "open", true));
  }
  else if (op == "public")
  {
    m["type"] = picojson::value("mods-public");
    m["public"] = picojson::value(Flag(args, "public", true));
  }
  else if (op == "start")
  {
    // A lobby's host: its game starts (docs/design/room-lobby.md).
    {
      std::lock_guard lk(s.mutex);
      if (s.view && s.view->host != s.view->you)
        return "only the room's host starts its game";
      if (s.view && s.view->started)
        return "the game has already started";
    }
    m["type"] = picojson::value("mods-start");
    // The game's clock, which mm hands to every starter (ArmNowLocked).
    m["rtc"] = picojson::value(static_cast<double>(LocalClock()));
  }
  else if (op == "move")
  {
    // The host moves a player: the session swaps the two slots at an epoch (every machine at
    // the same frame), then the room follows (Files).
    const double from = Num(args, "from", 0), to = Num(args, "to", 0);
    if (from < 1 || from > 4 || to < 1 || to > 4 || from == to)
      return "from and to must be two different slots, 1 to 4";
    {
      std::lock_guard lk(s.mutex);
      if (!s.view)
        return "not in a room";
      if (s.view->host != s.view->you)
        return "only the room's host moves players";
      // Any slot, a closed one too (the room swaps the two slots' open state with them).
    }
    return Machine::RequestMove(static_cast<int>(from) - 1, static_cast<int>(to) - 1);
  }
  else if (op == "configure")
  {
    s_configure_requested = true;
    return std::nullopt;
  }
  else if (op == "sd-sync")
  {
    // The player's answer to the SD card's dialog (a joiner whose card differs from the host's).
    const auto choice = Machine::ParseSDSyncChoice(Str(args, "choice", 16));
    if (!choice || *choice == Machine::SDSyncChoice::Ask)
      return "choice must be yes, overwrite or no";
    Machine::SetSDSyncChoice(*choice);
    Log(fmt::format("the SD card: {}", Str(args, "choice", 16)));
    return std::nullopt;
  }
  else if (op == "controller")
  {
    // This player's own: taken at the next frame, in a room or not yet; the room shows it.
    const std::string controller = Str(args, "controller", 16);
    if (controller != "gc" && controller != "wiimote")
      return "controller must be gc or wiimote";
    Machine::SetLocalController(controller == "wiimote" ? Machine::Controller::WiiRemote :
                                                          Machine::Controller::GameCube);
    std::lock_guard lk(s.mutex);
    s.controller = controller;
    if (s.view)
    {
      m["type"] = picojson::value("mods-controller");
      m["controller"] = picojson::value(controller);
      s.outbox.push_back(picojson::value(m).serialize());
    }
    return std::nullopt;
  }
  else
  {
    return "op must be leave, kick, slot, public, start, move, controller, configure or sd-sync";
  }
  std::lock_guard lk(s.mutex);
  if (!s.view)
    return "not in a room";
  if (op == "leave")
  {
    s.leaving = true;
    s.leave_at = std::chrono::steady_clock::now();
  }
  s.outbox.push_back(picojson::value(m).serialize());
  return std::nullopt;
}
}  // namespace Online::ModsRoom
