// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The game under the online code (docs/design/brawl-online-core.md §2): Dolphin's emulator, or
// EmissaryRecomp's runtime. The session runs as hooks in Brawl's main loop (sora_scene's
// gfApplication loop: LOOP_TOP at 0x800171b4, FRAME_END at 0x80017504, the loop's end); at each
// hook it tells the engine what the game does next. One engine per process, set at start-up
// (SetEngine) before any session runs.

#pragma once

#include <array>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <initializer_list>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "BrawlOnline/CommonTypes.h"

namespace BrawlOnline
{
// Brawl's game loop (gfApplication::mainLoop, RSBE01): where the session's hooks sit.
constexpr u32 LOOP_TOP = 0x800171b4;   // li r25,1
constexpr u32 FRAME_END = 0x80017504;  // stw r0,0x100(r23): the frame counter's store
constexpr u32 LOOP_END = 0x80017508;   // b mainLoop top

// The guest registers the session keeps across a call it makes into the game (and puts back after).
struct GuestRegs
{
  std::array<u32, 32> gpr{};
  std::array<std::array<u64, 2>, 32> ps{};  // the paired singles, as two raw 64-bit halves
  std::array<u64, 8> cr{};                  // the CR fields as the engine keeps them
  u32 fpscr = 0;
  u8 xer_ca = 0;
  u8 xer_so_ov = 0;
  u16 xer_stringctrl = 0;
  u32 lr = 0;
  u32 ctr = 0;
};

// Which engine this is, as the servers learn it (docs/design/brawl-online-core.md §10, "Which
// engine"): mm's hello and tickets and the game reports carry it as `engine` and `engineVersion`,
// so desync and speed numbers can be split by engine. `name`: "dolphin", "emissary"
// (EmissaryRecomp) or "unknown"; `version`: the engine's own build ("v0.2.5" for our Dolphin, the
// recomp's release), at most 64 printable ASCII characters (the servers cut the rest).
struct EngineIdentity
{
  std::string name;
  std::string version;
};

// Which builds can play each other online: two games whose NETCODE_VERSION differs fail the
// session's barrier ("match setup differs"), so mm keeps them apart (`netcode` in its hello and
// tickets; a build from before the field is 1). Bump it with anything that makes a build unable to
// play the one before it (the setup hash's COUNTDOWN_INPUT_VERSION, GameplaySession.cpp; the
// session's start frame; the messages peers send). 2 = the frame-end present (2026-11-30).
constexpr u32 NETCODE_VERSION = 2;

class Engine
{
public:
  virtual ~Engine() = default;

  // ---- Which engine ----

  // Not pure: an engine that does not say is "unknown" to the servers (never taken for Dolphin).
  virtual EngineIdentity Identity() const { return {"unknown", ""}; }

  // ---- Brawl's main loop, at the session's hooks ----

  // At the loop top: run this pass of the loop (the game's frame).
  virtual void ContinueFrame() = 0;
  // At the loop top: skip this pass (no game logic), on to the loop's end.
  virtual void SkipFrame() = 0;
  // At the loop's end: back to the loop top.
  virtual void BackToLoopTop() = 0;
  // At FRAME_END: the instruction the hook replaced (the frame counter's store), then on.
  virtual void FinishFrameEnd() = 0;
  // At the loop top: call a game function with up to 3 arguments (r3..r5); it returns to the loop
  // top, where the session's hook runs again.
  virtual void CallFromLoopTop(u32 function, std::initializer_list<u32> args) = 0;
  // A guest general-purpose register at the current hook (r24: the game frame at FRAME_END, ...).
  virtual u32 Gpr(int index) const = 0;
  // The registers a guest call changes, kept and put back around it.
  virtual void SaveGuestRegs(GuestRegs* out) const = 0;
  virtual void RestoreGuestRegs(const GuestRegs& in) = 0;
  // The emulated CPU (or the game's thread) is running, not paused or stopped.
  virtual bool CpuRunning() const = 0;
  // The game's window is the one in front (game-status.json `focused`, by which the launcher plays its
  // match-found and room-joined sounds only to a player who is looking elsewhere). Asked from the rooms
  // thread. None: an engine that does not say. (BRAWL_ONLINE_ENGINE_WINDOW_FOCUS: an engine built
  // against older cores can leave its override out.)
#define BRAWL_ONLINE_ENGINE_WINDOW_FOCUS 1
  virtual std::optional<bool> WindowFocused() const { return std::nullopt; }

  // ---- Emulated time and the session's pacing ----
  // The names and types are Dolphin's CoreTiming / SystemTimers / VideoInterface ones (Dolphin's
  // engine forwards each to the call of the same name; CoreTiming.h says what each does).
  using Clock = std::chrono::steady_clock;
  using DT = Clock::duration;
  using TimePoint = Clock::time_point;

  // The emulated CPU's ticks, how many make a second, a video field's worth, the time base.
  virtual u64 GetTicks() const = 0;
  virtual u32 GetTicksPerSecond() const = 0;
  virtual u32 GetTicksPerField() const = 0;
  virtual u64 GetFakeTimeBase() const = 0;
  // A rollback's re-run is running (unthrottled, not shown).
  virtual bool IsRollbackResimulating() const = 0;
  virtual void SetRollbackResimulating(bool resimulating) = 0;
  // The wait at the loop top for the game's file and sound loads.
  virtual void SetRollbackLoadWait(bool waiting) = 0;
  // The audio clock waits for re-runs (by fields added as pauses).
  virtual void SetRollbackAudioWaits(bool wait) = 0;
  virtual void AddRollbackAudioPause(s64 ticks) = 0;
  // The game's sound silenced (true), or back to the user's settings (false), while a playback runs
  // fast: a spectator's or a room watcher's catch-up to the live edge, a seek's fast-forward
  // (GameplaySession's PlaybackMute; bug reports #103, #309). Dolphin sets its sound stream's volume
  // to 0, then back from its settings (never the saved ones); EmissaryRecomp drops its output
  // meanwhile. (BRAWL_ONLINE_ENGINE_PLAYBACK_MUTE: an engine built against older cores can leave its
  // override out.)
#define BRAWL_ONLINE_ENGINE_PLAYBACK_MUTE 1
  virtual void SetPlaybackMuted(bool /*muted*/) {}
  // Time sync: the emulation speed times this (1.0 = none); the timeline moved earlier.
  virtual void SetRollbackSpeedAdjustment(double factor) = 0;
  virtual void AdvanceThrottle(DT amount) = 0;
  // The frame pacing: present pacing on or off, the sleep lead for a coming rollback, a re-anchor
  // at the current time, a rollback's burst keeping the schedule.
  virtual void SetPresentPacing(bool on) = 0;
  using PacedSleepLead = DT (*)();
  virtual void SetPacedSleepLead(PacedSleepLead lead) = 0;
  virtual void ResetThrottleToNow() = 0;
  virtual void BeginRollbackBurst() = 0;
  // How far behind its schedule the pacing was at worst since the last call; the host time the
  // current emulated instant is due at (empty while unthrottled); sleep until a host time.
  virtual DT TakeMaxBehindSchedule() = 0;
  virtual std::optional<TimePoint> ScheduledHostTime() = 0;
  virtual void SleepUntil(TimePoint time_point) = 0;

  // ---- Snapshots: what a rollback saves and restores ----
  // Dolphin's RollbackManager (RollbackManager.h says what each does); the recomp's snapshot store.
  // A save is tagged with the session's frame; NO_TAG for one that loads go to by count.
  static constexpr s64 NO_TAG = INT64_MIN;
  using Ranges = std::vector<std::pair<u32, u32>>;  // (effective address, size)
  struct PhysRange
  {
    u32 phys_start = 0;  // address & 0x1FFFFFFF
    u32 phys_end = 0;
  };
  // Gameplay-only snapshots of these ranges (never restoring `exclude`), or the whole machine.
  virtual void BeginRegionMode(const Ranges& ranges, const Ranges& exclude) = 0;
  virtual void EndRegionMode() = 0;
  virtual void ToggleFrameSave() = 0;
  virtual void SaveFrame(s64 tag) = 0;
  virtual bool LoadFrame(int frames_back) = 0;
  virtual int SlotsBackForTag(s64 tag) const = 0;
  virtual int RingCount() const = 0;  // how many saves back a load can go
  // The plugin's mailbox (Online/GameBridge.h), never restored; set by the bridge.
  virtual std::optional<PhysRange> MailboxRegion() const = 0;
  virtual void SetMailboxRegion(u32 virt_addr, u32 size_bytes) = 0;
  // For the session's stats file: the snapshots' counters by name, and the granules a partial
  // save skipped by physical address.
  virtual std::vector<std::pair<std::string, double>> SnapshotStats() const = 0;
  virtual std::vector<std::pair<u32, u64>> PartialGranuleSkips() const = 0;

  // ---- The picture while the game stands still ----
  // The game's thread waits at the loop top, between two frames (a replay paused, held at its end
  // or seeking nothing; a live playback waiting for frames: spectating, a room's game watched):
  // show the last frame again with the on-screen UI over it (the replay overlay, messages), and
  // keep the window and controllers answering. Called on the game's thread about 30 times a second
  // while it waits, without the session's lock. Dolphin's video thread redraws by itself (the
  // session asks it to: Presenter::RedrawLastFrame) and its host thread runs the window, so
  // Dolphin's engine does nothing here; EmissaryRecomp presents and handles its window's events on
  // the game's thread. (BRAWL_ONLINE_ENGINE_STANDING_STILL: an engine built against older cores can
  // leave its override out.)
#define BRAWL_ONLINE_ENGINE_STANDING_STILL 1
  virtual void WhileStandingStill() {}

  // ---- Diagnostics ----
  // Called from the session's network thread (any thread but the game's) when the game has not
  // run a session frame for a second or more (GameplaySession's loop watch): what the engine can
  // tell about its game thread then, appended to that log line ("" for nothing more). Dolphin's
  // own stall tracer covers its CPU thread. (BRAWL_ONLINE_ENGINE_STALL_REPORT: an engine built
  // against older cores can leave its override out.)
#define BRAWL_ONLINE_ENGINE_STALL_REPORT 1
  virtual std::string StallReport() const { return {}; }

  // ---- Input delay ----
  // Frames added to the delay an automatic profile picks (Aggressive, Normal, Smooth:
  // Gprb::Session::ProfileInputDelay), for an engine whose screen shows a frame sooner than the
  // profiles were made for: its players then feel what they felt before, with fewer rollbacks. A
  // delay the player set in frames is kept as set. Both engines present each frame when the game
  // finishes drawing it instead of at the game's copy of it during the next frame (the frame-end
  // present, below), ~14-15 ms sooner, and add 1.
  // (BRAWL_ONLINE_ENGINE_PROFILE_DELAY_FRAMES: an engine built against older cores can leave its
  // override out.)
#define BRAWL_ONLINE_ENGINE_PROFILE_DELAY_FRAMES 1
  virtual int ProfileDelayFrames() const { return 0; }

  // ---- The picture at the frame's end ----
  // Brawl draws a frame's picture after the frame's logic and copies it out for display (its XFB
  // copy) only during the next frame, after that frame's logic and its wait for the field: shown
  // at that copy, every picture reached the screen a frame late, and the frame's pacing wait sat
  // between its controller read and its drawing. With the frame-end present an engine shows each
  // picture when Brawl finishes drawing it (its draw sync token 0xFFE0 at the frame's end) and
  // paces each frame once, at the loop top, before the controllers are read: read, run, draw and
  // show in one go, ~15 ms sooner (docs/design/frame-end-present.md).
  // (BRAWL_ONLINE_ENGINE_FRAME_END_PRESENT: an engine built against older cores can leave these
  // out.)
#define BRAWL_ONLINE_ENGINE_FRAME_END_PRESENT 1
  // Whether what runs next presents at the frame's end and paces at the loop top: the menus,
  // offline play, live games and replays of Replay::SIM_VERSION_FRAME_END or later (true, the
  // default); an older replay plays as it was recorded (false). Set by the session when a game
  // starts, and back to true when it ends.
  virtual void SetFrameEndPresent(bool /*on*/) {}
  // At every pass's loop top of a frame-end session (re-runs too), before its snapshot save: the
  // engine hands its GPU what the game sent it, so the frame that just ended can be shown before
  // the loop top's pacing wait. Dolphin's deterministic GPU thread only gets the FIFO the CPU
  // thread preprocessed, at its sync slots; the loop top's preprocessing moves when the game's GPU
  // interrupts come in emulated time, which is why a frame-end session is a new SIM_VERSION.
  virtual void FlushGpuAtLoopTop() {}
  // At a pass's start: whether it draws nothing on the host GPU (a re-run nobody sees). The game's
  // own code runs as it would; only the host's draws, clears and VRAM copies are left out. An engine
  // that renders otherwise (or always) leaves this out.
  virtual void SetResimRenderSkip(bool /*on*/) {}
  // At a frame-end session's loop top, outside re-runs, before the local controllers are read:
  // the frame's pacing wait (to the loop top's due time, less a coming rollback's lead). Returns
  // whether it paced there (the session then reads the local controller again after it); false for
  // an engine that paces its loop top itself (EmissaryRecomp's RunLoop, before the session's hook).
  virtual bool PaceLoopTop() { return false; }
  // Subframe visual corrections: while PacedSleepLead is called inside the loop-top sleep, the
  // target host time the sleep is waiting for; whether the host display/VSync setup can present a
  // second corrected picture inside the current 59.94 Hz field without stalling; and marking the
  // final pass of a rollback-only correction burst so its frame-end token presents immediately.
  virtual std::optional<TimePoint> PacedSleepTarget() const { return std::nullopt; }
  virtual bool SubframeCorrectionAllowed() const { return false; }
  virtual void SetSubframeCorrectionPass(bool /*on*/) {}
  // A match starts: what an earlier one found too slow for corrections is forgotten.
  virtual void StartSubframeCorrections() {}

  // ---- A search of several games (docs/design/game-switch.md §4.3) ----

  // mm found the opponent in another build of the game (its `key`; `name` what the player reads):
  // become it, from the snapshot of it this engine kept at its menus (AtMenus), with its SD card
  // and boot file. True: the running game is that build now, at its menus. False: no usable
  // snapshot, nothing changed (the launcher starts that build instead). Not on the game's thread.
  virtual bool SwitchGame(const std::string& /*key*/, const std::string& /*name*/, const std::string& /*card*/,
                          const std::string& /*boot*/)
  {
    return false;
  }
  // No usable snapshot of build `key` (SwitchGame false): boot it in this engine's own window, the
  // card naming it up meanwhile (GameSwitchKept::BeginCard, Rebooting), with its SD card and boot
  // file. True: the boot is on its way (the game queued meanwhile, Rooms::QueueSelf, reaches the new
  // game at its menus). False: the engine can't (the launcher starts that build instead). Not on the
  // game's thread.
  virtual bool RebootGame(const std::string& /*key*/, const std::string& /*name*/, const std::string& /*card*/,
                          const std::string& /*boot*/)
  {
    return false;
  }
  // The running game (build `key`) sits idle at its menus, outside any session: the engine may
  // keep a snapshot of it for a later SwitchGame. On the game's thread, at the frame's end.
  virtual void AtMenus(const std::string& /*key*/) {}
};

// The process's engine (Dolphin registers its own at start-up; EmissaryRecomp its own).
Engine& GetEngine();
void SetEngine(Engine* engine);
// The process's engine's Identity(), or "unknown" before one is set (never aborts: the online
// connections can start before any game does).
EngineIdentity ThisEngine();
}  // namespace BrawlOnline
