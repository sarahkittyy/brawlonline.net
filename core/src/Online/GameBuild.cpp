// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/GameBuild.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <mutex>
#include <optional>
#include <utility>
#include <vector>

#include <fmt/format.h>
#include <mbedtls/sha256.h>
#include <mbedtls/version.h>

#include "Common/CommonTypes.h"
#include "Common/FileUtil.h"
#include "Common/IOFile.h"
#include "Common/Logging/Log.h"
#include "Core/Online/SpecialAssets.h"
#include "Core/Rollback/CardFat.h"

namespace Online::GameBuild
{
namespace
{
std::mutex s_mutex;
std::string s_boot_file;
std::string s_key;
bool s_resolved = false;
std::chrono::steady_clock::time_point s_booted_at;
// What the last accepted hello-resp said of this build (Rooms.cpp). Not forgotten at a boot: the
// connection outlives one, and a boot of another build says `hello` again.
Layout s_layout;       // (under s_mutex)
u32 s_layout_serial = 1;
BannedKinds s_banned{};  // (under s_mutex)
u32 s_banned_serial = 1;
CharacterNames s_character_names;  // (under s_mutex) the running build's, from its card

// A codeset is about 100 KB; a boot file (a launcher .dol) about 350 KB.
constexpr u64 MAX_CODESET = 4u << 20;
constexpr u64 MAX_BOOT_FILE = 64u << 20;
// A BrawlEx config file is 0x40 (COSC) or 0x60 (CSSC) bytes; a folder has one per id (256 at most).
constexpr u64 MAX_CONFIG_FILE = 0x1000;
constexpr size_t MAX_CONFIG_FILES = 0x200;

// "Cosmetic4F.dat" with prefix "cosmetic" -> 0x4F; nullopt for any other name.
std::optional<u8> ConfigId(std::string_view name, std::string_view prefix)
{
  std::string lower(name);
  for (char& c : lower)
    c = static_cast<char>(c >= 'A' && c <= 'Z' ? c + 32 : c);
  if (lower.size() != prefix.size() + 6 || lower.compare(0, prefix.size(), prefix) != 0 ||
      lower.compare(prefix.size() + 2, 4, ".dat") != 0)
  {
    return std::nullopt;
  }
  int id = 0;
  for (size_t i = prefix.size(); i < prefix.size() + 2; ++i)
  {
    const char c = lower[i];
    if (c >= '0' && c <= '9')
      id = id * 16 + (c - '0');
    else if (c >= 'a' && c <= 'f')
      id = id * 16 + (c - 'a' + 10);
    else
      return std::nullopt;
  }
  return static_cast<u8>(id);
}

bool HasMagic(const std::vector<u8>& bytes, std::string_view magic, size_t min_size)
{
  return bytes.size() >= min_size && std::equal(magic.begin(), magic.end(), bytes.begin());
}

// A build's character names from its card's BrawlEx configs (MakeCharacterNames).
CharacterNames ReadCharacterNames(File::IOFile& image, const std::string& folder)
{
  const auto read = [&](std::string_view sub) {
    std::vector<ConfigFile> out;
    const auto files = Machine::SDCard::ReadCardFolder(
        image, image.GetSize(), fmt::format("{}/pf/BrawlEx/{}", folder, sub), MAX_CONFIG_FILE,
        MAX_CONFIG_FILES);
    for (const auto& file : files.value_or(std::vector<Machine::SDCard::FolderFile>{}))
      out.push_back(ConfigFile{file.name, file.bytes});
    return out;
  };
  return MakeCharacterNames(read("CSSSlotConfig"), read("CosmeticConfig"));
}
}  // namespace

CharacterNames MakeCharacterNames(const std::vector<ConfigFile>& css_slots,
                                  const std::vector<ConfigFile>& cosmetics)
{
  constexpr size_t NAME_AT = 0x20, NAME_LEN = 0x20;
  std::array<std::string, 256> cosmetic_names;  // by cosmetic id
  for (const ConfigFile& file : cosmetics)
  {
    const std::optional<u8> id = ConfigId(file.name, "cosmetic");
    if (!id || !HasMagic(file.bytes, "COSC", NAME_AT + 1))
      continue;
    std::string name;
    for (size_t i = NAME_AT; i < std::min(file.bytes.size(), NAME_AT + NAME_LEN); ++i)
    {
      const u8 c = file.bytes[i];
      if (c == 0)
        break;
      if (c >= 0x20 && c < 0x7F)
        name += static_cast<char>(c);
    }
    const size_t first = name.find_first_not_of(' ');
    cosmetic_names[*id] = first == std::string::npos ?
                              std::string() :
                              name.substr(first, name.find_last_not_of(' ') - first + 1);
  }

  CharacterNames out;
  for (int kind = 0x40; kind < 0x100; ++kind)
    out[kind] = cosmetic_names[kind];
  // Below 0x40, the lowest CSS slot that plays the kind names it.
  std::array<std::optional<std::pair<u8, u8>>, 0x40> by_slot;  // kind, cosmetic
  for (const ConfigFile& file : css_slots)
  {
    const std::optional<u8> slot = ConfigId(file.name, "cssslot");
    if (slot && *slot < 0x40 && HasMagic(file.bytes, "CSSC", 0x14))
      by_slot[*slot] = std::pair{file.bytes[0x10], file.bytes[0x13]};
  }
  std::array<bool, 0x40> played{};  // by kind: a CSS slot plays it
  for (const auto& entry : by_slot)
  {
    if (entry && entry->first < 0x40 && !played[entry->first])
    {
      played[entry->first] = true;
      out[entry->first] = cosmetic_names[entry->second];
    }
  }
  // A kind past vanilla's (0x32 on) that no CSS slot plays is an L-load's: its own cosmetic, as
  // from 0x40 (REX's and Cobalt's 0x3F Young Link, Link's L-load). Vanilla's own (Giga Bowser,
  // Wario-Man, the alloys) keep only a CSS slot's name.
  for (int kind = 0x32; kind < 0x40; ++kind)
  {
    if (!played[kind])
      out[kind] = cosmetic_names[kind];
  }
  return out;
}

std::string CharacterName(u8 kind)
{
  std::lock_guard lk(s_mutex);
  return s_character_names[kind];
}

std::string Sha256Hex(const unsigned char* data, size_t size)
{
  std::array<unsigned char, 32> sum{};
#if MBEDTLS_VERSION_MAJOR >= 3  // the recomp's Linux build links mbed TLS 3, which dropped _ret
  mbedtls_sha256(data, size, sum.data(), 0);
#else
  mbedtls_sha256_ret(data, size, sum.data(), 0);
#endif
  std::string out;
  for (const unsigned char b : sum)
    out += fmt::format("{:02x}", b);
  return out;
}

std::vector<std::string> CodeFolders(std::string_view folder)
{
  std::vector<std::string> out;
  std::string at(folder);
  while (!at.empty())
  {
    out.push_back(at);
    const size_t slash = at.rfind('/');
    at = slash == std::string::npos ? std::string() : at.substr(0, slash);
  }
  return out;
}

std::string MakeKey(std::string_view folder, std::string_view boot_sha256,
                    const std::array<std::string, 4>& codeset_sha256)
{
  if (folder.empty())
    return {};
  std::string text = fmt::format("boot={}\n", boot_sha256.empty() ? "-" : boot_sha256);
  for (size_t i = 0; i < CODESETS.size(); ++i)
    text += fmt::format("{}={}\n", CODESETS[i], codeset_sha256[i].empty() ? "-" : codeset_sha256[i]);
  const std::string sum =
      Sha256Hex(reinterpret_cast<const unsigned char*>(text.data()), text.size());
  return fmt::format("{}:{}", folder, sum.substr(0, 32));
}

void OnBoot(std::string boot_file)
{
  std::lock_guard lk(s_mutex);
  s_boot_file = std::move(boot_file);
  s_key.clear();
  s_character_names = {};
  s_resolved = false;
  s_booted_at = std::chrono::steady_clock::now();
}

void Resolve(std::string_view game_path, const std::string& card_image)
{
  std::string boot_file;
  {
    std::lock_guard lk(s_mutex);
    if (s_resolved)
      return;
    boot_file = s_boot_file;
  }
  const std::string folder = SpecialAssets::CardFolder(game_path);
  std::string boot_sha;
  std::array<std::string, 4> codesets;
  CharacterNames names;
  if (!folder.empty())
  {
    if (File::IOFile boot(boot_file, "rb"); boot.IsOpen() && boot.GetSize() <= MAX_BOOT_FILE)
    {
      std::vector<u8> bytes(boot.GetSize());
      if (boot.ReadBytes(bytes.data(), bytes.size()))
        boot_sha = Sha256Hex(bytes.data(), bytes.size());
    }
    // Shared: the emulated SD slot has the image open (as SpecialAssets).
    File::IOFile image(card_image, "rb", File::SharedAccess::ReadWrite);
    // The codesets are in the folder, or for a build whose files are in a folder of its code
    // folder (Combo Mode: files "/ComboMode+/rsbe/", codes "/ComboMode+/") in the nearest folder
    // above it that has any (CodeFolders).
    for (const std::string& codes : CodeFolders(folder))
    {
      for (size_t i = 0; image.IsOpen() && i < CODESETS.size(); ++i)
      {
        const auto bytes = Machine::SDCard::ReadCardFile(
            image, image.GetSize(), fmt::format("{}/{}", codes, CODESETS[i]), MAX_CODESET);
        if (bytes)
          codesets[i] = Sha256Hex(bytes->data(), bytes->size());
      }
      if (std::any_of(codesets.begin(), codesets.end(), [](const auto& s) { return !s.empty(); }))
        break;
    }
    if (image.IsOpen())
      names = ReadCharacterNames(image, folder);
  }
  const std::string key = MakeKey(folder, boot_sha, codesets);
  const auto named = std::count_if(names.begin(), names.end(), [](const auto& n) { return !n.empty(); });
  std::lock_guard lk(s_mutex);
  s_key = key;
  s_character_names = std::move(names);
  s_resolved = true;
  NOTICE_LOG_FMT(NETPLAY,
                 "GameBuild: the game is {} (folder \"{}\", boot {}, codesets {} {} {} {}, {} "
                 "characters named by its card)",
                 key.empty() ? "of no build" : key, folder, boot_sha.substr(0, 12),
                 codesets[0].substr(0, 12), codesets[1].substr(0, 12), codesets[2].substr(0, 12),
                 codesets[3].substr(0, 12), named);
}

std::string Key()
{
  std::lock_guard lk(s_mutex);
  return s_key;
}

void SetLayout(const Layout& layout)
{
  std::lock_guard lk(s_mutex);
  if (layout == s_layout)
    return;
  s_layout = layout;
  if (++s_layout_serial == 0)
    s_layout_serial = 1;
}

Layout GetLayout(u32* serial)
{
  std::lock_guard lk(s_mutex);
  *serial = s_layout_serial;
  return s_layout;
}

void SetBannedKinds(const BannedKinds& kinds)
{
  std::lock_guard lk(s_mutex);
  if (kinds == s_banned)
    return;
  s_banned = kinds;
  if (++s_banned_serial == 0)
    s_banned_serial = 1;
}

BannedKinds GetBannedKinds(u32* serial)
{
  std::lock_guard lk(s_mutex);
  *serial = s_banned_serial;
  return s_banned;
}

bool ReadyForHello(bool no_plugin, int wait_seconds)
{
  std::lock_guard lk(s_mutex);
  if (s_resolved || no_plugin)
    return true;
  return std::chrono::steady_clock::now() - s_booted_at >= std::chrono::seconds(wait_seconds);
}
}  // namespace Online::GameBuild
