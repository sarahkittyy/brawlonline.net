// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/Spectate.h"

#include <algorithm>
#include <cmath>
#include <mutex>

#include <fmt/format.h>
#include <mbedtls/sha256.h>
#include <mbedtls/version.h>

#include "Common/Logging/Log.h"
#include "BrawlOnline/Rollback/PeerData.h"
#include "BrawlOnline/Rollback/ReplayFile.h"

namespace Online::Spectate
{
namespace
{
using namespace std::chrono_literals;
namespace Replay = Gprb::Replay;

// mm's messages are small; anything bigger is not one of them.
constexpr size_t MAX_MESSAGE = 4096;
constexpr size_t DATA_HEADER = 16;
// The pacer's rate is mm's to choose, within these.
constexpr double MIN_RATE = 256;
constexpr double MAX_RATE = 8192;

std::string Hex(std::span<const u8> bytes)
{
  std::string s;
  s.reserve(bytes.size() * 2);
  for (const u8 b : bytes)
    s += fmt::format("{:02x}", b);
  return s;
}

void PutU32(std::vector<u8>& out, u32 v)
{
  for (int i = 0; i < 4; ++i)
    out.push_back(static_cast<u8>(v >> (8 * i)));
}

u32 GetU32(std::span<const u8> b, size_t at)
{
  return u32(b[at]) | u32(b[at + 1]) << 8 | u32(b[at + 2]) << 16 | u32(b[at + 3]) << 24;
}

bool IsHeader(u32 type)
{
  return type == Replay::CHUNK_INFO || type == Replay::CHUNK_SETP || type == Replay::FourCC("SYNC");
}

// The chunk types spectators get (never FTSP/FTRM).
bool Streamed(u32 type)
{
  return IsHeader(type) || type == Replay::CHUNK_FRMS || type == Replay::CHUNK_EVNT ||
         type == Replay::CHUNK_ENDG;
}

std::string Json(picojson::object o)
{
  return picojson::value(std::move(o)).serialize();
}

std::optional<double> Num(const picojson::object& o, const char* key)
{
  const auto it = o.find(key);
  if (it == o.end() || !it->second.is<double>() || !std::isfinite(it->second.get<double>()))
    return std::nullopt;
  return it->second.get<double>();
}

std::optional<std::string> Str(const picojson::object& o, const char* key, size_t max)
{
  const auto it = o.find(key);
  if (it == o.end() || !it->second.is<std::string>() || it->second.get<std::string>().size() > max)
    return std::nullopt;
  return it->second.get<std::string>();
}

std::optional<u32> U32(const picojson::object& o, const char* key)
{
  const auto n = Num(o, key);
  if (!n || *n < 0 || *n > 4294967295.0 || std::floor(*n) != *n)
    return std::nullopt;
  return static_cast<u32>(*n);
}
}  // namespace

Uploader::Uploader(Options options) : m_options(options)
{
}

void Uploader::FinishGame()
{
  if (!m_game)
    return;
  m_last_paused = static_cast<u32>(m_game->pauses);
  m_last_rollbacks = m_game->rollback_n ? m_game->rollback_sum / m_game->rollback_n : 0.0;
  m_game.reset();
}

void Uploader::BeginGame(const GameInfo& game)
{
  FinishGame();
  // Game{}, not emplace(): clang with libstdc++ (the recomp's Linux build) judges the nested
  // struct not default-constructible, its member initializers not being parsed yet where
  // std::optional<Game> is declared.
  m_game.emplace(Game{});
  m_game->info = game;
}

void Uploader::AddChunk(const std::array<u8, 16>& uid, u32 type, std::vector<u8> chunk,
                        std::span<const u8> raw)
{
  if (!m_game || m_game->info.uid != uid)
    return;
  if (type == Replay::CHUNK_INFO)
    KeepPlayers(raw);
  else if (type == Replay::CHUNK_ENDG)
    ReportEnd(raw);
  if (!Streamed(type) || m_game->too_big)
    return;
  Game& g = *m_game;
  if (g.bytes + chunk.size() > m_options.max_game_bytes)
  {
    g.too_big = true;
    WARN_LOG_FMT(NETPLAY, "Spectate: game {} is over {} bytes; its upload stops", g.info.game,
                 m_options.max_game_bytes);
    return;
  }
  Chunk c;
  c.type = type;
  if (type == Replay::CHUNK_FRMS && raw.size() >= 8)
  {
    c.frames = true;
    c.first_frame = GetU32(raw, 0);
    std::array<u8, 32> sha{};
#if MBEDTLS_VERSION_MAJOR >= 3  // the recomp's Linux build links mbed TLS 3, which dropped _ret
    mbedtls_sha256(raw.data(), raw.size(), sha.data(), 0);
#else
    mbedtls_sha256_ret(raw.data(), raw.size(), sha.data(), 0);
#endif
    std::copy_n(sha.begin(), c.digest.size(), c.digest.begin());
  }
  g.bytes += chunk.size();
  c.bytes = std::make_shared<const std::vector<u8>>(std::move(chunk));
  g.chunks.push_back(std::move(c));
}

void Uploader::KeepPlayers(std::span<const u8> raw)
{
  picojson::value v;
  const std::string text(raw.begin(), raw.end());
  if (!picojson::parse(v, text).empty() || !v.is<picojson::object>())
    return;
  const auto& o = v.get<picojson::object>();
  const auto teams = o.find("isTeams");
  m_game->teams = teams != o.end() && teams->second.is<bool>() && teams->second.get<bool>();
  const auto players = o.find("players");
  if (players == o.end() || !players->second.is<picojson::array>())
    return;
  m_game->players.clear();
  for (const auto& p : players->second.get<picojson::array>())
  {
    if (!p.is<picojson::object>())
      continue;
    const auto& po = p.get<picojson::object>();
    const auto port = U32(po, "port");
    const auto player_uid = Str(po, "uid", 64);
    if (!port || !player_uid)
      continue;
    picojson::object kept{{"port", picojson::value(static_cast<double>(*port))},
                          {"uid", picojson::value(*player_uid)}};
    if (const auto team = U32(po, "teamId"))
      kept["teamId"] = picojson::value(static_cast<double>(*team));
    m_game->players.emplace_back(std::move(kept));
  }
}

void Uploader::ReportEnd(std::span<const u8> raw)
{
  Game& g = *m_game;
  // mm said not to stream this game (spectating off): it keeps nothing of it. A `none` after a
  // role is a paused primary made a standby: mm has the game, and wants its end (a Ranked game's
  // result as this player's game saw it, and its speed). Before, a Ranked game whose upload had
  // paused for the PC's speed was left out of ranked_game_results (harness, 2026-10-22).
  if (g.role == Role::None && !g.had_role)
    return;
  picojson::value v;
  const std::string text(raw.begin(), raw.end());
  if (!picojson::parse(v, text).empty() || !v.is<picojson::object>())
    return;
  const auto& e = v.get<picojson::object>();
  const auto method = Str(e, "endMethod", 16);
  if (!method)
    return;
  picojson::object o{{"type", picojson::value("spectate-end")},
                     {"matchId", picojson::value(g.info.match_id)},
                     {"gameUid", picojson::value(Hex(g.info.uid))},
                     {"endMethod", picojson::value(*method)},
                     {"isTeams", picojson::value(g.teams)},
                     {"players", picojson::value(g.players)}};
  // A draw or no winner ("draw", null) is left out.
  if (const auto winner = U32(e, "winnerPort"))
    o["winnerPort"] = picojson::value(static_cast<double>(*winner));
  if (const auto quitter = U32(e, "quitterPort"))
    o["quitterPort"] = picojson::value(static_cast<double>(*quitter));
  if (g.info.set_game != 0)
    o["setGame"] = picojson::value(static_cast<double>(g.info.set_game));
  // This PC's speed over the game, as the ENDG has it (mm keeps it: speed_reports).
  if (const auto perf = e.find("perf"); perf != e.end() && perf->second.is<picojson::object>())
    o["perf"] = perf->second;
  // Kept for a while offline; a few games' at most.
  if (m_pending.size() >= 4)
    m_pending.erase(m_pending.begin());
  m_pending.push_back(Json(std::move(o)));
  INFO_LOG_FMT(NETPLAY, "Spectate: game {} ended ({}); reporting it", g.info.game, *method);
}

void Uploader::EndGame(const std::array<u8, 16>& uid)
{
  if (m_game && m_game->info.uid == uid)
    m_game->ended = true;
}

void Uploader::AbortGame(const std::array<u8, 16>& uid)
{
  if (m_game && m_game->info.uid == uid)
    m_game.reset();
}

double Uploader::RttBase() const
{
  double base = -1;
  for (const auto& [minute, rtt] : m_rtt_minutes)
    base = base < 0 ? rtt : std::min(base, rtt);
  return base;
}

void Uploader::SampleRtt(Clock::time_point now, double rtt_ms)
{
  if (rtt_ms <= 0)
    return;
  const s64 minute =
      std::chrono::duration_cast<std::chrono::minutes>(now.time_since_epoch()).count();
  if (m_rtt_minutes.empty() || m_rtt_minutes.back().first != minute)
    m_rtt_minutes.emplace_back(minute, rtt_ms);
  else
    m_rtt_minutes.back().second = std::min(m_rtt_minutes.back().second, rtt_ms);
  while (!m_rtt_minutes.empty() && m_rtt_minutes.front().first <= minute - 10)
    m_rtt_minutes.pop_front();
}

void Uploader::ConnectionLost()
{
  // Another connection may take another route: its round trip is learned anew.
  m_rtt_minutes.clear();
  // mm forgot this connection's slots: offer again once connected (mm treats it as a new offer).
  if (!m_game)
    return;
  // A game that ended is not offered again: its end report is queued already, and nothing of it
  // helps any more (the mm it went to handed it to a witness or cut it when this connection
  // dropped). A restarted mm, or one that forgot it, took it for a new game and listed it again,
  // played back at upload speed and then "Next game soon" for a game that never comes: after a
  // deploy at 2026-11-01 02:18 UTC, 66 games, some ended two hours before, three with one player.
  if (m_game->ended)
  {
    FinishGame();
    return;
  }
  m_game->offered = false;
  m_game->role = Role::Offering;
  m_game->slot = 0;
  m_game->standby = false;
}

bool Uploader::OnMessage(const picojson::object& o)
{
  const auto type = Str(o, "type", 32);
  if (!type || !type->starts_with("spectate-"))
    return false;
  if (*type == "spectate-error")
  {
    const auto op = Str(o, "op", 32);
    const auto error = Str(o, "error", 200);
    WARN_LOG_FMT(NETPLAY, "Spectate: mm refused {}: {}", op.value_or("?"), error.value_or("?"));
    return true;
  }
  if (*type != "spectate-role")
    return true;
  const auto uid = Str(o, "gameUid", 32);
  const auto role = Str(o, "role", 16);
  if (!m_game || !uid || *uid != Hex(m_game->info.uid) || !role)
    return true;
  Game& g = *m_game;
  if (*role == "none")
  {
    // A paused primary handed on becomes a standby (bug report #145: the witness it went to
    // paused too, and with nobody telling mm it was healthy again the room's watchers froze).
    g.standby = g.role == Role::Primary && g.paused && !g.stopped;
    if (g.standby)
      g.standby_slot = g.slot;
    g.role = Role::None;
    g.slot = 0;
    INFO_LOG_FMT(NETPLAY, "Spectate: game {}: no upload", g.info.game);
    return true;
  }
  const auto slot = U32(o, "slot");
  if (!slot || *slot == 0 || (*role != "primary" && *role != "witness"))
    return true;
  g.slot = *slot;
  g.had_role = true;
  g.standby = false;
  if (*role == "witness")
  {
    g.role = Role::Witness;
    g.digest_next = 0;
    g.next_digest = {};
  }
  else
  {
    g.role = Role::Primary;
    const auto it = o.find("from");
    g.from = it != o.end() && it->second.is<double>() ? U32(o, "from") : std::nullopt;
    const auto headers = o.find("headers");
    g.headers = headers == o.end() || !headers->second.is<bool>() || headers->second.get<bool>();
    g.rate = std::clamp(Num(o, "rate").value_or(2048), MIN_RATE, MAX_RATE);
    // During the game's first `baseline`: a trickle, never over the role's rate (0: nothing).
    g.start_rate = std::clamp(m_start_rate ? *m_start_rate :
                                             Num(o, "startRate").value_or(m_options.start_rate),
                              0.0, g.rate);
    g.next = 0;
    g.offset = 0;
    g.seq = 0;
    g.reached = !g.from;
    g.tokens = g.rate * m_options.burst_seconds;
    g.refilled = {};
    // A fresh role (a takeover back to this player): its earlier pauses are history.
    g.paused = false;
    g.stopped = false;
    // A takeover is judged from its own start (Service sets `role_since` at its next tick).
    g.role_since.reset();
    g.role_start_pending = g.from.has_value();
  }
  INFO_LOG_FMT(NETPLAY, "Spectate: game {}: {} (slot {}{})", g.info.game, *role, g.slot,
               g.from ? fmt::format(", from frame {}", *g.from) : "");
  return true;
}

std::optional<std::string> Uploader::Unhealthy(const Game& g, Clock::time_point now,
                                               size_t unacked, const Health& health) const
{
  if (unacked > m_options.queue_pause)
    return "queue";
  if (g.excused)
    return std::nullopt;
  return Trouble(g, now, health);
}

std::optional<std::string> Uploader::Trouble(const Game& g, Clock::time_point now,
                                             const Health& health) const
{
  // During the game's first `baseline` its normal is being learned: only the queue counts.
  if (!health.running || g.samples.empty() || !g.baseline_done)
    return std::nullopt;
  // A primary that took the game over is judged on what came after it got the game: the late
  // frames since then only, and the rollbacks (an average over about 2 s) once it has had the
  // game for `window`. What paused the upload it took over came before this player sent
  // anything, and both players' games feel the same hitch and the same link: judged on it, 1,464
  // of prod's 8,689 takeovers on 2026-12-01 paused again within half a second, and a room's
  // watchers froze until someone's 10 clean seconds were over (bug report #423).
  const bool settling = g.role_since && now - *g.role_since < m_options.window;
  // The counters' growth since the newest sample at least `window` old (Service keeps them),
  // against the game's normal over as long.
  const Sample& oldest = g.samples.front();
  const double seconds = std::chrono::duration<double>(now - oldest.at).count();
  const auto worse = [&](u64 count, double per_s, double margin) {
    return static_cast<double>(count) > m_options.rate_factor * per_s * seconds + margin;
  };
  if (worse(health.late_frames - oldest.late, g.base_late_per_s, m_options.late_margin))
    return "frame";
  if (settling)
    return std::nullopt;
  if (health.rollback_avg > g.base_rollbacks + m_options.rollback_margin)
    return "rollback";
  return std::nullopt;
}

void Uploader::SendData(Game& g, Clock::time_point now, size_t unacked, double rate,
                        size_t packet, size_t max_unacked, Outgoing* out)
{
  if (g.refilled != Clock::time_point{})
  {
    const double dt = std::chrono::duration<double>(now - g.refilled).count();
    g.tokens = std::min(g.tokens + rate * dt, rate * m_options.burst_seconds);
  }
  g.refilled = now;
  size_t in_flight = unacked;
  while (g.next < g.chunks.size() && in_flight < max_unacked)
  {
    const Chunk& c = g.chunks[g.next];
    if (g.offset == 0)
    {
      // What this upload skips: the headers mm already has (a takeover), and everything before
      // the frame mm needs next.
      bool skip = false;
      if (IsHeader(c.type))
      {
        skip = !g.headers;
      }
      else if (!g.reached)
      {
        if (c.frames && c.first_frame == *g.from)
        {
          g.reached = true;
        }
        else if (c.frames && c.first_frame > *g.from)
        {
          WARN_LOG_FMT(NETPLAY, "Spectate: game {}: no chunk starts at frame {}; stopping",
                       g.info.game, *g.from);
          out->json.push_back(Json({{"type", picojson::value("spectate-stop")},
                                    {"slot", picojson::value(static_cast<double>(g.slot))},
                                    {"reason", picojson::value("other")}}));
          g.stopped = true;
          return;
        }
        else
        {
          skip = true;
        }
      }
      if (skip)
      {
        ++g.next;
        continue;
      }
    }
    const size_t room = packet - DATA_HEADER;
    const size_t n = std::min(room, c.bytes->size() - g.offset);
    if (g.tokens < static_cast<double>(n + DATA_HEADER))
      return;
    std::vector<u8> p;
    p.reserve(DATA_HEADER + n);
    PutU32(p, g.slot);
    PutU32(p, g.seq);
    PutU32(p, static_cast<u32>(g.offset));
    PutU32(p, static_cast<u32>(c.bytes->size()));
    p.insert(p.end(), c.bytes->begin() + g.offset, c.bytes->begin() + g.offset + n);
    out->data.push_back(std::move(p));
    g.last_sent = now;
    g.tokens -= static_cast<double>(n + DATA_HEADER);
    in_flight += n + DATA_HEADER;
    g.offset += n;
    if (g.offset == c.bytes->size())
    {
      g.offset = 0;
      ++g.next;
      ++g.seq;
    }
  }
}

void Uploader::SendDigests(Game& g, Clock::time_point now, Outgoing* out)
{
  if (now < g.next_digest)
    return;
  g.next_digest = now + m_options.digest_every;
  picojson::array list;
  while (g.digest_next < g.chunks.size() && list.size() < m_options.max_digests)
  {
    const Chunk& c = g.chunks[g.digest_next++];
    if (!c.frames)
      continue;
    list.emplace_back(picojson::array{picojson::value(static_cast<double>(c.first_frame)),
                                      picojson::value(Hex(c.digest))});
  }
  if (list.empty())
    return;
  out->json.push_back(Json({{"type", picojson::value("spectate-digest")},
                            {"slot", picojson::value(static_cast<double>(g.slot))},
                            {"frms", picojson::value(std::move(list))}}));
}

Outgoing Uploader::Service(Clock::time_point now, bool online, size_t unacked, const Health& health)
{
  Outgoing out;
  // The round trip to mm is sampled always, games or not: the menus are when the uplink is quiet.
  if (online)
  {
    SampleRtt(now, health.mm_rtt_ms);
    out.json.insert(out.json.end(), m_pending.begin(), m_pending.end());
    m_pending.clear();
  }
  if (!m_game)
    return out;
  Game& g = *m_game;

  // Trouble that starts while nothing of this upload has gone out for the window it looks back on
  // is not the upload's: it takes back one pause (the header's comment, bug report #881). Judged
  // before a takeover's samples start over below: a takeover handed this player for a hitch that
  // paused the other player's upload has felt that hitch too, with nothing sent.
  {
    const bool troubled = Trouble(g, now, health).has_value();
    const bool quiet = !g.last_sent || now - *g.last_sent >= m_options.window;
    if (troubled && !g.in_trouble && quiet)
    {
      ++g.quiet_troubles;
      if (g.pauses > 0 && !g.stopped)
      {
        --g.pauses;
        INFO_LOG_FMT(NETPLAY,
                     "Spectate: game {}: trouble with nothing of this upload sent for {:.0f} s: "
                     "not the upload's; a pause taken back ({} now)",
                     g.info.game, std::chrono::duration<double>(m_options.window).count(),
                     g.pauses);
      }
    }
    g.in_trouble = troubled;
  }

  // A takeover's late frames count from here (Unhealthy).
  if (g.role_start_pending)
  {
    g.role_start_pending = false;
    g.role_since = now;
    g.samples.clear();
  }

  // The game's normal: its first `baseline` of running; the average rollback depth over the game
  // goes with the next offer.
  if (health.running)
  {
    if (!g.running_since)
    {
      g.running_since = now;
      g.late_at_start = health.late_frames;
    }
    if (!g.baseline_done)
    {
      g.base_rollbacks = (g.base_rollbacks * g.base_n + health.rollback_avg) / (g.base_n + 1);
      ++g.base_n;
      if (health.ping_ms > 0)
      {
        g.base_ping = (g.base_ping * g.base_ping_n + health.ping_ms) / (g.base_ping_n + 1);
        ++g.base_ping_n;
      }
      g.baseline_done = now - *g.running_since >= m_options.baseline;
      if (g.baseline_done)
      {
        const double s = std::chrono::duration<double>(now - *g.running_since).count();
        g.base_late_per_s = (health.late_frames - g.late_at_start) / s;
        INFO_LOG_FMT(NETPLAY,
                     "Spectate: game {}'s normal: {:.1f} late frames/s, rollback depth {:.2f}, "
                     "ping {:.0f} ms",
                     g.info.game, g.base_late_per_s, g.base_rollbacks,
                     g.base_ping_n ? g.base_ping : -1.0);
      }
    }
    g.rollback_sum += health.rollback_avg;
    ++g.rollback_n;
    // The late-frame counter, every tick from the game's start (whatever the role):
    // kept back to the newest sample at least `window` old.
    g.samples.push_back({now, health.late_frames});
    while (g.samples.size() >= 2 && now - g.samples[1].at >= m_options.window)
      g.samples.pop_front();
  }
  else
  {
    g.samples.clear();
  }

  if (!online)
    return out;
  // A game played through without a connection to mm is over before mm could list it.
  if (!g.offered && g.ended)
  {
    FinishGame();
    return out;
  }
  if (!g.offered)
  {
    g.offered = true;
    out.json.push_back(Json({{"type", picojson::value("spectate-offer")},
                             {"matchId", picojson::value(g.info.match_id)},
                             {"gameUid", picojson::value(Hex(g.info.uid))},
                             {"game", picojson::value(static_cast<double>(g.info.game))},
                             {"paused", picojson::value(static_cast<double>(m_last_paused))},
                             {"rollbacks", picojson::value(m_last_rollbacks)},
                             {"listed", picojson::value(g.info.listed)}}));
    INFO_LOG_FMT(NETPLAY, "Spectate: offered game {} of {}", g.info.game, g.info.match_id);
  }

  // The late frames and rollbacks a pause found not to be the upload's are let be until they
  // have been gone for `resume_after`; trouble after that pauses again.
  const auto trouble = Trouble(g, now, health);
  if (g.excused)
  {
    if (trouble)
      g.excused_clean = now;
    else if (now - g.excused_clean >= m_options.resume_after)
      g.excused = false;
  }
  // A paused upload (primary or standby) whose trouble is still there `futile_after` later, with
  // none of its data sent meanwhile: not the upload's trouble.
  const auto futile = [&] {
    if (!g.paused || g.excused || !trouble || unacked > m_options.queue_pause ||
        now - g.paused_at < m_options.futile_after)
    {
      return false;
    }
    g.excused = true;
    g.excused_clean = now;
    g.paused = false;
    g.pauses = std::max(0, g.pauses - 1);
    INFO_LOG_FMT(NETPLAY,
                 "Spectate: game {}: still {} {:.1f} s into the pause: not the upload's; resuming",
                 g.info.game, *trouble,
                 std::chrono::duration<double>(now - g.paused_at).count());
    return true;
  };

  if (g.role == Role::None && g.standby && !g.ended)
  {
    if (futile())
    {
      g.standby = false;
      out.json.push_back(Json({{"type", picojson::value("spectate-resume")},
                               {"slot", picojson::value(static_cast<double>(g.standby_slot))}}));
      return out;
    }
    // A standby resumes as a paused primary does, after `resume_after` without any signal; mm
    // then hands it the game back if the upload it went to is paused too, or keeps it for later.
    if (!Unhealthy(g, now, unacked, health))
    {
      if (now - g.clean_since >= m_options.resume_after)
      {
        g.standby = false;
        INFO_LOG_FMT(NETPLAY, "Spectate: game {}: healthy again on standby", g.info.game);
        out.json.push_back(
            Json({{"type", picojson::value("spectate-resume")},
                  {"slot", picojson::value(static_cast<double>(g.standby_slot))}}));
      }
    }
    else
    {
      g.clean_since = now;
    }
  }
  if (g.role != Role::Primary && g.role != Role::Witness)
    return out;
  const auto slot = picojson::value(static_cast<double>(g.slot));
  const auto reason = m_forced ? std::nullopt : Unhealthy(g, now, unacked, health);
  if (g.role == Role::Witness)
  {
    if (!reason)
      SendDigests(g, now, &out);
    return out;
  }
  if (g.stopped)
    return out;
  if (g.too_big)
  {
    g.stopped = true;
    out.json.push_back(Json({{"type", picojson::value("spectate-stop")},
                             {"slot", slot},
                             {"reason", picojson::value("other")}}));
    return out;
  }
  // The game is over: what is left of it goes out now, whatever paused it (only the queue and the
  // round-trip yield below hold it).
  const bool over = g.ended && !health.running;
  if (over && g.paused && !reason)
  {
    g.paused = false;
    INFO_LOG_FMT(NETPLAY, "Spectate: game {}: over; sending the rest", g.info.game);
    out.json.push_back(Json({{"type", picojson::value("spectate-resume")}, {"slot", slot}}));
  }
  if (reason && futile())
  {
    out.json.push_back(Json({{"type", picojson::value("spectate-resume")}, {"slot", slot}}));
  }
  else if (reason)
  {
    g.clean_since = now;
    if (!g.paused)
    {
      g.paused = true;
      g.paused_at = now;
      ++g.pauses;
      const bool stop = g.pauses >= m_options.max_pauses;
      INFO_LOG_FMT(NETPLAY, "Spectate: game {}: upload {} ({}, pause {})", g.info.game,
                   stop ? "stopped" : "paused", *reason, g.pauses);
      out.json.push_back(Json({{"type", picojson::value(stop ? "spectate-stop" : "spectate-pause")},
                               {"slot", slot},
                               {"reason", picojson::value(*reason)}}));
      if (stop)
        g.stopped = true;
    }
    return out;
  }
  if (g.paused)
  {
    if (now - g.clean_since < m_options.resume_after)
      return out;
    g.paused = false;
    INFO_LOG_FMT(NETPLAY, "Spectate: game {}: upload resumed", g.info.game);
    out.json.push_back(Json({{"type", picojson::value("spectate-resume")}, {"slot", slot}}));
  }
  if (m_forced)
  {
    SendData(g, now, unacked, 16384.0, 1200, 1u << 20, &out);
    return out;
  }
  // During the game's first `baseline` of running (the start is its busiest time, and its normal
  // is being learned) only a trickle, and only while the uplink shows no queue (below).
  const bool starting = health.running && !g.baseline_done;
  if (starting && g.start_rate <= 0)
    return out;
  // A queue on the uplink: hold until it drains (the pacer's tokens wait, capped at its burst).
  const double base = RttBase();
  if (health.mm_rtt_ms > 0 && base > 0 && health.mm_rtt_ms > base + m_options.rtt_target_ms)
  {
    if (g.refilled != Clock::time_point{})
      g.held_s += std::chrono::duration<double>(now - g.refilled).count();
    g.refilled = now;
    return out;
  }
  if (over)
    SendData(g, now, unacked, m_options.end_rate, m_options.end_packet, m_options.end_max_unacked,
             &out);
  else
    SendData(g, now, unacked, starting ? g.start_rate : g.rate, m_options.packet,
             m_options.max_unacked, &out);
  return out;
}

picojson::object Uploader::Status() const
{
  picojson::object o;
  if (!m_game)
  {
    o["game"] = picojson::value();
    return o;
  }
  const Game& g = *m_game;
  const char* role = g.role == Role::Primary ? "primary" :
                     g.role == Role::Witness ? "witness" :
                     g.role == Role::None    ? "none" :
                                               "offering";
  o["game"] = picojson::value(static_cast<double>(g.info.game));
  o["role"] = picojson::value(role);
  o["slot"] = picojson::value(static_cast<double>(g.slot));
  o["chunks"] = picojson::value(static_cast<double>(g.chunks.size()));
  o["sent"] = picojson::value(static_cast<double>(g.next));
  o["bytes"] = picojson::value(static_cast<double>(g.bytes));
  o["paused"] = picojson::value(g.paused);
  o["pauses"] = picojson::value(static_cast<double>(g.pauses));
  o["quiet_troubles"] = picojson::value(static_cast<double>(g.quiet_troubles));
  o["excused"] = picojson::value(g.excused);
  o["stopped"] = picojson::value(g.stopped);
  o["ended"] = picojson::value(g.ended);
  o["forced"] = picojson::value(m_forced);
  o["held_s"] = picojson::value(g.held_s);
  o["mm_rtt_base"] = picojson::value(RttBase());
  return o;
}

// ---- The process's uploader ----

namespace
{
std::mutex s_mutex;
Uploader& The()
{
  static Uploader s_uploader;
  return s_uploader;
}
}  // namespace

void BeginGame(const GameInfo& game)
{
  std::lock_guard lk(s_mutex);
  The().BeginGame(game);
}

void AddChunk(const std::array<u8, 16>& uid, u32 type, std::vector<u8> chunk,
              std::span<const u8> raw)
{
  std::lock_guard lk(s_mutex);
  The().AddChunk(uid, type, std::move(chunk), raw);
}

void EndGame(const std::array<u8, 16>& uid)
{
  std::lock_guard lk(s_mutex);
  The().EndGame(uid);
}

void AbortGame(const std::array<u8, 16>& uid)
{
  std::lock_guard lk(s_mutex);
  The().AbortGame(uid);
}

bool OnServerMessage(const std::string& packet)
{
  // A cheap look first: everything else on the connection is the Rooms and Chat code's.
  if (packet.find("\"spectate-") == std::string::npos || packet.size() > MAX_MESSAGE)
    return false;
  if (!Gprb::PeerData::JsonSafeToParse(packet))
    return false;
  picojson::value root;
  if (!picojson::parse(root, packet).empty() || !root.is<picojson::object>())
    return false;
  std::lock_guard lk(s_mutex);
  return The().OnMessage(root.get<picojson::object>());
}

Outgoing Service(Clock::time_point now, bool online, size_t unacked, const Health& health)
{
  std::lock_guard lk(s_mutex);
  return The().Service(now, online, unacked, health);
}

void OnConnectionLost()
{
  std::lock_guard lk(s_mutex);
  The().ConnectionLost();
}

picojson::object Status()
{
  std::lock_guard lk(s_mutex);
  return The().Status();
}

void SetForced(bool forced)
{
  std::lock_guard lk(s_mutex);
  The().SetForced(forced);
}

void SetStartRate(std::optional<double> rate)
{
  std::lock_guard lk(s_mutex);
  The().SetStartRate(rate);
}
}  // namespace Online::Spectate
