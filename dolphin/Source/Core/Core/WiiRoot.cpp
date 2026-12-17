// Copyright 2016 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Core/WiiRoot.h"

#include <algorithm>
#include <utility>

#include <optional>
#include <set>
#include <string>
#include <vector>

#include <fmt/format.h>

#include "Common/CommonPaths.h"
#include "Common/CommonTypes.h"
#include "Common/FileUtil.h"
#include "Common/IOFile.h"
#include "Common/Logging/Log.h"
#include "Common/NandPaths.h"
#include "Common/StringUtil.h"
#include "Core/Boot/Boot.h"
#include "Core/CommonTitles.h"
#include "Core/ConfigManager.h"
#include "Core/HW/WiiSave.h"
#include "Core/IOS/ES/ES.h"
#include "Core/IOS/FS/FileSystem.h"
#include "Core/IOS/FS/HostBackend/FS.h"
#include "Core/Online/ModsRoom.h"
#include "Core/IOS/IOS.h"
#include "Core/IOS/Uids.h"
#include "Core/Movie.h"
#include "Core/NetPlayClient.h"
#include "Core/Rollback/MachineSession.h"
#include "Core/Config/MainSettings.h"
#include "DiscIO/Volume.h"
#include "Core/SysConf.h"
#include "Core/System.h"
#include "Core/Config/SYSCONFSettings.h"


namespace Core
{
namespace FS = IOS::HLE::FS;

static std::string s_temp_wii_root;
static std::string s_temp_redirect_root;
static bool s_wii_root_initialized = false;
// This boot's NAND is a whole-machine session's (Machine): never copied back into the player's
// NAND. Its game's save comes from the build's own store (`<User>/Saves/<build>/`, a NAND root of
// its own: P+'s NAND is neither read nor written, and every Brawl mod, which all use Brawl's title,
// keeps its own save), and goes back there at the end when this player booted the game (a joiner
// plays the host's save, from the host's machine image).
static bool s_machine_session_nand = false;
static std::string s_store_root;
static u64 s_store_title = 0;
static bool s_store_write_back = false;
// The store's collect.vff stays (a lobby's host, Machine::KeepsStartSave): the session started
// from an empty one, and the host's Stage Builder stages, replays and snapshots are its own.
static bool s_store_keeps_vff = false;
static std::vector<IOS::HLE::FS::NandRedirect> s_nand_redirects;

// When Temp NAND + Redirects are both active, we need to keep track of where each redirect path
// should be copied back to after a successful session finish.
struct TempRedirectPath
{
  std::string real_path;
  std::string temp_path;
};
static std::vector<TempRedirectPath> s_temp_nand_redirects;

const std::vector<IOS::HLE::FS::NandRedirect>& GetActiveNandRedirects()
{
  return s_nand_redirects;
}

static bool CopyBackupFile(const std::string& path_from, const std::string& path_to)
{
  if (!File::Exists(path_from))
    return false;

  File::CreateFullPath(path_to);

  return File::CopyRegularFile(path_from, path_to);
}

static void DeleteBackupFile(const std::string& file_name)
{
  File::Delete(File::GetUserPath(D_BACKUP_IDX) + file_name);
}

static void BackupFile(const std::string& path_in_nand)
{
  const std::string file_name = PathToFileName(path_in_nand);
  const std::string original_path = File::GetUserPath(D_WIIROOT_IDX) + path_in_nand;
  const std::string backup_path = File::GetUserPath(D_BACKUP_IDX) + file_name;

  CopyBackupFile(original_path, backup_path);
}

static void RestoreFile(const std::string& path_in_nand)
{
  const std::string file_name = PathToFileName(path_in_nand);
  const std::string original_path = File::GetUserPath(D_WIIROOT_IDX) + path_in_nand;
  const std::string backup_path = File::GetUserPath(D_BACKUP_IDX) + file_name;

  if (CopyBackupFile(backup_path, original_path))
    DeleteBackupFile(file_name);
}

// The NAND directory `path` with every file and directory in it, metadata included, from one file
// system to another (WiiSave::Copy rebuilds a save from its parts and can leave files behind).
static bool CopyNandTree(FS::FileSystem* source, FS::FileSystem* dest, const std::string& path,
                         int depth = 0);

static void CopySave(FS::FileSystem* source, FS::FileSystem* dest, const u64 title_id)
{
  dest->CreateFullPath(IOS::PID_KERNEL, IOS::PID_KERNEL, Common::GetTitleDataPath(title_id) + '/',
                       0, {FS::Mode::ReadWrite, FS::Mode::ReadWrite, FS::Mode::ReadWrite});
  const auto source_save = WiiSave::MakeNandStorage(source, title_id);
  const auto dest_save = WiiSave::MakeNandStorage(dest, title_id);
  WiiSave::Copy(source_save.get(), dest_save.get());
}

static bool CopyNandFile(FS::FileSystem* source_fs, const std::string& source_file,
                         FS::FileSystem* dest_fs, const std::string& dest_file)
{
  auto source_handle =
      source_fs->OpenFile(IOS::PID_KERNEL, IOS::PID_KERNEL, source_file, IOS::HLE::FS::Mode::Read);
  // If the source file doesn't exist, there is nothing more to do.
  // This function must not create an empty file on the destination filesystem.
  if (!source_handle)
    return true;

  dest_fs->CreateFullPath(IOS::PID_KERNEL, IOS::PID_KERNEL, dest_file, 0,
                          {FS::Mode::ReadWrite, FS::Mode::ReadWrite, FS::Mode::ReadWrite});

  auto dest_handle =
      dest_fs->CreateAndOpenFile(IOS::PID_KERNEL, IOS::PID_KERNEL, source_file,
                                 {IOS::HLE::FS::Mode::ReadWrite, IOS::HLE::FS::Mode::ReadWrite,
                                  IOS::HLE::FS::Mode::ReadWrite});
  if (!dest_handle)
    return false;

  std::vector<u8> buffer(source_handle->GetStatus()->size);
  if (!source_handle->Read(buffer.data(), buffer.size()))
    return false;
  if (!dest_handle->Write(buffer.data(), buffer.size()))
    return false;

  return true;
}

static bool CopyNandTree(FS::FileSystem* source, FS::FileSystem* dest, const std::string& path,
                         int depth)
{
  if (depth > 8)
    return false;
  const auto entries = source->ReadDirectory(IOS::PID_KERNEL, IOS::PID_KERNEL, path);
  if (!entries)
    return false;
  const FS::Modes rw{FS::Mode::ReadWrite, FS::Mode::ReadWrite, FS::Mode::ReadWrite};
  dest->CreateFullPath(IOS::PID_KERNEL, IOS::PID_KERNEL, path + '/', 0, rw);
  dest->CreateDirectory(IOS::PID_KERNEL, IOS::PID_KERNEL, path, 0, rw);
  bool ok = true;
  for (const std::string& name : *entries)
  {
    const std::string child = path + '/' + name;
    const auto meta = source->GetMetadata(IOS::PID_KERNEL, IOS::PID_KERNEL, child);
    if (!meta)
    {
      ok = false;
      continue;
    }
    if (meta->is_file)
      ok &= CopyNandFile(source, child, dest, child);
    else
      ok &= CopyNandTree(source, dest, child, depth + 1);
    dest->SetMetadata(IOS::PID_KERNEL, child, meta->uid, meta->gid, meta->attribute, meta->modes);
  }
  return ok;
}

// A host folder (a title's `data` folder: a lobby's start save, room-lobby.md) into the NAND
// directory `nand_dir`, its sub-folders too, in name order at each level; names are Dolphin's
// escaped host names (Common::EscapeFileName), as the build's store has them. The number of files
// copied, or nullopt when one could not be.
static bool CopyHostTreeToNand(const File::FSTEntry& folder, FS::FileSystem* dest,
                               const std::string& nand_dir, size_t* files)
{
  const FS::Modes rw{FS::Mode::ReadWrite, FS::Mode::ReadWrite, FS::Mode::ReadWrite};
  std::vector<const File::FSTEntry*> children;
  for (const File::FSTEntry& e : folder.children)
    children.push_back(&e);
  std::ranges::sort(children, {}, &File::FSTEntry::virtualName);
  for (const File::FSTEntry* e : children)
  {
    const std::string name = Common::UnescapeFileName(e->virtualName);
    if (name.empty() || name.size() > 12 || name.find('/') != std::string::npos || name == "." ||
        name == "..")
      return false;
    const std::string path = nand_dir + '/' + name;
    if (e->isDirectory)
    {
      if (dest->CreateDirectory(IOS::PID_KERNEL, IOS::PID_KERNEL, path, 0, rw) !=
              FS::ResultCode::Success ||
          !CopyHostTreeToNand(*e, dest, path, files))
        return false;
      continue;
    }
    std::string bytes;
    if (!File::ReadFileToString(e->physicalName, bytes))
      return false;
    const auto file = dest->CreateAndOpenFile(IOS::PID_KERNEL, IOS::PID_KERNEL, path, rw);
    if (!file || !file->Write(reinterpret_cast<const u8*>(bytes.data()), bytes.size()))
      return false;
    ++*files;
  }
  return true;
}

static std::optional<size_t> CopyHostFilesToNand(const std::string& folder, FS::FileSystem* dest,
                                                 const std::string& nand_dir)
{
  // A Wii title's save is at most 16 MB (its NAND quota): anything near twice that is no save.
  constexpr u64 MAX_SAVE_BYTES = 32ull << 20;
  const File::FSTEntry tree = File::ScanDirectoryTree(folder, true);
  // A folder's FSTEntry size counts its entries, not their bytes.
  const auto bytes = [](const auto& self, const File::FSTEntry& e) -> u64 {
    u64 n = e.isDirectory ? 0 : e.size;
    for (const File::FSTEntry& child : e.children)
      n += self(self, child);
    return n;
  };
  if (tree.children.empty() || bytes(bytes, tree) > MAX_SAVE_BYTES)
    return std::nullopt;
  const FS::Modes rw{FS::Mode::ReadWrite, FS::Mode::ReadWrite, FS::Mode::ReadWrite};
  dest->CreateFullPath(IOS::PID_KERNEL, IOS::PID_KERNEL, nand_dir + '/', 0, rw);
  size_t files = 0;
  if (!CopyHostTreeToNand(tree, dest, nand_dir, &files) || files == 0)
    return std::nullopt;
  return files;
}

// A whole-machine session's save goes back to the build's store while the game runs too (bug
// report #780: it went back only when the session ended, so a crash, a killed Dolphin or a stuck
// Stop lost it), by the same rules as at the end (CleanUpWiiFileSystemContents): a lobby's Brawl
// title file by file, its collect.vff left out; any other game's whole data folder, files the
// game removed removed from the store too. HostFileSystem::WatchSaveFolder calls this on the CPU
// thread once the session's folder has been still for a second with none of its files open. Only
// the files the game changed (or any the store lacks) are read; each is written whole, to a
// .writing file renamed over the store's.
static void WriteBackSessionSave(const std::string& session_folder,
                                 const std::set<std::string>& changed, bool restructured)
{
  if (s_store_root.empty() || s_store_title == 0)
    return;
  const std::string store_folder =
      s_store_root + Common::GetTitleDataPath(s_store_title).substr(1);
  const bool whole = !s_store_keeps_vff;

  // The session's files and folders, host names below the folder.
  std::vector<std::string> files;
  std::set<std::string> kept;
  const auto collect = [&](const auto& self, const File::FSTEntry& dir,
                           const std::string& prefix) -> void {
    for (const File::FSTEntry& e : dir.children)
    {
      const std::string rel = prefix + e.virtualName;
      if (e.isDirectory)
      {
        if (!whole)
          continue;
        kept.insert(rel);
        self(self, e, rel + '/');
      }
      else if (whole || e.virtualName != "collect.vff")
      {
        kept.insert(rel);
        files.push_back(rel);
      }
    }
  };
  collect(collect, File::ScanDirectoryTree(session_folder, whole), "");
  // No save (or a folder that could not be read): the store stays as it is, as at the end.
  if (files.empty())
    return;

  size_t written = 0;
  bool ok = true;
  for (const std::string& rel : kept)
  {
    const std::string to = store_folder + '/' + rel;
    if (std::ranges::find(files, rel) == files.end() && !File::IsDirectory(to))
      ok &= File::CreateFullPath(to + '/');
  }
  for (const std::string& rel : files)
  {
    const std::string from = session_folder + '/' + rel;
    const std::string to = store_folder + '/' + rel;
    if (!changed.contains(rel) && File::Exists(to) && !restructured)
      continue;
    std::string bytes;
    if (!File::ReadFileToString(from, bytes))
    {
      ok = false;
      continue;
    }
    std::string old_bytes;
    if (!changed.contains(rel) && File::ReadFileToString(to, old_bytes) && old_bytes == bytes)
      continue;
    File::CreateFullPath(to);
    const std::string temp = to + ".writing";
    if (File::WriteStringToFile(temp, bytes) && File::Rename(temp, to))
    {
      ++written;
    }
    else
    {
      File::Delete(temp, File::IfAbsentBehavior::NoConsoleWarning);
      ok = false;
    }
  }

  // Whatever the game removed from its folder (a whole folder's write-back only).
  size_t removed = 0;
  if (whole && restructured)
  {
    const auto remove = [&](const auto& self, const File::FSTEntry& dir,
                            const std::string& prefix) -> void {
      for (const File::FSTEntry& e : dir.children)
      {
        const std::string rel = prefix + e.virtualName;
        if (kept.contains(rel))
        {
          if (e.isDirectory)
            self(self, e, rel + '/');
          continue;
        }
        removed += 1;
        if (!(e.isDirectory ? File::DeleteDirRecursively(e.physicalName) :
                              File::Delete(e.physicalName)))
        {
          ok = false;
        }
      }
    };
    remove(remove, File::ScanDirectoryTree(store_folder, true), "");
  }
  if (written || removed || !ok)
  {
    INFO_LOG_FMT(CORE,
                 "Wii Save: {0:016x} written back to the build's save while the session runs "
                 "({1} file(s), {2} removed){3}",
                 s_store_title, written, removed, ok ? "" : " (incomplete)");
  }
}

static void InitializeDeterministicWiiSaves(FS::FileSystem* session_fs,
                                            const BootSessionData& boot_session_data)
{
  auto& movie = Core::System::GetInstance().GetMovie();
  const u64 title_id = SConfig::GetInstance().GetTitleID();
  const auto configured_fs = FS::MakeFileSystem(FS::Location::Configured);
  if (movie.IsRecordingInput())
  {
    if (NetPlay::IsNetPlayRunning() && !SConfig::GetInstance().bCopyWiiSaveNetplay)
    {
      movie.SetClearSave(true);
    }
    else
    {
      // TODO: Check for the actual save data
      const std::string path = Common::GetTitleDataPath(title_id) + "/banner.bin";
      movie.SetClearSave(!configured_fs->GetMetadata(IOS::PID_KERNEL, IOS::PID_KERNEL, path));
    }
  }

  if (Machine::IsArmed() && !NetPlay::IsNetPlayRunning() && !movie.IsMovieActive())
  {
    // A whole-machine session: the player's own save of this game (a joiner gets the host's
    // NAND with the machine; players who boot together must have the same save). A launcher .dol
    // boots as title 0 and then starts the disc Dolphin inserted (the default disc): its save.
    u64 save_title = title_id;
    if (save_title == 0)
    {
      if (const auto volume = DiscIO::CreateVolume(Config::Get(Config::MAIN_DEFAULT_ISO)))
      {
        if (const auto disc_title = volume->GetTitleID(volume->GetGamePartition()))
          save_title = *disc_title;
      }
    }
    s_machine_session_nand = true;
    s_store_title = save_title;
    // A lobby's start (docs/design/room-lobby.md): every player boots with no save of the game and
    // no Mii data (each player's own would make their machines differ), and the player's store
    // is left as it is.
    const bool blank = Machine::StartsBlank();
    // A lobby's host keeps what its game wrote in the room (name tags, rules), as a room's host did
    // before lobbies; other starters do not (the save was the host's).
    s_store_write_back = !Machine::JoinsRunningSession() && (!blank || Machine::KeepsStartSave());
    // Brawl's collect.vff (Stage Builder stages, replays, snapshots) never went with the start
    // save: the host's store keeps its own. Every other game's start save was the store's whole.
    s_store_keeps_vff = blank && (save_title >> 8) == 0x00010000'5253'42ULL;
    const std::string hash = Online::ModsRoom::BuildHash();
    s_store_root = hash.size() >= 16 ?
                       File::GetUserPath(D_USER_IDX) + "Saves" DIR_SEP + hash.substr(0, 16) + DIR_SEP :
                       std::string{};
    const std::string data = Common::GetTitleDataPath(save_title);
    bool from_store = false;
    if (save_title != 0 && !s_store_root.empty() && !blank)
    {
      FS::HostFileSystem store(s_store_root);
      const auto files = store.ReadDirectory(IOS::PID_KERNEL, IOS::PID_KERNEL, data);
      if (files && !files->empty())
      {
        // The build's save replaces whatever the session's NAND starts with (P+'s template save).
        session_fs->Delete(IOS::PID_KERNEL, IOS::PID_KERNEL, data);
        const bool ok = CopyNandTree(&store, session_fs, data);
        from_store = true;
        INFO_LOG_FMT(CORE, "Wii Save Init: machine session, {0:016x} from the build's save in {1}{2}",
                     save_title, s_store_root, ok ? "" : " (incomplete)");
      }
    }
    // A session outside a room (PPR_MACHINE_SESSION, tests) has no store and keeps the save its
    // NAND started with: with none, buttons pressed at Brawl's boot message about it could leave
    // the game stopped there for good.
    if (save_title != 0 && !from_store && (!s_store_root.empty() || blank))
    {
      // No save of this build yet: the game makes its own. The session's NAND was seeded with P+'s
      // template save (InitializeWiiRoot), and every Brawl mod uses Brawl's title, so a Brawl build
      // started from P+'s save, its name tags and controls ("NoTap") included, and kept it in its
      // store at the end (prod 2026-10-14: REX and vanilla Brawl). The folder stays, only its
      // files go.
      const auto files = session_fs->ReadDirectory(IOS::PID_KERNEL, IOS::PID_KERNEL, data);
      for (const std::string& name : files ? *files : std::vector<std::string>{})
        session_fs->Delete(IOS::PID_KERNEL, IOS::PID_KERNEL, data + '/' + name);
      const char* left_out = files && !files->empty() ? " (P+'s template save left out)" : "";
      // A lobby's start from the host's save (Machine::BlankStartSave, room-lobby.md; bug report
      // #461: with no save, Brawl's own rules turned items on in every room): the launcher's
      // folder of the room's save, the same files on every starter, with an empty collect.vff.
      // Only the host's goes back to its store (Machine::KeepsStartSave).
      const std::string start_save = blank ? Machine::BlankStartSave() : std::string{};
      if (!start_save.empty())
      {
        const auto copied = CopyHostFilesToNand(start_save, session_fs, data);
        if (copied)
        {
          INFO_LOG_FMT(CORE, "Wii Save Init: a lobby's start, {0:016x} from the game's save {1} ({2} files)",
                       save_title, start_save, *copied);
        }
        else
        {
          WARN_LOG_FMT(CORE, "Wii Save Init: a lobby's start, the game's save {} could not be read: none",
                       start_save);
          const auto partial = session_fs->ReadDirectory(IOS::PID_KERNEL, IOS::PID_KERNEL, data);
          for (const std::string& name : partial ? *partial : std::vector<std::string>{})
            session_fs->Delete(IOS::PID_KERNEL, IOS::PID_KERNEL, data + '/' + name);
        }
      }
      else if (blank)
        INFO_LOG_FMT(CORE, "Wii Save Init: a lobby's start, no save of {0:016x}{1}", save_title, left_out);
      else
        INFO_LOG_FMT(CORE, "Wii Save Init: machine session, no save of {0:016x} in {1} yet{2}",
                     save_title, s_store_root, left_out);
    }
    if (!blank && !CopyNandFile(configured_fs.get(), Common::GetMiiDatabasePath(), session_fs,
                                Common::GetMiiDatabasePath()))
    {
      WARN_LOG_FMT(CORE, "Failed to copy Mii database to the NAND");
    }
    if (s_store_write_back && save_title != 0 && !s_store_root.empty())
      FS::HostFileSystem::WatchSaveFolder(s_temp_wii_root, data, WriteBackSessionSave);
    else
      FS::HostFileSystem::WatchSaveFolder({}, {}, {});
    return;
  }

  if ((NetPlay::IsNetPlayRunning() && SConfig::GetInstance().bCopyWiiSaveNetplay) ||
      (movie.IsMovieActive() && !movie.IsStartingFromClearSave()))
  {
    auto* sync_fs = boot_session_data.GetWiiSyncFS();
    auto& sync_titles = boot_session_data.GetWiiSyncTitles();

    auto* source_fs = sync_fs ? sync_fs : configured_fs.get();
    INFO_LOG_FMT(CORE, "Wii Save Init: Copying from {} to session_fs.",
                 sync_fs ? "sync_fs" : "configured_fs");

    // Copy the current user's save to the Blank NAND
    if (movie.IsMovieActive() && !NetPlay::IsNetPlayRunning())
    {
      INFO_LOG_FMT(CORE, "Wii Save Init: Copying {0:016x}.", title_id);
      CopySave(source_fs, session_fs, title_id);
    }
    else
    {
      for (const u64 title : sync_titles)
      {
        INFO_LOG_FMT(CORE, "Wii Save Init: Copying {0:016x}.", title);
        CopySave(source_fs, session_fs, title);
      }
    }

    // Copy Mii data
    if (!CopyNandFile(source_fs, Common::GetMiiDatabasePath(), session_fs,
                      Common::GetMiiDatabasePath()))
    {
      WARN_LOG_FMT(CORE, "Failed to copy Mii database to the NAND");
    }

    const auto& netplay_redirect_folder = boot_session_data.GetWiiSyncRedirectFolder();
    if (!netplay_redirect_folder.empty())
    {
      File::CreateDirs(s_temp_redirect_root);
      File::Copy(netplay_redirect_folder, s_temp_redirect_root);
    }
  }
}

static void MoveToBackupIfExists(const std::string& path)
{
  if (File::Exists(path))
  {
    const std::string backup_path = path.substr(0, path.size() - 1) + ".backup";
    WARN_LOG_FMT(IOS_FS, "Temporary directory at {} exists, moving to backup...", path);

    // If backup exists, delete it as we don't want a mess
    if (File::Exists(backup_path))
    {
      WARN_LOG_FMT(IOS_FS, "Temporary backup directory at {} exists, deleting...", backup_path);
      File::DeleteDirRecursively(backup_path);
    }

    File::MoveWithOverwrite(path, backup_path);
  }
}

void InitializeWiiRoot(bool use_temporary)
{
  ASSERT(!s_wii_root_initialized);

  if (use_temporary)
  {
    s_temp_wii_root = File::GetUserPath(D_USER_IDX) + "WiiSession" DIR_SEP;
    s_temp_redirect_root = File::GetUserPath(D_USER_IDX) + "RedirectSession" DIR_SEP;
    WARN_LOG_FMT(IOS_FS, "Using temporary directory {} for minimal Wii FS", s_temp_wii_root);
    WARN_LOG_FMT(IOS_FS, "Using temporary directory {} for redirected saves", s_temp_redirect_root);

    // If directory exists, make a backup
    MoveToBackupIfExists(s_temp_wii_root);
    MoveToBackupIfExists(s_temp_redirect_root);

    // A whole-machine session's NAND from here on, decided now, while the session that made this
    // root temporary is still armed. A session can end before the game's saves are set up
    // (InitializeDeterministicWiiSaves): a room join refused ("Room not found."), the game closed
    // at once. The cleanup then took the root for a TAS movie's and copied every save in it (P+'s
    // template save) over the player's own NAND, which left P+'s Brawl save without its banner.bin
    // and Brawl saying at every boot that the Wii System Memory is full (bug report #212;
    // bug #175's log: "mods-join: Room not found." then "Wii FS Cleanup: Copying
    // 0001000052534245").
    auto& movie = Core::System::GetInstance().GetMovie();
    s_machine_session_nand =
        Machine::IsArmed() && !NetPlay::IsNetPlayRunning() && !movie.IsMovieActive();

    File::SetUserPath(D_SESSION_WIIROOT_IDX, s_temp_wii_root);
    // The Brawl save template: the launcher puts it in the User folder (on macOS, Sys is inside
    // the signed app bundle, and any file added there breaks its signature); Sys is the old place.
    std::string netplay_save = File::GetUserPath(D_USER_IDX) + NETPLAY_SAVE_DIR;
    if (!File::IsDirectory(netplay_save))
      netplay_save = File::GetSysDirectory() + NETPLAY_SAVE_DIR;
    File::Copy(netplay_save, s_temp_wii_root);
  }
  else
  {
    s_machine_session_nand = false;
    File::SetUserPath(D_SESSION_WIIROOT_IDX, File::GetUserPath(D_WIIROOT_IDX));
  }

  s_nand_redirects.clear();
  s_wii_root_initialized = true;
}

void ShutdownWiiRoot()
{
  if (Config::Get(Config::SYSCONF_SAVE_REPLAYS))
  {
    std::string s_brawl_temp_save = File::GetUserPath(D_USER_IDX) + "WiiSession" DIR_SEP + "title" DIR_SEP + "00010000" DIR_SEP + "52534245" DIR_SEP + "data" DIR_SEP;
    // In the User folder on every OS. Windows used "./ReplayData", i.e. whatever folder Dolphin
    // was started from (the launcher's, when the launcher starts it).
    std::string replay_data = File::GetUserPath(D_USER_IDX) + "ReplayData" DIR_SEP;
  
    if (File::Exists(s_brawl_temp_save + "collect.vff"))
    {
      if (!File::Exists(replay_data))
      {
        File::CreateDir(replay_data);
      }

      time_t rawtime;
      struct tm* timeinfo;
      char buffer[80];

      time(&rawtime);
      timeinfo = localtime(&rawtime);

      strftime(buffer, sizeof(buffer), "%Y-%m-%d %H_%M_%S", timeinfo);
      std::string date(buffer);

      std::string replay_file = s_brawl_temp_save + "collect.vff" + " " + date;
      std::string replay_file_backup = replay_data + DIR_SEP "collect.vff" + " " + date;

      //WARN_LOG_FMT(IOS_FS, "Attempting to backup replay data", s_brawl_temp_save.c_str()); // can't get this log line to work rn but the functionality works so it's fine
      File::Rename(s_brawl_temp_save + "collect.vff", replay_file);
      File::Copy(replay_file, replay_file_backup);

      if (File::Exists(replay_file_backup))
        WARN_LOG_FMT(IOS_FS, "Replay file was backed up");
      else
        ERROR_LOG_FMT(IOS_FS, "Could not backup replay save file");
    }
  }
  
  if (WiiRootIsTemporary())
  {
    File::DeleteDirRecursively(s_temp_wii_root);
    s_temp_wii_root.clear();
    File::DeleteDirRecursively(s_temp_redirect_root);
    s_temp_redirect_root.clear();
    s_temp_nand_redirects.clear();
  }

  s_nand_redirects.clear();
  s_wii_root_initialized = false;
}

bool WiiRootIsInitialized()
{
  return s_wii_root_initialized;
}

bool WiiRootIsTemporary()
{
  return !s_temp_wii_root.empty();
}

void BackupWiiSettings()
{
  // Back up files which Dolphin can modify at boot, so that we can preserve the original contents.
  // For SYSCONF, the backup is only needed in case Dolphin crashes or otherwise exists unexpectedly
  // during emulation, since the config system will restore the SYSCONF settings at emulation end.
  // For setting.txt, there is no other code that restores the original values for us.

  BackupFile(Common::GetTitleDataPath(Titles::SYSTEM_MENU) + "/" WII_SETTING);
  BackupFile("/shared2/sys/SYSCONF");
}

void RestoreWiiSettings(RestoreReason reason)
{
  RestoreFile(Common::GetTitleDataPath(Titles::SYSTEM_MENU) + "/" WII_SETTING);

  // We must not restore the SYSCONF backup when ending emulation cleanly, since the user may have
  // edited the SYSCONF file in the NAND using the emulated software (e.g. the Wii Menu settings).
  if (reason == RestoreReason::CrashRecovery)
    RestoreFile("/shared2/sys/SYSCONF");
  else
    DeleteBackupFile("SYSCONF");
}

/// Copy a directory from host_source_path (on the host FS) to nand_target_path on the NAND.
///
/// Both paths should not have trailing slashes. To specify the NAND root, use "".
static bool CopySysmenuFilesToFS(FS::FileSystem* fs, const std::string& host_source_path,
                                 const std::string& nand_target_path)
{
  const auto entries = File::ScanDirectoryTree(host_source_path, false);
  for (const File::FSTEntry& entry : entries.children)
  {
    const std::string host_path = host_source_path + '/' + entry.virtualName;
    const std::string nand_path = nand_target_path + '/' + entry.virtualName;
    constexpr FS::Modes public_modes{FS::Mode::ReadWrite, FS::Mode::ReadWrite, FS::Mode::ReadWrite};

    if (entry.isDirectory)
    {
      fs->CreateDirectory(IOS::SYSMENU_UID, IOS::SYSMENU_GID, nand_path, 0, public_modes);
      if (!CopySysmenuFilesToFS(fs, host_path, nand_path))
        return false;
    }
    else
    {
      // Do not overwrite any existing files.
      if (fs->GetMetadata(IOS::SYSMENU_UID, IOS::SYSMENU_UID, nand_path).has_value())
        continue;

      File::IOFile host_file{host_path, "rb"};
      std::vector<u8> file_data(host_file.GetSize());
      if (!host_file.ReadBytes(file_data.data(), file_data.size()))
        return false;

      const auto nand_file =
          fs->CreateAndOpenFile(IOS::SYSMENU_UID, IOS::SYSMENU_GID, nand_path, public_modes);
      if (!nand_file || !nand_file->Write(file_data.data(), file_data.size()))
        return false;
    }
  }
  return true;
}

void InitializeWiiFileSystemContents(
    std::optional<DiscIO::Riivolution::SavegameRedirect> save_redirect,
    const BootSessionData& boot_session_data)
{
  const auto fs = Core::System::GetInstance().GetIOS()->GetFS();

  // Some games (such as Mario Kart Wii) assume that NWC24 files will always be present
  // even upon the first launch as they are normally created by the system menu.
  // Because we do not require the system menu to be run, WiiConnect24 files must be copied
  // to the NAND manually.
  if (!CopySysmenuFilesToFS(fs.get(), File::GetSysDirectory() + WII_USER_DIR, ""))
    WARN_LOG_FMT(CORE, "Failed to copy initial System Menu files to the NAND");

  const bool is_temp_nand = WiiRootIsTemporary();
  if (is_temp_nand)
  {
    // Generate a SYSCONF with default settings for the temporary Wii NAND.
    SysConf sysconf{fs};
    sysconf.Save();

    InitializeDeterministicWiiSaves(fs.get(), boot_session_data);
  }

  if (save_redirect)
  {
    const u64 title_id = SConfig::GetInstance().GetTitleID();
    std::string source_path = Common::GetTitleDataPath(title_id);

    if (is_temp_nand)
    {
      // remember the actual path for copying back on shutdown and redirect to a temp folder instead
      s_temp_nand_redirects.emplace_back(
          TempRedirectPath{save_redirect->m_target_path, s_temp_redirect_root});
      save_redirect->m_target_path = s_temp_redirect_root;
    }

    if (!File::IsDirectory(save_redirect->m_target_path))
    {
      File::CreateDirs(save_redirect->m_target_path);
      if (save_redirect->m_clone)
      {
        File::Copy(Common::GetTitleDataPath(title_id, Common::FromWhichRoot::Session),
                   save_redirect->m_target_path);
      }
    }
    s_nand_redirects.emplace_back(IOS::HLE::FS::NandRedirect{
        std::move(source_path), std::move(save_redirect->m_target_path)});
    fs->SetNandRedirects(s_nand_redirects);
  }
}

void CleanUpWiiFileSystemContents(const BootSessionData& boot_session_data)
{
  // The session is over: its save goes back whole below, if at all.
  FS::HostFileSystem::WatchSaveFolder({}, {}, {});
  // In TAS mode, copy back always.
  // In Netplay, only copy back when we're the host and writing back is enabled.
  const bool wii_root_is_temporary = WiiRootIsTemporary();
  const auto* netplay_settings = boot_session_data.GetNetplaySettings();
  const bool is_netplay_write = netplay_settings && netplay_settings->savedata_write;
  const bool is_netplay_host = netplay_settings && netplay_settings->is_hosting;
  // A whole-machine session's NAND is thrown away (docs/design/brawl-mods.md §6.5): it is not
  // Dolphin's netplay, so nothing above stopped it, and every save in the session's NAND was
  // copied over the player's (losing files: a P+ Brawl save without its banner, "Create a save
  // file?"; staging 2026-10-14).
  if (std::exchange(s_machine_session_nand, false))
  {
    if (s_store_write_back && s_store_title != 0 && !s_store_root.empty())
    {
      IOS::HLE::EmulationKernel* ios = Core::System::GetInstance().GetIOS();
      const std::string data = Common::GetTitleDataPath(s_store_title);
      const auto files = ios->GetFS()->ReadDirectory(IOS::PID_KERNEL, IOS::PID_KERNEL, data);
      if (files && !files->empty() && s_store_keeps_vff)
      {
        // File by file, the store's collect.vff left as it was (one the store lacks goes in).
        File::CreateFullPath(s_store_root);
        FS::HostFileSystem store(s_store_root);
        const FS::Modes rw{FS::Mode::ReadWrite, FS::Mode::ReadWrite, FS::Mode::ReadWrite};
        store.CreateFullPath(IOS::PID_KERNEL, IOS::PID_KERNEL, data + '/', 0, rw);
        bool ok = true;
        for (const std::string& name : *files)
        {
          const std::string file = data + '/' + name;
          const auto meta = ios->GetFS()->GetMetadata(IOS::PID_KERNEL, IOS::PID_KERNEL, file);
          if (!meta || !meta->is_file)
            continue;
          if (name == "collect.vff" && store.GetMetadata(IOS::PID_KERNEL, IOS::PID_KERNEL, file))
            continue;
          store.Delete(IOS::PID_KERNEL, IOS::PID_KERNEL, file);
          ok &= CopyNandFile(ios->GetFS().get(), file, &store, file);
        }
        INFO_LOG_FMT(CORE, "Wii FS Cleanup: {0:016x} kept in the build's save {1}, its collect.vff as it was{2}",
                     s_store_title, s_store_root, ok ? "" : " (incomplete)");
      }
      else if (files && !files->empty())
      {
        File::CreateFullPath(s_store_root);
        FS::HostFileSystem store(s_store_root);
        store.Delete(IOS::PID_KERNEL, IOS::PID_KERNEL, data);
        const bool ok = CopyNandTree(ios->GetFS().get(), &store, data);
        INFO_LOG_FMT(CORE, "Wii FS Cleanup: {0:016x} kept in the build's save {1}{2}", s_store_title,
                     s_store_root, ok ? "" : " (incomplete)");
      }
    }
    INFO_LOG_FMT(CORE, "Wii FS Cleanup: a machine session's NAND, thrown away");
    s_store_root.clear();
    s_store_title = 0;
    return;
  }
  const bool cleanup_required =
      wii_root_is_temporary && (!netplay_settings || (is_netplay_write && is_netplay_host));

  INFO_LOG_FMT(CORE,
               "Wii FS Cleanup: cleanup_required = {} (wii_root_is_temporary = {}, "
               "is netplay = {}, is_netplay_write = {}, is_netplay_host = {})",
               cleanup_required, wii_root_is_temporary, !!netplay_settings, is_netplay_write,
               is_netplay_host);

  if (!cleanup_required)
    return;

  INFO_LOG_FMT(CORE, "Wii FS Cleanup: Copying from temporary FS to configured_fs.");

  // copy back the temp nand redirected files to where they should normally be redirected to
  for (const auto& redirect : s_temp_nand_redirects)
  {
    File::CreateFullPath(redirect.real_path);
    File::MoveWithOverwrite(redirect.temp_path, redirect.real_path);
  }

  IOS::HLE::EmulationKernel* ios = Core::System::GetInstance().GetIOS();

  // clear the redirects in the session FS, otherwise the back-copy might grab redirected files
  s_nand_redirects.clear();
  ios->GetFS()->SetNandRedirects({});

  const auto configured_fs = FS::MakeFileSystem(FS::Location::Configured);

  // Copy back Mii data
  if (!CopyNandFile(ios->GetFS().get(), Common::GetMiiDatabasePath(), configured_fs.get(),
                    Common::GetMiiDatabasePath()))
  {
    WARN_LOG_FMT(CORE, "Failed to copy Mii database to the NAND");
  }

  // If we started by copying only certain saves, we also only want to copy back those exact saves.
  // This prevents a situation where you change game and create a new save that was not loaded from
  // the real NAND during netplay, and that then overwrites your existing local save during this
  // cleanup process.
  const bool copy_all = !netplay_settings || netplay_settings->savedata_sync_all_wii;
  for (const u64 title_id :
       (copy_all ? ios->GetESCore().GetInstalledTitles() : boot_session_data.GetWiiSyncTitles()))
  {
    INFO_LOG_FMT(CORE, "Wii FS Cleanup: Copying {0:016x}.", title_id);

    const auto session_save = WiiSave::MakeNandStorage(ios->GetFS().get(), title_id);

    // FS won't write the save if the directory doesn't exist
    const std::string title_path = Common::GetTitleDataPath(title_id);
    configured_fs->CreateFullPath(IOS::PID_KERNEL, IOS::PID_KERNEL, title_path + '/', 0,
                                  {FS::Mode::ReadWrite, FS::Mode::ReadWrite, FS::Mode::ReadWrite});

    const auto user_save = WiiSave::MakeNandStorage(configured_fs.get(), title_id);

    const std::string backup_path =
        fmt::format("{}/{:016x}.bin", File::GetUserPath(D_BACKUP_IDX), title_id);
    const auto backup_save = WiiSave::MakeDataBinStorage(&ios->GetIOSC(), backup_path, "w+b");

    // Backup the existing save just in case it's still needed.
    WiiSave::Copy(user_save.get(), backup_save.get());
    WiiSave::Copy(session_save.get(), user_save.get());
  }
}
}  // namespace Core
