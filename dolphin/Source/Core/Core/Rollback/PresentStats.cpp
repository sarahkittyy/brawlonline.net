// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Core/Rollback/PresentStats.h"

#include "Core/Rollback/DeltaSaveSlot.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <mutex>
#include <optional>
#include <random>
#include <string>
#include <string_view>
#include <utility>

#include <fmt/format.h>
#ifdef _WIN32
#include <process.h>
#else
#include <unistd.h>
#endif

#include "Common/Logging/Log.h"
#include "Common/Swap.h"
#include "Core/HW/Memmap.h"

#include "Core/Core.h"
#include "Core/CoreTiming.h"
#include "Core/Rollback/ClipRecorder.h"
#include "BrawlOnline/Rollback/GameplaySession.h"
#include "Core/Rollback/InputTrace.h"
#include "Core/Rollback/MachineSession.h"
#include "Core/System.h"
#include "VideoCommon/Fifo.h"
#include "VideoCommon/VideoConfig.h"

namespace Rollback::PresentStats
{
namespace
{
std::atomic<u64> s_xfb_fields{0};
std::atomic<u64> s_xfb_fields_skipped{0};
std::atomic<u64> s_xfb_copies{0};
std::atomic<u64> s_xfb_copies_skipped{0};
std::atomic<u64> s_presents{0};
std::atomic<u64> s_duplicate_presents{0};
std::atomic<u64> s_displayed_frames{0};
std::atomic<u64> s_displayed_frames_after_resim{0};
std::array<std::atomic<u64>, HISTOGRAM_SIZE> s_outputs_per_frame{};
std::array<std::atomic<u64>, HISTOGRAM_SIZE> s_outputs_per_frame_after_resim{};

std::atomic<u64> s_outputs_since_displayed_frame{0};
bool s_seen_displayed_frame = false;  // CPU thread

// Deterministic dual core: decisions made by the FIFO preprocessor on the CPU thread, taken by the
// GPU thread in the same command order.
struct CopyDecision
{
  bool present;
  bool paced;     // CoreTiming's present pacing was on
  TimePoint due;  // paced: the copy's due time on the throttle's clock
  DT slack{};     // paced: the throttle's sleep since the previous presented copy
  bool redraw = false;  // not presented: the last frame shown again (a replay's seek)
  bool shows = false;   // a picture shown: an XFB copy or an end-of-render token
  bool subframe_correction = false;  // mid-sleep corrected picture of the current frame
  TimePoint made = Clock::now();  // when the CPU thread made it (SkipBackloggedPresent)
};
std::mutex s_copy_decisions_mutex;
std::deque<CopyDecision> s_copy_decisions;
// Video thread: the presented copy's decision, for PresentHoldUntil.
CopyDecision s_gpu_copy{};
bool s_gpu_copy_pending = false;
double s_last_hold_ms = 0;  // video thread: the hold of the frame being presented
std::atomic<u64> s_copy_decision_misses{0};
std::atomic<u64> s_backlog_skipped{0};  // SkipBackloggedPresent
// Video thread: SkipBackloggedPresent skipped the picture of the Present() in progress, so
// OnPresent counts it as skipped, not shown (Stats::presents, the cadence's intervals and hitches).
bool s_present_skipped = false;
// Video thread: whether the Present() in progress is a subframe visual correction.
bool s_gpu_present_is_subframe = false;
// CPU thread: final pass of a subframe visual correction burst.
std::atomic<bool> s_subframe_correction_pass{false};
// Host render window refresh rate in milli-Hz (0 = unknown), updated by Qt / host UI.
std::atomic<u32> s_display_refresh_mhz{0};
// Subframe correction counters and runtime swap-blocking backpressure state.
std::atomic<u64> s_subframe_presents{0};
std::atomic<u64> s_subframe_skipped{0};
std::atomic<u64> s_subframe_backoffs{0};
// The brake: the video thread's late corrections, the CPU thread's question and its reset.
std::mutex s_subframe_brake_mutex;
SubframeBrake s_subframe_brake;
// Video thread: when the last correction was shown, or dropped.
TimePoint s_subframe_last_at{};
constexpr double SUBFRAME_MIN_REFRESH_HZ = 115.0;
constexpr double SUBFRAME_GPU_STALL_MS = 9.0;
constexpr double SUBFRAME_BACKLOG_SKIP_MS = 6.0;
// A picture skipped for a backlog this soon after a correction counts against the corrections.
constexpr auto SUBFRAME_BLAME = std::chrono::milliseconds(33);

void OnLateSubframeCorrection(const char* why, double ms)
{
  std::optional<std::chrono::seconds> pause;
  {
    std::lock_guard lk(s_subframe_brake_mutex);
    pause = s_subframe_brake.OnLate(Clock::now());
  }
  if (!pause)
    return;
  s_subframe_backoffs.fetch_add(1, std::memory_order_relaxed);
  NOTICE_LOG_FMT(CORE, "Subframe visual corrections: paused for {} s: {} ({:.1f} ms)",
                 pause->count(), why, ms);
}

double TestPresentHz()
{
  static const double hz = [] {
    const char* env = std::getenv("PPR_TEST_PRESENT_HZ");
    double v = 0;
    int q = 2;
    return (env && std::sscanf(env, "%lf,%d", &v, &q) >= 1 && v > 0) ? v : 0.0;
  }();
  return hz;
}

int SubframeVisualEnvOverride()
{
  static const int mode = [] {
    const char* env = std::getenv("PPR_SUBFRAME_VISUAL");
    if (!env || !*env)
      return -1;
    if (std::strcmp(env, "0") == 0)
      return 0;
    if (std::strcmp(env, "1") == 0)
      return 1;
    return -1;
  }();
  return mode;
}
// Video thread: the deadline of the latest Present()'s present hold (0 before the first). The CPU
// thread checks it so PacedSleepLead does not wake early into a LoadFrame wait behind that hold.
std::atomic<s64> s_gpu_present_hold_until_ns{0};

// PPR_PRESENT_LOG
struct CpuStamp
{
  TimePoint copy;
  TimePoint due;  // the throttle's host time for the copy's emulated ticks
  TimePoint throttle_target, throttle_woke;  // the last throttle that slept before the copy
  TimePoint throttle_start;                  // and when it began
  int throttles = 0;                         // throttles that slept since the previous copy
  TimePoint loop_top;                        // the last displayed frame's start before the copy
  double gpu_wait_ms = 0;
  int bursts = 0;
  double burst_behind_ms = 0;
  TimePoint token;  // the last end-of-render token since the previous copy
  int tokens = 0;   // end-of-render tokens since the previous copy
  // TagDisplayedFrame (input trace): the displayed pass the copy is in and the picture it holds.
  s64 pass_frame = -1, picture_frame = -1, picture_confirmed = -1;
  bool after_resim = false;
};
// Brawl's draw sync token after renderNormal (fn_80023C70; docs/gameplay-rollback-status.md
// Phase 28).
constexpr u16 END_OF_RENDER_TOKEN = 0xFFE0;
std::mutex s_trace_mutex;
std::deque<CpuStamp> s_cpu_stamps;  // XFB copies preprocessed, not yet executed by the GPU thread
CpuStamp s_cpu_pending;             // CPU thread: since the previous presented XFB copy
CpuStamp s_gpu_stamp;               // GPU thread: the copy being presented
bool s_gpu_have_stamp = false;
TimePoint s_swap_start, s_intended, s_target, s_before_sleep, s_last_done, s_trace_origin;
bool s_have_target = false, s_have_origin = false;
u64 s_trace_index = 0;

bool PresentResimulated()
{
  static const bool value = [] {
    const char* env = std::getenv("PPR_ROLLBACK_PRESENT_RESIM");
    return env && std::strcmp(env, "1") == 0;
  }();
  return value;
}

bool IsResimulating()
{
  return Core::System::GetInstance().GetCoreTiming().IsRollbackResimulating();
}

// CPU thread (or the GPU thread in non-deterministic dual core, where it is approximate).
bool DecideXFBCopy()
{
  s_xfb_copies.fetch_add(1, std::memory_order_relaxed);
  if (s_subframe_correction_pass.load(std::memory_order_relaxed) && FrameEndShows())
    return true;
  if (IsResimulating() && !PresentResimulated())
  {
    s_xfb_copies_skipped.fetch_add(1, std::memory_order_relaxed);
    return false;
  }
  if (g_ActiveConfig.bImmediateXFB)
    s_outputs_since_displayed_frame.fetch_add(1, std::memory_order_relaxed);
  return true;
}

// The frame-end present's decisions (FrameEndShows), on the deciding thread (as the copies'): the
// last XFB copy was in frame-end mode and its pass's picture waits for the token after it.
struct FrameEndDecider
{
  bool awaits = false;
  bool token_shows = false;  // that pass is shown (not a re-run)
  bool subframe_correction = false;
};
FrameEndDecider s_frame_end;
// Deterministic dual core: the tokens' decisions, taken by the GPU thread in command order.
std::deque<CopyDecision> s_token_decisions;
std::atomic<u64> s_frame_end_presents{0};
std::atomic<u64> s_frame_end_fallbacks{0};
// Draws after the end-of-render token (OnGuestDraw). GPU thread (CPU thread in single core):
// a token ran and no XFB copy since.
bool s_after_frame_end_token = false;
// XFB copies still shown as before (FrameEndShows false): set at each draw after the token.
constexpr u32 FRAME_END_OVERLAY_COPIES = 120;
std::atomic<u32> s_overlay_copies_left{0};
u32 s_overlay_logs = 0;

// An XFB copy in frame-end mode: whether the copy is shown (`shown_pass`: its pass is not a re-run).
bool FrameEndCopy(bool shown_pass)
{
  if (!FrameEndShows())
  {
    s_frame_end.awaits = false;
    return shown_pass;
  }
  // No token since the copy before (a scene without one): that one's picture was never shown.
  const bool fallback = s_frame_end.awaits;
  if (fallback && shown_pass)
    s_frame_end_fallbacks.fetch_add(1, std::memory_order_relaxed);
  s_frame_end.awaits = true;
  s_frame_end.token_shows = shown_pass;
  s_frame_end.subframe_correction =
      shown_pass && s_subframe_correction_pass.load(std::memory_order_relaxed);
  return shown_pass && fallback && !s_frame_end.subframe_correction;
}

// CPU thread, a presented XFB copy or frame-end token (PresentTraceEnabled): its stamp.
CpuStamp TakeCpuStamp();
}  // namespace

bool OnXFBField(bool resimulating)
{
  s_xfb_fields.fetch_add(1, std::memory_order_relaxed);
  if (resimulating && !PresentResimulated())
  {
    s_xfb_fields_skipped.fetch_add(1, std::memory_order_relaxed);
    return false;
  }
  if (!g_ActiveConfig.bImmediateXFB)
    s_outputs_since_displayed_frame.fetch_add(1, std::memory_order_relaxed);
  return true;
}

namespace
{
// CPU thread, a presented XFB copy (PresentTraceEnabled): its stamp, and a new pending one.
CpuStamp TakeCpuStamp()
{
  s_cpu_pending.copy = Clock::now();
  auto& core_timing = Core::System::GetInstance().GetCoreTiming();
  s_cpu_pending.due = core_timing.GetTargetHostTime(core_timing.GetTicks());
  const CpuStamp stamp = std::exchange(s_cpu_pending, {});
  // A copy without a throttle in between keeps the previous one's.
  s_cpu_pending.throttle_target = stamp.throttle_target;
  s_cpu_pending.throttle_woke = stamp.throttle_woke;
  s_cpu_pending.throttle_start = stamp.throttle_start;
  s_cpu_pending.loop_top = stamp.loop_top;
  return stamp;
}

// A frame-end token's decision (`present`), with the hold's due time: the loop top's, which the
// frame that drew the picture was paced to (the token comes at the next loop top, before its own
// pacing).
CopyDecision TokenDecision(bool present, bool subframe_correction)
{
  CopyDecision decision{present, false, {}};
  decision.shows = present;
  decision.subframe_correction = present && subframe_correction;
  if (!present || subframe_correction)
    return decision;
  auto& core_timing = Core::System::GetInstance().GetCoreTiming();
  const DT slack = core_timing.TakeThrottleSleep();
  if (core_timing.PresentPacingActive())
  {
    decision.paced = true;
    decision.due = core_timing.LoopTopDue().value_or(Clock::now());
    decision.slack = slack;
  }
  return decision;
}

// A shown frame-end token's trace stamp: the picture is its own pass's.
void StampFrameEndToken(bool to_gpu_queue)
{
  if (!PresentTraceEnabled())
    return;
  CpuStamp stamp = TakeCpuStamp();
  stamp.picture_frame = stamp.pass_frame;
  std::lock_guard lk(s_trace_mutex);
  if (to_gpu_queue)
  {
    s_cpu_stamps.push_back(stamp);
  }
  else
  {
    s_gpu_stamp = stamp;
    s_gpu_have_stamp = true;
  }
}
}  // namespace

void FrameEndTrace(char kind, int arg)
{
  static std::FILE* const file = [] {
    const char* env = std::getenv("PPR_FRAME_END_TRACE");
    std::string path = env ? env : "";
    if (const size_t at = path.find("{pid}"); at != std::string::npos)
#ifdef _WIN32
      path.replace(at, 5, std::to_string(_getpid()));
#else
      path.replace(at, 5, std::to_string(getpid()));
#endif
    return path.empty() ? nullptr : std::fopen(path.c_str(), "w");
  }();
  if (!file)
    return;
  static std::mutex mutex;
  const long long us = std::chrono::duration_cast<std::chrono::microseconds>(
                           std::chrono::steady_clock::now().time_since_epoch())
                           .count();
  std::lock_guard lk(mutex);
  std::fprintf(file, "%c %lld %d\n", kind, us, arg);
  static unsigned lines = 0;
  if (++lines % 256 == 0)
    std::fflush(file);
}

bool IsFrameEndToken(u16 token)
{
  return token == END_OF_RENDER_TOKEN;
}

bool FrameEndShows()
{
  auto& system = Core::System::GetInstance();
  return system.GetCoreTiming().LoopTopPacing(Clock::now()) && g_ActiveConfig.bImmediateXFB &&
         g_backend_info.bSupportsCopyToVram && !g_ActiveConfig.bDisableCopyToVRAM &&
         !PresentResimulated() && !Machine::PacedAtBoundary() &&
         s_overlay_copies_left.load(std::memory_order_relaxed) == 0;
}

void OnGuestDraw()
{
  if (!s_after_frame_end_token)
    return;
  s_after_frame_end_token = false;
  if (s_overlay_copies_left.exchange(FRAME_END_OVERLAY_COPIES, std::memory_order_relaxed) == 0 &&
      s_overlay_logs < 5)
  {
    ++s_overlay_logs;
    NOTICE_LOG_FMT(CORE, "Frame-end present: the game draws after its end-of-render token (an "
                          "overlay, as Project Punch's menu): frames are shown at the XFB copy "
                          "until {} copies come without such a draw",
                   FRAME_END_OVERLAY_COPIES);
  }
}

void OnXFBCopyRun()
{
  s_after_frame_end_token = false;
  u32 left = s_overlay_copies_left.load(std::memory_order_relaxed);
  if (left != 0)
    s_overlay_copies_left.store(left - 1, std::memory_order_relaxed);
}

void OnFrameEndTokenPreprocess()
{
  bool present = false;
  bool subframe = false;
  if (std::exchange(s_frame_end.awaits, false))
  {
    present = s_frame_end.token_shows;
    subframe = std::exchange(s_frame_end.subframe_correction, false);
  }
  if (present)
    StampFrameEndToken(true);
  const CopyDecision decision = TokenDecision(present, subframe);
  std::lock_guard lk(s_copy_decisions_mutex);
  s_token_decisions.push_back(decision);
}

bool OnFrameEndToken(bool preprocessed)
{
  s_after_frame_end_token = true;
  bool present = false;
  if (!preprocessed)
  {
    bool subframe = false;
    if (std::exchange(s_frame_end.awaits, false))
    {
      present = s_frame_end.token_shows;
      subframe = std::exchange(s_frame_end.subframe_correction, false);
    }
    if (!present)
      return false;
    // Single core: the present follows on this thread. (Free-running dual core: approximate.)
    if (!Core::System::GetInstance().IsDualCoreMode())
      StampFrameEndToken(false);
    const CopyDecision decision = TokenDecision(true, subframe);
    s_gpu_copy = decision;
    s_gpu_copy_pending = true;
    s_gpu_present_is_subframe = decision.subframe_correction;
    s_frame_end_presents.fetch_add(1, std::memory_order_relaxed);
    return true;
  }
  {
    std::lock_guard lk(s_copy_decisions_mutex);
    if (s_token_decisions.empty())
      return false;
    const CopyDecision decision = s_token_decisions.front();
    s_token_decisions.pop_front();
    present = decision.present;
    if (present)
    {
      s_gpu_copy = decision;
      s_gpu_copy_pending = true;
      s_gpu_present_is_subframe = decision.subframe_correction;
    }
  }
  if (present && PresentTraceEnabled())
  {
    std::lock_guard lk(s_trace_mutex);
    if (!s_cpu_stamps.empty())
    {
      s_gpu_stamp = s_cpu_stamps.front();
      s_cpu_stamps.pop_front();
      s_gpu_have_stamp = true;
    }
  }
  if (present)
    s_frame_end_presents.fetch_add(1, std::memory_order_relaxed);
  return present;
}

void OnEFBCopyPreprocess(bool to_xfb)
{
  const bool shown_pass = !to_xfb || DecideXFBCopy();
  const bool present = !to_xfb || FrameEndCopy(shown_pass);
  if (to_xfb && present)
    Core::System::GetInstance().GetCoreTiming().OnPresentedXFBCopy();
  if (to_xfb && present && PresentTraceEnabled())
  {
    const CpuStamp stamp = TakeCpuStamp();
    std::lock_guard lk(s_trace_mutex);
    s_cpu_stamps.push_back(stamp);
  }
  CopyDecision decision{present, false, {}};
  decision.shows = to_xfb && present;
  decision.redraw = to_xfb && !shown_pass && Gprb::Session::RedrawUnshownFrameDue();
  if (to_xfb && present)
  {
    auto& core_timing = Core::System::GetInstance().GetCoreTiming();
    const DT slack = core_timing.TakeThrottleSleep();
    if (core_timing.PresentPacingActive())
    {
      decision.paced = true;
      decision.due = core_timing.GetTargetHostTime(core_timing.GetTicks());
      decision.slack = slack;
    }
  }
  std::lock_guard lk(s_copy_decisions_mutex);
  s_copy_decisions.push_back(decision);
}

void ClearPendingCopyDecisions()
{
  {
    std::lock_guard lk(s_copy_decisions_mutex);
    s_copy_decisions.clear();
    s_token_decisions.clear();
  }
  {
    std::lock_guard lk(s_trace_mutex);
    s_cpu_stamps.clear();
  }
}

void SetGpuPresentHoldUntil(TimePoint until)
{
  const s64 ns =
      std::chrono::duration_cast<std::chrono::nanoseconds>(until.time_since_epoch()).count();
  s_gpu_present_hold_until_ns.store(ns, std::memory_order_release);
}

bool IsGpuInPresentHold()
{
  const s64 ns = s_gpu_present_hold_until_ns.load(std::memory_order_acquire);
  return Clock::now().time_since_epoch() < std::chrono::nanoseconds(ns);
}

bool OnEFBCopy(bool to_xfb, bool preprocessed, bool* redraw)
{
  if (redraw)
    *redraw = false;
  if (!preprocessed)
  {
    const bool shown_pass = !to_xfb || DecideXFBCopy();
    const bool present = !to_xfb || FrameEndCopy(shown_pass);
    if (redraw)
      *redraw = to_xfb && !shown_pass && Gprb::Session::RedrawUnshownFrameDue();
    // Single core: the copy runs on the CPU thread.
    if (to_xfb && present && !Core::System::GetInstance().IsDualCoreMode())
    {
      Core::System::GetInstance().GetCoreTiming().OnPresentedXFBCopy();
      if (PresentTraceEnabled())
      {
        // The present that shows it follows on this thread.
        const CpuStamp stamp = TakeCpuStamp();
        std::lock_guard lk(s_trace_mutex);
        s_gpu_stamp = stamp;
        s_gpu_have_stamp = true;
      }
    }
    return present;
  }

  bool present = true;
  {
    std::lock_guard lk(s_copy_decisions_mutex);
    if (s_copy_decisions.empty())
    {
      s_copy_decision_misses.fetch_add(1, std::memory_order_relaxed);
      return true;
    }
    const CopyDecision decision = s_copy_decisions.front();
    s_copy_decisions.pop_front();
    present = decision.present;
    if (redraw)
      *redraw = decision.redraw;
    if (to_xfb && present)
    {
      s_gpu_copy = decision;
      s_gpu_copy_pending = true;
    }
  }
  if (to_xfb && present && PresentTraceEnabled())
  {
    std::lock_guard lk(s_trace_mutex);
    if (!s_cpu_stamps.empty())
    {
      s_gpu_stamp = s_cpu_stamps.front();
      s_cpu_stamps.pop_front();
      s_gpu_have_stamp = true;
    }
  }
  return present;
}

void OnDisplayedFrameStart(bool after_resimulation)
{
  // What was sent to the presenter since the previous displayed frame started: that frame's own
  // output plus any of the resimulated frames in between.
  const u64 outputs = s_outputs_since_displayed_frame.exchange(0, std::memory_order_relaxed);
  if (s_seen_displayed_frame)
  {
    const size_t bucket = std::min<u64>(outputs, HISTOGRAM_SIZE - 1);
    s_outputs_per_frame[bucket].fetch_add(1, std::memory_order_relaxed);
    if (after_resimulation)
      s_outputs_per_frame_after_resim[bucket].fetch_add(1, std::memory_order_relaxed);
  }
  s_seen_displayed_frame = true;
  if (PresentTraceEnabled())
    s_cpu_pending.loop_top = Clock::now();
  s_displayed_frames.fetch_add(1, std::memory_order_relaxed);
  if (after_resimulation)
    s_displayed_frames_after_resim.fetch_add(1, std::memory_order_relaxed);
}

void TagDisplayedFrame(s64 pass_frame, s64 picture_frame, s64 picture_confirmed,
                       bool after_resimulation)
{
  if (!PresentTraceEnabled())
    return;
  s_cpu_pending.pass_frame = pass_frame;
  s_cpu_pending.picture_frame = picture_frame;
  s_cpu_pending.picture_confirmed = picture_confirmed;
  s_cpu_pending.after_resim = after_resimulation;
}

void SetDisplayRefreshHz(double hz)
{
  if (hz > 1.0 && hz < 10000.0)
    s_display_refresh_mhz.store(static_cast<u32>(std::lround(hz * 1000.0)),
                                std::memory_order_relaxed);
}

bool SubframeCorrectionAllowedFor(double display_hz, bool vsync_active, int env_override,
                                  bool backpressure_active)
{
  if (env_override == 0 || backpressure_active)
    return false;
  if (env_override == 1)
    return true;
  if (display_hz > 0.0)
    return display_hz >= SUBFRAME_MIN_REFRESH_HZ;
  return !vsync_active;
}

std::optional<std::chrono::seconds> SubframeBrake::OnLate(TimePoint now)
{
  if (Paused(now) || (m_strikes > 0 && now - m_last_strike < GAP))
    return std::nullopt;
  if (m_strikes == 0 || now - m_first_strike > WINDOW)
  {
    m_strikes = 0;
    m_first_strike = now;
  }
  m_last_strike = now;
  if (++m_strikes < STRIKES)
    return std::nullopt;
  m_strikes = 0;
  const bool again = m_paused_until && now - *m_paused_until < PAUSE_FORGET;
  m_pause = again ? std::min<std::chrono::seconds>(m_pause * 2, PAUSE_MAX) : PAUSE_FIRST;
  m_paused_until = now + m_pause;
  return m_pause;
}

namespace
{
// The render window's display, or the harness's emulated one (PPR_TEST_PRESENT_HZ: with V-Sync).
double SubframeDisplayHz()
{
  if (const double test_hz = TestPresentHz(); test_hz > 0.0)
    return test_hz;
  return static_cast<double>(s_display_refresh_mhz.load(std::memory_order_relaxed)) / 1000.0;
}

bool SubframeVSync()
{
  return TestPresentHz() > 0.0 || g_ActiveConfig.bVSyncActive;
}
}  // namespace

bool SubframeCorrectionAllowed()
{
  if (!FrameEndShows() || Gprb::Clip::WantsFrames())
    return false;
  if (IsGpuInPresentHold())
    return false;
  bool paused = false;
  {
    std::lock_guard lk(s_subframe_brake_mutex);
    paused = s_subframe_brake.Paused(Clock::now());
  }
  return SubframeCorrectionAllowedFor(SubframeDisplayHz(), SubframeVSync(),
                                      SubframeVisualEnvOverride(), paused);
}

void StartSubframeCorrections()
{
  {
    std::lock_guard lk(s_subframe_brake_mutex);
    s_subframe_brake.Reset();
  }
  const double hz = SubframeDisplayHz();
  const bool vsync = SubframeVSync();
  const int env = SubframeVisualEnvOverride();
  INFO_LOG_FMT(CORE, "Subframe visual corrections: {} (display {}, V-Sync {}{})",
               SubframeCorrectionAllowedFor(hz, vsync, env, false) ? "on" : "off",
               hz > 0.0 ? fmt::format("{:.0f} Hz", hz) : std::string("rate unknown"),
               vsync ? "on" : "off", env >= 0 ? ", set by PPR_SUBFRAME_VISUAL" : "");
}

void SetSubframeCorrectionPass(bool on)
{
  s_subframe_correction_pass.store(on, std::memory_order_relaxed);
}

void TagSubframeCorrection(s64 pass_frame, s64 confirmed)
{
  if (!PresentTraceEnabled())
    return;
  s_cpu_pending.pass_frame = pass_frame;
  s_cpu_pending.picture_frame = pass_frame;
  s_cpu_pending.picture_confirmed = confirmed;
  s_cpu_pending.after_resim = true;
}

bool IsCurrentPresentSubframeCorrection()
{
  return s_gpu_present_is_subframe;
}

namespace
{
constexpr double REFRESH_MS = 1000.0 / 59.94;
constexpr int PHASES = 4;
std::mutex s_cadence_mutex;
Cadence s_cadence;
bool s_have_last_present = false;
std::chrono::steady_clock::time_point s_cadence_origin, s_last_present;
std::array<s64, PHASES> s_last_bucket{};
u64 s_cadence_hitches = 0;  // summed over the phases

void RecordPresentCadence()
{
  const auto now = std::chrono::steady_clock::now();
  std::lock_guard lk(s_cadence_mutex);
  if (!s_have_last_present)
  {
    s_have_last_present = true;
    s_cadence_origin = now;
  }
  const double t = std::chrono::duration<double, std::milli>(now - s_cadence_origin).count();
  const bool first = s_last_present == std::chrono::steady_clock::time_point{};
  const double ms =
      first ? 0.0 : std::chrono::duration<double, std::milli>(now - s_last_present).count();
  // The first present, or one after a gap of over 0.5 s (menus, a load): no interval to judge.
  const bool judged = !first && ms < 500;
  for (int p = 0; p < PHASES; ++p)
  {
    const s64 bucket = static_cast<s64>(t / REFRESH_MS + static_cast<double>(p) / PHASES);
    if (judged && bucket - s_last_bucket[p] != 1)
      ++s_cadence_hitches;
    s_last_bucket[p] = bucket;
  }
  if (s_last_hold_ms > 0)
  {
    ++s_cadence.holds;
    s_cadence.hold_ms_sum += s_last_hold_ms;
    s_cadence.hold_ms_max = std::max(s_cadence.hold_ms_max, s_last_hold_ms);
    s_last_hold_ms = 0;
  }
  if (judged)
  {
    s_cadence.interval_ms_sum += ms;
    s_cadence.interval_ms_sq += ms * ms;
    s_cadence.interval_ms_max = std::max(s_cadence.interval_ms_max, ms);
    ++s_cadence.presents;
  }
  s_last_present = now;
}


std::FILE* PresentTraceFile()
{
  static std::FILE* const file = [] {
    // "{pid}" in the path becomes the process ID (two instances on one machine).
    const char* env = std::getenv("PPR_PRESENT_LOG");
    std::string path = env ? env : "";
    if (const size_t at = path.find("{pid}"); at != std::string::npos)
      #ifdef _WIN32
      path.replace(at, 5, std::to_string(_getpid()));
#else
      path.replace(at, 5, std::to_string(getpid()));
#endif
    std::FILE* f = !path.empty() ? std::fopen(path.c_str(), "w") : nullptr;
    if (f)
    {
      std::fprintf(f, "index copy_ms due_ms throttle_target_ms throttle_woke_ms throttles loop_top_ms gpu_wait_ms bursts burst_behind_ms swap_ms ready_ms "
                      "intended_ms target_ms done_ms interval_ms throttle_start_ms token_ms tokens\n");
    }
    return f;
  }();
  return file;
}

double Ms(TimePoint a, TimePoint b)
{
  return std::chrono::duration<double, std::milli>(a - b).count();
}

void TracePresent()
{
  std::FILE* f = PresentTraceFile();
  if (!s_gpu_have_stamp)
    return;
  const TimePoint done = Clock::now();
  const CpuStamp& c = s_gpu_stamp;
  if (c.pass_frame >= 0 && InputTrace::Enabled())
  {
    InputTrace::Write(fmt::format("P {} {} {} {} {} {}", c.pass_frame, c.picture_frame,
                                  c.picture_confirmed, c.after_resim ? 1 : 0,
                                  InputTrace::Us(c.copy), InputTrace::Us(done)));
  }
  if (!f)
  {
    s_gpu_have_stamp = false;
    s_have_target = false;
    return;
  }
  if (!s_have_origin)
  {
    s_have_origin = true;
    s_trace_origin = c.copy;
  }
  const double interval = s_trace_index ? Ms(done, s_last_done) : 0.0;
  std::fprintf(f,
               "%llu %.3f %.3f %.3f %.3f %d %.3f %.3f %d %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f "
               "%.3f %d\n",
               static_cast<unsigned long long>(s_trace_index), Ms(c.copy, s_trace_origin),
               Ms(c.due, c.copy), Ms(c.throttle_target, c.copy), Ms(c.throttle_woke, c.copy),
               c.throttles, Ms(c.loop_top, c.copy), c.gpu_wait_ms, c.bursts, c.burst_behind_ms, Ms(s_swap_start, c.copy),
               s_have_target ? Ms(s_before_sleep, c.copy) : -1.0,
               s_have_target ? Ms(s_intended, c.copy) : -1.0,
               s_have_target ? Ms(s_target, c.copy) : -1.0, Ms(done, c.copy), interval,
               Ms(c.throttle_start, c.copy), c.tokens ? Ms(c.token, c.copy) : 0.0, c.tokens);
  if (++s_trace_index % 600 == 0)
    std::fflush(f);
  s_last_done = done;
  s_gpu_have_stamp = false;
  s_have_target = false;
}
}  // namespace

namespace
{
// PresentHoldUntil: the offset is the 95th percentile of the last HOLD_WINDOW frames' arrivals
// but the stalls (HoldOffsetMs, PresentStats.h), and a hold never exceeds HOLD_MAX or the CPU's
// slack, the throttle's sleep before the copy. In deterministic dual core the CPU thread waits for
// the GPU thread's work, so a hold longer than the CPU would sleep anyway stalls the emulation. A PC
// behind its schedule never sleeps there: holding each of its frames ~7.6 ms kept one at ~58 FPS and
// 3-4 frames behind the peer for a whole game, and 59.9 FPS in sync without the hold (prod,
// 2026-10-11). Such a frame is not held.
constexpr double HOLD_QUANTILE = 0.95;
constexpr size_t HOLD_MIN_SAMPLES = 20;
constexpr auto HOLD_MAX = std::chrono::milliseconds{HOLD_MAX_MS};
std::array<double, HOLD_WINDOW> s_hold_arrivals{};  // ms after the due time, a ring
size_t s_hold_count = 0;

// PPR_PRESENT_HOLD_STALL_MS=<ms> (A/B runs): how far after the median a stall starts instead of
// HOLD_STALL_MS; 0 counts every arrival, as the hold did before bug report #314.
double HoldStallMs()
{
  static const double value = [] {
    const char* env = std::getenv("PPR_PRESENT_HOLD_STALL_MS");
    return env && *env ? std::atof(env) : HOLD_STALL_MS;
  }();
  return value;
}
}  // namespace

std::optional<double> HoldOffsetMs(const double* arrivals_ms, size_t n, double stall_ms)
{
  n = std::min(n, HOLD_WINDOW);
  if (n < HOLD_MIN_SAMPLES)
    return std::nullopt;
  std::array<double, HOLD_WINDOW> kept;
  std::copy(arrivals_ms, arrivals_ms + n, kept.begin());
  size_t m = n;
  if (stall_ms > 0)
  {
    std::nth_element(kept.begin(), kept.begin() + n / 2, kept.begin() + n);
    const double line = kept[n / 2] + stall_ms;
    m = 0;
    for (size_t i = 0; i < n; ++i)
    {
      if (arrivals_ms[i] < line)
        kept[m++] = arrivals_ms[i];
    }
  }
  if (m < HOLD_MIN_SAMPLES)
    return std::nullopt;
  const auto nth = kept.begin() + static_cast<ptrdiff_t>(HOLD_QUANTILE * (m - 1));
  std::nth_element(kept.begin(), nth, kept.begin() + m);
  return *nth;
}

TimePoint PresentHoldUntil(TimePoint now)
{
  if (!std::exchange(s_gpu_copy_pending, false))
  {
    s_hold_count = 0;
    return now;
  }
  if (s_gpu_copy.subframe_correction)
    return now;
  if (!s_gpu_copy.paced || Machine::PacedAtBoundary())
  {
    s_hold_count = 0;
    return now;
  }
  const double arrival_ms = std::chrono::duration<double, std::milli>(now - s_gpu_copy.due).count();
  TimePoint until = now;
  const size_t n = std::min(s_hold_count, HOLD_WINDOW);
  if (const auto offset_ms = HoldOffsetMs(s_hold_arrivals.data(), n, HoldStallMs()))
  {
    const TimePoint target =
        s_gpu_copy.due + std::chrono::duration_cast<Clock::duration>(
                             std::chrono::duration<double, std::milli>(*offset_ms));
    until = std::clamp(target, now, now + std::min<DT>(HOLD_MAX, s_gpu_copy.slack));
  }
  s_hold_arrivals[s_hold_count++ % HOLD_WINDOW] = arrival_ms;
  s_last_hold_ms = std::chrono::duration<double, std::milli>(until - now).count();
  return until;
}

namespace
{
// SkipBackloggedPresent: the video thread's backlog behind the game in the current run of skipped
// pictures, the pauses in it, and how many runs were logged.
u32 s_backlog_skips = 0;
u32 s_backlog_pauses = 0;
double s_backlog_max_ms = 0;
int s_backlog_logs = 0;
constexpr int BACKLOG_LOGS_MAX = 50;
// Skips pay off only when the swap is what holds the video thread up (a held swap, bug report
// #469): skipped, the next picture is reached at once. A GPU that takes longer than a field to
// draw a picture (heavy effects at a high internal resolution and MSAA: hits, KOs) holds it up
// in the game's draws, which a skip does not save, so it stayed behind however many it skipped,
// and 0.2.32 skipped every picture of such a stretch: the screen stood still for up to half a
// second while the game ran on (bug report #482). So after a skip, the time the video thread
// takes to reach the next picture is checked: SKIP_PAUSE_DRAW_MS or more, and skips pause for
// SKIP_PAUSE (every picture shown, late, as before #469), then the next backlog tries again.
constexpr double SKIP_PAUSE_DRAW_MS = HOLD_STALL_MS / 2;
constexpr auto SKIP_PAUSE = std::chrono::seconds(2);
// When the previous Present() skipped its picture (none: it did not), and until when skips pause.
std::optional<TimePoint> s_skipped_at;
TimePoint s_skip_paused_until{};

// PPR_PRESENT_BACKLOG_SKIP_MS=<ms> (A/B runs): the backlog from which pictures are skipped
// instead of BACKLOG_SKIP_MS; 0 skips none, as before bug report #469.
double BacklogSkipMs()
{
  static const double value = [] {
    const char* env = std::getenv("PPR_PRESENT_BACKLOG_SKIP_MS");
    return env && *env ? std::atof(env) : BACKLOG_SKIP_MS;
  }();
  return value;
}

// PPR_PRESENT_SKIP_PAUSE=0 (A/B runs): skips never pause, as in 0.2.32 (bug report #482).
bool SkipPauseOn()
{
  static const bool on = [] {
    const char* env = std::getenv("PPR_PRESENT_SKIP_PAUSE");
    return !(env && std::string_view(env) == "0");
  }();
  return on;
}

void EndBacklogRun()
{
  s_skipped_at.reset();
  if (s_backlog_skips == 0)
    return;
  if (s_backlog_logs < BACKLOG_LOGS_MAX)
  {
    ++s_backlog_logs;
    if (s_backlog_pauses == 0)
    {
      NOTICE_LOG_FMT(CORE,
                     "Present: the video thread was up to {:.0f} ms behind the game; skipped {} "
                     "pictures to catch up",
                     s_backlog_max_ms, s_backlog_skips);
    }
    else
    {
      NOTICE_LOG_FMT(CORE,
                     "Present: the video thread was up to {:.0f} ms behind the game; skipped {} "
                     "pictures, then showed the rest late: a skip did not bring the next picture "
                     "sooner (the GPU is slow to draw them)",
                     s_backlog_max_ms, s_backlog_skips);
    }
  }
  s_backlog_skips = 0;
  s_backlog_pauses = 0;
  s_backlog_max_ms = 0;
}
}  // namespace

bool SkipBackloggedPresent()
{
  if (s_gpu_copy_pending && s_gpu_copy.subframe_correction)
  {
    const double behind_ms =
        std::chrono::duration<double, std::milli>(Clock::now() - s_gpu_copy.made).count();
    bool newer_queued = false;
    {
      std::lock_guard lk(s_copy_decisions_mutex);
      const auto shows = [](const CopyDecision& d) { return d.shows; };
      newer_queued = std::ranges::any_of(s_copy_decisions, shows) ||
                     std::ranges::any_of(s_token_decisions, shows);
    }
    if (newer_queued || behind_ms >= SUBFRAME_BACKLOG_SKIP_MS)
    {
      s_gpu_copy_pending = false;
      s_present_skipped = true;
      s_gpu_present_is_subframe = false;
      s_subframe_skipped.fetch_add(1, std::memory_order_relaxed);
      // Dropped, it is no reason to pause: any PC reaches one late now and then, and the frame is
      // then corrected with the next one, as without corrections. The next picture tells.
      s_subframe_last_at = Clock::now();
      return true;
    }
    return false;
  }
  const double skip_ms = BacklogSkipMs();
  if (skip_ms <= 0 || !s_gpu_copy_pending || !s_gpu_copy.paced || Machine::PacedAtBoundary())
  {
    EndBacklogRun();
    return false;
  }
  const TimePoint now = Clock::now();
  const double behind_ms =
      std::chrono::duration<double, std::milli>(now - s_gpu_copy.made).count();
  if (behind_ms < skip_ms)
  {
    EndBacklogRun();
    return false;
  }
  {
    // Only with a newer picture on its way: the newest one is always shown.
    std::lock_guard lk(s_copy_decisions_mutex);
    const auto shows = [](const CopyDecision& d) { return d.shows; };
    if (std::ranges::none_of(s_copy_decisions, shows) &&
        std::ranges::none_of(s_token_decisions, shows))
    {
      EndBacklogRun();
      return false;
    }
  }
  s_backlog_max_ms = std::max(s_backlog_max_ms, behind_ms);
  if (s_skipped_at)
  {
    // The previous picture was skipped: did that bring this one sooner?
    const double draw_ms = std::chrono::duration<double, std::milli>(now - *s_skipped_at).count();
    s_skipped_at.reset();
    if (draw_ms >= SKIP_PAUSE_DRAW_MS && SkipPauseOn())
    {
      s_skip_paused_until = now + SKIP_PAUSE;
      ++s_backlog_pauses;
    }
  }
  if (now < s_skip_paused_until)
    return false;
  s_skipped_at = now;
  s_gpu_copy_pending = false;
  s_present_skipped = true;
  ++s_backlog_skips;
  s_backlog_skipped.fetch_add(1, std::memory_order_relaxed);
  if (now - s_subframe_last_at < SUBFRAME_BLAME)
    OnLateSubframeCorrection("the picture after one was late", behind_ms);
  return true;
}

void TestGpuDraw()
{
  struct Config
  {
    bool on = false;
    double ms = 0, on_s = 0, off_s = 0;
    TimePoint epoch{};
  };
  static Config config = [] {
    Config c;
    const char* env = std::getenv("PPR_TEST_GPU_DRAW");
    if (env && std::sscanf(env, "%lf,%lf,%lf", &c.ms, &c.on_s, &c.off_s) >= 1 && c.ms > 0)
    {
      c.on = true;
      c.epoch = Clock::now();
    }
    return c;
  }();
  if (!config.on)
    return;
  if (config.on_s > 0)
  {
    const double t = std::chrono::duration<double>(Clock::now() - config.epoch).count();
    if (std::fmod(t, config.on_s + config.off_s) >= config.on_s)
      return;
  }
  Core::System::GetInstance().GetCoreTiming().SleepUntil(
      Clock::now() + std::chrono::duration_cast<Clock::duration>(
                         std::chrono::duration<double, std::milli>(config.ms)));
}

void TestGpuStall()
{
  struct Config
  {
    bool on = false;
    double chance = 0, min_ms = 0, max_ms = 0, every_ms = 0;
    std::mt19937 rng;
  };
  static Config config = [] {
    Config c;
    const char* env = std::getenv("PPR_TEST_GPU_STALL");
    double rate = 0;
    unsigned seed = 1;
    if (env && std::sscanf(env, "%lf,%lf,%lf,%lf,%u", &rate, &c.min_ms, &c.max_ms, &c.every_ms,
                           &seed) >= 3)
    {
      c.on = true;
      c.chance = rate / 60.0;
      c.max_ms = std::max(c.min_ms, c.max_ms);
      c.rng.seed(seed);
    }
    return c;
  }();
  if (!config.on)
    return;
  double ms = config.every_ms;
  if (std::uniform_real_distribution<double>(0, 1)(config.rng) < config.chance)
    ms += std::uniform_real_distribution<double>(config.min_ms, config.max_ms)(config.rng);
  if (ms > 0)
  {
    Core::System::GetInstance().GetCoreTiming().SleepUntil(
        Clock::now() + std::chrono::duration_cast<Clock::duration>(
                           std::chrono::duration<double, std::milli>(ms)));
  }
}

void TestPresentVblank()
{
  struct Config
  {
    bool on = false;
    Clock::duration period{};
    int queue = 2;
    TimePoint epoch{}, last_scanout{};
  };
  static Config config = [] {
    Config c;
    const char* env = std::getenv("PPR_TEST_PRESENT_HZ");
    double hz = 0;
    int queue = 2;
    if (env && std::sscanf(env, "%lf,%d", &hz, &queue) >= 1 && hz > 0)
    {
      c.on = true;
      c.period =
          std::chrono::duration_cast<Clock::duration>(std::chrono::duration<double>(1.0 / hz));
      c.queue = std::max(queue, 1);
      c.epoch = Clock::now();
    }
    return c;
  }();
  if (!config.on)
    return;
  const TimePoint now = Clock::now();
  // This picture is scanned out at the first refresh after now that is free.
  const auto refreshes = (now - config.epoch) / config.period + 1;
  const TimePoint next_refresh = config.epoch + refreshes * config.period;
  config.last_scanout = std::max(next_refresh, config.last_scanout + config.period);
  // The swap returns once the queue has room: the picture `queue` before this one is out.
  const TimePoint room = config.last_scanout - config.queue * config.period;
  if (room > now)
    Core::System::GetInstance().GetCoreTiming().SleepUntil(room);
}

bool PresentTraceEnabled()
{
  // The input trace's P lines come from the same stamps.
  return PresentTraceFile() != nullptr || InputTrace::Enabled();
}

void TraceCpuWaitForGpu(double ms)
{
  s_cpu_pending.gpu_wait_ms += ms;
}

void TraceRollbackBurstEnd(double behind_ms)
{
  ++s_cpu_pending.bursts;
  s_cpu_pending.burst_behind_ms = std::max(s_cpu_pending.burst_behind_ms, behind_ms);
}

void TraceThrottle(TimePoint start, TimePoint target, TimePoint woke)
{
  s_cpu_pending.throttle_start = start;
  s_cpu_pending.throttle_target = target;
  s_cpu_pending.throttle_woke = woke;
  ++s_cpu_pending.throttles;
}

void TraceToken(u16 token)
{
  if (token != END_OF_RENDER_TOKEN || !PresentTraceEnabled())
    return;
  s_cpu_pending.token = Clock::now();
  ++s_cpu_pending.tokens;
}

void TraceSwapStart()
{
  if (PresentTraceEnabled())
    s_swap_start = Clock::now();
}

void TracePresentTarget(TimePoint intended, TimePoint target)
{
  if (!PresentTraceEnabled())
    return;
  s_intended = intended;
  s_target = target;
  s_before_sleep = Clock::now();
  s_have_target = true;
}

void OnPresent(bool duplicate)
{
  const bool subframe = std::exchange(s_gpu_present_is_subframe, false);
  if (std::exchange(s_present_skipped, false))
    return;  // not shown: counted in backlog_skipped / subframe_skipped
  if (subframe)
  {
    s_subframe_last_at = Clock::now();
    const double gpu_ms =
        std::chrono::duration<double, std::milli>(s_subframe_last_at - s_gpu_copy.made).count();
    if (gpu_ms >= SUBFRAME_GPU_STALL_MS)
      OnLateSubframeCorrection("one was slow to draw and show", gpu_ms);
    s_subframe_presents.fetch_add(1, std::memory_order_relaxed);
    if (PresentTraceEnabled())
      TracePresent();
    return;
  }
  s_presents.fetch_add(1, std::memory_order_relaxed);
  if (duplicate)
    s_duplicate_presents.fetch_add(1, std::memory_order_relaxed);
  else
    RecordPresentCadence();
  if (!duplicate && PresentTraceEnabled())
    TracePresent();
}

Cadence TakeCadence()
{
  std::lock_guard lk(s_cadence_mutex);
  Cadence c = s_cadence;
  c.hitches = static_cast<double>(s_cadence_hitches) / PHASES;
  s_cadence = {};
  s_cadence_hitches = 0;
  return c;
}

Stats Get()
{
  Stats stats;
  stats.present_resimulated = PresentResimulated();
  stats.xfb_fields = s_xfb_fields.load(std::memory_order_relaxed);
  stats.xfb_fields_skipped = s_xfb_fields_skipped.load(std::memory_order_relaxed);
  stats.xfb_copies = s_xfb_copies.load(std::memory_order_relaxed);
  stats.xfb_copies_skipped = s_xfb_copies_skipped.load(std::memory_order_relaxed);
  stats.copy_decision_misses = s_copy_decision_misses.load(std::memory_order_relaxed);
  stats.backlog_skipped = s_backlog_skipped.load(std::memory_order_relaxed);
  stats.presents = s_presents.load(std::memory_order_relaxed);
  stats.duplicate_presents = s_duplicate_presents.load(std::memory_order_relaxed);
  stats.frame_end_presents = s_frame_end_presents.load(std::memory_order_relaxed);
  stats.frame_end_fallbacks = s_frame_end_fallbacks.load(std::memory_order_relaxed);
  stats.subframe_presents = s_subframe_presents.load(std::memory_order_relaxed);
  stats.subframe_skipped = s_subframe_skipped.load(std::memory_order_relaxed);
  stats.subframe_backoffs = s_subframe_backoffs.load(std::memory_order_relaxed);
  stats.displayed_frames = s_displayed_frames.load(std::memory_order_relaxed);
  stats.displayed_frames_after_resim =
      s_displayed_frames_after_resim.load(std::memory_order_relaxed);
  for (int i = 0; i < HISTOGRAM_SIZE; ++i)
  {
    stats.outputs_per_frame[i] = s_outputs_per_frame[i].load(std::memory_order_relaxed);
    stats.outputs_per_frame_after_resim[i] =
        s_outputs_per_frame_after_resim[i].load(std::memory_order_relaxed);
  }
  return stats;
}

namespace
{
std::atomic<u64> s_gpu_efb_copies{0};
std::atomic<u64> s_gpu_efb_copies_deferred{0};
std::atomic<u64> s_gpu_efb_copy_flushes{0};
std::atomic<u64> s_gpu_xfb_copies{0};
std::atomic<u64> s_gpu_fills{0};
std::atomic<u64> s_gpu_ram_bytes{0};
std::atomic<u64> s_gpu_readback_us_total{0};
std::atomic<u64> s_gpu_readback_us_max{0};
std::mutex s_gpu_log_mutex;

std::FILE* GpuRamWriteLog()
{
  static std::FILE* const file = [] {
    const char* path = std::getenv("PPR_LOG_GPU_RAM_WRITES");
    return path && *path ? std::fopen(path, "a") : nullptr;
  }();
  return file;
}
}  // namespace

namespace
{
std::atomic<bool> s_copies_leave_guest_ram{false};
std::atomic<bool> s_session_efb_copies_to_ram{false};
std::atomic<bool> s_resim_render_skip{false};
}  // namespace

void SetResimRenderSkip(bool on)
{
  if (on && (g_ActiveConfig.bEFBAccessEnable || g_ActiveConfig.bBBoxEnable ||
             g_ActiveConfig.bPerfQueriesEnable || SessionEFBCopiesToRAM()))
  {
    on = false;
  }
  if (s_resim_render_skip.load(std::memory_order_relaxed) == on)
    return;
  auto& system = Core::System::GetInstance();
  if (system.IsDualCoreMode() && Core::IsCPUThread())
    system.GetFifo().SyncGPU(Fifo::SyncGPUReason::Other);
  s_resim_render_skip.store(on, std::memory_order_relaxed);
}

bool ResimRenderSkip()
{
  return s_resim_render_skip.load(std::memory_order_relaxed);
}

void SetCopiesLeaveGuestRAM(bool on)
{
  s_copies_leave_guest_ram.store(on, std::memory_order_relaxed);
  if (!on)
    SetSessionEFBCopiesToRAM(false);
}

void SetSessionEFBCopiesToRAM(bool on)
{
  s_session_efb_copies_to_ram.store(on, std::memory_order_relaxed);
  GPUWrittenBitmap::Get().journaled = on;
  GPUWrittenBitmap::Get().ResetJournal();
}

bool SessionEFBCopiesToRAM()
{
  return s_session_efb_copies_to_ram.load(std::memory_order_relaxed);
}

bool GameNeedsEFBCopiesInRAM(std::string_view game_id)
{
  // Data/Sys/GameSettings of upstream Dolphin (2506), every INI with EFBToTextureEnable = False.
  // GCCE01 sets it back to True for its region.
  static constexpr std::string_view GAMES[] = {
      "D43", "D44", "D56E01", "E52", "E53", "E54", "E55", "E56", "E57", "E6N", "E6Q", "E73",
      "E78", "E79", "E7Z", "F",   "G2M", "G3R", "G4P", "G5B", "G8M", "GAA", "GCC", "GCD",
      "GCI", "GEA", "GF7", "GGZ", "GHV", "GIA", "GK4", "GKB", "GL8", "GLZ", "GMS", "GMX",
      "GNO", "GP5", "GPA", "GR6", "GRJ", "GSV", "GVD", "GW2", "GW9", "GWP", "GWY", "GYA",
      "GZL", "HA8", "HA9", "HAA", "HAY", "HBA", "HBB", "HBC", "HBD", "HBK", "JAP", "JB6",
      "JBC", "JBH", "JBK", "JC6", "JC8", "JC9", "JCE", "JCL", "JCT", "JCY", "JDA", "JDV",
      "JEC", "NAB", "NAC", "NAE", "NAF", "NAK", "NAO", "NAR", "P2M", "PZL", "R2R", "R2V",
      "R32", "R38", "R3A", "R3M", "R3R", "R4E", "R4F", "R4Z", "R59", "R5X", "R6B", "R6C",
      "R6Q", "R7X", "R8P", "R9D", "RB9", "RBY", "RCH", "RDF", "REX", "RFB", "RFN", "RFP",
      "RGW", "RLS", "RM3", "RM8", "RNB", "RNO", "RRL", "RSH", "RSI", "RTU", "RUU", "RW7",
      "RYW", "S25", "S2L", "S3C", "S72", "SAK", "SB3", "SBD", "SDB", "SDM", "SE2", "SEC",
      "SFI", "SG8", "SGX", "SH6", "SH8", "SHP", "SJB", "SL2", "SLS", "SOM", "SON", "SP7",
      "SPD", "SSQ", "ST6", "SUV", "SVM", "SZB", "WBK", "WCH", "WHW", "WIC", "WL9", "WLO",
      "WR2", "WRI", "WSL", "WTE", "XHD",
  };
  if (game_id.empty() || game_id == "GCCE01")
    return false;
  for (std::string_view g : GAMES)
  {
    if (g.size() <= game_id.size() && game_id.substr(0, g.size()) == g &&
        (g.size() == 1 || g.size() == 3 || g.size() == game_id.size()))
      return true;
  }
  return false;
}

bool CopiesLeaveGuestRAM()
{
  return s_copies_leave_guest_ram.load(std::memory_order_relaxed);
}

void OnGpuRamWrite(GpuRamWriteKind kind, u32 address, u32 size)
{
  // In a whole-machine session only the CPU thread marks (SessionEFBCopiesToRAM).
  if (kind != GpuRamWriteKind::EFBCopyDeferred && !CopiesLeaveGuestRAM())
    GPUWrittenBitmap::Get().Mark(address, size);
  switch (kind)
  {
  case GpuRamWriteKind::EFBCopy:
    s_gpu_efb_copies.fetch_add(1, std::memory_order_relaxed);
    break;
  case GpuRamWriteKind::EFBCopyDeferred:
    s_gpu_efb_copies_deferred.fetch_add(1, std::memory_order_relaxed);
    return;  // the bytes are counted by the flush
  case GpuRamWriteKind::EFBCopyFlush:
    s_gpu_efb_copy_flushes.fetch_add(1, std::memory_order_relaxed);
    break;
  case GpuRamWriteKind::XFBCopy:
    s_gpu_xfb_copies.fetch_add(1, std::memory_order_relaxed);
    break;
  case GpuRamWriteKind::Fill:
    s_gpu_fills.fetch_add(1, std::memory_order_relaxed);
    break;
  }
  s_gpu_ram_bytes.fetch_add(size, std::memory_order_relaxed);

  if (std::FILE* log = GpuRamWriteLog())
  {
    // Brawl's g_GameFrame-style match frame counter (MEM2 0x901812a4), read racily: a hint of when.
    u32 frame = 0;
    auto& memory = Core::System::GetInstance().GetMemory();
    if (const u8* p = memory.GetPointerForRange(0x901812a4, 4))
    {
      std::memcpy(&frame, p, 4);
      frame = Common::swap32(frame);
    }
    static constexpr const char* names[] = {"efb", "efb_deferred", "efb_flush", "xfb", "fill"};
    std::lock_guard lk(s_gpu_log_mutex);
    std::fprintf(log, "%u %s %08x %u\n", frame, names[static_cast<int>(kind)], address, size);
    std::fflush(log);
  }
}

void OnGpuReadback(u64 us)
{
  s_gpu_readback_us_total.fetch_add(us, std::memory_order_relaxed);
  if (us > s_gpu_readback_us_max.load(std::memory_order_relaxed))
    s_gpu_readback_us_max.store(us, std::memory_order_relaxed);
}

GpuRamWriteStats GetGpuRamWrites()
{
  GpuRamWriteStats stats;
  stats.efb_copies = s_gpu_efb_copies.load(std::memory_order_relaxed);
  stats.efb_copies_deferred = s_gpu_efb_copies_deferred.load(std::memory_order_relaxed);
  stats.efb_copy_flushes = s_gpu_efb_copy_flushes.load(std::memory_order_relaxed);
  stats.xfb_copies = s_gpu_xfb_copies.load(std::memory_order_relaxed);
  stats.fills = s_gpu_fills.load(std::memory_order_relaxed);
  stats.bytes = s_gpu_ram_bytes.load(std::memory_order_relaxed);
  stats.readback_us_total = s_gpu_readback_us_total.load(std::memory_order_relaxed);
  stats.readback_us_max = s_gpu_readback_us_max.load(std::memory_order_relaxed);
  return stats;
}

void Reset()
{
  s_gpu_efb_copies = 0;
  s_gpu_efb_copies_deferred = 0;
  s_gpu_efb_copy_flushes = 0;
  s_gpu_xfb_copies = 0;
  s_gpu_fills = 0;
  s_gpu_ram_bytes = 0;
  s_gpu_readback_us_total = 0;
  s_gpu_readback_us_max = 0;
  s_xfb_fields = 0;
  s_xfb_fields_skipped = 0;
  s_xfb_copies = 0;
  s_xfb_copies_skipped = 0;
  s_copy_decision_misses = 0;
  s_backlog_skipped = 0;
  s_presents = 0;
  s_duplicate_presents = 0;
  s_displayed_frames = 0;
  s_displayed_frames_after_resim = 0;
  for (int i = 0; i < HISTOGRAM_SIZE; ++i)
  {
    s_outputs_per_frame[i] = 0;
    s_outputs_per_frame_after_resim[i] = 0;
  }
  s_outputs_since_displayed_frame = 0;
  s_seen_displayed_frame = false;
  s_frame_end_presents = 0;
  s_frame_end_fallbacks = 0;
  s_subframe_presents = 0;
  s_subframe_skipped = 0;
  s_subframe_backoffs = 0;
  s_subframe_last_at = {};
  {
    std::lock_guard lk(s_subframe_brake_mutex);
    s_subframe_brake.Reset();
  }
  s_subframe_correction_pass = false;
  s_gpu_present_is_subframe = false;
  std::lock_guard lk(s_copy_decisions_mutex);
  s_copy_decisions.clear();
  s_token_decisions.clear();
}
}  // namespace Rollback::PresentStats
