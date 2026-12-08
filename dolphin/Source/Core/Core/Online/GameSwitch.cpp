// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Core/Online/GameSwitch.h"

#include <algorithm>
#include <cctype>
#include <chrono>
#include <filesystem>
#include <map>
#include <mutex>
#include <optional>
#include <thread>
#include <utility>

#include <picojson.h>

#include <fmt/format.h>

#include "Common/Buffer.h"
#include "Common/CommonPaths.h"
#include "Common/Config/Config.h"
#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"
#include "Common/StringUtil.h"
#include "Common/Version.h"
#include "BrawlOnline/Online/GameBridge.h"
#include "BrawlOnline/Online/GameBuild.h"
#include "BrawlOnline/Online/Rooms.h"
#include "BrawlOnline/Rollback/GameplaySession.h"
#include "Core/Config/MainSettings.h"
#include "Core/Core.h"
#include "Core/NetPlayProto.h"
#include "Core/Online/SpecialAssets.h"
#include "Core/Rollback/MachineSession.h"
#include "Core/State.h"
#include "Core/System.h"

namespace Online::GameSwitch
{
namespace
{
using Clock = std::chrono::steady_clock;

std::mutex s_mutex;
std::map<std::string, Common::UniqueBuffer<u8>> s_prepared;  // (under s_mutex)

double Ms(Clock::time_point from, Clock::time_point to)
{
  return std::chrono::duration<double, std::milli>(to - from).count();
}

void SetCard(const std::string& card)
{
  // The current-run layer is over the command line's -C, which is how the launcher names the card.
  Config::SetCurrent(Config::MAIN_WII_SD_CARD_IMAGE_PATH, card);
  // (UICommon's config callback does this too; not every frontend has it.)
  File::SetUserPath(F_WIISDCARDIMAGE_IDX, card);
}
}  // namespace

bool Prepare(const std::string& state_file, std::string* error)
{
  Common::UniqueBuffer<u8> buffer;
  State::ReadFile(state_file, buffer);
  if (buffer.empty())
  {
    *error = fmt::format("{} is not a state of this game for this Dolphin", state_file);
    return false;
  }
  std::lock_guard lk(s_mutex);
  s_prepared[state_file] = std::move(buffer);
  return true;
}

void Forget()
{
  std::lock_guard lk(s_mutex);
  s_prepared.clear();
}

bool Switch(Core::System& system, const std::string& card, const std::string& state_file,
            const std::string& boot_file, Timings* timings, std::string* error,
            const std::function<void()>& after_load)
{
  const auto start = Clock::now();
  if (!Core::IsRunning(system))
  {
    *error = "no game is running";
    return false;
  }
  if (NetPlay::IsNetPlayRunning() || Machine::IsArmed() || Gprb::Session::IsRunning())
  {
    *error = "a session is running";
    return false;
  }
  if (!File::Exists(card))
  {
    *error = fmt::format("no SD card image at {}", card);
    return false;
  }

  Common::UniqueBuffer<u8> read;
  std::unique_lock prepared_lock(s_mutex);
  auto prepared = s_prepared.find(state_file);
  if (prepared == s_prepared.end())
  {
    prepared_lock.unlock();
    State::ReadFile(state_file, read);
    if (read.empty())
    {
      *error = fmt::format("{} is not a state of this game for this Dolphin", state_file);
      return false;
    }
  }
  Common::UniqueBuffer<u8>& state = prepared == s_prepared.end() ? read : prepared->second;
  const auto have_state = Clock::now();

  const std::string old_card = File::GetUserPath(F_WIISDCARDIMAGE_IDX);
  SetCard(card);

  bool ok = false;
  std::string failure;
  Clock::time_point kept, loaded;
  {
    const Core::CPUThreadGuard guard(system);
    Common::UniqueBuffer<u8> undo;
    State::SaveToBuffer(system, undo);
    kept = Clock::now();
    ok = State::LoadFromBuffer(system, state, &failure);
    if (ok)
    {
      // What Dolphin knows of the build that ran: forgotten, as at a boot.
      Online::GameBuild::OnBoot(boot_file);
      Online::GameBridge::OnGameSwitched();
      Online::SpecialAssets::Reset();
      if (after_load)
        after_load();
    }
    else
    {
      SetCard(old_card);
      std::string undo_failure;
      if (!State::LoadFromBuffer(system, undo, &undo_failure))
        ERROR_LOG_FMT(CORE, "GameSwitch: the machine could not be put back: {}", undo_failure);
    }
    loaded = Clock::now();
  }
  if (prepared_lock.owns_lock())
    prepared_lock.unlock();

  if (timings)
  {
    timings->read_ms = Ms(start, have_state);
    timings->undo_ms = Ms(have_state, kept);
    timings->load_ms = Ms(kept, loaded);
    timings->total_ms = Ms(start, loaded);
  }
  if (!ok)
  {
    *error = fmt::format("the state did not load ({}): the game is as it was", failure);
    ERROR_LOG_FMT(CORE, "GameSwitch: {} into {}: {}", state_file, card, *error);
    return false;
  }
  NOTICE_LOG_FMT(CORE, "GameSwitch: {} with card {} (boot {}) in {:.0f} ms", state_file, card,
                 boot_file, Ms(start, loaded));
  return true;
}

// ---- A search of several games ----
namespace
{
std::mutex s_kept_mutex;
std::map<std::string, int> s_menus_seen;  // (under s_kept_mutex) AtMenus calls in a row, by key
std::string s_last_menus_key;

// The card (GetCard).
std::mutex s_card_mutex;
std::string s_card_name;       // "" none
Clock::time_point s_card_start, s_card_switched, s_card_release;
bool s_card_switched_set = false, s_card_released = false;
constexpr auto CARD_IN = std::chrono::milliseconds(150);
constexpr auto CARD_OUT = std::chrono::milliseconds(300);
constexpr auto CARD_HOLD_MAX = std::chrono::seconds(4);   // after the switch, at most
constexpr int MENUS_CALLS = 4;                            // 2 s at the menus (twice a second)

std::string KeptPath(const std::string& key, const char* ext)
{
  std::string name;
  for (char c : key)
    name += (std::isalnum(static_cast<unsigned char>(c)) || c == '+' || c == '-') ? c : '_';
  return File::GetUserPath(D_ONLINE_IDX) + "game-switch/" + name + ext;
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

// The newest change in the Brawl save (the NAND's RSBE title data): a snapshot holds the save the
// game read at its boot.
std::string SaveStamp()
{
  std::error_code ec;
  const auto dir = StringToPath(File::GetUserPath(D_WIIROOT_IDX) + "/title/00010000/52534245/data");
  long long newest = 0;
  for (const auto& e : std::filesystem::directory_iterator(dir, ec))
  {
    std::error_code ec2;
    const auto t = e.last_write_time(ec2);
    if (!ec2)
      newest = std::max<long long>(newest, t.time_since_epoch().count());
  }
  return fmt::format("{}", newest);
}

std::string Fingerprint(const std::string& key, const std::string& card)
{
  return fmt::format("{}|{}|{}|{}", Common::GetScmRevStr(), key, Stamp(card), SaveStamp());
}

std::string KeptFingerprint(const std::string& key)
{
  std::string text;
  picojson::value v;
  if (!File::ReadFileToString(KeptPath(key, ".json"), text) || !picojson::parse(v, text).empty() ||
      !v.is<picojson::object>())
    return {};
  const auto& o = v.get<picojson::object>();
  const auto it = o.find("fingerprint");
  return it != o.end() && it->second.is<std::string>() ? it->second.get<std::string>() : std::string();
}

void BeginCard(const std::string& name)
{
  std::lock_guard lk(s_card_mutex);
  s_card_name = name;
  s_card_start = Clock::now();
  s_card_switched_set = false;
  s_card_released = false;
}

void CardSwitched()
{
  std::lock_guard lk(s_card_mutex);
  s_card_switched = Clock::now();
  s_card_switched_set = true;
}

void ReleaseCard()
{
  std::lock_guard lk(s_card_mutex);
  if (!s_card_released)
  {
    s_card_released = true;
    s_card_release = Clock::now();
  }
}
}  // namespace

void AtMenus(Core::System& system, const std::string& key)
{
  {
    std::lock_guard lk(s_kept_mutex);
    if (key != s_last_menus_key)
      s_menus_seen.clear();
    s_last_menus_key = key;
    if (++s_menus_seen[key] != MENUS_CALLS)
      return;
  }
  if (NetPlay::IsNetPlayRunning() || Machine::IsArmed() || Gprb::Session::IsRunning())
    return;
  const std::string card = File::GetUserPath(F_WIISDCARDIMAGE_IDX);
  const std::string fingerprint = Fingerprint(key, card);
  if (KeptFingerprint(key) == fingerprint && File::Exists(KeptPath(key, ".sav")))
    return;
  const std::string sav = KeptPath(key, ".sav");
  File::CreateFullPath(sav);
  State::SaveAs(system, sav);
  picojson::object o;
  o["key"] = picojson::value(key);
  o["fingerprint"] = picojson::value(fingerprint);
  // The launcher-Play counter the game has seen (Rooms::DirectSeq), put back at a switch to it.
  o["directSeq"] = picojson::value(static_cast<double>(Online::Rooms::DirectSeq()));
  const std::string meta = KeptPath(key, ".json");
  File::WriteStringToFile(meta, picojson::value(o).serialize());
  {
    std::lock_guard lk(s_mutex);
    s_prepared.erase(sav);
  }
  NOTICE_LOG_FMT(CORE, "GameSwitch: kept a snapshot of {} at its menus ({})", key, sav);
}

bool SwitchToKept(Core::System& system, const std::string& key, const std::string& name,
                  const std::string& card, const std::string& boot)
{
  const std::string sav = KeptPath(key, ".sav");
  if (!File::Exists(sav) || KeptFingerprint(key) != Fingerprint(key, card))
  {
    NOTICE_LOG_FMT(CORE, "GameSwitch: no current snapshot of {}", key);
    return false;
  }
  State::WaitForPendingSaves();
  BeginCard(name);
  std::this_thread::sleep_for(CARD_IN);   // (the card fades in over the old game first)
  // The launcher-Play counter the snapshot's game has seen (see below).
  std::optional<u8> direct_seq;
  {
    std::string text;
    picojson::value v;
    if (File::ReadFileToString(KeptPath(key, ".json"), text) && picojson::parse(v, text).empty() &&
        v.is<picojson::object>() && v.contains("directSeq") && v.get("directSeq").is<double>())
      direct_seq = static_cast<u8>(v.get("directSeq").get<double>());
  }
  Timings t;
  std::string error;
  // The game in the snapshot has seen the launcher-Play counter of then: so it is again before its
  // first frame, and only the switch's own paired Play (Rooms::QueueSelf, after this) is new to it.
  const auto restore_seq = [&] {
    if (direct_seq)
      Online::Rooms::SetDirectSeq(*direct_seq);
  };
  if (!Switch(system, card, sav, boot, &t, &error, restore_seq))
  {
    WARN_LOG_FMT(CORE, "GameSwitch: the switch to {} failed: {}", key, error);
    ReleaseCard();
    return false;
  }
  CardSwitched();
  NOTICE_LOG_FMT(CORE, "GameSwitch: {} from its snapshot in {:.0f} ms", key, t.total_ms);
  return true;
}

Card GetCard()
{
  std::lock_guard lk(s_card_mutex);
  if (s_card_name.empty())
    return {};
  const auto now = Clock::now();
  // Held until the new game is on its character select (or for CARD_HOLD_MAX), then faded out.
  if (s_card_switched_set && !s_card_released &&
      (Online::Rooms::GetScreen() == Online::Rooms::Screen::OnlineCss || now - s_card_switched > CARD_HOLD_MAX))
  {
    s_card_released = true;
    s_card_release = now;
  }
  float alpha = std::min(1.0f, std::chrono::duration<float>(now - s_card_start) / std::chrono::duration<float>(CARD_IN));
  if (s_card_released)
  {
    const float out = std::chrono::duration<float>(now - s_card_release) / std::chrono::duration<float>(CARD_OUT);
    if (out >= 1.0f)
    {
      s_card_name.clear();
      return {};
    }
    alpha = std::min(alpha, 1.0f - out);
  }
  return {alpha, s_card_name};
}
}  // namespace Online::GameSwitch
