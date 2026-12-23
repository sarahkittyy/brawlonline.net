// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// What the emulated SD card reads and writes. Usually the SD card image file itself. A
// whole-machine session (Other Games rooms) hands the slot its own storage instead
// (Machine::SDCard::SessionCard): the session's writes land in a throwaway layer, a joiner plays
// the session's card, and the layer rolls back with the rest of the machine.

#pragma once

#include <array>
#include <map>
#include <memory>
#include <string>
#include <vector>

#include "Common/CommonTypes.h"
#include "Common/IOFile.h"

namespace IOS::HLE
{
class SDCardStorage
{
public:
  virtual ~SDCardStorage() = default;

  virtual bool IsOpen() const = 0;
  virtual u64 GetSize() const = 0;
  virtual bool Read(u64 offset, u8* dst, u64 size) = 0;
  virtual bool Write(u64 offset, const u8* src, u64 size) = 0;

  // Rollback: a counter of the writes so far, kept in savestates; loading a state puts the
  // card's contents back to what they were at that count.
  virtual u64 GetWriteSeq() const { return 0; }
  virtual void RewindTo(u64 write_seq) {}
};

class SDCardReadAhead;

// The SD card image file, read and written in place (Dolphin outside a session; a whole-machine
// session reads the player's own image through one, read only). Its reads are read ahead.
class SDCardFileStorage final : public SDCardStorage
{
public:
  explicit SDCardFileStorage(const std::string& path, bool read_only = false);
  ~SDCardFileStorage() override;

  bool IsOpen() const override;
  u64 GetSize() const override;
  bool Read(u64 offset, u8* dst, u64 size) override;
  bool Write(u64 offset, const u8* src, u64 size) override;

private:
  File::IOFile m_file;
  std::unique_ptr<SDCardReadAhead> m_read_ahead;
};

// The SD card image file, read only, with some of its bytes replaced (`[Core] WiiSDCardOverlay`,
// a file the launcher writes: the launcher's Skins tab shows a skin in a preview match without
// touching the player's card, docs/design/skins.md). The overlay file is the launcher's FAT
// writer's changes to the card, kept apart: "BOSDOVL1", u32 count, u32 0, then `count` ranges of
// (u64 offset, u32 length, u32 0, `length` bytes), little-endian, in offset order, apart from one
// another, inside the card. Version 2 ("BOSDOVL2", u32 range count, u32 file count, then the files'
// paths, each a u16 length and UTF-8, then the ranges) can also take a range's bytes from one of
// the files: (u64 offset, u32 length, u32 file index, u64 offset in the file); a file index of
// 0xFFFFFFFF is literal bytes as in version 1 (the launcher's skins of the player,
// docs/design/skins-library.md §8). Those files are read when the game reads their range: a missing
// or short file reads as zeros. Version 3 ("BOSDOVL3", u32 range count, u32 file count, u64 the
// card's size, then as version 2) is a card larger than its image, which keeps room for skins on the
// builds' nearly full cards: past the image's end it is zeros, and a file index of 0xFFFFFFFE is a
// range of zeros with nothing after it. The game's own writes (none unless [Core] WiiSDCardAllowWrites) land
// in memory and are gone when it closes.
class SDCardOverlayStorage final : public SDCardStorage
{
public:
  // nullptr (and `error`) when the card does not open or the overlay file is not one.
  static std::shared_ptr<SDCardOverlayStorage> Open(const std::string& card_path,
                                                    const std::string& overlay_path,
                                                    std::string* error);

  bool IsOpen() const override;
  u64 GetSize() const override;
  bool Read(u64 offset, u8* dst, u64 size) override;
  bool Write(u64 offset, const u8* src, u64 size) override;

  size_t RangeCount() const { return m_ranges.size(); }
  // FNV-1a of the overlay file.
  u64 Hash() const { return m_hash; }

  // Keeps the game's writes in the file `path` too, each as it is made, so that the launcher can
  // put what the game saved on the card once this Dolphin is gone (ppo-skins card_writes.rs). Writes
  // already in it (this Dolphin's, before it booted the card again) are laid over the card.
  // "BOSDWRT1", then per write u64 offset, u32 length (little-endian) and the bytes.
  bool KeepWritesIn(const std::string& path);

private:
  explicit SDCardOverlayStorage(const std::string& card_path);
  bool Lay(u64 offset, const u8* src, u64 size);

  static constexpr u64 SECTOR = 512;
  SDCardFileStorage m_base;
  static constexpr u32 LITERAL = 0xFFFFFFFF;
  static constexpr u32 ZEROS = 0xFFFFFFFE;
  struct Range
  {
    u64 length = 0;
    u32 file = LITERAL;    // index into m_files, or LITERAL: `bytes`, or ZEROS
    u64 file_offset = 0;
    std::vector<u8> bytes;
  };
  // offset -> range; ranges never overlap.
  std::map<u64, Range> m_ranges;
  std::vector<std::string> m_files;
  std::map<u64, std::array<u8, SECTOR>> m_written;  // by sector
  u64 m_hash = 0;
  u64 m_size = 0;  // the card's, at least its image's
  ::File::IOFile m_journal;
};

// What the launcher lists of the cards this Dolphin may play (`[Core] WiiSDCardList`, a JSON file:
// {"version": 1, "cards": [{"card", "size", "time", "overlay", "writes", "textures"}]}). A search of
// several games switches between builds in place, each with its own card, so an overlay goes with
// its card and never with the Dolphin. An overlay holds the card's file tables: for a card changed
// since the list was written (its size, or its time in seconds since 1970) it is not used.
//
// The card at `card_path` through its overlay, or nullptr when it has none (the plain image then).
// Every open of a card until CloseListedSDCards gives the same storage, with the game's writes.
std::shared_ptr<SDCardStorage> OpenListedSDCard(const std::string& card_path);
void CloseListedSDCards();
// The overlay a boot of the card would use, as text ("" when none): what a snapshot of a build must
// have been made with (Online::GameSwitch).
std::string ListedSDCardStamp(const std::string& card_path);
// The card's own folder in Load/Textures ("" when it has none), on top of the game ID's, which every
// Brawl build shares.
std::string ListedSDCardTextures(const std::string& card_path);

// The storage of the emulated session about to boot, or nullptr for the image file. Set by
// Core's emulation thread before the hardware starts and cleared after it shut down.
void SetSDCardSessionStorage(std::shared_ptr<SDCardStorage> storage);
std::shared_ptr<SDCardStorage> GetSDCardSessionStorage();
}  // namespace IOS::HLE
