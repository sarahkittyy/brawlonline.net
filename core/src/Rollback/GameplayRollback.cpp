// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Rollback/GameplayRollback.h"

#include "BrawlOnline/Engine.h"

#include <algorithm>
#include <atomic>
#include <bit>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <mutex>

#include <picojson.h>
#include <xxhash.h>

#include "Common/CommonPaths.h"
#include "Common/FileUtil.h"
#include "Common/Hash.h"
#include "Common/Logging/Log.h"
#include "Common/StringUtil.h"
#include "Common/Swap.h"
#include "Common/Timer.h"
#include "Core/Core.h"
#include "BrawlOnline/Config/OnlineSettings.h"
#include "BrawlOnline/Online/OnlineClient.h"
#include "BrawlOnline/Online/QuickChat.h"
#include "BrawlOnline/Online/Rooms.h"
#include "Core/NetPlayClient.h"
#include "Core/Rollback/MachineSession.h"
#include "BrawlOnline/Rollback/GameplaySession.h"
#include "Core/Rollback/InputTrace.h"
#include "Core/Rollback/InputSuggest.h"
#include "Core/Rollback/InputSuggestSource.h"
#include "Core/Debugger/OSThread.h"
#include "Core/Harness/Harness.h"
#include "Core/HW/GCPad.h"
#include "Core/HW/Memmap.h"
#include "Core/PowerPC/MMU.h"
#include "Core/PowerPC/PowerPC.h"
#include "Core/System.h"
#include "InputCommon/GCAdapter.h"

namespace Gprb
{
// ---------------------------------------------------------------------------------------------
// Guest reads

bool IsMemAddr(u32 addr, u32 size)
{
  const u64 end = static_cast<u64>(addr) + size;
  if (addr >= 0x80000000u && end <= 0x81800000u)
    return true;
  if (addr >= 0x90000000u && end <= 0x94000000u)
    return true;
  return false;
}

const u8* Guest::Ptr(u32 addr, u32 size) const
{
  if (!IsMemAddr(addr, size))
    return nullptr;
  const std::span<u8> span = m_memory.GetSpanForAddress(addr);
  if (!span.data() || span.size() < size)
    return nullptr;
  return span.data();
}

std::optional<u32> Guest::U32(u32 addr) const
{
  const u8* p = Ptr(addr, 4);
  if (!p)
    return std::nullopt;
  u32 v;
  std::memcpy(&v, p, 4);
  return Common::swap32(v);
}

std::optional<u32> Guest::Ptr32(u32 addr) const
{
  const auto v = U32(addr);
  if (!v || !IsMemAddr(*v))
    return std::nullopt;
  return v;
}

std::optional<std::string> Guest::CStr(u32 addr, u32 max_len) const
{
  std::string out;
  for (u32 i = 0; i < max_len; ++i)
  {
    const u8* p = Ptr(addr + i, 1);
    if (!p)
      return std::nullopt;
    if (*p == 0)
      return out;
    out.push_back(static_cast<char>(*p));
  }
  return std::nullopt;
}

static std::optional<u32> CurrentScene(const Guest& g)
{
  const auto manager = g.Ptr32(Addr::SCENE_MANAGER_PTR);
  if (!manager)
    return std::nullopt;
  return g.Ptr32(*manager + 4);
}

std::string CurrentSceneName(const Guest& g)
{
  const auto scene = CurrentScene(g);
  if (!scene)
    return {};
  const auto name_ptr = g.Ptr32(*scene);
  if (!name_ptr)
    return {};
  return g.CStr(*name_ptr, 32).value_or("");
}

// Brawl's online waiting room (docs/game-code.md, "The waiting room"): the scMelee that
// sqNetAnyOkiraku's state 5 sets up on the Online Training stage, where the player plays alone
// while matchmaking searches. It is never an online match, so it is no match scene here: no
// rollback session starts in it, even once the opponent is connected. gmGlobalModeMelee+0x1A is
// the stage kind; state 5 writes it before the room loads, the match setup after the room.
// The stage is P+'s Training Room, which a match can be played on too (bug #35, 2026-10-16: a
// room's loser picked it, and no session ran in that game: each machine played on alone). The
// room is a one-player match (state 5's players 1-6 none); every online match has two players
// or more.
constexpr u16 STAGE_ONLINE_TRAINING = 0x37;
constexpr u32 MM_PLAYERS = 0x98, MM_PLAYER_SIZE = 0x5C, MM_PLAYER_STATE = 0x01;
constexpr u8 PLAYER_STATE_HUMAN = 0;  // 1 CPU; above: no player

bool IsWaitingRoom(const Guest& g)
{
  const auto gg = g.Ptr32(Addr::GAME_GLOBAL_PTR);
  if (!gg)
    return false;
  const auto mm = g.Ptr32(*gg + Addr::GG_MODE_MELEE);
  if (!mm)
    return false;
  const u8* p = g.Ptr(*mm, MM_PLAYERS + 4 * MM_PLAYER_SIZE);
  if (!p || static_cast<u16>(p[0x1A] << 8 | p[0x1B]) != STAGE_ONLINE_TRAINING)
    return false;
  // (The room may have a CPU to fight; a match never has one.)
  int humans = 0;
  for (u32 i = 0; i < 4; ++i)
  {
    if (p[MM_PLAYERS + i * MM_PLAYER_SIZE + MM_PLAYER_STATE] == PLAYER_STATE_HUMAN)
      ++humans;
  }
  return humans < 2;
}

bool IsSceneMelee(const Guest& g)
{
  return CurrentSceneName(g) == "scMelee" && !IsWaitingRoom(g);
}

// The scene a pending change switches to (gfSceneManager: +0x4 the current scene, +0x8 this one).
static std::string NextSceneName(const Guest& g)
{
  const auto manager = g.Ptr32(Addr::SCENE_MANAGER_PTR);
  if (!manager)
    return {};
  const auto next = g.Ptr32(*manager + 8);
  if (!next)
    return {};
  const auto name_ptr = g.Ptr32(*next);
  return name_ptr ? g.CStr(*name_ptr, 32).value_or("") : std::string{};
}

bool IsNextSceneMelee(const Guest& g)
{
  return NextSceneName(g) == "scMelee" && !IsWaitingRoom(g);
}

bool IsSceneResults(const Guest& g)
{
  return CurrentSceneName(g) == "scVsResult" || NextSceneName(g) == "scVsResult";
}

std::vector<HeapInfo> ReadHeapTable(const Guest& g)
{
  std::vector<HeapInfo> out;
  for (u32 i = 1; i < Addr::HEAP_INFO_COUNT; ++i)
  {
    const u32 entry = Addr::HEAP_INFOS + 16 * i;
    const auto name_p = g.U32(entry);
    const auto pool = g.U32(entry + 4);
    const auto size = g.U32(entry + 8);
    if (!name_p || !pool || !size || !IsMemAddr(*pool) || !IsMemAddr(*name_p) || *size == 0)
      continue;
    if (!IsMemAddr(*pool, *size))
      continue;
    const auto name = g.CStr(*name_p, 40);
    if (!name || name->empty())
      continue;
    if (!std::all_of(name->begin(), name->end(), [](char c) { return c >= 0x20 && c < 0x7f; }))
      continue;
    out.push_back({i, *name, *pool, *pool + *size});
  }
  return out;
}

std::vector<std::pair<u32, u32>> ReadFreeBlocks(const Guest& g, const HeapInfo& heap)
{
  // gfMemoryPool sits at the heap's start; +0x20 is its sentinel block (size 0). Blocks follow each
  // other up to the heap's end, each with a 0x20-byte header: +0 the pool, +4 the size with the
  // header, +8 the next free block (the list starts at the sentinel and ends back at it).
  constexpr u32 HEADER = 0x20;
  const auto in_heap = [&](u32 a) {
    return a > heap.start && a % 4 == 0 && a < heap.end && heap.end - a >= HEADER;
  };
  const auto sentinel = g.U32(heap.start + 0x20);
  if (!sentinel || !in_heap(*sentinel) || g.U32(*sentinel + 4) != 0u)
    return {};
  // Every block, and that they fill the heap: a list that does not add up is not touched.
  std::vector<std::pair<u32, u32>> blocks;
  for (u32 a = *sentinel + HEADER; a != heap.end;)
  {
    if (!in_heap(a) || g.U32(a) != heap.start)
      return {};
    const u32 size = g.U32(a + 4).value_or(0);
    if (size < HEADER || size % 4 != 0 || size > heap.end - a)
      return {};
    blocks.emplace_back(a, size);
    a += size;
  }
  std::vector<std::pair<u32, u32>> out;
  for (u32 f = g.U32(*sentinel + 8).value_or(0); f != 0 && f != *sentinel;
       f = g.U32(f + 8).value_or(0))
  {
    const auto it = std::lower_bound(blocks.begin(), blocks.end(), std::pair<u32, u32>(f, 0));
    if (it == blocks.end() || it->first != f || out.size() >= blocks.size())
      return {};
    if (it->second > HEADER)
      out.emplace_back(f + HEADER, it->second - HEADER);
  }
  return out;
}

namespace
{
// P+'s records of the fighters' variables: 0x880 bytes for each of the four ports.
constexpr u32 FIGHTER_VARIABLES = 0x935F0000;
constexpr u32 FIGHTER_VARIABLES_SIZE = 4 * 0x880;

// Whether the build keeps the variables there: its code at the fighter's constructor
// (sora_melee 0x80585540) loads the records' address in its first instructions.
bool HasFighterVariableRecords(const Guest& g)
{
  constexpr u32 HOOK = 0x80585540;
  const u32 branch = g.U32(HOOK).value_or(0);
  if (branch >> 26 != 18 || (branch & 3) != 0)
    return false;
  const u32 target = HOOK + static_cast<u32>(static_cast<s32>(branch << 6) >> 6);
  for (u32 i = 0; i < 16; ++i)
  {
    // lis rX, 0x935F
    if ((g.U32(target + 4 * i).value_or(0) & 0xFC1FFFFF) == (0x3C000000 | FIGHTER_VARIABLES >> 16))
      return true;
  }
  return false;
}

u32 ClearFighterVariables(Memory::MemoryManager& memory, const Guest& g)
{
  if (!HasFighterVariableRecords(g))
    return 0;
  const u8* p = g.Ptr(FIGHTER_VARIABLES, FIGHTER_VARIABLES_SIZE);
  if (!p)
    return 0;
  const u32 stale = FIGHTER_VARIABLES_SIZE -
                    static_cast<u32>(std::count(p, p + FIGHTER_VARIABLES_SIZE, u8{0}));
  if (stale != 0)
  {
    const std::vector<u8> zeros(FIGHTER_VARIABLES_SIZE);
    memory.CopyToEmu(FIGHTER_VARIABLES, zeros.data(), zeros.size());
  }
  return stale;
}
}  // namespace

u32 TaskIdCounterFrom(u32 wanted, std::span<const u32> live_ids)
{
  u32 next = wanted;
  for (const u32 id : live_ids)
  {
    if (id >= next && id < KEPT_TASK_ID_BASE)
      next = id + 1;
  }
  return next;
}

FreeMemoryFill FillFreeMatchMemory(Memory::MemoryManager& memory)
{
  constexpr u8 FILL = 0xCC;
  // (The names are the game's own. Articles live in their fighter's heap.)
  static constexpr std::array<std::string_view, 9> HEAPS = {
      "Fighter1Instance", "Fighter2Instance", "Fighter3Instance", "Fighter4Instance",
      "FighterTechqniq",  "ItemInstance",     "StageInstance",    "Physics",
      "InfoInstance"};
  const Guest g(memory);
  FreeMemoryFill out;
  std::vector<u8> fill;
  for (const HeapInfo& heap : ReadHeapTable(g))
  {
    if (std::find(HEAPS.begin(), HEAPS.end(), heap.name) == HEAPS.end())
      continue;
    ++out.heaps;
    for (const auto& [addr, size] : ReadFreeBlocks(g, heap))
    {
      const u8* p = g.Ptr(addr, size);
      if (!p)
        continue;
      out.bytes += size;
      const u32 stale = size - static_cast<u32>(std::count(p, p + size, FILL));
      if (stale == 0)
        continue;
      out.stale += stale;
      if (fill.size() < size)
        fill.resize(size, FILL);
      memory.CopyToEmu(addr, fill.data(), size);
    }
  }
  out.fighter_variables = ClearFighterVariables(memory, g);
  return out;
}

std::vector<ModuleSection> ReadModuleSections(const Guest& g)
{
  std::vector<ModuleSection> out;
  std::vector<u32> seen;
  auto mod = g.Ptr32(Addr::OS_MODULE_LIST_HEAD);
  while (mod && seen.size() < 64 && std::find(seen.begin(), seen.end(), *mod) == seen.end())
  {
    seen.push_back(*mod);
    const u32 m = *mod;
    const auto id = g.U32(m);
    const auto next = g.U32(m + 4);
    const auto num_sections = g.U32(m + 0xC);
    const auto section_info = g.U32(m + 0x10);
    const u8* bss_sec_p = g.Ptr(m + 0x33, 1);
    if (!id || !num_sections || !section_info || !bss_sec_p || *num_sections > 64)
      break;
    for (u32 i = 0; i < *num_sections; ++i)
    {
      const auto off = g.U32(*section_info + 8 * i);
      const auto size = g.U32(*section_info + 8 * i + 4);
      if (!off || !size || *size == 0)
        continue;
      const u32 addr = *off & ~1u;
      if (!IsMemAddr(addr, *size))
        continue;
      out.push_back({*id, i, addr, *size, (*off & 1) != 0, i == *bss_sec_p});
    }
    if (!next || *next == 0)
      break;
    mod = IsMemAddr(*next) ? std::optional<u32>(*next) : std::nullopt;
  }
  return out;
}

std::vector<Range> ReadSoundHeaps(const Guest& g)
{
  // sndHeapSys (0x504 bytes): +0x000 30 records of the loaded sound groups (0x14 each: +4 group,
  // +0x10 in use), +0x258 12 nw4r::snd::SoundHeap (0x2C each: vtable, an OSMutex at +4, the
  // FrameHeap's head pointer and section list at +0x1C), +0x474 each heap's base, +0x4A4 its
  // size, +0x4D4 its use. The frame heaps keep their head ('FRMH', the allocation pointers) at
  // their base and their section and block records inside, next to the sound data. Only a sound
  // group load or free writes there during a match (none of it changes from frame to frame), and
  // none is in flight at a save or a load (RunIoWait). The mutexes stay out all the same.
  std::vector<Range> out;
  constexpr u32 HEAP_SYS_SIZE = 0x504, HEAPS = 0x258, HEAP_SIZE = 0x2C, HEAP_COUNT = 12;
  const auto snd = g.Ptr32(Addr::SND_SYSTEM_PTR);
  const auto hs = snd ? g.Ptr32(*snd + Addr::SND_HEAP_SYS) : std::nullopt;
  if (!hs || !IsMemAddr(*hs, HEAP_SYS_SIZE))
    return out;
  out.push_back({*hs, HEAPS, "sndHeapSys groups"});
  for (u32 i = 0; i < HEAP_COUNT; ++i)
    out.push_back({*hs + HEAPS + HEAP_SIZE * i + 0x1C, 0x10, "sndHeapSys frame heap"});
  const u32 arrays = HEAPS + HEAP_SIZE * HEAP_COUNT;
  out.push_back({*hs + arrays, HEAP_SYS_SIZE - arrays, "sndHeapSys heaps"});
  for (u32 i = 0; i < HEAP_COUNT; ++i)
  {
    const auto base = g.U32(*hs + 0x474 + 4 * i);
    const auto size = g.U32(*hs + 0x4A4 + 4 * i);
    if (!base || !size || *base == 0 || *size == 0 || *size > 0x01000000 ||
        !IsMemAddr(*base, *size))
    {
      continue;
    }
    out.push_back({*base, *size, fmt::format("sound heap {}", i)});
  }
  return out;
}

std::vector<Range> ReadSoundGroupTable(const Guest& g)
{
  // nw4r::snd::SoundArchivePlayer (*g_sndSystem +0x18C) keeps each loaded group's address in its
  // group table (+0x14: u32 count, then {address, wave data address} per group). LoadGroup returns
  // at once when a group's address is set, and a free clears the addresses inside the freed memory
  // (SoundHeap's dispose callback). The table sits outside the sound heaps: a rollback across an
  // All-Star fighter change put the heaps and sndHeapSys back with the old fighter's group in them
  // while the table still had the new fighter's group at that address, so the re-run's load was
  // skipped and the new fighter played the old one's sounds from it (2026-10-30: Captain Falcon
  // after Jigglypuff played Sing's sound on his neutral B).
  std::vector<Range> out;
  const auto snd = g.Ptr32(Addr::SND_SYSTEM_PTR);
  const auto table = snd ? g.Ptr32(*snd + Addr::SND_ARCHIVE_PLAYER + Addr::SAP_GROUP_TABLE) : std::nullopt;
  const auto count = table ? g.U32(*table) : std::nullopt;
  if (!count || *count == 0 || *count > 0x10000 || !IsMemAddr(*table, 4 + 8 * *count))
    return out;
  out.push_back({*table, 4 + 8 * *count, "nw4r group address table"});
  return out;
}

// Calls fn(port, entry) for each of the match's own ftEntries (ReadFighterFields' note below).
template <typename Fn>
static void ForEachMatchEntry(const Guest& g, Fn&& fn)
{
  const auto entries = g.Ptr32(0x80624780u);
  if (!entries)
    return;
  u32 ports = 0;
  if (const auto gg = g.Ptr32(Addr::GAME_GLOBAL_PTR))
  {
    if (const auto mm = g.Ptr32(*gg + Addr::GG_MODE_MELEE))
    {
      if (const u8* p = g.Ptr(*mm, Addr::MODE_MELEE_SIZE))
      {
        for (u32 port = 0; port < 4; ++port)
        {
          const u8 state = p[0x98 + port * 0x5C + 0x01];  // gmPlayerInitData: 0 human, 1 CPU, 3 none
          if (state == 0 || state == 1)
            ports |= 1u << port;
        }
      }
    }
  }
  const u32 players = static_cast<u32>(std::popcount(ports));
  const u32 count = std::min<u32>({g.U32(0x80624784u).value_or(0), 9u, players});
  u32 seen = 0;
  for (u32 k = 0; k < count; ++k)
  {
    const u32 entry = *entries + k * 0x244u;
    // ftEntry::m_entryId (+0x04) is -1 once an entry is freed; its player number stays.
    const auto entry_id = g.U32(entry + 0x04);
    const auto player = g.U32(entry + 0x58);
    if (!entry_id || *entry_id == 0xFFFFFFFFu || !player || *player >= 4 ||
        !(ports & (1u << *player)) || (seen & (1u << *player)))
    {
      continue;
    }
    seen |= 1u << *player;
    fn(*player, entry);
  }
}

FighterFields ReadFighterFields(const Guest& g)
{
  // ftEntryManager* at 0x80624780 -> ftEntry entries[4], stride 0x244: +0x0A u8 active instance,
  // +0x28 ftOwner*, +0x30 + 8*k {u32 kind, Fighter*}. ftOwner -> +0 data -> +0x24 damage, +0x34
  // stocks. Fighter -> +0x60 accesser -> +0xD8 enumeration -> +0x0C posture (+0x0C x, +0x10 y),
  // +0x70 status (+0x34 kind). See Rollback::CalculateDesyncChecksums.
  // The entries are not indexed by port: a match has 9, the used ones first in port order, with
  // none for an empty port (P1 + P3 + P4: entries 0, 1, 2), so each entry's player number (+0x58)
  // says whose it is (docs/nplayer/setup.md).
  //
  // Entries a match does not use keep what an earlier match left in them: after a 4-player match,
  // a 2-player match's entries 2 and 3 still carry player numbers 2 and 3 and stale owner and
  // fighter pointers, on that machine only (another machine that never played 4 players has none
  // there). Read as the match's fighters, they made the confirmed checksum differ from session
  // frame 0 between a machine that had played offline 4-player Versus and one that had not
  // (staging, 2026-10-10: a desync at frame 0). So only the match's own entries count: the first
  // n, n = the players in the match's setup (gmGlobalModeMelee, state human or CPU), each for a
  // port the setup has, the first entry for a port winning, and never a freed one (entry id -1:
  // the 2-player match's entries 2 and 3 above; docs/gameplay-rollback-status.md, Phase 15).
  FighterFields out{};
  for (auto& f : out)
    f[0] = 0xff;
  ForEachMatchEntry(g, [&](u32 port, u32 entry) {
    auto& f = out[port];
    const u8* inst = g.Ptr(entry + 0x0a, 1);
    f[0] = inst ? *inst : 0xff;
    if (const auto owner = g.Ptr32(entry + 0x28))
    {
      if (const auto data = g.Ptr32(*owner))
      {
        f[1] = g.U32(*data + 0x24).value_or(0);
        f[2] = g.U32(*data + 0x34).value_or(0);
      }
    }
    if (f[0] < 4)
    {
      if (const auto fighter = g.Ptr32(entry + 0x34 + 8 * f[0]))
      {
        if (const auto acc = g.Ptr32(*fighter + 0x60))
        {
          if (const auto en = g.Ptr32(*acc + 0xd8))
          {
            if (const auto posture = g.Ptr32(*en + 0x0c))
            {
              f[3] = g.U32(*posture + 0x0c).value_or(0);
              f[4] = g.U32(*posture + 0x10).value_or(0);
            }
            if (const auto status = g.Ptr32(*en + 0x70))
              f[5] = g.U32(*status + 0x34).value_or(0);
          }
        }
      }
    }
  });
  return out;
}

std::array<u32, 4> ReadLedgeGrabs(const Guest& g)
{
  std::array<u32, 4> out{};
  ForEachMatchEntry(g, [&](u32 port, u32 entry) {
    if (const auto owner = g.Ptr32(entry + 0x28))
    {
      if (const auto data = g.Ptr32(*owner))
        out[port] = g.U32(*data + Addr::OWNER_LEDGE_GRABS).value_or(0);
    }
  });
  return out;
}

u32 FightersCrc(const FighterFields& f)
{
  // Same byte order as Rollback::FighterChecksum (host-order u32s).
  u32 crc = Common::StartCRC32();
  for (const auto& port : f)
    crc = Common::UpdateCRC32(crc, reinterpret_cast<const u8*>(port.data()), sizeof(port));
  return crc;
}

bool IsGameSet(const Guest& g)
{
  const auto scene = CurrentScene(g);
  if (!scene || !IsSceneMelee(g))
    return false;
  const auto rule = g.Ptr32(*scene + Addr::SCM_OPERATOR_RULE_MELEE);
  if (!rule)
    return false;
  const u8* p = g.Ptr(*rule + Addr::OPR_IS_GAME_SET, 1);
  return p && *p != 0;
}

bool SuddenDeathFollows(const Guest& g)
{
  const auto scene = CurrentScene(g);
  if (!scene || !IsSceneMelee(g))
    return false;
  const auto rule = g.Ptr32(*scene + Addr::SCM_OPERATOR_RULE_MELEE);
  const auto cond = rule ? g.Ptr32(*rule + Addr::OPR_CONDITION) : std::nullopt;
  const auto info = rule ? g.Ptr32(*rule + Addr::OPR_RESULT_INFO) : std::nullopt;
  const u8* c = cond ? g.Ptr(*cond, 0x15) : nullptr;
  const u8* r = info ? g.Ptr(*info, 0x11) : nullptr;
  if (!c || !r)
    return false;
  // isSuddenDeath: only in the modes whose kind (gmGlobalModeMelee +8, bits 2-7) is 0, 1, 0xE,
  // 0x17, 0x18 or 0x1C (Versus, and online's), and not with +0x14 set; then the result info's
  // number of players ranked first (+0xF), of teams in a team battle (+2 set: +0x10), above 1.
  const u8 kind = (c[8] >> 2) & 0x3F;
  if (kind != 0 && kind != 1 && kind != 0xE && kind != 0x17 && kind != 0x18 && kind != 0x1C)
    return false;
  if (c[0x14] != 0)
    return false;
  return (r[2] != 0 ? r[0x10] : r[0xF]) > 1;
}

std::optional<u32> RankedFirstAddr(const Guest& g)
{
  const auto scene = CurrentScene(g);
  if (!scene || !IsSceneMelee(g))
    return std::nullopt;
  const auto rule = g.Ptr32(*scene + Addr::SCM_OPERATOR_RULE_MELEE);
  const auto info = rule ? g.Ptr32(*rule + Addr::OPR_RESULT_INFO) : std::nullopt;
  const u8* r = info ? g.Ptr(*info, 0x11) : nullptr;
  if (!r)
    return std::nullopt;
  return *info + (r[2] != 0 ? 0x10u : 0x0Fu);
}

bool StockTimeOut(const Guest& g)
{
  const auto scene = CurrentScene(g);
  if (!scene || !IsSceneMelee(g))
    return false;
  const auto gg = g.Ptr32(Addr::GAME_GLOBAL_PTR);
  const auto mm = gg ? g.Ptr32(*gg + Addr::GG_MODE_MELEE) : std::nullopt;
  const u8* m = mm ? g.Ptr(*mm, Addr::MODE_MELEE_SIZE) : nullptr;
  const auto limit = mm ? g.U32(*mm + Addr::MM_TIME_LIMIT) : std::nullopt;
  if (!m || (m[0x09] >> 5) != 1 || !limit || static_cast<s32>(*limit) <= 0)
    return false;
  const auto rule = g.Ptr32(*scene + Addr::SCM_OPERATOR_RULE_MELEE);
  const auto left = rule ? g.U32(*rule + Addr::OPR_REMAINING_FRAMES) : std::nullopt;
  return left && *left == 0;
}

bool GameSetEndingOver(const Guest& g)
{
  const auto scene = CurrentScene(g);
  if (!scene || !IsSceneMelee(g))
    return true;
  const auto rule = g.Ptr32(*scene + Addr::SCM_OPERATOR_RULE_MELEE);
  const u8* p = rule ? g.Ptr(*rule + Addr::OPR_STATE, 1) : nullptr;
  return !p || *p == 5;
}

bool SceneShowsGameSet(const Guest& g)
{
  const auto scene = CurrentScene(g);
  if (!scene || !IsSceneMelee(g))
    return false;
  const u8* p = g.Ptr(*scene + Addr::SCM_STATE_FLAGS, 1);
  return p && (*p & Addr::SCM_GAME_SET_FLAG) != 0;
}

u32 RemainingFrames(const Guest& g)
{
  const auto scene = CurrentScene(g);
  if (!scene || !IsSceneMelee(g))
    return 0;
  const auto gg = g.Ptr32(Addr::GAME_GLOBAL_PTR);
  const auto mm = gg ? g.Ptr32(*gg + Addr::GG_MODE_MELEE) : std::nullopt;
  const auto limit = mm ? g.U32(*mm + Addr::MM_TIME_LIMIT) : std::nullopt;
  if (!limit || static_cast<s32>(*limit) <= 0)
    return 0;
  const auto rule = g.Ptr32(*scene + Addr::SCM_OPERATOR_RULE_MELEE);
  const u32 left = rule ? g.U32(*rule + Addr::OPR_REMAINING_FRAMES).value_or(0) : 0;
  // A timer that ran out reads 1, so that 0 always means "no time limit".
  return std::max<u32>(left, 1);
}

bool IsQuitRequested(const Guest& g)
{
  const auto scene = CurrentScene(g);
  if (!scene || !IsSceneMelee(g))
    return false;
  const auto info = g.Ptr32(*scene + Addr::SCM_OPERATOR_INFO);
  if (!info)
    return false;
  const auto name = g.Ptr32(*info);
  if (!name || g.CStr(*name, 32).value_or("") != "StOperatorInfoMelee")
    return false;
  const u8* p = g.Ptr(*info + Addr::OPI_FLAGS, 1);
  return p && (*p & Addr::OPI_QUIT) != 0;
}

// ---------------------------------------------------------------------------------------------
// Region sets

static std::optional<u32> JsonU32(const picojson::value& v)
{
  if (v.is<double>())
    return static_cast<u32>(v.get<double>());
  if (v.is<std::string>())
  {
    u32 out = 0;
    if (TryParse(v.get<std::string>(), &out))
      return out;
  }
  return std::nullopt;
}

std::optional<std::string> ParseRegionSet(const std::string& json, RegionSetSpec* out)
{
  picojson::value root;
  const std::string err = picojson::parse(root, json);
  if (!err.empty())
    return "region set JSON: " + err;
  if (!root.is<picojson::object>())
    return "region set JSON must be an object";
  const auto& obj = root.get<picojson::object>();
  RegionSetSpec spec;
  auto get = [&](const char* key) -> const picojson::value* {
    const auto it = obj.find(key);
    return it == obj.end() ? nullptr : &it->second;
  };
  if (const auto* v = get("name"); v && v->is<std::string>())
    spec.name = v->get<std::string>();
  if (const auto* v = get("heaps"); v && v->is<picojson::array>())
  {
    for (const auto& h : v->get<picojson::array>())
      if (h.is<std::string>())
        spec.heaps.push_back(h.get<std::string>());
  }
  if (const auto* v = get("remove_heaps"); v && v->is<picojson::array>())
  {
    for (const auto& h : v->get<picojson::array>())
      if (h.is<std::string>())
        spec.remove_heaps.push_back(h.get<std::string>());
  }
  if (const auto* v = get("rel_data"); v && v->is<bool>())
    spec.rel_data = v->get<bool>();
  if (const auto* v = get("sound_heaps"); v && v->is<bool>())
    spec.sound_heaps = v->get<bool>();
  if (const auto* v = get("sound_group_table"); v && v->is<bool>())
    spec.sound_group_table = v->get<bool>();
  // "add": [[addr, size, label], ...] or [{"addr":..,"size":..,"label":..}, ...]
  if (const auto* v = get("add"); v && v->is<picojson::array>())
  {
    for (const auto& e : v->get<picojson::array>())
    {
      Range r{};
      if (e.is<picojson::array>() && e.get<picojson::array>().size() >= 2)
      {
        const auto& a = e.get<picojson::array>();
        const auto addr = JsonU32(a[0]);
        const auto size = JsonU32(a[1]);
        if (!addr || !size)
          return "bad entry in 'add'";
        r = {*addr, *size, a.size() > 2 && a[2].is<std::string>() ? a[2].get<std::string>() : ""};
      }
      else if (e.is<picojson::object>())
      {
        const auto& o = e.get<picojson::object>();
        const auto ia = o.find("addr");
        const auto is = o.find("size");
        if (ia == o.end() || is == o.end())
          return "entry in 'add' needs addr and size";
        const auto addr = JsonU32(ia->second);
        const auto size = JsonU32(is->second);
        if (!addr || !size)
          return "bad entry in 'add'";
        const auto il = o.find("label");
        r = {*addr, *size,
             il != o.end() && il->second.is<std::string>() ? il->second.get<std::string>() : ""};
      }
      else
      {
        return "bad entry in 'add'";
      }
      if (!IsMemAddr(r.addr, r.size))
        return fmt::format("range {:#x}+{:#x} is not in MEM1/MEM2", r.addr, r.size);
      spec.add.push_back(std::move(r));
    }
  }
  if (const auto* v = get("remove"); v && v->is<picojson::array>())
  {
    for (const auto& e : v->get<picojson::array>())
    {
      if (!e.is<picojson::array>() || e.get<picojson::array>().size() < 2)
        return "bad entry in 'remove'";
      const auto& a = e.get<picojson::array>();
      const auto addr = JsonU32(a[0]);
      const auto size = JsonU32(a[1]);
      if (!addr || !size)
        return "bad entry in 'remove'";
      spec.remove.emplace_back(*addr, *size);
    }
  }
  // "exclude": [[addr, size, label], ...]: bytes a load never writes, even where they share a
  // 64-byte granule with the set (RollbackManager::BeginRegionMode).
  if (const auto* v = get("exclude"); v && v->is<picojson::array>())
  {
    for (const auto& e : v->get<picojson::array>())
    {
      if (!e.is<picojson::array>() || e.get<picojson::array>().size() < 2)
        return "bad entry in 'exclude'";
      const auto& a = e.get<picojson::array>();
      const auto addr = JsonU32(a[0]);
      const auto size = JsonU32(a[1]);
      if (!addr || !size)
        return "bad entry in 'exclude'";
      spec.exclude.push_back(
          {*addr, *size, a.size() > 2 && a[2].is<std::string>() ? a[2].get<std::string>() : ""});
    }
  }
  *out = std::move(spec);
  return std::nullopt;
}

std::optional<std::string> LoadRegionSet(const std::string& name_or_path, RegionSetSpec* out)
{
  std::string path = name_or_path;
  if (path.find('/') == std::string::npos && path.find('\\') == std::string::npos)
  {
    path = File::GetSysDirectory() + "Rollback/" + name_or_path;
    if (path.size() < 5 || path.substr(path.size() - 5) != ".json")
      path += ".json";
  }
  std::string json;
  if (!File::ReadFileToString(path, json))
    return "cannot read region set " + path;
  auto err = ParseRegionSet(json, out);
  if (!err && out->name.empty())
    out->name = name_or_path;
  return err;
}

static std::vector<Range> SubtractHoles(std::vector<Range> in,
                                        const std::vector<std::pair<u32, u32>>& holes)
{
  for (const auto& [ha, hn] : holes)
  {
    const u64 he = static_cast<u64>(ha) + hn;
    std::vector<Range> next;
    for (const Range& r : in)
    {
      const u64 re = static_cast<u64>(r.addr) + r.size;
      if (he <= r.addr || ha >= re)
      {
        next.push_back(r);
        continue;
      }
      if (ha > r.addr)
        next.push_back({r.addr, ha - r.addr, r.label});
      if (he < re)
        next.push_back({static_cast<u32>(he), static_cast<u32>(re - he), r.label});
    }
    in = std::move(next);
  }
  return in;
}

std::vector<Range> ResolveRegionSet(const Guest& g, const RegionSetSpec& spec)
{
  std::vector<Range> rs;
  const auto heaps = ReadHeapTable(g);
  for (const auto& h : heaps)
  {
    if (std::find(spec.heaps.begin(), spec.heaps.end(), h.name) != spec.heaps.end())
      rs.push_back({h.start, h.end - h.start, h.name});
  }
  if (spec.rel_data)
  {
    for (const auto& s : ReadModuleSections(g))
    {
      if (!s.exec)
        rs.push_back({s.addr, s.size, fmt::format("rel{}.{}", s.module_id, s.bss ? "bss" : "data")});
    }
  }
  if (spec.sound_heaps)
  {
    for (auto& r : ReadSoundHeaps(g))
      rs.push_back(std::move(r));
  }
  if (spec.sound_group_table)
  {
    for (auto& r : ReadSoundGroupTable(g))
      rs.push_back(std::move(r));
  }
  for (const auto& r : spec.add)
    rs.push_back(r);

  std::vector<std::pair<u32, u32>> holes = spec.remove;
  for (const auto& h : heaps)
  {
    if (std::find(spec.remove_heaps.begin(), spec.remove_heaps.end(), h.name) !=
        spec.remove_heaps.end())
    {
      holes.emplace_back(h.start, h.end - h.start);
    }
  }
  rs = SubtractHoles(std::move(rs), holes);

  std::sort(rs.begin(), rs.end(), [](const Range& a, const Range& b) { return a.addr < b.addr; });
  std::vector<Range> merged;
  for (const Range& r : rs)
  {
    if (r.size == 0)
      continue;
    if (!merged.empty() &&
        static_cast<u64>(merged.back().addr) + merged.back().size >= r.addr)
    {
      const u64 end = std::max<u64>(static_cast<u64>(merged.back().addr) + merged.back().size,
                                    static_cast<u64>(r.addr) + r.size);
      merged.back().size = static_cast<u32>(end - merged.back().addr);
      continue;
    }
    merged.push_back(r);
  }
  return merged;
}

std::vector<Range> SharedGranuleEdges(const std::vector<Range>& parts, const std::vector<Range>& set)
{
  constexpr u32 GRANULE = 64;  // ROLLBACK_PAGE_SIZE
  std::vector<std::pair<u32, u32>> covered;
  for (const Range& r : set)
    covered.emplace_back(r.addr, r.size);
  std::vector<Range> out;
  for (const Range& p : parts)
  {
    if (p.size == 0)
      continue;
    const u32 end = p.addr + p.size;
    if (const u32 first = p.addr & ~(GRANULE - 1); first != p.addr)
      out.push_back({first, p.addr - first, "beside " + p.label});
    if (const u32 last = (end + GRANULE - 1) & ~(GRANULE - 1); last != end)
      out.push_back({end, last - end, "beside " + p.label});
  }
  return SubtractHoles(std::move(out), covered);
}

std::vector<Range> ResolveExclusions(const Guest& g, const RegionSetSpec& spec,
                                     const std::vector<Range>& set)
{
  // The group address table ends at 0x9033EA64 and nw4r's first SeqSound begins there. That slot is
  // the last one its pool of 8 hands out, so only 8 sequence sounds at once use it; then a load that
  // took the whole granule put its first 0x1C bytes back too (its vtable, player and handles), a
  // free slot's while SoundPlayer::Update still had the sound in its list, and the game called a
  // null vtable (bug report #961). sndHeapSys's ranges leave out its SoundHeaps' mutexes the same way.
  std::vector<Range> out = spec.exclude;
  std::vector<Range> sound;
  if (spec.sound_heaps)
    sound = ReadSoundHeaps(g);
  if (spec.sound_group_table)
  {
    for (auto& r : ReadSoundGroupTable(g))
      sound.push_back(std::move(r));
  }
  for (auto& r : SharedGranuleEdges(sound, set))
    out.push_back(std::move(r));
  return out;
}

// ---------------------------------------------------------------------------------------------
// Frame trace

namespace
{
constexpr size_t TRACE_CAPACITY = 1 << 16;
std::mutex s_trace_mutex;
// TRACE_CAPACITY rows once a row is traced, none before: with tracing off (every run but a harness's or
// PPR_FRAME_TRACE's) the ring's 10 MiB are never allocated.
std::vector<FrameTraceRow> s_trace;
std::atomic<bool> s_trace_forced{false};
std::atomic<bool> s_trace_disabled{false};
std::vector<std::pair<u32, u32>> s_trace_ranges;
u32 s_trace_epoch = 0;
u32 s_trace_last_frame = 0;
bool s_trace_last_valid = false;
}  // namespace

void FrameTraceConfigure(bool enabled, std::vector<std::pair<u32, u32>> ranges)
{
  std::lock_guard lk(s_trace_mutex);
  s_trace_forced = enabled;
  s_trace_disabled = !enabled;
  s_trace_ranges = std::move(ranges);
}

bool FrameTraceEnabled()
{
  if (s_trace_disabled.load(std::memory_order_relaxed))
    return false;
  static const bool env = std::getenv("PPR_FRAME_TRACE") != nullptr;
  return env || s_trace_forced.load(std::memory_order_relaxed) || Harness::IsActive();
}

u32 FrameTraceEpoch()
{
  std::lock_guard lk(s_trace_mutex);
  return s_trace_epoch;
}

void FrameTraceOnFrameEnd(Core::System& system, u32 logic_steps, bool resim)
{
  if (!FrameTraceEnabled())
    return;
  auto& memory = system.GetMemory();
  const Guest g(memory);
  if (!IsSceneMelee(g))
  {
    s_trace_last_valid = false;
    return;
  }
  FrameTraceRow row;
  row.game_frame = g.U32(Addr::GAME_FRAME + 4).value_or(0);
  row.persistent = g.U32(Addr::GAME_FRAME + 0x14).value_or(0);
  row.logic_steps = logic_steps;
  row.ticks = BrawlOnline::GetEngine().GetTicks();
  row.rng = {g.U32(Addr::MTRAND_DEFAULT_SEED).value_or(0), g.U32(Addr::MTRAND_OTHER_SEED).value_or(0),
             g.U32(Addr::LIBC_RAND_NEXT).value_or(0)};
  row.fighters = ReadFighterFields(g);
  row.fighters_crc = FightersCrc(row.fighters);
  row.game_set = IsGameSet(g) ? 1 : 0;
  row.resim = resim;

  std::lock_guard lk(s_trace_mutex);
  if (!s_trace_ranges.empty())
  {
    XXH3_state_t* st = XXH3_createState();
    XXH3_64bits_reset(st);
    for (const auto& [a, n] : s_trace_ranges)
    {
      if (const u8* p = g.Ptr(a, n))
        XXH3_64bits_update(st, p, n);
    }
    row.range_hash = XXH3_64bits_digest(st);
    XXH3_freeState(st);
  }
  // A new match simulation: the frame counter restarted (outside a rollback, where it legitimately
  // goes back a few frames).
  if (!s_trace_last_valid || (row.game_frame + 64 < s_trace_last_frame) ||
      (row.game_frame <= 1 && s_trace_last_frame > 1 && !resim))
  {
    if (!s_trace_last_valid || row.game_frame < s_trace_last_frame)
      ++s_trace_epoch;
  }
  row.epoch = s_trace_epoch;
  s_trace_last_frame = row.game_frame;
  s_trace_last_valid = true;
  if (s_trace.empty())
    s_trace.resize(TRACE_CAPACITY);
  s_trace[row.game_frame % TRACE_CAPACITY] = row;
}

std::vector<FrameTraceRow> FrameTraceRows(std::optional<u32> epoch, u32 since, u32 max_rows)
{
  std::lock_guard lk(s_trace_mutex);
  const u32 want = epoch.value_or(s_trace_epoch);
  std::vector<FrameTraceRow> out;
  for (const auto& r : s_trace)
  {
    if (r.epoch == want && r.game_frame >= since && r.epoch != 0)
      out.push_back(r);
  }
  std::sort(out.begin(), out.end(),
            [](const FrameTraceRow& a, const FrameTraceRow& b) { return a.game_frame < b.game_frame; });
  if (max_rows && out.size() > max_rows)
    out.resize(max_rows);
  return out;
}

}  // namespace Gprb

namespace Gprb
{
// ---------------------------------------------------------------------------------------------
// Host controller reads on the throttle's schedule

namespace
{
// A re-run takes the last read before it only while that is this recent: after a wait for the
// peer (seconds, emulated time standing still) it is read anew.
constexpr auto HOST_PAD_LATCH_MAX_AGE = std::chrono::milliseconds(100);
// How far behind schedule a read may come and still count as on time (the throttle's wake-up).
constexpr auto HOST_PAD_LATE = std::chrono::milliseconds(1);
// HostDecodeReadAt waits for its due time when it comes at most this early (a paced sleep's lead:
// the frames of a rollback times their cost, plus a margin); earlier than that it reads now.
constexpr auto HOST_PAD_DEFERRED_MAX_WAIT = std::chrono::milliseconds(17);
// Further behind than this (a field), a read takes the controller as it is now; it still stands
// for its due instant. A PC that cannot keep full speed runs up to MaxFallback (100 ms and more)
// behind its schedule on every frame, and the history gave its player the controller of that long
// ago (156 ms from read to use at delay 2, against 52 ms read now). The few ms a frame comes late
// after a rollback stay within it, so bug #70's regular samples are unchanged.
// PPR_GPRB_PAD_FAR_LATE_MS sets it (0: never).
std::chrono::microseconds HostPadFarLate()
{
  static const std::chrono::microseconds value = [] {
    const char* env = std::getenv("PPR_GPRB_PAD_FAR_LATE_MS");
    if (env && *env)
    {
      const double ms = std::atof(env);
      // (not microseconds::max(): compared with a steady_clock duration it overflows)
      return ms <= 0 ? std::chrono::microseconds(std::chrono::hours(24)) :
                       std::chrono::microseconds(static_cast<s64>(ms * 1000));
    }
    return std::chrono::microseconds(16683);
  }();
  return value;
}

// A frame catching up after a hitch (a stall longer than a field: the throttle then runs the
// frames it owes back to back, up to MaxFallback) reads the instant it stands for from the past,
// as a frame a little behind does, instead of the controller now: taken now, the catch-up frames
// got about the same sample each, the presses of the hitch were skipped, and the first frame back
// on schedule went back to an earlier instant than the frame before it (harness/tools/
// input_fidelity.py). Only a channel that stays more than a field behind for this many reads in
// a row (a PC that cannot keep full speed: Phase 32's 100 ms old controller) takes it now.
// PPR_GPRB_PAD_CATCH_UP=0: never (every read more than a field behind is taken now).
constexpr u32 HOST_PAD_FAR_STREAK = 24;  // about 12 frames (the SI reads twice a field)
bool PadCatchUpOn()
{
  static const bool on = [] {
    const char* env = std::getenv("PPR_GPRB_PAD_CATCH_UP");
    return !(env && env[0] == '0');
  }();
  return on;
}

// No read of a channel stands for an earlier state than its newest outside a re-run: a read taken
// now (late, far behind or in the deferred read after a rollback) is ahead of the schedule, and
// the next read on schedule would give the state of an instant before it (a press seen, then not,
// then seen again). Such a read takes the newest state again. PPR_GPRB_PAD_MONOTONIC=0: off.
bool PadMonotonicOn()
{
  static const bool on = [] {
    const char* env = std::getenv("PPR_GPRB_PAD_MONOTONIC");
    return !(env && env[0] == '0');
  }();
  return on;
}

struct HostPadRead
{
  bool valid = false;
  GCPadStatus status{};
  Clock::time_point instant{};  // the time it stands for
  Clock::time_point data_at{};  // when that state was the controller's (instant, or later if far late)
};

struct HostPads
{
  std::atomic<bool> scheduled{false};
  std::atomic<u32> generation{0};  // SetHostPadsScheduled(true) calls
  // CPU thread only:
  u32 seen_generation = 0;
  std::array<HostPadRead, 4> last{};
  std::array<Clock::time_point, 4> instant{};  // each channel's last read (PadsLatestSampleAgeMs)
  // Each channel's read as the game last took it from the SI (HostPadTaken), once it took one.
  std::array<Clock::time_point, 4> taken{};
  std::array<bool, 4> taken_valid{};
  // The reads the pad thread's updateLowGC took (PadsOnPadRead): what its pass is made of, until
  // the pass ends (PadsOnPadThreadUpdated).
  std::array<Clock::time_point, 4> pass_instant{};
  bool pass_instant_valid = false;
  HostPadReadStats stats{};
  // Each channel's source as the SI last read it (HostDecodeReadAt reads it the same way), and
  // that read's due time on the schedule (outside a re-run).
  std::array<std::optional<HostPadSource>, 4> source{};
  std::array<std::optional<Clock::time_point>, 4> last_due{};
  // Each channel's newest state outside a re-run (ReadHostPad and HostDecodeReadAt) and when it
  // was the controller's (PadMonotonicOn), and its scheduled reads in a row more than a field
  // behind (PadCatchUpOn).
  std::array<HostPadRead, 4> newest{};
  std::array<u32, 4> far_streak{};
};
HostPads s_host_pads;

// The recent reads of each channel: the instant each stands for, when its state was the
// controller's, and how it was taken (InputTrace's L lines: HostPadReadNote). CPU thread only.
struct ReadNote
{
  Clock::time_point instant{};
  Clock::time_point data_at{};
  const char* kind = nullptr;
};
std::array<std::array<ReadNote, 16>, 4> s_read_notes{};
std::array<size_t, 4> s_read_note_next{};

void NoteRead(int chan, Clock::time_point instant, Clock::time_point data_at, const char* kind)
{
  if (chan < 0 || chan >= 4 || !Rollback::InputTrace::Enabled())
    return;
  s_read_notes[chan][s_read_note_next[chan]] = {instant, data_at, kind};
  s_read_note_next[chan] = (s_read_note_next[chan] + 1) % s_read_notes[chan].size();
}

// Host decode (PadsHostDecoded). CPU thread only.
struct HostDecodeEntry
{
  bool valid = false;
  Clock::time_point instant{};
  std::array<u8, Addr::PAD_STRIDE> pad{};
  u16 raw_buttons = 0;  // the read's own buttons (its digital L and R: FixLightPresses)
};
struct HostDecodeState
{
  // Each channel's origin as reported to the game: stick x/y, C-stick x/y, triggers L/R (a
  // standard controller's own until the game asks: centred sticks, triggers 0).
  std::array<std::array<u8, 6>, 4> origin{{{0x80, 0x80, 0x80, 0x80, 0, 0},
                                           {0x80, 0x80, 0x80, 0x80, 0, 0},
                                           {0x80, 0x80, 0x80, 0x80, 0, 0},
                                           {0x80, 0x80, 0x80, 0x80, 0, 0}}};
  // Each channel's recent decodes (newest at next - 1), for the passes' check.
  std::array<std::array<HostDecodeEntry, 8>, 4> ring{};
  std::array<size_t, 4> next{};
  u32 mismatches = 0;  // this session's
  bool off = false;    // turned off for the session (too many mismatches)
  // Each channel's state by the game's own passes: the game had no ready controller there (its
  // pad's error byte: none plugged, or one just plugged in that the SDK is still probing); a
  // decode differed and the channel waits for HOST_DECODE_RESUME passes that match.
  std::array<bool, 4> guest_error{};
  std::array<bool, 4> suspended{};
  std::array<u32, 4> clean{};
};
HostDecodeState s_decode;
constexpr u32 HOST_DECODE_MAX_MISMATCHES = 10;

// What a decode takes besides the controller's state: the origin, P+'s light presses and its START
// hold, and where the read came from. Each channel's newest, for decodes off the CPU thread
// (HostDecodeLatest: input suggestions); not valid while the decode is not in use for the channel.
struct HostDecodeContext
{
  bool valid = false;
  HostPadSource source = HostPadSource::Mapped;
  std::array<u8, 6> origin{};
  u16 light = 0;
  bool holds_start = false;
};
std::mutex s_decode_ctx_mutex;
std::array<HostDecodeContext, 4> s_decode_ctx;

// Whether `st` is a controller's state. A Wii U adapter's port with no controller reads as a
// connected one with the SI's error bit and every axis 0 (GCAdapter::ProcessInputPayload; a
// GCPadStatus is connected unless told otherwise), which decoded to both sticks pushed fully down
// and left: the frame a controller dropped out (a loose cable, a wireless one), the loop top took
// that as the local input, since the game's own pass says "no controller" only a field later.
bool HostPadPresent(const GCPadStatus& st)
{
  return st.isConnected && !(st.button & PAD_ERR_STATUS);
}

void HostDecodeWith(const GCPadStatus& st, const HostDecodeContext& c, u8* pad)
{
  HostDecodePadSlot(st, c.origin, c.light, pad);
  if ((st.button & PAD_BUTTON_START) && c.holds_start)
  {
    pad[2] &= ~(PAD_BUTTON_START >> 8);
    pad[6] = pad[2];
  }
}
constexpr u32 HOST_DECODE_RESUME = 120;

bool HostDecodeEnabled()
{
  static const bool enabled = [] {
    const char* env = std::getenv("PPR_GPRB_HOST_DECODE");
    return !(env && env[0] == '0');
  }();
  return enabled;
}

// The buttons P+'s light trigger presses make on channel `chan` (HostDecodePadSlot's `light`):
// P+'s hook replaces updateLowGC's store of the trigger (a branch to it in place of
// `stb r0,0x34(r31)` / `stb r0,0x35(r31)`) and reads the trigger's action in the channel's layout
// (g_PadConfig, which the match start sets from each player's name tag).
u16 HostDecodeLightPresses(const Memory::MemoryManager& memory, int chan)
{
  constexpr u32 HOOK_L = 0x80029700, HOOK_R = 0x80029708;
  const Guest g(memory);
  const u8* layout = g.Ptr(Addr::PAD_CONFIG + chan * 0xC, 2);
  if (!layout)
    return 0;
  const auto hooked = [&g](u32 at) {
    const std::optional<u32> op = g.U32(at);
    return op && (*op >> 26) == 18;  // b
  };
  u16 light = 0;
  if (layout[0] != Addr::PAD_ACTION_SHIELD && hooked(HOOK_L))
    light |= PAD_TRIGGER_L;
  if (layout[1] != Addr::PAD_ACTION_SHIELD && hooked(HOOK_R))
    light |= PAD_TRIGGER_R;
  return light;
}

// Each local GameCube pad's in-game port when it plays another one than its own
// (SetHostPadPlaysPort), else -1.
std::array<std::atomic<int>, 4> s_pad_plays_port{-1, -1, -1, -1};

// The pad whose layout gives channel `chan`'s light presses: the in-game port it plays, whose
// player's controls the match put at g_PadConfig + port * 0xC (bug report #283).
int LayoutPadOf(int chan)
{
  const int port =
      chan >= 0 && chan < 4 ? s_pad_plays_port[chan].load(std::memory_order_relaxed) : -1;
  return port >= 0 ? port : chan;
}

u16 LightPressesOf(const Memory::MemoryManager& memory, int chan)
{
  return HostDecodeLightPresses(memory, LayoutPadOf(chan));
}

// Whether P+'s "Pause Set to Off -> Hold Start to Pause v3" takes a held START out of channel
// `chan`'s next pass (bug report #182: a START held in a Ranked match made every pass differ from
// its decode and turned the decode off for the rest of the game). Its hook replaces the pad read's
// store of the buttons (`stw r0,0(r30)` at 0x801E6D24): while P+'s pause-off word (0x80584084,
// "Allow Pausing When Set to Off" writes 2 in a match whose pause is off) is 2 and the game is
// not paused, a held START is taken out of the read until the channel's hold timer
// (0x80584080 + 8 * chan, counted by the same hook) reaches 50. The plugin sets the timers back to
// 0 every Ranked frame, so there it never comes through.
bool HostDecodeHoldsStart(const Memory::MemoryManager& memory, int chan)
{
  constexpr u32 HOOK = 0x801E6D24, HOLD = 0x80584080, PAUSE_OFF = HOLD + 4;
  constexpr u32 SDA = 0x805A4420;  // r13
  constexpr u32 HOLD_FRAMES = 50;
  const Guest g(memory);
  const std::optional<u32> op = g.U32(HOOK);
  if (!op || (*op >> 26) != 18 || g.U32(PAUSE_OFF) != 2u)
    return false;
  // The game's pause status, as the hook reads it: *(*(*(r13 - 0x4350) + 0x18) + 0x3C), 1 paused.
  if (const auto p = g.Ptr32(SDA - 0x4350))
  {
    if (const auto q = g.Ptr32(*p + 0x18); q && g.U32(*q + 0x3C) == 1u)
      return false;
  }
  return g.U32(HOLD + 8 * chan).value_or(0) < HOLD_FRAMES;
}

// A read the game gets (ReadHostPad, a session's schedule): its decode, kept for the loop top and
// the passes' check. A re-run's latched read is the same read: kept once.
void HostDecodeKeep(const Memory::MemoryManager& memory, int chan, HostPadSource source,
                    const GCPadStatus& st, Clock::time_point instant)
{
  if (chan < 0 || chan >= 4 || !HostDecodeEnabled())
    return;
  auto& ring = s_decode.ring[chan];
  const size_t newest = (s_decode.next[chan] + ring.size() - 1) % ring.size();
  if (ring[newest].valid && ring[newest].instant == instant)
    return;
  HostDecodeEntry& e = ring[s_decode.next[chan]];
  s_decode.next[chan] = (s_decode.next[chan] + 1) % ring.size();
  e.instant = instant;
  e.valid = HostPadPresent(st);
  if (e.valid)
  {
    e.raw_buttons = st.button;
    const HostDecodeContext c{!s_decode.off && !s_decode.guest_error[chan] &&
                                  !s_decode.suspended[chan],
                              source, s_decode.origin[chan], LightPressesOf(memory, chan),
                              HostDecodeHoldsStart(memory, chan)};
    HostDecodeWith(st, c, e.pad.data());
    std::lock_guard lk(s_decode_ctx_mutex);
    s_decode_ctx[chan] = c;
  }
}

// Diagnostics (PPR_GPRB_PAD_READ_LOG=<file>, %p in it a number of the process's own): one line per read of a host controller in a session
// and per pad-thread pass, times in us of the steady clock:
//   R chan now due|- resim kind buttons instant
//   P now resim instant0 slot0-buttons
//   W now pass+0 pass+4 pass+8 sticks-and-triggers wii-buttons extension-buttons   (a Wii controller's
//     pass and the controller as read at it: WiiDecodeOnPass)
std::FILE* PadReadLog()
{
  static std::FILE* const f = [] {
    const char* env = std::getenv("PPR_GPRB_PAD_READ_LOG");
    if (!env || !*env)
      return static_cast<std::FILE*>(nullptr);
    std::string path = env;  // %p: a number of this process's own (the time of the first line)
    if (const size_t at = path.find("%p"); at != std::string::npos)
      path.replace(at, 2, std::to_string(Clock::now().time_since_epoch().count()));
    return std::fopen(path.c_str(), "w");
  }();
  return f;
}
long long Us(Clock::time_point t)
{
  return std::chrono::duration_cast<std::chrono::microseconds>(t.time_since_epoch()).count();
}
void LogRead(int chan, Clock::time_point now, std::optional<Clock::time_point> due, bool resim,
             const char* kind, const GCPadStatus& st, Clock::time_point instant)
{
  if (std::FILE* f = PadReadLog())
  {
    std::fprintf(f, "R %d %lld %lld %d %s %04x %lld\n", chan, Us(now), due ? Us(*due) : -1LL,
                 resim ? 1 : 0, kind, st.button, Us(instant));
  }
}

std::array<Clock::time_point, 4> HostPadReadInstants()
{
  return s_host_pads.instant;
}

// The reads the pass that ends now was made of: those its updateLowGC took (bug reports #173,
// #986). An SI poll can come between the game taking a port's read and the end of the pass (the
// SDK's PADRead goes on to the other ports, updateLowGC to its own work, updateLow to the Wii
// controllers and P+'s post-processing), so the newest read is then a poll newer than the pass's.
std::array<Clock::time_point, 4> TakePassReadInstants()
{
  HostPads& h = s_host_pads;
  if (!h.pass_instant_valid)
    return h.instant;
  h.pass_instant_valid = false;
  if (h.pass_instant != h.instant)
    ++h.stats.pass_older;
  return h.pass_instant;
}

// EngineHostPadRead's read while it runs ReadHostPad: the controller "now". CPU thread.
const GCPadStatus* s_engine_read = nullptr;

GCPadStatus ReadHostPadNow(int chan, HostPadSource source)
{
  if (s_engine_read)
    return *s_engine_read;
  if (source == HostPadSource::Adapter)
  {
    GCPadStatus status = GCAdapter::Input(chan);
    Harness::ApplyPadOverride(chan, &status);
    return status;
  }
  return Pad::GetStatus(chan);
}

// The controller now for a read outside the SI's (HostDecodeReadAt). The SI updates Dolphin's input
// devices before it reads a mapped pad (SerialInterface::UpdateDevices); Pad::GetStatus alone gives
// the devices as their last update left them, which without the input-suggestion sampler was the
// SI poll's own, the read this one is made to replace, or the hotkey thread's of up to 5 ms ago.
// An engine that reads its own controllers has no such devices (its look is made now).
GCPadStatus ReadHostPadFresh(int chan, HostPadSource source)
{
  if (source == HostPadSource::Mapped && !s_engine_read && !Harness::IsPadOverridden(chan))
  {
    if (const std::optional<GCPadStatus> st = Suggest::Source::SampleMapped(chan))
      return *st;
  }
  return ReadHostPadNow(chan, source);
}

// The state at `t` (a recent past), if something kept it.
std::optional<GCPadStatus> ReadHostPadAt(int chan, HostPadSource source, Clock::time_point t)
{
  // A port the harness drives has the past its device model gives, never the real adapter's.
  if (Harness::IsPadOverridden(chan))
    return Harness::PadOverrideAt(chan, t);
  if (source == HostPadSource::Adapter)
    return GCAdapter::InputAt(chan, t);
  // A controller mapped in Dolphin (XInput, SDL, a keyboard...): what the input-suggestion sampler
  // saw of it, for a read over HOST_PAD_LATE behind (one on time takes it now, as before: the
  // sampler's newest sample can be a ms older than the read). Without it, a frame catching up
  // after a hitch read the controller now, as did the frames after it, and a press that began and
  // ended in the hitch was never seen (bug report #399: an Xbox controller's presses "always get
  // ate" on a laptop with a hitch every second or so; up to 1339 such reads in a game, and
  // "catching up 0").
  if (Clock::now() - t <= HOST_PAD_LATE)
    return std::nullopt;
  return Suggest::MappedAt(chan, t);
}
}  // namespace

bool HostPadsScheduled()
{
  return s_host_pads.scheduled.load(std::memory_order_relaxed);
}

int OfflineInputDelayFrames()
{
  const int frames = std::clamp(Config::Get(Config::ONLINE_OFFLINE_INPUT_DELAY), 0,
                                Session::MAX_INPUT_DELAY);
  if (frames == 0 || HostPadsScheduled() || Online::Client::SearchMode() ||
      Online::Rooms::OnlineScreen() || Machine::IsArmed() || NetPlay::IsNetPlayRunning())
  {
    return 0;
  }
  return frames;
}

namespace
{
// Each SI channel's reads offline, for the offline input delay (CPU thread). Room for a game that
// polls its controllers several times a field: 512 reads cover 9 frames at up to 56 a frame.
std::array<InputDelayLine<GCPadStatus, 512>, 4> s_offline_pads;

GCPadStatus DelayOffline(int chan, const GCPadStatus& status)
{
  const int frames = OfflineInputDelayFrames();
  auto& ct = BrawlOnline::GetEngine();
  const u64 field = ct.GetTicksPerField();
  return s_offline_pads[chan].Take(ct.GetTicks(), static_cast<u64>(frames) * field,
                                   ct.GetTicksPerSecond() / 2, status);
}
}  // namespace

void SetHostPadsScheduled(bool scheduled)
{
  if (scheduled)
    s_host_pads.generation.fetch_add(1, std::memory_order_relaxed);
  s_host_pads.scheduled.store(scheduled, std::memory_order_relaxed);
}

GCPadStatus ReadHostPad(Core::System& system, int chan, HostPadSource source)
{
  HostPads& h = s_host_pads;
  const Clock::time_point now = Clock::now();
  if (chan < 0 || chan >= 4 || !h.scheduled.load(std::memory_order_relaxed))
  {
    if (chan < 0 || chan >= 4)
      return ReadHostPadNow(chan, source);
    h.instant[chan] = now;
    // Outside a session (the menus): offline, the controller as it was the offline input delay
    // before; quick chat may take the D-pad on the CSS (Online/QuickChat.h).
    GCPadStatus status = DelayOffline(chan, ReadHostPadNow(chan, source));
    Online::QuickChat::FilterPad(chan, &status.button, Common::Timer::NowMs());
    return status;
  }
  h.source[chan] = source;
  if (const u32 gen = h.generation.load(std::memory_order_relaxed); gen != h.seen_generation)
  {
    h.seen_generation = gen;
    h.last = {};  // nothing from an earlier session
    h.newest = {};
    h.far_streak = {};
    h.taken_valid = {};
    s_decode.ring = {};
    {
      std::lock_guard lk(s_decode_ctx_mutex);
      s_decode_ctx = {};
    }
    s_decode.mismatches = 0;
    s_decode.off = false;
    s_decode.guest_error = {};
    s_decode.suspended = {};
    s_decode.clean = {};
  }

  auto& ct = BrawlOnline::GetEngine();
  HostPadRead& last = h.last[chan];
  if (ct.IsRollbackResimulating())
  {
    if (last.valid && now - last.data_at <= HOST_PAD_LATCH_MAX_AGE)
    {
      ++h.stats.latched;
      h.instant[chan] = last.instant;
      LogRead(chan, now, std::nullopt, true, "latch", last.status, last.instant);
      return last.status;
    }
    // The first read of this re-run stands for it from here on.
    ++h.stats.relatched;
    last = {true, ReadHostPadNow(chan, source), now, now};
    h.instant[chan] = now;
    NoteRead(chan, now, now, "relatch");
    LogRead(chan, now, std::nullopt, true, "relatch", last.status, now);
    return last.status;
  }

  GCPadStatus status{};
  Clock::time_point instant = now;
  Clock::time_point data_at = now;
  const char* kind = "now";
  const std::optional<Clock::time_point> due = ct.ScheduledHostTime();
  h.last_due[chan] = due;
  if (due && *due < now)
  {
    const auto behind = now - *due;
    const bool far_behind = behind > HostPadFarLate();
    h.far_streak[chan] = far_behind ? h.far_streak[chan] + 1 : 0;
    // A frame catching up after a hitch: its due instant from the past, as a little behind.
    const bool catch_up = far_behind && PadCatchUpOn() && h.far_streak[chan] <= HOST_PAD_FAR_STREAK;
    std::optional<GCPadStatus> then;
    if (!far_behind || catch_up)
      then = ReadHostPadAt(chan, source, *due);
    if (then)
    {
      status = *then;
      instant = data_at = *due;
      kind = far_behind ? "catchup" : "hist";
      if (far_behind)
        ++h.stats.catch_up;
      else if (behind > HOST_PAD_LATE)
        ++h.stats.late_history;
      else
        ++h.stats.on_time;
    }
    else if (far_behind)
    {
      // Far behind: the controller now, standing for its due instant.
      status = ReadHostPadNow(chan, source);
      instant = *due;
      kind = "far";
      ++h.stats.late_far;
    }
    else
    {
      status = ReadHostPadNow(chan, source);
      kind = "live";
      if (behind > HOST_PAD_LATE)
        ++h.stats.late_live;
      else
        ++h.stats.on_time;
    }
    if (behind > HOST_PAD_LATE)
    {
      h.stats.late_max_ms = std::max(
          h.stats.late_max_ms, std::chrono::duration<double, std::milli>(behind).count());
    }
  }
  else
  {
    status = ReadHostPadNow(chan, source);
    ++h.stats.on_time;
    h.far_streak[chan] = 0;
  }
  if (PadMonotonicOn() && h.newest[chan].valid && data_at < h.newest[chan].data_at)
  {
    // Not back to an earlier state than the newest read gave.
    status = h.newest[chan].status;
    data_at = h.newest[chan].data_at;
    kind = "held";
    ++h.stats.held;
  }
  last = {true, status, instant, data_at};
  h.newest[chan] = last;
  h.instant[chan] = instant;
  NoteRead(chan, instant, data_at, kind);
  HostDecodeKeep(system.GetMemory(), chan, source, status, instant);
  LogRead(chan, now, due, false, kind, status, instant);
  return status;
}

GCPadStatus EngineHostPadRead(Core::System& system, int chan, HostPadSource source,
                              const GCPadStatus& st)
{
  s_engine_read = &st;
  const GCPadStatus out = ReadHostPad(system, chan, source);
  s_engine_read = nullptr;
  return out;
}

namespace
{
// The SDK's PADRead against the origin (PAD.c ClampS8 / ClampU8).
s8 ClampS8(s8 var, s8 org)
{
  if (org > 0)
  {
    const s8 min = static_cast<s8>(-128 + org);
    if (var < min)
      var = min;
  }
  else if (org < 0)
  {
    const s8 max = static_cast<s8>(127 + org);
    if (var > max)
      var = max;
  }
  return static_cast<s8>(var - org);
}

u8 ClampU8(u8 var, u8 org)
{
  if (var < org)
    var = org;
  return static_cast<u8>(var - org);
}
}  // namespace

void HostDecodePadSlot(const GCPadStatus& st, const std::array<u8, 6>& origin, u16 light, u8* pad)
{
  std::memset(pad, 0, Addr::PAD_STRIDE);
  // PADStatus's buttons: the standard ones (the SI's origin bits are the SDK's own).
  const u16 buttons = st.button & 0x1F7F;
  pad[2] = static_cast<u8>(buttons >> 8);
  pad[3] = static_cast<u8>(buttons);
  pad[6] = pad[2];
  pad[7] = pad[3];
  const auto stick = [](u8 v, u8 org) {
    return static_cast<u8>(ClampS8(static_cast<s8>(v - 128), static_cast<s8>(org - 128)));
  };
  pad[0x30] = stick(st.stickX, origin[0]);
  pad[0x31] = stick(st.stickY, origin[1]);
  pad[0x32] = stick(st.substickX, origin[2]);
  pad[0x33] = stick(st.substickY, origin[3]);
  pad[0x34] = ClampU8(st.triggerLeft, origin[4]);
  pad[0x35] = ClampU8(st.triggerRight, origin[5]);
  // P+'s light trigger presses (its hooks run only for a pad with no error).
  if (st.isConnected)
  {
    if ((light & PAD_TRIGGER_L) && pad[0x34] >= HOST_DECODE_LIGHT_PRESS)
      pad[3] |= PAD_TRIGGER_L;
    if ((light & PAD_TRIGGER_R) && pad[0x35] >= HOST_DECODE_LIGHT_PRESS)
      pad[3] |= PAD_TRIGGER_R;
    pad[7] = pad[3];
  }
  pad[Addr::PAD_ERROR_OFF] = st.isConnected ? 0 : 0xFF;
}

void FixLightPresses(u8* pad, u16 applied, u16 wanted, std::optional<u16> raw_buttons)
{
  if (pad[Addr::PAD_ERROR_OFF] != 0 || applied == wanted)
    return;
  for (const u16 t : {u16{PAD_TRIGGER_L}, u16{PAD_TRIGGER_R}})
  {
    const u8 analog = pad[t == PAD_TRIGGER_L ? 0x34 : 0x35];
    if (analog < HOST_DECODE_LIGHT_PRESS || ((applied ^ wanted) & t) == 0)
      continue;
    const u8 bit = static_cast<u8>(t);  // the low byte's (+3, +7)
    if (wanted & t)
    {
      pad[3] |= bit;
      pad[7] |= bit;
    }
    else if (raw_buttons && !(*raw_buttons & t))
    {
      pad[3] &= static_cast<u8>(~bit);
      pad[7] &= static_cast<u8>(~bit);
    }
  }
}

void SetHostPadPlaysPort(int chan, int port)
{
  if (chan < 0 || chan >= 4)
    return;
  s_pad_plays_port[chan].store(port >= 0 && port < 4 && port != chan ? port : -1,
                               std::memory_order_relaxed);
}

void ClearHostPadPlaysPort()
{
  for (auto& p : s_pad_plays_port)
    p.store(-1, std::memory_order_relaxed);
}

namespace
{
// The rumble route (SetMotorRoute): -1 none, else port << 8 | the player's controller (0-7).
std::atomic<int> s_motor_route{-1};
// The session that set it ended: it holds until the match scene ends (PadsOnLoopTop).
std::atomic<bool> s_motor_route_ending{false};
std::atomic<u32> s_motor_route_generation{0};

void StoreMotorRoute(int route)
{
  if (s_motor_route.exchange(route, std::memory_order_relaxed) != route)
    s_motor_route_generation.fetch_add(1, std::memory_order_relaxed);
}
}  // namespace

void SetMotorRoute(int port, int local_pad)
{
  if (port < 0 || port >= 4 || local_pad < 0 || local_pad >= 8)
    return;
  s_motor_route_ending.store(false, std::memory_order_relaxed);
  StoreMotorRoute(port << 8 | local_pad);
}

void MotorRouteEnding()
{
  if (s_motor_route.load(std::memory_order_relaxed) >= 0)
    s_motor_route_ending.store(true, std::memory_order_relaxed);
}

int MotorPadOf(int chan)
{
  const int route = s_motor_route.load(std::memory_order_relaxed);
  if (route < 0)
    return chan;
  const int pad = route & 0xFF;
  return chan == (route >> 8) && pad < 4 ? pad : -1;
}

u32 MotorRouteGeneration()
{
  return s_motor_route_generation.load(std::memory_order_relaxed);
}

void HostPadOriginReported(int chan, u8 stick_x, u8 stick_y, u8 substick_x, u8 substick_y,
                           u8 trigger_left, u8 trigger_right)
{
  if (chan < 0 || chan >= 4)
    return;
  const std::array<u8, 6> o{stick_x, stick_y, substick_x, substick_y, trigger_left, trigger_right};
  if (o != s_decode.origin[chan])
  {
    INFO_LOG_FMT(BRAWLBACK, "gprb: pad {} origin reported to the game: stick {},{} C {},{} L {} R {}",
                 chan, stick_x, stick_y, substick_x, substick_y, trigger_left, trigger_right);
  }
  s_decode.origin[chan] = o;
}

bool HostDecodeReads(int chan, HostPadSource source)
{
  if (chan < 0 || chan >= 4 || !HostDecodeEnabled())
    return false;
  std::lock_guard lk(s_decode_ctx_mutex);
  return s_decode_ctx[chan].valid && s_decode_ctx[chan].source == source;
}

bool HostDecodeLatest(int chan, HostPadSource source, const GCPadStatus& st, u8* pad)
{
  if (chan < 0 || chan >= 4 || !HostDecodeEnabled())
    return false;
  std::lock_guard lk(s_decode_ctx_mutex);
  const HostDecodeContext& c = s_decode_ctx[chan];
  if (!c.valid || c.source != source || !HostPadPresent(st))
    return false;
  HostDecodeWith(st, c, pad);
  return true;
}

bool PadsHostDecoded(int chan, std::array<u8, Addr::PAD_STRIDE>* pad, Clock::time_point* instant)
{
  HostPads& h = s_host_pads;
  if (chan < 0 || chan >= 4 || !HostDecodeEnabled() || s_decode.off ||
      s_decode.guest_error[chan] || s_decode.suspended[chan] ||
      !h.scheduled.load(std::memory_order_relaxed))
  {
    ++h.stats.decode_declined;
    return false;
  }
  const auto& ring = s_decode.ring[chan];
  const HostDecodeEntry& e = ring[(s_decode.next[chan] + ring.size() - 1) % ring.size()];
  if (!e.valid)
  {
    ++h.stats.decode_declined;
    return false;
  }
  *pad = e.pad;
  *instant = e.instant;
  ++h.stats.decode_used;
  return true;
}

bool DeferredReadDueOn()
{
  static const bool on = [] {
    const char* env = std::getenv("PPR_GPRB_DEFERRED_READ_DUE");
    return !(env && env[0] == '0');
  }();
  return on;
}

bool HostDecodeReadAt(Core::System& system, int chan, std::array<u8, Addr::PAD_STRIDE>* pad,
                      Clock::time_point* instant, bool loop_top)
{
  HostPads& h = s_host_pads;
  if (chan < 0 || chan >= 4 || !HostDecodeEnabled() || s_decode.off ||
      s_decode.guest_error[chan] || s_decode.suspended[chan] || !h.source[chan] ||
      !h.last_due[chan] || !h.scheduled.load(std::memory_order_relaxed))
  {
    ++h.stats.deferred_declined;
    return false;
  }
  const HostPadSource source = *h.source[chan];
  // The due time of the SI read the loop top took, which came that much early: Brawl polls just
  // before its loop top, ~1 ms of the schedule before the loop top's own due time.
  const Clock::time_point due = *h.last_due[chan];
  Clock::time_point now = Clock::now();
  if (now < due && due - now <= HOST_PAD_DEFERRED_MAX_WAIT)
  {
    BrawlOnline::GetEngine().SleepUntil(due);
    now = Clock::now();
  }
  // As ReadHostPad on the schedule: now when on time (or ahead), else the state at `due`.
  GCPadStatus st{};
  *instant = now;
  Clock::time_point data_at = now;
  const char* kind = "deferred";
  // Behind its due instant at all (as ReadHostPad): the state then. With the 1 ms of an on-time
  // read, a fifth of these reads were 0.05-1.5 ms late (0.36 on average) and took the controller
  // now, so a press ending in that ms was seen a frame short (harness/tools/input_fidelity.py).
  if (due < now && (DeferredReadDueOn() || now - due > HOST_PAD_LATE))
  {
    std::optional<GCPadStatus> then;
    const bool far_behind = now - due > HostPadFarLate();
    if (!far_behind || (PadCatchUpOn() && h.far_streak[chan] <= HOST_PAD_FAR_STREAK))
      then = ReadHostPadAt(chan, source, due);
    st = then ? *then : ReadHostPadFresh(chan, source);
    *instant = due;
    if (then)
      data_at = due;
    kind = then ? "deferred-hist" : far_behind ? "deferred-far" : "deferred-live";
  }
  else
  {
    st = ReadHostPadFresh(chan, source);
  }
  if (PadMonotonicOn() && h.newest[chan].valid && data_at < h.newest[chan].data_at)
  {
    st = h.newest[chan].status;
    data_at = h.newest[chan].data_at;
    kind = "deferred-held";
    ++h.stats.held;
  }
  h.newest[chan] = {true, st, *instant, data_at};
  NoteRead(chan, *instant, data_at, kind);
  if (!HostPadPresent(st))
  {
    ++h.stats.deferred_declined;
    return false;
  }
  // In a rollback's re-run pass (DeferredReadDueInRerun) guest memory is an earlier frame's: P+'s
  // light presses and START hold timer are taken as this frame's loop top read had them.
  HostDecodeContext c{};
  if (BrawlOnline::GetEngine().IsRollbackResimulating())
  {
    std::lock_guard lk(s_decode_ctx_mutex);
    c = s_decode_ctx[chan];
  }
  if (!c.valid || c.source != source)
  {
    c = {true, source, s_decode.origin[chan], LightPressesOf(system.GetMemory(), chan),
         HostDecodeHoldsStart(system.GetMemory(), chan)};
  }
  HostDecodeWith(st, c, pad->data());
  if (!loop_top)
    ++h.stats.deferred_read;
  LogRead(chan, now, due, false, loop_top ? "looptop" : "deferred", st, *instant);
  return true;
}

void HostPadLogLine(const char* kind, long long a, long long b, long long c)
{
  if (std::FILE* f = PadReadLog())
    std::fprintf(f, "%s %lld %lld %lld %lld\n", kind, Us(Clock::now()), a, b, c);
}

bool HostPadReadNote(int chan, Clock::time_point instant, Clock::time_point* data_at,
                     const char** kind)
{
  if (chan < 0 || chan >= 4)
    return false;
  const auto& notes = s_read_notes[chan];
  for (size_t i = 0; i < notes.size(); ++i)
  {
    const ReadNote& n = notes[(s_read_note_next[chan] + notes.size() - 1 - i) % notes.size()];
    if (n.kind && n.instant == instant)
    {
      *data_at = n.data_at;
      *kind = n.kind;
      return true;
    }
  }
  return false;
}

std::optional<Clock::time_point> HostPadLastDue(int chan)
{
  if (chan < 0 || chan >= 4)
    return std::nullopt;
  return s_host_pads.last_due[chan];
}

HostPadReadStats TakeHostPadReadStats()
{
  return std::exchange(s_host_pads.stats, HostPadReadStats{});
}

// ---------------------------------------------------------------------------------------------
// Host decode of Wii controllers

namespace
{
bool WiiDecodeEnabled()
{
  static const bool enabled = [] {
    const char* env = std::getenv("PPR_GPRB_WII_DECODE");
    return !(env && env[0] == '0');
  }();
  return enabled;
}

// KPAD's clamp of one stick axis: nothing inside `lo`, everything from `hi`, linear between.
float WiiClampAxis(int v, int lo, int hi)
{
  const int a = v < 0 ? -v : v;
  if (a <= lo)
    return 0.0f;
  const float r = a >= hi ? 1.0f : static_cast<float>(a - lo) / static_cast<float>(hi - lo);
  return v > 0 ? r : -r;
}

// A Classic Controller's stick (`vx`, `vy` in WPAD's units, +-512): each axis clamped, the pair
// held inside the unit circle, times 100 (towards zero). (One operation a statement: no fused
// multiply-add may change a last bit.)
void WiiClassicStick(int vx, int vy, u8* out)
{
  float fx = WiiClampAxis(vx, 60, 308);
  float fy = WiiClampAxis(vy, 60, 308);
  const float xx = fx * fx;
  const float yy = fy * fy;
  const float l2 = xx + yy;
  if (l2 > 1.0f)
  {
    const float l = std::sqrt(l2);
    fx = fx / l;
    fy = fy / l;
  }
  const float sx = fx * 100.0f;
  const float sy = fy * 100.0f;
  out[0] = static_cast<u8>(static_cast<s8>(static_cast<int>(sx)));
  out[1] = static_cast<u8>(static_cast<s8>(static_cast<int>(sy)));
}

u8 WiiClassicTrigger(u8 raw)
{
  const int v = raw * 8;
  if (v <= 30)
    return 0;
  if (v >= 180)
    return 255;
  const float f = static_cast<float>(v - 30) / 150.0f;
  const float s = f * 255.0f;
  return static_cast<u8>(static_cast<int>(s));
}

// A Nunchuk's stick: the pair held inside 127, each axis over 100 (at most 1) to the power 1.2,
// times 100 (towards zero).
void WiiNunchukStick(u8 raw_x, u8 raw_y, u8* out)
{
  const int vx = std::max(static_cast<int>(raw_x) - 128, -127);
  const int vy = std::max(static_cast<int>(raw_y) - 128, -127);
  double fx = vx, fy = vy;
  const double length = std::sqrt(static_cast<double>(vx * vx + vy * vy));
  if (length > 127.0)
  {
    fx = fx * 127.0 / length;
    fy = fy * 127.0 / length;
  }
  const auto axis = [](double f) {
    const float u = static_cast<float>(std::min(std::abs(f) / 100.0, 1.0));
    const float p = std::pow(u, 1.2f);
    const float s = 100.0f * p;
    const int o = static_cast<int>(s);
    return static_cast<u8>(static_cast<s8>(f >= 0 ? o : -o));
  };
  out[0] = axis(fx);
  out[1] = axis(fy);
}

// The pad's button word of a read, by controller type (Online/InputView.h's table, each control
// measured against the game). MINUS and HOME never reach the pad in a match.
u32 WiiButtonWord(const WiiPadRead& r)
{
  u32 w = 0;
  const auto wm = [&](u16 bit, u32 word) {
    if (r.buttons & bit)
      w |= word;
  };
  const auto ext = [&](u16 bit, u32 word) {
    if (r.ext_buttons & bit)
      w |= word;
  };
  switch (r.type)
  {
  case 1:  // Classic Controller: its own buttons only
    ext(0x1000, 0x100);    // a
    ext(0x4000, 0x200);    // b
    ext(0x0800, 0x400);    // x
    ext(0x2000, 0x800);    // y
    ext(0x0020, 0x40);     // L
    ext(0x0002, 0x20);     // R
    ext(0x8000, 0x4010);   // ZL
    ext(0x0400, 0x8010);   // ZR
    ext(0x0004, 0x101000); // PLUS
    ext(0x0200, 0x1);      // D-pad left
    ext(0x0080, 0x2);      // right
    ext(0x0040, 0x4);      // down
    ext(0x0100, 0x8);      // up
    break;
  case 2:  // Wii Remote alone, held sideways: the D-pad turned
    wm(0x0800, 0x200000);  // A
    wm(0x0400, 0x400040);  // B
    wm(0x0200, 0x10200);   // 1
    wm(0x0100, 0x20100);   // 2
    wm(0x0010, 0x1000);    // PLUS
    wm(0x0008, 0x1);       // D-pad up
    wm(0x0004, 0x2);       // down
    wm(0x0001, 0x4);       // left
    wm(0x0002, 0x8);       // right
    break;
  case 3:  // Wii Remote with a Nunchuk
    wm(0x0800, 0x200100);  // A
    wm(0x0400, 0x400200);  // B
    wm(0x0200, 0x10000);   // 1
    wm(0x0100, 0x20000);   // 2
    wm(0x0010, 0x1000);    // PLUS
    wm(0x0001, 0x1);       // D-pad left
    wm(0x0002, 0x2);       // right
    wm(0x0004, 0x4);       // down
    wm(0x0008, 0x8);       // up
    ext(0x02, 0x40400);    // C
    ext(0x01, 0x10);       // Z
    break;
  default:
    break;
  }
  return w;
}

struct WiiDecode
{
  int chan = -1;
  bool off = false;
  bool suspended = false;
  u32 clean = 0;
  u32 mismatches = 0;
  // The controller as each of the last passes found it (newest last): a pass is compared with the
  // decode only while these are all the same (a change takes a frame or two to reach the pad).
  std::array<WiiPadRead, 4> at_pass{};
  u32 at_pass_n = 0;
  // The loop top's last read: its due time, and what it gave (no read goes back before it).
  std::optional<Clock::time_point> last_due;
  bool newest_valid = false;
  WiiPadRead newest{};
  Clock::time_point newest_at{};
  u32 far_streak = 0;
  // The button words of this frame's local input and of the frame's before (the pad's +8).
  std::optional<u32> frame_buttons;
  std::optional<u32> last_buttons;
  WiiDecodeStats stats{};
};
WiiDecode s_wii;
// A pass that differs from the decode suspends it (the session's local input is the pass again)
// until this many checked passes in a row agree; after this many suspensions it stays off.
constexpr u32 WII_DECODE_MAX_MISMATCHES = 10;
constexpr u32 WII_DECODE_RESUME = 30;

bool WiiPassUsable(const WiiPadRead& read, const u8* pass)
{
  return read.connected && pass[Addr::PAD_ERROR_OFF] == 0 && IsWiiPad(pass) &&
         pass[Addr::PAD_TYPE_OFF] == read.type;
}

// The bytes a decode writes from the controller alone (+8 is the frame's before).
bool WiiDecodedBytesEqual(const u8* a, const u8* b)
{
  return std::memcmp(a, b, 8) == 0 && std::memcmp(a + 0x30, b + 0x30, 6) == 0;
}

u32 WiiPadWord(const u8* pad, u32 at)
{
  return (u32{pad[at]} << 24) | (u32{pad[at + 1]} << 16) | (u32{pad[at + 2]} << 8) | pad[at + 3];
}

// A pass of the pad thread outside a re-run: the decode's check against it.
void WiiDecodeOnPass(const u8* raw_pads)
{
  WiiDecode& w = s_wii;
  if (w.chan < 0 || w.off)
    return;
  const std::optional<WiiPadRead> read = WiiSource::Read(w.chan);
  if (!read)
  {
    w.at_pass_n = 0;
    return;
  }
  std::rotate(w.at_pass.begin(), w.at_pass.begin() + 1, w.at_pass.end());
  w.at_pass.back() = *read;
  if (std::FILE* f = PadReadLog())
  {
    const u8* p = raw_pads + (Addr::WII_PADS + w.chan) * Addr::PAD_STRIDE;
    std::fprintf(f, "W %lld %02x%02x%02x%02x %02x%02x%02x%02x %02x%02x%02x%02x %02x%02x%02x%02x%02x%02x "
                    "%04x %04x\n",
                 Us(Clock::now()), p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7], p[8], p[9], p[10],
                 p[11], p[0x30], p[0x31], p[0x32], p[0x33], p[0x34], p[0x35], read->buttons,
                 read->ext_buttons);
  }
  w.at_pass_n = std::min<u32>(w.at_pass_n + 1, static_cast<u32>(w.at_pass.size()));
  if (w.at_pass_n < w.at_pass.size() ||
      !std::all_of(w.at_pass.begin(), w.at_pass.end(), [&](const WiiPadRead& r) { return r == *read; }))
  {
    return;
  }
  const u8* pass = raw_pads + (Addr::WII_PADS + w.chan) * Addr::PAD_STRIDE;
  if (!WiiPassUsable(*read, pass))
    return;
  std::array<u8, Addr::PAD_STRIDE> decoded;
  std::memcpy(decoded.data(), pass, decoded.size());
  WiiDecodePadSlot(*read, WiiPadWord(pass, 8), decoded.data());
  ++w.stats.checked;
  if (WiiDecodedBytesEqual(decoded.data(), pass))
  {
    if (w.suspended && ++w.clean >= WII_DECODE_RESUME)
    {
      w.suspended = false;
      w.clean = 0;
      INFO_LOG_FMT(BRAWLBACK, "gprb: host decode of Wii Remote {} matches again: in use", w.chan + 1);
    }
    return;
  }
  ++w.stats.mismatched;
  w.clean = 0;
  if (w.suspended)
    return;
  std::string diff;
  for (u32 i = 0; i < Addr::PAD_STRIDE; ++i)
  {
    if (pass[i] != decoded[i])
      diff += fmt::format(" +{:02x}:{:02x}/{:02x}", i, pass[i], decoded[i]);
  }
  WARN_LOG_FMT(BRAWLBACK,
               "gprb: host decode of Wii Remote {} (type {}) differs from the pad thread's "
               "(game/decode):{}; buttons {:04x} extension {:04x} sticks {},{} {},{} triggers {},{}",
               w.chan + 1, read->type, diff, read->buttons, read->ext_buttons, read->lx, read->ly,
               read->rx, read->ry, read->lt, read->rt);
  w.suspended = true;
  w.clean = 0;
  if (++w.mismatches >= WII_DECODE_MAX_MISMATCHES)
  {
    w.off = true;
    w.stats.off = true;
    WARN_LOG_FMT(BRAWLBACK, "gprb: host decode of Wii Remotes off for this session ({} mismatches)",
                 w.mismatches);
  }
}

// The controller for a read due at `due` (none: now), as ReadHostPad takes a GameCube
// controller: now when the read is on time; from the controller's past (WiiSource::ReadAt) when it
// comes over HOST_PAD_LATE behind, also far behind for the frames catching up after a hitch; never
// older than the last read gave.
bool WiiDecodeRead(int chan, const u8* pass, std::array<u8, Addr::PAD_STRIDE>* pad,
                   std::optional<Clock::time_point> due, Clock::time_point* instant)
{
  WiiDecode& w = s_wii;
  if (chan < 0 || chan != w.chan || w.off || w.suspended ||
      !s_host_pads.scheduled.load(std::memory_order_relaxed))
  {
    ++w.stats.declined;
    return false;
  }
  const Clock::time_point now = Clock::now();
  std::optional<WiiPadRead> read;
  Clock::time_point data_at = now;
  *instant = now;
  if (due && *due < now)
  {
    const auto behind = now - *due;
    const bool far_behind = behind > HostPadFarLate();
    w.far_streak = far_behind ? w.far_streak + 1 : 0;
    if (behind > HOST_PAD_LATE)
    {
      if (!far_behind || (PadCatchUpOn() && w.far_streak <= HOST_PAD_FAR_STREAK))
        read = WiiSource::ReadAt(chan, *due);
      if (read)
        data_at = *instant = *due;
      else if (far_behind)
        *instant = *due;
      ++(read ? w.stats.late_past : w.stats.late_now);
    }
  }
  else
  {
    w.far_streak = 0;
  }
  if (!read)
    read = WiiSource::Read(chan);
  if (!read || !WiiPassUsable(*read, pass))
  {
    ++w.stats.declined;
    return false;
  }
  if (w.newest_valid && data_at < w.newest_at)
    read = w.newest;
  else
    w.newest_at = data_at;
  w.newest = *read;
  w.newest_valid = true;
  if (!WiiPassUsable(*read, pass))
  {
    ++w.stats.declined;
    return false;
  }
  std::memcpy(pad->data(), pass, pad->size());
  // (The first frame has none before it: the pass's.)
  WiiDecodePadSlot(*read, w.last_buttons.value_or(WiiPadWord(pass, 8)), pad->data());
  ++w.stats.used;
  return true;
}

// `new_frame`: the loop top's read (the frame's first); false: the read after the re-runs, in
// its place.
bool WiiDecodeFrom(int chan, const u8* pass, std::array<u8, Addr::PAD_STRIDE>* pad,
                   std::optional<Clock::time_point> due, Clock::time_point* instant, bool new_frame)
{
  WiiDecode& w = s_wii;
  if (chan != w.chan)
    return false;
  if (new_frame)
    w.last_buttons = std::exchange(w.frame_buttons, std::nullopt);
  const bool decoded = WiiDecodeRead(chan, pass, pad, due, instant);
  // (A frame whose input is the pass: its buttons are the pass's.)
  w.frame_buttons = WiiPadWord(decoded ? pad->data() : pass, 0);
  return decoded;
}
}  // namespace

u32 WiiPadButtons(const WiiPadRead& read)
{
  return WiiButtonWord(read);
}

void WiiDecodePadSlot(const WiiPadRead& read, u32 last, u8* pad)
{
  const u32 word = WiiButtonWord(read);
  for (const u32 at : {0u, 4u, 8u})
  {
    const u32 v = at == 8 ? last : word;
    pad[at] = static_cast<u8>(v >> 24);
    pad[at + 1] = static_cast<u8>(v >> 16);
    pad[at + 2] = static_cast<u8>(v >> 8);
    pad[at + 3] = static_cast<u8>(v);
  }
  std::memset(pad + 0x30, 0, 6);
  if (read.type == 1)
  {
    WiiClassicStick((static_cast<int>(read.lx) - 0x20) * 16, (static_cast<int>(read.ly) - 0x20) * 16,
                    pad + 0x30);
    WiiClassicStick((static_cast<int>(read.rx) - 0x10) * 32, (static_cast<int>(read.ry) - 0x10) * 32,
                    pad + 0x32);
    pad[0x34] = WiiClassicTrigger(read.lt);
    pad[0x35] = WiiClassicTrigger(read.rt);
  }
  else if (read.type == 3)
  {
    WiiNunchukStick(read.lx, read.ly, pad + 0x30);
  }
}

bool SetWiiHostDecode(int chan)
{
  s_wii = {};
  WiiSource::KeepPast(-1);
  if (chan < 0 || chan >= 4 || !WiiDecodeEnabled())
    return false;
  const std::optional<WiiPadRead> read = WiiSource::Read(chan);
  if (!read)
    return false;
  s_wii.chan = chan;
  WiiSource::KeepPast(chan);
  return true;
}

bool WiiHostDecodable(int chan)
{
  return chan >= 0 && chan < 4 && WiiDecodeEnabled() && WiiSource::Read(chan).has_value();
}

bool WiiHostDecodeRead(int chan, const u8* pass, std::array<u8, Addr::PAD_STRIDE>* pad,
                       Clock::time_point* instant)
{
  const std::optional<Clock::time_point> due = BrawlOnline::GetEngine().ScheduledHostTime();
  if (chan == s_wii.chan)
    s_wii.last_due = due;
  return WiiDecodeFrom(chan, pass, pad, due, instant, true);
}

bool WiiHostDecodeReadAt(int chan, const u8* pass, std::array<u8, Addr::PAD_STRIDE>* pad,
                         Clock::time_point* instant)
{
  // The due time of the read the loop top took, which a rollback's re-runs came before.
  const std::optional<Clock::time_point> due = s_wii.last_due;
  const Clock::time_point now = Clock::now();
  if (due && now < *due && *due - now <= HOST_PAD_DEFERRED_MAX_WAIT)
    BrawlOnline::GetEngine().SleepUntil(*due);
  return WiiDecodeFrom(chan, pass, pad, due, instant, false);
}

std::optional<Clock::time_point> WiiHostDecodeLastDue()
{
  return s_wii.last_due;
}

WiiDecodeStats TakeWiiDecodeStats()
{
  WiiDecodeStats out = s_wii.stats;
  s_wii.stats = {};
  s_wii.stats.off = out.off;
  return out;
}

// ---------------------------------------------------------------------------------------------
// Game-frame-anchored pads

namespace
{
constexpr size_t PADS_CAPACITY = 1 << 16;
struct PadsState
{
  std::mutex mutex;
  bool recording = false;
  // PADS_CAPACITY entries each (16 MiB) once used, none before: `recorded` from PadsSetRecording(true), `inject`
  // from the first PadsInjectAdd (an entry is read only where inject_valid says it was added).
  std::vector<std::pair<u32, PadSlots>> recorded;
  std::vector<std::pair<u32, PadSlots>> inject;
  std::vector<bool> inject_valid = std::vector<bool>(PADS_CAPACITY, false);
  u32 inject_ports = 0;
  u32 injected = 0;
  // Slots in force for the frame the main thread is producing (written at the loop top, re-applied
  // after every pad-thread write).
  bool current_valid = false;
  u32 current_ports = 0;
  PadSlots current{};
  // Session mode (PadsSetCurrent): applied regardless of the frame number.
  bool session = false;
  // After a session's end in the match (PadsKeepLocalAfterEnd): `current` is `after_still` with
  // the local controller's newest pad (`latest`, pad `after_pad`) in port `after_port`.
  bool after_end = false;
  int after_pad = 0;
  u32 after_port = 0;
  PadSlots after_still{};
  u32 anchor_ports = 0;
  bool have_latest = false;
  RawPads latest{};
  std::chrono::steady_clock::time_point latest_at{};
  // The last passes' pads and the instants the reads behind them stand for (ReadHostPad for the
  // GameCube ports; the pass itself for the Wii Remotes).
  struct Pass
  {
    RawPads pads{};
    std::array<Clock::time_point, 4> sampled_at{};
    Clock::time_point at{};
  };
  std::array<Pass, 4> recent{};
  size_t recent_next = 0, recent_n = 0;
  u64 latest_ticks = 0;  // emulated time of that pass (the watchdog's clock)
  u32 latest_app_frame = 0;  // gfApplication's frame counter then (the watchdog's report)
  u64 passes = 0;
};
PadsState s_pads;

// A pad with no controller, as the pad thread leaves an empty GameCube port or a Wii Remote that is
// not connected (error 0xFF, the port's own type).
std::array<u8, Addr::PAD_STRIDE> EmptyPad(bool wii)
{
  std::array<u8, Addr::PAD_STRIDE> pad{};
  pad[Addr::PAD_ERROR_OFF] = 0xFF;
  pad[Addr::PAD_TYPE_OFF] = wii ? 2 : 0;
  return pad;
}

// Each port's record into its GameCube or Wii Remote pad (PadSlots), the other one empty.
void WriteSlots(Memory::MemoryManager& memory, u32 port_mask, const PadSlots& slots)
{
  static const auto empty_gc = EmptyPad(false);
  static const auto empty_wii = EmptyPad(true);
  for (u32 port = 0; port < 4; ++port)
  {
    if (!(port_mask & (1u << port)))
      continue;
    const u8* rec = slots.data() + port * Addr::PAD_STRIDE;
    const bool wii = IsWiiPad(rec);
    const u32 gc_addr = Addr::PAD_STATUS + port * Addr::PAD_STRIDE;
    const u32 wii_addr = Addr::PAD_STATUS + (Addr::WII_PADS + port) * Addr::PAD_STRIDE;
    memory.CopyToEmu(wii ? wii_addr : gc_addr, rec, Addr::PAD_STRIDE);
    memory.CopyToEmu(wii ? gc_addr : wii_addr, wii ? empty_gc.data() : empty_wii.data(),
                     Addr::PAD_STRIDE);
  }
}

// The players' records from the pads in memory: each port's GameCube pad, or its Wii Remote pad
// when that one has a controller and the GameCube pad has none (what WriteSlots wrote).
PadSlots SlotsFromPads(const u8* pads)
{
  PadSlots slots;
  for (u32 port = 0; port < 4; ++port)
  {
    const u8* gc = pads + port * Addr::PAD_STRIDE;
    const u8* wii = pads + (Addr::WII_PADS + port) * Addr::PAD_STRIDE;
    const bool use_wii = gc[Addr::PAD_ERROR_OFF] != 0 && wii[Addr::PAD_ERROR_OFF] == 0;
    std::memcpy(slots.data() + port * Addr::PAD_STRIDE, use_wii ? wii : gc, Addr::PAD_STRIDE);
  }
  return slots;
}

// After a session's end in the match (PadsKeepLocalAfterEnd): the slots in force, the still
// ports with the local controller's newest pad in its port. Under s_pads.mutex.
void RefreshAfterEnd()
{
  s_pads.current = s_pads.after_still;
  if (s_pads.have_latest)
  {
    std::memcpy(s_pads.current.data() + s_pads.after_port * Addr::PAD_STRIDE,
                s_pads.latest.data() + s_pads.after_pad * Addr::PAD_STRIDE, Addr::PAD_STRIDE);
  }
  s_pads.current_ports = 0xF;
  s_pads.current_valid = true;
}
}  // namespace

bool IsWiiPad(const u8* pad)
{
  const u8 type = pad[Addr::PAD_TYPE_OFF];
  return pad[Addr::PAD_TYPE_OFF - 3] == 0 && pad[Addr::PAD_TYPE_OFF - 2] == 0 &&
         pad[Addr::PAD_TYPE_OFF - 1] == 0 && type >= 1 && type <= 3;
}

void PadsOnLoopTop(Core::System& system)
{
  auto& memory = system.GetMemory();
  const Guest g(memory);
  const u32 frame = g.U32(Addr::GAME_FRAME + 4).value_or(0) + 1;
  // An ended session's rumble route, once the match scene is over ("GAME!" done, or the session
  // ended outside a match): the motors are the game's again.
  if (s_motor_route_ending.load(std::memory_order_relaxed) && !IsSceneMelee(g))
  {
    s_motor_route_ending.store(false, std::memory_order_relaxed);
    StoreMotorRoute(-1);
  }
  std::lock_guard lk(s_pads.mutex);
  if (s_pads.after_end)
  {
    // Until the match scene ends ("GAME!" over): then the controllers are the game's again.
    if (IsSceneMelee(g))
    {
      RefreshAfterEnd();
    }
    else
    {
      s_pads.after_end = false;
      s_pads.current_valid = false;
    }
  }
  else if (!s_pads.session)
  {
    const size_t idx = frame % PADS_CAPACITY;
    if (s_pads.inject_ports && s_pads.inject_valid[idx] && s_pads.inject[idx].first == frame)
    {
      s_pads.current = s_pads.inject[idx].second;
      s_pads.current_ports = s_pads.inject_ports;
      s_pads.current_valid = true;
      ++s_pads.injected;
    }
    else if (s_pads.anchor_ports)
    {
      if (!s_pads.have_latest)
      {
        memory.CopyFromEmu(s_pads.latest.data(), Addr::PAD_STATUS, s_pads.latest.size());
        s_pads.have_latest = true;
      }
      // The GameCube ports (the harness's anchor).
      std::memcpy(s_pads.current.data(), s_pads.latest.data(), s_pads.current.size());
      s_pads.current_ports = s_pads.anchor_ports;
      s_pads.current_valid = true;
    }
    else
    {
      s_pads.current_valid = false;
    }
  }
  if (s_pads.current_valid)
  {
    WriteSlots(memory, s_pads.current_ports, s_pads.current);
    // gfPadSystem::updateGame fills the game pads from a queue of the pad thread's raw samples
    // while bit 0x08 of gfPadSystem+0x34 is set (as in a match), not from the slots. The queue is
    // filled asynchronously, so which sample a frame pops depends on timing too. With the bit
    // clear it copies the game pads from the slots, i.e. from this frame's anchored input.
    if (const auto pad_system = g.Ptr32(Addr::PAD_SYSTEM_PTR))
    {
      if (u8* flags = memory.GetPointerForRange(*pad_system + 0x34, 1); flags && (*flags & 0x08))
      {
        const u8 cleared = *flags & ~0x08;
        memory.CopyToEmu(*pad_system + 0x34, &cleared, 1);
      }
    }
  }
  if (s_pads.recording && IsSceneMelee(g))
  {
    RawPads pads;
    memory.CopyFromEmu(pads.data(), Addr::PAD_STATUS, pads.size());
    s_pads.recorded[frame % PADS_CAPACITY] = {frame, SlotsFromPads(pads.data())};
  }
}

void HostPadTaken(int chan)
{
  if (chan < 0 || chan >= 4)
    return;
  s_host_pads.taken[chan] = s_host_pads.instant[chan];
  s_host_pads.taken_valid[chan] = true;
}

void PadsOnPadRead()
{
  HostPads& h = s_host_pads;
  for (int chan = 0; chan < 4; ++chan)
  {
    // The game takes nothing from a port that answers no poll (no controller): the newest read.
    const bool taken =
        h.taken_valid[chan] && h.instant[chan] - h.taken[chan] <= HOST_PAD_LATCH_MAX_AGE;
    h.pass_instant[chan] = taken ? h.taken[chan] : h.instant[chan];
  }
  h.pass_instant_valid = true;
}

void PadsOnPadThreadUpdated(Core::System& system)
{
  auto& memory = system.GetMemory();
  std::unique_lock lk(s_pads.mutex);
  memory.CopyFromEmu(s_pads.latest.data(), Addr::PAD_STATUS, s_pads.latest.size());
  s_pads.have_latest = true;
  s_pads.latest_at = std::chrono::steady_clock::now();
  const std::array<Clock::time_point, 4> pass_sampled = TakePassReadInstants();
  // P+'s light presses went by the layout of the pad's own port (P+'s hook reads
  // g_PadConfig + pad * 0xC); a local pad that plays another port takes that port's (bug report
  // #283: a P2 on controller port 1 with R on Jump never jumped on a light R press, P1's layout
  // having R on Shield). The read's own digital L / R tell a press from a light one.
  for (int chan = 0; chan < 4; ++chan)
  {
    const int layout_pad = LayoutPadOf(chan);
    if (layout_pad == chan)
      continue;
    std::optional<u16> raw;
    for (const HostDecodeEntry& e : s_decode.ring[chan])
    {
      if (e.valid && e.instant == pass_sampled[chan])
        raw = e.raw_buttons;
    }
    FixLightPresses(s_pads.latest.data() + chan * Addr::PAD_STRIDE,
                    HostDecodeLightPresses(memory, chan),
                    HostDecodeLightPresses(memory, layout_pad), raw);
  }
  {
    auto& pass = s_pads.recent[s_pads.recent_next];
    pass.pads = s_pads.latest;
    pass.sampled_at = pass_sampled;
    pass.at = s_pads.latest_at;
    s_pads.recent_next = (s_pads.recent_next + 1) % s_pads.recent.size();
    s_pads.recent_n = std::min(s_pads.recent_n + 1, s_pads.recent.size());
    if (std::FILE* f = PadReadLog())
    {
      std::fprintf(f, "P %lld %d %lld %02x%02x%02x%02x\n", Us(s_pads.latest_at),
                   BrawlOnline::GetEngine().IsRollbackResimulating() ? 1 : 0, Us(pass.sampled_at[0]),
                   pass.pads[0], pass.pads[1], pass.pads[2], pass.pads[3]);
      std::fflush(f);
    }
  }
  // Host decode: the pass of a decoded read must be its decode, byte for byte.
  if (HostDecodeEnabled() && !s_decode.off && !BrawlOnline::GetEngine().IsRollbackResimulating() &&
      s_host_pads.scheduled.load(std::memory_order_relaxed))
  {
    const auto& sampled = s_pads.recent[(s_pads.recent_next + s_pads.recent.size() - 1) %
                                        s_pads.recent.size()]
                              .sampled_at;
    for (int chan = 0; chan < 4; ++chan)
    {
      const u8* guest = s_pads.latest.data() + chan * Addr::PAD_STRIDE;
      s_decode.guest_error[chan] = guest[Addr::PAD_ERROR_OFF] != 0;
      for (const HostDecodeEntry& e : s_decode.ring[chan])
      {
        if (!e.valid || e.instant != sampled[chan])
          continue;
        // The SDK still probing a controller just plugged in: the game's pad says none yet.
        if (s_decode.guest_error[chan])
          break;
        ++s_host_pads.stats.decode_checked;
        if (std::memcmp(guest, e.pad.data(), Addr::PAD_STRIDE) == 0)
        {
          if (s_decode.suspended[chan] && ++s_decode.clean[chan] >= HOST_DECODE_RESUME)
          {
            s_decode.suspended[chan] = false;
            INFO_LOG_FMT(BRAWLBACK, "gprb: host decode of pad {} matches again: in use", chan);
          }
          break;
        }
        ++s_host_pads.stats.decode_mismatched;
        std::string diff;
        for (u32 i = 0; i < Addr::PAD_STRIDE; ++i)
        {
          if (guest[i] != e.pad[i])
            diff += fmt::format(" +{:02x}:{:02x}/{:02x}", i, guest[i], e.pad[i]);
        }
        WARN_LOG_FMT(BRAWLBACK,
                     "gprb: host decode of pad {} differs from the pad thread's (game/decode):{}",
                     chan, diff);
        s_decode.suspended[chan] = true;
        s_decode.clean[chan] = 0;
        if (++s_decode.mismatches >= HOST_DECODE_MAX_MISMATCHES)
        {
          s_decode.off = true;
          WARN_LOG_FMT(BRAWLBACK, "gprb: host decode off for this session ({} mismatches)",
                       s_decode.mismatches);
        }
        break;
      }
    }
  }
  // The Wii controllers' host decode: a pass made while the controls stood still is its decode.
  if (!BrawlOnline::GetEngine().IsRollbackResimulating() &&
      s_host_pads.scheduled.load(std::memory_order_relaxed))
  {
    WiiDecodeOnPass(s_pads.latest.data());
  }
  s_pads.latest_ticks = BrawlOnline::GetEngine().GetTicks();
  ++s_pads.passes;
  {
    const Guest g(memory);
    if (const auto app = g.Ptr32(Addr::APPLICATION_PTR))
      s_pads.latest_app_frame = g.U32(*app + Addr::APP_FRAME_COUNTER_OFF).value_or(0);
  }
  if (s_pads.after_end && s_pads.current_valid)
    RefreshAfterEnd();  // the pass just made: the local controller's newest pad
  if (s_pads.current_valid)
    WriteSlots(memory, s_pads.current_ports, s_pads.current);
  // A network session's early local input (a Wii controller's pad, the pass as it is made).
  const RawPads pass_pads = s_pads.latest;
  const Clock::time_point pass_at = s_pads.latest_at;
  lk.unlock();
  Session::OnPadPass(system, pass_pads, pass_at);
}

RawPads PadsLatestRaw()
{
  std::lock_guard lk(s_pads.mutex);
  return s_pads.latest;
}

RawPads PadsSampledBefore(int chan, Clock::time_point t, Clock::time_point* sampled_at)
{
  std::lock_guard lk(s_pads.mutex);
  *sampled_at = {};
  if (chan < 0 || chan >= 8 || s_pads.recent_n == 0)
    return s_pads.latest;
  const auto instant = [chan](const PadsState::Pass& pass) {
    return chan < 4 ? pass.sampled_at[chan] : pass.at;
  };
  const size_t size = s_pads.recent.size();
  for (size_t i = 0; i < s_pads.recent_n; ++i)
  {
    const auto& pass = s_pads.recent[(s_pads.recent_next + size - 1 - i) % size];
    if (instant(pass) != Clock::time_point{} && instant(pass) <= t)
    {
      *sampled_at = instant(pass);
      return pass.pads;
    }
  }
  const auto& newest = s_pads.recent[(s_pads.recent_next + size - 1) % size];
  *sampled_at = instant(newest);
  return newest.pads;
}

std::string GuestBacktrace(const Core::CPUThreadGuard& guard, u32 sp, int depth)
{
  std::string out;
  for (int i = 0; i < depth && PowerPC::MMU::HostIsRAMAddress(guard, sp); ++i)
  {
    const u32 next = PowerPC::MMU::HostRead<u32>(guard, sp);
    if (next <= sp || !PowerPC::MMU::HostIsRAMAddress(guard, next + 4))
      break;
    out += fmt::format(" {:08x}", PowerPC::MMU::HostRead<u32>(guard, next + 4));
    sp = next;
  }
  return out;
}

std::string ThreadReport(const Core::CPUThreadGuard& guard, u32 addr)
{
  const Core::Debug::OSThreadView view(guard, addr);
  const auto& t = view.Data();
  return fmt::format("{:08x} state {} suspend {} prio {}/{} queue {:08x} srr0 {:08x} lr {:08x} r3 {:08x} "
                     "msr {:08x} stack{}",
                     addr, t.state, t.suspend, t.effective_priority, t.base_priority, t.queue_addr,
                     t.context.srr0, t.context.lr, t.context.gpr[3], t.context.srr1,
                     GuestBacktrace(guard, t.context.gpr[1], 12));
}

namespace
{
struct PadWatch
{
  bool stalled = false;
  u32 reports = 0;
};
PadWatch s_pad_watch;
constexpr u32 PAD_WATCH_MAX_REPORTS = 8;  // a run

void ReportPadStall(const Core::CPUThreadGuard& guard, double seconds)
{
  auto& system = guard.GetSystem();
  const auto rd = [&](u32 a) {
    return PowerPC::MMU::HostIsRAMAddress(guard, a) ? PowerPC::MMU::HostRead<u32>(guard, a) : 0u;
  };
  const Guest g(system.GetMemory());
  const u32 pad_system = rd(Addr::PAD_SYSTEM_PTR);
  WARN_LOG_FMT(BRAWLBACK,
               "pad watchdog: the pad thread made no pass for {:.1f} s (scene {}): run flag {}, "
               "gfPadSystem {:08x} thread {:08x}, current thread {:08x}",
               seconds, CurrentSceneName(g),
               PowerPC::MMU::HostIsRAMAddress(guard, Addr::PAD_THREAD_RUN) ?
                   PowerPC::MMU::HostRead<u8>(guard, Addr::PAD_THREAD_RUN) :
                   0,
               pad_system, pad_system ? rd(pad_system + Addr::PAD_SYS_THREAD_OFF) : 0, rd(0x800000E4));
  WARN_LOG_FMT(BRAWLBACK, "pad watchdog: pad thread {}", ThreadReport(guard, Addr::PAD_THREAD));

  // What the controllers did up to the stop: the pad slots of the thread's last pass (gfPadStatus,
  // per port: current, current2, held, pressed, released, pressed2, then the sticks and triggers)
  // and the sys pads' held buttons now (gfPadSystem+0x244 + 0x40 * port, +8).
  RawPads last_slots;
  u64 passes;
  u32 last_frame;
  {
    std::lock_guard lk(s_pads.mutex);
    last_slots = s_pads.latest;
    passes = s_pads.passes;
    last_frame = s_pads.latest_app_frame;
  }
  std::string slots;
  for (u32 port = 0; port < 4; ++port)
  {
    slots += fmt::format(" P{}", port + 1);
    for (u32 i = 0; i < 0x20; i += 4)
    {
      const u8* b = last_slots.data() + port * Addr::PAD_STRIDE + i;
      slots += fmt::format(" {:02x}{:02x}{:02x}{:02x}", b[0], b[1], b[2], b[3]);
    }
  }
  std::string held;
  for (u32 port = 0; pad_system && port < 4; ++port)
    held += fmt::format(" P{} {:08x}", port + 1, rd(pad_system + 0x244 + 0x40 * port + 8));
  u32 now_frame = 0;
  if (const auto app = g.Ptr32(Addr::APPLICATION_PTR))
    now_frame = g.U32(*app + Addr::APP_FRAME_COUNTER_OFF).value_or(0);
  WARN_LOG_FMT(BRAWLBACK, "pad watchdog: {} passes, the last at app frame {} (now {}); its pad slots:{}", passes,
               last_frame, now_frame, slots);
  WARN_LOG_FMT(BRAWLBACK, "pad watchdog: sys pads held now:{}", held);

  // The OS alarm queue (OSAlarm: handler +0, fire u64 +8, prev +0x10, next +0x14, period u64 +0x18).
  // "in": timebase ticks from now to the fire time, from the low words (the game's time base and
  // Dolphin's differed by one in the high word; good for +-35 s); the full values are logged too.
  const u64 now_tb = BrawlOnline::GetEngine().GetFakeTimeBase();
  const auto in = [now_tb](u64 fire) { return s32(u32(fire) - u32(now_tb)); };
  std::string alarms;
  bool pad_alarm_queued = false;
  u32 a = rd(Addr::OS_ALARM_QUEUE), prev = 0;
  for (int i = 0; a && i < 64 && PowerPC::MMU::HostIsRAMAddress(guard, a + 0x1F); ++i)
  {
    const u64 fire = u64{rd(a + 8)} << 32 | rd(a + 12);
    const u64 period = u64{rd(a + 0x18)} << 32 | rd(a + 0x1C);
    alarms += fmt::format(" [{:08x} handler {:08x} fire {:x} in {} period {}{}]", a, rd(a), fire, in(fire),
                          period, rd(a + 0x10) == prev ? "" : " BAD-PREV");
    pad_alarm_queued |= a == pad_system;
    prev = a;
    a = rd(a + 0x14);
  }
  WARN_LOG_FMT(BRAWLBACK, "pad watchdog: alarm queue (now {:x}, tail {:08x}, last {:08x}){}", now_tb,
               rd(Addr::OS_ALARM_QUEUE + 4), prev, alarms);
  if (pad_system)
  {
    const u64 fire = u64{rd(pad_system + 8)} << 32 | rd(pad_system + 12);
    WARN_LOG_FMT(BRAWLBACK,
                 "pad watchdog: pad alarm {:08x} {}: handler {:08x} fire in {} ({:x}) prev {:08x} next {:08x} "
                 "period {}",
                 pad_system, pad_alarm_queued ? "queued" : "NOT QUEUED", rd(pad_system), in(fire), fire,
                 rd(pad_system + 0x10), rd(pad_system + 0x14),
                 u64{rd(pad_system + 0x18)} << 32 | rd(pad_system + 0x1C));
  }
  for (const auto& t : system.GetPowerPC().GetDebugInterface().GetThreads(guard))
    WARN_LOG_FMT(BRAWLBACK, "pad watchdog: thread {}", ThreadReport(guard, t->GetAddress()));
}
}  // namespace

void PadsWatchdog(const Core::CPUThreadGuard& guard)
{
  u64 last;
  {
    std::lock_guard lk(s_pads.mutex);
    last = s_pads.latest_ticks;
  }
  const u64 now = BrawlOnline::GetEngine().GetTicks();
  if (last == 0 || now < last)  // no pass yet, or a savestate went back in time
    return;
  const double seconds = double(now - last) / BrawlOnline::GetEngine().GetTicksPerSecond();
  if (!s_pad_watch.stalled)
  {
    if (seconds < 1.0)
      return;
    s_pad_watch.stalled = true;
    if (s_pad_watch.reports++ < PAD_WATCH_MAX_REPORTS)
      ReportPadStall(guard, seconds);
  }
  else if (seconds < 0.1)
  {
    s_pad_watch.stalled = false;
    WARN_LOG_FMT(BRAWLBACK, "pad watchdog: the pad thread runs again");
  }
}

void PadsSetAnchor(u32 port_mask)
{
  std::lock_guard lk(s_pads.mutex);
  s_pads.anchor_ports = port_mask & 0xF;
  if (!s_pads.anchor_ports && !s_pads.session && !s_pads.inject_ports)
    s_pads.current_valid = false;
}

void PadsSetRecording(bool enabled)
{
  std::lock_guard lk(s_pads.mutex);
  s_pads.recording = enabled;
  if (enabled)
    s_pads.recorded.assign(PADS_CAPACITY, std::pair<u32, PadSlots>{});
}

std::vector<std::pair<u32, PadSlots>> PadsRecorded(u32 since)
{
  std::lock_guard lk(s_pads.mutex);
  std::vector<std::pair<u32, PadSlots>> out;
  for (const auto& e : s_pads.recorded)
  {
    if (e.first != 0 && e.first >= since)
      out.push_back(e);
  }
  std::sort(out.begin(), out.end(), [](const auto& a, const auto& b) { return a.first < b.first; });
  return out;
}

void PadsInjectClear()
{
  std::lock_guard lk(s_pads.mutex);
  std::fill(s_pads.inject_valid.begin(), s_pads.inject_valid.end(), false);
  s_pads.inject_ports = 0;
  s_pads.injected = 0;
  s_pads.current_valid = false;
}

void PadsInjectAdd(u32 frame, const PadSlots& slots)
{
  std::lock_guard lk(s_pads.mutex);
  const size_t idx = frame % PADS_CAPACITY;
  if (s_pads.inject.empty())
    s_pads.inject.resize(PADS_CAPACITY);
  s_pads.inject[idx] = {frame, slots};
  s_pads.inject_valid[idx] = true;
}

std::optional<PadSlots> PadsInjectedFor(u32 frame)
{
  std::lock_guard lk(s_pads.mutex);
  const size_t idx = frame % PADS_CAPACITY;
  if (!s_pads.inject_valid[idx] || s_pads.inject[idx].first != frame)
    return std::nullopt;
  return s_pads.inject[idx].second;
}

void PadsInjectSetPorts(u32 port_mask)
{
  std::lock_guard lk(s_pads.mutex);
  s_pads.inject_ports = port_mask & 0xF;
}

void PadsSetCurrent(u32 port_mask, const PadSlots& slots)
{
  std::lock_guard lk(s_pads.mutex);
  s_pads.session = true;
  s_pads.after_end = false;
  s_pads.current = slots;
  s_pads.current_ports = port_mask & 0xF;
  s_pads.current_valid = true;
}

void PadsClearCurrent()
{
  std::lock_guard lk(s_pads.mutex);
  s_pads.session = false;
  s_pads.after_end = false;
  s_pads.current_valid = false;
}

void PadsKeepLocalAfterEnd(int local_pad, int port)
{
  std::lock_guard lk(s_pads.mutex);
  if (local_pad < 0 || local_pad >= 8 || port < 0 || port >= 4)
    return;
  // The last slots the session wrote, every player standing still with the controller they had.
  PadSlots still = s_pads.current;
  for (u32 p = 0; p < 4; ++p)
  {
    u8* pad = still.data() + p * Addr::PAD_STRIDE;
    std::memset(pad, 0, 0x18);      // buttons: current, held, pressed, released
    std::memset(pad + 0x30, 0, 6);  // sticks, C-stick, analog L and R
  }
  s_pads.after_still = still;
  s_pads.after_pad = local_pad;
  s_pads.after_port = static_cast<u32>(port);
  s_pads.after_end = true;
  RefreshAfterEnd();
}

u32 PadsInjectedCount()
{
  std::lock_guard lk(s_pads.mutex);
  return s_pads.injected;
}
}  // namespace Gprb
