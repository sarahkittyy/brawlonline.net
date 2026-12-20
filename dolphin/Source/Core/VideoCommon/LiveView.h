// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The live view (the launcher's Skins tab, docs/design/skins.md §3.5): what the game shows, as
// JPEG frames over HTTP on 127.0.0.1 (multipart/x-mixed-replace, an <img>'s "motion JPEG"), so a
// page shows the running game without a window. Frames are read back by the frame dumper
// (FrameDumper.cpp) at the size FitSize gives, at most `fps` a second, only while someone watches;
// a frame that comes while the last one is still being encoded or sent is dropped (the game never
// waits for the view).

#pragma once

#include "Common/CommonTypes.h"

namespace LiveView
{
// Serves the view on a free port of 127.0.0.1 (the port; 0 when it could not listen). Frames fit
// in `width` x `height` (aspect kept). A view already served is kept (with the new size).
int Start(int width, int height, int fps);
void Stop();
// The port served (0: none).
int Port();
// Whether the frame presented now is wanted: the view is served, watched, and a frame is due.
bool WantsFrames();
// Whether the view is served and watched (the frame dumper keeps running: FrameDumper's
// IsFrameDumping, which shuts the dumper down at a frame's end when it is false).
bool Watched();
// Holds the picture (no frames taken: the watchers keep the last one) or lets it go on (a live
// preview's fighter being swapped in: core GameplaySession's PreviewSwapStart).
void SetHeld(bool held);
// The frame's size for a picture of `src_width` x `src_height` (even sizes).
void FitSize(int src_width, int src_height, int* width, int* height);
// The frames' JPEG quality (1-100, 80 unless set; above 90 without chroma subsampling, which a
// picture keyed on its background wants: the launcher's skin thumbnails).
void SetQuality(int quality);
// The background of a live preview made into a thumbnail (`"previewKey"`): the EFB is cleared to
// 0xRRGGBB after each copy instead of the game's colour, so whatever the game does not draw over
// is that colour; -1: the game's own (BPStructs' clear).
void SetKeyColour(int rgb);
int KeyColour();
// The frame dumper's thread: a frame read back (RGBA8, top-down).
void AddFrame(const u8* rgba, int width, int height, int stride);
}  // namespace LiveView
