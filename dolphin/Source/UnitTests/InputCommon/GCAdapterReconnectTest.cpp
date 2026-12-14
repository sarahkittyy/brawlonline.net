// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include <array>
#include <chrono>
#include <optional>

#include <gtest/gtest.h>

#include "Common/CommonTypes.h"
#include "InputCommon/GCAdapter.h"
#include "InputCommon/GCPadStatus.h"

namespace
{
using namespace std::chrono_literals;

constexpr int PORT = 0;

// An adapter payload with a wired controller in port 1 (stick and C-stick as given) or none.
std::array<u8, 37> Payload(std::optional<std::array<u8, 4>> sticks, u8 l = 0, u8 r = 0)
{
  std::array<u8, 37> data{};
  data[0] = 0x21;  // LIBUSB_DT_HID
  if (sticks)
  {
    u8* const ch = &data[1 + 9 * PORT];
    ch[0] = 0x14;  // wired, power cable in
    ch[3] = (*sticks)[0];
    ch[4] = (*sticks)[1];
    ch[5] = (*sticks)[2];
    ch[6] = (*sticks)[3];
    ch[7] = l;
    ch[8] = r;
  }
  return data;
}

void Send(const std::array<u8, 37>& data, Clock::time_point t)
{
  GCAdapter::ProcessPayloadForTest(data.data(), data.size(), t);
}

void ExpectSticks(const GCPadStatus& o, u8 x, u8 y, u8 cx, u8 cy)
{
  EXPECT_EQ(o.stickX, x);
  EXPECT_EQ(o.stickY, y);
  EXPECT_EQ(o.substickX, cx);
  EXPECT_EQ(o.substickY, cy);
}
}  // namespace

// Bug report #689: a controller back 8 ms after it dropped out came back with the stick held 30 to
// the right (under the held-stick check's 32), and that state was the origin from then on: the
// stick at rest read as held left. Back that soon, it keeps the origin it had.
TEST(GCAdapterReconnect, AControllerBackWithinASecondKeepsItsOrigin)
{
  const Clock::time_point t0 = Clock::now();
  Send(Payload(std::nullopt), t0);
  Send(Payload(std::array<u8, 4>{127, 127, 128, 127}, 1, 5), t0 + 10ms);
  ASSERT_TRUE(GCAdapter::Origin(PORT));
  ExpectSticks(*GCAdapter::Origin(PORT), 127, 127, 128, 127);

  Send(Payload(std::array<u8, 4>{157, 128, 128, 127}), t0 + 1000ms);
  Send(Payload(std::nullopt), t0 + 1008ms);
  EXPECT_FALSE(GCAdapter::Origin(PORT));
  Send(Payload(std::array<u8, 4>{157, 128, 128, 127}, 0, 3), t0 + 1016ms);
  ASSERT_TRUE(GCAdapter::Origin(PORT));
  const GCPadStatus kept = *GCAdapter::Origin(PORT);
  ExpectSticks(kept, 127, 127, 128, 127);
  EXPECT_EQ(kept.triggerLeft, 1);
  EXPECT_EQ(kept.triggerRight, 5);
  // The game is still told to read the origin again (Input, with no adapter here, can't show it).
  EXPECT_TRUE(kept.button & PAD_GET_ORIGIN);

  // Gone longer: a controller plugged in anew, its first state the origin (sticks under the
  // held-stick check as they are).
  Send(Payload(std::nullopt), t0 + 2000ms);
  Send(Payload(std::array<u8, 4>{130, 124, 127, 127}, 2, 2), t0 + 3500ms);
  ASSERT_TRUE(GCAdapter::Origin(PORT));
  ExpectSticks(*GCAdapter::Origin(PORT), 130, 124, 127, 127);
  EXPECT_EQ(GCAdapter::Origin(PORT)->triggerRight, 2);

  // A stick held far off on a new connection still rests at the centre.
  Send(Payload(std::nullopt), t0 + 4000ms);
  Send(Payload(std::array<u8, 4>{234, 127, 127, 127}), t0 + 5500ms);
  ASSERT_TRUE(GCAdapter::Origin(PORT));
  ExpectSticks(*GCAdapter::Origin(PORT), GCPadStatus::MAIN_STICK_CENTER_X, 127, 127, 127);

  Send(Payload(std::nullopt), t0 + 6000ms);
}
