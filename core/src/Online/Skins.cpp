// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/Skins.h"

#include <algorithm>
#include <chrono>
#include <mutex>
#include <string>

#include <fmt/format.h>
#include <picojson.h>

#include "Common/CommonPaths.h"
#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"
#include "BrawlOnline/Online/GameBuild.h"
#include "BrawlOnline/Rollback/PeerData.h"

namespace Online::Skins
{
namespace
{
using Clock = std::chrono::steady_clock;
constexpr auto REREAD = std::chrono::seconds(1);
constexpr u64 MAX_FILE = 256 * 1024;

std::mutex s_mutex;
std::vector<Own> s_own;  // (under s_mutex)
std::vector<Replaced> s_replaced;  // (under s_mutex)
std::vector<Own> s_map;  // (under s_mutex) SlotMap
u32 s_serial = 0;
std::string s_text = "\x01";  // the file as last read (never matches at first)
Clock::time_point s_read_at{};

// The launcher's skins are Project+'s (its card, its fighters' slots): another game (a mod with
// its own folder, after a game switch) gets none of them. A game not known yet counts as P+.
bool ThisGame()
{
  const std::string key = GameBuild::Key();
  const std::string folder = key.substr(0, key.find(':'));
  return folder.empty() || folder == "Project+";
}

std::string Path()
{
  return File::GetUserPath(D_ONLINE_IDX) + "skins.json";
}

// A string under `k` (at most 1024 bytes), else "".
std::string Str(const picojson::object& o, const char* k)
{
  const auto it = o.find(k);
  if (it == o.end() || !it->second.is<std::string>() || it->second.get<std::string>().size() > 1024)
    return {};
  return it->second.get<std::string>();
}

// A whole number in [0, max] under `k`, else nullopt.
bool Num(const picojson::object& o, const char* k, u32 max, u32* out)
{
  const auto it = o.find(k);
  if (it == o.end() || !it->second.is<double>())
    return false;
  const double d = it->second.get<double>();
  if (d < 0 || d > max || d != static_cast<double>(static_cast<u32>(d)))
    return false;
  *out = static_cast<u32>(d);
  return true;
}

// Part `i` of a skin's ids, "" past the last.
std::string_view Part(const std::string& ids, size_t i)
{
  constexpr size_t n = Gprb::PeerData::SKIN_ID_CHARS;
  return i * n < ids.size() ? std::string_view(ids).substr(i * n, n) : std::string_view();
}

std::string Text(u8 kind, u8 slot, const std::string& ids)
{
  return fmt::format("{:#04x} slot {} ({})", kind, slot, Part(ids, 0));
}

std::string Text(const Own& o)
{
  return Text(o.kind, o.slot, o.ids) + (o.online ? "" : fmt::format(", offline only: costume {} online", o.base_slot));
}

void Parse(const std::string& text)
{
  picojson::value v;
  std::vector<Own> own;
  std::vector<Replaced> replaced;
  if (picojson::parse(v, text).empty() && v.is<picojson::object>())
  {
    const auto& o = v.get<picojson::object>();
    if (const auto it = o.find("own"); it != o.end() && it->second.is<picojson::array>())
    {
      for (const auto& e : it->second.get<picojson::array>())
      {
        if (!e.is<picojson::object>() || own.size() >= MAX_OWN)
          continue;
        const auto& eo = e.get<picojson::object>();
        u32 kind, slot, base;
        if (!Num(eo, "kind", 0xFF, &kind) || !Num(eo, "slot", 0xFF, &slot) ||
            !Num(eo, "baseSlot", 0x1F, &base) || base == slot)
          continue;
        const auto on = eo.find("online");
        const bool online = on == eo.end() || !on->second.is<bool>() || on->second.get<bool>();
        own.push_back({static_cast<u8>(kind), static_cast<u8>(slot), static_cast<u8>(base), online, 0,
                       Gprb::PeerData::SkinIds(Str(eo, "ids")), Str(eo, "pictures")});
      }
    }
    if (const auto it = o.find("replaced"); it != o.end() && it->second.is<picojson::array>())
    {
      for (const auto& e : it->second.get<picojson::array>())
      {
        if (!e.is<picojson::object>() || replaced.size() >= MAX_OWN)
          continue;
        const auto& eo = e.get<picojson::object>();
        u32 kind, slot;
        const auto costumes = eo.find("costumes");
        if (!Num(eo, "kind", 0xFF, &kind) || !Num(eo, "slot", 0xFF, &slot) || slot == 0 ||
            costumes == eo.end() || !costumes->second.is<picojson::array>())
          continue;
        Replaced r{static_cast<u8>(kind), static_cast<u8>(slot), {},
                   std::nullopt, Gprb::PeerData::SkinIds(Str(eo, "ids")), Str(eo, "pictures")};
        if (u32 base; Num(eo, "baseSlot", 0x1F, &base))
          r.base_slot = static_cast<u8>(base);
        for (const auto& c : costumes->second.get<picojson::array>())
        {
          if (c.is<double>() && c.get<double>() >= 0 && c.get<double>() <= Gprb::PeerData::MAX_COSTUME)
            r.costumes.push_back(static_cast<u8>(c.get<double>()));
        }
        if (!r.costumes.empty())
          replaced.push_back(std::move(r));
      }
    }
  }
  std::vector<Own> map = own;
  for (const Replaced& r : replaced)
  {
    for (const u8 c : r.costumes)
    {
      if (r.base_slot && *r.base_slot != c && map.size() < MAX_OWN)
        map.push_back({r.kind, c, *r.base_slot, true, r.slot, r.ids, r.pictures});
    }
  }
  const bool changed = map.size() != s_map.size() ||
                       !std::equal(map.begin(), map.end(), s_map.begin(), [](const Own& a, const Own& b) {
                         return a.kind == b.kind && a.slot == b.slot && a.base_slot == b.base_slot &&
                                a.online == b.online && a.marker == b.marker;
                       });
  if (changed)
  {
    ++s_serial;
    INFO_LOG_FMT(NETPLAY, "Skins: {} own slots", own.size());
    for (const Own& o : own)
      INFO_LOG_FMT(NETPLAY, "Skins: {}", Text(o));
    for (size_t i = own.size(); i < map.size(); ++i)
    {
      INFO_LOG_FMT(NETPLAY, "Skins: {}, costume {} is {} to the others", Text(map[i].kind, map[i].marker, map[i].ids),
                   map[i].slot, map[i].base_slot);
    }
  }
  s_map = std::move(map);
  s_own = std::move(own);
  s_replaced = std::move(replaced);
}

void RefreshLocked()
{
  const auto now = Clock::now();
  if (s_read_at != Clock::time_point{} && now - s_read_at < REREAD)
    return;
  s_read_at = now;
  const std::string path = Path();
  File::FileInfo info(path);
  std::string text;
  if (!info.Exists() || info.GetSize() > MAX_FILE || !File::ReadFileToString(path, text))
    text.clear();
  if (text == s_text)
    return;
  s_text = text;
  Parse(text);
}

// The very same file (whose skeleton is then the same too).
bool SameFile(const std::string& a, const std::string& b)
{
  return !Part(a, 0).empty() && Part(a, 0) == Part(b, 0);
}

bool SameSkin(const std::string& a, const std::string& b)
{
  for (size_t i = 0; !Part(a, i).empty(); ++i)
  {
    for (size_t j = 0; !Part(b, j).empty(); ++j)
    {
      if (Part(a, i) == Part(b, j))
        return true;
    }
  }
  return false;
}
}  // namespace

std::vector<Own> SlotMap(u32* serial)
{
  std::lock_guard lk(s_mutex);
  RefreshLocked();
  const bool here = ThisGame();
  // (The top bit tells the map of another game from this one's, so a switch rewrites it.)
  if (serial)
    *serial = here ? s_serial : (s_serial | 0x80000000u);
  return here ? s_map : std::vector<Own>{};
}

std::string IdsForPick(u8 kind, u8 costume, u8 own_slot)
{
  if (!ThisGame())
    return {};
  std::lock_guard lk(s_mutex);
  RefreshLocked();
  if (own_slot != 0)
  {
    for (const Own& o : s_own)
    {
      if (o.kind == kind && o.slot == own_slot)
        return o.online ? o.ids : std::string();
    }
    for (const Replaced& r : s_replaced)
    {
      if (r.kind == kind && r.slot == own_slot)
        return r.ids;
    }
    return {};
  }
  for (const Replaced& r : s_replaced)
  {
    if (r.kind == kind && std::find(r.costumes.begin(), r.costumes.end(), costume) != r.costumes.end())
      return r.ids;
  }
  return {};
}

std::optional<Shown> Find(u8 kind, u8 costume, const std::string& ids)
{
  if (ids.empty() || !ThisGame())
    return std::nullopt;
  std::lock_guard lk(s_mutex);
  RefreshLocked();
  // The costume itself is that skin here.
  for (const Replaced& r : s_replaced)
  {
    if (r.kind == kind && SameSkin(r.ids, ids) &&
        std::find(r.costumes.begin(), r.costumes.end(), costume) != r.costumes.end())
      return Shown{costume, 0, r.slot};
  }
  for (const Own& o : s_own)
  {
    if (o.kind == kind && o.online && (SameFile(o.ids, ids) || (o.base_slot == costume && SameSkin(o.ids, ids))))
      return Shown{o.slot, o.slot, o.slot};
  }
  // (In the place of another costume, whose skeleton it has: only the very same file will do.)
  for (const Replaced& r : s_replaced)
  {
    if (r.kind == kind && SameFile(r.ids, ids))
      return Shown{r.costumes.front(), r.slot, r.slot};
  }
  return std::nullopt;
}

u8 LookOfCostume(u8 kind, u8 costume)
{
  if (!ThisGame())
    return 0;
  std::lock_guard lk(s_mutex);
  RefreshLocked();
  for (const Replaced& r : s_replaced)
  {
    if (r.kind == kind && std::find(r.costumes.begin(), r.costumes.end(), costume) != r.costumes.end())
      return r.slot;
  }
  return 0;
}

std::string PicturesFor(u32 key)
{
  if ((key & OWN_PICTURES) == 0 || !ThisGame())
    return {};
  std::lock_guard lk(s_mutex);
  RefreshLocked();
  for (const Own& o : s_own)
  {
    if (o.kind == ((key >> 8) & 0xFF) && o.slot == (key & 0xFF))
      return o.pictures;
  }
  for (const Replaced& r : s_replaced)
  {
    if (r.kind == ((key >> 8) & 0xFF) && r.slot == (key & 0xFF))
      return r.pictures;
  }
  return {};
}

std::string Describe(u8 kind, u8 slot, u8 costume)
{
  std::lock_guard lk(s_mutex);
  for (const Own& o : s_own)
  {
    if (slot != 0 && o.kind == kind && o.slot == slot)
      return Text(o);
  }
  for (const Replaced& r : s_replaced)
  {
    if (r.kind == kind && (slot != 0 ? r.slot == slot :
                                       std::find(r.costumes.begin(), r.costumes.end(), costume) != r.costumes.end()))
      return Text(kind, r.slot, r.ids) + fmt::format(", in the place of costume {}", r.costumes.front());
  }
  return Text(kind, slot, {});
}
}  // namespace Online::Skins
