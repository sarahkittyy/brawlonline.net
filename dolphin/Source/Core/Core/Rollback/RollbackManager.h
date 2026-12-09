// Copyright 2024 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#pragma once

#include <array>
#include <atomic>
#include <bitset>
#include <cstdint>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <shared_mutex>
#include <span>
#include <thread>
#include <unordered_map>
#include <vector>
#include "Core/Brawlback/include/brawlback-common/BrawlbackConstants.h"
#include "Core/Rollback/DeltaSaveSlot.h"
#include "job.h"

// Set to 1 to enable full-RAM shadow snapshots for rollback validation
#define ROLLBACK_VALIDATE 0
#define BRAWLBACK_DESYNC_DETECTION 1

namespace Core
{
class System;
}

namespace Rollback
{
struct CountedRAM;
static constexpr int NUM_SAVE_SLOTS = MAX_ROLLBACK_FRAMES + 1;  // MAX_ROLLBACK_FRAMES + 1
static constexpr int ROLLBACK_NUM_HELPER_THREADS = 5 + 1;  // plus one extra for eviction job
class RollbackManager
{
public:
  RollbackManager() = default;
  ~RollbackManager() = default;

  RollbackManager(const RollbackManager&) = delete;
  RollbackManager& operator=(const RollbackManager&) = delete;
  RollbackManager(RollbackManager&&) = delete;
  RollbackManager& operator=(RollbackManager&&) = delete;

  static RollbackManager& Get();

  void Init(Core::System& system);
  void Shutdown();

  // `tag` names the saved state for SlotsBackForTag (gameplay sessions: the GekkoNet frame whose
  // end it holds); NO_TAG for callers that load by count.
  // `full_state=false` (whole-machine confirmed frames that can never be loaded again) skips
  // non-RAM state, GPU capture, L1 cache, ARAM and FakeVMEM while still recording the RAM delta,
  // updating the shadow and computing the exact same desync checksum.
  // `slice_frame >= 0` overlaps that frame's slice checksum with the save so
  // SaveChecksumWithSlice(slice_frame) returns immediately.
  static constexpr s64 NO_TAG = INT64_MIN;
  void SaveFrame(Core::System& system, s64 tag = NO_TAG, bool full_state = true,
                 s64 slice_frame = -1);
  bool LoadFrame(Core::System& system, int frames_back = 1);
  // The frames_back LoadFrame takes to load the newest slot saved with `tag`, or -1 when no slot
  // a load can reach holds it (the newest slot itself is not a load target). Equals the frame
  // distance while every frame is saved; fewer when a caller skips frames it can never load.
  int SlotsBackForTag(s64 tag) const;

  // CRC32 of the guest RAM the last SaveFrame found changed: of the granules written since the
  // save before it, those whose bytes differ from that save's (indices and contents, MEM1 then
  // MEM2). Game-independent: equal on two machines that ran the same frame from the same state,
  // whatever the game (Machine::Session's desync check). Only what changed counts, not what was
  // written: a store of the bytes already there marks a granule written on one run of a frame and
  // not on another (seen in New Super Mario Bros. Wii: same state, other granules marked). 0
  // before the first save.
  u32 LastSaveChecksum() const;
  // LastSaveChecksum plus one slice of all guest RAM, chosen by `frame` (CHECK_SLICES slices:
  // every byte is covered once every CHECK_SLICES frames). The granules written each frame alone
  // miss a difference in memory that is not written again; the slices find it within seconds.
  static constexpr u32 CHECK_SLICES = 360;
  u32 SaveChecksumWithSlice(s64 frame) const;
  // All of guest RAM (MEM1, MEM2) with the same exclusions: two machines in the same state agree
  // (a whole-machine session's epoch barrier compares it, and a joiner's loaded image).
  u32 FullChecksum() const;
  // Diagnostics (a desync's memory, MachineSession): the granules [first, last) of all guest RAM
  // (MEM1's, then MEM2's) that SaveChecksumWithSlice reads at `frame`, with MEM1's granule count
  // (to name their addresses); each one's CRC32 as the checksums read it (one they leave out: the
  // CRC of nothing); and the CRC of every slice in order, as FullChecksum reads them.
  struct SliceSpan
  {
    u32 first = 0, last = 0, mem1_granules = 0;
  };
  SliceSpan SliceAt(s64 frame) const;
  std::vector<u32> SliceGranuleCRCs(const SliceSpan& span) const;
  std::vector<u32> SliceCRCs() const;
  // The granules LastSaveChecksum covers: (physical address, CRC32 of the 64 bytes), for finding
  // what differs between two machines whose checksums differ (diagnostics).
  std::vector<std::pair<u32, u32>> LastSaveDigest() const;
  // Diagnostics (Machine's PPR_MACHINE_DIGESTS): what the last save's SaveChecksumWithSlice was
  // made of, to tell apart two machines whose checksums differ: memory that differs, or the same
  // memory counted differently.
  struct ChecksumParts
  {
    // The granules the save found changed: physical address, CRC32 of the 64 bytes, and 0 counted,
    // 1 skipped as GPU-written, 2 skipped as an excluded region.
    std::vector<std::array<u32, 3>> changed;
    u32 change_crc = 0;  // LastSaveChecksum
    u32 slice_first = 0;
    u32 slice_crc = 0;           // the slice's counted bytes alone
    std::vector<u32> slice_gpu;  // the slice's granules skipped as GPU-written
  };
  void SetCollectChecksumParts(bool on)
  {
    m_collect_parts = on;
    if (on)
      m_last_slice_frame = -1;
  }
  // Called by HW::DoState right before IOS::DoState in read mode so parallel RAM restore overlaps
  // with all non-IOS device state loads while still completing before IOS reads guest RAM.
  void WaitForRamRestoreBeforeIOS();
  const ChecksumParts& LastChecksumParts() const { return m_parts; }
  // Whole-machine snapshots exclude Brawl's framebuffer region (Init). Other games: nothing.
  void SetBrawlExclusions(bool brawl);

  // Bytes the desync checksums read as zero, which still roll back: what two machines may hold
  // differently and play the same. A whole-machine Brawl session masks the disc revision, the
  // only bytes a Brawl Rev 1 and a Rev 2 disc leave different in RAM (MachineSession). Empty
  // otherwise; Init keeps it.
  void SetChecksumMasks(std::vector<MemoryRegion> masks) { m_checksum_masks = std::move(masks); }

  void AddExcludeRegion(uint32_t virt_addr, uint32_t size_bytes);
  // The game<->Dolphin mailbox (Online/GameBridge.h): never part of rollback state. Kept across
  // Init(); size 0 removes it. CPU thread only.
  void SetMailboxRegion(uint32_t virt_addr, uint32_t size_bytes);

  // Gameplay-only rollback (Core/Rollback/GameplayRollback.h): saves and loads cover only the
  // granules inside `ranges` (effective addresses), plus the CPU registers. No device, timing or
  // CPU-slice state is saved or restored: emulated time keeps running forward through a rollback,
  // as in Slippi. Takes effect from the next save; resets the ring and the base snapshot.
  // `exclude`: bytes never restored even where they share a granule with the set.
  void BeginRegionMode(const std::vector<std::pair<uint32_t, uint32_t>>& ranges,
                       const std::vector<std::pair<uint32_t, uint32_t>>& exclude = {});
  void EndRegionMode();
  bool IsRegionMode() const { return m_region_mode; }
  // Bytes of address space in the region set.
  u64 RegionBytes() const { return m_region_bytes; }
  // 1 per granule (MEM1 granules, then MEM2 granules) inside the region set.
  const u8* RegionMask() const { return m_region_mode ? m_region_mask.data() : nullptr; }

  // Clears the dirty marks of the granules saves cover, between bitmap entries lo and hi: the
  // region set's in region mode, else all of MEM1 and MEM2. With `out`, lists the marked granules
  // of the set there, in order. Marks outside the set stay set in region mode: nothing reads them
  // (a save copies only the set's granules) and EndRegionMode clears them. A frame marks a few
  // thousand of MEM1 and MEM2's ~1.4 million entries, so walking a third fewer of them is most of
  // what this saves (GitHub issue #21).
  void ScanDirtyMarks(u32 lo, u32 hi, std::vector<u32>* out);

  bool IsInitialized() const { return m_initialized; }

  void ToggleFrameSave();

  // Wall-clock cost of SaveFrame/LoadFrame since frame saving was last enabled (for the harness).
  struct TimingStats
  {
    u64 save_count = 0, save_us_total = 0, save_us_max = 0;
    u64 load_count = 0, load_us_total = 0, load_us_max = 0;
    // Dual core: time the snapshot spent waiting for the GPU thread (part of save_us).
    u64 save_sync_count = 0, save_sync_us_total = 0, save_sync_us_max = 0;
    // Loads that found the previous save's eviction job (the base snapshot update) unfinished and
    // waited for it (part of load_us). Without that wait the load read the base snapshot while the
    // job was writing it.
    u64 load_evict_waits = 0, load_evict_wait_us_max = 0;
    // 64-byte granules a save copied (written since the previous save; in region mode only the
    // set's) and a load restored (written since the target frame).
    u64 save_granules_total = 0, save_granules_max = 0;
    u64 load_granules_total = 0, load_granules_max = 0;
  };
  TimingStats GetTimingStats() const;

  // One sample per SaveFrame, for percentiles (harness `rollback_timings`). `compiles` is the number
  // of pipelines the video thread compiled synchronously while the snapshot waited for it.
  struct SaveSample
  {
    u32 save_us = 0;
    u32 sync_us = 0;
    u32 compiles = 0;
    u32 evict_us = 0;    // waiting for the previous eviction job
    u32 dostate_us = 0;  // non-RAM state (includes sync_us)
    u32 ram_us = 0;      // dirty RAM and L1 cache jobs
  };
  static constexpr u64 SAVE_SAMPLE_RING = 1 << 15;
  // Samples with index >= since (at most the last SAVE_SAMPLE_RING); returns the next index.
  u64 GetSaveSamples(u64 since, std::vector<SaveSample>& out) const;

  alignas(64) std::atomic<bool> m_frame_save_enabled{false};
  alignas(64) std::atomic<bool> m_frame_save_pending{false};

  void BeginDoState();
  void EndDoState();
  // Dual core: bring the GPU thread to a stop at a consistent FIFO position before the rollback
  // DoState touches the FIFO and video state (Dolphin's own savestates get this from PauseAndLock).
  // Returns the microseconds spent waiting.
  static u64 SyncGPUForDoState(Core::System& system);
  // LoadFrame: whether the JIT keeps its blocks through a load to `slot` that restores these
  // granules with these changed words (see the definition).
  bool JitKeepsBlocks(Core::System& system, const DeltaSaveSlot& slot, std::span<const u32> keys,
                      std::span<const u16> changed);
  // Deterministic dual core: snapshots keep the video thread's state separately, captured by the
  // video thread in command order, instead of syncing the GPU thread (see VideoState.h).
  static bool UseSplitVideoState(Core::System& system);

  alignas(64) std::atomic<bool> m_skip_ram_in_dostate{false};
  alignas(64) std::atomic<bool> m_skip_ios_in_dostate{false};
  alignas(64) std::atomic<bool> m_skip_jit_clear_in_dostate{false};
  // Snapshots include the IOS device states (Machine::Session); InSnapshotDoState() during them.
  bool m_full_ios_in_snapshots = false;
  std::atomic<bool> m_in_snapshot_dostate{false};

  void NotifyDBATMappingsWereUpdated() {}

  // WSQ job system: m_dispatch_thread is worker 0, owned by the rollback thread.
  // Background workers run wait_for_termination() on their own std::threads.
  job::JobSysCtx m_job_ctx;
  job::JobTaskThread* m_dispatch_thread = nullptr;
  std::vector<std::thread> m_worker_threads;

  bool m_initialized = false;

  std::atomic<u64> m_stat_save_count{0}, m_stat_save_us_total{0}, m_stat_save_us_max{0};
  std::atomic<u64> m_stat_load_count{0}, m_stat_load_us_total{0}, m_stat_load_us_max{0};
  std::atomic<u64> m_stat_sync_count{0}, m_stat_sync_us_total{0}, m_stat_sync_us_max{0};
  std::atomic<u64> m_stat_evict_waits{0}, m_stat_evict_wait_us_max{0};
  std::atomic<u64> m_stat_save_gran_total{0}, m_stat_save_gran_max{0};
  std::atomic<u64> m_stat_load_gran_total{0}, m_stat_load_gran_max{0};
  // The last load's parts (CPU thread): its wait for the video thread, its device states, the
  // granules it restored and, of those, the ones whose bytes it changed, and (whole-machine mode)
  // its JIT step and whether that dropped the restored granules' blocks.
  u64 m_last_load_sync_us = 0, m_last_load_dostate_us = 0, m_last_load_jit_us = 0;
  u64 m_last_load_aram_bytes = 0;  // a GameCube's ARAM chunks the last load copied back
  u32 m_last_load_granules = 0, m_last_load_changed = 0;
  bool m_last_load_jit_dropped = false;
  mutable std::mutex m_sample_mutex;
  std::vector<SaveSample> m_save_samples;  // ring, SAVE_SAMPLE_RING entries once used
  u64 m_save_sample_next = 0;

  uint8_t* m_mem1_ptr = nullptr;
  size_t m_mem1_size = 0;
  uint8_t* m_mem2_ptr = nullptr;
  size_t m_mem2_size = 0;
  uint8_t* m_l1_cache_ptr = nullptr;
  size_t m_l1_cache_size = 0;

  DeltaSaveSlot m_slots[NUM_SAVE_SLOTS];

  std::vector<MemoryRegion> m_exclude_regions;
  std::vector<MemoryRegion> m_checksum_masks;
  // A granule's bytes as the checksums read them: `src`, or its copy in `scratch` with the masked
  // bytes zeroed.
  const u8* ForChecksum(u32 phys, const u8* src, u8* scratch) const;
  // Guest RAM as the slice and full checksums count it (FeedCountedGranules).
  CountedRAM CountedRam() const;
  std::optional<MemoryRegion> m_mailbox_region;
  bool m_brawl_exclusions = true;

  bool m_region_mode = false;
  u64 m_region_bytes = 0;
  // [mem1 granules + mem2 granules]: 0 outside the set, 1 inside, 2 partly inside (a range of the
  // set starts or ends inside the granule; see m_region_partial).
  std::vector<u8> m_region_mask;
  // Granules only partly inside the set, by restore key (MEM1 granule index, or MEM2_FIRST_PAGE +
  // MEM2 granule index): bit b set = byte b belongs to the set. A load writes only those bytes:
  // the rest of the granule is live memory that must not be rolled back (e.g. the last 32 bytes
  // of the GX FIFO ring at 0x80611F40, right below the System heap).
  std::unordered_map<u32, u64> m_region_partial;
  // Number of granules only partly inside the region set (diagnostics).
  size_t RegionPartialGranules() const { return m_region_partial.size(); }
  // Loads that skipped bytes outside the set which differed from the snapshot, per granule
  // (physical address): what a whole-granule restore would have overwritten with stale data.
  std::map<u32, u64> PartialSkippedStats() const
  {
    std::lock_guard lk(m_partial_stats_mutex);
    return m_partial_skipped;
  }
  mutable std::mutex m_partial_stats_mutex;
  std::map<u32, u64> m_partial_skipped;
  // Diagnostics (PPR_GPRB_CENSUS=1): every granule outside the region set (or only partly inside)
  // written between two region-mode saves, accumulated over the match. Ranges of effective
  // addresses, merged.
  std::vector<u8> m_census;
  std::vector<std::pair<u32, u32>> CensusRanges() const;

  int m_ring_next = 0;  // index of the slot that will be written by the next savestate
  int m_ring_count = 0;
  std::array<s64, NUM_SAVE_SLOTS> m_slot_tags{};  // SaveFrame's tag per slot

  struct RollbackSnapshot
  {
    std::unique_ptr<uint8_t[]> mem1;
    std::unique_ptr<uint8_t[]> mem2;
    std::shared_mutex mutex;
    uint32_t brawl_frame = 0;
    bool valid = false;
  };

  // Rolling base: full MEM1+MEM2 state at the oldest reachable frame
  RollbackSnapshot m_base_snapshot;

  // Whole-machine snapshots: MEM1+MEM2 as the newest save left them (taken with the base
  // snapshot, updated by every save's written granules and every load's restored ones), so that a
  // save can tell which written granules changed (LastSaveChecksum) and keep only those.
  std::unique_ptr<uint8_t[]> m_shadow_mem1;
  std::unique_ptr<uint8_t[]> m_shadow_mem2;
  bool m_shadow_valid = false;
  u32 m_last_change_crc = 0;
  s64 m_last_slice_frame = -1;
  u32 m_last_slice_crc = 0;
  bool m_collect_parts = false;
  mutable ChecksumParts m_parts;
  void UpdateShadowAfterSave(int slot);
  // Guest page tracking marks whole pages, so region mode keeps the shadow too.
  bool m_region_shadow = false;
  bool ShadowInUse() const { return !m_region_mode || m_region_shadow; }
  // Null when the shadow isn't in use or not taken yet.
  u8* SaveShadow(bool mem2) const
  {
    if (!ShadowInUse() || !m_shadow_valid)
      return nullptr;
    return mem2 ? m_shadow_mem2.get() : m_shadow_mem1.get();
  }

  // The oldest slot's deltas being merged into m_base_snapshot (kicked by SaveFrame). Every reader
  // of the base snapshot (LoadFrame) and the next eviction wait for it: WaitForEviction().
  job::Job* m_eviction_job = nullptr;
  // In-flight RAM restore job during LoadFrame, drained by HW::DoState before IOS::DoState.
  job::Job* m_pending_ram_restore_job = nullptr;
  // Returns the microseconds spent waiting (0 if there was no job or it had finished).
  u64 WaitForEviction(bool* was_pending = nullptr);

  // The bitmap entry ranges ScanDirtyMarks walks ([first, end), in order, each a whole number of
  // 8-entry words): the region set's runs in region mode, else MEM1 and MEM2.
  std::vector<std::pair<u32, u32>> m_scan_runs;
  std::vector<std::pair<u32, u32>> AllRamScanRuns() const;

  // 1-bit bitset per granule (176 KB total vs 1.4 MB byte arrays): 1 = needs a source, 0 = done.
  std::vector<u64> m_needs_source_mem1;
  std::vector<u64> m_needs_source_mem2;

  void CaptureFullRamSnapshot(RollbackSnapshot& snap);

#if ROLLBACK_VALIDATE
  RollbackSnapshot m_val_snapshots[NUM_SAVE_SLOTS];

  void CompareValSnapshot(int target_slot, int frames_back) const;
  void InvalidateValSnapshots();
#endif
};

uint32_t ReadBrawlMatchFrameCounter(const uint8_t* mem2_ptr, size_t mem2_size);

// True while a rollback snapshot is saved or loaded with the IOS device states included (a
// whole-machine session, Machine::Session): the NAND keeps no contents in the snapshot, only a
// mark of its undo journal (IOS/FS/HostBackend/Journal.cpp, ported from Orca with Nyx's fork).
bool InSnapshotDoState();
// True while frames are re-run after a load (a whole-machine session).
bool IsResimulating();

// Per-frame desync checksums, all 0 outside scMelee. `combined` is what GekkoNet compares; the
// parts are kept separately so the harness can tell which one diverged.
struct DesyncChecksums
{
  u32 combined = 0;
  u32 legacy = 0;         // Brawlback's original field list (see RollbackManager.cpp)
  u32 frame_counter = 0;  // g_GameFrame persistent frame counter
  u32 fighters = 0;       // per player: damage, stocks, status kind, X/Y of the active fighter
};
DesyncChecksums CalculateDesyncChecksums(Core::System& system);
uint32_t CalculateBrawlbackDesyncChecksum(Core::System& system);

}  // namespace Rollback
