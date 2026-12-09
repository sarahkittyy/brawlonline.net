// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/GameSwitchKept.h"

#include <algorithm>
#include <cctype>
#include <chrono>
#include <filesystem>
#include <map>
#include <mutex>

#include <fmt/format.h>
#include <picojson.h>

#include "BrawlOnline/Engine.h"
#include "BrawlOnline/Online/Rooms.h"
#include "Common/CommonPaths.h"
#include "Common/FileUtil.h"
#include "Common/StringUtil.h"

namespace Online::GameSwitchKept
{
namespace
{
using Clock = std::chrono::steady_clock;
constexpr int MENUS_CALLS = 4;   // 2 s at the menus (twice a second)
constexpr auto CARD_IN = std::chrono::milliseconds(CARD_IN_MS);
constexpr auto CARD_OUT = std::chrono::milliseconds(300);
constexpr auto CARD_HOLD_MAX = std::chrono::seconds(4);   // after the switch, at most
// Never switched: the launcher closes this game for the other one (HoldForLauncher) and puts its own card over it,
// or a switch is still waiting for the game's threads. Past this, the game shows itself again.
constexpr auto CARD_UNSWITCHED_MAX = std::chrono::seconds(15);

std::mutex s_mutex;
std::map<std::string, int> s_menus_seen;   // (under s_mutex) AtMenus calls in a row, by key
std::string s_last_menus_key;
std::optional<u8> s_direct_seq;             // (under s_mutex) BeforeLoad's, for OnGameSwitched

std::mutex s_card_mutex;
std::string s_card_name;   // "" none
Clock::time_point s_card_start, s_card_switched, s_card_release;
bool s_card_switched_set = false, s_card_released = false;

std::string Safe(const std::string& text)
{
  std::string out;
  for (char c : text)
    out += (std::isalnum(static_cast<unsigned char>(c)) || c == '+' || c == '-') ? c : '_';
  return out;
}

std::string Stamp(const std::string& path)
{
  std::error_code ec;
  const auto p = StringToPath(path);
  const auto size = std::filesystem::file_size(p, ec);
  if (ec)
    return "none";
  const auto time = std::filesystem::last_write_time(p, ec);
  return fmt::format("{}@{}", size, ec ? 0 : time.time_since_epoch().count());
}

// The newest change in the save folder: a snapshot holds the save the game read at its boot.
std::string SaveStamp(const std::string& dir)
{
  std::error_code ec;
  long long newest = 0;
  for (const auto& e : std::filesystem::directory_iterator(StringToPath(dir), ec))
  {
    std::error_code ec2;
    const auto t = e.last_write_time(ec2);
    if (!ec2)
      newest = std::max<long long>(newest, t.time_since_epoch().count());
  }
  return fmt::format("{}", newest);
}

std::optional<picojson::object> Notes(const std::string& key)
{
  std::string text;
  picojson::value v;
  if (!File::ReadFileToString(Path(key, ".json"), text) || !picojson::parse(v, text).empty() ||
      !v.is<picojson::object>())
    return std::nullopt;
  return v.get<picojson::object>();
}
}  // namespace

std::string Path(const std::string& key, const char* ext)
{
  const BrawlOnline::EngineIdentity engine = BrawlOnline::ThisEngine();
  return File::GetUserPath(D_ONLINE_IDX) + "game-switch/" + Safe(engine.name) + "/" + Safe(key) + ext;
}

std::string Fingerprint(const std::string& key, const std::string& card, const std::string& save_dir)
{
  const BrawlOnline::EngineIdentity engine = BrawlOnline::ThisEngine();
  return fmt::format("{} {}|{}|{}|{}", engine.name, engine.version, key, Stamp(card), SaveStamp(save_dir));
}

bool Current(const std::string& key, const std::string& fingerprint)
{
  if (!File::Exists(Path(key, ".sav")))
    return false;
  const auto notes = Notes(key);
  if (!notes)
    return false;
  const auto it = notes->find("fingerprint");
  return it != notes->end() && it->second.is<std::string>() && it->second.get<std::string>() == fingerprint;
}

void Noted(const std::string& key, const std::string& fingerprint)
{
  picojson::object o;
  o["key"] = picojson::value(key);
  o["fingerprint"] = picojson::value(fingerprint);
  o["directSeq"] = picojson::value(static_cast<double>(Rooms::DirectSeq()));
  const std::string path = Path(key, ".json");
  File::CreateFullPath(path);
  File::WriteStringToFile(path, picojson::value(o).serialize());
}

bool LongAtMenus(const std::string& key)
{
  std::lock_guard lk(s_mutex);
  if (key != s_last_menus_key)
    s_menus_seen.clear();
  s_last_menus_key = key;
  return ++s_menus_seen[key] == MENUS_CALLS;
}

void BeforeLoad(const std::string& key)
{
  std::optional<u8> seq;
  if (const auto notes = Notes(key))
  {
    const auto it = notes->find("directSeq");
    if (it != notes->end() && it->second.is<double>())
      seq = static_cast<u8>(it->second.get<double>());
  }
  std::lock_guard lk(s_mutex);
  s_direct_seq = seq;
}

std::optional<u8> TakeDirectSeq()
{
  std::lock_guard lk(s_mutex);
  const std::optional<u8> seq = s_direct_seq;
  s_direct_seq.reset();
  return seq;
}

void BeginCard(const std::string& name)
{
  std::lock_guard lk(s_card_mutex);
  s_card_name = name;
  s_card_start = Clock::now();
  s_card_switched_set = false;
  s_card_released = false;
}

void Switched()
{
  std::lock_guard lk(s_card_mutex);
  s_card_switched = Clock::now();
  s_card_switched_set = true;
}

void Failed()
{
  std::lock_guard lk(s_card_mutex);
  if (!s_card_released)
  {
    s_card_released = true;
    s_card_release = Clock::now();
  }
}

Card GetCard()
{
  std::lock_guard lk(s_card_mutex);
  if (s_card_name.empty())
    return {};
  const auto now = Clock::now();
  // Held until the new game is on its online character select (or for CARD_HOLD_MAX), then faded out.
  if (s_card_switched_set && !s_card_released &&
      (Rooms::GetScreen() == Rooms::Screen::OnlineCss || now - s_card_switched > CARD_HOLD_MAX))
  {
    s_card_released = true;
    s_card_release = now;
  }
  if (!s_card_switched_set && !s_card_released && now - s_card_start > CARD_UNSWITCHED_MAX)
  {
    s_card_released = true;
    s_card_release = now;
  }
  float alpha = std::min(1.0f, std::chrono::duration<float>(now - s_card_start) /
                                   std::chrono::duration<float>(CARD_IN));
  if (s_card_released)
  {
    const float out =
        std::chrono::duration<float>(now - s_card_release) / std::chrono::duration<float>(CARD_OUT);
    if (out >= 1.0f)
    {
      s_card_name.clear();
      return {};
    }
    alpha = std::min(alpha, 1.0f - out);
  }
  return {alpha, s_card_name};
}
}  // namespace Online::GameSwitchKept
