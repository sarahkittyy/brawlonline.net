// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Core/CardCodes.h"

#include <algorithm>
#include <array>
#include <cctype>
#include <charconv>
#include <string>

#include "Common/CommonPaths.h"
#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"
#include "Common/StringUtil.h"
#include "Common/Swap.h"
#include "Core/Config/MainSettings.h"
#include "Core/Core.h"
#include "Core/GeckoCode.h"
#include "Core/HW/Memmap.h"
#include "Core/PowerPC/MMU.h"
#include "Core/PowerPC/PowerPC.h"
#include "Core/System.h"

namespace CardCodes
{
namespace
{
constexpr u32 CODE_SIZE = 8;
constexpr u32 BLR = 0x4E800020;
// Sys/codehandler.bin (Gecko OS's codehandleronly) reads its code list's address with
// `lis r15, 0x8000; ori r15, r15, 0x2338` (the list right after it, as GeckoCode.cpp writes it).
constexpr u32 LIST_LIS_OFFSET = 0x104;
constexpr u32 LIST_ORI_OFFSET = 0x108;
constexpr u32 LIST_LIS = 0x3DE08000;
constexpr u32 LIST_ORI = 0x61EF2338;
// Where the game's code is looked for hooks: from the DOL's start, the first 9 MB.
constexpr u32 SCAN_START = 0x80004000;
constexpr u32 SCAN_END = 0x80900000;

struct HookPattern
{
  int type;
  std::vector<u32> words;
};

// Gecko OS 1.9.3's hooks (patchcode.c): the first match of the pattern, then the next blr.
// Checked on Brawl NTSC-U Rev 1 and Rev 2: 1 -> 0x801E9A2C (VISetNextFrameBuffer), 7 -> 0x80200984
// (__AXOutNewFrame), 2 -> 0x80227E50, 4 -> 0x801F0A2C, 5 -> 0x801F0588, 6 -> 0x801E1878.
const std::array<HookPattern, 8> HOOK_PATTERNS = {{
    {1, {0x7CE33B78, 0x38870034, 0x38A70038, 0x38C7004C}},  // VBI
    {2, {0x9A3F005E, 0x38AE0080, 0x389FFFFC, 0x7E0903A6}},  // KPAD read
    {2, {0x801D0060, 0x901E0060, 0x801D0064, 0x901E0064, 0x801D0068, 0x901E0068}},  // old KPAD
    {3, {0x3864002C, 0x48000004, 0x3863FFFF, 0x2C030000}},  // Joypad
    {4, {0x3CA0CC01, 0x38000061, 0x3C804500, 0x98058000}},  // GXDraw
    {5, {0x90010014, 0x800305FC, 0x2C000000, 0x41820008}},  // GXFlush
    {6, {0x90A402E0, 0x806502E4, 0x908502E4, 0x2C030000}},  // OSSleepThread
    {7, {0x3800000E, 0x7FE3FB78, 0xB0050000, 0x38800080}},  // AXNextFrame
}};

struct State
{
  bool installed = false;
  // The card's end line (F0000000 00000000): a room's codes go there.
  u32 end_line = 0;
  u32 list_end = 0;
};
State s_state;

std::string_view Trim(std::string_view s)
{
  while (!s.empty() && std::isspace(static_cast<unsigned char>(s.front())))
    s.remove_prefix(1);
  while (!s.empty() && std::isspace(static_cast<unsigned char>(s.back())))
    s.remove_suffix(1);
  return s;
}

std::optional<u32> ParseHex(std::string_view s)
{
  s = Trim(s);
  if (s.size() > 2 && s[0] == '0' && (s[1] == 'x' || s[1] == 'X'))
    s.remove_prefix(2);
  u32 value = 0;
  const auto [end, ec] = std::from_chars(s.data(), s.data() + s.size(), value, 16);
  if (ec != std::errc() || end != s.data() + s.size() || s.empty())
    return std::nullopt;
  return value;
}

// The hex words between "name(" and ")".
std::vector<u32> Arguments(std::string_view line)
{
  std::vector<u32> out;
  const size_t open = line.find('(');
  const size_t close = line.rfind(')');
  if (open == std::string_view::npos || close == std::string_view::npos || close < open)
    return out;
  for (const std::string& part : SplitString(std::string(line.substr(open + 1, close - open - 1)), ','))
  {
    const std::optional<u32> v = ParseHex(part);
    if (!v)
      return {};
    out.push_back(*v);
  }
  return out;
}

bool MatchesGame(std::string_view pattern, std::string_view game_id)
{
  if (pattern.size() > game_id.size())
    return false;
  for (size_t i = 0; i < pattern.size(); ++i)
  {
    if (pattern[i] != '?' && std::toupper(static_cast<unsigned char>(pattern[i])) !=
                                 std::toupper(static_cast<unsigned char>(game_id[i])))
      return false;
  }
  return true;
}

bool IsHeader(std::string_view line)
{
  if (line.size() < 2 || line.back() != ':')
    return false;
  const std::string_view id = Trim(line.substr(0, line.size() - 1));
  return !id.empty() && id.size() <= 6 && std::ranges::all_of(id, [](char c) {
    return std::isalnum(static_cast<unsigned char>(c)) || c == '?';
  });
}

u32 Read32(std::span<const u8> bytes, size_t offset)
{
  return static_cast<u32>(bytes[offset]) << 24 | static_cast<u32>(bytes[offset + 1]) << 16 |
         static_cast<u32>(bytes[offset + 2]) << 8 | static_cast<u32>(bytes[offset + 3]);
}

u32 Branch(u32 from, u32 to)
{
  return 0x48000000 | ((to - from) & 0x03FFFFFC);
}
}  // namespace

GameConfig ParseGameConfig(std::string_view text, std::string_view game_id)
{
  GameConfig config;
  bool active = true;
  for (const std::string& raw : SplitString(std::string(text), '\n'))
  {
    const std::string_view line = Trim(raw);
    if (line.empty() || line.starts_with('#') || line.starts_with("//"))
      continue;
    if (IsHeader(line))
    {
      active = MatchesGame(Trim(line.substr(0, line.size() - 1)), game_id);
      continue;
    }
    if (!active)
      continue;
    if (line.starts_with("pokeifequal"))
    {
      const std::vector<u32> args = Arguments(line);
      if (args.size() == 4)
        config.pokes.push_back({args[2], args[3], args[0], args[1]});
      continue;
    }
    if (line.starts_with("poke"))
    {
      const std::vector<u32> args = Arguments(line);
      if (args.size() == 2)
        config.pokes.push_back({args[0], args[1], std::nullopt, 0});
      continue;
    }
    const size_t eq = line.find('=');
    if (eq == std::string_view::npos)
      continue;
    const std::string_view key = Trim(line.substr(0, eq));
    const std::string_view value = Trim(line.substr(eq + 1));
    if (key == "codeliststart")
    {
      if (const std::optional<u32> v = ParseHex(value))
        config.list_start = *v;
    }
    else if (key == "codelistend")
    {
      if (const std::optional<u32> v = ParseHex(value))
        config.list_end = *v;
    }
    else if (key == "hooktype")
    {
      int v = 0;
      if (std::from_chars(value.data(), value.data() + value.size(), v).ec == std::errc())
        config.hook_type = v;
    }
  }
  return config;
}

size_t CodeListSize(std::span<const u8> gct)
{
  if (gct.size() < 2 * CODE_SIZE || Read32(gct, 0) != 0x00D0C0DE || Read32(gct, 4) != 0x00D0C0DE)
    return 0;
  for (size_t i = CODE_SIZE; i + CODE_SIZE <= gct.size(); i += CODE_SIZE)
  {
    if (Read32(gct, i) == 0xF0000000 && Read32(gct, i + 4) == 0)
      return i + CODE_SIZE;
  }
  return 0;
}

std::optional<u32> FindHook(std::span<const u32> words, u32 base, int hook_type)
{
  for (const HookPattern& pattern : HOOK_PATTERNS)
  {
    if (pattern.type != hook_type)
      continue;
    const size_t n = pattern.words.size();
    for (size_t i = 0; i + n <= words.size(); ++i)
    {
      if (!std::equal(pattern.words.begin(), pattern.words.end(), words.begin() + i))
        continue;
      for (size_t j = i + n; j < words.size() && j < i + n + 0x400; ++j)
      {
        if (words[j] == BLR)
          return base + static_cast<u32>(j * 4);
      }
      return std::nullopt;
    }
  }
  return std::nullopt;
}

bool IsConfigured()
{
  return !Config::Get(Config::MAIN_CARD_CODES).empty();
}

void Reset()
{
  s_state = {};
}

void InstallAtBoot(const Core::CPUThreadGuard& guard, std::string_view game_id)
{
  s_state = {};
  if (!IsConfigured())
    return;

  const std::string gct_path = Config::Get(Config::MAIN_CARD_CODES);
  const std::string config_path = Config::Get(Config::MAIN_CARD_CODES_CONFIG);
  std::string gct_text;
  if (!File::ReadFileToString(gct_path, gct_text))
  {
    ERROR_LOG_FMT(ACTIONREPLAY, "Card codes: cannot read {}", gct_path);
    return;
  }
  const std::span<const u8> gct(reinterpret_cast<const u8*>(gct_text.data()), gct_text.size());
  const size_t gct_size = CodeListSize(gct);
  if (gct_size == 0)
  {
    ERROR_LOG_FMT(ACTIONREPLAY, "Card codes: {} is not a code list (no 00D0C0DE header or F0 end)",
                  gct_path);
    return;
  }
  GameConfig config;
  if (!config_path.empty())
  {
    std::string text;
    if (File::ReadFileToString(config_path, text))
      config = ParseGameConfig(text, game_id);
    else
      WARN_LOG_FMT(ACTIONREPLAY, "Card codes: cannot read {}; Gecko OS's defaults", config_path);
  }

  std::string handler;
  if (!File::ReadFileToString(File::GetSysDirectory() + GECKO_CODE_HANDLER, handler) ||
      handler.size() % 4 != 0 || handler.size() <= LIST_ORI_OFFSET + 4 ||
      Gecko::INSTALLER_BASE_ADDRESS + handler.size() > Gecko::INSTALLER_END_ADDRESS)
  {
    ERROR_LOG_FMT(ACTIONREPLAY, "Card codes: " GECKO_CODE_HANDLER " is missing or not the expected one");
    return;
  }
  const std::span<const u8> handler_bytes(reinterpret_cast<const u8*>(handler.data()), handler.size());
  if (Read32(handler_bytes, LIST_LIS_OFFSET) != LIST_LIS ||
      Read32(handler_bytes, LIST_ORI_OFFSET) != LIST_ORI)
  {
    ERROR_LOG_FMT(ACTIONREPLAY, "Card codes: " GECKO_CODE_HANDLER " does not read its list at +0x{:x}",
                  LIST_LIS_OFFSET);
    return;
  }

  // Gecko OS's own handler is shorter than Dolphin's: its default list start (0x800022A8) would be
  // inside ours, whose last 8 bytes are where its own list starts.
  const u32 handler_list = Gecko::INSTALLER_BASE_ADDRESS + static_cast<u32>(handler.size()) - CODE_SIZE;
  if (config.list_start < handler_list && config.list_start + gct_size > Gecko::INSTALLER_BASE_ADDRESS)
    config.list_start = handler_list;
  if (config.list_start % 4 != 0 || config.list_end <= config.list_start ||
      gct_size > config.list_end - config.list_start)
  {
    ERROR_LOG_FMT(ACTIONREPLAY,
                  "Card codes: {} bytes of codes do not fit between {:08x} and {:08x}", gct_size,
                  config.list_start, config.list_end);
    return;
  }

  auto& system = guard.GetSystem();
  auto& memory = system.GetMemory();
  const u32 ram_end = 0x80000000 + memory.GetRamSizeReal();
  const u32 scan_end = std::min(SCAN_END, ram_end);
  std::vector<u32> words((scan_end - SCAN_START) / 4);
  for (size_t i = 0; i < words.size(); ++i)
    words[i] = PowerPC::MMU::HostRead<u32>(guard, SCAN_START + static_cast<u32>(i * 4));
  int hook_type = config.hook_type;
  std::optional<u32> hook = FindHook(words, SCAN_START, hook_type);
  if (!hook && hook_type != 1)
  {
    WARN_LOG_FMT(ACTIONREPLAY, "Card codes: no hook of type {} in the game; the VI hook instead",
                 hook_type);
    hook_type = 1;
    hook = FindHook(words, SCAN_START, hook_type);
  }
  if (!hook)
  {
    ERROR_LOG_FMT(ACTIONREPLAY, "Card codes: no place in the game to hook the code handler");
    return;
  }

  // The handler, as GeckoCode.cpp installs it (the Wii's MMIO), reading the list at list_start.
  const u8 mmio_addr = system.IsWii() ? 0xCD : 0xCC;
  for (u32 i = 0; i < handler.size(); i += 4)
  {
    u32 word = Read32(handler_bytes, i);
    if (word == (0x3f000000u | ((mmio_addr ^ 1) << 8)))
      word = 0x3f000000u | mmio_addr << 8;
    else if (i == LIST_LIS_OFFSET)
      word = 0x3DE00000 | (config.list_start >> 16);
    else if (i == LIST_ORI_OFFSET)
      word = 0x61EF0000 | (config.list_start & 0xFFFF);
    PowerPC::MMU::HostWrite<u32>(guard, word, Gecko::INSTALLER_BASE_ADDRESS + i);
  }
  // HLE_Misc::GeckoCodeHandlerICacheFlush's count, and the handler's "codes on" byte.
  PowerPC::MMU::HostWrite<u32>(guard, Gecko::MAGIC_GAMEID, Gecko::INSTALLER_BASE_ADDRESS);
  PowerPC::MMU::HostWrite<u8>(guard, 1, Gecko::INSTALLER_BASE_ADDRESS + 7);

  for (u32 i = 0; i < gct_size; i += 4)
    PowerPC::MMU::HostWrite<u32>(guard, Read32(gct, i), config.list_start + i);

  size_t pokes = 0;
  for (const Poke& poke : config.pokes)
  {
    if (poke.if_address && PowerPC::MMU::HostRead<u32>(guard, *poke.if_address) != poke.if_value)
      continue;
    PowerPC::MMU::HostWrite<u32>(guard, poke.value, poke.address);
    ++pokes;
  }

  PowerPC::MMU::HostWrite<u32>(guard, Branch(*hook, Gecko::ENTRY_POINT), *hook);

  s_state.installed = true;
  s_state.end_line = config.list_start + static_cast<u32>(gct_size) - CODE_SIZE;
  s_state.list_end = config.list_end;

  // The handler runs once before the game's first instruction, as under the loaders: its codes
  // patch the game before any of it runs. It returns to LR, the game's entry.
  auto& ppc_state = system.GetPPCState();
  LR(ppc_state) = ppc_state.pc;
  ppc_state.pc = ppc_state.npc = Gecko::ENTRY_POINT;
  ppc_state.iCache.Reset(system.GetJitInterface());

  NOTICE_LOG_FMT(ACTIONREPLAY,
                 "Card codes: {} bytes from {} at {:08x}..{:08x} (to {:08x}), hooktype {} at {:08x}, "
                 "{} of {} pokes",
                 gct_size, gct_path, config.list_start, config.list_start + gct_size,
                 config.list_end, hook_type, *hook, pokes, config.pokes.size());
}

bool IsInstalled()
{
  return s_state.installed;
}

bool AppendCodes(const Core::CPUThreadGuard& guard, std::span<const Gecko::GeckoCode> codes)
{
  if (!s_state.installed)
    return false;
  const u32 last = s_state.list_end - CODE_SIZE;
  u32 next = s_state.end_line;
  for (const Gecko::GeckoCode& code : codes)
  {
    if (next + code.codes.size() * CODE_SIZE > last)
    {
      WARN_LOG_FMT(ACTIONREPLAY, "Card codes: no room after the card's codes for \"{}\"", code.name);
      continue;
    }
    for (const Gecko::GeckoCode::Code& line : code.codes)
    {
      PowerPC::MMU::HostWrite<u32>(guard, line.address, next);
      PowerPC::MMU::HostWrite<u32>(guard, line.data, next + 4);
      next += CODE_SIZE;
    }
  }
  PowerPC::MMU::HostWrite<u32>(guard, 0xF0000000, next);
  PowerPC::MMU::HostWrite<u32>(guard, 0x00000000, next + 4);
  // Five more icache flushes for the codes' patches (HLE_Misc::GeckoCodeHandlerICacheFlush).
  PowerPC::MMU::HostWrite<u32>(guard, Gecko::MAGIC_GAMEID, Gecko::INSTALLER_BASE_ADDRESS);
  auto& system = guard.GetSystem();
  system.GetPPCState().iCache.Reset(system.GetJitInterface());
  NOTICE_LOG_FMT(ACTIONREPLAY, "Card codes: {} of Dolphin's codes after the card's ({} bytes)",
                 codes.size(), next - s_state.end_line);
  return next != s_state.end_line || codes.empty();
}
}  // namespace CardCodes
