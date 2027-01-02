// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Rollback/InputEquivalence.h"

#include <algorithm>
#include <cstdlib>
#include <cstring>
#include <initializer_list>

#include "Common/FloatUtils.h"
#include "Common/Hash.h"

namespace Gprb::InputEquivalence
{
namespace
{
// The code handler can place the same hook at different addresses. Follow the branch, check
// the body up to its last instruction, then check that instruction branches back to the caller.
u32 Branch(const Guest& g, u32 pc)
{
  const u32 op = g.U32(pc).value_or(0);
  if ((op & 0xfc000003) != 0x48000000)
    return 0;
  const u32 offset = ((op & 0x03fffffc) ^ 0x02000000) - 0x02000000;
  return pc + offset;
}

bool Matches(const Guest& g, u32 addr, u32 size, u32 crc)
{
  const u8* bytes = g.Ptr(addr, size);
  return bytes && Common::ComputeCRC32(bytes, size) == crc;
}

bool Hook(const Guest& g, u32 pc, u32 words, u32 crc)
{
  const u32 start = Branch(g, pc);
  const u32 size = (words - 1) * 4;
  return start >= 0x80500000 && start < 0x805a0000 && Branch(g, start + size) == pc + 4 &&
         Matches(g, start, size, crc);
}

// Hash the caller with just the checked branch instructions blanked out.
template <size_t Size>
bool Caller(const Guest& g, u32 start, std::initializer_list<u32> branches, u32 crc)
{
  const u8* bytes = g.Ptr(start, Size);
  if (!bytes)
    return false;
  std::array<u8, Size> code;
  std::memcpy(code.data(), bytes, Size);
  for (u32 pc : branches)
    std::memset(code.data() + (pc - start), 0, 4);
  return Common::ComputeCRC32(code.data(), Size) == crc;
}

bool KnownCStick(const Guest& g)
{
  // The C-stick also feeds automatic smash DI. Check its helper, loaded by lis / ori.
  if (g.U32(0x80b88350) != 0x3f333333u || g.U32(0x80b8835c) != 0x3f28f5c3u ||
      !Caller<592>(g, 0x800489a0, {0x800489f8, 0x80048b74, 0x80048bb0, 0x80048bc4, 0x80048bdc},
                   0xff45771d) ||
      !Hook(g, 0x800489f8, 32, 0x382455dc) || !Hook(g, 0x80048b74, 4, 0xe417e80f) ||
      !Hook(g, 0x80048bb0, 50, 0xf63c5c0b) || !Hook(g, 0x80048bc4, 6, 0x8cbd4b85) ||
      !Hook(g, 0x80048bdc, 4, 0xacc0232f) || !Hook(g, 0x80876f18, 8, 0x7ca9a44f) ||
      !Hook(g, 0x80876628, 12, 0x0b31cbe1))
    return false;
  const u32 code = Branch(g, 0x80876f18);
  const u32 hi = g.U32(code + 4).value_or(0);
  const u32 lo = g.U32(code + 8).value_or(0);
  return (hi >> 16) == 0x3c00 && (lo >> 16) == 0x6000 &&
         Matches(g, (hi << 16) | (lo & 0xffff), 144, 0x971e188b);
}

// The game truncates after the circular clamp. For signed byte inputs, multiplying by
// the PowerPC estimate gives the same integers as its two single-precision divides
// (InputEquivalence.AllMainStickPositions). The estimate has 27 significant bits, so
// both products are exact in double regardless of the host's rounding mode.
std::pair<int, int> Stick(const u8* pad)
{
  int x = static_cast<s8>(pad[0x30]);
  int y = static_cast<s8>(pad[0x31]);
  const int squared = x * x + y * y;
  if (squared > 10000)
  {
    const double scale = 100 * Common::ApproximateReciprocalSquareRoot(squared);
    x = static_cast<int>(x * scale);
    y = static_cast<int>(y * scale);
  }
  // With the checked multiplier (0x3c292a30), 27 is the last neutral value and 97
  // is the first saturated one. All intermediate integers have distinct results.
  const auto axis = [](int raw) { return std::abs(raw) <= 27 ? 0 : std::clamp(raw, -97, 97); };
  return {axis(x), axis(y)};
}

// Stay inside both the circular and per-axis thresholds. Keep the sign of vertical input.
// Up to 25 upwards: from 26 on (0.3, IC-Basic[3140]) a C-stick jump is a full hop and not a short one,
// which Project+'s move scripts read from the stick itself ("C-Stick Jump Shorthopping").
bool NeutralCStick(const u8* pad)
{
  const int x = static_cast<s8>(pad[0x32]);
  const int y = static_cast<s8>(pad[0x33]);
  return x * x + y * y < 2500 && std::abs(x) <= 42 && y >= -42 && y <= 25;
}

bool SamePad(const Reader& reader, size_t port, const u8* a, const u8* b)
{
  if (std::memcmp(a, b, Addr::PAD_STRIDE) == 0)
    return true;
  // The six bytes at +0x30 are the two sticks and L/R. Buttons, errors and type must agree.
  if (a[Addr::PAD_ERROR_OFF] != 0 || a[0x3c] || a[0x3d] || a[0x3e] || a[Addr::PAD_TYPE_OFF] ||
      std::memcmp(a, b, 0x30) != 0 || std::memcmp(a + 0x36, b + 0x36, Addr::PAD_STRIDE - 0x36) != 0)
    return false;
  if ((a[0x30] != b[0x30] || a[0x31] != b[0x31]) &&
      (!reader.main_stick || Stick(a) != Stick(b)))
    return false;
  if (a[0x32] != b[0x32] || a[0x33] != b[0x33])
  {
    const auto sign = [](s8 y) { return (y > 0) - (y < 0); };
    if (!reader.c_stick || !NeutralCStick(a) || !NeutralCStick(b) ||
        sign(static_cast<s8>(a[0x33])) != sign(static_cast<s8>(b[0x33])))
      return false;
  }
  // Only Shield reads the analog threshold. Other bindings already set the button in the pad.
  for (size_t t = 0; t < 2; ++t)
  {
    const u8 x = a[0x34 + t], y = b[0x34 + t];
    if (x != y && (!reader.triggers ||
                   (reader.actions[port][t] == Addr::PAD_ACTION_SHIELD && (x < 45) != (y < 45))))
      return false;
  }
  return true;
}
}  // namespace

// REX shares its folder with R+ and Raturdays, which were not tested, so it goes by its hashes (mm's
// server/config/games.json, `codes`): a new REX has to be tested and added here.
bool TestedBuild(std::string_view build)
{
  return build.starts_with("Project+:") || build.starts_with("Cobalt:") ||
         build == "rex_:747b3fc31200c2aea36293fa91b2c657" ||
         build == "rex_:2ca73eed0dbd9a83044d040a74bede71";
}

// RSBE01 with the Project+ 3.2.1 pad hooks. CRCs cover guest instruction bytes in
// memory order. Check each path independently so a changed hook only rules out
// differences that depend on it. Never infer the active code from a mod folder name.
Reader Read(const Guest& g)
{
  Reader reader;
  if (g.U32(0x805a1790) != 0x43300000u || g.U32(0x805a1794) != 0x80000000u ||
      g.U32(0x805a17f8) != 0u || g.U32(0x805a1800) != 0x3f800000u ||
      g.U32(0x805a1804) != 0xbf800000u || g.U32(0x805a1808) != 0x3e8f5c29u ||
      g.U32(0x805a3778) != 0x3f800000u || g.U32(0x805a2cec) != 0x42c80000u)
    return reader;
  reader.main_stick = g.U32(0x805a17fc) == 0x3c292a30u &&
                      Hook(g, 0x8004819c, 38, 0x724b09f4) &&
                      Caller<180>(g, 0x8004819c, {0x8004819c}, 0x204e429a);
  const u8* layouts = g.Ptr(Addr::PAD_CONFIG, 4 * 12);
  if (layouts && Hook(g, 0x80029700, 12, 0xbe87ccab) && Hook(g, 0x80029708, 12, 0x3b645f70) &&
      Hook(g, 0x80913190, 226, 0x48d376d5))
  {
    reader.triggers = true;
    for (size_t p = 0; p < reader.actions.size(); ++p)
      reader.actions[p] = {layouts[12 * p], layouts[12 * p + 1]};
    reader.c_stick = KnownCStick(g);
  }
  return reader;
}

bool Same(const Reader& reader, const PadSlots& predicted, const PadSlots& actual)
{
  for (size_t p = 0; p < reader.actions.size(); ++p)
  {
    const size_t off = p * Addr::PAD_STRIDE;
    if (!SamePad(reader, p, predicted.data() + off, actual.data() + off))
      return false;
  }
  return true;
}
}  // namespace Gprb::InputEquivalence
