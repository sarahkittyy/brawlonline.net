// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Core/Online/GameSwitch.h"

#include <algorithm>
#include <chrono>
#include <map>
#include <mutex>
#include <atomic>
#include <thread>
#include <utility>

#include <fmt/format.h>

#include "Common/Buffer.h"
#include "Common/CommonPaths.h"
#include "Common/Config/Config.h"
#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"
#include "Common/StringUtil.h"
#include "BrawlOnline/Online/GameBridge.h"
#include "BrawlOnline/Online/GameBuild.h"
#include "BrawlOnline/Online/GameSwitchKept.h"
#include "BrawlOnline/Rollback/GameplaySession.h"
#include "Core/Config/MainSettings.h"
#include "Core/Core.h"
#include "Core/IOS/SDIO/SDCardStorage.h"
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

// ---- A search of several games (the kept snapshots: core's Online/GameSwitchKept) ----
namespace
{
// The Brawl save this Dolphin plays with (a snapshot holds the save the game read at its boot).
std::string SaveDir()
{
  return File::GetUserPath(D_WIIROOT_IDX) + "/title/00010000/52534245/data";
}

// What a snapshot of build `key` on `card` must have been made from: GameSwitchKept's, and the
// card's overlay (the game in the snapshot has read the card's file tables, which the overlay has).
std::string Fingerprint(const std::string& key, const std::string& card)
{
  const std::string overlay = IOS::HLE::ListedSDCardStamp(card);
  return Online::GameSwitchKept::Fingerprint(overlay.empty() ? key : key + " " + overlay, card,
                                             SaveDir());
}
}  // namespace

void AtMenus(Core::System& system, const std::string& key)
{
  if (!Online::GameSwitchKept::LongAtMenus(key))
    return;
  if (NetPlay::IsNetPlayRunning() || Machine::IsArmed() || Gprb::Session::IsRunning())
    return;
  const std::string fingerprint = Fingerprint(key, File::GetUserPath(F_WIISDCARDIMAGE_IDX));
  if (Online::GameSwitchKept::Current(key, fingerprint))
    return;
  const std::string sav = Online::GameSwitchKept::Path(key, ".sav");
  File::CreateFullPath(sav);
  State::SaveAs(system, sav, /*quiet=*/true);
  Online::GameSwitchKept::Noted(key, fingerprint);
  {
    std::lock_guard lk(s_mutex);
    s_prepared.erase(sav);
  }
  NOTICE_LOG_FMT(CORE, "GameSwitch: kept a snapshot of {} at its menus ({})", key, sav);
}

bool SwitchToKept(Core::System& system, const std::string& key, const std::string& name,
                  const std::string& card, const std::string& boot)
{
  const std::string sav = Online::GameSwitchKept::Path(key, ".sav");
  if (!Online::GameSwitchKept::Current(key, Fingerprint(key, card)))
  {
    NOTICE_LOG_FMT(CORE, "GameSwitch: no current snapshot of {}", key);
    return false;
  }
  State::WaitForPendingSaves();
  Online::GameSwitchKept::BeforeLoad(key);
  Online::GameSwitchKept::BeginCard(name);
  // The snapshot is read while the card comes in, so the switch is only its load as the card
  // stops: the new game takes its Play (and plays its confirm sound) right after. The load starts
  // when the card is 99% in (its last 30 ms ease the last ~15 px, which the load's freeze hides).
  const auto card_in = std::chrono::steady_clock::now() +
                       std::chrono::milliseconds(Online::GameSwitchKept::CARD_IN_MS - 30);
  std::string prepare_error;
  if (!Prepare(sav, &prepare_error))
    WARN_LOG_FMT(CORE, "GameSwitch: {}", prepare_error);
  std::this_thread::sleep_until(card_in);
  Timings t;
  std::string error;
  const bool switched = Switch(system, card, sav, boot, &t, &error);
  Forget();   // (the read snapshot, ~100 MB)
  if (!switched)
  {
    WARN_LOG_FMT(CORE, "GameSwitch: the switch to {} failed: {}", key, error);
    Online::GameSwitchKept::TakeDirectSeq();
    Online::GameSwitchKept::Failed();
    return false;
  }
  Online::GameSwitchKept::Switched();
  NOTICE_LOG_FMT(CORE, "GameSwitch: {} from its snapshot in {:.0f} ms", key, t.total_ms);
  return true;
}

namespace
{
std::mutex s_reboot_mutex;
std::function<bool(const std::string&)> s_reboot_handler;  // (under s_reboot_mutex)
std::string s_reboot_boot;                                 // (under s_reboot_mutex)
std::string s_reboot_card;                                 // (under s_reboot_mutex)
std::atomic<bool> s_reboot_pending{false};

void BootPending()
{
  std::function<bool(const std::string&)> handler;
  std::string boot, card;
  {
    std::lock_guard lk(s_reboot_mutex);
    handler = s_reboot_handler;
    boot = s_reboot_boot;
    card = s_reboot_card;
  }
  // The card now, not before the stop: the stop clears the current-run layer, and a frontend's
  // config callback then put the command line's card (-C) back.
  SetCard(card);
  const bool ok = handler && handler(boot);
  s_reboot_pending = false;
  if (!ok)
  {
    ERROR_LOG_FMT(CORE, "GameSwitch: {} did not boot", boot);
    Online::GameSwitchKept::Failed();
  }
}
}  // namespace

void SetRebootHandler(std::function<bool(const std::string& boot)> handler)
{
  std::lock_guard lk(s_reboot_mutex);
  s_reboot_handler = std::move(handler);
}

bool RebootPending()
{
  return s_reboot_pending;
}

bool RebootInto(Core::System& system, const std::string& key, const std::string& name,
                const std::string& card, const std::string& boot)
{
  {
    std::lock_guard lk(s_reboot_mutex);
    if (!s_reboot_handler)
      return false;
  }
  if (s_reboot_pending || NetPlay::IsNetPlayRunning() || Machine::IsArmed() || Gprb::Session::IsRunning() ||
      !Core::IsRunning(system) || !File::Exists(card) || !File::Exists(boot))
  {
    return false;
  }
  // Once, for the process: the boot follows the stop (on the host thread, as the frontend's own boots).
  static const Common::EventHook s_hook = Core::AddOnStateChangedCallback([](Core::State state) {
    if (state == Core::State::Uninitialized && s_reboot_pending)
      Core::QueueHostJob([](Core::System&) { BootPending(); }, true);
  });
  Online::GameSwitchKept::BeginCard(name);
  // The card fully in before the picture stops: the window keeps its last one until the new game draws.
  std::this_thread::sleep_for(std::chrono::milliseconds(Online::GameSwitchKept::CARD_IN_MS + 50));
  Online::GameSwitchKept::Rebooting();
  {
    std::lock_guard lk(s_reboot_mutex);
    s_reboot_boot = boot;
    s_reboot_card = card;
  }
  s_reboot_pending = true;
  Core::QueueHostJob([](Core::System& sys) { Core::Stop(sys); }, false);
  NOTICE_LOG_FMT(CORE, "GameSwitch: no snapshot of {}: booting {} here with card {}", key, boot, card);
  return true;
}

}  // namespace Online::GameSwitch
