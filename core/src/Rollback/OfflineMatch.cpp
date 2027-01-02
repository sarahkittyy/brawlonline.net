// Copyright 2027 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Rollback/OfflineMatch.h"

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstring>

#include <fmt/format.h>

#include "BrawlOnline/Rollback/PeerData.h"

namespace Gprb::OfflineMatch
{
namespace
{
constexpr size_t PAD_STICKS = 0x30;  // a pad's sticks, triggers and kind, to its end

constexpr u32 MM_MODE = 0x08, MM_STAGE = 0x1A, MM_VARIANT = 0x1C;

std::string Hex(std::span<const u8> v)
{
  std::string out;
  out.reserve(v.size() * 2);
  for (const u8 c : v)
    out += fmt::format("{:02x}", c);
  return out;
}

// One field of a struct in the game's memory: where, how long, and what its values are.
enum class Kind
{
  Bits,     // any byte: a set of flags
  Max,      // a byte up to `max`
  Short,    // a signed 16-bit number, |x| <= max
  Frames,   // a signed 32-bit number, 0 to max
  Float,    // a finite number, |x| <= max
};
struct Field
{
  u32 off;
  Kind kind;
  u32 max = 0;
};

u32 SizeOf(Kind k)
{
  return k == Kind::Short ? 2 : k == Kind::Frames || k == Kind::Float ? 4 : 1;
}

u32 Word(const u8* p)
{
  return u32{p[0]} << 24 | u32{p[1]} << 16 | u32{p[2]} << 8 | p[3];
}

bool InRange(const Field& f, const u8* p)
{
  switch (f.kind)
  {
  case Kind::Bits:
    return true;
  case Kind::Max:
    return p[0] <= f.max;
  case Kind::Short:
    return std::abs(static_cast<int>(static_cast<s16>(p[0] << 8 | p[1]))) <= static_cast<int>(f.max);
  case Kind::Frames:
    return Word(p) <= f.max;
  case Kind::Float:
  {
    const float x = std::bit_cast<float>(Word(p));
    return std::isfinite(x) && std::abs(x) <= static_cast<float>(f.max);
  }
  }
  return false;
}

// gmMeleeInitData (+0x08) but for the stage, which FromJson has checked.
constexpr u32 HOUR = 60 * 60 * 60;
constexpr Field MATCH_FIELDS[] = {
    {0x09, Kind::Bits},          // the rule, the number of players
    {0x0A, Kind::Bits},          // team attack and more
    {0x0B, Kind::Bits},          // stamina, pause, the damage gauge
    {0x0C, Kind::Bits},          {0x0F, Kind::Bits},
    {0x11, Kind::Max, 99},       // the score to win (P+)
    {0x13, Kind::Max, 1},        // a team battle
    {0x14, Kind::Max, 4},        // how a KO looks
    {0x16, Kind::Max, 5},        // how often items come
    {0x17, Kind::Max, 3},        // what a self-destruct costs
    {0x1A, Kind::Bits},          {0x1B, Kind::Bits},
    {MM_VARIANT, Kind::Max, PeerData::MAX_STAGE_VARIANT},
    {0x20, Kind::Frames, 2 * HOUR},
    {0x29, Kind::Bits},          // P+: no hazards, stamina's kinds
    // The item switch.
    {0x30, Kind::Bits},          {0x31, Kind::Bits}, {0x32, Kind::Bits}, {0x33, Kind::Bits},
    {0x34, Kind::Bits},          {0x35, Kind::Bits}, {0x36, Kind::Bits}, {0x37, Kind::Bits},
    {0x38, Kind::Bits},          {0x39, Kind::Bits}, {0x3A, Kind::Bits}, {0x3B, Kind::Bits},
    {0x3C, Kind::Bits},          {0x3D, Kind::Bits}, {0x3E, Kind::Bits}, {0x3F, Kind::Bits},
    {0x48, Kind::Float, 100},    // the camera's shake
    {0x50, Kind::Float, 10},     // the game's speed
    {0x80, Kind::Short, 1000},   {0x82, Kind::Short, 1000},  // the damage ratios
};

// gmPlayerInitData but for who plays (the character, the state and the costume: FromJson).
constexpr Field PLAYER_FIELDS[] = {
    {PI_KIND, Kind::Bits},       {PI_STATE, Kind::Bits},
    {PI_STOCKS, Kind::Max, 99},
    {PI_COLOR_FILE, Kind::Max, 63},
    {PI_COLOR_NO, Kind::Max, PeerData::MAX_COSTUME},
    {0x0A, Kind::Max, 3},        // the shade of a second one of a character
    {PI_TEAM, Kind::Max, 3},
    {0x1A, Kind::Bits},          {0x1C, Kind::Bits},
    {PI_CPU_TYPE, Kind::Max, 40},
    {PI_CPU_RANK, Kind::Bits},  // the menu's 0-100 or so, P+ makes up to 168 of it
    {0x22, Kind::Short, 999},    // the damage it starts with
    {0x24, Kind::Short, 999},    // its HP
    {0x26, Kind::Short, 999},    // the handicap (P+: tenths of a stock)
    {0x28, Kind::Short, 1000},   {0x2A, Kind::Short, 1000},
    {0x2C, Kind::Float, 100},    {0x30, Kind::Float, 100}, {0x34, Kind::Float, 100},
    {0x38, Kind::Float, 100},    {0x3C, Kind::Float, 100}, {0x40, Kind::Float, 100},
    {0x44, Kind::Float, 100},    {0x48, Kind::Float, 100},
    {0x4D, Kind::Bits},          // P+: auto L-cancel and input assist, the first player's for all
};
constexpr u32 PI_FLAGS = 0x1B;      // metal, bunny hood...
constexpr u8 PI_RUMBLE = 0x40;      // ... and the rumble, which is each machine's own

void Take(std::vector<u8>& out, std::span<const u8> rec, u32 base, std::span<const Field> fields)
{
  for (const Field& f : fields)
  {
    if (InRange(f, rec.data() + base + f.off))
      std::memcpy(out.data() + base + f.off, rec.data() + base + f.off, SizeOf(f.kind));
  }
}

// A Versus match whose stage and fighters are all of these kinds.
bool IsVersus(const Setup& s, bool (*stage_kind)(u32), bool (*char_kind)(u32))
{
  const u8* mm = s.mode_melee.data();
  if ((mm[MM_MODE] >> 2) != 0 || !stage_kind(static_cast<u32>(mm[MM_STAGE] << 8 | mm[MM_STAGE + 1])))
    return false;
  for (int i = 0; i < PORTS; ++i)
  {
    const u8* p = mm + MM_PLAYERS + i * MM_PLAYER_SIZE;
    if (p[PI_STATE] == STATE_NONE)
      continue;
    if (p[PI_STATE] > STATE_CPU || !char_kind(p[PI_KIND]))
      return false;
  }
  return FighterPorts(s.mode_melee) != 0;
}
}  // namespace

bool InThisGame(const Setup& s)
{
  return s.mode_melee.size() == MODE_MELEE_SIZE && IsVersus(s, PeerData::ValidStageKind, PeerData::ValidCharKind);
}

u32 FighterPorts(std::span<const u8> mm)
{
  u32 ports = 0;
  for (int i = 0; i < PORTS && mm.size() >= MODE_MELEE_SIZE; ++i)
    ports |= mm[MM_PLAYERS + i * MM_PLAYER_SIZE + PI_STATE] <= STATE_CPU ? 1u << i : 0;
  return ports;
}

u32 HumanPorts(std::span<const u8> mm)
{
  u32 ports = 0;
  for (int i = 0; i < PORTS && mm.size() >= MODE_MELEE_SIZE; ++i)
    ports |= mm[MM_PLAYERS + i * MM_PLAYER_SIZE + PI_STATE] == STATE_HUMAN ? 1u << i : 0;
  return ports;
}

picojson::value ToJson(const Setup& s)
{
  picojson::object o;
  o["mm"] = picojson::value(Hex(s.mode_melee));
  o["rule"] = picojson::value(Hex(s.set_rule));
  o["pads"] = picojson::value(Hex(s.pad_config));
  o["alts"] = picojson::value(Hex(s.alts));
  o["asl"] = picojson::value(static_cast<double>(s.asl));
  if (s.standard_camera)
    o["standard"] = picojson::value(true);
  o["clock"] = picojson::value(fmt::format("{:016x}", s.clock));
  // Per port, each pad with the number of frames in a row it was read; only its end, the sticks and the
  // triggers, when the rest is the last one's. A Wii writes this too, and the Training Mode reads it: neither
  // has the memory for a pad a frame.
  picojson::array countdown;
  for (int i = 0; i < PORTS; ++i)
  {
    picojson::array runs;
    for (size_t at = 0; at < s.countdown.size();)
    {
      const std::span<const u8> pad(s.countdown[at].data() + i * PAD_SIZE, PAD_SIZE);
      size_t n = 1;
      while (at + n < s.countdown.size() && std::equal(pad.begin(), pad.end(), s.countdown[at + n].begin() + i * PAD_SIZE))
        ++n;
      const bool sticks = at > 0 && std::equal(pad.begin(), pad.begin() + PAD_STICKS, s.countdown[at - 1].begin() + i * PAD_SIZE);
      runs.emplace_back(static_cast<double>(n));
      runs.emplace_back(Hex(sticks ? pad.subspan(PAD_STICKS) : pad));
      at += n;
    }
    countdown.emplace_back(runs);
  }
  o["countdown"] = picojson::value(countdown);
  return picojson::value(o);
}

std::optional<Setup> FromJson(const picojson::value* v)
{
  if (!v || !v->is<picojson::object>())
    return std::nullopt;
  const auto& o = v->get<picojson::object>();
  const auto get = [&](const char* k) -> const picojson::value* {
    const auto it = o.find(k);
    return it == o.end() ? nullptr : &it->second;
  };
  const auto hex = [&](const char* k, size_t size) -> std::vector<u8> {
    const auto* x = get(k);
    if (!x || !x->is<std::string>() || x->get<std::string>().size() != size * 2)
      return {};
    return PeerData::ParseHex(x->get<std::string>(), size).value_or(std::vector<u8>{});
  };
  Setup s;
  s.mode_melee = hex("mm", MODE_MELEE_SIZE);
  s.set_rule = hex("rule", SET_RULE_SIZE);
  s.pad_config = hex("pads", PAD_CONFIG_SIZE);
  const auto alts = hex("alts", PORTS);
  const auto asl = PeerData::JsonUInt(get("asl"), 0xFFFF);
  const auto clock = hex("clock", 8);
  if (s.mode_melee.empty() || s.set_rule.empty() || s.pad_config.empty() || alts.empty() || !asl ||
      clock.empty() || !IsVersus(s, PeerData::AnyBuildStageKind, PeerData::AnyBuildCharKind))
  {
    return std::nullopt;
  }
  for (int i = 0; i < PORTS; ++i)
    s.alts[i] = alts[i] <= 2 ? alts[i] : 0;
  s.asl = static_cast<u16>(*asl);
  s.clock = u64{Word(clock.data())} << 32 | Word(clock.data() + 4);
  if (const auto* x = get("standard"); x && x->is<bool>())
    s.standard_camera = x->get<bool>();
  const auto* x = get("countdown");
  if (!x || !x->is<picojson::array>() || x->get<picojson::array>().size() != PORTS)
    return std::nullopt;
  for (int i = 0; i < PORTS; ++i)
  {
    const auto& port = x->get<picojson::array>()[i];
    if (!port.is<picojson::array>() || port.get<picojson::array>().size() % 2 != 0)
      return std::nullopt;
    const auto& runs = port.get<picojson::array>();
    size_t row = 0;
    std::array<u8, PAD_SIZE> pad{};
    for (size_t k = 0; k < runs.size(); k += 2)
    {
      const auto n = PeerData::JsonUInt(&runs[k], MAX_COUNTDOWN);
      const size_t size = runs[k + 1].is<std::string>() ? runs[k + 1].get<std::string>().size() / 2 : 0;
      if (!n || row + *n > MAX_COUNTDOWN || (size != PAD_SIZE && (size != PAD_SIZE - PAD_STICKS || k == 0)))
        return std::nullopt;
      const auto bytes = PeerData::ParseHex(runs[k + 1].get<std::string>(), size);
      if (!bytes)
        return std::nullopt;
      std::copy(bytes->begin(), bytes->end(), pad.end() - size);
      if (s.countdown.size() < row + *n)
      {
        // (Every port has as many frames as the first.)
        if (i != 0)
          return std::nullopt;
        s.countdown.resize(row + *n);
      }
      for (size_t f = 0; f < *n; ++f)
        std::copy(pad.begin(), pad.end(), s.countdown[row + f].begin() + i * PAD_SIZE);
      row += *n;
    }
    if (row != s.countdown.size())
      return std::nullopt;
  }
  return s;
}

std::vector<u8> MergeModeMelee(std::span<const u8> mine, const Setup& s, std::string* kept)
{
  std::vector<u8> out(mine.begin(), mine.end());
  if (mine.size() != MODE_MELEE_SIZE || s.mode_melee.size() != MODE_MELEE_SIZE)
    return out;
  Take(out, s.mode_melee, 0, MATCH_FIELDS);
  for (int i = 0; i < PORTS; ++i)
  {
    const u32 at = MM_PLAYERS + i * MM_PLAYER_SIZE;
    Take(out, s.mode_melee, at, PLAYER_FIELDS);
    out[at + PI_FLAGS] = static_cast<u8>((s.mode_melee[at + PI_FLAGS] & ~PI_RUMBLE) | (out[at + PI_FLAGS] & PI_RUMBLE));
    // The player's controller: playback gives every port's pads to the port's own (WriteSlots), the
    // GameCube one or the Wii Remote of its number. None (a CPU's) stays none.
    const u8 c = s.mode_melee[at + PI_CONTROLLER];
    out[at + PI_CONTROLLER] = static_cast<u8>(c == 0 || c > 8 ? 0 : c > PORTS ? PORTS + i + 1 : i + 1);
  }
  if (kept)
  {
    for (u32 i = 0x08; i < MM_PLAYERS + PORTS * MM_PLAYER_SIZE; ++i)
    {
      if (out[i] != s.mode_melee[i])
        *kept += fmt::format(" +{:03x}:{:02x}/{:02x}", i, out[i], s.mode_melee[i]);
    }
  }
  return out;
}

std::vector<u8> MergeSetRule(std::span<const u8> mine, const Setup& s)
{
  std::vector<u8> out(mine.begin(), mine.end());
  if (mine.size() != SET_RULE_SIZE || s.set_rule.size() != SET_RULE_SIZE)
    return out;
  // Counts of a menu, every one: the rule (+2, its low 3 bits), the minutes and stocks (up to 99), on
  // and off, the special rows.
  for (u32 i = 2; i < SET_RULE_SIZE; ++i)
  {
    if (s.set_rule[i] <= 99)
      out[i] = s.set_rule[i];
  }
  return out;
}

std::vector<u8> MergePadConfig(std::span<const u8> mine, const Setup& s)
{
  std::vector<u8> out(mine.begin(), mine.end());
  if (mine.size() != PAD_CONFIG_SIZE || s.pad_config.size() != PAD_CONFIG_SIZE || s.mode_melee.size() != MODE_MELEE_SIZE)
    return out;
  // Each player's own layout goes to the port's pad of its kind, as the player's controller does.
  constexpr u32 GC = 12, WII = 0x21, WII_AT = PORTS * GC, PLAYER_PAD = 0xB5;
  // A layout's bytes are what each button does, up to 0x0E (none), and its flags: GameCube and Classic
  // tap jump 0x80 and P+'s "controls set" 0x70, the Nunchuk's 0xC3 (as online_match.cpp layoutByte).
  constexpr u8 MAX_ACTION = 0x0E, FLAGS = 0xF0, NUNCHUK_FLAGS = 0xC3;
  constexpr u32 GC_FLAGS_AT = 0x0B, NUNCHUK_FLAGS_AT = 0x13, CLASSIC_FLAGS_AT = 0x20;
  for (int i = 0; i < PORTS; ++i)
  {
    const u8 c = s.mode_melee[MM_PLAYERS + i * MM_PLAYER_SIZE + PI_CONTROLLER];
    if (c == 0 || c > 8)
      continue;
    const bool wii = c > PORTS;
    const u32 size = wii ? WII : GC;
    const u8* from = s.pad_config.data() + (wii ? WII_AT + (c - 1 - PORTS) * WII : (c - 1) * GC);
    u8* to = out.data() + (wii ? WII_AT + i * WII : i * GC);
    for (u32 k = 0; k < size; ++k)
    {
      if (k == (wii ? CLASSIC_FLAGS_AT : GC_FLAGS_AT))
        to[k] = from[k] & FLAGS;
      else if (wii && k == NUNCHUK_FLAGS_AT)
        to[k] = from[k] & NUNCHUK_FLAGS;
      else if (from[k] <= MAX_ACTION)
        to[k] = from[k];
    }
    out[PLAYER_PAD + i] = static_cast<u8>(wii ? PORTS + i : i);
  }
  return out;
}
}  // namespace Gprb::OfflineMatch
