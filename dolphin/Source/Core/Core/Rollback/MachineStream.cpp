// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Core/Rollback/MachineStream.h"

#include <algorithm>
#include <cstring>

#include <fmt/format.h>
#include <mbedtls/sha256.h>
#include <picojson.h>
#include <zlib.h>

#include "BrawlOnline/Online/Spectate.h"
#include "BrawlOnline/Rollback/ReplayFile.h"
#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"
#include "Common/Thread.h"

namespace Machine::Stream
{
namespace
{
void PutU32(std::vector<u8>& out, u32 v)
{
  for (int i = 0; i < 4; ++i)
    out.push_back(static_cast<u8>(v >> (8 * i)));
}

void PutU16(std::vector<u8>& out, u16 v)
{
  out.push_back(static_cast<u8>(v));
  out.push_back(static_cast<u8>(v >> 8));
}

u32 GetU32(std::span<const u8> b, size_t at)
{
  return u32(b[at]) | u32(b[at + 1]) << 8 | u32(b[at + 2]) << 16 | u32(b[at + 3]) << 24;
}

u16 GetU16(std::span<const u8> b, size_t at)
{
  return static_cast<u16>(b[at] | b[at + 1] << 8);
}

std::string Hex(std::span<const u8> b)
{
  std::string s;
  s.reserve(b.size() * 2);
  for (const u8 x : b)
    s += fmt::format("{:02x}", x);
  return s;
}

std::optional<std::vector<u8>> Unhex(const std::string& s)
{
  if (s.size() % 2)
    return std::nullopt;
  std::vector<u8> out(s.size() / 2);
  for (size_t i = 0; i < out.size(); ++i)
  {
    const auto nib = [](char c) -> int {
      return c >= '0' && c <= '9' ? c - '0' : c >= 'a' && c <= 'f' ? c - 'a' + 10 : -1;
    };
    const int hi = nib(s[2 * i]), lo = nib(s[2 * i + 1]);
    if (hi < 0 || lo < 0)
      return std::nullopt;
    out[i] = static_cast<u8>(hi << 4 | lo);
  }
  return out;
}

u32 MaxRaw(u32 type)
{
  switch (type)
  {
  case CHUNK_MHDR:
    return MAX_HEADER;
  case CHUNK_MFRM:
    return static_cast<u32>(FRAMES_HEAD + FRAMES_PER_CHUNK * FRAME_BYTES);
  case CHUNK_MEND:
    return MAX_END;
  default:
    return 0;
  }
}
}  // namespace

std::vector<u8> EncodeHeader(const Header& h)
{
  picojson::object o;
  o["v"] = picojson::value(static_cast<double>(h.version));
  o["kind"] = picojson::value("machine");
  o["matchId"] = picojson::value(h.match_id);
  o["gameId"] = picojson::value(h.game_id);
  o["build"] = picojson::value(h.build);
  o["boundary"] = picojson::value(h.boundary);
  // The clock as a string: a double holds it exactly, but a reader in another language may not.
  o["rtc"] = picojson::value(std::to_string(h.rtc));
  o["startFrame"] = picojson::value(static_cast<double>(h.start_frame));
  o["codes"] = picojson::value(Hex(h.codes));
  o["players"] = picojson::value(static_cast<double>(h.players));
  // mm checks a game's players against its match: a machine stream names none (the room's members
  // play it, and they change), so the list is empty.
  o["playerList"] = picojson::value(picojson::array{});
  const std::string s = picojson::value(o).serialize();
  return std::vector<u8>(s.begin(), s.end());
}

std::optional<Header> DecodeHeader(std::span<const u8> raw, std::string* error)
{
  const auto json = Gprb::Replay::SafeJson(raw, MAX_HEADER);
  if (!json)
  {
    *error = "MHDR is not JSON";
    return std::nullopt;
  }
  picojson::value v;
  if (!picojson::parse(v, *json).empty() || !v.is<picojson::object>())
  {
    *error = "MHDR is not a JSON object";
    return std::nullopt;
  }
  const auto& o = v.get<picojson::object>();
  const auto str = [&](const char* key) -> std::string {
    const auto it = o.find(key);
    return it != o.end() && it->second.is<std::string>() ? it->second.get<std::string>() : "";
  };
  const auto num = [&](const char* key) -> double {
    const auto it = o.find(key);
    return it != o.end() && it->second.is<double>() ? it->second.get<double>() : -1;
  };
  Header h;
  h.version = static_cast<int>(num("v"));
  if (str("kind") != "machine" || h.version != 1)
  {
    *error = fmt::format("MHDR is not a version-1 machine stream ({} {})", str("kind"), h.version);
    return std::nullopt;
  }
  h.match_id = str("matchId");
  h.game_id = str("gameId");
  h.build = str("build");
  h.boundary = str("boundary");
  if (h.boundary != "vi" && h.boundary != "brawl")
  {
    *error = "MHDR boundary";
    return std::nullopt;
  }
  h.rtc = std::strtoull(str("rtc").c_str(), nullptr, 10);
  h.start_frame = static_cast<s64>(num("startFrame"));
  h.players = static_cast<int>(num("players"));
  const auto codes = Unhex(str("codes"));
  if (!codes || h.start_frame < 0 || h.players < 0 || h.players > 0xF || h.game_id.size() > 64)
  {
    *error = "MHDR fields";
    return std::nullopt;
  }
  h.codes = *codes;
  return h;
}

std::vector<u8> EncodeFrames(std::span<const Frame> frames)
{
  std::vector<u8> out;
  out.reserve(FRAMES_HEAD + frames.size() * FRAME_BYTES);
  PutU32(out, static_cast<u32>(frames.empty() ? 0 : frames.front().frame));
  PutU16(out, static_cast<u16>(frames.size()));
  out.push_back(FRAMES_VERSION);
  out.push_back(0);
  std::array<Input, MAX_PLAYERS> prev{};
  for (const Frame& f : frames)
  {
    PutU32(out, f.checksum);
    out.push_back(f.flags);
    out.push_back(f.move);
    for (int p = 0; p < MAX_PLAYERS; ++p)
    {
      for (int i = 0; i < INPUT_SIZE; ++i)
        out.push_back(f.inputs[p][i] ^ prev[p][i]);
    }
    prev = f.inputs;
  }
  return out;
}

std::optional<std::vector<Frame>> DecodeFrames(std::span<const u8> raw, std::string* error)
{
  if (raw.size() < FRAMES_HEAD)
  {
    *error = "MFRM too short";
    return std::nullopt;
  }
  const u32 first = GetU32(raw, 0);
  const u16 count = GetU16(raw, 4);
  if (raw[6] != FRAMES_VERSION || count == 0 || count > FRAMES_PER_CHUNK ||
      raw.size() != FRAMES_HEAD + count * FRAME_BYTES ||
      first / FRAMES_PER_CHUNK != (first + count - 1) / FRAMES_PER_CHUNK)
  {
    *error = fmt::format("MFRM layout (first {}, count {}, {} bytes)", first, count, raw.size());
    return std::nullopt;
  }
  std::vector<Frame> frames(count);
  std::array<Input, MAX_PLAYERS> prev{};
  size_t at = FRAMES_HEAD;
  for (u16 k = 0; k < count; ++k)
  {
    Frame& f = frames[k];
    f.frame = static_cast<s64>(first) + k;
    f.checksum = GetU32(raw, at);
    f.flags = raw[at + 4];
    f.move = raw[at + 5];
    at += 6;
    for (int p = 0; p < MAX_PLAYERS; ++p)
    {
      for (int i = 0; i < INPUT_SIZE; ++i)
        f.inputs[p][i] = raw[at++] ^ prev[p][i];
      // The Wii Remote state's length (byte 9) bounds what follows it: nothing past it is used.
      if (f.inputs[p][9] > 31)
      {
        *error = "MFRM Wii Remote length";
        return std::nullopt;
      }
    }
    prev = f.inputs;
  }
  return frames;
}

std::optional<Chunk> ReadChunk(std::span<const u8> bytes, size_t* used, bool* need,
                               std::string* error)
{
  *need = false;
  *used = 0;
  constexpr size_t HEAD = Gprb::Replay::CHUNK_HEADER_SIZE;
  if (bytes.size() < HEAD)
  {
    *need = true;
    return std::nullopt;
  }
  const u32 type = GetU32(bytes, 0);
  const u32 flags = GetU32(bytes, 4);
  const u32 stored_len = GetU32(bytes, 8);
  const u32 raw_len = GetU32(bytes, 12);
  const u32 crc = GetU32(bytes, 16);
  const u32 max = MaxRaw(type);
  if (max == 0 || raw_len > max || stored_len > max + 1024 ||
      (flags & ~(Gprb::Replay::FLAG_DEFLATE | Gprb::Replay::FLAG_CRITICAL)) != 0)
  {
    *error = fmt::format("not a machine stream chunk (type {:08x}, raw {})", type, raw_len);
    return std::nullopt;
  }
  if (bytes.size() < HEAD + stored_len)
  {
    *need = true;
    return std::nullopt;
  }
  const std::span<const u8> stored = bytes.subspan(HEAD, stored_len);
  if (static_cast<u32>(crc32(crc32(0L, Z_NULL, 0), stored.data(), stored_len)) != crc)
  {
    *error = "chunk CRC";
    return std::nullopt;
  }
  Chunk c;
  c.type = type;
  c.encoded.assign(bytes.begin(), bytes.begin() + HEAD + stored_len);
  if (flags & Gprb::Replay::FLAG_DEFLATE)
  {
    c.raw.resize(raw_len);
    uLongf size = raw_len;
    uLong in = stored_len;
    if (uncompress2(c.raw.data(), &size, stored.data(), &in) != Z_OK || size != raw_len ||
        in != stored_len)
    {
      *error = "chunk does not inflate";
      return std::nullopt;
    }
  }
  else
  {
    if (raw_len != stored_len)
    {
      *error = "chunk lengths";
      return std::nullopt;
    }
    c.raw.assign(stored.begin(), stored.end());
  }
  *used = HEAD + stored_len;
  return c;
}

// ---- Recorder ----

Recorder::~Recorder()
{
  {
    std::lock_guard lk(m_mutex);
    m_finish = true;
  }
  m_cv.notify_all();
  if (m_thread.joinable())
    m_thread.join();
  m_file.Close();
}

void Recorder::Start(const Header& header, const std::string& file, bool upload)
{
  if (m_thread.joinable())
    return;
  m_header = header;
  m_file_path = file;
  m_upload = upload && !header.match_id.empty();
  m_finish = false;
  m_queue.clear();
  m_stats = {};
  m_stats.next_frame = header.start_frame;
  // Every player's game names the stream's game the same way (mm pairs the offers anyway).
  std::array<u8, 32> sha{};
  const std::string seed = header.match_id.empty() ? header.game_id : header.match_id;
#if MBEDTLS_VERSION_MAJOR >= 3
  mbedtls_sha256(reinterpret_cast<const u8*>(seed.data()), seed.size(), sha.data(), 0);
#else
  mbedtls_sha256_ret(reinterpret_cast<const u8*>(seed.data()), seed.size(), sha.data(), 0);
#endif
  std::copy_n(sha.begin(), m_uid.size(), m_uid.begin());
  if (!file.empty())
  {
    m_file.Open(file, "wb");
    if (m_file.IsOpen())
    {
      m_file.WriteBytes(FILE_MAGIC.data(), FILE_MAGIC.size());
      m_file.Flush();
    }
    else
    {
      WARN_LOG_FMT(BRAWLBACK, "machine stream: cannot write {}", file);
    }
  }
  if (m_upload)
  {
    Online::Spectate::GameInfo info;
    info.match_id = header.match_id;
    info.uid = m_uid;
    info.game = 1;
    info.listed = true;
    info.max_bytes = MAX_STREAM_BYTES;
    Online::Spectate::BeginGame(info);
  }
  Emit(CHUNK_MHDR, EncodeHeader(header));
  m_thread = std::thread([this] { Run(); });
  INFO_LOG_FMT(BRAWLBACK, "machine stream: recording from frame {} ({}{}{})", header.start_frame,
               header.game_id, file.empty() ? "" : ", file " + file,
               m_upload ? ", uploading " + header.match_id : "");
}

void Recorder::Push(const Frame& frame)
{
  {
    std::lock_guard lk(m_mutex);
    if (m_finish)
      return;
    m_queue.push_back(frame);
  }
  m_cv.notify_one();
}

void Recorder::Finish(s64 last_frame, const std::string& why, bool end)
{
  if (!m_thread.joinable())
    return;
  {
    std::lock_guard lk(m_mutex);
    m_finish = true;
    m_finish_frame = last_frame;
    m_finish_why = why;
    m_finish_end = end;
  }
  m_cv.notify_all();
  m_thread.join();
  m_file.Close();
}

Recorder::Stats Recorder::GetStats()
{
  std::lock_guard lk(m_mutex);
  return m_stats;
}

void Recorder::Emit(u32 type, std::span<const u8> raw)
{
  const auto chunk = Gprb::Replay::EncodeChunk(type, Gprb::Replay::FLAG_DEFLATE, raw);
  if (!chunk)
    return;
  if (m_file.IsOpen())
  {
    m_file.WriteBytes(chunk->data(), chunk->size());
    m_file.Flush();
  }
  {
    std::lock_guard lk(m_mutex);
    m_stats.chunks++;
    m_stats.bytes += chunk->size();
  }
  if (m_upload)
    Online::Spectate::AddChunk(m_uid, type, *chunk, raw);
}

void Recorder::Run()
{
  Common::SetCurrentThreadName("Machine stream");
  Common::SetCurrentThreadBackgroundPriority();
  std::vector<Frame> chunk;
  const auto flush = [&] {
    if (chunk.empty())
      return;
    Emit(CHUNK_MFRM, EncodeFrames(chunk));
    chunk.clear();
  };
  for (;;)
  {
    std::deque<Frame> batch;
    bool finish = false;
    {
      std::unique_lock lk(m_mutex);
      m_cv.wait(lk, [&] { return m_finish || !m_queue.empty(); });
      batch.swap(m_queue);
      finish = m_finish;
    }
    for (const Frame& f : batch)
    {
      if (!chunk.empty() && (f.frame != chunk.back().frame + 1 ||
                             f.frame / FRAMES_PER_CHUNK != chunk.front().frame / FRAMES_PER_CHUNK))
      {
        flush();
      }
      chunk.push_back(f);
      if ((f.frame + 1) % FRAMES_PER_CHUNK == 0)
        flush();
      std::lock_guard lk(m_mutex);
      m_stats.frames++;
      m_stats.next_frame = f.frame + 1;
    }
    if (finish)
    {
      flush();
      if (!m_finish_end)
      {
        if (m_upload)
          Online::Spectate::AbortGame(m_uid);
        return;
      }
      picojson::object end;
      end["frame"] = picojson::value(static_cast<double>(m_finish_frame));
      end["why"] = picojson::value(m_finish_why);
      const std::string s = picojson::value(end).serialize();
      Emit(CHUNK_MEND, std::vector<u8>(s.begin(), s.end()));
      if (m_upload)
        Online::Spectate::EndGame(m_uid);
      return;
    }
  }
}

// ---- Feed ----

bool Feed::Open(const std::string& path, std::string* error)
{
  m_path = path;
  m_offset = 0;
  m_pending.clear();
  m_magic = false;
  m_header.reset();
  m_frames.clear();
  m_next = -1;
  m_ended = false;
  return Poll(error);
}

bool Feed::Poll(std::string* error)
{
  File::IOFile f(m_path, "rb");
  if (!f.IsOpen())
  {
    *error = "cannot open " + m_path;
    return false;
  }
  const u64 size = f.GetSize();
  if (size > m_offset)
  {
    const size_t n = static_cast<size_t>(std::min<u64>(size - m_offset, 16u << 20));
    const size_t had = m_pending.size();
    m_pending.resize(had + n);
    if (!f.Seek(static_cast<s64>(m_offset), File::SeekOrigin::Begin) ||
        !f.ReadBytes(m_pending.data() + had, n))
    {
      m_pending.resize(had);
      return true;  // read again next time
    }
    m_offset += n;
  }
  size_t at = 0;
  if (!m_magic)
  {
    if (m_pending.size() < FILE_MAGIC.size())
      return true;
    if (!std::equal(FILE_MAGIC.begin(), FILE_MAGIC.end(), m_pending.begin()))
    {
      *error = "not a machine stream file";
      return false;
    }
    m_magic = true;
    at = FILE_MAGIC.size();
  }
  while (at < m_pending.size() && !m_ended)
  {
    size_t used = 0;
    bool need = false;
    auto c = ReadChunk(std::span<const u8>(m_pending).subspan(at), &used, &need, error);
    if (need)
      break;
    if (!c)
      return false;
    at += used;
    if (c->type == CHUNK_MHDR)
    {
      if (m_header)
        continue;  // a takeover's primary sends its own; the first one stands
      m_header = DecodeHeader(c->raw, error);
      if (!m_header)
        return false;
      m_next = m_header->start_frame;
    }
    else if (c->type == CHUNK_MFRM)
    {
      if (!m_header)
      {
        *error = "MFRM before MHDR";
        return false;
      }
      auto frames = DecodeFrames(c->raw, error);
      if (!frames)
        return false;
      for (Frame& fr : *frames)
      {
        // Contiguous from the start: a frame already had (an overlap after a takeover) is left
        // as it was; a gap is an error (mm never relays one).
        if (fr.frame < m_next)
          continue;
        if (fr.frame != m_next)
        {
          *error = fmt::format("MFRM gap: frame {} after {}", fr.frame, m_next - 1);
          return false;
        }
        m_frames.emplace(fr.frame, fr);
        m_next = fr.frame + 1;
      }
    }
    else if (c->type == CHUNK_MEND)
    {
      m_ended = true;
    }
  }
  m_pending.erase(m_pending.begin(), m_pending.begin() + static_cast<std::ptrdiff_t>(at));
  return true;
}

const Frame* Feed::Get(s64 frame) const
{
  const auto it = m_frames.find(frame);
  return it == m_frames.end() ? nullptr : &it->second;
}

void Feed::Forget(s64 before)
{
  m_frames.erase(m_frames.begin(), m_frames.lower_bound(before));
}
}  // namespace Machine::Stream
