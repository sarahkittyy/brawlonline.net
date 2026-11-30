// Copyright 2026 brawlonline.net
// SPDX-License-Identifier: GPL-2.0-or-later

// core/standalone's Wii controllers for the host decode (Gprb::WiiSource): none yet.
// The engine's own Wii Remote code makes the game's pads (EmissaryRecomp: its KPAD stand-in from
// SDL's Wii driver), and a session's local input is the pad thread's pass, as before.

#include "BrawlOnline/Rollback/GameplayRollback.h"

namespace Gprb::WiiSource
{
std::optional<WiiPadRead> Read(int)
{
  return std::nullopt;
}

void KeepPast(int)
{
}

std::optional<WiiPadRead> ReadAt(int, Clock::time_point)
{
  return std::nullopt;
}
}  // namespace Gprb::WiiSource
