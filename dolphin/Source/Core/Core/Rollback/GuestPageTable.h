#pragma once

#include <array>
#include <atomic>
#include <cstddef>
#include <functional>
#include <optional>
#include <span>
#include <string>
#include <vector>

#include "Common/CommonTypes.h"

namespace Core
{
class System;
}

// Dirty tracking through a guest page table (PPR_DIRTY_TRACKING=guest).
//
// During a region-mode session, cached MEM1 and MEM2 are mapped through a hashed page table
// instead of the data BATs. The table sits at TABLE_PHYSICAL in memory of its own, outside the
// guest's RAM, so any RAM size works. A page's first store sets its C bit, and Collect turns C bits
// into dirty bitmap marks, replacing the JIT's per-store marks. Real-mode stores, uncached stores
// and non-CPU writes still mark the bitmap themselves.
namespace Rollback::GuestPages
{
// Nothing else lives at this physical address: no RAM, EXRAM or MMIO.
constexpr u32 TABLE_PHYSICAL = 0x30000000;
constexpr u32 TABLE_MIN_SIZE = 0x10000;
constexpr u32 TABLE_MAX_SIZE = 0x2000000;
constexpr u32 PAGE_SHIFT = 12;
constexpr u32 PAGE_SIZE = 1u << PAGE_SHIFT;
constexpr u32 VSID_BASE = 0x0BEE0;

struct Bat
{
  u32 upper = 0;
  u32 lower = 0;
};

struct Page
{
  u32 logical;
  u32 physical;
  u32 entry_offset;
};

struct Plan
{
  std::vector<Page> pages;
  u8 bats_off = 0;      // bit n set if DBATn was turned off
  std::string refusal;  // non-empty if the table can't be used
  bool full = false;     // a page found both of its groups full; a bigger table may fit
};

struct RamLayout
{
  u32 mem1_size = 0;
  u32 mem2_size = 0;
};

bool IsRam(const RamLayout& ram, u32 physical);
bool MapsCachedRam(const RamLayout& ram, const Bat& bat);

constexpr bool ValidTableSize(size_t size)
{
  return size >= TABLE_MIN_SIZE && size <= TABLE_MAX_SIZE && (size & (size - 1)) == 0;
}
constexpr u32 HtabMask(size_t table_size)
{
  return static_cast<u32>(table_size / TABLE_MIN_SIZE) - 1;
}

// Fills `table` with an entry for every RAM page the cached-RAM BATs in `dbats` map.
Plan Build(const RamLayout& ram, std::span<const Bat> dbats, std::span<u8> table);
// Build into the smallest table with an entry per RAM page, doubling it while it overflows.
Plan BuildSized(const RamLayout& ram, std::span<const Bat> dbats, std::vector<u8>& table);

std::optional<u32> FindEntry(std::span<const u8> table, u32 logical);
std::optional<u32> Walk(std::span<const u8> table, u32 logical);

bool Requested();
void SetRequestedForTest(std::optional<bool> requested);

// How many collections a written page stays writable before its C bit is cleared
// (PPR_GUEST_PAGES_KEEP, default 256).
u32 KeepCollections();
void SetKeepForTest(std::optional<u32> keep);
// Pages take turns so they don't all fault again in the same frame. Guest pages that share a host
// page share a turn (`key` is the host page number), since the host page is only writable while
// all of them are.
constexpr bool ClearsAt(u64 collection, u32 key, u32 keep)
{
  return keep <= 1 || (collection + key) % keep == 0;
}

extern std::atomic<bool> g_active;
inline bool Active()
{
  return g_active.load(std::memory_order_acquire);
}
bool SkipJitMarks(u32 feature_flags);

// `tracked` says which physical pages a save reads. The rest are mapped writable and never
// collected, unless they share a host page with a tracked one.
void Arm(Core::System& system, const std::function<bool(u32 physical)>& tracked = {});
void Disarm(Core::System& system);
// CPU thread only.
void Collect(Core::System& system);
void OnStateLoad();
void OnDBATsChanged(Core::System& system);
bool HandleFault(Core::System& system, uintptr_t host_address);

struct Stats
{
  bool armed = false;
  u64 pages = 0;
  u64 untracked = 0;
  u64 collects = 0;
  u64 collect_pages_total = 0;
  u64 collect_pages_max = 0;
  u64 collect_cleared_total = 0;
  u64 remaps = 0;
  u64 skipped = 0;
  u64 collect_us_total = 0;
  u64 collect_us_max = 0;
  u64 c_bit_faults = 0;
  u64 abandoned = 0;
};
Stats GetStats();

}  // namespace Rollback::GuestPages
