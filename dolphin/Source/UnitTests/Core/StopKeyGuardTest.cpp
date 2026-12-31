// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include <gtest/gtest.h>

#include "Core/StopKeyGuard.h"

namespace
{
using Result = StopKeyGuard::Result;

// Polls every 5 ms for a second, as the hotkey thread does. Times are in ms; -1 = never pressed.
Result Play(int key_at, int start_at, int start_released_at = 2000)
{
  StopKeyGuard guard;
  const StopKeyGuard::Clock::time_point begin{};
  Result seen = Result::None;
  for (int ms = 0; ms < 1000; ms += 5)
  {
    const bool start_held = start_at >= 0 && ms >= start_at && ms < start_released_at;
    const Result result =
        guard.Update(ms == key_at, start_held, begin + std::chrono::milliseconds(ms));
    if (result == Result::None)
      continue;
    EXPECT_EQ(seen, Result::None) << "answered twice";
    seen = result;
  }
  return seen;
}
}  // namespace

TEST(StopKeyGuard, TheKeyAloneStops)
{
  EXPECT_EQ(Play(200, -1), Result::Stop);
}

TEST(StopKeyGuard, StartAloneDoesNothing)
{
  EXPECT_EQ(Play(-1, 200), Result::None);
}

TEST(StopKeyGuard, TheKeyWithStartIsTheControllers)
{
  EXPECT_EQ(Play(200, 200), Result::FromController);
  EXPECT_EQ(Play(200, 150), Result::FromController);
  EXPECT_EQ(Play(200, 150, 180), Result::FromController);
  EXPECT_EQ(Play(200, 250), Result::FromController);
}

TEST(StopKeyGuard, StartAtAnotherTimeDoesNotCount)
{
  EXPECT_EQ(Play(400, 200), Result::Stop);
  EXPECT_EQ(Play(400, 200, 250), Result::Stop);
  EXPECT_EQ(Play(200, 400), Result::Stop);
}

TEST(StopKeyGuard, TheKeyStopsAfterOneThatWasTheControllers)
{
  StopKeyGuard guard;
  const StopKeyGuard::Clock::time_point begin{};
  using std::chrono::milliseconds;
  EXPECT_EQ(guard.Update(true, true, begin), Result::FromController);
  EXPECT_EQ(guard.Update(false, false, begin + milliseconds(50)), Result::None);
  EXPECT_EQ(guard.Update(true, false, begin + milliseconds(500)), Result::None);
  EXPECT_EQ(guard.Update(false, false, begin + milliseconds(600)), Result::Stop);
}
