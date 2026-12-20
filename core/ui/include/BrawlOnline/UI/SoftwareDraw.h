// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// ImGui drawing into a picture in memory, without the GPU or an ImGui context (any thread): what a
// rendered replay video shows over the game (the input display, InputDisplayUI.h DrawOnFrame;
// Dolphin's Rollback/ClipRecorder.h). Shapes are drawn into an ImDrawList as on screen and its
// triangles filled here, each pixel by its centre, with the vertex colours ImGui gives them (its
// anti-aliased edges included), blended as the GPU blends them. Text is the font file's glyphs
// (stb_truetype, as Dolphin's ImGui), placed as ImDrawList::AddText places them. Untextured: a
// draw list's textured triangles are drawn in their vertex colours.

#pragma once

#include <initializer_list>
#include <memory>
#include <string>

#include <imgui.h>

#include "Common/CommonTypes.h"

namespace BrawlOnline::UI::SoftwareDraw
{
// A 32-bit picture, B G R A bytes per pixel, rows top-down `width` pixels apart. Its alpha is left
// as it is.
struct Target
{
  u8* bgra = nullptr;
  int width = 0;
  int height = 0;
};

// The font text is drawn in (a TrueType file): the first that can be read of `paths` (empty ones
// skipped). False when none could.
bool SetFont(std::initializer_list<std::string> paths);

class Canvas
{
public:
  Canvas();
  ~Canvas();
  Canvas(const Canvas&) = delete;
  Canvas& operator=(const Canvas&) = delete;

  // A new picture: the draw list to draw into (empty, clipped to `clip` within the target).
  ImDrawList* Begin(const Target& target, ImVec2 clip_min, ImVec2 clip_max);
  // Draws `text` (SetFont's) `size` pixels high with its box's top-left at `pos`, after what is in
  // the draw list so far.
  void Text(ImVec2 pos, float size, const char* text, ImU32 color);
  // The text's box (as ImFont::CalcTextSizeA): its advance and `size`.
  static ImVec2 TextSize(float size, const char* text);
  // Draws what is in the draw list (Text calls it first).
  void Flush();

private:
  struct Impl;
  std::unique_ptr<Impl> m;
};
}  // namespace BrawlOnline::UI::SoftwareDraw
