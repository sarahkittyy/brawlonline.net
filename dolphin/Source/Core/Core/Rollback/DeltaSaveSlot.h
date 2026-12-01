
#pragma once

#include <array>
#include <atomic>
#include <bit>
#include <bitset>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <deque>
#include <functional>
#include <memory>
#include <vector>

#ifdef _MSC_VER
#include <intrin.h>
#endif
#ifdef _M_X86_64
#include <emmintrin.h>
#endif

#include "Common/Buffer.h"
#include "Common/CommonTypes.h"
#include "Core/HW/DSP.h"
#include "Core/HW/Memmap.h"
#include "Core/PowerPC/PowerPC.h"
#include "Core/Rollback/IRollbackSaveSlot.h"
#include "VideoCommon/VideoState.h"

// One cache line. A 4 KB granule turned every stray 4-byte store into 4 KB of snapshot.
static constexpr size_t ROLLBACK_PAGE_SIZE = 64;
static constexpr uint32_t ROLLBACK_PAGE_SHIFT = 6;
static constexpr uint32_t MEM2_BASE = 0x10000000u;
static constexpr uint32_t MEM2_FIRST_PAGE = MEM2_BASE >> ROLLBACK_PAGE_SHIFT;

namespace Rollback
{
static constexpr u32 SAVESTATE_NUM_WORK_CHUNKS = 5;

// Specified as a Wii virtual address, stored internally as physical offsets
struct MemoryRegion
{
  uint32_t phys_start = 0;  // virt_addr & 0x1FFF'FFFFu
  uint32_t phys_end = 0;    // phys_start + size
  const char* name = nullptr;

  static MemoryRegion FromVirt(uint32_t virt_addr, uint32_t size_bytes, const char* name = nullptr)
  {
    const uint32_t phys = virt_addr & 0x1FFF'FFFFu;
    return {phys, phys + size_bytes, name};
  }
};

struct MemoryRegionThroughPtrs : public MemoryRegion
{
  uint32_t base_virt_addr;
  std::vector<uint32_t> pointer_offsets;
  uint32_t final_data_size;

  static MemoryRegionThroughPtrs FromVirt(uint32_t virt_addr, uint32_t size_bytes,
                                          const char* name = nullptr)
  {
    const uint32_t phys = virt_addr & 0x1FFF'FFFFu;
    MemoryRegionThroughPtrs r{};
    r.phys_start = phys;
    r.phys_end = phys + size_bytes;
    r.name = name;
    return r;
  }

  static MemoryRegionThroughPtrs FromPtrs(uint32_t virt_addr,
                                          std::initializer_list<uint32_t> offsets,
                                          uint32_t data_size, const char* name = nullptr)
  {
    const uint32_t phys = virt_addr & 0x1FFF'FFFFu;
    MemoryRegionThroughPtrs r{};
    r.phys_start = phys;
    r.phys_end = phys + data_size;
    r.name = name;
    r.base_virt_addr = virt_addr;
    r.pointer_offsets = offsets;
    r.final_data_size = data_size;
    return r;
  }

  static uint32_t ResolvePointer(uint32_t phys_addr, uint8_t* mem1_ptr, size_t mem1_size,
                                 uint8_t* mem2_ptr, size_t mem2_size)
  {
    const uint32_t phys_masked = phys_addr & 0x1FFF'FFFFu;
    u32 value = 0;

    if (phys_masked < mem1_size)
    {
      std::memcpy(&value, mem1_ptr + phys_masked, sizeof(u32));
      // swap32
      return (value >> 24) | ((value & 0xFF0000) >> 8) | ((value & 0xFF00) << 8) | (value << 24);
    }
    else if (phys_masked >= MEM2_BASE && phys_masked - MEM2_BASE < mem2_size)
    {
      std::memcpy(&value, mem2_ptr + (phys_masked - MEM2_BASE), sizeof(u32));
      // swap32
      return (value >> 24) | ((value & 0xFF0000) >> 8) | ((value & 0xFF00) << 8) | (value << 24);
    }

    return 0;  // Out of bounds
  }

  MemoryRegion Resolve(uint8_t* mem1_ptr, size_t mem1_size, uint8_t* mem2_ptr,
                       size_t mem2_size) const
  {
    uint32_t current_phys = base_virt_addr & 0x1FFF'FFFFu;

    // Follow the pointer chain
    for (int i = 0; i < pointer_offsets.size(); ++i)
    {
      uint32_t deref = ResolvePointer(current_phys, mem1_ptr, mem1_size, mem2_ptr, mem2_size);
      if (deref == 0)
        return {0, 0, name};

      current_phys = (deref + pointer_offsets[i]) & 0x1FFF'FFFFu;
    }

    return MemoryRegion::FromVirt(current_phys, final_data_size, name);
  }
};

void savestateMemcpy(void* dst, const void* src, size_t size, uint32_t dst_phys,
                     const std::vector<MemoryRegion>& exclude_regions);

}  // namespace Rollback

namespace Rollback
{

// One byte per ROLLBACK_PAGE_SIZE-byte physical granule in the Wii fastmem arena (0x00000000-0x1FFFFFFF).
// JIT stores write 1 to entries[phys_addr >> ROLLBACK_PAGE_SHIFT]
// One instance, whose entries never move: the JITs embed their address (EmitJITDirtyBitmapUpdate).
struct alignas(64) JITDirtyBitmap
{
  static constexpr size_t ARENA_SIZE = 512ULL * 1024 * 1024;  // 512 MB
  static constexpr size_t ENTRY_COUNT = ARENA_SIZE / ROLLBACK_PAGE_SIZE;

  // ENTRY_COUNT entries, and ENTRY_SLACK more that a mark store reaching past the last granule
  // may write. Below 2 GB wherever the system has room there: Jit64 then marks an entry as
  // [index + disp32], with no register for the bitmap's address. A static array is that low only
  // in an executable that is not position independent (Linux); Windows loads it above 4 GB.
  static constexpr size_t ENTRY_SLACK = 64;
  uint8_t* const entries = AllocateEntries();

  static JITDirtyBitmap& Get()
  {
    static JITDirtyBitmap s_instance;
    return s_instance;
  }

  void Clear() { std::memset(entries, 0, ENTRY_COUNT); }
  void ClearRange(uint32_t first_page, uint32_t page_count)
  {
    std::memset(&entries[first_page], 0, page_count);
  }

  // Calls on_dirty(page) for every marked entry in [first_page, first_page + page_count), in
  // order, and clears them. A frame marks a few thousand of the range's ~1.4 million entries, so
  // this tests a cache line (64 entries) at a time and writes only the words that had marks (a
  // byte loop and a memset of the whole range cost a snapshot about as much as copying its
  // granules; 8 entries at a time still spent ~80 us of every load walking zeros). A word is
  // cleared with an atomic exchange: a mark another thread sets meanwhile (the GPU thread's EFB
  // copies to RAM) is either seen here or kept for the next scan, never dropped.
  template <typename F>
  void ScanAndClear(uint32_t first_page, uint32_t page_count, F&& on_dirty)
  {
    uint32_t i = first_page;
    const uint32_t end = first_page + page_count;
    for (; i < end && (i & 7) != 0; ++i)
    {
      if (entries[i])
      {
        entries[i] = 0;
        on_dirty(i);
      }
    }
    for (; (i & 63) != 0 && i + 8 <= end; i += 8)
      ScanWord(i, on_dirty);
    for (; i + 64 <= end; i += 64)
    {
      if (LineIsClear(&entries[i]))
        continue;
      for (uint32_t w = 0; w < 64; w += 8)
        ScanWord(i + w, on_dirty);
    }
    for (; i + 8 <= end; i += 8)
      ScanWord(i, on_dirty);
    for (; i < end; ++i)
    {
      if (entries[i])
      {
        entries[i] = 0;
        on_dirty(i);
      }
    }
  }

private:
  static uint8_t* AllocateEntries();

  // The 8 entries at `i` (a multiple of 8).
  template <typename F>
  void ScanWord(uint32_t i, F& on_dirty)
  {
    uint64_t word;
    std::memcpy(&word, &entries[i], sizeof(word));
    if (word == 0)
      return;
    word = ExchangeWordWithZero(&entries[i]);
    while (word != 0)
    {
      const int byte = std::countr_zero(word) >> 3;
      on_dirty(i + static_cast<uint32_t>(byte));
      word &= ~(uint64_t{0xFF} << (byte * 8));
    }
  }

  // `p` is 64-byte aligned. A plain read, as ScanWord's first one: a mark that lands after it is
  // kept for the next scan.
  static bool LineIsClear(const uint8_t* p)
  {
#ifdef _M_X86_64
    const __m128i* const v = reinterpret_cast<const __m128i*>(p);
    const __m128i any = _mm_or_si128(_mm_or_si128(_mm_load_si128(v), _mm_load_si128(v + 1)),
                                     _mm_or_si128(_mm_load_si128(v + 2), _mm_load_si128(v + 3)));
    return _mm_movemask_epi8(_mm_cmpeq_epi8(any, _mm_setzero_si128())) == 0xFFFF;
#else
    uint64_t w[8];
    std::memcpy(w, p, sizeof(w));
    return (w[0] | w[1] | w[2] | w[3] | w[4] | w[5] | w[6] | w[7]) == 0;
#endif
  }

  // `p` is 8-byte aligned (entries is 64-byte aligned and the scan's words start at multiples of
  // 8). Stores from the JIT are single bytes.
  static uint64_t ExchangeWordWithZero(uint8_t* p)
  {
#ifdef _MSC_VER
    return static_cast<uint64_t>(
        _InterlockedExchange64(reinterpret_cast<volatile long long*>(p), 0));
#else
    return __atomic_exchange_n(reinterpret_cast<uint64_t*>(p), uint64_t{0}, __ATOMIC_RELAXED);
#endif
  }
};

// One byte per granule, as JITDirtyBitmap: 1 once the GPU has written guest RAM there (EFB and
// XFB copies, fills; PresentStats::OnGpuRamWrite). Never cleared while a game runs. Those bytes are
// rendered output whose arrival time depends on the host GPU and thread timing, so the
// game-independent desync checksum (RollbackManager::LastSaveChecksum) skips them.
//
// A whole-machine session of a game whose EFB copies go to guest RAM
// (PresentStats::SessionEFBCopiesToRAM) marks on the CPU thread only, where the FIFO's
// preprocessing reaches the copy, and journals the marks: a rollback's load takes back the marks
// made after its snapshot, so a copy only a mispredicted pass made leaves no granule skipped on
// that machine alone (the players' checksums would count different granules from then on).
struct alignas(64) GPUWrittenBitmap
{
  uint8_t entries[JITDirtyBitmap::ENTRY_COUNT];
  // The granules first marked since the journal began, in order (only while journaled).
  std::deque<uint32_t> journal;
  uint64_t journal_base = 0;  // the mark of journal.front()
  bool journaled = false;

  static GPUWrittenBitmap& Get()
  {
    static GPUWrittenBitmap s_instance;
    return s_instance;
  }

  void Clear()
  {
    std::memset(entries, 0, sizeof(entries));
    ResetJournal();
  }
  void Mark(uint32_t address, uint32_t size)
  {
    if (size == 0)
      return;
    const uint32_t phys = address & 0x1FFF'FFFFu;
    const uint64_t first = phys >> ROLLBACK_PAGE_SHIFT;
    const uint64_t last = (static_cast<uint64_t>(phys) + size - 1) >> ROLLBACK_PAGE_SHIFT;
    for (uint64_t p = first; p <= last && p < JITDirtyBitmap::ENTRY_COUNT; ++p)
    {
      if (entries[p])
        continue;
      entries[p] = 1;
      if (journaled)
        journal.push_back(static_cast<uint32_t>(p));
    }
  }
  // The journal's position now (a snapshot keeps it: DeltaSaveSlot::m_gpu_written_mark).
  uint64_t JournalMark() const { return journal_base + journal.size(); }
  // Unmarks the granules first marked after `mark`.
  void Undo(uint64_t mark)
  {
    while (!journal.empty() && JournalMark() > mark)
    {
      entries[journal.back()] = 0;
      journal.pop_back();
    }
  }
  // Forgets the entries before `mark` (no load goes back past the oldest snapshot).
  void Trim(uint64_t mark)
  {
    while (!journal.empty() && journal_base < mark)
    {
      journal.pop_front();
      ++journal_base;
    }
  }
  // The marks so far stay for good (a machine image's load brings the players' marks).
  void ResetJournal()
  {
    journal_base += journal.size();
    journal.clear();
  }
};

struct RegionDelta
{
  uint32_t page_count = 0;
  Common::UniqueBuffer<uint32_t> page_indices;  // [page_count] relative granule indices
  Common::UniqueBuffer<uint8_t> page_data;      // [page_count * ROLLBACK_PAGE_SIZE] saved granule contents

  void Reset()
  {
    page_count = 0;
    page_indices.reset();
    page_data.reset();
  }
};

struct EvictedDelta
{
  RegionDelta mem1;
  RegionDelta mem2;
};

class DeltaSaveSlot final : public IRollbackSaveSlot
{
public:
  void Init(uint8_t* mem1_ptr, size_t mem1_size, uint8_t* mem2_ptr, size_t mem2_size,
            uint8_t* l1_cache_ptr, size_t l1_cache_size);

  bool HasState() const override { return m_has_state; }
  void Reset() override;
  void Save(Core::System& system) override { Save(system, true); }
  void Save(Core::System& system, bool full_state, s64 slice_frame = -1,
            u32* out_slice_crc = nullptr, size_t* out_slice_bytes = nullptr);
  void Load(Core::System& system) override {}

  EvictedDelta ExtractDeltas();
  void MarkTouchedGlobalPages(std::bitset<JITDirtyBitmap::ENTRY_COUNT>& touched) const;

  uint8_t* m_mem1_ptr = nullptr;
  size_t m_mem1_size = 0;
  uint8_t* m_mem2_ptr = nullptr;
  size_t m_mem2_size = 0;
  uint8_t* m_l1_cache_ptr = nullptr;
  size_t m_l1_cache_size = 0;

  uint32_t m_mem1_page_count = 0;
  uint32_t m_mem2_page_count = 0;

  RegionDelta m_mem1_delta;
  RegionDelta m_mem2_delta;
  // The granules a Save found dirty (absolute bitmap indices), kept to reuse their storage.
  std::vector<u32> m_mem1_scan;
  std::vector<u32> m_mem2_scan;

  // Per-worker scratch for fused whole-machine scan + shadow compare + copy + change CRC.
  // Cache-line aligned so workers never false-share adjacent chunk state. Allocated lazily only in
  // whole-machine mode so region-mode DeltaSaveSlots stay compact in L1/L2 cache.
  struct Granule
  {
    u8 bytes[ROLLBACK_PAGE_SIZE];
  };
  struct alignas(64) ChunkScratch
  {
    std::vector<u32> indices;
    std::vector<Granule> data;
    u32 crc = 0;
    size_t crc_bytes = 0;
  };
  struct WholeMachineScratch
  {
    std::array<ChunkScratch, SAVESTATE_NUM_WORK_CHUNKS> mem1_chunks;
    std::array<ChunkScratch, SAVESTATE_NUM_WORK_CHUNKS> mem2_chunks;
    VideoCommon::TmemSnapshot tmem;
  };
  std::unique_ptr<WholeMachineScratch> m_wm_scratch;
  u32 m_last_change_crc = 0;
  bool m_has_change_crc = false;
  bool m_has_full_state = false;

  uint32_t brawl_frame = 0;

  // CPU timing context that the rollback DoState skips with the other CPU registers: the
  // position within the current CoreTiming slice and the pending exceptions.
  int m_downcount = 0;
  // The JIT's invalidation count at the save (JitBaseBlockCache::Invalidations).
  u64 m_jit_invalidations = 0;
  // PowerPC::JitCodeRecord's journal at the save.
  u64 m_jit_code_mark = 0;
  // GPUWrittenBitmap's journal at the save.
  u64 m_gpu_written_mark = 0;
  int m_slice_length = 0;  // CoreTiming's, which DoState restores; again with the downcount
  uint32_t m_exceptions = 0;
  // A whole-machine session restores these too (RestoreMachineRegisters): the MSR (its FP bit is
  // the OS's lazy FPU switch, and a re-run that took the FP-unavailable exception where the first
  // run did not drifted by its handler's cycles) and every SPR.
  uint32_t m_msr = 0;
  std::array<uint32_t, 1024> m_all_spr{};
  // And where the CPU is: a session at the VI-field boundary saves between any two JIT blocks
  // (Brawl's hook always resumes at its own address), and the lwarx reservation.
  uint32_t m_pc = 0;
  uint32_t m_npc = 0;
  uint32_t m_reserve_address = 0;
  bool m_reserve = false;

  // Instrumentation of the last Save: dual-core GPU sync time, whether it ran, and the pipelines
  // the video thread compiled synchronously meanwhile.
  u64 m_last_sync_us = 0;
  bool m_last_sync_waited = false;
  u32 m_last_sync_compiles = 0;
  u64 m_last_dostate_us = 0;  // non-RAM state, including any GPU sync
  u64 m_last_ram_us = 0;      // dirty RAM granules and the L1 cache (worker jobs)

  // The user-visible CPU registers. Saves and loads both happen at the top of the game loop, where
  // these hold the same kind of values, so they can be restored exactly (pc/npc, MSR, BATs and
  // segment registers are left alone). Values carried across iterations in registers (f27 in
  // mainLoopSub) otherwise reached RAM through the next context switch with their newer value.
  struct CPURegisters
  {
    std::array<u32, 32> gpr{};
    std::array<PowerPC::PairedSingle, 32> ps{};
    std::array<u64, 8> cr{};
    u32 fpscr = 0;
    u8 xer_ca = 0;
    u8 xer_so_ov = 0;
    u16 xer_stringctrl = 0;
    std::array<u32, 18> spr{};
  };
  CPURegisters m_cpu{};

  Common::UniqueBuffer<uint8_t> m_l1_cache_snapshot;  // outside fastmem arena, not bitmap-tracked
  Common::UniqueBuffer<uint8_t> m_save_buffer;        // non-RAM state (CPU, HW, IOS, etc.)
  DSP::ARAMSnapshot m_aram;  // a GameCube's ARAM, not in m_save_buffer (bug report #135)
  u64 m_last_aram_bytes = 0;  // ARAM copied by the last Save
  // A GameCube game's fake VMEM, which DoState skips with RAM (bug report #207).
  Memory::FakeVMEMSnapshot m_fake_vmem;

  // Deterministic dual core: m_save_buffer holds only the CPU thread's part of the video state,
  // and the video thread writes its part into m_video_state when it reaches this snapshot's
  // position in the command stream (VideoState.h). The snapshot never waits for the GPU thread.
  enum class VideoCapture : u8
  {
    None,     // not split, or the capture was dropped
    Pending,  // queued on the video thread
    Ready,
  };
  bool m_split_video = false;
  std::atomic<VideoCapture> m_video_capture{VideoCapture::None};
  std::atomic<u32> m_video_restore_done{1};
  Common::UniqueBuffer<uint8_t> m_video_state;  // written by the video thread while Pending
  size_t m_video_state_size = 0;
  WholeMachineScratch& EnsureWholeMachineScratch();
  // Video thread: serialize its part of the video state into m_video_state.
  void CaptureVideoState(bool run);
  // CPU thread, the video thread synced: restore video state. Begin queues the restore on the
  // video thread without blocking; Finish waits for it so CPU-side load work overlaps with it.
  bool BeginRestoreVideoState();
  void FinishRestoreVideoState();
  bool RestoreVideoState();

  bool m_has_state = false;
};

void SaveCPURegisters(const PowerPC::PowerPCState& ppc, DeltaSaveSlot::CPURegisters& out);
void RestoreCPURegisters(PowerPC::PowerPCState& ppc, const DeltaSaveSlot::CPURegisters& in);
// A whole-machine rollback's load: the MSR and every SPR as saved, with what changing them does
// (the JIT's feature flags, the BATs, the performance monitor).
void RestoreMachineRegisters(Core::System& system, const DeltaSaveSlot& slot);

void RestoreRegionDelta(const RegionDelta& delta, uint8_t* region_base, uint32_t region_phys_base,
                        const std::vector<MemoryRegion>& excl);

}  // namespace Rollback
