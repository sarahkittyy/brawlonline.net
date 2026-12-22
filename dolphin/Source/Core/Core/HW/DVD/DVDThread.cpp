// Copyright 2015 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Core/HW/DVD/DVDThread.h"

#include <chrono>
#include <condition_variable>
#include <cstdlib>
#include <cstring>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <random>
#include <string>
#include <utility>
#include <vector>
#include <thread>

#ifdef _WIN32
#include <Windows.h>
#else
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>
#endif

#include "Common/ChunkFile.h"
#include "Common/CommonTypes.h"
#include "Common/Logging/Log.h"
#include "Common/MsgHandler.h"
#include "Common/SPSCQueue.h"
#include "Common/StringUtil.h"
#include "Common/Thread.h"
#include "Common/Timer.h"

#include "Core/ConfigManager.h"
#include "Core/Core.h"
#include "Core/CoreTiming.h"
#include "Core/HW/DVD/DVDInterface.h"
#include "Core/HW/DVD/FileMonitor.h"
#include "Core/HW/Memmap.h"
#include "Core/HW/SystemTimers.h"
#include "Core/IOS/ES/Formats.h"
#include "Core/NetPlayClient.h"
#include "Core/Rollback/MachineSession.h"
#include "Core/System.h"

#include "DiscIO/Enums.h"
#include "DiscIO/Volume.h"

namespace DVD
{
namespace
{
// A disc read this slow holds the game up for as long (online play waits for each read at once):
// most likely a hard drive that had spun down, or a busy or failing one. Logged so a player's log
// shows it (bug report #97: the opponent's loads took 10 s longer at the first disc read after
// each long game, and never at a short one).
constexpr u64 SLOW_READ_US = 1'000'000;

void LogSlowRead(u64 dvd_offset, u32 length, u64 started_us)
{
  const u64 took_us = Common::Timer::NowUs() - started_us;
  if (took_us < SLOW_READ_US)
    return;
  WARN_LOG_FMT(CORE,
               "DVD: reading {} bytes at {:#x} of the disc image took {} ms (the drive it is on "
               "may have been asleep)",
               length, dvd_offset, took_us / 1000);
}

// Keeping the disc image's drive awake (bug report #947: a player whose disc image is on a hard
// drive had reads of it take 14-21 s, twice in the middle of an online match, where the game
// waits for the read and the opponent's side gives up after 10 s; once at a load, and at Stops
// that then took that long). Brawl rereads the same files at every load, so Windows serves them
// from its file cache and the drive itself can go a long time without a read, spin down, and
// make the next read the cache doesn't have (a stage's or a fighter's file, mid-match) wait for
// it to spin up again. So while a disc is in, a thread of its own reads one block of the image
// every few seconds, past the OS's file cache so the read reaches the drive, at a different
// place each time so the drive's own cache doesn't answer it either. The read never holds up
// the game: if the drive is asleep anyway, only this thread waits.
constexpr auto KEEP_AWAKE_INTERVAL = std::chrono::seconds(10);
// A multiple of every drive's sector size, as uncached reads need.
constexpr u32 KEEP_AWAKE_BLOCK = 4096;

// The disc image file opened for reads that bypass the OS's file cache.
class UncachedFile
{
public:
  UncachedFile() = default;
  UncachedFile(const UncachedFile&) = delete;
  UncachedFile& operator=(const UncachedFile&) = delete;

  ~UncachedFile()
  {
#ifdef _WIN32
    if (m_handle != INVALID_HANDLE_VALUE)
      CloseHandle(m_handle);
    if (m_buffer)
      VirtualFree(m_buffer, 0, MEM_RELEASE);
#else
    if (m_fd >= 0)
      close(m_fd);
    std::free(m_buffer);
#endif
  }

  // False if the path isn't a file that can be read this way (a folder of an extracted game, a
  // platform without uncached reads, or a file smaller than one block).
  bool Open(const std::string& path)
  {
#ifdef _WIN32
    m_handle = CreateFileW(UTF8ToWString(path).c_str(), GENERIC_READ,
                           FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
                           OPEN_EXISTING, FILE_FLAG_NO_BUFFERING, nullptr);
    if (m_handle == INVALID_HANDLE_VALUE)
      return false;
    LARGE_INTEGER size{};
    if (!GetFileSizeEx(m_handle, &size))
      return false;
    m_size = static_cast<u64>(size.QuadPart);
    // Page-aligned, which is aligned to any sector size.
    m_buffer = VirtualAlloc(nullptr, KEEP_AWAKE_BLOCK, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    return m_buffer != nullptr && m_size >= KEEP_AWAKE_BLOCK;
#elif defined(__linux__) || defined(__APPLE__)
#ifdef __linux__
    m_fd = open(path.c_str(), O_RDONLY | O_DIRECT | O_CLOEXEC);
#else
    m_fd = open(path.c_str(), O_RDONLY | O_CLOEXEC);
    if (m_fd >= 0 && fcntl(m_fd, F_NOCACHE, 1) == -1)
      return false;
#endif
    if (m_fd < 0)
      return false;
    struct stat st{};
    if (fstat(m_fd, &st) != 0 || !S_ISREG(st.st_mode))
      return false;
    m_size = static_cast<u64>(st.st_size);
    if (posix_memalign(&m_buffer, KEEP_AWAKE_BLOCK, KEEP_AWAKE_BLOCK) != 0)
    {
      m_buffer = nullptr;
      return false;
    }
    return m_size >= KEEP_AWAKE_BLOCK;
#else
    (void)path;
    return false;
#endif
  }

  // Reads the block at `block` (counted in KEEP_AWAKE_BLOCKs).
  bool ReadBlock(u64 block)
  {
    const u64 offset = block * KEEP_AWAKE_BLOCK;
#ifdef _WIN32
    OVERLAPPED at{};
    at.Offset = static_cast<DWORD>(offset);
    at.OffsetHigh = static_cast<DWORD>(offset >> 32);
    DWORD bytes = 0;
    return ReadFile(m_handle, m_buffer, KEEP_AWAKE_BLOCK, &bytes, &at) && bytes > 0;
#else
    return pread(m_fd, m_buffer, KEEP_AWAKE_BLOCK, static_cast<off_t>(offset)) > 0;
#endif
  }

  u64 Blocks() const { return m_size / KEEP_AWAKE_BLOCK; }

private:
#ifdef _WIN32
  HANDLE m_handle = INVALID_HANDLE_VALUE;
#else
  int m_fd = -1;
#endif
  void* m_buffer = nullptr;
  u64 m_size = 0;
};
}  // namespace

struct DVDThread::KeepAwake
{
  // Guards stop; the loop waits on wake between reads.
  std::mutex mutex;
  std::condition_variable wake;
  bool stop = false;
};

void DVDThread::KeepAwakeLoop(std::shared_ptr<KeepAwake> state, std::string path)
{
  Common::SetCurrentThreadName("DVD keep-awake");

  UncachedFile file;
  if (!file.Open(path))
  {
    INFO_LOG_FMT(CORE, "DVD: not keeping the disc image's drive awake: {} can't be read uncached",
                 path);
    return;
  }

  std::mt19937_64 rng(std::random_device{}());
  u64 reads = 0;
  std::unique_lock lock(state->mutex);
  while (!state->wake.wait_for(lock, KEEP_AWAKE_INTERVAL, [&] { return state->stop; }))
  {
    lock.unlock();
    const u64 started_us = Common::Timer::NowUs();
    const bool ok = file.ReadBlock(rng() % file.Blocks());
    const u64 took_us = Common::Timer::NowUs() - started_us;
    lock.lock();
    if (state->stop)
      break;
    ++reads;
    if (!ok)
    {
      WARN_LOG_FMT(CORE, "DVD: stopped keeping the disc image's drive awake: a read of {} failed",
                   path);
      break;
    }
    // The first read may find the drive asleep from before the disc went in; a slow one after it
    // means the drive stalls even with a read every 10 s (busy or failing rather than asleep).
    if (took_us >= SLOW_READ_US)
    {
      WARN_LOG_FMT(CORE,
                   "DVD: the read that keeps the disc image's drive awake took {} ms (read {} "
                   "since the disc went in)",
                   took_us / 1000, reads);
    }
  }
}

void DVDThread::StartKeepAwake(std::string path)
{
  StopKeepAwake();
  if (path.empty())
    return;
  m_keep_awake = std::make_shared<KeepAwake>();
  // Detached: a read the drive holds up for 20 s must not hold up stopping the emulation.
  std::thread(KeepAwakeLoop, m_keep_awake, std::move(path)).detach();
}

void DVDThread::StopKeepAwake()
{
  if (!m_keep_awake)
    return;
  {
    std::lock_guard lock(m_keep_awake->mutex);
    m_keep_awake->stop = true;
  }
  m_keep_awake->wake.notify_all();
  m_keep_awake.reset();
}

DVDThread::DVDThread(Core::System& system) : m_system(system)
{
}

DVDThread::~DVDThread()
{
  StopKeepAwake();
}

void DVDThread::Start()
{
  m_finish_read = m_system.GetCoreTiming().RegisterEvent("FinishReadDVDThread", GlobalFinishRead);

  // This is reset on every launch for determinism, but it doesn't matter
  // much, because this will never get exposed to the emulated game.
  m_next_id = 0;

  m_dvd_thread.Reset("DVD thread", std::bind_front(&DVDThread::ProcessReadRequest, this));
}

void DVDThread::Stop()
{
  m_dvd_thread.Cancel();
  m_dvd_thread.Shutdown();

  m_result_queue.Clear();
  m_result_map.clear();

  m_disc.reset();
  StopKeepAwake();
}

void DVDThread::DoState(PointerWrap& p)
{
  // Ensure all requests are completed with results Push'd to m_result_queue.
  WaitUntilIdle();

  // Move all results from result_queue to result_map because
  // PointerWrap::Do supports std::map but not Common::WaitableSPSCQueue.
  // This won't affect the behavior of FinishRead.
  ReadResult result;
  while (m_result_queue.Pop(result))
    m_result_map.emplace(result.first.id, std::move(result));

  // A pending read's request is saved as its bytes, so its padding and its real times (only
  // logged) went into the state as this machine had them: a whole-machine session's image digest
  // covers the state, and with a read pending at the epoch's frame no other player vouched for the
  // host's machine (bug report #130: Shrek 2's third player was refused). Saved with zero padding
  // and no real times; the layout is unchanged.
  if (!p.IsReadMode())
  {
    for (auto& [id, pending] : m_result_map)
    {
      const ReadRequest& r = pending.first;
      ReadRequest clean;
      std::memset(&clean, 0, sizeof(clean));
      clean.copy_to_ram = r.copy_to_ram;
      clean.output_address = r.output_address;
      clean.dvd_offset = r.dvd_offset;
      clean.length = r.length;
      clean.partition = r.partition;
      clean.reply_type = r.reply_type;
      clean.id = r.id;
      clean.time_started_ticks = r.time_started_ticks;
      std::memcpy(&pending.first, &clean, sizeof(clean));
    }
  }
  p.Do(m_result_map);
  p.Do(m_next_id);

  // m_disc isn't savestated (because it points to files on the
  // local system). Instead, we check that the status of the disc
  // is the same as when the savestate was made. This won't catch
  // cases of having the wrong disc inserted, though.
  // TODO: Check the game ID, disc number, revision?
  bool had_disc = HasDisc();
  p.Do(had_disc);
  if (had_disc != HasDisc())
  {
    if (had_disc)
      PanicAlertFmtT("An inserted disc was expected but not found.");
    else
      m_disc.reset();
  }

  // TODO: Savestates can be smaller if the buffers of results aren't saved,
  // but instead get re-read from the disc when loading the savestate.

  // TODO: It would be possible to create a savestate faster by stopping
  // the DVD thread regardless of whether there are pending requests.

  // After loading a savestate, the debug log in FinishRead will report
  // screwed up times for requests that were submitted before the savestate
  // was made. Handling that properly may be more effort than it's worth.
}

void DVDThread::SetDisc(std::unique_ptr<DiscIO::Volume> disc, std::string path)
{
  WaitUntilIdle();
  m_disc = std::move(disc);
  StartKeepAwake(m_disc ? std::move(path) : std::string{});
}

bool DVDThread::HasDisc() const
{
  return m_disc != nullptr;
}

bool DVDThread::HasWiiHashes() const
{
  // HasWiiHashes is thread-safe, so calling WaitUntilIdle isn't necessary.
  return m_disc->HasWiiHashes();
}

DiscIO::Platform DVDThread::GetDiscType() const
{
  // GetVolumeType is thread-safe, so calling WaitUntilIdle isn't necessary.
  return m_disc->GetVolumeType();
}

u64 DVDThread::PartitionOffsetToRawOffset(u64 offset, const DiscIO::Partition& partition)
{
  // PartitionOffsetToRawOffset is thread-safe, so calling WaitUntilIdle isn't necessary.
  return m_disc->PartitionOffsetToRawOffset(offset, partition);
}

IOS::ES::TMDReader DVDThread::GetTMD(const DiscIO::Partition& partition)
{
  WaitUntilIdle();
  return m_disc->GetTMD(partition);
}

IOS::ES::TicketReader DVDThread::GetTicket(const DiscIO::Partition& partition)
{
  WaitUntilIdle();
  return m_disc->GetTicket(partition);
}

bool DVDThread::IsInsertedDiscRunning()
{
  if (!m_disc)
    return false;

  WaitUntilIdle();

  return SConfig::GetInstance().GetGameID() == m_disc->GetGameID();
}

bool DVDThread::UpdateRunningGameMetadata(const DiscIO::Partition& partition,
                                          std::optional<u64> title_id)
{
  if (!m_disc)
    return false;

  WaitUntilIdle();

  if (title_id)
  {
    const std::optional<u64> volume_title_id = m_disc->GetTitleID(partition);
    if (!volume_title_id || *volume_title_id != *title_id)
      return false;
  }

  SConfig::GetInstance().SetRunningGameMetadata(*m_disc, partition);
  return true;
}

void DVDThread::WaitUntilIdle()
{
  ASSERT(Core::IsCPUThread());

  m_dvd_thread.WaitForCompletion();
}

void DVDThread::StartRead(u64 dvd_offset, u32 length, const DiscIO::Partition& partition,
                          DVD::ReplyType reply_type, s64 ticks_until_completion)
{
  StartReadInternal(false, 0, dvd_offset, length, partition, reply_type, ticks_until_completion);
}

void DVDThread::StartReadToEmulatedRAM(u32 output_address, u64 dvd_offset, u32 length,
                                       const DiscIO::Partition& partition,
                                       DVD::ReplyType reply_type, s64 ticks_until_completion)
{
  StartReadInternal(true, output_address, dvd_offset, length, partition, reply_type,
                    ticks_until_completion);
}

void DVDThread::StartReadInternal(bool copy_to_ram, u32 output_address, u64 dvd_offset, u32 length,
                                  const DiscIO::Partition& partition, DVD::ReplyType reply_type,
                                  s64 ticks_until_completion)
{
  ASSERT(Core::IsCPUThread());

  auto& core_timing = m_system.GetCoreTiming();

  ReadRequest request;

  request.copy_to_ram = copy_to_ram;
  request.output_address = output_address;
  request.dvd_offset = dvd_offset;
  request.length = length;
  request.partition = partition;
  request.reply_type = reply_type;

  u64 id = m_next_id++;
  request.id = id;

  request.time_started_ticks = core_timing.GetTicks();
  request.realtime_started_us = Common::Timer::NowUs();

  if ((NetPlay::IsNetPlayRunning() && NetPlay::IsInRollbackMode()) || Machine::IsArmed())
  {
    // In rollback mode, savestates can be saved/loaded many times per real second while the
    // real DVD thread completes reads asynchronously on its own schedule. FinishRead() blocks
    // on m_result_queue.WaitForData() until the result for a given id shows up, but a rollback
    // can rewind/replay the same id after a differently-timed real read already consumed (and
    // discarded) that id's result via DoState(), leaving nothing to ever wake FinishRead back
    // up (observed as the game hanging forever in DVDCancel's OSSleepThread loop, since the
    // interrupt that would satisfy its wait condition never arrives). Process the read here on
    // the CPU thread instead, so the result always exists before the completion event we're
    // about to schedule can run.
    m_file_logger.Log(*m_disc, request.partition, request.dvd_offset);
    std::vector<u8> buffer(request.length);
    if (!m_disc->Read(request.dvd_offset, request.length, buffer.data(), request.partition))
      buffer.resize(0);
    request.realtime_done_us = Common::Timer::NowUs();
    LogSlowRead(request.dvd_offset, request.length, request.realtime_started_us);

    // FinishRead() normally does this copy, but not until its CoreTiming event actually fires.
    // Our HLE hooks for the guest's DI wait loops (see HLE_Misc.cpp) can force the guest to
    // observe completion before that event runs, so do the copy now to avoid handing the game
    // stale/uninitialized RAM as "successfully read" data.
    if (request.copy_to_ram && buffer.size() == request.length)
      m_system.GetMemory().CopyToEmu(request.output_address, buffer.data(), request.length);

    m_result_queue.Push(ReadResult(std::move(request), std::move(buffer)));
  }
  else
  {
    m_dvd_thread.Push(std::move(request));
  }
  core_timing.ScheduleEvent(ticks_until_completion, m_finish_read, id);
}

void DVDThread::GlobalFinishRead(Core::System& system, u64 id, s64 cycles_late)
{
  system.GetDVDThread().FinishRead(id, cycles_late);
}

void DVDThread::FinishRead(u64 id, s64 cycles_late)
{
  // We can't simply pop result_queue and always get the ReadResult
  // we want, because the DVD thread may add ReadResults to the queue
  // in a different order than we want to get them. What we do instead
  // is to pop the queue until we find the ReadResult we want (the one
  // whose ID matches userdata), which means we may end up popping
  // ReadResults that we don't want. We can't add those unwanted results
  // back to the queue, because the queue can only have one writer.
  // Instead, we add them to a map that only is used by the CPU thread.
  // When this function is called again later, it will check the map for
  // the wanted ReadResult before it starts searching through the queue.
  ReadResult result;
  auto it = m_result_map.find(id);
  if (it != m_result_map.end())
  {
    result = std::move(it->second);
    m_result_map.erase(it);
  }
  else
  {
    while (true)
    {
      m_result_queue.WaitForData();
      m_result_queue.Pop(result);
      if (result.first.id == id)
        break;

      m_result_map.emplace(result.first.id, std::move(result));
    }
  }
  // We have now obtained the right ReadResult.

  const ReadRequest& request = result.first;
  const std::vector<u8>& buffer = result.second;

  DEBUG_LOG_FMT(DVDINTERFACE,
                "Disc has been read. Real time: {} us. "
                "Real time including delay: {} us. "
                "Emulated time including delay: {} us.",
                request.realtime_done_us - request.realtime_started_us,
                Common::Timer::NowUs() - request.realtime_started_us,
                (m_system.GetCoreTiming().GetTicks() - request.time_started_ticks) /
                    (m_system.GetSystemTimers().GetTicksPerSecond() / 1000000));

  auto& dvd_interface = m_system.GetDVDInterface();
  DVD::DIInterruptType interrupt;
  if (buffer.size() != request.length)
  {
    PanicAlertFmtT("The disc could not be read (at {0:#x} - {1:#x}).", request.dvd_offset,
                   request.dvd_offset + request.length);

    dvd_interface.SetDriveError(DVD::DriveError::ReadError);
    interrupt = DVD::DIInterruptType::DEINT;
  }
  else
  {
    if (request.copy_to_ram)
    {
      auto& memory = m_system.GetMemory();
      memory.CopyToEmu(request.output_address, buffer.data(), request.length);
    }

    interrupt = DVD::DIInterruptType::TCINT;
  }

  // Notify the emulated software that the command has been executed
  dvd_interface.FinishExecutingCommand(request.reply_type, interrupt, cycles_late, buffer);
}

void DVDThread::ProcessReadRequest(ReadRequest&& request)
{
  while (NetPlay::IsGekkoCpuStalled())
    std::this_thread::sleep_for(std::chrono::milliseconds(1));

  m_file_logger.Log(*m_disc, request.partition, request.dvd_offset);

  const u64 read_started_us = Common::Timer::NowUs();
  std::vector<u8> buffer(request.length);
  if (!m_disc->Read(request.dvd_offset, request.length, buffer.data(), request.partition))
    buffer.resize(0);
  LogSlowRead(request.dvd_offset, request.length, read_started_us);

  request.realtime_done_us = Common::Timer::NowUs();

  m_result_queue.Push(ReadResult(std::move(request), std::move(buffer)));
}
}  // namespace DVD
