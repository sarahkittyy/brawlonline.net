// Copyright 2008 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Core/CoreTiming.h"

#include <algorithm>
#include <mutex>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

#include <fmt/format.h>

#include "Common/Assert.h"
#include "Common/ChunkFile.h"
#include "Common/Logging/Log.h"
#include "Common/SPSCQueue.h"
#include "Common/ScopeGuard.h"

#include "Core/AchievementManager.h"
#include "Core/CPUThreadConfigCallback.h"
#include "Core/Config/MainSettings.h"
#include "Core/Core.h"
#include "Core/HW/SystemTimers.h"
#include "Core/PowerPC/PowerPC.h"
#include "Core/Rollback/FrameProfile.h"
#include "Core/Rollback/PresentStats.h"
#include "Core/System.h"
#include "Core/Rollback/MachineSession.h"

#include "VideoCommon/Fifo.h"
#include "VideoCommon/OnScreenDisplay.h"
#include "VideoCommon/PerformanceMetrics.h"
#include "VideoCommon/VideoBackendBase.h"
#include "VideoCommon/VideoConfig.h"
#include "VideoCommon/VideoEvents.h"

namespace CoreTiming
{
static constexpr int MAX_SLICE_LENGTH = 20000;

static void EmptyTimedCallback(Core::System& system, u64 userdata, s64 cyclesLate)
{
}

CoreTimingManager::CoreTimingManager(Core::System& system) : m_system(system)
{
}

// Changing the CPU speed in Dolphin isn't actually done by changing the physical clock rate,
// but by changing the amount of work done in a particular amount of time. This tends to be more
// compatible because it stops the games from actually knowing directly that the clock rate has
// changed, and ensures that anything based on waiting a specific number of cycles still works.
//
// Technically it might be more accurate to call this changing the IPC instead of the CPU speed,
// but the effect is largely the same.
int CoreTimingManager::DowncountToCycles(int downcount) const
{
  return static_cast<int>(downcount * m_globals.last_OC_factor_inverted);
}

int CoreTimingManager::CyclesToDowncount(int cycles) const
{
  return static_cast<int>(cycles * m_last_oc_factor);
}

EventType* CoreTimingManager::RegisterEvent(const std::string& name, TimedCallback callback)
{
  // check for existing type with same name.
  // we want event type names to remain unique so that we can use them for serialization.
  ASSERT_MSG(POWERPC, !m_event_types.contains(name),
             "CoreTiming Event \"{}\" is already registered. Events should only be registered "
             "during Init to avoid breaking save states.",
             name);

  auto info = m_event_types.emplace(name, EventType{std::move(callback), nullptr});
  EventType* event_type = &info.first->second;
  event_type->name = &info.first->first;
  event_type->profile_category =
      static_cast<u8>(Rollback::FrameProfile::CategoryOf(event_type->name->c_str()));
  return event_type;
}

void CoreTimingManager::UnregisterAllEvents()
{
  ASSERT_MSG(POWERPC, m_event_queue.empty(), "Cannot unregister events with events pending");
  m_event_types.clear();
}

void CoreTimingManager::Init()
{
  m_system.GetPPCState().downcount = CyclesToDowncount(MAX_SLICE_LENGTH);
  m_globals.slice_length = MAX_SLICE_LENGTH;
  m_globals.global_timer = 0;
  m_idled_cycles = 0;

  // The time between CoreTiming being initialized and the first call to Advance() is considered
  // the slice boundary between slice -1 and slice 0. Dispatcher loops must call Advance() before
  // executing the first PPC cycle of each slice to prepare the slice length and downcount for
  // that slice.
  m_is_global_timer_sane = true;

  // Reset data used by the throttling system
  ResetThrottle(0);
  m_rollback_resimulating = false;
  m_load_fast_forward.store(false, std::memory_order_relaxed);
  m_load_fast_forward_until = 0;
  m_rollback_audio_waits = false;
  m_rollback_audio_pause = 0;
  m_rollback_speed_factor = 1.0;
  m_rollback_burst_pending = false;
  m_max_behind_schedule = {};

  m_event_fifo_id = 0;
  m_ev_lost = RegisterEvent("_lost_event", &EmptyTimedCallback);

  m_registered_config_callback_id =
      CPUThreadConfigCallback::AddConfigChangedCallback([this]() { RefreshConfig(); });
  RefreshConfig();

  m_last_oc_factor = m_config_oc_factor;
  m_globals.last_OC_factor_inverted = m_config_oc_inv_factor;

  m_core_state_changed_hook = Core::AddOnStateChangedCallback([this](Core::State state) {
    if (state == Core::State::Running)
    {
      // We don't want Throttle to attempt catch-up for all the time lost while paused.
      ResetThrottle(GetTicks());
    }
  });

  m_throttled_after_presentation = false;
  m_frame_hook = m_system.GetVideoEvents().after_present_event.Register([this](const PresentInfo&) {
    // In a rollback session the CPU thread re-arms it at the XFB copy (OnPresentedXFBCopy).
    if (!PresentPacingActive())
      m_throttled_after_presentation.store(false, std::memory_order_relaxed);
  });
}

void CoreTimingManager::Shutdown()
{
  m_core_state_changed_hook.reset();

  std::lock_guard lk(m_ts_write_lock);
  MoveEvents();
  ClearPendingEvents();
  UnregisterAllEvents();
  CPUThreadConfigCallback::RemoveConfigChangedCallback(m_registered_config_callback_id);
  m_frame_hook.reset();
}

void CoreTimingManager::RefreshConfig()
{
  m_config_oc_factor =
      (Config::Get(Config::MAIN_OVERCLOCK_ENABLE) ? Config::Get(Config::MAIN_OVERCLOCK) : 1.0f) *
      (Config::Get(Config::MAIN_VI_OVERCLOCK_ENABLE) ? Config::Get(Config::MAIN_VI_OVERCLOCK) :
                                                       1.0f);
  m_config_oc_inv_factor = 1.0f / m_config_oc_factor;
  m_config_sync_on_skip_idle = Config::Get(Config::MAIN_SYNC_ON_SKIP_IDLE);
  m_config_rush_frame_presentation = Config::Get(Config::MAIN_RUSH_FRAME_PRESENTATION);
  m_config_present_pacing = Config::Get(Config::MAIN_ROLLBACK_PRESENT_PACING);

  // We don't want to skip so much throttling that the audio buffer overfills.
  m_max_throttle_skip_time =
      std::chrono::milliseconds{Config::Get(Config::MAIN_AUDIO_BUFFER_SIZE)} / 2;

  // A maximum fallback is used to prevent the system from sleeping for
  // too long or going full speed in an attempt to catch up to timings.
  m_max_fallback = std::chrono::duration_cast<DT>(DT_ms(Config::Get(Config::MAIN_MAX_FALLBACK)));

  m_max_variance = std::chrono::duration_cast<DT>(DT_ms(Config::Get(Config::MAIN_TIMING_VARIANCE)));

  m_correct_time_drift = Config::Get(Config::MAIN_CORRECT_TIME_DRIFT);

  if (AchievementManager::GetInstance().IsHardcoreModeActive() &&
      Config::Get(Config::MAIN_EMULATION_SPEED) < 1.0f &&
      Config::Get(Config::MAIN_EMULATION_SPEED) > 0.0f)
  {
    Config::SetCurrent(Config::MAIN_EMULATION_SPEED, 1.0f);
    OSD::AddMessage("Minimum speed is 100% in Hardcore Mode");
  }

  UpdateSpeedLimit(GetTicks(), Config::Get(Config::MAIN_EMULATION_SPEED));

  m_use_precision_timer = Config::Get(Config::MAIN_PRECISION_FRAME_TIMING);
}

void CoreTimingManager::DoState(PointerWrap& p)
{
  std::lock_guard lk(m_ts_write_lock);
  p.Do(m_globals.slice_length);
  p.Do(m_globals.global_timer);
  p.Do(m_idled_cycles);
  p.Do(m_fake_dec_start_value);
  p.Do(m_fake_dec_start_ticks);
  p.Do(m_globals.fake_TB_start_value);
  p.Do(m_globals.fake_TB_start_ticks);
  p.Do(m_last_oc_factor);
  m_globals.last_OC_factor_inverted = 1.0f / m_last_oc_factor;

  // A machine image (a whole-machine session's joiner) saves the queue numbered by its order, the
  // count after it: how many events a machine ever scheduled is its own history (a player who
  // rolled back past a frame, or joined, counted other events than one who did not), and every
  // player saves the image of an epoch to vouch for it (bug 90: "player 2 does not vouch for this
  // machine", only these numbers differing). Only the events' order counts, and it is kept.
  std::vector<Event> canonical;
  const bool image = Machine::InImageDoState() && !p.IsReadMode();
  if (image)
  {
    MoveEvents();
    canonical = m_event_queue;
    std::ranges::sort(canonical);
    for (size_t i = 0; i < canonical.size(); ++i)
      canonical[i].fifo_order = i;
    u64 count = canonical.size();
    p.Do(count);
  }
  else
  {
    p.Do(m_event_fifo_id);
  }

  p.DoMarker("CoreTimingData");

  MoveEvents();
  p.DoEachElement(image ? canonical : m_event_queue, [this](PointerWrap& pw, Event& ev) {
    pw.Do(ev.time);
    pw.Do(ev.fifo_order);

    // this is why we can't have (nice things) pointers as userdata
    pw.Do(ev.userdata);

    // we can't savestate ev.type directly because events might not get registered in the same
    // order (or at all) every time.
    // so, we savestate the event's type's name, and derive ev.type from that when loading.
    std::string name;
    if (!pw.IsReadMode())
      name = *ev.type->name;

    pw.Do(name);
    if (pw.IsReadMode())
    {
      auto itr = m_event_types.find(name);
      if (itr != m_event_types.end())
      {
        ev.type = &itr->second;
      }
      else
      {
        WARN_LOG_FMT(POWERPC,
                     "Lost event from savestate because its type, \"{}\", has not been registered.",
                     name);
        ev.type = m_ev_lost;
      }
    }
  });
  p.DoMarker("CoreTimingEvents");

  if (p.IsReadMode())
  {
    // When loading from a save state, we must assume the Event order is random and meaningless.
    // The exact layout of the heap in memory is implementation defined, therefore it is platform
    // and library version specific.
    std::ranges::make_heap(m_event_queue, std::ranges::greater{});

    // The stave state has changed the time, so our previous Throttle targets are invalid.
    // Especially when global_time goes down; So we create a fake throttle update.
    ResetThrottle(m_globals.global_timer);
  }
}

// This should only be called from the CPU thread. If you are calling
// it from any other thread, you are doing something evil
u64 CoreTimingManager::GetTicks() const
{
  u64 ticks = static_cast<u64>(m_globals.global_timer);
  if (!m_is_global_timer_sane)
  {
    int downcount = DowncountToCycles(m_system.GetPPCState().downcount);
    ticks += m_globals.slice_length - downcount;
  }
  return ticks;
}

u64 CoreTimingManager::GetIdleTicks() const
{
  return static_cast<u64>(m_idled_cycles);
}

void CoreTimingManager::ClearPendingEvents()
{
  m_event_queue.clear();
}

void CoreTimingManager::ScheduleEvent(s64 cycles_into_future, EventType* event_type, u64 userdata,
                                      FromThread from)
{
  ASSERT_MSG(POWERPC, event_type, "Event type is nullptr, will crash now.");

  bool from_cpu_thread;
  if (from == FromThread::ANY)
  {
    from_cpu_thread = Core::IsCPUThread();
  }
  else
  {
    from_cpu_thread = from == FromThread::CPU;
    ASSERT_MSG(POWERPC, from_cpu_thread == Core::IsCPUThread(),
               "A \"{}\" event was scheduled from the wrong thread ({})", *event_type->name,
               from_cpu_thread ? "CPU" : "non-CPU");
  }

  if (from_cpu_thread)
  {
    s64 timeout = GetTicks() + cycles_into_future;

    // If this event needs to be scheduled before the next advance(), force one early
    if (!m_is_global_timer_sane)
      ForceExceptionCheck(cycles_into_future);

    if (m_log_schedules) [[unlikely]]
      INFO_LOG_FMT(POWERPC, "schedule: {} order {} at {} (+{})", *event_type->name, m_event_fifo_id,
                   timeout, cycles_into_future);
    m_event_queue.emplace_back(Event{timeout, m_event_fifo_id++, userdata, event_type});
    std::ranges::push_heap(m_event_queue, std::ranges::greater{});
  }
  else
  {
    if (Core::WantsDeterminism())
    {
      ERROR_LOG_FMT(POWERPC,
                    "Someone scheduled an off-thread \"{}\" event while netplay or "
                    "movie play/record was active.  This is likely to cause a desync.",
                    *event_type->name);
    }

    if (m_log_schedules) [[unlikely]]
      INFO_LOG_FMT(POWERPC, "schedule: {} from another thread (+{})", *event_type->name,
                   cycles_into_future);
    std::lock_guard lk(m_ts_write_lock);
    m_ts_queue.Push(Event{cycles_into_future, 0, userdata, event_type});
  }
}

void CoreTimingManager::RemoveEvent(EventType* event_type)
{
  const size_t erased =
      std::erase_if(m_event_queue, [&](const Event& e) { return e.type == event_type; });

  // Removing random items breaks the invariant so we have to re-establish it.
  if (erased != 0)
  {
    std::ranges::make_heap(m_event_queue, std::ranges::greater{});
  }
}

void CoreTimingManager::RemoveAllEvents(EventType* event_type)
{
  MoveEvents();
  RemoveEvent(event_type);
}

void CoreTimingManager::ForceExceptionCheck(s64 cycles)
{
  cycles = std::max<s64>(0, cycles);
  auto& ppc_state = m_system.GetPPCState();
  if (DowncountToCycles(ppc_state.downcount) > cycles)
  {
    // downcount is always (much) smaller than MAX_INT so we can safely cast cycles to an int here.
    // Account for cycles already executed by adjusting the m_globals.slice_length
    m_globals.slice_length -= DowncountToCycles(ppc_state.downcount) - static_cast<int>(cycles);
    ppc_state.downcount = CyclesToDowncount(static_cast<int>(cycles));
  }
}

void CoreTimingManager::MoveEvents()
{
  while (!m_ts_queue.Empty())
  {
    auto& ev = m_event_queue.emplace_back(m_ts_queue.Front());
    m_ts_queue.Pop();

    ev.fifo_order = m_event_fifo_id++;
    ev.time += m_globals.global_timer;
    if (m_log_schedules) [[unlikely]]
      INFO_LOG_FMT(POWERPC, "schedule: {} moved in, order {} at {}", *ev.type->name, ev.fifo_order,
                   ev.time);

    std::ranges::push_heap(m_event_queue, std::ranges::greater{});
  }
}

void CoreTimingManager::Advance()
{
  CPUThreadConfigCallback::CheckForConfigChanges();

  MoveEvents();

  auto& power_pc = m_system.GetPowerPC();
  auto& ppc_state = power_pc.GetPPCState();

  int cyclesExecuted = m_globals.slice_length - DowncountToCycles(ppc_state.downcount);
  m_globals.global_timer += cyclesExecuted;
  m_last_oc_factor = m_config_oc_factor;
  m_globals.last_OC_factor_inverted = m_config_oc_inv_factor;
  m_globals.slice_length = MAX_SLICE_LENGTH;

  m_is_global_timer_sane = true;

  const bool profile = Rollback::FrameProfile::TimeEvents();
  while (!m_event_queue.empty() && m_event_queue.front().time <= m_globals.global_timer)
  {
    Event evt = m_event_queue.front();
    std::ranges::pop_heap(m_event_queue, std::ranges::greater{});
    m_event_queue.pop_back();
    if (m_event_trace)
    {
      const auto& ps = m_system.GetPPCState();
      u32 h = 2166136261u;
      for (const u32 r : ps.gpr)
        h = (h ^ r) * 16777619u;
      TracedEvent te{m_globals.global_timer, m_globals.global_timer - evt.time, evt.userdata,
                     evt.type->name, ps.pc, ps.spr[SPR_LR], ps.gpr[1], h, {}};
      std::copy(std::begin(ps.gpr), std::end(ps.gpr), te.gpr.begin());
      m_event_trace->push_back(te);
    }
    m_current_event = evt.type->name;
    if (Machine::g_io_log) [[unlikely]]
      Machine::IoLogEvent(*evt.type->name, m_globals.global_timer, m_globals.global_timer - evt.time);
    if (profile)
    {
      const u64 nested0 = Rollback::FrameProfile::NestedNs();
      const auto t0 = Clock::now();
      evt.type->callback(m_system, evt.userdata, m_globals.global_timer - evt.time);
      const u64 ns = Rollback::FrameProfile::NsSince(t0);
      const u64 nested = Rollback::FrameProfile::NestedNs() - nested0;
      Rollback::FrameProfile::AddEvent(
          static_cast<Rollback::FrameProfile::EventCat>(evt.type->profile_category),
          ns > nested ? ns - nested : 0);
    }
    else
    {
      evt.type->callback(m_system, evt.userdata, m_globals.global_timer - evt.time);
    }
    m_current_event = nullptr;
  }

  m_is_global_timer_sane = false;

  // Still events left (scheduled in the future)
  if (!m_event_queue.empty())
  {
    m_globals.slice_length = static_cast<int>(
        std::min<s64>(m_event_queue.front().time - m_globals.global_timer, MAX_SLICE_LENGTH));
  }

  ppc_state.downcount = CyclesToDowncount(m_globals.slice_length);

  // Check for any external exceptions.
  // It's important to do this after processing events otherwise any exceptions will be delayed
  // until the next slice:
  //        Pokemon Box refuses to boot if the first exception from the audio DMA is received late
  power_pc.CheckExternalExceptions();

  // A whole-machine session's VI-field boundary (Machine::OnViBoundary): after the whole batch of
  // events and the exceptions they raised, between two blocks, where a snapshot can be saved and
  // loaded (a load replaces the event queue this function just ran).
  if (Machine::g_vi_boundary) [[unlikely]]
    Machine::OnViBoundary(m_system);
}

TimePoint CoreTimingManager::CalculateTargetHostTimeInternal(s64 target_cycle)
{
  const s64 elapsed_cycles = target_cycle - m_throttle_reference_cycle;
  return m_throttle_reference_time +
         Clock::duration{std::chrono::seconds{elapsed_cycles}} / m_throttle_adj_clock_per_sec;
}

bool CoreTimingManager::IsSpeedUnlimited() const
{
  return m_throttle_adj_clock_per_sec == 0 || Core::GetIsThrottlerTempDisabled() ||
         m_rollback_resimulating || m_rollback_load_wait ||
         m_load_fast_forward.load(std::memory_order_relaxed);
}

void CoreTimingManager::SetLoadFastForward(bool on, s64 until_ticks)
{
  const bool now_on = on && static_cast<s64>(GetTicks()) < until_ticks;
  m_load_fast_forward_until = until_ticks;
  if (m_load_fast_forward.exchange(now_on, std::memory_order_relaxed) == now_on)
    return;
  // (Throttle keeps re-anchoring the reference while unlimited; once more at the end, so the
  // frames after the stretch are paced from now and do not race to make up for it.)
  if (!now_on && !m_rollback_resimulating && !m_rollback_load_wait)
    ResetThrottle(GetTicks());
}

void CoreTimingManager::SetRollbackResimulating(bool resimulating)
{
  if (!resimulating && m_rollback_burst_pending)
  {
    // The presented frame after a rollback burst continues the timeline from where it was due
    // when the burst began: the ticks the re-run used are skipped, the wall-clock time it took
    // comes out of the frame's slack. If it took longer, Throttle catches up as after any slow
    // frame (bounded by MaxFallback).
    m_rollback_burst_pending = false;
    m_rollback_resimulating = false;
    if (Rollback::PresentStats::PresentTraceEnabled())
    {
      Rollback::PresentStats::TraceRollbackBurstEnd(
          std::chrono::duration<double, std::milli>(Clock::now() - m_rollback_burst_due).count());
    }
    m_throttle_reference_cycle = GetTicks();
    m_throttle_reference_time = m_rollback_burst_due;
    return;
  }
  if (m_rollback_resimulating == resimulating)
    return;
  m_rollback_resimulating = resimulating;
  // Throttle keeps re-anchoring the reference while unlimited; anchor once more when the
  // presented frame starts so it is paced from now, not from the start of the resimulation.
  if (!resimulating)
    ResetThrottle(GetTicks());
}

void CoreTimingManager::SetRollbackLoadWait(bool waiting)
{
  if (m_rollback_load_wait == waiting)
    return;
  m_rollback_load_wait = waiting;
  // (Throttle keeps re-anchoring the reference while unlimited; once more at the end, so the
  // frames after the wait are paced from now and do not race to make up for it.)
  if (!waiting && !m_rollback_resimulating)
    ResetThrottle(GetTicks());
}

void CoreTimingManager::BeginRollbackBurst()
{
  if (m_rollback_burst_pending)
    return;
  if (m_throttle_adj_clock_per_sec == 0 || Core::GetIsThrottlerTempDisabled())
    return;
  // Taken at the loop top, before the load: the emulated ticks here are the end of the frame
  // that was just presented, which the throttle already slept up to.
  m_rollback_burst_due = m_rollback_resimulating ? Clock::now() :
                                                   CalculateTargetHostTimeInternal(GetTicks());
  m_rollback_burst_pending = true;
}

void CoreTimingManager::AdvanceThrottle(DT amount)
{
  if (m_throttle_adj_clock_per_sec == 0 || Core::GetIsThrottlerTempDisabled())
    return;
  m_throttle_reference_time -= amount;
  // A rollback burst in progress resumes the timeline at its due time: that moves as well.
  if (m_rollback_burst_pending)
    m_rollback_burst_due -= amount;
}

DT CoreTimingManager::TakeMaxBehindSchedule()
{
  return std::exchange(m_max_behind_schedule, DT{});
}

void CoreTimingManager::ResetThrottleToNow()
{
  m_rollback_burst_pending = false;
  ResetThrottle(GetTicks());
}

void CoreTimingManager::SetRollbackSpeedAdjustment(double factor)
{
  if (m_rollback_speed_factor == factor)
    return;
  m_rollback_speed_factor = factor;
  UpdateSpeedLimit(GetTicks(), m_emulation_speed);
}

std::optional<TimePoint> CoreTimingManager::ScheduledHostTime()
{
  if (IsSpeedUnlimited())
    return std::nullopt;
  return CalculateTargetHostTimeInternal(GetTicks());
}

TimePoint CoreTimingManager::GetTargetHostTime(s64 target_cycle)
{
  if (IsSpeedUnlimited())
    return Clock::now();

  return CalculateTargetHostTimeInternal(target_cycle);
}

void CoreTimingManager::SleepUntil(TimePoint time_point)
{
  const bool use_precision_timer = m_use_precision_timer.load(std::memory_order_relaxed);

  if (Core::IsCPUThread())
  {
    const TimePoint time = Clock::now();

    if (use_precision_timer)
      m_precision_cpu_timer.SleepUntil(time_point);
    else
      std::this_thread::sleep_until(time_point);

    // Count amount of time sleeping for analytics
    const TimePoint time_after_sleep = Clock::now();
    m_system.GetPerfMetrics().CountThrottleSleep(time_after_sleep - time);
  }
  else
  {
    if (use_precision_timer)
      m_precision_gpu_timer.SleepUntil(time_point);
    else
      std::this_thread::sleep_until(time_point);
  }
}

void CoreTimingManager::Throttle(const s64 target_cycle)
{
  const TimePoint time = Clock::now();

  // A loading fast-forward ends at its cap even when nothing turns it off (a launcher that never
  // reaches the game, a loading scene that waits for input).
  if (m_load_fast_forward.load(std::memory_order_relaxed) &&
      target_cycle >= m_load_fast_forward_until)
  {
    SetLoadFastForward(false, m_load_fast_forward_until);
  }

  if (!IsSpeedUnlimited())
  {
    m_max_behind_schedule =
        std::max(m_max_behind_schedule,
                 std::chrono::duration_cast<DT>(time - CalculateTargetHostTimeInternal(target_cycle)));
  }

  const bool already_throttled =
      m_throttled_after_presentation.exchange(true, std::memory_order_relaxed);

  // If RushFramePresentation is enabled, try to Throttle just once after each presentation.
  //  This lowers input latency by speeding through to presentation after grabbing input.
  // Make sure we don't get too far ahead of proper timing though,
  //  otherwise the emulator unreasonably speeds through loading screens that don't have XFB copies,
  //  making audio sound terrible.
  // The frame-end present paces at the loop top (PaceLoopTop): the frame's throttles sleep only
  // when it runs that far ahead.
  const bool skip_throttle = (LoopTopPacing(time) ||
                              (already_throttled && m_config_rush_frame_presentation)) &&
                             ((GetTargetHostTime(target_cycle) - time) < m_max_throttle_skip_time);
  if (skip_throttle)
    return;

  // Measure current performance after throttling.
  Common::ScopeGuard perf_marker{[&] {
    m_system.GetPerfMetrics().CountPerformanceMarker(
        target_cycle, m_system.GetSystemTimers().GetTicksPerSecond());
  }};

  if (IsSpeedUnlimited())
  {
    ResetThrottle(target_cycle);
    m_throttle_disable_vi_int = false;
    return;
  }

  // The paced sleep (the first throttle after a presented copy) with a rollback session's lead.
  ThrottleSleep(target_cycle, time,
                !already_throttled && (m_paced_sleep_lead || m_paced_sleep_poll) &&
                    PresentPacingActive() && !LoopTopPacing(time));
}

TimePoint CoreTimingManager::ThrottleSleep(const s64 target_cycle, const TimePoint time,
                                           const bool paced_lead)
{
  // Push throttle reference values forward by exact seconds.
  // This avoids drifting from cumulative rounding errors.
  {
    const s64 sec_adj = (target_cycle - m_throttle_reference_cycle) / m_throttle_adj_clock_per_sec;
    const s64 cycle_adj = sec_adj * m_throttle_adj_clock_per_sec;

    m_throttle_reference_cycle += cycle_adj;
    m_throttle_reference_time += std::chrono::seconds{sec_adj};
  }

  TimePoint target_time = CalculateTargetHostTimeInternal(target_cycle);

  const TimePoint min_target = time - m_max_fallback;

  // "Correct Time Drift" setting prevents timing relaxing.
  if (!m_correct_time_drift && target_time < min_target)
  {
    // Core is running too slow.. i.e. CPU bottleneck.
    const DT adjustment = min_target - target_time;
    DEBUG_LOG_FMT(CORE, "Core can not keep up with timings! [relaxing timings by {} us]",
                  DT_us(adjustment).count());

    m_throttle_reference_time += adjustment;
    target_time += adjustment;
  }

  UpdateVISkip(time, target_time);

  // The sleep's end: the target less the session's reserve (SetThrottleReserve).
  const TimePoint sleep_until = target_time - m_throttle_reserve.load(std::memory_order_relaxed);

  if (!paced_lead && sleep_until > time)
    m_throttle_sleep += sleep_until - time;
  {
    Rollback::FrameProfile::Scope sleep_scope{Rollback::FrameProfile::AddThrottle};
    if (paced_lead)
    {
      // The CPU's slack is what it slept: a rollback run in the rest of the sleep is not slack.
      const TimePoint woke = std::min(PacedSleepUntil(sleep_until), sleep_until);
      if (woke > time)
        m_throttle_sleep += woke - time;
    }
    else
    {
      SleepUntil(sleep_until);
    }
  }
  if (Rollback::PresentStats::PresentTraceEnabled())
    Rollback::PresentStats::TraceThrottle(time, target_time, Clock::now());
  return target_time;
}

// A loop top paced this recently: loop-top pacing is on (Brawl's loop tops come a field apart; a
// game without them, or one stopped in a loading screen, gets the throttle's own pacing back).
constexpr auto LOOP_TOP_PACING_GAP = std::chrono::milliseconds(100);

// PPR_FRAME_END_PACING=0 (A/B runs): the frame-end present paces as before (Rush: the first
// throttle after the copy) and presents at the XFB copy, though a frame-end game's simulation
// (Engine::FlushGpuAtLoopTop) stays; never in a release.
static bool FrameEndPacingAllowed()
{
  static const bool on = [] {
    const char* e = std::getenv("PPR_FRAME_END_PACING");
    return !(e && *e == '0');
  }();
  return on;
}

bool CoreTimingManager::LoopTopPacing(TimePoint now) const
{
  const s64 last = m_last_loop_top_pace_ns.load(std::memory_order_relaxed);
  return m_frame_end_present.load(std::memory_order_relaxed) && last != 0 &&
         now.time_since_epoch() - std::chrono::nanoseconds(last) < LOOP_TOP_PACING_GAP;
}

bool CoreTimingManager::LoopTopPacingWanted() const
{
  return m_frame_end_present.load(std::memory_order_relaxed) && FrameEndPacingAllowed();
}

bool CoreTimingManager::PaceLoopTop()
{
  if (!m_frame_end_present.load(std::memory_order_relaxed) || !FrameEndPacingAllowed())
    return false;
  const TimePoint time = Clock::now();
  m_last_loop_top_pace_ns.store(
      std::chrono::duration_cast<std::chrono::nanoseconds>(time.time_since_epoch()).count(),
      std::memory_order_relaxed);
  const s64 ticks = static_cast<s64>(GetTicks());
  if (!IsSpeedUnlimited())
  {
    m_max_behind_schedule = std::max(
        m_max_behind_schedule,
        std::chrono::duration_cast<DT>(time - CalculateTargetHostTimeInternal(ticks)));
  }
  m_throttled_after_presentation.store(true, std::memory_order_relaxed);
  Common::ScopeGuard perf_marker{[&] {
    m_system.GetPerfMetrics().CountPerformanceMarker(ticks,
                                                     m_system.GetSystemTimers().GetTicksPerSecond());
  }};
  if (IsSpeedUnlimited())
  {
    ResetThrottle(ticks);
    m_throttle_disable_vi_int = false;
    m_loop_top_due = time;
    return true;
  }
  m_loop_top_due =
      ThrottleSleep(ticks, time, (m_paced_sleep_lead || m_paced_sleep_poll) && PresentPacingActive());
  Rollback::PresentStats::FrameEndTrace(
      'Z', static_cast<int>(std::chrono::duration_cast<std::chrono::microseconds>(Clock::now() - time)
                                .count()));
  return true;
}

bool CoreTimingManager::PresentPacingActive() const
{
  // The CPU thread must see the XFB copies: single core, or the deterministic GPU thread's
  // preprocessing.
  return m_pace_on.load(std::memory_order_relaxed) && m_config_present_pacing &&
         m_config_rush_frame_presentation && g_ActiveConfig.bImmediateXFB &&
         (!m_system.IsDualCoreMode() || m_system.GetFifo().UseDeterministicGPUThread());
}

void CoreTimingManager::OnPresentedXFBCopy()
{
  if (PresentPacingActive())
    m_throttled_after_presentation.store(false, std::memory_order_relaxed);
}

// Until `target` less the lead provider's lead (SetPacedSleepLead), in slices: the lead is asked
// again as remote inputs come in during the sleep. Returns when it woke.
TimePoint CoreTimingManager::PacedSleepUntil(TimePoint target)
{
  // The slices are plain OS sleeps: the precision timer spins the last ~1 ms of every sleep
  // (Common::PrecisionTimer), so 1 ms slices of it spun the whole sleep. The last few ms, past
  // what a 1 ms OS sleep may overshoot, go to SleepUntil as one sleep, as without a lead.
  constexpr auto PACED_SLEEP_SLICE = std::chrono::milliseconds(1);
  constexpr auto PACED_SLEEP_FINAL = std::chrono::milliseconds(3);
  for (;;)
  {
    const std::optional<TimePoint> poll_at =
        m_paced_sleep_poll ? m_paced_sleep_poll(target) : std::nullopt;
    const DT lead = m_paced_sleep_lead ? m_paced_sleep_lead() : DT{};
    const TimePoint wake = target - lead;
    const TimePoint now = Clock::now();
    if (now >= wake)
      return now;
    TimePoint stop = wake;
    if (poll_at && *poll_at < stop)
      stop = *poll_at;
    if (stop <= now)
      continue;
    if (stop - now <= PACED_SLEEP_FINAL)
    {
      SleepUntil(stop);
      continue;
    }
    std::this_thread::sleep_for(PACED_SLEEP_SLICE);
    m_system.GetPerfMetrics().CountThrottleSleep(Clock::now() - now);
  }
}

void CoreTimingManager::UpdateSpeedLimit(s64 cycle, double new_speed)
{
  m_emulation_speed = new_speed;

  const u32 new_clock_per_sec = std::lround(m_system.GetSystemTimers().GetTicksPerSecond() *
                                             new_speed * m_rollback_speed_factor);

  const bool was_limited = m_throttle_adj_clock_per_sec != 0;
  if (was_limited)
  {
    // Adjust throttle reference for graceful clock speed transition.
    const s64 ticks = cycle - m_throttle_reference_cycle;
    const s64 new_ticks = ticks * new_clock_per_sec / m_throttle_adj_clock_per_sec;
    m_throttle_reference_cycle = cycle - new_ticks;
  }

  m_throttle_adj_clock_per_sec = new_clock_per_sec;
}

void CoreTimingManager::ResetThrottle(s64 cycle)
{
  m_throttle_reference_cycle = cycle;
  m_throttle_reference_time = Clock::now();
}

void CoreTimingManager::UpdateVISkip(TimePoint current_time, TimePoint target_time)
{
  const DT vi_fallback = std::min(m_max_variance, m_max_fallback);

  // Skip the VI interrupt if the CPU is lagging by a certain amount.
  // It doesn't matter what amount of lag we skip VI at, as long as it's constant.
  const TimePoint vi_target = current_time - vi_fallback / 2;
  m_throttle_disable_vi_int = target_time < vi_target;
}

bool CoreTimingManager::GetVISkip() const
{
  return m_throttle_disable_vi_int && g_ActiveConfig.bVISkip && !Core::WantsDeterminism();
}

float CoreTimingManager::GetOverclock() const
{
  return m_config_oc_factor;
}

bool CoreTimingManager::UseSyncOnSkipIdle() const
{
  return m_config_sync_on_skip_idle;
}

void CoreTimingManager::LogPendingEvents() const
{
  auto clone = m_event_queue;
  std::ranges::sort(clone);
  for (const Event& ev : clone)
  {
    INFO_LOG_FMT(POWERPC, "PENDING: Now: {} Pending: {} Type: {}", m_globals.global_timer, ev.time,
                 *ev.type->name);
  }
}

// Should only be called from the CPU thread after the PPC clock has changed
void CoreTimingManager::AdjustEventQueueTimes(u32 new_ppc_clock, u32 old_ppc_clock)
{
  const s64 ticks = m_globals.global_timer;

  UpdateSpeedLimit(ticks, m_emulation_speed);

  m_system.GetPerfMetrics().AdjustClockSpeed(ticks, new_ppc_clock, old_ppc_clock);

  for (Event& ev : m_event_queue)
  {
    const s64 ev_ticks = (ev.time - ticks) * new_ppc_clock / old_ppc_clock;
    ev.time = ticks + ev_ticks;
  }
}

void CoreTimingManager::Idle()
{
  if (m_config_sync_on_skip_idle)
  {
    // When the FIFO is processing data we must not advance because in this way
    // the VI will be desynchronized. So, We are waiting until the FIFO finish and
    // while we process only the events required by the FIFO.
    m_system.GetFifo().FlushGpu();
  }

  auto& ppc_state = m_system.GetPPCState();
  PowerPC::UpdatePerformanceMonitor(ppc_state.downcount, 0, 0, ppc_state);
  m_idled_cycles += DowncountToCycles(ppc_state.downcount);
  ppc_state.downcount = 0;
}

std::string CoreTimingManager::GetScheduledEventsSummary() const
{
  std::string text = "Scheduled events\n";
  text.reserve(1000);

  auto clone = m_event_queue;
  std::ranges::sort(clone);
  for (const Event& ev : clone)
  {
    text += fmt::format("{} : {} {:016x}\n", *ev.type->name, ev.time, ev.userdata);
  }
  return text;
}

u32 CoreTimingManager::GetFakeDecStartValue() const
{
  return m_fake_dec_start_value;
}

void CoreTimingManager::SetFakeDecStartValue(u32 val)
{
  m_fake_dec_start_value = val;
}

u64 CoreTimingManager::GetFakeDecStartTicks() const
{
  return m_fake_dec_start_ticks;
}

void CoreTimingManager::SetFakeDecStartTicks(u64 val)
{
  m_fake_dec_start_ticks = val;
}

u64 CoreTimingManager::GetFakeTBStartValue() const
{
  return m_globals.fake_TB_start_value;
}

void CoreTimingManager::SetFakeTBStartValue(u64 val)
{
  m_globals.fake_TB_start_value = val;
}

u64 CoreTimingManager::GetFakeTBStartTicks() const
{
  return m_globals.fake_TB_start_ticks;
}

void CoreTimingManager::SetFakeTBStartTicks(u64 val)
{
  m_globals.fake_TB_start_ticks = val;
}

void GlobalAdvance()
{
  Core::System::GetInstance().GetCoreTiming().Advance();
}

void GlobalIdle()
{
  Core::System::GetInstance().GetCoreTiming().Idle();
}

}  // namespace CoreTiming
