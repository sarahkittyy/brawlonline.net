// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Compat stand-in for Dolphin's VideoCommon/LiveView.h (core/standalone only): the live view (the
// launcher's skin previews and thumbnails) is always a background Dolphin's, never the recomp's, so
// nothing is served here. Only what the shared sources call (GameplaySession, ReplayPlayback).

#pragma once

namespace LiveView
{
inline int Start(int, int, int)
{
  return 0;
}
inline void Stop() {}
inline int Port()
{
  return 0;
}
inline void SetHeld(bool) {}
inline void SetQuality(int) {}
inline void SetKeyColour(int) {}
}  // namespace LiveView
