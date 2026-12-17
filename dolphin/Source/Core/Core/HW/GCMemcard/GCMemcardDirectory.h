// Copyright 2014 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#pragma once

#include <mutex>
#include <string>
#include <thread>
#include <vector>

#include "Common/Event.h"
#include "Core/HW/GCMemcard/GCIFile.h"
#include "Core/HW/GCMemcard/GCMemcard.h"
#include "Core/HW/GCMemcard/GCMemcardBase.h"
#include "DiscIO/Enums.h"

// Uncomment this to write the system data of the memorycard from directory to disc
// #define _WRITE_MC_HEADER 1
void MigrateFromMemcardFile(const std::string& directory_name, ExpansionInterface::Slot card_slot,
                            DiscIO::Region region);

class GCMemcardDirectory : public MemoryCardBase
{
public:
  // A whole-machine session's card (`session`, docs/design/brawl-mods.md §6.5) is written to
  // `directory` only with `write_back` (the player who booted the game): a save the game changed
  // once the card has had no writes for a second (SessionWriteBack), and the whole card when the
  // session ends. The card itself never changes for it (its state is the same on every machine).
  // `write_back_directory`: the write-back goes there instead, each save to the file of its name in
  // it (a lobby's host whose card started from a copy of its store's files, room-lobby.md).
  GCMemcardDirectory(std::string directory, ExpansionInterface::Slot slot,
                     const Memcard::HeaderData& header_data, u32 game_id, bool session = false,
                     bool write_back = false, std::string write_back_directory = {});
  ~GCMemcardDirectory() override;

  GCMemcardDirectory(const GCMemcardDirectory&) = delete;
  GCMemcardDirectory& operator=(const GCMemcardDirectory&) = delete;
  GCMemcardDirectory(GCMemcardDirectory&&) = delete;
  GCMemcardDirectory& operator=(GCMemcardDirectory&&) = delete;

  static std::vector<std::string> GetFileNamesForGameID(const std::string& directory,
                                                        const std::string& game_id);
  void FlushToFile();
  void FlushThread();
  s32 Read(u32 src_address, s32 length, u8* dest_address) override;
  s32 Write(u32 dest_address, s32 length, const u8* src_address) override;
  void ClearBlock(u32 address) override;
  void ClearAll() override {}
  void DoState(PointerWrap& p) override;

private:
  bool LoadGCI(Memcard::GCIFile gci);
  inline s32 SaveAreaRW(u32 block, bool writing = false);
  // s32 DirectoryRead(u32 offset, u32 length, u8* dest_address);
  s32 DirectoryWrite(u32 dest_address, u32 length, const u8* src_address);
  inline void SyncSaves();
  bool SetUsedBlocks(int save_index);
  // A session card with write-back, while the session runs: each save the game changed goes to its
  // file in the store (bug report #780: a session's saves were lost when Dolphin did not end
  // normally). The saves are copied under the card's lock and written outside it; nothing of the
  // card's state changes, so its state stays the same as every other player's.
  void SessionWriteBack();
  // The file a session save at `index` goes back to: the one it was loaded from (in the write-back
  // folder when there is one), else the one SessionWriteBack made for it.
  std::string SessionTarget(size_t index) const;

  u32 m_game_id;
  s32 m_last_block;
  u8* m_last_block_address;

  Memcard::Header m_hdr;
  Memcard::Directory m_dir1;
  Memcard::Directory m_dir2;
  Memcard::BlockAlloc m_bat1;
  Memcard::BlockAlloc m_bat2;
  std::vector<Memcard::GCIFile> m_saves;

  std::string m_save_directory;
  bool m_session = false;
  bool m_session_write_back = false;
  std::string m_write_back_directory;
  // A session's card: the file each save at that index was loaded from. The saves themselves hold
  // no paths while the session runs, so its state is the same bytes on every player's machine
  // (the image digest the players vouch with, bug report #128) and a path a peer sent is never
  // used; the paths are put back for the write-back when the session ends.
  std::vector<std::string> m_session_files;
  // SessionWriteBack's own record, per index of a save it wrote: the file, the save it was (game
  // code, maker and file name) and a hash of what it holds. The flush thread's alone until the
  // destructor (after the thread ends) hands the files to the last write-back.
  struct WrittenSave
  {
    std::string file;
    std::string identity;
    u64 hash = 0;
  };
  std::vector<WrittenSave> m_written;
  Common::Event m_flush_trigger;
  std::mutex m_write_mutex;
  Common::Flag m_exiting;
  std::thread m_flush_thread;
};
