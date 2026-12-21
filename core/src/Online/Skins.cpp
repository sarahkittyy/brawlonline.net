// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/Skins.h"

#include <algorithm>
#include <chrono>
#include <mutex>
#include <string>

#include <picojson.h>

#include "Common/CommonPaths.h"
#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"
#include "BrawlOnline/Online/GameBuild.h"

namespace Online::Skins
{
namespace
{
using Clock = std::chrono::steady_clock;
constexpr auto REREAD = std::chrono::seconds(1);
constexpr u64 MAX_FILE = 256 * 1024;
constexpr size_t MAX_READY = 4096;

std::mutex s_mutex;
std::vector<Own> s_own;    // (under s_mutex)
std::vector<Own> s_ready;  // (under s_mutex) catalog_id, kind, base_slot
bool s_show = false;
u32 s_serial = 0;
std::string s_text = "\x01";  // the file as last read (never matches at first)
Clock::time_point s_read_at{};
bool s_test = false;
// Catalog skins another machine locked in that this one lacked, and when (Want).
constexpr auto WANT_FOR = std::chrono::minutes(10);
constexpr size_t MAX_WANTED = 16;
std::vector<std::pair<u32, Clock::time_point>> s_wanted;  // (under s_mutex)

// The launcher's skins are Project+'s (its card, its fighters' slots): another game (a mod with
// its own folder, after a game switch) gets none of them. A game not known yet counts as P+.
bool ThisGame()
{
  if (s_test)
    return true;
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

void Parse(const std::string& text)
{
  picojson::value v;
  std::vector<Own> own, ready;
  bool show = false;
  if (picojson::parse(v, text).empty() && v.is<picojson::object>())
  {
    const auto& o = v.get<picojson::object>();
    const auto s = o.find("show");
    show = s != o.end() && s->second.is<bool>() && s->second.get<bool>();
    const auto list = [&](const char* k) -> const picojson::array* {
      const auto it = o.find(k);
      return it != o.end() && it->second.is<picojson::array>() ? &it->second.get<picojson::array>() :
                                                                nullptr;
    };
    if (const auto* a = list("own"))
    {
      for (const auto& e : *a)
      {
        if (!e.is<picojson::object>() || own.size() >= MAX_OWN)
          continue;
        const auto& eo = e.get<picojson::object>();
        u32 kind, slot, base, id = 0;
        if (!Num(eo, "kind", 0xFF, &kind) || !Num(eo, "slot", 0xFF, &slot) ||
            !Num(eo, "baseSlot", 0x1F, &base) || base == slot)
          continue;
        Num(eo, "catalogId", MAX_CATALOG_ID, &id);
        const auto on = eo.find("online");
        const bool online = on == eo.end() || !on->second.is<bool>() || on->second.get<bool>();
        own.push_back({static_cast<u8>(kind), static_cast<u8>(slot), static_cast<u8>(base), id, online,
                       Str(eo, "pictures")});
      }
    }
    if (const auto* a = list("ready"); a && show)
    {
      for (const auto& e : *a)
      {
        if (!e.is<picojson::object>() || ready.size() >= MAX_READY)
          continue;
        const auto& eo = e.get<picojson::object>();
        u32 kind, base, id;
        if (!Num(eo, "catalogId", MAX_CATALOG_ID, &id) || id == 0 || !Num(eo, "kind", 0xFF, &kind) ||
            !Num(eo, "baseSlot", 0x1F, &base))
          continue;
        ready.push_back({static_cast<u8>(kind), 0, static_cast<u8>(base), id, true, Str(eo, "pictures")});
      }
    }
  }
  const bool changed = own.size() != s_own.size() ||
                       !std::equal(own.begin(), own.end(), s_own.begin(), [](const Own& a, const Own& b) {
                         return a.kind == b.kind && a.slot == b.slot && a.base_slot == b.base_slot &&
                                a.catalog_id == b.catalog_id && a.online == b.online;
                       });
  if (changed)
    ++s_serial;
  if (changed || ready.size() != s_ready.size() || show != s_show)
  {
    INFO_LOG_FMT(NETPLAY, "Skins: {} own slots, {} catalog skins ready{}", own.size(), ready.size(),
                 show ? "" : " (other players' skins off)");
  }
  s_own = std::move(own);
  s_ready = std::move(ready);
  s_show = show;
}

void RefreshLocked()
{
  if (s_test)
    return;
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
}  // namespace

void Refresh()
{
  std::lock_guard lk(s_mutex);
  RefreshLocked();
}

std::vector<Own> OwnSlots(u32* serial)
{
  std::lock_guard lk(s_mutex);
  RefreshLocked();
  const bool here = ThisGame();
  // (The top bit tells the map of another game from this one's, so a switch rewrites it.)
  if (serial)
    *serial = here ? s_serial : (s_serial | 0x80000000u);
  return here ? s_own : std::vector<Own>{};
}

bool Ready(u32 id, u8 kind, u8 base_slot)
{
  if (!ThisGame())
    return false;
  std::lock_guard lk(s_mutex);
  RefreshLocked();
  for (const Own& r : s_ready)
  {
    if (r.catalog_id == id && r.kind == kind && r.base_slot == base_slot)
      return true;
  }
  return false;
}

bool Have(u32 id)
{
  if (!ThisGame())
    return false;
  std::lock_guard lk(s_mutex);
  RefreshLocked();
  for (const Own& r : s_ready)
  {
    if (r.catalog_id == id)
      return true;
  }
  return false;
}

void Want(u32 id)
{
  if (id == 0 || id > MAX_CATALOG_ID || !ThisGame())
    return;
  std::lock_guard lk(s_mutex);
  RefreshLocked();
  if (!s_show)
    return;
  for (const Own& r : s_ready)
  {
    if (r.catalog_id == id)
      return;
  }
  const auto now = std::chrono::steady_clock::now();
  std::erase_if(s_wanted, [&](const auto& w) { return w.first == id || now - w.second > WANT_FOR; });
  s_wanted.emplace_back(id, now);
  if (s_wanted.size() > MAX_WANTED)
    s_wanted.erase(s_wanted.begin());
}

std::vector<u32> Wanted()
{
  std::lock_guard lk(s_mutex);
  const auto now = std::chrono::steady_clock::now();
  std::vector<u32> out;
  for (const auto& w : s_wanted)
  {
    if (now - w.second <= WANT_FOR)
      out.push_back(w.first);
  }
  return out;
}

std::string PicturesFor(u32 key)
{
  if (key == 0 || !ThisGame())
    return {};
  std::lock_guard lk(s_mutex);
  RefreshLocked();
  if (key & OWN_PICTURES)
  {
    for (const Own& o : s_own)
    {
      if (o.slot == (key & 0xFF) && o.catalog_id == 0)
        return o.pictures;
    }
    return {};
  }
  for (const Own& r : s_ready)
  {
    if (r.catalog_id == key && !r.pictures.empty())
      return r.pictures;
  }
  // (this player's own catalog skin that not every machine had, ownSkin: its library entry's)
  for (const Own& o : s_own)
  {
    if (o.catalog_id == key && !o.pictures.empty())
      return o.pictures;
  }
  return {};
}

void SetForTest(const std::vector<Own>& own, const std::vector<Own>& ready, bool show)
{
  std::lock_guard lk(s_mutex);
  s_test = true;
  s_own = own;
  s_ready = show ? ready : std::vector<Own>{};
  s_show = show;
  ++s_serial;
}
}  // namespace Online::Skins
