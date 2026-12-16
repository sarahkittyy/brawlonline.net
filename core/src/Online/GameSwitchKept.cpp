// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/GameSwitchKept.h"

#include <algorithm>
#include <cctype>
#include <chrono>
#include <cstdlib>
#include <filesystem>
#include <map>
#include <mutex>
#include <utility>
#include <vector>

#include <fmt/format.h>
#include <picojson.h>

#include "BrawlOnline/Engine.h"
#include "BrawlOnline/Online/Rooms.h"
#include "BrawlOnline/Online/SearchGames.h"
#include "Common/CommonPaths.h"
#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"
#include "Common/StringUtil.h"
#include "Core/Core.h"

namespace Online::GameSwitchKept
{
namespace
{
using Clock = std::chrono::steady_clock;
constexpr int MENUS_CALLS = 4;   // 2 s at the menus (twice a second)
constexpr auto CARD_IN = std::chrono::milliseconds(CARD_IN_MS);
constexpr auto CARD_OUT = std::chrono::milliseconds(CARD_OUT_MS);
constexpr auto CARD_HOLD_MAX = std::chrono::seconds(4);   // after the switch, at most
// On the new character select this long before the card leaves: Brawl builds the screen over its
// first frames (a grey, half-drawn picture the leaving banner showed).
constexpr auto CARD_CSS_SETTLE = std::chrono::milliseconds(350);

std::mutex s_mutex;
std::map<std::string, int> s_menus_seen;   // (under s_mutex) AtMenus calls in a row, by key
std::string s_last_menus_key;
std::optional<u8> s_direct_seq;             // (under s_mutex) BeforeLoad's, for OnGameSwitched

std::mutex s_card_mutex;
std::string s_card_name;   // "" none
std::string s_card_art;    // the game's picture (a PNG), "" none
u32 s_card_color = 0;      // 0xRRGGBB (s_card_has_color)
bool s_card_has_color = false;
Clock::time_point s_card_start, s_card_switched, s_card_release;
bool s_card_switched_set = false, s_card_released = false;
bool s_card_reboot = false;   // Rebooting: held until the new boot's online CSS
bool s_card_booted = false;   // that boot has started (OnBoot)
bool s_card_css_set = false;  // the new game was seen on its character select, since s_card_css
Clock::time_point s_card_css;
bool s_card_landed_set = false;  // the new game was handed its paired Play (Landed), since s_card_landed
Clock::time_point s_card_landed;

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

// What of the Brawl save a snapshot holds (it holds the save the game read at its boot), as the launcher reckons it
// too (snapshot_makers.rs save_stamp). autosv0/1.bin by their bytes, without those every session changes: the record's
// counters (0x2A0..0x320: the boots, play time), the play time at 0x7F0..0x810, the Versus rules and items the online
// games set (0x81C..0x82C, the record's menu data), and from 0xC660 the padding (zeros from Dolphin, 0xCC from
// EmissaryRecomp) and the checksum after it. Name tags, controls, options,
// trophies and unlocks count. The save's other files (Subspace, the album) by size and time. Until 2026-12-09 the
// newest time of any file counted: a session's save, written at every return to the main menu and at the game's
// close, made every snapshot stale, and the launcher made them all again after almost every game (bug reports #538
// and Discord: hidden Dolphins starting one after the other once a game closed).
constexpr std::pair<size_t, size_t> SAVE_SESSION_BYTES[] = {
    {0x2A0, 0x320}, {0x7F0, 0x810}, {0x81C, 0x82C}, {0xC660, ~size_t{0}}};

std::string SaveStamp(const std::string& dir)
{
  std::error_code ec;
  std::vector<std::filesystem::path> files;
  for (const auto& e : std::filesystem::directory_iterator(StringToPath(dir), ec))
    files.push_back(e.path());
  std::sort(files.begin(), files.end());
  u64 hash = 0xcbf29ce484222325ULL;  // FNV-1a
  const auto mix = [&hash](const void* data, size_t size) {
    for (size_t i = 0; i < size; ++i)
    {
      hash ^= static_cast<const u8*>(data)[i];
      hash *= 0x100000001b3ULL;
    }
  };
  for (const auto& file : files)
  {
    const std::string name = PathToString(file.filename());
    mix(name.data(), name.size() + 1);
    std::string bytes;
    if (name == "autosv0.bin" || name == "autosv1.bin")
    {
      if (!File::ReadFileToString(PathToString(file), bytes))
        bytes = "unread";
      for (const auto& [from, to] : SAVE_SESSION_BYTES)
        for (size_t i = from; i < std::min(to, bytes.size()); ++i)
          bytes[i] = 0;
    }
    else
    {
      bytes = Stamp(PathToString(file));
    }
    mix(bytes.data(), bytes.size());
  }
  return fmt::format("save content {:016x}", hash);
}

// BRAWL_ONLINE_SNAPSHOT_MAKER: the player's save folder (a snapshot maker, Maker()), or none.
const std::optional<std::string>& MakerSave()
{
  static const std::optional<std::string> dir = []() -> std::optional<std::string> {
#ifdef _WIN32
    // In UTF-8, as StringToPath reads it: getenv gives the ANSI code page's bytes, which named
    // another folder for a Windows user whose name has a letter outside ASCII (bug report #641).
    const wchar_t* wide = _wgetenv(L"BRAWL_ONLINE_SNAPSHOT_MAKER");
    if (!wide || !*wide)
      return std::nullopt;
    return WStringToUTF8(wide);
#else
    const char* v = std::getenv("BRAWL_ONLINE_SNAPSHOT_MAKER");
    if (!v || !*v)
      return std::nullopt;
    return std::string(v);
#endif
  }();
  return dir;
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
  // A maker plays a copy of the player's save: its snapshot is for the player's.
  const std::string& save = MakerSave() ? *MakerSave() : save_dir;
  return fmt::format("{} {}|{}|{}|{}", engine.name, engine.version, key, Stamp(card), SaveStamp(save));
}

bool Maker()
{
  return MakerSave().has_value();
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
  if (Maker())
  {
    // Its one job done: the engine stops (its snapshot written out first) and the process ends.
    NOTICE_LOG_FMT(CORE, "Game switch snapshot maker: kept {}, stopping", key);
    Core::QueueHostJob([](Core::System& system) { Core::Stop(system); }, false);
  }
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
  // Its look: the launcher's picture and colour of the search list's game of that name.
  const std::optional<SearchGames::Game> game = SearchGames::FindByName(name);
  std::lock_guard lk(s_card_mutex);
  s_card_name = name;
  s_card_art = game ? game->art : "";
  s_card_has_color = game && game->color.size() == 7;
  s_card_color = s_card_has_color ? static_cast<u32>(std::strtoul(game->color.c_str() + 1, nullptr, 16)) : 0;
  s_card_start = Clock::now();
  s_card_switched_set = false;
  s_card_released = false;
  s_card_reboot = false;
  s_card_booted = false;
  s_card_css_set = false;
  s_card_landed_set = false;
}

void Rebooting()
{
  std::lock_guard lk(s_card_mutex);
  s_card_switched = Clock::now();
  s_card_switched_set = true;
  s_card_css_set = false;
  s_card_reboot = true;
  s_card_booted = false;
}

void OnBoot()
{
  std::lock_guard lk(s_card_mutex);
  if (s_card_reboot)
    s_card_booted = true;
}

void Landed()
{
  std::lock_guard lk(s_card_mutex);
  if (s_card_name.empty() || !s_card_switched_set || s_card_landed_set)
    return;
  s_card_landed_set = true;
  s_card_landed = Clock::now();
}

bool HasLanded()
{
  std::lock_guard lk(s_card_mutex);
  return s_card_landed_set;
}

void Switched()
{
  std::lock_guard lk(s_card_mutex);
  s_card_switched = Clock::now();
  s_card_switched_set = true;
  s_card_css_set = false;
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

bool RebootBeforeBoot()
{
  std::lock_guard lk(s_card_mutex);
  return s_card_reboot && !s_card_booted && !s_card_released && !s_card_name.empty();
}

bool RebootHolding()
{
  GetCard();   // (releases it once the new game is on its character select)
  std::lock_guard lk(s_card_mutex);
  return s_card_reboot && !s_card_released && !s_card_name.empty();
}

bool CardShown()
{
  std::lock_guard lk(s_card_mutex);
  return !s_card_name.empty();
}

Card GetCard()
{
  // Read before s_card_mutex: Rooms' lock is never taken under it. Rooms' thread asks RebootBeforeBoot under its
  // own lock (DecideLaunch), so this frame's draw holding the card's lock and waiting for Rooms' froze the game for
  // good, the window too at the next mouse move over it (bug report #660: a REX search paired into Project+, the
  // reboot's card up).
  const bool on_css = Rooms::GetScreen() == Rooms::Screen::OnlineCss;
  std::lock_guard lk(s_card_mutex);
  if (s_card_name.empty())
    return {};
  const auto now = Clock::now();
  // Held until the new game is on its online character select (CARD_CSS_SETTLE, or for CARD_HOLD_MAX), then it
  // leaves.
  // (A reboot's: the new boot's online CSS, not the old game's; longer, a boot takes seconds.)
  const bool on_new_css = on_css && (!s_card_reboot || s_card_booted);
  // (Kept once seen: a paired Ranked search starts on its own at once, and the screen is a search's.)
  if (on_new_css && s_card_switched_set && !s_card_css_set)
  {
    s_card_css_set = true;
    s_card_css = now;
  }
  const bool css_settled = s_card_css_set && now - s_card_css >= CARD_CSS_SETTLE;
  const auto hold_max = s_card_reboot ? std::chrono::duration_cast<Clock::duration>(std::chrono::seconds(REBOOT_HOLD_MAX_S)) :
                                        std::chrono::duration_cast<Clock::duration>(CARD_HOLD_MAX);
  if (s_card_switched_set && !s_card_released && (css_settled || now - s_card_switched > hold_max))
  {
    s_card_released = true;
    s_card_release = now;
  }
  Card card;
  card.name = s_card_name;
  card.art = s_card_art;
  card.color = s_card_color;
  card.has_color = s_card_has_color;
  card.held = std::chrono::duration<float>(now - s_card_start).count();
  card.in = std::min(1.0f, std::chrono::duration<float>(now - s_card_start) / std::chrono::duration<float>(CARD_IN));
  card.alpha = card.in;
  // (The CSS when no Landed came: a Play the game took some other way.)
  if (s_card_landed_set)
    card.landed = std::chrono::duration<float>(now - s_card_landed).count();
  else if (s_card_css_set)
    card.landed = std::chrono::duration<float>(now - s_card_css).count();
  if (s_card_released)
  {
    card.out = std::chrono::duration<float>(now - s_card_release) / std::chrono::duration<float>(CARD_OUT);
    if (card.out >= 1.0f)
    {
      s_card_name.clear();
      return {};
    }
    card.alpha = std::min(card.alpha, 1.0f - card.out);
  }
  return card;
}
}  // namespace Online::GameSwitchKept
