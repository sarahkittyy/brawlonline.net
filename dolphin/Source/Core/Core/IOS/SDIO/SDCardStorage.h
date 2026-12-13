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
// another, inside the card. The game's own writes (none unless [Core] WiiSDCardAllowWrites) land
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

private:
  explicit SDCardOverlayStorage(const std::string& card_path);

  static constexpr u64 SECTOR = 512;
  SDCardFileStorage m_base;
  // offset -> bytes; ranges never overlap.
  std::map<u64, std::vector<u8>> m_ranges;
  std::map<u64, std::array<u8, SECTOR>> m_written;  // by sector
};

// The storage of the emulated session about to boot, or nullptr for the image file. Set by
// Core's emulation thread before the hardware starts and cleared after it shut down.
void SetSDCardSessionStorage(std::shared_ptr<SDCardStorage> storage);
std::shared_ptr<SDCardStorage> GetSDCardSessionStorage();
}  // namespace IOS::HLE
