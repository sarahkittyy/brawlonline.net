"""Writes dolphin/Source/UnitTests/Core/Rollback/WiiPadDecodeTest.cpp from the sweeps of the game
(harness/tests/test_diag_wii_sweep.py, run for classic, nunchuk and none): every button's word, 81
positions of each stick and every trigger value, as the game's pad thread made them.

    python harness/tools/wii_pad_unittest.py
"""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "run" / "artifacts" / "wii-input"
DEST = ROOT / "dolphin" / "Source" / "UnitTests" / "Core" / "Rollback" / "WiiPadDecodeTest.cpp"

classic = json.load(open(OUT / "wii_sweep_classic.json"))
none = json.load(open(OUT / "wii_sweep_none.json"))
nunchuk = json.load(open(OUT / "wii_sweep_nunchuk.json"))


def pick(rows, values, cols):
    by = {(r[0], r[1]): r for r in rows}
    out = []
    for x in values:
        for y in values:
            r = by[(x, y)]
            out.append((x, y, r[cols[0]], r[cols[1]]))
    return out


def table(name, rows, per_line=6):
    lines = []
    for i in range(0, len(rows), per_line):
        lines.append("    " + " ".join("{%d, %d, %d, %d}," % r for r in rows[i : i + per_line]))
    return "constexpr StickPoint %s[] = {\n%s\n};" % (name, "\n".join(lines))


left = pick(classic["grids"]["left"], [0, 12, 13, 28, 32, 36, 51, 52, 63], (2, 3))
right = pick(classic["grids"]["right"], [0, 6, 7, 14, 16, 18, 25, 26, 31], (4, 5))
have = sorted({r[0] for r in nunchuk["grids"]["stick"]})
want = [0, 27, 60, 99, 126, 129, 156, 201, 255]
assert all(v in have for v in want), [v for v in want if v not in have]
nstick = pick(nunchuk["grids"]["stick"], want, (2, 3))
trig = sorted({(r[0], r[2]) for r in classic["grids"]["triggers"]} | {(r[1], r[3]) for r in classic["grids"]["triggers"]})
assert len(trig) == 32, len(trig)

WM = {"A": 0x800, "B": 0x400, "1": 0x200, "2": 0x100, "Up": 0x8, "Down": 0x4, "Left": 0x1, "Right": 0x2}
CL = {
    "Buttons/A": 0x1000, "Buttons/B": 0x4000, "Buttons/X": 0x0800, "Buttons/Y": 0x2000,
    "Buttons/ZL": 0x8000, "Buttons/ZR": 0x0400, "Triggers/L": 0x0020, "Triggers/R": 0x0002,
    "D-Pad/Up": 0x0100, "D-Pad/Down": 0x0040, "D-Pad/Left": 0x0200, "D-Pad/Right": 0x0080,
}
NC = {"Buttons/C": 0x02, "Buttons/Z": 0x01}


def buttons(sweep, kind):
    rows = []
    for name, rec in sweep["buttons"].items():
        b = bytes.fromhex(rec)
        assert b[0:4] == b[4:8] == b[8:12], name
        word = int.from_bytes(b[0:4], "big")
        dev, control = name.split(":")
        if dev == "wiimote":
            rows.append((kind, WM[control.split("/")[1]], 0, word, name))
        elif dev == "classic":
            rows.append((kind, 0, CL[control], word, name))
        else:
            rows.append((kind, 0, NC[control], word, name))
    return rows


brows = buttons(classic, 1) + buttons(none, 2) + buttons(nunchuk, 3)
btable = "\n".join(
    "    {%d, 0x%04x, 0x%04x, 0x%08x},  // %s" % r for r in brows
)

src = r'''// Copyright 2026 brawlonline.net
// SPDX-License-Identifier: GPL-2.0-or-later

// Gprb::WiiDecodePadSlot: a Wii controller's buttons, sticks and triggers as the game's own pad
// code makes them of a Wii Remote's report. Every row here is what the game (Project+ on Dolphin's
// emulated Wii Remote, harness/tests/test_diag_wii_sweep.py) wrote into the pad for that control
// held, taken from sweeps of every button, every position of a Classic Controller's sticks and
// triggers and a Nunchuk's stick at every third value; the decode matched all of them. (The pad's
// third button word, +8, is the buttons the pad had before: the caller's.)

#include <array>
#include <cstring>

#include <gtest/gtest.h>

#include "BrawlOnline/Rollback/GameplayRollback.h"

namespace
{
struct StickPoint
{
  u8 raw_x, raw_y, pad_x, pad_y;
};

// A Classic Controller's left stick (6 bits an axis, rest 32).
@LEFT@

// Its right stick (5 bits an axis, rest 16).
@RIGHT@

// A Nunchuk's stick (8 bits an axis, rest 128).
@NUNCHUK@

// A Classic Controller's analog triggers (5 bits): {report, pad}.
constexpr u8 CLASSIC_TRIGGERS[][2] = {
@TRIGGERS@
};

struct ButtonPoint
{
  u8 type;
  u16 buttons, ext_buttons;
  u32 word;
};
constexpr ButtonPoint BUTTONS[] = {
@BUTTONS@
};

// The buttons of the frame before (the pad's +8), whatever the read.
constexpr u32 LAST = 0x00C0FFEE;

Gprb::WiiPadRead Rest(u8 type)
{
  Gprb::WiiPadRead r;
  r.connected = true;
  r.type = type;
  if (type == 1)
  {
    r.lx = r.ly = 0x20;
    r.rx = r.ry = 0x10;
  }
  else if (type == 3)
  {
    r.lx = r.ly = 0x80;
  }
  return r;
}

std::array<u8, Gprb::Addr::PAD_STRIDE> Decode(const Gprb::WiiPadRead& r)
{
  // The rest of the pad is the pass's: a marker everywhere shows what the decode writes.
  std::array<u8, Gprb::Addr::PAD_STRIDE> pad;
  pad.fill(0xEE);
  Gprb::WiiDecodePadSlot(r, LAST, pad.data());
  return pad;
}
}  // namespace

TEST(WiiPadDecode, ButtonsAreTheGamesWords)
{
  for (const ButtonPoint& b : BUTTONS)
  {
    Gprb::WiiPadRead r = Rest(b.type);
    r.buttons = b.buttons;
    r.ext_buttons = b.ext_buttons;
    const auto pad = Decode(r);
    EXPECT_EQ(Gprb::WiiPadButtons(r), b.word);
    for (const u32 at : {0u, 4u, 8u})
    {
      const u32 word = (u32{pad[at]} << 24) | (u32{pad[at + 1]} << 16) | (u32{pad[at + 2]} << 8) |
                       pad[at + 3];
      EXPECT_EQ(word, at == 8 ? LAST : b.word)
          << "type " << int(b.type) << " buttons " << b.buttons << " extension " << b.ext_buttons
          << " at +" << at;
    }
    for (u32 i = 0x30; i < 0x36; ++i)
      EXPECT_EQ(pad[i], 0) << i;
  }
}

TEST(WiiPadDecode, OnlyTheControlsBytesAreWritten)
{
  const auto pad = Decode(Rest(1));
  for (u32 i = 0; i < pad.size(); ++i)
  {
    if (i >= 8 && i < 12)
      continue;  // the frame's before
    const bool written = i < 8 || (i >= 0x30 && i < 0x36);
    EXPECT_EQ(pad[i], written ? 0x00 : 0xEE) << i;
  }
}

TEST(WiiPadDecode, ClassicSticksGoThroughTheGamesClampAndCircle)
{
  for (const StickPoint& p : CLASSIC_LEFT)
  {
    Gprb::WiiPadRead r = Rest(1);
    r.lx = p.raw_x;
    r.ly = p.raw_y;
    const auto pad = Decode(r);
    EXPECT_EQ(pad[0x30], p.pad_x) << int(p.raw_x) << "," << int(p.raw_y);
    EXPECT_EQ(pad[0x31], p.pad_y) << int(p.raw_x) << "," << int(p.raw_y);
    EXPECT_EQ(pad[0x32], 0);
    EXPECT_EQ(pad[0x33], 0);
  }
  for (const StickPoint& p : CLASSIC_RIGHT)
  {
    Gprb::WiiPadRead r = Rest(1);
    r.rx = p.raw_x;
    r.ry = p.raw_y;
    const auto pad = Decode(r);
    EXPECT_EQ(pad[0x32], p.pad_x) << int(p.raw_x) << "," << int(p.raw_y);
    EXPECT_EQ(pad[0x33], p.pad_y) << int(p.raw_x) << "," << int(p.raw_y);
    EXPECT_EQ(pad[0x30], 0);
    EXPECT_EQ(pad[0x31], 0);
  }
}

TEST(WiiPadDecode, ClassicTriggers)
{
  for (const auto& t : CLASSIC_TRIGGERS)
  {
    Gprb::WiiPadRead r = Rest(1);
    r.lt = t[0];
    EXPECT_EQ(Decode(r)[0x34], t[1]) << int(t[0]);
    r = Rest(1);
    r.rt = t[0];
    EXPECT_EQ(Decode(r)[0x35], t[1]) << int(t[0]);
  }
}

TEST(WiiPadDecode, NunchukStickIsHeldInsideItsCircle)
{
  for (const StickPoint& p : NUNCHUK_STICK)
  {
    Gprb::WiiPadRead r = Rest(3);
    r.lx = p.raw_x;
    r.ly = p.raw_y;
    const auto pad = Decode(r);
    EXPECT_EQ(pad[0x30], p.pad_x) << int(p.raw_x) << "," << int(p.raw_y);
    EXPECT_EQ(pad[0x31], p.pad_y) << int(p.raw_x) << "," << int(p.raw_y);
  }
}

TEST(WiiPadDecode, AWiiRemoteAloneHasNoSticks)
{
  Gprb::WiiPadRead r = Rest(2);
  r.lx = r.ly = r.rx = r.ry = r.lt = r.rt = 0xFF;
  const auto pad = Decode(r);
  for (u32 i = 0x30; i < 0x36; ++i)
    EXPECT_EQ(pad[i], 0) << i;
}
'''
src = (
    src.replace("@LEFT@", table("CLASSIC_LEFT", left))
    .replace("@RIGHT@", table("CLASSIC_RIGHT", right))
    .replace("@NUNCHUK@", table("NUNCHUK_STICK", nstick))
    .replace("@TRIGGERS@", "\n".join("    " + " ".join("{%d, %d}," % t for t in trig[i : i + 8]) for i in range(0, 32, 8)))
    .replace("@BUTTONS@", btable)
)
DEST.write_bytes(src.encode("utf-8"))
print("wrote", DEST, len(left), len(right), len(nstick), len(brows))
