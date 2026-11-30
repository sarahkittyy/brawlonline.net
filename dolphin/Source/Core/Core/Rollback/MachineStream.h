// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Spectating an Other Games room (docs/design/machine-spectating.md).
//
// A whole-machine session (MachineSession.h) is a pure function of its boot and its confirmed
// inputs: every player's machine runs the same frames with the same inputs, from the same pinned
// configuration and clock. So a spectator needs only the inputs, never the players' machines: it
// boots the same disc, then runs each frame with that frame's confirmed inputs, as one more
// machine of the session that never sends anything and holds no slot. Each frame's checksum (the
// one the players already compare, RollbackManager::SaveChecksumWithSlice) travels with its
// inputs, so the spectator knows at once if its machine ever differs.
//
// The stream is the same chunked container replays use (Rollback/ReplayFile.h: 20-byte header,
// CRC, deflate), so mm's checks and relay carry it as they carry a P+ game:
//   MHDR  UTF-8 JSON, once: what boots the same machine (the disc's game ID, the session's clock,
//         boundary and codes) and the room's match.
//   MFRM  binary, deflated: up to FRAMES_PER_CHUNK confirmed frames, aligned to multiples of it in
//         absolute frame numbers (so any player's chunk of a frame range is the same bytes: a
//         witness's digest and a takeover line up).
//           u32 first_frame, u16 count, u8 version (1), u8 0,
//           then per frame: u32 checksum, u8 flags (FRAME_EPOCH), u8 move (INPUT_MOVE's byte of
//           the epoch's slot swap, 0 for none), then MAX_PLAYERS x INPUT_SIZE input bytes XOR the
//           frame before's in the chunk (the first frame's as they are).
//   MEND  UTF-8 JSON, once: the session ended for this player ({"frame", "why"}).
//
// A stream file (what a spectator's Dolphin follows, as playback follows a growing .brep) is
// FILE_MAGIC, then the chunks in order.
//
// Players come first, as for P+ spectating (docs/design/spectating.md §4): on the CPU thread the
// recorder only copies each confirmed frame into a queue (about 200 bytes); a low-priority thread
// encodes and compresses the chunks, writes the optional file and hands them to the spectate
// uploader (Online/Spectate.h), which paces them under the player's own traffic and stops first
// under any pressure.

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
#include <vector>

#include "Common/CommonTypes.h"
#include "Common/IOFile.h"
#include "Core/Rollback/MachineSession.h"

namespace Machine::Stream
{
constexpr u32 FourCC(const char (&s)[5])
{
  return u32(u8(s[0])) | u32(u8(s[1])) << 8 | u32(u8(s[2])) << 16 | u32(u8(s[3])) << 24;
}
constexpr u32 CHUNK_MHDR = FourCC("MHDR");
constexpr u32 CHUNK_MFRM = FourCC("MFRM");
constexpr u32 CHUNK_MEND = FourCC("MEND");
constexpr u32 FRAMES_PER_CHUNK = 60;
constexpr u8 FRAMES_VERSION = 1;
constexpr u8 FRAME_EPOCH = 1 << 0;  // an epoch starts at this frame (StartEpoch's machine effects)
constexpr size_t FRAME_BYTES = 4 + 1 + 1 + MAX_PLAYERS * INPUT_SIZE;
constexpr size_t FRAMES_HEAD = 8;
constexpr std::array<u8, 8> FILE_MAGIC{'B', 'M', 'S', 'T', 'R', 'M', 1, '\n'};
constexpr u32 MAX_HEADER = 256u << 10;   // raw MHDR (the codes can be long)
constexpr u32 MAX_END = 16u << 10;       // raw MEND
// A stream's whole upload: about 0.3-0.6 KB a second of GameCube play, so an evening's session.
constexpr size_t MAX_STREAM_BYTES = 64u << 20;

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
  int version = 1;
  std::string match_id;     // the room's stream (mm's mods-state "stream"); "" when not uploading
  std::string game_id;      // the disc's (SConfig::GetGameID)
  std::string build;        // the room's build hash, when it has one
  std::string boundary;     // "vi" or "brawl"
  u64 rtc = 0;              // the session's clock at boot
  s64 start_frame = 0;      // the first frame of the stream (0: from boot)
  std::vector<u8> codes;    // the session's codes as a machine image packs them (PackCodes)
  int players = 0;          // the bitmask of slots playing at the start
};

std::vector<u8> EncodeHeader(const Header& h);
std::optional<Header> DecodeHeader(std::span<const u8> raw, std::string* error);
// `frames` are consecutive and all inside one FRAMES_PER_CHUNK-aligned range.
std::vector<u8> EncodeFrames(std::span<const Frame> frames);
std::optional<std::vector<Frame>> DecodeFrames(std::span<const u8> raw, std::string* error);

// One chunk out of a buffer: the 20-byte header checked (type, lengths, CRC) and the raw bytes
// (inflated). nullopt with *need set when more bytes must come first, or with *error.
struct Chunk
{
  u32 type = 0;
  std::vector<u8> encoded;  // the whole chunk as stored
  std::vector<u8> raw;
};
std::optional<Chunk> ReadChunk(std::span<const u8> bytes, size_t* used, bool* need,
                               std::string* error);

// ---- The players' side ----

// Records a session's confirmed frames into chunks. Push is the CPU thread's only call (a copy
// under a mutex); everything else happens on the recorder's own low-priority thread.
class Recorder
{
public:
  Recorder() = default;
  ~Recorder();
  Recorder(const Recorder&) = delete;
  Recorder& operator=(const Recorder&) = delete;

  // Starts a stream: `file` ("" for none) gets the chunks, and with `upload` the spectate uploader
  // gets them too (Online::Spectate::BeginGame with the header's match).
  void Start(const Header& header, const std::string& file, bool upload);
  bool Running() const { return m_thread.joinable(); }
  // CPU thread: one confirmed frame, in order.
  void Push(const Frame& frame);
  // The session ended for this player: the frames so far, and the thread ends. `end`: the whole
  // session ended (this was its last player), so spectators get MEND; otherwise the upload just
  // stops (Online::Spectate::AbortGame) and mm hands the stream to another player's game.
  void Finish(s64 last_frame, const std::string& why, bool end);

  struct Stats
  {
    u64 frames = 0;
    u64 chunks = 0;
    u64 bytes = 0;  // encoded chunk bytes
    s64 next_frame = -1;
  };
  Stats GetStats();

private:
  void Run();
  void Emit(u32 type, std::span<const u8> raw);

  std::mutex m_mutex;
  std::condition_variable m_cv;
  std::deque<Frame> m_queue;
  bool m_finish = false;
  bool m_finish_end = true;
  s64 m_finish_frame = -1;
  std::string m_finish_why;
  Header m_header;
  std::string m_file_path;
  File::IOFile m_file;
  bool m_upload = false;
  std::array<u8, 16> m_uid{};
  std::thread m_thread;
  Stats m_stats;
};

// ---- The spectator's side ----

// Follows a growing stream file (the launcher or the harness appends what mm relays).
class Feed
{
public:
  bool Open(const std::string& path, std::string* error);
  // Reads what was appended since; false (with *error) when the file is not a stream.
  bool Poll(std::string* error);
  const std::optional<Header>& GetHeader() const { return m_header; }
  // The frame, if it came. Frames before `frame` may be dropped from memory (Forget).
  const Frame* Get(s64 frame) const;
  s64 Newest() const { return m_next - 1; }
  bool Ended() const { return m_ended; }
  void Forget(s64 before);

private:
  std::string m_path;
  u64 m_offset = 0;
  std::vector<u8> m_pending;
  bool m_magic = false;
  std::optional<Header> m_header;
  std::map<s64, Frame> m_frames;
  s64 m_next = -1;
  bool m_ended = false;
};
}  // namespace Machine::Stream
