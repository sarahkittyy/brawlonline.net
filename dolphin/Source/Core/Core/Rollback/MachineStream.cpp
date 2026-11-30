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
#include "Common/Logging/Log.h"
#include "Common/Thread.h"

namespace Machine::Stream
{
namespace
{
using Gprb::Replay::FourCC;
constexpr u32 MHDR = FourCC("MHDR"), MFRM = FourCC("MFRM"), MEND = FourCC("MEND"),
              MBOT = FourCC("MBOT");
constexpr size_t FRAME_BYTES = 6 + MAX_PLAYERS * INPUT_SIZE;
constexpr u32 MAX_RAW = 256 << 10;
constexpr size_t MAX_STREAM_BYTES = 64u << 20;
// An MBOT part: under mm's 64 KiB upload chunk. A boot inflates to at most MAX_BOOT_RAW.
constexpr size_t BOOT_PART = 60 << 10;
constexpr u32 MAX_BOOT_RAW = 256u << 20;

u32 U32(std::span<const u8> b, size_t at)
{
  u32 v;
  std::memcpy(&v, b.data() + at, 4);  // little-endian hosts only, as ReplayFile
  return v;
}

void Put(std::vector<u8>& out, const void* p, size_t n)
{
  const auto* b = static_cast<const u8*>(p);
  out.insert(out.end(), b, b + n);
}

std::vector<u8> EncodeHeader(const Header& h)
{
  std::string codes;
  for (const u8 c : h.codes)
    codes += fmt::format("{:02x}", c);
  picojson::object o{{"kind", picojson::value("machine")},
                     {"matchId", picojson::value(h.match_id)},
                     {"gameId", picojson::value(h.game_id)},
                     {"build", picojson::value(h.build)},
                     {"boundary", picojson::value(h.boundary)},
                     {"rtc", picojson::value(std::to_string(h.rtc))},
                     {"startFrame", picojson::value(static_cast<double>(h.start_frame))},
                     {"codes", picojson::value(codes)},
                     {"boot", picojson::value(static_cast<double>(h.boot_bytes))},
                     {"sd", picojson::value(h.sd)}};
  const std::string s = picojson::value(o).serialize();
  return {s.begin(), s.end()};
}

std::optional<Header> DecodeHeader(std::span<const u8> raw)
{
  picojson::value v;
  if (!picojson::parse(v, std::string(raw.begin(), raw.end())).empty() || !v.is<picojson::object>())
    return std::nullopt;
  const auto& o = v.get<picojson::object>();
  const auto str = [&](const char* k) {
    const auto it = o.find(k);
    return it != o.end() && it->second.is<std::string>() ? it->second.get<std::string>() : "";
  };
  const auto start = o.find("startFrame");
  Header h{.match_id = str("matchId"),
           .game_id = str("gameId"),
           .build = str("build"),
           .boundary = str("boundary"),
           .rtc = std::strtoull(str("rtc").c_str(), nullptr, 10),
           .sd = str("sd")};
  h.start_frame = start != o.end() && start->second.is<double>() ? start->second.get<double>() : -1;
  const auto boot = o.find("boot");
  const double boot_bytes =
      boot != o.end() && boot->second.is<double>() ? boot->second.get<double>() : 0;
  if (boot_bytes < 0 || boot_bytes > MAX_STREAM_BYTES)
    return std::nullopt;
  h.boot_bytes = static_cast<u32>(boot_bytes);
  const std::string codes = str("codes");
  for (size_t i = 0; i + 1 < codes.size(); i += 2)
    h.codes.push_back(static_cast<u8>(std::strtoul(codes.substr(i, 2).c_str(), nullptr, 16)));
  if (str("kind") != "machine" || (h.boundary != "vi" && h.boundary != "brawl") ||
      h.start_frame < 0)
    return std::nullopt;
  return h;
}

std::vector<u8> EncodeFrames(std::span<const Frame> frames)
{
  std::vector<u8> out;
  const u32 first = static_cast<u32>(frames.front().frame);
  const u16 count = static_cast<u16>(frames.size());
  Put(out, &first, 4);
  Put(out, &count, 2);
  out.insert(out.end(), {1, 0});
  for (const Frame& f : frames)
  {
    Put(out, &f.checksum, 4);
    out.insert(out.end(), {f.flags, f.move});
    for (const Input& in : f.inputs)
      Put(out, in.data(), in.size());
  }
  return out;
}
}  // namespace

std::vector<u8> EncodeBoot(const Boot& boot)
{
  std::vector<u8> raw;
  const auto put32 = [&](size_t v) {
    const u32 x = static_cast<u32>(v);
    Put(raw, &x, 4);
  };
  put32(boot.nand.size());
  Put(raw, boot.nand.data(), boot.nand.size());
  put32(boot.card.size());
  for (const auto& [slot, name, bytes] : boot.card)
  {
    const u16 len = static_cast<u16>(name.size());
    raw.push_back(slot);
    Put(raw, &len, 2);
    Put(raw, name.data(), name.size());
    put32(bytes.size());
    Put(raw, bytes.data(), bytes.size());
  }
  put32(boot.inputs.size());
  for (const auto& [fields, input] : boot.inputs)
  {
    put32(fields);
    Put(raw, input.data(), input.size());
  }
  uLongf size = compressBound(static_cast<uLong>(raw.size()));
  std::vector<u8> out(4 + size);
  const u32 raw_size = static_cast<u32>(raw.size());
  std::memcpy(out.data(), &raw_size, 4);
  if (compress2(out.data() + 4, &size, raw.data(), static_cast<uLong>(raw.size()), 6) != Z_OK)
    return {};
  out.resize(4 + size);
  return out;
}

std::optional<Boot> DecodeBoot(std::span<const u8> blob)
{
  Boot boot;
  if (blob.empty())
    return boot;
  if (blob.size() < 4 || U32(blob, 0) > MAX_BOOT_RAW)
    return std::nullopt;
  std::vector<u8> raw(U32(blob, 0));
  uLongf out = static_cast<uLongf>(raw.size());
  uLong in = static_cast<uLong>(blob.size() - 4);
  if (uncompress2(raw.data(), &out, blob.data() + 4, &in) != Z_OK || out != raw.size())
    return std::nullopt;
  size_t at = 0;
  const auto need = [&](size_t n) { return raw.size() - at >= n; };
  const auto get32 = [&](u32* v) {
    if (!need(4))
      return false;
    *v = U32(raw, at);
    at += 4;
    return true;
  };
  u32 n = 0;
  if (!get32(&n) || !need(n))
    return std::nullopt;
  boot.nand.assign(raw.begin() + at, raw.begin() + at + n);
  at += n;
  if (!get32(&n) || n > 1024)
    return std::nullopt;
  for (u32 i = 0; i < n; ++i)
  {
    u32 size = 0;
    if (!need(3))
      return std::nullopt;
    const u8 slot = raw[at];
    const size_t len = raw[at + 1] | raw[at + 2] << 8;
    at += 3;
    if (slot > 1 || len == 0 || !need(len))
      return std::nullopt;
    std::string name(raw.begin() + at, raw.begin() + at + len);
    at += len;
    // A file name in the spectator's card folder: nothing that leaves it.
    const auto bad = [](char c) {
      return c < 0x20 || c > 0x7E || c == '/' || c == '\\' || c == ':';
    };
    if (name == "." || name == ".." || std::ranges::any_of(name, bad) || !get32(&size) ||
        !need(size))
    {
      return std::nullopt;
    }
    boot.card.emplace_back(slot, std::move(name),
                           std::vector<u8>(raw.begin() + at, raw.begin() + at + size));
    at += size;
  }
  if (!get32(&n) || !need(static_cast<size_t>(n) * (4 + INPUT_SIZE)))
    return std::nullopt;
  for (u32 i = 0; i < n; ++i)
  {
    auto& [fields, input] = boot.inputs.emplace_back(U32(raw, at), Input{});
    std::memcpy(input.data(), raw.data() + at + 4, INPUT_SIZE);
    at += 4 + INPUT_SIZE;
  }
  return at == raw.size() ? std::optional(std::move(boot)) : std::nullopt;
}

// ---- Recorder ----

Recorder::~Recorder()
{
  Finish("", false);
}

void Recorder::Start(const Header& header, std::span<const u8> boot, const std::string& file,
                     bool upload)
{
  m_upload = upload && !header.match_id.empty();
  // Every player names the stream's one game the same way.
  const std::string& seed = header.match_id;
  std::array<u8, 32> sha{};
#if MBEDTLS_VERSION_MAJOR >= 3
  mbedtls_sha256(reinterpret_cast<const u8*>(seed.data()), seed.size(), sha.data(), 0);
#else
  mbedtls_sha256_ret(reinterpret_cast<const u8*>(seed.data()), seed.size(), sha.data(), 0);
#endif
  std::copy_n(sha.begin(), m_uid.size(), m_uid.begin());
  if (!file.empty() && m_file.Open(file, "wb"))
    m_file.WriteBytes(FILE_MAGIC.data(), FILE_MAGIC.size());
  if (m_upload)
  {
    Online::Spectate::BeginGame(
        {.match_id = header.match_id, .uid = m_uid, .game = 1, .max_bytes = MAX_STREAM_BYTES});
  }
  Emit(MHDR, EncodeHeader(header));
  for (size_t at = 0; at < boot.size(); at += BOOT_PART)
    Emit(MBOT, boot.subspan(at, std::min(BOOT_PART, boot.size() - at)), 0);
  m_thread = std::thread([this] { Run(); });
}

void Recorder::Push(const Frame& frame)
{
  {
    std::lock_guard lk(m_mutex);
    m_queue.push_back(frame);
  }
  m_cv.notify_one();
}

void Recorder::Finish(const std::string& why, bool end)
{
  if (!m_thread.joinable())
    return;
  {
    std::lock_guard lk(m_mutex);
    m_finish = true;
    m_end = end;
    m_why = why;
  }
  m_cv.notify_all();
  m_thread.join();
  m_file.Close();
}

void Recorder::Emit(u32 type, std::span<const u8> raw, u32 flags)
{
  const auto chunk = Gprb::Replay::EncodeChunk(type, flags, raw);
  if (!chunk)
    return;
  if (m_file.IsOpen())
  {
    m_file.WriteBytes(chunk->data(), chunk->size());
    m_file.Flush();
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
    if (!chunk.empty())
      Emit(MFRM, EncodeFrames(chunk));
    chunk.clear();
  };
  for (;;)
  {
    std::deque<Frame> batch;
    std::unique_lock lk(m_mutex);
    m_cv.wait(lk, [&] { return m_finish || !m_queue.empty(); });
    batch.swap(m_queue);
    const bool finish = m_finish;
    lk.unlock();
    for (const Frame& f : batch)
    {
      if (!chunk.empty() && f.frame / FRAMES_PER_CHUNK != chunk.front().frame / FRAMES_PER_CHUNK)
        flush();
      chunk.push_back(f);
    }
    if (!chunk.empty() && (chunk.back().frame + 1) % FRAMES_PER_CHUNK == 0)
      flush();
    if (!finish)
      continue;
    flush();
    if (m_end)
    {
      const std::string end =
          picojson::value(picojson::object{{"why", picojson::value(m_why)}}).serialize();
      Emit(MEND, std::vector<u8>(end.begin(), end.end()));
    }
    if (m_upload)
      m_end ? Online::Spectate::EndGame(m_uid) : Online::Spectate::AbortGame(m_uid);
    return;
  }
}

// ---- Feed ----

bool Feed::Poll(const std::string& path, std::string* error)
{
  const auto fail = [&](std::string why) {
    *error = std::move(why);
    return false;
  };
  File::IOFile f(path, "rb");
  const u64 size = f.GetSize();
  if (f.IsOpen() && size > m_offset && f.Seek(static_cast<s64>(m_offset), File::SeekOrigin::Begin))
  {
    const size_t n = static_cast<size_t>(std::min<u64>(size - m_offset, 16u << 20));
    const size_t had = m_pending.size();
    m_pending.resize(had + n);
    if (f.ReadBytes(m_pending.data() + had, n))
      m_offset += n;
    else
      m_pending.resize(had);
  }
  size_t at = 0;
  if (!m_magic)
  {
    if (m_pending.size() < FILE_MAGIC.size())
      return true;
    if (!std::equal(FILE_MAGIC.begin(), FILE_MAGIC.end(), m_pending.begin()))
      return fail("not a machine stream file");
    m_magic = true;
    at = FILE_MAGIC.size();
  }
  constexpr size_t HEAD = Gprb::Replay::CHUNK_HEADER_SIZE;
  while (m_pending.size() - at >= HEAD && !m_ended)
  {
    const std::span<const u8> b(m_pending.data() + at, m_pending.size() - at);
    const u32 type = U32(b, 0), stored_len = U32(b, 8), raw_len = U32(b, 12);
    if ((type != MHDR && type != MBOT && type != MFRM && type != MEND) || raw_len > MAX_RAW ||
        stored_len > MAX_RAW)
      return fail("not a machine stream chunk");
    if (b.size() < HEAD + stored_len)
      break;
    std::vector<u8> raw(raw_len);
    uLongf out = raw_len;
    uLong in = stored_len;
    const bool deflated = U32(b, 4) & Gprb::Replay::FLAG_DEFLATE;
    if (static_cast<u32>(crc32(0, b.data() + HEAD, stored_len)) != U32(b, 16) ||
        (deflated ? uncompress2(raw.data(), &out, b.data() + HEAD, &in) != Z_OK || out != raw_len :
                    raw_len != stored_len))
    {
      return fail("a chunk does not read");
    }
    if (!deflated)
      std::copy_n(b.data() + HEAD, raw_len, raw.data());
    at += HEAD + stored_len;
    if (type == MHDR && !m_header)
    {
      m_header = DecodeHeader(raw);
      if (!m_header)
        return fail("MHDR does not read");
      m_next = m_header->start_frame;
    }
    else if (type == MBOT)
    {
      if (!m_header || m_boot.size() + raw.size() > m_header->boot_bytes)
        return fail("MBOT does not read");
      m_boot.insert(m_boot.end(), raw.begin(), raw.end());
    }
    else if (type == MEND)
    {
      m_ended = true;
    }
    else if (type == MFRM)
    {
      const u32 first = raw.size() >= 8 ? U32(raw, 0) : 0;
      const size_t count = raw.size() >= 8 ? raw[4] | raw[5] << 8 : 0;
      if (!m_header || count == 0 || raw.size() != 8 + count * FRAME_BYTES)
        return fail("MFRM does not read");
      for (size_t k = 0; k < count; ++k)
      {
        const u8* p = raw.data() + 8 + k * FRAME_BYTES;
        Frame fr{.frame = static_cast<s64>(first + k), .flags = p[4], .move = p[5]};
        std::memcpy(&fr.checksum, p, 4);
        for (int i = 0; i < MAX_PLAYERS; ++i)
          std::memcpy(fr.inputs[i].data(), p + 6 + i * INPUT_SIZE, INPUT_SIZE);
        if (fr.frame < m_next)
          continue;  // a takeover's overlap
        if (fr.frame != m_next || fr.inputs[0][9] > 31 || fr.inputs[1][9] > 31 ||
            fr.inputs[2][9] > 31 || fr.inputs[3][9] > 31)
        {
          return fail(fmt::format("MFRM frame {} after {}", fr.frame, m_next - 1));
        }
        m_frames.emplace(fr.frame, fr);
        m_next = fr.frame + 1;
      }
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
}  // namespace Machine::Stream
