// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#pragma once

#include <chrono>
#include <optional>

// Programs that turn a controller into a keyboard (Steam's desktop layout) press Esc for Start. Esc
// is the Stop hotkey, so Start on the character select closed the game (bug report #1204). An Esc
// that goes down together with a controller's own Start comes from such a program, and is not a
// request to stop. Either of the two can be seen first, so the key waits WINDOW before it counts.
class StopKeyGuard
{
public:
  using Clock = std::chrono::steady_clock;
  static constexpr std::chrono::milliseconds WINDOW{100};

  enum class Result
  {
    None,
    Stop,
    FromController,
  };

  // `key_pressed`: the key went down since the last call. `start_held`: a controller's Start is down.
  Result Update(bool key_pressed, bool start_held, Clock::time_point now)
  {
    if (start_held && !m_start_held)
      m_start_pressed_at = now;
    m_start_held = start_held;

    if (key_pressed && !m_key_pressed_at)
      m_key_pressed_at = now;
    if (!m_key_pressed_at)
      return Result::None;

    if (m_start_pressed_at && *m_key_pressed_at - *m_start_pressed_at <= WINDOW)
    {
      m_key_pressed_at.reset();
      return Result::FromController;
    }
    if (now - *m_key_pressed_at < WINDOW)
      return Result::None;

    m_key_pressed_at.reset();
    return Result::Stop;
  }

  void Reset() { *this = {}; }

private:
  bool m_start_held = false;
  std::optional<Clock::time_point> m_start_pressed_at;
  std::optional<Clock::time_point> m_key_pressed_at;
};
