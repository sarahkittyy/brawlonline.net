#include "Core/Rollback/GuestPageTable.h"

#include <algorithm>
#include <chrono>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string_view>
#include <unordered_set>

#include <fmt/format.h>

#include "Common/Logging/Log.h"
#include "Common/Swap.h"
#include "Core/Core.h"
#include "Core/CoreTiming.h"
#include "Core/HW/Memmap.h"
#include "Core/PowerPC/Gekko.h"
#include "Core/PowerPC/MMU.h"
#include "Core/PowerPC/PowerPC.h"
#include "Core/Rollback/DeltaSaveSlot.h"
#include "Core/System.h"

namespace Rollback::GuestPages
{
namespace
{
constexpr u32 MEM2_PHYSICAL = 0x10000000;
constexpr u32 BAT_BLOCK_SHIFT = 17;  // 128 KiB
constexpr u32 PTE_V = 0x80000000;
constexpr u32 PTE_H = 0x40;
constexpr u32 PTE_R = 0x100;
constexpr u32 PTE_C = 0x80;
constexpr u32 WIMG_I = 0b0100;

u32 ReadBE(const u8* p)
{
  u32 v;
  std::memcpy(&v, p, sizeof(v));
  return Common::swap32(v);
}

void WriteBE(u8* p, u32 v)
{
  v = Common::swap32(v);
  std::memcpy(p, &v, sizeof(v));
}

u32 Vsid(u32 logical)
{
  return VSID_BASE | (logical >> 28);
}

u32 GroupOffset(u32 hash, size_t table_size)
{
  return (hash << 6) & (static_cast<u32>(table_size) - 1) & ~0x3Fu;
}

u32 FirstWord(u32 vsid, bool secondary, u32 logical)
{
  return PTE_V | (vsid << 7) | (secondary ? PTE_H : 0) | ((logical >> 22) & 0x3F);
}

u32 Hash(u32 vsid, u32 logical)
{
  return vsid ^ ((logical >> PAGE_SHIFT) & 0xFFFF);
}

struct BatBlock
{
  u32 logical;
  u32 physical;
  u32 size;
  u32 wimg;
  u32 pp;
};

BatBlock Decode(const Bat& bat)
{
  const u32 bl = (bat.upper >> 2) & 0x7FF;
  return {bat.upper & 0xFFFE0000, bat.lower & 0xFFFE0000, (bl + 1) << BAT_BLOCK_SHIFT,
          (bat.lower >> 3) & 0xF, bat.lower & 3};
}

bool Valid(const Bat& bat)
{
  return (bat.upper & 3) != 0;
}

}  // namespace

bool IsRam(const RamLayout& ram, u32 physical)
{
  return physical < ram.mem1_size ||
         (physical >= MEM2_PHYSICAL && physical - MEM2_PHYSICAL < ram.mem2_size);
}

bool MapsCachedRam(const RamLayout& ram, const Bat& bat)
{
  if (!Valid(bat))
    return false;
  const BatBlock b = Decode(bat);
  return (b.wimg & WIMG_I) == 0 && IsRam(ram, b.physical);
}

Plan Build(const RamLayout& ram, std::span<const Bat> dbats, std::span<u8> table)
{
  Plan plan;
  if (!ValidTableSize(table.size()))
  {
    plan.refusal = fmt::format("a table of {:#x} bytes", table.size());
    return plan;
  }
  std::fill(table.begin(), table.end(), u8{0});

  // Two BATs can map the same block.
  std::vector<bool> mapped(2u << 16, false);
  for (size_t n = 0; n < dbats.size(); ++n)
  {
    if (!MapsCachedRam(ram, dbats[n]))
      continue;
    const BatBlock b = Decode(dbats[n]);
    const u32 segment = b.logical >> 28;
    if ((segment != 8 && segment != 9) || ((b.logical + b.size - 1) >> 28) != segment)
    {
      plan = {};
      plan.refusal = fmt::format("DBAT{} maps cached RAM at {:08x}, outside segments 8 and 9", n,
                                 b.logical);
      std::fill(table.begin(), table.end(), u8{0});
      return plan;
    }
    plan.bats_off |= static_cast<u8>(1u << n);

    for (u32 off = 0; off < b.size; off += PAGE_SIZE)
    {
      const u32 physical = b.physical + off;
      if (!IsRam(ram, physical))
        continue;
      const u32 logical = b.logical + off;
      const size_t key = ((segment - 8) << 16) | ((logical >> PAGE_SHIFT) & 0xFFFF);
      if (mapped[key])
        continue;
      mapped[key] = true;

      const u32 vsid = Vsid(logical);
      const u32 second = (physical & 0xFFFFF000) | PTE_R | (b.wimg << 3) | b.pp;
      bool placed = false;
      for (int h = 0; h < 2 && !placed; ++h)
      {
        const u32 hash = h == 0 ? Hash(vsid, logical) : ~Hash(vsid, logical);
        const u32 group = GroupOffset(hash, table.size());
        for (u32 slot = 0; slot < 8; ++slot)
        {
          u8* const entry = table.data() + group + slot * 8;
          if (ReadBE(entry) & PTE_V)
            continue;
          WriteBE(entry, FirstWord(vsid, h == 1, logical));
          WriteBE(entry + 4, second);
          plan.pages.push_back({logical, physical, group + slot * 8});
          placed = true;
          break;
        }
      }
      if (!placed)
      {
        plan = {};
        plan.refusal = fmt::format("no free entry for {:08x} (both of its groups are full)", logical);
        plan.full = true;
        std::fill(table.begin(), table.end(), u8{0});
        return plan;
      }
    }
  }
  if (plan.pages.empty())
    plan.refusal = "no data BAT maps cached RAM";
  return plan;
}

Plan BuildSized(const RamLayout& ram, std::span<const Bat> dbats, std::vector<u8>& table)
{
  const u64 pages = (u64{ram.mem1_size} + ram.mem2_size) >> PAGE_SHIFT;
  u64 size = TABLE_MIN_SIZE;
  while (size < pages * 8)
    size *= 2;
  for (; size <= TABLE_MAX_SIZE; size *= 2)
  {
    table.assign(size, 0);
    Plan plan = Build(ram, dbats, table);
    if (!plan.full)
      return plan;
  }
  table.clear();
  Plan plan;
  plan.refusal = "RAM too large for a page table";
  return plan;
}

std::optional<u32> FindEntry(std::span<const u8> table, u32 logical)
{
  if (!ValidTableSize(table.size()))
    return std::nullopt;
  const u32 vsid = Vsid(logical);
  for (int h = 0; h < 2; ++h)
  {
    const u32 hash = h == 0 ? Hash(vsid, logical) : ~Hash(vsid, logical);
    const u32 group = GroupOffset(hash, table.size());
    const u32 want = FirstWord(vsid, h == 1, logical);
    for (u32 slot = 0; slot < 8; ++slot)
    {
      if (ReadBE(table.data() + group + slot * 8) == want)
        return group + slot * 8;
    }
  }
  return std::nullopt;
}

std::optional<u32> Walk(std::span<const u8> table, u32 logical)
{
  const auto entry = FindEntry(table, logical);
  if (!entry)
    return std::nullopt;
  return (ReadBE(table.data() + *entry + 4) & 0xFFFFF000) | (logical & (PAGE_SIZE - 1));
}

namespace
{
std::optional<bool> s_requested_for_test;
std::optional<u32> s_keep_for_test;
}

void SetRequestedForTest(std::optional<bool> requested)
{
  s_requested_for_test = requested;
}

void SetKeepForTest(std::optional<u32> keep)
{
  s_keep_for_test = keep;
}

u32 KeepCollections()
{
  if (s_keep_for_test)
    return std::max<u32>(*s_keep_for_test, 1);
  static const u32 keep = [] {
    const char* v = std::getenv("PPR_GUEST_PAGES_KEEP");
    const long n = v ? std::strtol(v, nullptr, 10) : 256;
    return static_cast<u32>(std::clamp<long>(n, 1, 1024));
  }();
  return keep;
}

bool Requested()
{
  if (s_requested_for_test)
    return *s_requested_for_test;
  static const bool requested = [] {
    const char* v = std::getenv("PPR_DIRTY_TRACKING");
    return v && std::string_view(v) == "guest";
  }();
  return requested;
}

std::atomic<bool> g_active{false};

namespace
{
struct State
{
  bool armed = false;
  bool abandoned = false;  // the game remapped cached RAM with a BAT
  bool applying = false;   // Arm or Disarm is writing the BATs
  bool mark_all = false;
  RamLayout ram;
  u32 host_shift = PAGE_SHIFT;
  std::vector<Page> pages;
  u8 bats_off = 0;
  std::array<Bat, 8> saved_dbats{};
  u32 saved_sdr1 = 0;
  u32 saved_sr8 = 0;
  u32 saved_sr9 = 0;
  uintptr_t last_fault = 0;
  u64 collections = 0;
  u64 last_ticks = ~0ULL;
  u64 last_loads = ~0ULL;
};
State s;

std::mutex s_stats_mutex;
Stats s_stats;
std::atomic<u64> s_c_bit_faults{0};
std::atomic<u64> s_loads{0};

u32 DbatSpr(size_t n)
{
  return static_cast<u32>(n < 4 ? SPR_DBAT0U + 2 * n : SPR_DBAT4U + 2 * (n - 4));
}

size_t DbatCount(const PowerPC::PowerPCState& ppc)
{
  return HID4(ppc).SBE ? 8 : 4;
}

void InvalidateDataTLB(PowerPC::PowerPCState& ppc)
{
  for (auto& entry : ppc.tlb[PowerPC::DATA_TLB_INDEX])
    entry.Invalidate();
}

void MarkPage(u8* bitmap, u32 physical)
{
  const u32 first = (physical & 0x1FFFFFFFu) >> ROLLBACK_PAGE_SHIFT;
  std::memset(bitmap + first, 1, PAGE_SIZE / ROLLBACK_PAGE_SIZE);
}
}  // namespace

bool SkipJitMarks(u32 feature_flags)
{
  return Active() && (feature_flags & FEATURE_FLAG_MSR_DR) != 0;
}

void Arm(Core::System& system, const std::function<bool(u32 physical)>& tracked)
{
  if (!Requested() || s.armed)
    return;

  auto& memory = system.GetMemory();
  auto& ppc = system.GetPPCState();
  auto& mmu = system.GetMMU();

  const auto refuse = [](std::string_view why) {
    WARN_LOG_FMT(BRAWLBACK, "guest pages: not used ({}); the JIT marks writes", why);
  };
  if (!Core::IsCPUThread())
    return refuse("not on the CPU thread");
  if (ppc.spr[SPR_SDR] != 0)
    return refuse("the game has a page table of its own");

  const RamLayout ram{memory.GetRamSizeReal(), memory.GetEXRAM() ? memory.GetExRamSizeReal() : 0};
  if (ram.mem1_size > MEM2_PHYSICAL || u64{MEM2_PHYSICAL} + ram.mem2_size > TABLE_PHYSICAL)
    return refuse("RAM reaches the table's address");
  std::vector<Bat> dbats(DbatCount(ppc));
  for (size_t n = 0; n < dbats.size(); ++n)
    dbats[n] = {ppc.spr[DbatSpr(n)], ppc.spr[DbatSpr(n) + 1]};

  std::vector<u8> table;
  Plan plan = BuildSized(ram, dbats, table);
  if (!plan.refusal.empty())
    return refuse(plan.refusal);

  s = {};
  s.ram = ram;
  const u32 host_page_size = std::max<u32>(memory.GetHostPageSize(), PAGE_SIZE);
  while ((1u << s.host_shift) < host_page_size)
    ++s.host_shift;
  // A host page is writable only while every guest page in it is, so they are tracked together.
  std::unordered_set<u32> tracked_host_pages;
  for (const Page& page : plan.pages)
  {
    if (!tracked || tracked(page.physical))
      tracked_host_pages.insert(page.logical >> s.host_shift);
  }
  // Pages outside the region set start with C set, so they stay writable and are never collected.
  u64 untracked = 0;
  for (const Page& page : plan.pages)
  {
    if (tracked_host_pages.contains(page.logical >> s.host_shift))
    {
      s.pages.push_back(page);
      continue;
    }
    u8* const second = table.data() + page.entry_offset + 4;
    WriteBE(second, ReadBE(second) | PTE_C);
    ++untracked;
  }
  // Sorted so Collect reads the table sequentially.
  std::ranges::sort(s.pages, {}, &Page::entry_offset);
  s.bats_off = plan.bats_off;
  for (size_t n = 0; n < dbats.size(); ++n)
    s.saved_dbats[n] = dbats[n];
  s.saved_sdr1 = ppc.spr[SPR_SDR];
  s.saved_sr8 = ppc.sr[8];
  s.saved_sr9 = ppc.sr[9];

  const std::span<u8> installed = memory.SetPrivateRange(TABLE_PHYSICAL, u32(table.size()));
  if (installed.size() != table.size())
  {
    s = {};
    return refuse("no memory for the table");
  }
  std::ranges::copy(table, installed.begin());
  s.applying = true;
  // Install the table and segments before turning the BATs off.
  ppc.spr[SPR_SDR] = TABLE_PHYSICAL | HtabMask(table.size());
  mmu.SDRUpdated();
  ppc.sr[8] = VSID_BASE | 8;
  ppc.sr[9] = VSID_BASE | 9;
  mmu.SRUpdated();
  InvalidateDataTLB(ppc);
  // Set before DBATUpdated so the recompiled blocks skip their marks.
  g_active.store(true, std::memory_order_release);
  for (size_t n = 0; n < dbats.size(); ++n)
  {
    if (s.bats_off & (1u << n))
      ppc.spr[DbatSpr(n)] = 0;
  }
  mmu.DBATUpdated();
  s.applying = false;
  s.armed = true;

  {
    std::lock_guard lk(s_stats_mutex);
    s_stats = {};
    s_stats.armed = true;
    s_stats.pages = s.pages.size();
    s_stats.untracked = untracked;
  }
  s_c_bit_faults.store(0, std::memory_order_relaxed);
  INFO_LOG_FMT(BRAWLBACK,
               "guest pages: on, {} pages tracked and {} outside the region set through a {} KiB "
               "table at {:08x}, data BATs off {:02x}",
               s.pages.size(), untracked, table.size() / 1024, TABLE_PHYSICAL, s.bats_off);
}

void Disarm(Core::System& system)
{
  if (!s.armed)
    return;

  auto& memory = system.GetMemory();
  auto& ppc = system.GetPPCState();
  auto& mmu = system.GetMMU();

  s.applying = true;
  // Cleared before DBATUpdated so the recompiled blocks mark again.
  g_active.store(false, std::memory_order_release);
  if (!s.abandoned)
  {
    for (size_t n = 0; n < s.saved_dbats.size(); ++n)
    {
      if (s.bats_off & (1u << n))
        ppc.spr[DbatSpr(n)] = s.saved_dbats[n].upper;
    }
  }
  mmu.DBATUpdated();
  ppc.sr[8] = s.saved_sr8;
  ppc.sr[9] = s.saved_sr9;
  mmu.SRUpdated();
  ppc.spr[SPR_SDR] = s.saved_sdr1;
  mmu.SDRUpdated();
  InvalidateDataTLB(ppc);
  memory.SetPrivateRange(0, 0);
  s.applying = false;

  INFO_LOG_FMT(BRAWLBACK, "guest pages: off{}", s.abandoned ? " (the tracking had stopped)" : "");
  s = {};
  std::lock_guard lk(s_stats_mutex);
  s_stats.armed = false;
}

void Collect(Core::System& system)
{
  if (!s.armed)
    return;
  if (!Core::IsCPUThread())
  {
    ERROR_LOG_FMT(BRAWLBACK, "guest pages: a collection off the CPU thread, skipped");
    return;
  }

  const auto start = std::chrono::steady_clock::now();
  u8* const bitmap = JITDirtyBitmap::Get().entries;
  s.last_fault = 0;
  if (s.mark_all)
  {
    for (const Page& page : s.pages)
      MarkPage(bitmap, page.physical);
    s.mark_all = false;
  }
  if (s.abandoned)
    return;

  // Nothing can have been written if no guest code ran since the last collection, as with a load
  // straight after a save. Loads rewind the ticks, so they always force a full collection.
  const u64 ticks = system.GetCoreTiming().GetTicks();
  const u64 loads = s_loads.load(std::memory_order_acquire);
  if (ticks == s.last_ticks && loads == s.last_loads)
  {
    std::lock_guard lk(s_stats_mutex);
    ++s_stats.skipped;
    return;
  }
  s.last_ticks = ticks;
  s.last_loads = loads;

  auto& mmu = system.GetMMU();
  u8* const table = system.GetMemory().GetPrivateRange().data();
  const u32 keep = KeepCollections();
  const u64 collection = s.collections++;
  u64 written = 0;
  u64 cleared = 0;
  bool remap = false;
  for (const Page& page : s.pages)
  {
    u8* const second = table + page.entry_offset + 4;
    const u32 w = ReadBE(second);
    if (!(w & PTE_C))
      continue;
    MarkPage(bitmap, page.physical);
    ++written;
    if (!ClearsAt(collection, page.logical >> s.host_shift, keep))
      continue;
    WriteBE(second, w & ~PTE_C);
    ++cleared;
    if (!mmu.ClearChangedBit(page.logical, page.entry_offset))
      remap = true;
  }
  if (cleared != 0)
  {
    // Otherwise a slow store that hits the TLB wouldn't set C again.
    InvalidateDataTLB(system.GetPPCState());
    if (remap)
      mmu.PageTableUpdated();
  }

  const u64 us = static_cast<u64>(std::chrono::duration_cast<std::chrono::microseconds>(
                                      std::chrono::steady_clock::now() - start)
                                      .count());
  std::lock_guard lk(s_stats_mutex);
  ++s_stats.collects;
  s_stats.collect_pages_total += written;
  s_stats.collect_pages_max = std::max(s_stats.collect_pages_max, written);
  s_stats.collect_cleared_total += cleared;
  s_stats.remaps += remap ? 1 : 0;
  s_stats.collect_us_total += us;
  s_stats.collect_us_max = std::max(s_stats.collect_us_max, us);
}

void OnDBATsChanged(Core::System& system)
{
  if (!Active() || s.applying)
    return;
  const auto& ppc = system.GetPPCState();
  for (size_t n = 0; n < DbatCount(ppc); ++n)
  {
    const Bat bat{ppc.spr[DbatSpr(n)], ppc.spr[DbatSpr(n) + 1]};
    if (!MapsCachedRam(s.ram, bat))
      continue;
    // Stores through this BAT won't set C. Fall back to JIT marks and mark everything once to
    // cover the gap.
    g_active.store(false, std::memory_order_release);
    s.abandoned = true;
    s.mark_all = true;
    WARN_LOG_FMT(BRAWLBACK,
                 "guest pages: the game mapped cached RAM with DBAT{} again ({:08x} {:08x}); "
                 "tracking stopped, the JIT marks writes",
                 n, bat.upper, bat.lower);
    std::lock_guard lk(s_stats_mutex);
    ++s_stats.abandoned;
    return;
  }
}

void OnStateLoad()
{
  s_loads.fetch_add(1, std::memory_order_acq_rel);
}

bool HandleFault(Core::System& system, uintptr_t host_address)
{
  if (!Active())
    return false;
  // A second fault on the same address means the page didn't become writable. Let the JIT
  // backpatch it to the slow path.
  if (host_address == s.last_fault)
  {
    s.last_fault = 0;
    return false;
  }
  if (!system.GetMMU().SetChangedBitAtFault(host_address))
    return false;
  s.last_fault = host_address;
  s_c_bit_faults.fetch_add(1, std::memory_order_relaxed);
  return true;
}

Stats GetStats()
{
  std::lock_guard lk(s_stats_mutex);
  Stats out = s_stats;
  out.c_bit_faults = s_c_bit_faults.load(std::memory_order_relaxed);
  return out;
}

}  // namespace Rollback::GuestPages
