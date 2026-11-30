// Copyright 2026 brawlonline.net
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
constexpr StickPoint CLASSIC_LEFT[] = {
    {0, 0, 186, 186}, {0, 12, 186, 186}, {0, 13, 185, 186}, {0, 28, 157, 255}, {0, 32, 156, 0}, {0, 36, 157, 1},
    {0, 51, 185, 70}, {0, 52, 186, 70}, {0, 63, 186, 70}, {12, 0, 186, 186}, {12, 12, 186, 186}, {12, 13, 185, 186},
    {12, 28, 157, 255}, {12, 32, 156, 0}, {12, 36, 157, 1}, {12, 51, 185, 70}, {12, 52, 186, 70}, {12, 63, 186, 70},
    {13, 0, 186, 185}, {13, 12, 186, 185}, {13, 13, 186, 186}, {13, 28, 158, 255}, {13, 32, 158, 0}, {13, 36, 158, 1},
    {13, 51, 186, 70}, {13, 52, 186, 71}, {13, 63, 186, 71}, {28, 0, 255, 157}, {28, 12, 255, 157}, {28, 13, 255, 158},
    {28, 28, 255, 255}, {28, 32, 255, 0}, {28, 36, 255, 1}, {28, 51, 255, 98}, {28, 52, 255, 99}, {28, 63, 255, 99},
    {32, 0, 0, 156}, {32, 12, 0, 156}, {32, 13, 0, 158}, {32, 28, 0, 255}, {32, 32, 0, 0}, {32, 36, 0, 1},
    {32, 51, 0, 98}, {32, 52, 0, 100}, {32, 63, 0, 100}, {36, 0, 1, 157}, {36, 12, 1, 157}, {36, 13, 1, 158},
    {36, 28, 1, 255}, {36, 32, 1, 0}, {36, 36, 1, 1}, {36, 51, 1, 98}, {36, 52, 1, 99}, {36, 63, 1, 99},
    {51, 0, 70, 185}, {51, 12, 70, 185}, {51, 13, 70, 186}, {51, 28, 98, 255}, {51, 32, 98, 0}, {51, 36, 98, 1},
    {51, 51, 70, 70}, {51, 52, 70, 71}, {51, 63, 70, 71}, {52, 0, 70, 186}, {52, 12, 70, 186}, {52, 13, 71, 186},
    {52, 28, 99, 255}, {52, 32, 100, 0}, {52, 36, 99, 1}, {52, 51, 71, 70}, {52, 52, 70, 70}, {52, 63, 70, 70},
    {63, 0, 70, 186}, {63, 12, 70, 186}, {63, 13, 71, 186}, {63, 28, 99, 255}, {63, 32, 100, 0}, {63, 36, 99, 1},
    {63, 51, 71, 70}, {63, 52, 70, 70}, {63, 63, 70, 70},
};

// Its right stick (5 bits an axis, rest 16).
constexpr StickPoint CLASSIC_RIGHT[] = {
    {0, 0, 186, 186}, {0, 6, 186, 186}, {0, 7, 183, 189}, {0, 14, 157, 255}, {0, 16, 156, 0}, {0, 18, 157, 1},
    {0, 25, 183, 67}, {0, 26, 186, 70}, {0, 31, 186, 70}, {6, 0, 186, 186}, {6, 6, 186, 186}, {6, 7, 183, 189},
    {6, 14, 157, 255}, {6, 16, 156, 0}, {6, 18, 157, 1}, {6, 25, 183, 67}, {6, 26, 186, 70}, {6, 31, 186, 70},
    {7, 0, 189, 183}, {7, 6, 189, 183}, {7, 7, 186, 186}, {7, 14, 165, 255}, {7, 16, 165, 0}, {7, 18, 165, 1},
    {7, 25, 186, 70}, {7, 26, 189, 73}, {7, 31, 189, 73}, {14, 0, 255, 157}, {14, 6, 255, 157}, {14, 7, 255, 165},
    {14, 14, 255, 255}, {14, 16, 255, 0}, {14, 18, 255, 1}, {14, 25, 255, 91}, {14, 26, 255, 99}, {14, 31, 255, 99},
    {16, 0, 0, 156}, {16, 6, 0, 156}, {16, 7, 0, 165}, {16, 14, 0, 255}, {16, 16, 0, 0}, {16, 18, 0, 1},
    {16, 25, 0, 91}, {16, 26, 0, 100}, {16, 31, 0, 100}, {18, 0, 1, 157}, {18, 6, 1, 157}, {18, 7, 1, 165},
    {18, 14, 1, 255}, {18, 16, 1, 0}, {18, 18, 1, 1}, {18, 25, 1, 91}, {18, 26, 1, 99}, {18, 31, 1, 99},
    {25, 0, 67, 183}, {25, 6, 67, 183}, {25, 7, 70, 186}, {25, 14, 91, 255}, {25, 16, 91, 0}, {25, 18, 91, 1},
    {25, 25, 70, 70}, {25, 26, 67, 73}, {25, 31, 67, 73}, {26, 0, 70, 186}, {26, 6, 70, 186}, {26, 7, 73, 189},
    {26, 14, 99, 255}, {26, 16, 100, 0}, {26, 18, 99, 1}, {26, 25, 73, 67}, {26, 26, 70, 70}, {26, 31, 70, 70},
    {31, 0, 70, 186}, {31, 6, 70, 186}, {31, 7, 73, 189}, {31, 14, 99, 255}, {31, 16, 100, 0}, {31, 18, 99, 1},
    {31, 25, 73, 67}, {31, 26, 70, 70}, {31, 31, 70, 70},
};

// A Nunchuk's stick (8 bits an axis, rest 128).
constexpr StickPoint NUNCHUK_STICK[] = {
    {0, 0, 169, 169}, {0, 27, 157, 181}, {0, 60, 156, 202}, {0, 99, 156, 235}, {0, 126, 156, 0}, {0, 129, 156, 0},
    {0, 156, 156, 21}, {0, 201, 156, 57}, {0, 255, 169, 87}, {27, 0, 181, 157}, {27, 27, 169, 169}, {27, 60, 156, 194},
    {27, 99, 156, 234}, {27, 126, 156, 0}, {27, 129, 156, 0}, {27, 156, 156, 21}, {27, 201, 156, 68}, {27, 255, 181, 99},
    {60, 0, 202, 156}, {60, 27, 194, 156}, {60, 60, 194, 194}, {60, 99, 194, 234}, {60, 126, 194, 0}, {60, 129, 194, 0},
    {60, 156, 194, 21}, {60, 201, 194, 68}, {60, 255, 202, 100}, {99, 0, 235, 156}, {99, 27, 234, 156}, {99, 60, 234, 194},
    {99, 99, 234, 234}, {99, 126, 234, 0}, {99, 129, 234, 0}, {99, 156, 234, 21}, {99, 201, 234, 68}, {99, 255, 235, 100},
    {126, 0, 0, 156}, {126, 27, 0, 156}, {126, 60, 0, 194}, {126, 99, 0, 234}, {126, 126, 0, 0}, {126, 129, 0, 0},
    {126, 156, 0, 21}, {126, 201, 0, 68}, {126, 255, 0, 100}, {129, 0, 0, 156}, {129, 27, 0, 156}, {129, 60, 0, 194},
    {129, 99, 0, 234}, {129, 126, 0, 0}, {129, 129, 0, 0}, {129, 156, 0, 21}, {129, 201, 0, 68}, {129, 255, 0, 100},
    {156, 0, 21, 156}, {156, 27, 21, 156}, {156, 60, 21, 194}, {156, 99, 21, 234}, {156, 126, 21, 0}, {156, 129, 21, 0},
    {156, 156, 21, 21}, {156, 201, 21, 68}, {156, 255, 21, 100}, {201, 0, 57, 156}, {201, 27, 68, 156}, {201, 60, 68, 194},
    {201, 99, 68, 234}, {201, 126, 68, 0}, {201, 129, 68, 0}, {201, 156, 68, 21}, {201, 201, 68, 68}, {201, 255, 57, 100},
    {255, 0, 87, 169}, {255, 27, 99, 181}, {255, 60, 100, 202}, {255, 99, 100, 235}, {255, 126, 100, 0}, {255, 129, 100, 0},
    {255, 156, 100, 21}, {255, 201, 100, 57}, {255, 255, 87, 87},
};

// A Classic Controller's analog triggers (5 bits): {report, pad}.
constexpr u8 CLASSIC_TRIGGERS[][2] = {
    {0, 0}, {1, 0}, {2, 0}, {3, 0}, {4, 3}, {5, 17}, {6, 30}, {7, 44},
    {8, 57}, {9, 71}, {10, 85}, {11, 98}, {12, 112}, {13, 125}, {14, 139}, {15, 153},
    {16, 166}, {17, 180}, {18, 193}, {19, 207}, {20, 221}, {21, 234}, {22, 248}, {23, 255},
    {24, 255}, {25, 255}, {26, 255}, {27, 255}, {28, 255}, {29, 255}, {30, 255}, {31, 255},
};

struct ButtonPoint
{
  u8 type;
  u16 buttons, ext_buttons;
  u32 word;
};
constexpr ButtonPoint BUTTONS[] = {
    {1, 0x0800, 0x0000, 0x00000000},  // wiimote:Buttons/A
    {1, 0x0400, 0x0000, 0x00000000},  // wiimote:Buttons/B
    {1, 0x0200, 0x0000, 0x00000000},  // wiimote:Buttons/1
    {1, 0x0100, 0x0000, 0x00000000},  // wiimote:Buttons/2
    {1, 0x0008, 0x0000, 0x00000000},  // wiimote:D-Pad/Up
    {1, 0x0004, 0x0000, 0x00000000},  // wiimote:D-Pad/Down
    {1, 0x0001, 0x0000, 0x00000000},  // wiimote:D-Pad/Left
    {1, 0x0002, 0x0000, 0x00000000},  // wiimote:D-Pad/Right
    {1, 0x0000, 0x1000, 0x00000100},  // classic:Buttons/A
    {1, 0x0000, 0x4000, 0x00000200},  // classic:Buttons/B
    {1, 0x0000, 0x0800, 0x00000400},  // classic:Buttons/X
    {1, 0x0000, 0x2000, 0x00000800},  // classic:Buttons/Y
    {1, 0x0000, 0x8000, 0x00004010},  // classic:Buttons/ZL
    {1, 0x0000, 0x0400, 0x00008010},  // classic:Buttons/ZR
    {1, 0x0000, 0x0020, 0x00000040},  // classic:Triggers/L
    {1, 0x0000, 0x0002, 0x00000020},  // classic:Triggers/R
    {1, 0x0000, 0x0100, 0x00000008},  // classic:D-Pad/Up
    {1, 0x0000, 0x0040, 0x00000004},  // classic:D-Pad/Down
    {1, 0x0000, 0x0200, 0x00000001},  // classic:D-Pad/Left
    {1, 0x0000, 0x0080, 0x00000002},  // classic:D-Pad/Right
    {2, 0x0800, 0x0000, 0x00200000},  // wiimote:Buttons/A
    {2, 0x0400, 0x0000, 0x00400040},  // wiimote:Buttons/B
    {2, 0x0200, 0x0000, 0x00010200},  // wiimote:Buttons/1
    {2, 0x0100, 0x0000, 0x00020100},  // wiimote:Buttons/2
    {2, 0x0008, 0x0000, 0x00000001},  // wiimote:D-Pad/Up
    {2, 0x0004, 0x0000, 0x00000002},  // wiimote:D-Pad/Down
    {2, 0x0001, 0x0000, 0x00000004},  // wiimote:D-Pad/Left
    {2, 0x0002, 0x0000, 0x00000008},  // wiimote:D-Pad/Right
    {3, 0x0800, 0x0000, 0x00200100},  // wiimote:Buttons/A
    {3, 0x0400, 0x0000, 0x00400200},  // wiimote:Buttons/B
    {3, 0x0200, 0x0000, 0x00010000},  // wiimote:Buttons/1
    {3, 0x0100, 0x0000, 0x00020000},  // wiimote:Buttons/2
    {3, 0x0008, 0x0000, 0x00000008},  // wiimote:D-Pad/Up
    {3, 0x0004, 0x0000, 0x00000004},  // wiimote:D-Pad/Down
    {3, 0x0001, 0x0000, 0x00000001},  // wiimote:D-Pad/Left
    {3, 0x0002, 0x0000, 0x00000002},  // wiimote:D-Pad/Right
    {3, 0x0000, 0x0002, 0x00040400},  // nunchuk:Buttons/C
    {3, 0x0000, 0x0001, 0x00000010},  // nunchuk:Buttons/Z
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
