// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Spectating an Other Games room (docs/design/machine-spectating.md). A whole-machine session is
// a function of its boot and its confirmed inputs, so a spectator replays those: no slot, no
// machine image. The stream uses the replay chunk framing (ReplayFile.h) so mm relays it as it
// relays a P+ game:
//   MHDR  JSON, once: {"kind": "machine", "matchId", "gameId", "build", "boundary", "rtc",
//         "startFrame", "codes", "boot", "sd"}
//   MBOT  the boot (Boot), stored as is in parts: "boot" bytes in all, before the first MFRM.
//   MFRM  u32 first_frame, u16 count, u8 1, u8 0, then per frame: u32 checksum, u8 flags
//         (FRAME_EPOCH), u8 slot move, four 48-byte inputs. A chunk holds frames of one
//         60-frame-aligned range, so every player's chunk of it is the same bytes.
//   MEND  JSON: the session ended.
// A stream file is FILE_MAGIC, then the chunks.

#pragma once

#include <array>
#include <condition_variable>
#include <deque>
#include <map>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <thread>
#include <tuple>
#include <vector>

#include "BrawlOnline/Rollback/ReplayFile.h"
#include "Common/CommonTypes.h"
#include "Common/IOFile.h"
#include "Core/Rollback/MachineSession.h"

namespace Machine::Stream
{
constexpr u32 FRAMES_PER_CHUNK = 60;
constexpr u8 FRAME_EPOCH = 1;
constexpr std::array<u8, 8> FILE_MAGIC{'B', 'M', 'S', 'T', 'R', 'M', 1, '\n'};

struct Frame
{
  s64 frame = -1;
  u32 checksum = 0;
  u8 flags = 0;
  u8 move = 0;
  std::array<Input, MAX_PLAYERS> inputs{};
};

struct Header
{
  std::string match_id, game_id, build, boundary;
  u64 rtc = 0;
  s64 start_frame = 0;
  std::vector<u8> codes;  // packed as a machine image packs them
  u32 boot_bytes = 0;
  std::string sd;  // the session's SD card: its root (SDCard::RootHex), "" with none
};

// What a spectator needs to boot as the host's machine booted: the session NAND as its game
// started (PackNand's layout, a Wii game), the memory cards' files (a GameCube game), and the
// host's controller on each VI field of a boot it played (BootIsLocal), as runs. Encoded: u32
// size, then the deflated layout.
struct Boot
{
  std::vector<u8> nand;
  std::vector<std::tuple<u8, std::string, std::vector<u8>>> card;  // slot, file name, bytes
  std::vector<std::pair<u32, Input>> inputs;                       // fields, input
};
std::vector<u8> EncodeBoot(const Boot& boot);
std::optional<Boot> DecodeBoot(std::span<const u8> blob);

// A player's stream: Push copies each confirmed frame on the CPU thread; a background thread
// builds the chunks and writes them to a file, the spectate uploader (Online/Spectate.h) or both.
class Recorder
{
public:
  ~Recorder();
  void Start(const Header& header, std::span<const u8> boot, const std::string& file, bool upload);
  void Push(const Frame& frame);
  // `end`: the session ended (MEND); otherwise the upload just stops and mm hands it on.
  void Finish(const std::string& why, bool end);

private:
  void Run();
  void Emit(u32 type, std::span<const u8> raw, u32 flags = Gprb::Replay::FLAG_DEFLATE);

  std::mutex m_mutex;
  std::condition_variable m_cv;
  std::deque<Frame> m_queue;
  bool m_finish = false, m_end = false;
  std::string m_why;
  File::IOFile m_file;
  bool m_upload = false;
  std::array<u8, 16> m_uid{};
  std::thread m_thread;
};

// Spectator: follows a growing stream file.
class Feed
{
public:
  bool Poll(const std::string& path, std::string* error);
  const std::optional<Header>& GetHeader() const { return m_header; }
  bool BootReady() const { return m_header && m_boot.size() == m_header->boot_bytes; }
  std::span<const u8> GetBoot() const { return m_boot; }
  const Frame* Get(s64 frame) const;
  s64 Newest() const { return m_next - 1; }
  bool Ended() const { return m_ended; }
  void Forget(s64 before) { m_frames.erase(m_frames.begin(), m_frames.lower_bound(before)); }

private:
  u64 m_offset = 0;
  bool m_magic = false;
  std::vector<u8> m_pending;
  std::optional<Header> m_header;
  std::vector<u8> m_boot;
  std::map<s64, Frame> m_frames;
  s64 m_next = -1;
  bool m_ended = false;
};
}  // namespace Machine::Stream
