// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/UI/SoftwareDraw.h"

#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <mutex>
#include <utility>
#include <vector>

// stb_truetype of its own (static, with the C library's malloc: ImGui's allocator counts into the
// current ImGui context, which another thread is drawing with).
#if defined(_MSC_VER)
#pragma warning(push, 0)
#elif defined(__GNUC__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wall"
#pragma GCC diagnostic ignored "-Wextra"
#pragma GCC diagnostic ignored "-Wconversion"
#pragma GCC diagnostic ignored "-Wsign-conversion"
#pragma GCC diagnostic ignored "-Wshadow"
#pragma GCC diagnostic ignored "-Wunused-function"
#endif
#include <assert.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>
// (In a namespace, as imgui_draw.cpp's: its stbrp_node is not imgui_internal.h's.)
namespace sw_stb
{
#define STBTT_STATIC
#define STB_TRUETYPE_IMPLEMENTATION
#include <imstb_truetype.h>
}  // namespace sw_stb
#if defined(_MSC_VER)
#pragma warning(pop)
#elif defined(__GNUC__)
#pragma GCC diagnostic pop
#endif

#include <imgui_internal.h>  // ImDrawListSharedData

#include "Common/FileUtil.h"

namespace BrawlOnline::UI::SoftwareDraw
{
using namespace sw_stb;

namespace
{
struct Font
{
  std::vector<unsigned char> data;
  stbtt_fontinfo info{};
  int ascent = 0;
};

std::mutex s_font_mutex;
std::shared_ptr<const Font> s_font;

std::shared_ptr<const Font> CurrentFont()
{
  std::lock_guard lk(s_font_mutex);
  return s_font;
}

// A vertex's colour (ImGui's packing: R in the low byte), 0-255 each.
struct Color
{
  float r, g, b, a;
};

Color Unpack(ImU32 c)
{
  return {static_cast<float>(c & 0xFF), static_cast<float>((c >> 8) & 0xFF),
          static_cast<float>((c >> 16) & 0xFF), static_cast<float>((c >> 24) & 0xFF)};
}

// Source over, as ImGui's pipeline blends (SRC_ALPHA, ONE_MINUS_SRC_ALPHA); `a` 0-1.
void Blend(u8* px, float r, float g, float b, float a)
{
  if (a <= 0.0f)
    return;
  a = std::min(a, 1.0f);
  const float k = 1.0f - a;
  px[0] = static_cast<u8>(std::lround(b * a + px[0] * k));
  px[1] = static_cast<u8>(std::lround(g * a + px[1] * k));
  px[2] = static_cast<u8>(std::lround(r * a + px[2] * k));
}

struct Clip
{
  int x0, y0, x1, y1;  // [x0, x1) x [y0, y1)
};

// An edge from p to q is a top or left edge (the fill rule's: a pixel centre exactly on an edge two
// triangles share is drawn once), for a triangle wound with a positive area (clockwise on screen).
bool TopLeft(const ImVec2& p, const ImVec2& q)
{
  const float dx = q.x - p.x, dy = q.y - p.y;
  return dy < 0.0f || (dy == 0.0f && dx > 0.0f);
}

float Edge(const ImVec2& p, const ImVec2& q, float x, float y)
{
  return (q.x - p.x) * (y - p.y) - (q.y - p.y) * (x - p.x);
}

void Triangle(const Target& t, const Clip& clip, const ImDrawVert* a, const ImDrawVert* b,
              const ImDrawVert* c)
{
  float area = Edge(a->pos, b->pos, c->pos.x, c->pos.y);
  if (area == 0.0f || !std::isfinite(area))
    return;
  if (area < 0.0f)
  {
    std::swap(b, c);
    area = -area;
  }
  const ImVec2 pa = a->pos, pb = b->pos, pc = c->pos;
  const int x0 = std::max(clip.x0, static_cast<int>(std::floor(std::min({pa.x, pb.x, pc.x}))));
  const int x1 = std::min(clip.x1, static_cast<int>(std::ceil(std::max({pa.x, pb.x, pc.x}))) + 1);
  const int y0 = std::max(clip.y0, static_cast<int>(std::floor(std::min({pa.y, pb.y, pc.y}))));
  const int y1 = std::min(clip.y1, static_cast<int>(std::ceil(std::max({pa.y, pb.y, pc.y}))) + 1);
  if (x0 >= x1 || y0 >= y1)
    return;
  const Color ca = Unpack(a->col), cb = Unpack(b->col), cc = Unpack(c->col);
  const bool tl_bc = TopLeft(pb, pc), tl_ca = TopLeft(pc, pa), tl_ab = TopLeft(pa, pb);
  const float inv = 1.0f / area;
  for (int y = y0; y < y1; ++y)
  {
    const float fy = y + 0.5f;
    u8* row = t.bgra + (static_cast<size_t>(y) * t.width) * 4;
    for (int x = x0; x < x1; ++x)
    {
      const float fx = x + 0.5f;
      // Each weight is its vertex's: the edge opposite it.
      const float wa = Edge(pb, pc, fx, fy);
      const float wb = Edge(pc, pa, fx, fy);
      const float wc = Edge(pa, pb, fx, fy);
      if (wa < 0.0f || wb < 0.0f || wc < 0.0f)
        continue;
      if ((wa == 0.0f && !tl_bc) || (wb == 0.0f && !tl_ca) || (wc == 0.0f && !tl_ab))
        continue;
      const float la = wa * inv, lb = wb * inv, lc = wc * inv;
      const float alpha = (ca.a * la + cb.a * lb + cc.a * lc) / 255.0f;
      Blend(row + x * 4, ca.r * la + cb.r * lb + cc.r * lc, ca.g * la + cb.g * lb + cc.g * lc,
            ca.b * la + cb.b * lb + cc.b * lc, alpha);
    }
  }
}
}  // namespace

bool SetFont(std::initializer_list<std::string> paths)
{
  for (const std::string& path : paths)
  {
    if (path.empty() || !File::Exists(path))
      continue;
    std::string bytes;
    if (!File::ReadFileToString(path, bytes) || bytes.empty())
      continue;
    auto font = std::make_shared<Font>();
    font->data.assign(bytes.begin(), bytes.end());
    const int offset = stbtt_GetFontOffsetForIndex(font->data.data(), 0);
    if (offset < 0 || !stbtt_InitFont(&font->info, font->data.data(), offset))
      continue;
    int descent = 0, line_gap = 0;
    stbtt_GetFontVMetrics(&font->info, &font->ascent, &descent, &line_gap);
    std::lock_guard lk(s_font_mutex);
    s_font = std::move(font);
    return true;
  }
  return false;
}

struct Canvas::Impl
{
  ImDrawListSharedData shared;
  ImDrawList list{&shared};
  Target target;
  Clip clip{};
};

Canvas::Canvas() : m(std::make_unique<Impl>())
{
  // As ImGui's own (its style's defaults): anti-aliased lines and fills, without the font atlas's
  // line textures (there is no atlas here).
  m->shared.InitialFlags = ImDrawListFlags_AntiAliasedLines | ImDrawListFlags_AntiAliasedFill |
                           ImDrawListFlags_AllowVtxOffset;
  m->shared.CurveTessellationTol = 1.25f;
  m->shared.SetCircleTessellationMaxError(0.30f);
  m->shared.InitialFringeScale = 1.0f;
}

Canvas::~Canvas() = default;

ImDrawList* Canvas::Begin(const Target& target, ImVec2 clip_min, ImVec2 clip_max)
{
  m->target = target;
  m->clip = Clip{std::clamp(static_cast<int>(std::floor(clip_min.x)), 0, target.width),
                 std::clamp(static_cast<int>(std::floor(clip_min.y)), 0, target.height),
                 std::clamp(static_cast<int>(std::ceil(clip_max.x)), 0, target.width),
                 std::clamp(static_cast<int>(std::ceil(clip_max.y)), 0, target.height)};
  m->shared.ClipRectFullscreen =
      ImVec4(0.0f, 0.0f, static_cast<float>(target.width), static_cast<float>(target.height));
  m->list._ResetForNewFrame();
  m->list.PushClipRect(clip_min, clip_max);
  return &m->list;
}

void Canvas::Flush()
{
  ImDrawList& dl = m->list;
  const Target& t = m->target;
  if (t.bgra)
  {
    for (const ImDrawCmd& cmd : dl.CmdBuffer)
    {
      if (cmd.UserCallback != nullptr || cmd.ElemCount == 0)
        continue;
      const Clip clip{std::max(m->clip.x0, static_cast<int>(std::floor(cmd.ClipRect.x))),
                      std::max(m->clip.y0, static_cast<int>(std::floor(cmd.ClipRect.y))),
                      std::min(m->clip.x1, static_cast<int>(std::ceil(cmd.ClipRect.z))),
                      std::min(m->clip.y1, static_cast<int>(std::ceil(cmd.ClipRect.w)))};
      if (clip.x0 >= clip.x1 || clip.y0 >= clip.y1)
        continue;
      for (unsigned int i = 0; i + 2 < cmd.ElemCount; i += 3)
      {
        const ImDrawIdx* idx = dl.IdxBuffer.Data + cmd.IdxOffset + i;
        const ImDrawVert* v = dl.VtxBuffer.Data + cmd.VtxOffset;
        Triangle(t, clip, v + idx[0], v + idx[1], v + idx[2]);
      }
    }
  }
  // Emptied, still clipped as Begin set it.
  const ImVec4 clip_rect = dl._ClipRectStack.empty() ? m->shared.ClipRectFullscreen : dl._ClipRectStack.back();
  dl._ResetForNewFrame();
  dl.PushClipRect(ImVec2(clip_rect.x, clip_rect.y), ImVec2(clip_rect.z, clip_rect.w));
}

ImVec2 Canvas::TextSize(float size, const char* text)
{
  const auto font = CurrentFont();
  if (!font || !text || size <= 0.0f)
    return ImVec2(0.0f, size);
  const float scale = stbtt_ScaleForPixelHeight(&font->info, size);
  float w = 0.0f;
  for (const char* s = text; *s; ++s)
  {
    int advance = 0, lsb = 0;
    stbtt_GetCodepointHMetrics(&font->info, static_cast<unsigned char>(*s), &advance, &lsb);
    w += advance * scale;
  }
  return ImVec2(w, size);
}

void Canvas::Text(ImVec2 pos, float size, const char* text, ImU32 color)
{
  Flush();
  const auto font = CurrentFont();
  const Target& t = m->target;
  if (!font || !t.bgra || !text || size <= 0.0f)
    return;
  const Color col = Unpack(color);
  const float scale = stbtt_ScaleForPixelHeight(&font->info, size);
  // As ImFont::RenderText: the position truncated, the baseline the ascent (rounded up) below it.
  float pen = std::trunc(pos.x);
  const int baseline = static_cast<int>(std::trunc(pos.y) + std::ceil(font->ascent * scale));
  std::vector<unsigned char> glyph;
  for (const char* s = text; *s; ++s)
  {
    const int cp = static_cast<unsigned char>(*s);
    int advance = 0, lsb = 0;
    stbtt_GetCodepointHMetrics(&font->info, cp, &advance, &lsb);
    const float origin = std::floor(pen);
    const float shift = pen - origin;
    int gx0 = 0, gy0 = 0, gx1 = 0, gy1 = 0;
    stbtt_GetCodepointBitmapBoxSubpixel(&font->info, cp, scale, scale, shift, 0.0f, &gx0, &gy0, &gx1, &gy1);
    const int gw = gx1 - gx0, gh = gy1 - gy0;
    if (gw > 0 && gh > 0)
    {
      glyph.assign(static_cast<size_t>(gw) * gh, 0);
      stbtt_MakeCodepointBitmapSubpixel(&font->info, glyph.data(), gw, gh, gw, scale, scale, shift, 0.0f, cp);
      const int left = static_cast<int>(origin) + gx0, top = baseline + gy0;
      for (int y = std::max(0, m->clip.y0 - top); y < gh && top + y < m->clip.y1; ++y)
      {
        u8* row = t.bgra + (static_cast<size_t>(top + y) * t.width) * 4;
        for (int x = std::max(0, m->clip.x0 - left); x < gw && left + x < m->clip.x1; ++x)
        {
          const u8 cover = glyph[static_cast<size_t>(y) * gw + x];
          if (cover != 0)
            Blend(row + (left + x) * 4, col.r, col.g, col.b, col.a / 255.0f * cover / 255.0f);
        }
      }
    }
    pen += advance * scale;
  }
}
}  // namespace BrawlOnline::UI::SoftwareDraw
