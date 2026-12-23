// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Core/IOS/SDIO/SDCardStorage.h"

#include <algorithm>
#include <array>
#include <cstring>
#include <mutex>
#include <optional>
#include <utility>
#include <vector>

#include <sys/stat.h>

#include <fmt/format.h>
#include <picojson.h>

#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"
#include "Common/StringUtil.h"
#include "Common/WorkQueueThread.h"
#include "Core/Config/MainSettings.h"

namespace IOS::HLE
{
// Reads the card image ahead of the game, on a thread of its own, so that what the game reads next
// is already in the host's file cache when it asks. The game's reads run on the CPU thread (IOS),
// and one the cache doesn't hold waits there for the disk: 8 ms for one 16 KiB read was measured,
// half a frame. P+ streams the stage's music from the card all match long, 16 KiB at a time. Only
// the host's cache changes: what the game reads is the same.
class SDCardReadAhead
{
public:
  explicit SDCardReadAhead(std::string path) : m_path(std::move(path)) {}
  // Leaves what is still queued: waits for the piece being read at most.
  ~SDCardReadAhead() { m_worker.Stop(); }

  // The game read [offset, offset + size) (the CPU thread). Never waits for the disk.
  void OnRead(u64 offset, u64 size);

private:
  // A read continues a run when it starts within this distance of where the run's last read
  // ended (P+'s music reads follow each other exactly).
  static constexpr u64 GAP = 64 * 1024;
  // How far ahead of a run to read: about 25 s of P+'s music.
  static constexpr u64 WINDOW = 1024 * 1024;
  // What the thread reads at once. Each piece is read ahead once.
  static constexpr u64 PIECE = 64 * 1024;

  // A run of reads, each starting about where the one before it ended (a streamed file).
  struct Run
  {
    u64 next = 0;      // where the run's next read is expected
    u64 ahead_to = 0;  // read ahead up to here
    u64 last_used = 0;
  };

  void ReadPiece(u64 piece);

  std::string m_path;
  std::array<Run, 8> m_runs{};
  u64 m_reads = 0;
  std::vector<bool> m_queued;  // by piece

  // The thread's. Its own handle: reading through it fills the same host cache as the game's
  // reads, without moving the game's file position.
  File::IOFile m_file;
  std::array<u8, PIECE> m_buffer;
  Common::WorkQueueThreadSP<u64> m_worker;
};

void SDCardReadAhead::OnRead(u64 offset, u64 size)
{
  const u64 end = offset + size;
  ++m_reads;

  auto run = std::ranges::find_if(m_runs, [&](const Run& r) {
    return r.last_used != 0 && offset + GAP >= r.next && offset <= r.next + GAP;
  });
  if (run == m_runs.end())
  {
    // A read on its own (the file system's, or a file's first): it may start a run, in place of
    // the run read least recently.
    *std::ranges::min_element(m_runs, {}, &Run::last_used) = {end, end, m_reads};
    return;
  }

  run->next = end;
  run->last_used = m_reads;
  // Read ahead again once the game is halfway into what was read ahead last time.
  if (run->ahead_to >= end + WINDOW / 2)
    return;
  const u64 begin = std::max(run->ahead_to, end);
  run->ahead_to = end + WINDOW;
  for (u64 piece = begin / PIECE; piece * PIECE < run->ahead_to; ++piece)
  {
    if (piece >= m_queued.size())
      m_queued.resize(piece + 1);
    if (m_queued[piece])
      continue;
    m_queued[piece] = true;
    if (!m_worker.IsRunning())
      m_worker.Reset("SD read-ahead", [this](u64 p) { ReadPiece(p); });
    m_worker.Push(piece);
  }
}

void SDCardReadAhead::ReadPiece(u64 piece)
{
  if (!m_file.IsOpen())
    m_file.Open(m_path, "rb", File::SharedAccess::ReadWrite);
  // A piece at the image's end reads short, and what it holds is in the cache all the same.
  if (!m_file.Seek(static_cast<s64>(piece * PIECE), File::SeekOrigin::Begin) ||
      !m_file.ReadBytes(m_buffer.data(), m_buffer.size()))
  {
    m_file.ClearError();
  }
}

SDCardFileStorage::SDCardFileStorage(const std::string& path, bool read_only)
{
  // Shared: the launcher's playback Dolphin (replays, spectating) boots the same card as a Play
  // Dolphin that may be running, and the launcher reads it back before each launch. On Windows the
  // default (_tfopen_s) let no other process open the file while a game ran, so spectating while
  // in a game or a queue started nothing (bug report #17, 2026-10-15). Writes stay gated by
  // [Core] WiiSDCardAllowWrites, which the playback Dolphin turns off.
  m_file.Open(path, read_only ? "rb" : "r+b", File::SharedAccess::ReadWrite);
  if (m_file.IsOpen())
    m_read_ahead = std::make_unique<SDCardReadAhead>(path);
}

SDCardFileStorage::~SDCardFileStorage() = default;

bool SDCardFileStorage::IsOpen() const
{
  return m_file.IsOpen();
}

u64 SDCardFileStorage::GetSize() const
{
  return m_file.GetSize();
}

bool SDCardFileStorage::Read(u64 offset, u8* dst, u64 size)
{
  if (m_read_ahead)
    m_read_ahead->OnRead(offset, size);
  return m_file.Seek(static_cast<s64>(offset), File::SeekOrigin::Begin) &&
         m_file.ReadBytes(dst, size);
}

bool SDCardFileStorage::Write(u64 offset, const u8* src, u64 size)
{
  return m_file.Seek(static_cast<s64>(offset), File::SeekOrigin::Begin) &&
         m_file.WriteBytes(src, size);
}

SDCardOverlayStorage::SDCardOverlayStorage(const std::string& card_path)
    : m_base(card_path, true)
{
}

std::shared_ptr<SDCardOverlayStorage> SDCardOverlayStorage::Open(const std::string& card_path,
                                                                 const std::string& overlay_path,
                                                                 std::string* error)
{
  // An overlay holds a few costume and portrait files: far less than this.
  constexpr u64 MAX_OVERLAY_BYTES = 256ull << 20;
  constexpr u32 MAX_RANGES = 1u << 20;
  const auto fail = [&](std::string why) {
    if (error)
      *error = std::move(why);
    return std::shared_ptr<SDCardOverlayStorage>();
  };
  std::shared_ptr<SDCardOverlayStorage> s(new SDCardOverlayStorage(card_path));
  if (!s->m_base.IsOpen())
    return fail("the SD card image does not open");
  s->m_size = s->m_base.GetSize();
  ::File::IOFile f(overlay_path, "rb");
  if (!f.IsOpen())
    return fail("the overlay file does not open");
  const u64 size = f.GetSize();
  if (size < 16 || size > MAX_OVERLAY_BYTES)
    return fail("the overlay file is not one");
  std::vector<u8> data(size);
  if (!f.ReadBytes(data.data(), data.size()))
    return fail("the overlay file does not read");
  s->m_hash = 0xcbf29ce484222325ULL;
  for (const u8 byte : data)
    s->m_hash = (s->m_hash ^ byte) * 0x100000001b3ULL;
  const auto u32_at = [&](u64 at) {
    return static_cast<u32>(data[at]) | static_cast<u32>(data[at + 1]) << 8 |
           static_cast<u32>(data[at + 2]) << 16 | static_cast<u32>(data[at + 3]) << 24;
  };
  const bool v3 = std::memcmp(data.data(), "BOSDOVL3", 8) == 0;
  const bool v2 = v3 || std::memcmp(data.data(), "BOSDOVL2", 8) == 0;
  if (!v2 && std::memcmp(data.data(), "BOSDOVL1", 8) != 0)
    return fail("the overlay file is not one");
  const u32 count = u32_at(8);
  const u32 file_count = u32_at(12);
  constexpr u32 MAX_FILES = 4096;
  if (count > MAX_RANGES || (v2 ? file_count > MAX_FILES : file_count != 0))
    return fail("the overlay file is damaged");
  u64 at = 16;
  if (v3)
  {
    // (The largest FAT32 volume of 512-byte sectors.)
    constexpr u64 MAX_CARD_BYTES = 0xFFFFFFFFull * SECTOR;
    if (size < 24)
      return fail("the overlay file is cut short");
    const u64 larger = static_cast<u64>(u32_at(16)) | static_cast<u64>(u32_at(20)) << 32;
    if (larger < s->m_size || larger > MAX_CARD_BYTES || larger % SECTOR != 0)
      return fail("the overlay file is damaged");
    s->m_size = larger;
    at = 24;
  }
  const u64 card_size = s->m_size;
  for (u32 i = 0; i < file_count; ++i)
  {
    if (size - at < 2)
      return fail("the overlay file is cut short");
    const u32 length = static_cast<u32>(data[at]) | static_cast<u32>(data[at + 1]) << 8;
    at += 2;
    if (length == 0 || size - at < length)
      return fail("the overlay file is damaged");
    s->m_files.emplace_back(reinterpret_cast<const char*>(data.data() + at), length);
    at += length;
  }
  u64 end_of_last = 0;
  for (u32 i = 0; i < count; ++i)
  {
    if (size - at < 16)
      return fail("the overlay file is cut short");
    const u64 offset = static_cast<u64>(u32_at(at)) | static_cast<u64>(u32_at(at + 4)) << 32;
    const u32 length = u32_at(at + 8);
    const u32 file = u32_at(at + 12);
    if (length == 0 || offset < end_of_last || offset > card_size || card_size - offset < length ||
        (v2 ? file != LITERAL && !(v3 && file == ZEROS) && file >= s->m_files.size() : file != 0))
    {
      return fail("the overlay file is damaged");
    }
    at += 16;
    Range r;
    r.length = length;
    if (file == LITERAL || !v2)
    {
      if (size - at < length)
        return fail("the overlay file is cut short");
      r.bytes.assign(data.begin() + at, data.begin() + at + length);
      at += length;
    }
    else if (file == ZEROS)
    {
      r.file = ZEROS;
    }
    else
    {
      if (size - at < 8)
        return fail("the overlay file is cut short");
      r.file = file;
      r.file_offset = static_cast<u64>(u32_at(at)) | static_cast<u64>(u32_at(at + 4)) << 32;
      at += 8;
      if (r.file_offset > (1ull << 40))
        return fail("the overlay file is damaged");
    }
    s->m_ranges.emplace(offset, std::move(r));
    end_of_last = offset + length;
  }
  if (at != size)
    return fail("the overlay file is damaged");
  return s;
}

bool SDCardOverlayStorage::IsOpen() const
{
  return m_base.IsOpen();
}

u64 SDCardOverlayStorage::GetSize() const
{
  return m_size;
}

bool SDCardOverlayStorage::Read(u64 offset, u8* dst, u64 size)
{
  if (offset > m_size || m_size - offset < size)
    return false;
  const u64 end = offset + size;
  // (Past the image's end a card made larger is zeros.)
  const u64 image = m_base.GetSize();
  const u64 there = offset < image ? std::min(size, image - offset) : 0;
  if (there != 0 && !m_base.Read(offset, dst, there))
    return false;
  std::memset(dst + there, 0, size - there);
  // The ranges that start before `end`, from the last one starting at or before `offset`.
  auto it = m_ranges.upper_bound(offset);
  if (it != m_ranges.begin())
    --it;
  // A file's ranges are read with one open of it per call (the game reads a costume in a few
  // large pieces); the file is not kept open, so the launcher can replace or remove it.
  ::File::IOFile file;
  u32 open_file = LITERAL;
  for (; it != m_ranges.end() && it->first < end; ++it)
  {
    const Range& r = it->second;
    const u64 r_begin = it->first;
    const u64 r_end = r_begin + r.length;
    const u64 from = std::max(offset, r_begin);
    const u64 to = std::min(end, r_end);
    if (from >= to)
      continue;
    u8* out = dst + (from - offset);
    if (r.file == LITERAL)
    {
      std::memcpy(out, r.bytes.data() + (from - r_begin), to - from);
      continue;
    }
    std::memset(out, 0, to - from);
    if (r.file == ZEROS)
      continue;
    if (open_file != r.file)
    {
      file.Open(m_files[r.file], "rb");
      open_file = r.file;
    }
    if (!file.IsOpen())
      continue;
    const u64 at = r.file_offset + (from - r_begin);
    const u64 file_size = file.GetSize();
    if (at >= file_size)
      continue;
    const u64 n = std::min(to - from, file_size - at);
    if (!file.Seek(static_cast<s64>(at), ::File::SeekOrigin::Begin) || !file.ReadBytes(out, n))
      std::memset(out, 0, to - from);
  }
  if (!m_written.empty())
  {
    for (u64 sector = offset / SECTOR; sector * SECTOR < end; ++sector)
    {
      const auto w = m_written.find(sector);
      if (w == m_written.end())
        continue;
      const u64 from = std::max(offset, sector * SECTOR);
      const u64 to = std::min(end, (sector + 1) * SECTOR);
      std::memcpy(dst + (from - offset), w->second.data() + (from - sector * SECTOR), to - from);
    }
  }
  return true;
}

constexpr char JOURNAL_MAGIC[8] = {'B', 'O', 'S', 'D', 'W', 'R', 'T', '1'};
constexpr size_t JOURNAL_HEAD = sizeof(u64) + sizeof(u32);

bool SDCardOverlayStorage::KeepWritesIn(const std::string& path)
{
  u64 kept = 0;  // the file's bytes up to the last whole write
  if (::File::IOFile old(path, "rb"); old.IsOpen())
  {
    char magic[8];
    if (old.ReadArray(magic, sizeof(magic)) && std::memcmp(magic, JOURNAL_MAGIC, 8) == 0)
    {
      kept = sizeof(magic);
      const u64 end = old.GetSize();
      std::vector<u8> bytes;
      while (end - kept > JOURNAL_HEAD)
      {
        u64 offset;
        u32 length;
        if (!old.ReadArray(&offset, 1) || !old.ReadArray(&length, 1) ||
            end - kept - JOURNAL_HEAD < length)
        {
          break;
        }
        bytes.resize(length);
        if (!old.ReadBytes(bytes.data(), length) || !Lay(offset, bytes.data(), length))
          break;
        kept += JOURNAL_HEAD + length;
      }
    }
  }
  if (kept == 0)
  {
    return m_journal.Open(path, "wb") &&
           m_journal.WriteBytes(JOURNAL_MAGIC, sizeof(JOURNAL_MAGIC)) && m_journal.Flush();
  }
  return m_journal.Open(path, "r+b") && m_journal.Resize(kept) &&
         m_journal.Seek(static_cast<s64>(kept), ::File::SeekOrigin::Begin);
}

bool SDCardOverlayStorage::Write(u64 offset, const u8* src, u64 size)
{
  if (!Lay(offset, src, size))
    return false;
  if (m_journal.IsOpen() && size != 0)
  {
    const u32 length = static_cast<u32>(size);
    if (!m_journal.WriteArray(&offset, 1) || !m_journal.WriteArray(&length, 1) ||
        !m_journal.WriteBytes(src, size) || !m_journal.Flush())
    {
      ERROR_LOG_FMT(CORE, "SD card: the game's writes are no longer kept (the disk is full?)");
      m_journal.Close();
    }
  }
  return true;
}

bool SDCardOverlayStorage::Lay(u64 offset, const u8* src, u64 size)
{
  if (offset > GetSize() || GetSize() - offset < size)
    return false;
  const u64 end = offset + size;
  for (u64 sector = offset / SECTOR; sector * SECTOR < end; ++sector)
  {
    auto w = m_written.find(sector);
    if (w == m_written.end())
    {
      std::array<u8, SECTOR> fresh;
      if (!Read(sector * SECTOR, fresh.data(), SECTOR))
        return false;
      w = m_written.emplace(sector, fresh).first;
    }
    const u64 from = std::max(offset, sector * SECTOR);
    const u64 to = std::min(end, (sector + 1) * SECTOR);
    std::memcpy(w->second.data() + (from - sector * SECTOR), src + (from - offset), to - from);
  }
  return true;
}

namespace
{
struct ListedCard
{
  std::string card, overlay, writes, textures;
  u64 size = 0;
  s64 time = 0;
};

std::mutex s_listed_mutex;
// By card path (CardKey).
std::map<std::string, std::shared_ptr<SDCardOverlayStorage>> s_listed_open;

std::string CardKey(std::string path)
{
#ifdef _WIN32
  std::ranges::replace(path, '\\', '/');
  Common::ToLower(&path);
#endif
  return path;
}

std::optional<ListedCard> FindListed(const std::string& card_path)
{
  const std::string list = Config::Get(Config::MAIN_WII_SD_CARD_LIST);
  if (list.empty())
    return std::nullopt;
  std::string text;
  picojson::value root;
  if (!::File::ReadFileToString(list, text) || !picojson::parse(root, text).empty() ||
      !root.is<picojson::object>() || !root.get("cards").is<picojson::array>())
  {
    return std::nullopt;
  }
  const std::string key = CardKey(card_path);
  for (const picojson::value& v : root.get("cards").get<picojson::array>())
  {
    const auto str = [&v](const char* name) {
      return v.is<picojson::object>() && v.get(name).is<std::string>() ?
                 v.get(name).get<std::string>() :
                 std::string();
    };
    const auto num = [&v](const char* name) {
      return v.get(name).is<double>() ? v.get(name).get<double>() : 0.0;
    };
    if (CardKey(str("card")) != key)
      continue;
    return ListedCard{str("card"),
                      str("overlay"),
                      str("writes"),
                      str("textures"),
                      static_cast<u64>(num("size")),
                      static_cast<s64>(num("time"))};
  }
  return std::nullopt;
}

bool SameCard(const ListedCard& listed, const std::string& card_path)
{
#ifdef _WIN32
  struct _stat64 st;
  const bool ok = _wstat64(UTF8ToWString(card_path).c_str(), &st) == 0;
#else
  struct stat st;
  const bool ok = stat(card_path.c_str(), &st) == 0;
#endif
  return ok && static_cast<u64>(st.st_size) == listed.size &&
         static_cast<s64>(st.st_mtime) == listed.time;
}

// (under s_listed_mutex)
std::shared_ptr<SDCardOverlayStorage> OpenListed(const std::string& card_path)
{
  const std::string key = CardKey(card_path);
  if (const auto it = s_listed_open.find(key); it != s_listed_open.end())
  {
    if (it->second.use_count() > 1)
      return it->second;
    // Not in the slot: the launcher may have listed the card anew (its writes are in the file).
    s_listed_open.erase(it);
  }
  const auto listed = FindListed(card_path);
  if (!listed || listed->overlay.empty())
    return nullptr;
  std::shared_ptr<SDCardOverlayStorage> storage;
  std::string error;
  if (!SameCard(*listed, card_path))
    error = "the card has changed since";
  else
    storage = SDCardOverlayStorage::Open(card_path, listed->overlay, &error);
  if (storage)
  {
    if (!listed->writes.empty() && !storage->KeepWritesIn(listed->writes))
      ERROR_LOG_FMT(CORE, "SD card: the game's writes can't be kept in {}", listed->writes);
    NOTICE_LOG_FMT(CORE, "SD card: {} with {} ranges from {}", card_path, storage->RangeCount(),
                   listed->overlay);
  }
  else
  {
    ERROR_LOG_FMT(CORE, "SD card: overlay {} not used for {}: {}", listed->overlay, card_path,
                  error);
    return nullptr;
  }
  s_listed_open.emplace(key, storage);
  return storage;
}
}  // namespace

std::shared_ptr<SDCardStorage> OpenListedSDCard(const std::string& card_path)
{
  std::lock_guard lock(s_listed_mutex);
  return OpenListed(card_path);
}

void CloseListedSDCards()
{
  std::lock_guard lock(s_listed_mutex);
  s_listed_open.clear();
}

std::string ListedSDCardStamp(const std::string& card_path)
{
  std::lock_guard lock(s_listed_mutex);
  // (Opened here, the storage is the one the switch to the card then plays.)
  const auto storage = OpenListed(card_path);
  return storage ? fmt::format("overlay {:016x}", storage->Hash()) : std::string();
}

std::string ListedSDCardTextures(const std::string& card_path)
{
  const auto listed = FindListed(card_path);
  if (!listed || listed->textures.find_first_of("/\\:") != std::string::npos ||
      listed->textures.starts_with('.'))
  {
    return {};
  }
  return listed->textures;
}

static std::mutex s_session_storage_mutex;
static std::shared_ptr<SDCardStorage> s_session_storage;

void SetSDCardSessionStorage(std::shared_ptr<SDCardStorage> storage)
{
  std::lock_guard lock(s_session_storage_mutex);
  s_session_storage = std::move(storage);
}

std::shared_ptr<SDCardStorage> GetSDCardSessionStorage()
{
  std::lock_guard lock(s_session_storage_mutex);
  return s_session_storage;
}
}  // namespace IOS::HLE
