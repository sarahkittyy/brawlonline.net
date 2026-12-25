// Copyright 2008 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "VideoCommon/Fifo.h"

#include <algorithm>
#include <atomic>
#include <cstring>
#include <utility>

#include "Common/Assert.h"
#include "Common/BlockingLoop.h"
#include "Common/ChunkFile.h"
#include "Common/Event.h"
#include "Common/FPURoundMode.h"
#include "Common/MemoryUtil.h"
#include "Common/MsgHandler.h"

#include "Core/Config/MainSettings.h"
#include "Core/ConfigManager.h"
#include "Core/CoreTiming.h"
#include "Core/HW/GPFifo.h"
#include "Core/HW/Memmap.h"
#include "Core/Host.h"
#include "Core/Rollback/FrameProfile.h"
#include "Core/Rollback/MachineSession.h"
#include "Core/Rollback/PresentStats.h"
#include "Core/Rollback/RollbackManager.h"
#include "Core/System.h"

#include "VideoCommon/AsyncRequests.h"
#include "VideoCommon/CPMemory.h"
#include "VideoCommon/CommandProcessor.h"
#include "VideoCommon/DataReader.h"
#include "VideoCommon/FramebufferManager.h"
#include "VideoCommon/OpcodeDecoding.h"
#include "VideoCommon/VertexLoaderManager.h"
#include "VideoCommon/VertexManagerBase.h"
#include "VideoCommon/VideoBackendBase.h"

namespace Fifo
{
static constexpr int GPU_TIME_SLOT_SIZE = 1000;

FifoManager::FifoManager(Core::System& system) : m_system{system}
{
}

FifoManager::~FifoManager() = default;

void FifoManager::RefreshConfig()
{
  m_config_sync_gpu = Config::Get(Config::MAIN_SYNC_GPU);
  m_config_sync_gpu_max_distance = Config::Get(Config::MAIN_SYNC_GPU_MAX_DISTANCE);
  m_config_sync_gpu_min_distance = Config::Get(Config::MAIN_SYNC_GPU_MIN_DISTANCE);
  m_config_sync_gpu_overclock = Config::Get(Config::MAIN_SYNC_GPU_OVERCLOCK);
}

void FifoManager::DoState(PointerWrap& p)
{
  if (p.IsReadMode())
    DropVideoThreadCaptures();  // their stream positions mean nothing after this

  if (Machine::InImageDoState())
  {
    // A machine image: only the commands not run yet (the rest of the buffer is commands this
    // host's GPU thread already ran, different on a player who joined), at the buffer's start.
    u32 tail = 0;
    if (!p.IsReadMode())
      tail = static_cast<u32>(m_video_buffer_write_ptr.load() - m_video_buffer_read_ptr);
    p.Do(tail);
    if (p.IsReadMode() && tail > FIFO_SIZE)
    {
      p.SetMeasureMode();
      return;
    }
    p.DoArray(p.IsReadMode() ? m_video_buffer : m_video_buffer_read_ptr, tail);
    if (p.IsReadMode())
    {
      m_video_buffer_read_ptr = m_video_buffer;
      m_video_buffer_write_ptr = m_video_buffer + tail;
    }
  }
  else
  {
    p.DoArray(m_video_buffer, FIFO_SIZE);
    u8* write_ptr = m_video_buffer_write_ptr;
    p.DoPointer(write_ptr, m_video_buffer, FIFO_SIZE);
    m_video_buffer_write_ptr = write_ptr;
    p.DoPointer(m_video_buffer_read_ptr, m_video_buffer, FIFO_SIZE);
  }
  if (p.IsReadMode() && m_use_deterministic_gpu_thread)
  {
    // We're good and paused, right?
    m_video_buffer_seen_ptr = m_video_buffer_pp_read_ptr = m_video_buffer_read_ptr;
    ResetGpuSyncState();
  }

  p.Do(m_sync_ticks);
  p.Do(m_syncing_suspended);
}

void FifoManager::DoStateRollbackCPU(PointerWrap& p)
{
  // Deterministic dual core. The CPU thread owns pp_read_ptr and write_ptr. Everything before
  // pp_read_ptr belongs to the video thread's part of the snapshot (it is captured once the video
  // thread has executed it), so only the bytes after it are kept: a command the preprocessor has
  // not seen complete yet.
  u32 tail = 0;
  if (!p.IsReadMode())
    tail = static_cast<u32>(m_video_buffer_write_ptr.load() - m_video_buffer_pp_read_ptr);
  p.Do(tail);
  if (p.IsReadMode())
  {
    if (tail > FIFO_SIZE)
    {
      p.SetVerifyMode();
      return;
    }
    // Applied by ApplyRollbackFifo on the video thread. Resetting the pointers here, on the CPU
    // thread, raced with the idle video thread (its loop still wakes up every 100 ms and runs the
    // FIFO whenever write_ptr > seen_ptr): between two of the stores it could run stale bytes and
    // pop aux data, and the next SyncGPU then moved a negative size (crash).
    m_rollback_fifo_tail.resize(tail);
    p.DoArray(m_rollback_fifo_tail.data(), tail);
    m_rollback_fifo_pending = true;
  }
  else
  {
    p.DoArray(m_video_buffer_pp_read_ptr, tail);
  }
  p.Do(m_sync_ticks);
  p.Do(m_syncing_suspended);
}

void FifoManager::ApplyRollbackFifo()
{
  if (!m_rollback_fifo_pending)
    return;
  m_rollback_fifo_pending = false;
  DropVideoThreadCaptures();
  const size_t tail = m_rollback_fifo_tail.size();
  std::memcpy(m_video_buffer, m_rollback_fifo_tail.data(), tail);
  m_fifo_aux_write_ptr = m_fifo_aux_data;
  m_fifo_aux_read_ptr = m_fifo_aux_data;
  m_video_buffer_read_ptr = m_video_buffer;
  m_video_buffer_pp_read_ptr = m_video_buffer;
  m_video_buffer_write_ptr = m_video_buffer + tail;
  m_video_buffer_seen_ptr = m_video_buffer;
  ResetGpuSyncState();
}

void FifoManager::QueueVideoThreadCapture(Common::MoveOnlyFunction<void(bool)> capture)
{
  {
    std::lock_guard lk(m_capture_mutex);
    m_captures.push_back({m_video_buffer_pp_read_ptr, std::move(capture)});
    m_captures_pending.store(true, std::memory_order_release);
  }
  m_gpu_mainloop.Wakeup();
}

void FifoManager::WaitForGpuThreadIdle()
{
  Rollback::FrameProfile::Scope wait_scope{
      [](u64 ns) { Rollback::FrameProfile::AddGpuWait(Rollback::FrameProfile::WAIT_IDLE, ns); }};
  m_gpu_mainloop.Wait();
}

void FifoManager::DropVideoThreadCaptures()
{
  std::deque<VideoThreadCapture> dropped;
  {
    std::lock_guard run_lk(m_capture_run_mutex);
    std::lock_guard lk(m_capture_mutex);
    dropped.swap(m_captures);
    m_captures_pending.store(false, std::memory_order_release);
  }
  for (auto& c : dropped)
    c.capture(false);
}

// Video thread, deterministic mode: run the captures whose position has been written, each after
// executing the commands before it.
void FifoManager::RunVideoThreadCaptures(const u8* write_ptr)
{
  while (true)
  {
    std::unique_lock run_lk(m_capture_run_mutex);
    VideoThreadCapture c;
    {
      std::lock_guard lk(m_capture_mutex);
      if (m_captures.empty())
      {
        m_captures_pending.store(false, std::memory_order_release);
        return;
      }
      // Positions are always written already by the time a capture is queued, but this
      // iteration may have read an older write_ptr; take it in the next one.
      if (m_captures.front().position > write_ptr)
        return;
      c = std::move(m_captures.front());
      m_captures.pop_front();
    }

    if (m_video_buffer_read_ptr < c.position)
    {
      m_video_buffer_read_ptr =
          OpcodeDecoder::RunFifo(DataReader(m_video_buffer_read_ptr, c.position), nullptr);
    }
    if (m_abort_for_rollback.load(std::memory_order_acquire))
    {
      c.capture(false);
      return;
    }
    if (m_video_buffer_read_ptr != c.position)
    {
      ERROR_LOG_FMT(VIDEO, "Video thread capture: stopped {} bytes from the capture position",
                    c.position - m_video_buffer_read_ptr);
    }
    // As AsyncRequests::PullEvents does before running a request.
    g_vertex_manager->Flush();
    c.capture(true);
  }
}

void FifoManager::PauseAndLock()
{
  // Deterministic dual core: SyncGPU's plain Wait does not let the UI thread run its messages. In
  // exclusive fullscreen (D3D) a focus change pauses from the UI thread (Host::SetRenderFocus)
  // while the video thread's Present sends a message to that same window and waits for it: both
  // hung for good (DR#950 on v0.1.75, 2026-10-15). Wait here first, yielding to the UI as below.
  if (m_system.IsDualCoreMode() && m_use_deterministic_gpu_thread)
    m_gpu_mainloop.WaitYield(std::chrono::milliseconds(100), Host_YieldToUI);

  SyncGPU(SyncGPUReason::Other);
  EmulatorState(false);

  if (!m_system.IsDualCoreMode() || m_use_deterministic_gpu_thread)
    return;

  m_gpu_mainloop.WaitYield(std::chrono::milliseconds(100), Host_YieldToUI);
}

void FifoManager::RestoreState(const bool was_running)
{
  if (was_running)
    EmulatorState(true);
}

void FifoManager::Init()
{
  if (!m_config_callback_id)
    m_config_callback_id = Config::AddConfigChangedCallback([this] { RefreshConfig(); });
  RefreshConfig();

  // Padded so that SIMD overreads in the vertex loader are safe
  m_video_buffer = static_cast<u8*>(Common::AllocateMemoryPages(FIFO_SIZE + 4));
  ResetVideoBuffer();
  if (m_system.IsDualCoreMode())
    m_gpu_mainloop.Prepare();
  m_sync_ticks.store(0);
  m_rollback_session_determinism = false;
}

void FifoManager::Shutdown()
{
  if (m_gpu_mainloop.IsRunning())
    PanicAlertFmt("FIFO shutting down while active");

  Common::FreeMemoryPages(m_video_buffer, FIFO_SIZE + 4);
  m_video_buffer = nullptr;
  m_video_buffer_write_ptr = nullptr;
  m_video_buffer_pp_read_ptr = nullptr;
  m_video_buffer_read_ptr = nullptr;
  m_video_buffer_seen_ptr = nullptr;
  m_fifo_aux_write_ptr = nullptr;
  m_fifo_aux_read_ptr = nullptr;
  DropVideoThreadCaptures();

  if (m_config_callback_id)
  {
    Config::RemoveConfigChangedCallback(*m_config_callback_id);
    m_config_callback_id = std::nullopt;
  }
}

// May be executed from any thread, even the graphics thread.
// Created to allow for self shutdown.
void FifoManager::ExitGpuLoop()
{
  auto& command_processor = m_system.GetCommandProcessor();
  auto& fifo = command_processor.GetFifo();

  // This should break the wait loop in CPU thread
  fifo.bFF_GPReadEnable.store(0, std::memory_order_relaxed);
  FlushGpu();

  // Terminate GPU thread loop
  m_emu_running_state.Set();
  m_gpu_mainloop.Stop(Common::BlockingLoop::StopMode::NonBlock);
  {
    std::lock_guard lk(m_read_seq_mutex);
    m_read_seq_cv.notify_all();
  }
}

void FifoManager::EmulatorState(bool running)
{
  m_emu_running_state.Set(running);
  if (running)
  {
    m_gpu_mainloop.Wakeup();
  }
  else
  {
    m_gpu_mainloop.AllowSleep();
    std::lock_guard lk(m_read_seq_mutex);
    m_read_seq_cv.notify_all();
  }
}

void FifoManager::SyncGPU(SyncGPUReason reason, bool may_move_read_ptr)
{
  if (m_use_deterministic_gpu_thread)
  {
    // RunGpuOnCpu publishes the write pointer chunk by chunk and wakes the GPU thread once, at the
    // end of its batch, and the GPU loop's busy wait runs the FIFO while still marked done. Without
    // a wake here, a sync inside a batch (wraparound, aux space) would return while the GPU thread
    // still reads the buffers it then moves.
    if (m_gpu_mainloop.IsRunning())
      m_gpu_mainloop.Wakeup();
    if (Rollback::PresentStats::PresentTraceEnabled() || Rollback::FrameProfile::Enabled())
    {
      const auto t0 = Clock::now();
      m_gpu_mainloop.Wait();
      const auto t1 = Clock::now();
      if (Rollback::PresentStats::PresentTraceEnabled())
      {
        Rollback::PresentStats::TraceCpuWaitForGpu(
            std::chrono::duration<double, std::milli>(t1 - t0).count());
      }
      Rollback::FrameProfile::AddGpuWait(
          static_cast<size_t>(reason),
          static_cast<u64>(std::chrono::duration_cast<std::chrono::nanoseconds>(t1 - t0).count()));
    }
    else
    {
      m_gpu_mainloop.Wait();
    }
    if (!m_gpu_mainloop.IsRunning())
      return;

    // Opportunistically reset FIFOs so we don't wrap around.
    if (may_move_read_ptr && m_fifo_aux_write_ptr != m_fifo_aux_read_ptr)
    {
      PanicAlertFmt("Aux FIFO not synced ({}, {})", fmt::ptr(m_fifo_aux_write_ptr),
                    fmt::ptr(m_fifo_aux_read_ptr));
    }

    const bool aux_empty = m_fifo_aux_write_ptr == m_fifo_aux_read_ptr;
    memmove(m_fifo_aux_data, m_fifo_aux_read_ptr, m_fifo_aux_write_ptr - m_fifo_aux_read_ptr);
    m_fifo_aux_write_ptr -= (m_fifo_aux_read_ptr - m_fifo_aux_data);
    m_fifo_aux_read_ptr = m_fifo_aux_data;
    if (aux_empty)
      OpcodeDecoder::DisplayListCacheOnGpuIdle();

    if (may_move_read_ptr)
    {
      u8* write_ptr = m_video_buffer_write_ptr;

      // Keep everything the GPU thread has not executed yet. Normally the Wait() above means it
      // has executed everything the CPU preprocessed (read_ptr == pp_read_ptr). But the GPU loop
      // does nothing while the emulator is paused (EmulatorState(false), e.g. after a CPU break
      // for frame advance, while the CPU still finishes its slice), and Wait() returns anyway.
      // Moving from pp_read_ptr then dropped the preprocessed-but-unexecuted commands, the GPU
      // thread resumed in the middle of the stream, and it crashed on garbage (e.g. an indexed XF
      // load writing out of bounds in VertexShaderManager::SetConstants).
      u8* const keep_from = std::min(m_video_buffer_read_ptr, m_video_buffer_pp_read_ptr);
      const bool unexecuted = m_video_buffer_read_ptr < m_video_buffer_pp_read_ptr;
      if (unexecuted)
      {
        INFO_LOG_FMT(VIDEO, "SyncGPU: keeping {} preprocessed bytes the paused GPU thread has not run",
                     m_video_buffer_pp_read_ptr - m_video_buffer_read_ptr);
      }

      // what's left over in the buffer
      size_t size = write_ptr - keep_from;
      const size_t pp_offset = m_video_buffer_pp_read_ptr - keep_from;

      memmove(m_video_buffer, keep_from, size);
      {
        // Captures still queued (the paused case above) move with their commands.
        std::lock_guard lk(m_capture_mutex);
        for (auto& c : m_captures)
          c.position = m_video_buffer + (c.position - keep_from);
      }
      // This change always decreases the pointers.  We write seen_ptr
      // after write_ptr here, and read it before in RunGpuLoop, so
      // 'write_ptr > seen_ptr' there cannot become spuriously true.
      m_video_buffer_write_ptr = write_ptr = m_video_buffer + size;
      m_video_buffer_pp_read_ptr = m_video_buffer + pp_offset;
      m_video_buffer_read_ptr = m_video_buffer;
      // With unexecuted commands left, make the GPU thread run them when it resumes.
      m_video_buffer_seen_ptr = unexecuted ? m_video_buffer : write_ptr;
    }
  }
}

void FifoManager::PushFifoAuxBuffer(const void* ptr, size_t size)
{
  if (size > (size_t)(m_fifo_aux_data + AUX_FIFO_SIZE - m_fifo_aux_write_ptr))
  {
    SyncGPU(SyncGPUReason::AuxSpace, /* may_move_read_ptr */ false);
    if (!m_gpu_mainloop.IsRunning())
    {
      // GPU is shutting down
      return;
    }
    if (size > (size_t)(m_fifo_aux_data + AUX_FIFO_SIZE - m_fifo_aux_write_ptr))
    {
      // That will sync us up to the last 32 bytes, so this short region
      // of FIFO would have to point to a 2MB display list or something.
      PanicAlertFmt("Absurdly large aux buffer");
      return;
    }
  }
  // A display list at an address outside guest RAM (seen in resimulated frames of gameplay-only
  // rollback, whose render state is not rolled back) is queued as zeroes (GX NOPs) instead of
  // crashing the CPU thread; the non-deterministic path skips such a list the same way.
  if (ptr)
    memcpy(m_fifo_aux_write_ptr, ptr, size);
  else
    memset(m_fifo_aux_write_ptr, 0, size);
  m_fifo_aux_write_ptr += size;
}

void* FifoManager::PopFifoAuxBuffer(size_t size)
{
  void* ret = m_fifo_aux_read_ptr;
  m_fifo_aux_read_ptr += size;
  return ret;
}

// Description: RunGpuLoop() sends data through this function.
void FifoManager::ReadDataFromFifo(u32 read_ptr)
{
  if (GPFifo::GATHER_PIPE_SIZE >
      static_cast<size_t>(m_video_buffer + FIFO_SIZE - m_video_buffer_write_ptr))
  {
    const size_t existing_len = m_video_buffer_write_ptr - m_video_buffer_read_ptr;
    if (GPFifo::GATHER_PIPE_SIZE > static_cast<size_t>(FIFO_SIZE - existing_len))
    {
      PanicAlertFmt("FIFO out of bounds (existing {} + new {} > {})", existing_len,
                    GPFifo::GATHER_PIPE_SIZE, FIFO_SIZE);
      return;
    }
    memmove(m_video_buffer, m_video_buffer_read_ptr, existing_len);
    m_video_buffer_write_ptr = m_video_buffer + existing_len;
    m_video_buffer_read_ptr = m_video_buffer;
  }
  // Copy new video instructions to m_video_buffer for future use in rendering the new picture
  auto& memory = m_system.GetMemory();
  memory.CopyFromEmu(m_video_buffer_write_ptr, read_ptr, GPFifo::GATHER_PIPE_SIZE);
  m_video_buffer_write_ptr += GPFifo::GATHER_PIPE_SIZE;
}

// The deterministic_gpu_thread version.
void FifoManager::ReadDataFromFifoOnCPU(u32 read_ptr)
{
  u8* write_ptr = m_video_buffer_write_ptr;
  if (GPFifo::GATHER_PIPE_SIZE > static_cast<size_t>(m_video_buffer + FIFO_SIZE - write_ptr))
  {
    // We can't wrap around while the GPU is working on the data.
    // This should be very rare due to the reset in SyncGPU.
    SyncGPU(SyncGPUReason::Wraparound);
    if (!m_gpu_mainloop.IsRunning())
    {
      // GPU is shutting down, so the next asserts may fail
      return;
    }

    // While the emulator is paused the GPU thread may not have run everything preprocessed yet;
    // SyncGPU keeps that data, so count it from read_ptr.
    if (m_video_buffer_pp_read_ptr < m_video_buffer_read_ptr)
    {
      PanicAlertFmt("Desynced read pointers");
      return;
    }
    write_ptr = m_video_buffer_write_ptr;
    const size_t existing_len = write_ptr - m_video_buffer_read_ptr;
    if (GPFifo::GATHER_PIPE_SIZE > static_cast<size_t>(FIFO_SIZE - existing_len))
    {
      PanicAlertFmt("FIFO out of bounds (existing {} + new {} > {})", existing_len,
                    GPFifo::GATHER_PIPE_SIZE, FIFO_SIZE);
      return;
    }
  }
  auto& memory = m_system.GetMemory();
  memory.CopyFromEmu(m_video_buffer_write_ptr, read_ptr, GPFifo::GATHER_PIPE_SIZE);
  m_video_buffer_pp_read_ptr = OpcodeDecoder::RunFifo<true>(
      DataReader(m_video_buffer_pp_read_ptr, write_ptr + GPFifo::GATHER_PIPE_SIZE), nullptr);
  // This would have to be locked if the GPU thread didn't spin.
  m_video_buffer_write_ptr = write_ptr + GPFifo::GATHER_PIPE_SIZE;
}

void FifoManager::ResetVideoBuffer()
{
  m_video_buffer_read_ptr = m_video_buffer;
  m_video_buffer_write_ptr = m_video_buffer;
  m_video_buffer_seen_ptr = m_video_buffer;
  m_video_buffer_pp_read_ptr = m_video_buffer;
  m_fifo_aux_write_ptr = m_fifo_aux_data;
  m_fifo_aux_read_ptr = m_fifo_aux_data;
  ResetGpuSyncState();
}

void FifoManager::ResetGpuSyncState()
{
  m_pp_sync_seq = 0;
  m_pp_last_flush_seq = 0;
  m_pp_pending_sync_seq = 0;
  m_pp_dirty = false;
  m_gpu_sync_seq_local = 0;
  m_gpu_sync_seq.store(0, std::memory_order_release);
}

void FifoManager::OnPreprocessSyncBP(bool flushes_always, bool raises_sync, bool in_display_list)
{
  if (!m_use_deterministic_gpu_thread)
    return;
  ++m_pp_sync_seq;
  // A draw done or token with no RAM-reading command since the last sync BP (e.g. right after an
  // EFB->XFB copy in SoulCalibur II / Tatsunoko vs. Capcom) has nothing left to flush: waiting for
  // m_pp_last_flush_seq lets the CPU pass once the copy has flushed, without waiting behind the
  // GPU's Present() sleep/swap. Inside a display list stay conservative because cached display
  // lists do not replay draws between BPs.
  if (flushes_always || m_pp_dirty || in_display_list)
  {
    m_pp_last_flush_seq = m_pp_sync_seq;
    m_pp_dirty = false;
  }
  if (raises_sync)
    m_pp_pending_sync_seq = std::max(m_pp_pending_sync_seq, m_pp_last_flush_seq);
}

void FifoManager::OnGpuSyncBP()
{
  if (m_use_deterministic_gpu_thread)
    PublishGpuReadSeq(++m_gpu_sync_seq_local);
}

void FifoManager::PublishGpuReadSeq(u64 seq)
{
  if (seq > m_gpu_sync_seq.load(std::memory_order_relaxed))
    m_gpu_sync_seq.store(seq, std::memory_order_seq_cst);
  if (m_read_seq_waiting.load(std::memory_order_seq_cst))
  {
    std::lock_guard lk(m_read_seq_mutex);
    m_read_seq_cv.notify_all();
  }
}

void FifoManager::PublishGpuReadSeqAhead()
{
  if (m_use_deterministic_gpu_thread)
    PublishGpuReadSeq(m_gpu_sync_seq_local + 1);
}

void FifoManager::WaitForGpuReads()
{
  if (!m_use_deterministic_gpu_thread)
    return;
  const u64 target = m_pp_pending_sync_seq;
  if (m_gpu_sync_seq.load(std::memory_order_acquire) >= target)
    return;
  if (!m_gpu_mainloop.IsRunning() || !m_emu_running_state.IsSet())
    return;
  const bool trace =
      Rollback::PresentStats::PresentTraceEnabled() || Rollback::FrameProfile::Enabled();
  const auto t0 = trace ? Clock::now() : TimePoint{};
  m_gpu_mainloop.Wakeup();
  {
    std::unique_lock lk(m_read_seq_mutex);
    m_read_seq_waiting.store(true, std::memory_order_seq_cst);
    // This load and the store above pair with PublishGpuReadSeq (it stores the sequence, then loads
    // m_read_seq_waiting): one of the two threads must see the other's store, or the GPU thread
    // wakes nobody and both threads wait for good. That takes a seq_cst load: an acquire load is an
    // ldapr on Apple's CPUs, which may run before the store above (bug report #1059).
    m_read_seq_cv.wait(lk, [&] {
      return m_gpu_sync_seq.load(std::memory_order_seq_cst) >= target ||
             !m_gpu_mainloop.IsRunning() || !m_emu_running_state.IsSet();
    });
    m_read_seq_waiting.store(false, std::memory_order_relaxed);
  }
  if (trace)
  {
    const auto t1 = Clock::now();
    if (Rollback::PresentStats::PresentTraceEnabled())
    {
      Rollback::PresentStats::TraceCpuWaitForGpu(
          std::chrono::duration<double, std::milli>(t1 - t0).count());
    }
    Rollback::FrameProfile::AddGpuWait(
        static_cast<size_t>(SyncGPUReason::Other),
        static_cast<u64>(std::chrono::duration_cast<std::chrono::nanoseconds>(t1 - t0).count()));
  }
}

u64 FifoManager::SyncGPUForRollbackLoad()
{
  if (!m_system.IsDualCoreMode())
    return 0;
  if (!m_use_deterministic_gpu_thread || !m_emu_running_state.IsSet())
    return Rollback::RollbackManager::SyncGPUForDoState(m_system);

  const auto t0 = Clock::now();
  m_abort_for_rollback.store(true, std::memory_order_release);
  if (m_gpu_mainloop.IsRunning())
    m_gpu_mainloop.Wakeup();  // as in SyncGPU
  m_gpu_mainloop.Wait();
  DropVideoThreadCaptures();
  const auto t1 = Clock::now();
  const u64 ns =
      static_cast<u64>(std::chrono::duration_cast<std::chrono::nanoseconds>(t1 - t0).count());
  if (Rollback::PresentStats::PresentTraceEnabled())
    Rollback::PresentStats::TraceCpuWaitForGpu(ns / 1e6);
  Rollback::FrameProfile::AddGpuWait(static_cast<size_t>(SyncGPUReason::Other), ns);

  if (m_gpu_mainloop.IsRunning())
  {
    m_fifo_aux_write_ptr = m_fifo_aux_data;
    m_fifo_aux_read_ptr = m_fifo_aux_data;
    OpcodeDecoder::DisplayListCacheOnGpuIdle();
    Rollback::PresentStats::ClearPendingCopyDecisions();
    m_video_buffer_read_ptr = m_video_buffer;
    m_video_buffer_pp_read_ptr = m_video_buffer;
    m_video_buffer_write_ptr = m_video_buffer;
    m_video_buffer_seen_ptr = m_video_buffer;
    ResetGpuSyncState();
  }
  m_abort_for_rollback.store(false, std::memory_order_release);
  return ns / 1000;
}

// Description: Main FIFO update loop
// Purpose: Keep the Core HW updated about the CPU-GPU distance
void FifoManager::RunGpuLoop()
{
  m_gpu_mainloop.Run(
      [this] {
        // Run events from the CPU thread.
        AsyncRequests::GetInstance()->PullEvents();

        // Do nothing while paused
        if (!m_emu_running_state.IsSet())
          return;

        if (m_use_deterministic_gpu_thread)
        {
          // All the fifo/CP stuff is on the CPU.  We just need to run the opcode decoder.
          u8* seen_ptr = m_video_buffer_seen_ptr;
          u8* write_ptr = m_video_buffer_write_ptr;
          // Rollback snapshot captures, at their command positions. A capture queued after the
          // load of write_ptr above is either at or before it, or waits for the next iteration.
          if (m_captures_pending.load(std::memory_order_acquire))
            RunVideoThreadCaptures(write_ptr);
          // A rollback load drops the rest (SyncGPUForRollbackLoad).
          if (m_abort_for_rollback.load(std::memory_order_acquire))
          {
            if (g_vertex_manager)
              g_vertex_manager->Flush();
            m_video_buffer_seen_ptr = write_ptr;
            return;
          }
          // See comment in SyncGPU
          if (write_ptr > seen_ptr)
          {
            Rollback::FrameProfile::Scope busy_scope{Rollback::FrameProfile::AddGpuBusy};
            m_video_buffer_read_ptr =
                OpcodeDecoder::RunFifo(DataReader(m_video_buffer_read_ptr, write_ptr), nullptr);
            m_video_buffer_seen_ptr = write_ptr;
            if (m_abort_for_rollback.load(std::memory_order_acquire) && g_vertex_manager)
              g_vertex_manager->Flush();
          }
        }
        else
        {
          auto& command_processor = m_system.GetCommandProcessor();
          auto& fifo = command_processor.GetFifo();
          command_processor.SetCPStatusFromGPU();

          // check if we are able to run this buffer
          while (!command_processor.IsInterruptWaiting() &&
                 fifo.bFF_GPReadEnable.load(std::memory_order_relaxed) &&
                 fifo.CPReadWriteDistance.load(std::memory_order_relaxed) &&
                 !AtBreakpoint(m_system))
          {
            if (m_config_sync_gpu && m_sync_ticks.load() < m_config_sync_gpu_min_distance)
              break;

            u32 cyclesExecuted = 0;
            u32 readPtr = fifo.CPReadPointer.load(std::memory_order_relaxed);
            ReadDataFromFifo(readPtr);

            if (readPtr == fifo.CPEnd.load(std::memory_order_relaxed))
              readPtr = fifo.CPBase.load(std::memory_order_relaxed);
            else
              readPtr += GPFifo::GATHER_PIPE_SIZE;

            const s32 distance =
                static_cast<s32>(fifo.CPReadWriteDistance.load(std::memory_order_relaxed)) -
                GPFifo::GATHER_PIPE_SIZE;
            ASSERT_MSG(COMMANDPROCESSOR, distance >= 0,
                       "Negative fifo.CPReadWriteDistance = {} in FIFO Loop !\nThat can produce "
                       "instability in the game. Please report it.",
                       distance);

            u8* write_ptr = m_video_buffer_write_ptr;
            m_video_buffer_read_ptr = OpcodeDecoder::RunFifo(
                DataReader(m_video_buffer_read_ptr, write_ptr), &cyclesExecuted);

            fifo.CPReadPointer.store(readPtr, std::memory_order_relaxed);
            fifo.CPReadWriteDistance.fetch_sub(GPFifo::GATHER_PIPE_SIZE, std::memory_order_seq_cst);
            if ((write_ptr - m_video_buffer_read_ptr) == 0)
            {
              fifo.SafeCPReadPointer.store(fifo.CPReadPointer.load(std::memory_order_relaxed),
                                           std::memory_order_relaxed);
            }

            command_processor.SetCPStatusFromGPU();

            if (m_config_sync_gpu)
            {
              cyclesExecuted = (int)(cyclesExecuted / m_config_sync_gpu_overclock);
              int old = m_sync_ticks.fetch_sub(cyclesExecuted);
              if (old >= m_config_sync_gpu_max_distance &&
                  old - (int)cyclesExecuted < m_config_sync_gpu_max_distance)
              {
                m_sync_wakeup_event.Set();
              }
            }

            // This call is pretty important in DualCore mode and must be called in the FIFO Loop.
            // If we don't, s_swapRequested or s_efbAccessRequested won't be set to false
            // leading the CPU thread to wait in Video_OutputXFB or Video_AccessEFB thus slowing
            // things down.
            AsyncRequests::GetInstance()->PullEvents();
          }

          // fast skip remaining GPU time if fifo is empty
          if (m_sync_ticks.load() > 0)
          {
            int old = m_sync_ticks.exchange(0);
            if (old >= m_config_sync_gpu_max_distance)
              m_sync_wakeup_event.Set();
          }

          // The fifo is empty and it's unlikely we will get any more work in the near future.
          // Make sure VertexManager finishes drawing any primitives it has stored in it's buffer.
          g_vertex_manager->Flush();
          g_framebuffer_manager->RefreshPeekCache();
        }
      },
      100);
}

void FifoManager::FlushGpu()
{
  if (!m_system.IsDualCoreMode() || m_use_deterministic_gpu_thread)
    return;

  Rollback::FrameProfile::Scope wait_scope{
      [](u64 ns) { Rollback::FrameProfile::AddGpuWait(Rollback::FrameProfile::WAIT_FLUSH, ns); }};
  m_gpu_mainloop.Wait();
}

void FifoManager::WakeGpuThread()
{
  if (m_system.IsDualCoreMode())
    m_gpu_mainloop.Wakeup();
}

void FifoManager::GpuMaySleep()
{
  m_gpu_mainloop.AllowSleep();
}

bool AtBreakpoint(Core::System& system)
{
  auto& command_processor = system.GetCommandProcessor();
  const auto& fifo = command_processor.GetFifo();
  return fifo.bFF_BPEnable.load(std::memory_order_relaxed) &&
         (fifo.CPReadPointer.load(std::memory_order_relaxed) ==
          fifo.CPBreakpoint.load(std::memory_order_relaxed));
}

void FifoManager::RunGpu()
{
  const bool is_dual_core = m_system.IsDualCoreMode();

  // wake up GPU thread
  if (is_dual_core && !m_use_deterministic_gpu_thread)
  {
    m_gpu_mainloop.Wakeup();
  }

  // if the sync GPU callback is suspended, wake it up.
  if (!is_dual_core || m_use_deterministic_gpu_thread || m_config_sync_gpu)
  {
    if (m_syncing_suspended)
    {
      m_syncing_suspended = false;
      m_system.GetCoreTiming().ScheduleEvent(GPU_TIME_SLOT_SIZE, m_event_sync_gpu,
                                             GPU_TIME_SLOT_SIZE);
    }
  }
}

int FifoManager::RunGpuOnCpu(int ticks)
{
  auto& command_processor = m_system.GetCommandProcessor();
  auto& fifo = command_processor.GetFifo();
  bool reset_simd_state = false;
  int available_ticks = int(ticks * m_config_sync_gpu_overclock) + m_sync_ticks.load();
  if (m_use_deterministic_gpu_thread)
  {
    auto& memory = m_system.GetMemory();
    bool pushed_any = false;
    while (fifo.bFF_GPReadEnable.load(std::memory_order_relaxed) &&
           fifo.CPReadWriteDistance.load(std::memory_order_relaxed) && !AtBreakpoint(m_system) &&
           available_ticks >= 0)
    {
      const u32 read_ptr = fifo.CPReadPointer.load(std::memory_order_relaxed);
      const u32 cp_end = fifo.CPEnd.load(std::memory_order_relaxed);
      const u32 cp_base = fifo.CPBase.load(std::memory_order_relaxed);
      const u32 dist = fifo.CPReadWriteDistance.load(std::memory_order_relaxed);
      const bool bp_enabled = fifo.bFF_BPEnable.load(std::memory_order_relaxed);
      const u32 bp = fifo.CPBreakpoint.load(std::memory_order_relaxed);

      u8* write_ptr = m_video_buffer_write_ptr;
      if (GPFifo::GATHER_PIPE_SIZE > static_cast<size_t>(m_video_buffer + FIFO_SIZE - write_ptr))
      {
        SyncGPU(SyncGPUReason::Wraparound);
        if (!m_gpu_mainloop.IsRunning())
          break;
        if (m_video_buffer_pp_read_ptr < m_video_buffer_read_ptr)
        {
          PanicAlertFmt("Desynced read pointers");
          break;
        }
        write_ptr = m_video_buffer_write_ptr;
        const size_t existing_len = write_ptr - m_video_buffer_read_ptr;
        if (GPFifo::GATHER_PIPE_SIZE > static_cast<size_t>(FIFO_SIZE - existing_len))
        {
          PanicAlertFmt("FIFO out of bounds (existing {} + new {} > {})", existing_len,
                        GPFifo::GATHER_PIPE_SIZE, FIFO_SIZE);
          break;
        }
      }

      // Copy the largest contiguous span of 32-byte gather-pipe chunks in one CopyFromEmu and
      // update CP pointers + wake the GPU thread once per batch instead of per 32 bytes.
      constexpr u32 CHUNK = GPFifo::GATHER_PIPE_SIZE;
      u32 max_bytes = dist & ~(CHUNK - 1);
      if (max_bytes < CHUNK)
        max_bytes = CHUNK;
      const bool aligned_to_end =
          read_ptr <= cp_end && ((cp_end - read_ptr) & (CHUNK - 1)) == 0;
      const u32 to_wrap = aligned_to_end ? (cp_end - read_ptr) + CHUNK : CHUNK;
      max_bytes = std::min(max_bytes, to_wrap);
      if (bp_enabled && bp > read_ptr && ((bp - read_ptr) & (CHUNK - 1)) == 0)
        max_bytes = std::min(max_bytes, bp - read_ptr);
      const size_t buf_avail =
          static_cast<size_t>(m_video_buffer + FIFO_SIZE - write_ptr) & ~static_cast<size_t>(CHUNK - 1);
      max_bytes = static_cast<u32>(std::min<size_t>(max_bytes, buf_avail));
      if (max_bytes < CHUNK)
        max_bytes = CHUNK;

      memory.CopyFromEmu(write_ptr, read_ptr, max_bytes);
      m_video_buffer_pp_read_ptr = OpcodeDecoder::RunFifoPreprocessChunks(
          m_video_buffer_pp_read_ptr, write_ptr, max_bytes, m_video_buffer_write_ptr);

      const u32 next_read_ptr =
          (aligned_to_end && max_bytes == to_wrap) ? cp_base : read_ptr + max_bytes;
      fifo.CPReadPointer.store(next_read_ptr, std::memory_order_relaxed);
      // Only this thread moves the pointers here (CommandProcessorManager::GatherPipeBursted).
      fifo.CPReadWriteDistance.store(
          fifo.CPReadWriteDistance.load(std::memory_order_relaxed) - max_bytes,
          std::memory_order_relaxed);
      fifo.SafeCPReadPointer.store(next_read_ptr, std::memory_order_relaxed);
      pushed_any = true;
      if (m_sync_after_preprocess)
      {
        // An EFB copy to RAM in this batch (SessionEFBCopiesToRAM): the video thread runs up to
        // it now, as main did after its 32-byte chunk. SyncGPU wakes the GPU thread first.
        m_sync_after_preprocess = false;
        SyncGPU(SyncGPUReason::Other);
      }
    }
    if (pushed_any)
      m_gpu_mainloop.Wakeup();
  }
  else
  {
    while (fifo.bFF_GPReadEnable.load(std::memory_order_relaxed) &&
           fifo.CPReadWriteDistance.load(std::memory_order_relaxed) && !AtBreakpoint(m_system) &&
           available_ticks >= 0)
    {
      if (!reset_simd_state)
      {
        Common::FPU::SaveSIMDState();
        Common::FPU::LoadDefaultSIMDState();
        reset_simd_state = true;
      }
      ReadDataFromFifo(fifo.CPReadPointer.load(std::memory_order_relaxed));
      u32 cycles = 0;
      m_video_buffer_read_ptr = OpcodeDecoder::RunFifo(
          DataReader(m_video_buffer_read_ptr, m_video_buffer_write_ptr), &cycles);
      available_ticks -= cycles;

      if (fifo.CPReadPointer.load(std::memory_order_relaxed) ==
          fifo.CPEnd.load(std::memory_order_relaxed))
      {
        fifo.CPReadPointer.store(fifo.CPBase.load(std::memory_order_relaxed),
                                 std::memory_order_relaxed);
      }
      else
      {
        fifo.CPReadPointer.fetch_add(GPFifo::GATHER_PIPE_SIZE, std::memory_order_relaxed);
      }

      fifo.CPReadWriteDistance.fetch_sub(GPFifo::GATHER_PIPE_SIZE, std::memory_order_relaxed);
      // In dual core the game reads the read pointer and the read-write distance from
      // SafeCPReadPointer, which only the non-deterministic GPU loop moved, so with the
      // deterministic GPU thread (every rollback session) the GPU never seemed to read anything.
      // Super Monkey Ball 2, which switches between two GP FIFOs and waits for the GPU through them,
      // waited forever ("GP WAIT Timeout"), reset its FIFOs and handed the GPU garbage, and both
      // machines crashed in LoadIndexedXF. The bytes up to CPReadPointer are already copied to the
      // video buffer, so the guest may reuse them.
      // In single core too, where the game reads CPReadPointer and nothing reads this one: it is in
      // the savestate, so a single-core player's stale copy differed from a dual-core player's in
      // the machine image's digest, and that player never vouched for the dual-core host's image
      // (bug report #200, "player 2 does not vouch for this machine"); a dual-core joiner of a
      // single-core host also got the stale pointer as the GPU's read pointer.
      fifo.SafeCPReadPointer.store(fifo.CPReadPointer.load(std::memory_order_relaxed),
                                   std::memory_order_relaxed);
    }
  }

  command_processor.SetCPStatusFromGPU();

  if (reset_simd_state)
  {
    Common::FPU::LoadSIMDState();
  }

  // Discard all available ticks as there is nothing to do any more.
  m_sync_ticks.store(std::min(available_ticks, 0));

  // If the GPU is idle, drop the handler.
  if (available_ticks >= 0)
    return -1;

  // Always wait at least for GPU_TIME_SLOT_SIZE cycles.
  return -available_ticks + GPU_TIME_SLOT_SIZE;
}

void FifoManager::UpdateWantDeterminism(bool want)
{
  // We are paused (or not running at all yet), so
  // it should be safe to change this.
  m_want_determinism = want;
  bool gpu_thread = false;
  switch (Config::GetGPUDeterminismMode())
  {
  case Config::GPUDeterminismMode::Auto:
    gpu_thread = want || m_rollback_session_determinism;
    break;
  case Config::GPUDeterminismMode::Disabled:
    gpu_thread = false;
    break;
  case Config::GPUDeterminismMode::FakeCompletion:
    gpu_thread = true;
    break;
  }

  gpu_thread = gpu_thread && m_system.IsDualCoreMode();
  NOTICE_LOG_FMT(VIDEO, "GPU determinism mode \"{}\", want determinism {}: deterministic GPU thread {}",
                 Config::Get(Config::MAIN_GPU_DETERMINISM_MODE), want, gpu_thread);

  if (m_use_deterministic_gpu_thread != gpu_thread)
  {
    m_use_deterministic_gpu_thread = gpu_thread;
    if (gpu_thread)
    {
      // These haven't been updated in non-deterministic mode.
      m_video_buffer_seen_ptr = m_video_buffer_pp_read_ptr = m_video_buffer_read_ptr;
      ResetGpuSyncState();
      CopyPreprocessCPStateFromMain();
      VertexLoaderManager::MarkAllDirty();
    }
  }
}

void FifoManager::SetRollbackSessionDeterminism(bool active)
{
  if (m_rollback_session_determinism == active)
    return;
  m_rollback_session_determinism = active;
  if (!m_system.IsDualCoreMode())
  {
    UpdateWantDeterminism(m_want_determinism);  // no GPU thread: stays off
    return;
  }
  // The GPU thread must be idle before the FIFO changes hands (UpdateWantDeterminism assumes a
  // paused emulator). On the CPU thread nothing new is written meanwhile: SyncGPU waits for the
  // deterministic GPU thread to execute what was preprocessed, FlushGpu for the free-running one
  // to work through the emulated FIFO (it may stop early at a pending CP interrupt or breakpoint;
  // the rest stays between CPReadPointer and CPWritePointer, and a partial command in the video
  // buffer, which the CPU-side path picks up as on upstream's switch when a movie starts).
  SyncGPU(SyncGPUReason::Other);
  FlushGpu();
  // Then pause the loop as PauseAndLock does: a wakeup from another thread (AsyncRequests) now
  // runs nothing, and a run already in progress has finished, before the mode flips.
  const bool was_running = m_emu_running_state.IsSet();
  EmulatorState(false);
  m_gpu_mainloop.Wait();
  UpdateWantDeterminism(m_want_determinism);
  if (was_running)
    EmulatorState(true);
}

/* This function checks the emulated CPU - GPU distance and may wake up the GPU,
 * or block the CPU if required. It should be called by the CPU thread regularly.
 * @ticks The gone emulated CPU time.
 * @return A good time to call WaitForGpuThread() next.
 */
int FifoManager::WaitForGpuThread(int ticks)
{
  int old = m_sync_ticks.fetch_add(ticks);
  int now = old + ticks;

  // GPU is idle, so stop polling.
  if (old >= 0 && m_gpu_mainloop.IsDone())
    return -1;

  // Wakeup GPU
  if (old < m_config_sync_gpu_min_distance && now >= m_config_sync_gpu_min_distance)
    RunGpu();

  // If the GPU is still sleeping, wait for a longer time
  if (now < m_config_sync_gpu_min_distance)
    return GPU_TIME_SLOT_SIZE + m_config_sync_gpu_min_distance - now;

  // Wait for GPU
  if (now >= m_config_sync_gpu_max_distance)
    m_sync_wakeup_event.Wait();

  return GPU_TIME_SLOT_SIZE;
}

void FifoManager::SyncGPUCallback(Core::System& system, u64 ticks, s64 cyclesLate)
{
  ticks += cyclesLate;
  int next = -1;

  auto& fifo = system.GetFifo();
  if (!system.IsDualCoreMode() || fifo.m_use_deterministic_gpu_thread)
  {
    next = fifo.RunGpuOnCpu(int(ticks));
  }
  else if (fifo.m_config_sync_gpu)
  {
    next = fifo.WaitForGpuThread(int(ticks));
  }

  fifo.m_syncing_suspended = next < 0;
  if (!fifo.m_syncing_suspended)
    system.GetCoreTiming().ScheduleEvent(next, fifo.m_event_sync_gpu, next);
}

void FifoManager::RunGpuAtLoopTop()
{
  if (m_system.IsDualCoreMode() && !m_use_deterministic_gpu_thread)
    return;
  // Single core runs the commands within a tick budget (the CPU's ticks since the last slot, less
  // the GPU's debt); here every command written so far runs, as the deterministic GPU thread's
  // preprocessing does. (How a GPU's time is charged is not part of a match's checksums: single-core
  // and dual-core players have always charged it differently.)
  if (!m_system.IsDualCoreMode())
    m_sync_ticks.store(std::max(m_sync_ticks.load(), 0));
  const int next = RunGpuOnCpu(m_system.IsDualCoreMode() ? GPU_TIME_SLOT_SIZE : (1 << 24));
  // (As SyncGPUCallback: work left over, or a suspended sync, gets a slot.)
  if (next >= 0 && m_syncing_suspended)
  {
    m_syncing_suspended = false;
    m_system.GetCoreTiming().ScheduleEvent(next, m_event_sync_gpu, next);
  }
}

void FifoManager::SyncGPUForRegisterAccess()
{
  SyncGPU(SyncGPUReason::Other);

  if (!m_system.IsDualCoreMode() || m_use_deterministic_gpu_thread)
    RunGpuOnCpu(GPU_TIME_SLOT_SIZE);
  else if (m_config_sync_gpu)
    WaitForGpuThread(GPU_TIME_SLOT_SIZE);
}

// Initialize GPU - CPU thread syncing, this gives us a deterministic way to start the GPU thread.
void FifoManager::Prepare()
{
  m_event_sync_gpu = m_system.GetCoreTiming().RegisterEvent("SyncGPUCallback", SyncGPUCallback);
  m_syncing_suspended = true;
}
}  // namespace Fifo
