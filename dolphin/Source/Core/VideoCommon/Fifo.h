// Copyright 2008 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#pragma once

#include <atomic>
#include <condition_variable>
#include <cstddef>
#include <deque>
#include <mutex>
#include <optional>
#include <vector>

#include "Common/BlockingLoop.h"
#include "Common/CommonTypes.h"
#include "Common/Config/Config.h"
#include "Common/Event.h"
#include "Common/Flag.h"
#include "Common/Functional.h"

class PointerWrap;

namespace Core
{
class System;
}
namespace CoreTiming
{
struct EventType;
}

namespace Fifo
{
// Used for diagnostics.
enum class SyncGPUReason
{
  Other,
  Wraparound,
  EFBPoke,
  PerfQuery,
  BBox,
  Swap,
  AuxSpace,
};

class FifoManager final
{
public:
  explicit FifoManager(Core::System& system);
  FifoManager(const FifoManager& other) = delete;
  FifoManager(FifoManager&& other) = delete;
  FifoManager& operator=(const FifoManager& other) = delete;
  FifoManager& operator=(FifoManager&& other) = delete;
  ~FifoManager();

  void Init();
  void Shutdown();
  void Prepare();  // Must be called from the CPU thread.
  void DoState(PointerWrap& f);
  void PauseAndLock();
  void RestoreState(bool was_running);
  void UpdateWantDeterminism(bool want);
  // Brawl Online: while a gameplay rollback session runs, GPUDeterminismMode "auto" uses the
  // deterministic GPU thread (as it does for netplay and movies). CPU thread only, between frames.
  void SetRollbackSessionDeterminism(bool active);
  bool UseDeterministicGPUThread() const { return m_use_deterministic_gpu_thread; }
  bool UseSyncGPU() const { return m_config_sync_gpu; }

  // In deterministic GPU thread mode this waits for the GPU to be done with pending work.
  void SyncGPU(SyncGPUReason reason, bool may_move_read_ptr = true);
  // The deterministic GPU thread: once the CPU thread has preprocessed the FIFO data at hand, it
  // waits for the video thread to run it (an EFB copy a session writes to guest RAM; CPU thread).
  void SyncAfterPreprocess() { m_sync_after_preprocess = true; }

  // Deterministic dual core, CPU thread: waits until the GPU thread has reached the sync point
  // recorded by the latest preprocessed draw done or token (m_pp_pending_sync_seq), without
  // blocking behind Presenter's present sleep or commands preprocessed after that sync. Used by
  // PixelEngine draw sync in whole-machine sessions so the game can safely reuse vertex/texture
  // buffers (bug #151) without stalling behind present pacing.
  void WaitForGpuReads();
  // Deterministic dual core, CPU thread (preprocess): notes a command that reads guest RAM
  // (primitive/display list, indexed XF load, TLUT load, TMEM preload) since the last sync BP.
  void NotePreprocessRead() { m_pp_dirty = true; }
  // Deterministic dual core, CPU thread (preprocess): records one of the four sync BPs
  // (BPMEM_TRIGGER_EFB_COPY, BPMEM_SETDRAWDONE, BPMEM_PE_TOKEN_ID, BPMEM_PE_TOKEN_INT_ID) that
  // run 1-for-1 with OnGpuSyncBP() on the GPU thread.
  void OnPreprocessSyncBP(bool flushes_always, bool raises_sync, bool in_display_list);
  // Deterministic dual core, GPU thread (LoadBPReg): publishes completion of one of the four
  // sync BPs.
  void OnGpuSyncBP();
  // GPU thread, right before Present's hold sleep / swap: publishes that the EFB->XFB copy in
  // progress has already finished reading guest RAM (its commands are done; only the present
  // sleep and swap remain).
  void PublishGpuReadSeqAhead();

  // Deterministic dual core, CPU thread: aborts unexecuted GPU commands from the rolled-back
  // timeline when the target snapshot's video state is already captured, then resets the video and
  // aux FIFOs before LoadFromBuffer + RestoreVideoState. Returns microseconds spent waiting.
  u64 SyncGPUForRollbackLoad();
  bool AbortForRollback() const { return m_abort_for_rollback.load(std::memory_order_relaxed); }


  // In single core mode, this runs the GPU for a single slice.
  // In dual core mode, this synchronizes with the GPU thread.
  void SyncGPUForRegisterAccess();
  // The frame-end present (BrawlOnline::Engine::FlushGpuAtLoopTop), at a Brawl loop top: what the
  // CPU wrote to the FIFO goes to the GPU now (the deterministic GPU thread, or single core) rather
  // than at the next sync slot, so the frame that just ended can be shown before the loop top's
  // pacing wait. Moves when the commands' interrupts come in emulated time. No-op for the
  // free-running GPU thread, which reads the FIFO by itself. CPU thread.
  void RunGpuAtLoopTop();

  void PushFifoAuxBuffer(const void* ptr, size_t size);
  void* PopFifoAuxBuffer(size_t size);

  void FlushGpu();
  void RunGpu();
  void GpuMaySleep();
  // Wake the GPU thread so it services queued work (async requests) now. RunGpu() alone does not
  // in deterministic dual core, where the GPU loop then only notices a request after its sleep
  // times out.
  void WakeGpuThread();
  void RunGpuLoop();
  void ExitGpuLoop();
  void EmulatorState(bool running);
  void ResetVideoBuffer();

  // Deterministic dual core, CPU thread: runs `capture(true)` on the video thread once it has
  // executed every command the CPU has preprocessed so far, i.e. exactly at this point of the
  // command stream, without waiting for it. If the capture is dropped instead (shutdown, a normal
  // savestate load), it is called with false.
  void QueueVideoThreadCapture(Common::MoveOnlyFunction<void(bool)> capture);
  // Waits until the video thread is idle: every queued command and capture has run (unless the
  // emulation is paused, when the video thread does nothing).
  void WaitForGpuThreadIdle();
  // Drops the captures that have not run yet, calling each with false.
  void DropVideoThreadCaptures();
  // The video state the CPU thread owns in deterministic dual core (see VideoState.h). On load the
  // FIFO bytes are only stored; ApplyRollbackFifo, on the video thread with the CPU thread waiting
  // (or with the video thread synced and not running), puts them in place.
  void DoStateRollbackCPU(PointerWrap& p);
  void ApplyRollbackFifo();

private:
  struct VideoThreadCapture
  {
    u8* position = nullptr;  // in m_video_buffer
    Common::MoveOnlyFunction<void(bool)> capture;
  };
  void RunVideoThreadCaptures(const u8* write_ptr);

  void RefreshConfig();
  void ReadDataFromFifo(u32 read_ptr);
  void ReadDataFromFifoOnCPU(u32 read_ptr);
  int RunGpuOnCpu(int ticks);
  int WaitForGpuThread(int ticks);
  static void SyncGPUCallback(Core::System& system, u64 ticks, s64 cyclesLate);

  static constexpr u32 FIFO_SIZE = 2 * 1024 * 1024;

  Common::BlockingLoop m_gpu_mainloop;

  Common::Flag m_emu_running_state;

  // Deterministic dual core: data the CPU thread's preprocessing copies for the GPU thread (display
  // lists, indexed XF loads), filled from the start and emptied by a full SyncGPU when it runs out.
  // That sync stalls the CPU thread for the GPU thread's whole backlog (about half a millisecond):
  // at 2 MB, every fourth frame of a Brawl match (docs/gameplay-rollback-status.md, "Frame cost
  // profile"). Not part of savestates.
  static constexpr u32 AUX_FIFO_SIZE = 8 * 1024 * 1024;
  // Most of this array is unlikely to be faulted in...
  u8 m_fifo_aux_data[AUX_FIFO_SIZE]{};
  u8* m_fifo_aux_write_ptr = nullptr;
  u8* m_fifo_aux_read_ptr = nullptr;

  // This could be in SConfig, but it depends on multiple settings
  // and can change at runtime.
  bool m_use_deterministic_gpu_thread = false;
  bool m_want_determinism = false;
  bool m_rollback_session_determinism = false;

  CoreTiming::EventType* m_event_sync_gpu = nullptr;

  // STATE_TO_SAVE
  u8* m_video_buffer = nullptr;
  u8* m_video_buffer_read_ptr = nullptr;
  std::atomic<u8*> m_video_buffer_write_ptr = nullptr;
  std::atomic<u8*> m_video_buffer_seen_ptr = nullptr;
  u8* m_video_buffer_pp_read_ptr = nullptr;
  // The read_ptr is always owned by the GPU thread.  In normal mode, so is the
  // write_ptr, despite it being atomic.  In deterministic GPU thread mode,
  // things get a bit more complicated:
  // - The seen_ptr is written by the GPU thread, and points to what it's already
  // processed as much of as possible - in the case of a partial command which
  // caused it to stop, not the same as the read ptr.  It's written by the GPU,
  // under the lock, and updating the cond.
  // - The write_ptr is written by the CPU thread after it copies data from the
  // FIFO.  Maybe someday it will be under the lock.  For now, because RunGpuLoop
  // polls, it's just atomic.
  // - The pp_read_ptr is the CPU preprocessing version of the read_ptr.

  // Queued by the CPU thread, run by the video thread (QueueVideoThreadCapture).
  std::mutex m_capture_mutex;      // guards m_captures and the writes of m_captures_pending
  std::mutex m_capture_run_mutex;  // held while a capture runs
  std::deque<VideoThreadCapture> m_captures;
  std::atomic<bool> m_captures_pending = false;

  // Rollback load: the CPU part's FIFO bytes, waiting for ApplyRollbackFifo.
  std::vector<u8> m_rollback_fifo_tail;
  bool m_rollback_fifo_pending = false;
  bool m_sync_after_preprocess = false;

  // Deterministic dual core read-sync (WaitForGpuReads): only the four sync BPs (EFB copy, draw
  // done, PE tokens) advance m_pp_sync_seq on the CPU thread and m_gpu_sync_seq_local on the GPU
  // thread 1-for-1; m_pp_dirty is CPU-only.
  void PublishGpuReadSeq(u64 seq);
  // The sync sequence, with the video FIFO emptied (GPU thread idle).
  void ResetGpuSyncState();
  u64 m_pp_sync_seq = 0;
  u64 m_pp_last_flush_seq = 0;
  u64 m_pp_pending_sync_seq = 0;
  bool m_pp_dirty = false;
  u64 m_gpu_sync_seq_local = 0;
  std::atomic<u64> m_gpu_sync_seq{0};
  std::atomic<bool> m_read_seq_waiting{false};
  std::mutex m_read_seq_mutex;
  std::condition_variable m_read_seq_cv;

  // Rollback load abort (deterministic dual core).
  std::atomic<bool> m_abort_for_rollback{false};

  std::atomic<int> m_sync_ticks = 0;
  bool m_syncing_suspended = false;
  Common::Event m_sync_wakeup_event;

  std::optional<Config::ConfigChangedCallbackID> m_config_callback_id = std::nullopt;
  bool m_config_sync_gpu = false;
  int m_config_sync_gpu_max_distance = 0;
  int m_config_sync_gpu_min_distance = 0;
  float m_config_sync_gpu_overclock = 0.0f;

  Core::System& m_system;
};

bool AtBreakpoint(Core::System& system);
}  // namespace Fifo
