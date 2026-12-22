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

std::mutex s_mutex;
std::vector<Own> s_own;  // (under s_mutex)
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

void Parse(const std::string& text)
{
  picojson::value v;
  std::vector<Own> own;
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
        own.push_back({static_cast<u8>(kind), static_cast<u8>(slot), static_cast<u8>(base), online,
                       Str(eo, "pictures")});
      }
    }
  }
  const bool changed = own.size() != s_own.size() ||
                       !std::equal(own.begin(), own.end(), s_own.begin(), [](const Own& a, const Own& b) {
                         return a.kind == b.kind && a.slot == b.slot && a.base_slot == b.base_slot &&
                                a.online == b.online;
                       });
  if (changed)
  {
    ++s_serial;
    INFO_LOG_FMT(NETPLAY, "Skins: {} own slots", own.size());
  }
  s_own = std::move(own);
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
}  // namespace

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
  return {};
}
}  // namespace Online::Skins
