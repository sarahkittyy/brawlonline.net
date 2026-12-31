// Copyright 2009 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/UI/OnScreenDisplay.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <map>
#include <memory>
#include <mutex>
#include <string>

#include <fmt/format.h>
#include <imgui.h>

#include "BrawlOnline/Online/GameSwitchKept.h"
#include "BrawlOnline/UI/Hooks.h"
#include "Common/CommonTypes.h"
#include "Common/Timer.h"

namespace OSD
{
constexpr float LEFT_MARGIN = 8.0f;          // Pixels to the left of OSD messages (as the FPS box).
constexpr float TOP_MARGIN = 10.0f;          // Pixels above the first OSD message.
constexpr float WINDOW_PADDING = 4.0f;       // Pixels between subsequent OSD messages.
constexpr float MESSAGE_FADE_TIME = 1000.f;  // Ms to fade OSD messages at the end of their life.
constexpr float MESSAGE_DROP_TIME = 5000.f;  // Ms to drop OSD messages that has yet to ever render.

static std::atomic<int> s_obscured_pixels_left = 0;
static std::atomic<int> s_obscured_pixels_top = 0;

struct Message
{
  Message() = default;
  Message(std::string text_, u32 duration_, u32 color_, const void* icon_ = nullptr)
      : text(std::move(text_)), duration(duration_), color(color_), icon(icon_)
  {
    timer.Start();
  }
  s64 TimeRemaining() const { return duration - timer.ElapsedMs(); }
  std::string text;
  Common::Timer timer;
  u32 duration = 0;
  bool ever_drawn = false;
  bool should_discard = false;
  u32 color = 0;
  const void* icon;
  std::unique_ptr<BrawlOnline::UI::IconTexture> texture;
};
static std::multimap<MessageType, Message> s_messages;
static std::mutex s_messages_mutex;

static ImVec4 ARGBToImVec4(const u32 argb)
{
  return ImVec4(static_cast<float>((argb >> 16) & 0xFF) / 255.0f,
                static_cast<float>((argb >> 8) & 0xFF) / 255.0f,
                static_cast<float>((argb >> 0) & 0xFF) / 255.0f,
                static_cast<float>((argb >> 24) & 0xFF) / 255.0f);
}

// `pivot`: the point of the message's box at `position` ((0, 0) its top-left corner, (1, 1) its
// bottom-right).
static float DrawMessage(int index, Message& msg, const ImVec2& position, int time_left,
                         const ImVec2& pivot = ImVec2(0.0f, 0.0f))
{
  // We have to provide a window name, and these shouldn't be duplicated.
  // So instead, we generate a name based on the number of messages drawn.
  const std::string window_name = fmt::format("osd_{}", index);

  // The size must be reset, otherwise the length of old messages could influence new ones.
  ImGui::SetNextWindowPos(position, ImGuiCond_Always, pivot);
  ImGui::SetNextWindowSize(ImVec2(0.0f, 0.0f));

  // Gradually fade old messages away (except in their first frame)
  const float fade_time = std::max(std::min(MESSAGE_FADE_TIME, (float)msg.duration), 1.f);
  const float alpha = std::clamp(time_left / fade_time, 0.f, 1.f);
  ImGui::PushStyleVar(ImGuiStyleVar_Alpha, msg.ever_drawn ? alpha : 1.0);

  float window_height = 0.0f;
  if (ImGui::Begin(window_name.c_str(), nullptr,
                   ImGuiWindowFlags_NoTitleBar | ImGuiWindowFlags_NoInputs |
                       ImGuiWindowFlags_NoMove | ImGuiWindowFlags_NoSavedSettings |
                       ImGuiWindowFlags_NoScrollbar | ImGuiWindowFlags_NoNav |
                       ImGuiWindowFlags_AlwaysAutoResize | ImGuiWindowFlags_NoFocusOnAppearing))
  {
    if (msg.icon)
    {
      if (!msg.texture)
      {
        const auto& make_icon = BrawlOnline::UI::GetHooks().make_icon;
        if (make_icon)
          msg.texture = make_icon(msg.icon);
        // don't try again next time
        if (!msg.texture)
          msg.icon = nullptr;
      }

      if (msg.texture)
      {
        ImGui::Image(static_cast<ImTextureID>(msg.texture->Id()),
                     ImVec2(msg.texture->Width(), msg.texture->Height()));
        ImGui::SameLine();
      }
    }

    // Use %s in case message contains %.
    if (msg.text.size() > 0)
      ImGui::TextColored(ARGBToImVec4(msg.color), "%s", msg.text.c_str());
    window_height =
        ImGui::GetWindowSize().y + (WINDOW_PADDING * ImGui::GetIO().DisplayFramebufferScale.y);
  }

  ImGui::End();
  ImGui::PopStyleVar();

  msg.ever_drawn = true;

  return window_height;
}

void AddTypedMessage(MessageType type, std::string message, u32 ms, u32 argb, const void* icon)
{
  if (const auto& added = BrawlOnline::UI::GetHooks().message_added)
    added(message, ms, argb);

  std::lock_guard lock{s_messages_mutex};

  // A message may hold a reference to a texture that can only be destroyed on the video thread, so
  // only mark the old typed message (if any) for removal. It will be discarded on the next call to
  // DrawMessages().
  auto range = s_messages.equal_range(type);
  for (auto it = range.first; it != range.second; ++it)
    it->second.should_discard = true;

  s_messages.emplace(type, Message(std::move(message), ms, argb, icon));
}

void AddMessage(std::string message, u32 ms, u32 argb, const void* icon)
{
  if (const auto& added = BrawlOnline::UI::GetHooks().message_added)
    added(message, ms, argb);

  std::lock_guard lock{s_messages_mutex};
  s_messages.emplace(MessageType::Typeless, Message(std::move(message), ms, argb, icon));
}

std::vector<std::string> GetMessageTexts()
{
  std::lock_guard lock{s_messages_mutex};
  std::vector<std::string> texts;
  for (const auto& [type, msg] : s_messages)
  {
    if (!msg.should_discard && msg.TimeRemaining() > 0)
      texts.push_back(msg.text);
  }
  return texts;
}

void DrawMessages(float min_top)
{
  const auto& show_messages = BrawlOnline::UI::GetHooks().show_messages;
  const bool draw_messages = !show_messages || show_messages();
  const ImVec2 scale = ImGui::GetIO().DisplayFramebufferScale;
  // P+ change: the FPS box is in the top-left corner, so the messages go under it, as in Slippi.
  const float current_x = LEFT_MARGIN * scale.x + s_obscured_pixels_left;
  float current_y = TOP_MARGIN * scale.y + s_obscured_pixels_top;
  if (min_top > 0.0f)
    current_y = std::max(current_y, min_top + WINDOW_PADDING * scale.y);
  int index = 0;

  std::lock_guard lock{s_messages_mutex};

  for (auto it = s_messages.begin(); it != s_messages.end();)
  {
    const MessageType type = it->first;
    Message& msg = it->second;
    if (msg.should_discard)
    {
      it = s_messages.erase(it);
      continue;
    }

    const s64 time_left = msg.TimeRemaining();

    // Make sure we draw them at least once if they were printed with 0ms,
    // unless enough time has expired, in that case, we drop them
    if (time_left <= 0 && (msg.ever_drawn || -time_left >= MESSAGE_DROP_TIME))
    {
      it = s_messages.erase(it);
      continue;
    }
    else
    {
      ++it;
    }

    // Why the game stands still (MatchStartWait) goes in the bottom-right corner: the chat window,
    // open by default, covers the top-left one where the others go.
    if (draw_messages && type == MessageType::MatchStartWait)
    {
      const ImVec2 size = ImGui::GetIO().DisplaySize;
      DrawMessage(index++, msg,
                  ImVec2(size.x - LEFT_MARGIN * scale.x, size.y - TOP_MARGIN * scale.y),
                  time_left, ImVec2(1.0f, 1.0f));
    }
    else if (draw_messages)
      current_y += DrawMessage(index++, msg, ImVec2(current_x, current_y), time_left);
  }
}

namespace
{
// ---- A game switch's card (docs/design/game-switch.md §4.8) ----
ImFont* s_card_font = nullptr;
std::mutex s_card_images_mutex;
// The pictures drawn so far, by file (the launcher names each by its content); null: unreadable.
std::map<std::string, std::unique_ptr<BrawlOnline::UI::IconTexture>> s_card_images;

const BrawlOnline::UI::IconTexture* CardImage(const std::string& path)
{
  if (path.empty())
    return nullptr;
  std::lock_guard lock{s_card_images_mutex};
  auto it = s_card_images.find(path);
  if (it == s_card_images.end())
  {
    const auto& make = BrawlOnline::UI::GetHooks().make_image;
    it = s_card_images.emplace(path, make ? make(path) : nullptr).first;
  }
  return it->second.get();
}

struct Rgb
{
  float r, g, b;
};

Rgb Mix(Rgb a, Rgb b, float t)
{
  return {a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t};
}

Rgb Scaled(Rgb c, float k)
{
  return {c.r * k, c.g * k, c.b * k};
}

ImU32 Col(Rgb c, float a)
{
  const auto byte = [](float v) { return static_cast<int>(std::clamp(v, 0.0f, 1.0f) * 255.0f + 0.5f); };
  return IM_COL32(byte(c.r), byte(c.g), byte(c.b), byte(a));
}

float EaseOut(float t)
{
  t = std::clamp(t, 0.0f, 1.0f);
  return 1.0f - (1.0f - t) * (1.0f - t) * (1.0f - t);
}

float EaseIn(float t)
{
  t = std::clamp(t, 0.0f, 1.0f);
  return t * t * t;
}

// A filled quad with a colour at each corner (a, b, c, d in order around it).
void Quad(ImDrawList* dl, ImVec2 a, ImVec2 b, ImVec2 c, ImVec2 d, ImU32 ca, ImU32 cb, ImU32 cc, ImU32 cd)
{
  const ImVec2 uv = ImGui::GetFontTexUvWhitePixel();
  dl->PrimReserve(6, 4);
  const auto base = static_cast<ImDrawIdx>(dl->_VtxCurrentIdx);
  dl->PrimWriteIdx(base);
  dl->PrimWriteIdx(static_cast<ImDrawIdx>(base + 1));
  dl->PrimWriteIdx(static_cast<ImDrawIdx>(base + 2));
  dl->PrimWriteIdx(base);
  dl->PrimWriteIdx(static_cast<ImDrawIdx>(base + 2));
  dl->PrimWriteIdx(static_cast<ImDrawIdx>(base + 3));
  dl->PrimWriteVtx(a, uv, ca);
  dl->PrimWriteVtx(b, uv, cb);
  dl->PrimWriteVtx(c, uv, cc);
  dl->PrimWriteVtx(d, uv, cd);
}

// A soft round glow: `inner` at the centre fading to nothing at the ellipse's edge.
void Glow(ImDrawList* dl, ImVec2 c, ImVec2 radius, ImU32 inner)
{
  constexpr int SEGMENTS = 40;
  const ImVec2 uv = ImGui::GetFontTexUvWhitePixel();
  const ImU32 outer = inner & ~IM_COL32_A_MASK;
  dl->PrimReserve(SEGMENTS * 3, SEGMENTS + 1);
  const auto base = static_cast<ImDrawIdx>(dl->_VtxCurrentIdx);
  dl->PrimWriteVtx(c, uv, inner);
  for (int i = 0; i < SEGMENTS; ++i)
  {
    const float a = 6.2831853f * static_cast<float>(i) / SEGMENTS;
    dl->PrimWriteVtx(ImVec2(c.x + std::cos(a) * radius.x, c.y + std::sin(a) * radius.y), uv, outer);
    dl->PrimWriteIdx(base);
    dl->PrimWriteIdx(static_cast<ImDrawIdx>(base + 1 + i));
    dl->PrimWriteIdx(static_cast<ImDrawIdx>(base + 1 + (i + 1) % SEGMENTS));
  }
}

// An image turned by `angle` (radians) about its centre `c`, `size` before the turn.
void TurnedImage(ImDrawList* dl, ImTextureID tex, ImVec2 c, ImVec2 size, float angle, ImU32 tint)
{
  const float cs = std::cos(angle), sn = std::sin(angle);
  const auto at = [&](float x, float y) { return ImVec2(c.x + x * cs - y * sn, c.y + x * sn + y * cs); };
  const float hx = size.x * 0.5f, hy = size.y * 0.5f;
  dl->AddImageQuad(tex, at(-hx, -hy), at(hx, -hy), at(hx, hy), at(-hx, hy), ImVec2(0, 0), ImVec2(1, 0),
                   ImVec2(1, 1), ImVec2(0, 1), tint);
}
}  // namespace

void SetCardFont(ImFont* font)
{
  s_card_font = font;
}

// The card: the screen goes dark in the game's colour while a banner across it (the game's
// picture on it, its name in the corner) swipes in from the left in CARD_IN_MS, a stripe above it
// running ahead and one below trailing. While the new game loads a light runs along the banner
// now and then. When the new game shows its character select (its plugin plays the confirm sound
// then) the picture slams: a pop that settles with a shake. A moment later the banner swipes on
// out to the right in CARD_OUT_MS, the stripes the other way round, and the dark goes with it.
void DrawGameSwitchCard()
{
  const Online::GameSwitchKept::Card card = Online::GameSwitchKept::GetCard();
  if (card.alpha <= 0.0f && card.out <= 0.0f)
    return;
  ImDrawList* dl = ImGui::GetForegroundDrawList();
  const ImVec2 size = ImGui::GetIO().DisplaySize;
  const float W = size.x, H = size.y;
  if (W <= 0.0f || H <= 0.0f)
    return;

  const Rgb game = card.has_color ? Rgb{static_cast<float>((card.color >> 16) & 0xFF) / 255.0f,
                                        static_cast<float>((card.color >> 8) & 0xFF) / 255.0f,
                                        static_cast<float>(card.color & 0xFF) / 255.0f} :
                                    Rgb{0.24f, 0.29f, 0.42f};
  const Rgb black{0, 0, 0}, white{1, 1, 1};
  const Rgb bright = Mix(game, white, 0.30f);

  // The dark: in with the banner, out with it.
  const float dark = std::min(1.0f, card.in * 1.6f) * (1.0f - EaseIn(card.out));
  dl->AddRectFilled(ImVec2(0, 0), size, Col(Mix(black, game, 0.05f), dark));
  Glow(dl, ImVec2(W * 0.5f, H * 0.5f), ImVec2(W * 0.75f, H * 0.95f), Col(Mix(black, game, 0.16f), dark));

  // The banner: across the screen, rising to the right; its ends cut on the slant.
  const float cy = H * 0.5f, half = H * 0.165f, slope = -0.09f, cut = H * 0.22f;
  const float travel = W + 2.0f * cut + H * 0.1f;
  const auto shift = [&](float in, float out) {
    return -travel * (1.0f - EaseOut(in)) + travel * EaseIn(out);
  };
  const auto edge = [&](float x, float dy) { return cy + dy + slope * (x - W * 0.5f); };
  // A slanted strip from y offset `top` to `bottom` off the centre line, `x` along.
  const auto strip = [&](float x, float top, float bottom, ImU32 ct, ImU32 cb) {
    const float l = -cut + x, r = W + cut + x;
    const float lean = (bottom - top) / (2.0f * half) * cut;
    Quad(dl, ImVec2(l + lean, edge(l + lean, top)), ImVec2(r, edge(r, top)),
         ImVec2(r - lean, edge(r - lean, bottom)), ImVec2(l, edge(l, bottom)), ct, ct, cb, cb);
  };
  const float band_x = shift(card.in, card.out);
  const float stripe = H * 0.011f, gap = H * 0.014f;
  strip(shift(std::min(1.0f, card.in * 1.35f), card.out * 0.8f), -half - gap - stripe, -half - gap,
        Col(bright, 1.0f), Col(game, 1.0f));
  strip(shift(card.in * 0.85f, std::min(1.0f, card.out * 1.3f)), half + gap, half + gap + stripe,
        Col(game, 1.0f), Col(Scaled(game, 0.7f), 1.0f));
  strip(band_x, -half, half, Col(Scaled(game, 0.42f), 0.97f), Col(Scaled(game, 0.2f), 0.97f));
  // Its edge: a thin light line along the top.
  strip(band_x, -half, -half + H * 0.004f, Col(bright, 0.9f), Col(bright, 0.0f));

  // A light along the banner while it waits (every 1.6 s, after it is in).
  if (card.out <= 0.0f && card.held > 0.4f)
  {
    const float t = std::fmod(card.held - 0.4f, 1.6f) / 0.9f;
    if (t < 1.0f)
    {
      const float x = -W * 0.2f + t * W * 1.4f, w = W * 0.12f, lean = cut;
      const ImU32 on = Col(white, 0.10f), off = Col(white, 0.0f);
      const float top = -half, bottom = half;
      Quad(dl, ImVec2(x - w + lean, edge(x - w + lean, top)), ImVec2(x + lean, edge(x + lean, top)),
           ImVec2(x, edge(x, bottom)), ImVec2(x - w, edge(x - w, bottom)), off, on, on, off);
      Quad(dl, ImVec2(x + lean, edge(x + lean, top)), ImVec2(x + w + lean, edge(x + w + lean, top)),
           ImVec2(x + w, edge(x + w, bottom)), ImVec2(x, edge(x, bottom)), on, off, off, on);
    }
  }

  // What rides on the banner comes a little behind it and leaves a little ahead.
  const float ride = shift(std::max(0.0f, card.in * 1.1f - 0.1f), std::min(1.0f, card.out * 1.1f));
  const float cx = W * 0.5f + ride;
  ImFont* font = s_card_font ? s_card_font : ImGui::GetFont();
  const BrawlOnline::UI::IconTexture* art = CardImage(card.art);
  const bool has_art = art && art->Width() > 0 && art->Height() > 0;
  // The new game is up (its plugin plays its confirm sound then): the picture slams, a pop that
  // settles with a shake and a flash of the glow. Counted in frames drawn, a 60th of a second
  // each: the new character select's first frames stall while it loads (its sound with them) and
  // the engine may skip presenting the late ones after, so one timed by the clock went unseen.
  constexpr float SLAM_S = 12.0f / 60.0f;
  static int s_up_frames = -1;     // frames drawn since the new game was up; -1 not yet
  static float s_prev_held = 0.0f;
  if (card.landed < 0.0f || card.held < s_prev_held)
    s_up_frames = -1;
  else
    ++s_up_frames;
  s_prev_held = card.held;
  const float slam = s_up_frames < 0 ? -1.0f : static_cast<float>(s_up_frames) / 60.0f;
  float shake_x = 0.0f, shake_y = 0.0f, punch = 1.0f, flash = 0.0f;
  if (slam >= 0.0f && slam < SLAM_S)
  {
    const float decay = 1.0f - slam / SLAM_S;
    shake_x = std::sin(slam * 6.2831853f * 30.0f) * H * 0.012f * decay;
    shake_y = std::cos(slam * 6.2831853f * 23.0f) * H * 0.006f * decay;
    punch = 1.0f + 0.16f * decay * decay * decay;
  }
  if (slam >= 0.0f)
    flash = std::max(0.0f, 1.0f - slam / 0.35f);
  const ImVec2 c(cx + shake_x, edge(cx, 0.0f) - H * 0.01f + shake_y);
  if (flash > 0.0f)
    Glow(dl, c, ImVec2(W * 0.24f, half * 1.2f), Col(bright, 0.55f * flash));

  if (has_art)
  {
    const auto tex = static_cast<ImTextureID>(art->Id());
    const float aspect = art->Width() / art->Height();
    if (aspect < 0.9f)
    {
      // A box cover: bigger than the banner, turned a little, with its shadow.
      const float h = 2.0f * half * 1.3f * punch;
      const ImVec2 sz(h * aspect, h);
      TurnedImage(dl, tex, ImVec2(c.x + H * 0.012f, c.y + H * 0.016f), sz, -0.07f, IM_COL32(0, 0, 0, 140));
      TurnedImage(dl, tex, c, sz, -0.07f, IM_COL32_WHITE);
    }
    else
    {
      // A logo: on a glow of the game's colour, with its shadow.
      float h = 2.0f * half * 0.78f, w = h * aspect;
      if (w > W * 0.5f)
      {
        w = W * 0.5f;
        h = w / aspect;
      }
      w *= punch;
      h *= punch;
      Glow(dl, c, ImVec2(w * 0.75f, h * 0.95f), Col(bright, 0.45f));
      const ImVec2 p0(c.x - w * 0.5f, c.y - h * 0.5f), p1(c.x + w * 0.5f, c.y + h * 0.5f);
      const ImVec2 off(H * 0.006f, H * 0.009f);
      dl->AddImage(tex, ImVec2(p0.x + off.x, p0.y + off.y), ImVec2(p1.x + off.x, p1.y + off.y), ImVec2(0, 0),
                   ImVec2(1, 1), IM_COL32(0, 0, 0, 120));
      dl->AddImage(tex, p0, p1);
    }
    // Its name in the banner's lower right corner.
    const float px = H * 0.052f;
    const ImVec2 text = font->CalcTextSizeA(px, W, 0.0f, card.name.c_str());
    const float x = cx + W * 0.46f - text.x - cut * 0.5f;
    const float y = edge(x + text.x, half) - text.y - H * 0.018f;
    dl->AddText(font, px, ImVec2(x + H * 0.003f, y + H * 0.004f), IM_COL32(0, 0, 0, 160), card.name.c_str());
    dl->AddText(font, px, ImVec2(x, y), Col(Mix(white, game, 0.12f), 1.0f), card.name.c_str());
  }
  else
  {
    // No picture: the name, large, on the banner (it slams as a picture would).
    const float px = H * 0.13f * punch;
    const ImVec2 text = font->CalcTextSizeA(px, W, 0.0f, card.name.c_str());
    const ImVec2 at(c.x - text.x * 0.5f, c.y + H * 0.01f - text.y * 0.5f);
    dl->AddText(font, px, ImVec2(at.x + H * 0.005f, at.y + H * 0.007f), IM_COL32(0, 0, 0, 160),
                card.name.c_str());
    dl->AddText(font, px, at, IM_COL32_WHITE, card.name.c_str());
  }

  // The engine's mark in the corner while it waits, breathing.
  const std::string& mark_file = BrawlOnline::UI::GetHooks().card_mark;
  if (const BrawlOnline::UI::IconTexture* mark = CardImage(mark_file);
      mark && mark->Height() > 0 && card.held > 0.3f)
  {
    const float a = std::min(1.0f, (card.held - 0.3f) / 0.3f) * (1.0f - std::min(1.0f, card.out * 2.0f)) *
                    (0.75f + 0.25f * std::sin(card.held * 3.0f));
    const float h = H * 0.1f, w = h * mark->Width() / mark->Height();
    const ImVec2 p1(W - H * 0.04f, H - H * 0.04f);
    // (On a soft light: the mask is dark, as the card is.)
    Glow(dl, ImVec2(p1.x - w * 0.5f, p1.y - h * 0.5f), ImVec2(w * 0.9f, h * 0.9f), Col(Mix(bright, white, 0.4f), 0.35f * a));
    dl->AddImage(static_cast<ImTextureID>(mark->Id()), ImVec2(p1.x - w, p1.y - h), p1, ImVec2(0, 0),
                 ImVec2(1, 1), Col(white, a));
  }
}

// The splash between two spectated games: the picture fades to the emissary's dark purple, then the
// emblem (breathing on its glow) and the words come up on it, a light running along the stripes
// around them as on the game switch's banner. The next match fades in from it.
void DrawNextGameSplash(bool shown)
{
  constexpr float FADE_IN_S = 0.7f, FADE_OUT_S = 0.45f;
  static float s_level = 0.0f;  // 0 the game, 1 the splash
  static float s_up = 0.0f;     // seconds since it began to come up
  static std::chrono::steady_clock::time_point s_last{};
  const auto now = std::chrono::steady_clock::now();
  // (A frame long in coming, as a match loads, does not skip the fade.)
  const float dt = std::clamp(std::chrono::duration<float>(now - s_last).count(), 0.0f, 0.05f);
  s_last = now;
  s_level = std::clamp(s_level + (shown ? dt / FADE_IN_S : -dt / FADE_OUT_S), 0.0f, 1.0f);
  if (s_level <= 0.0f)
  {
    s_up = 0.0f;
    return;
  }
  s_up += dt;
  ImDrawList* dl = ImGui::GetBackgroundDrawList();
  const ImVec2 size = ImGui::GetIO().DisplaySize;
  const float W = size.x, H = size.y;
  if (W <= 0.0f || H <= 0.0f)
    return;
  // (Sized by the height, less in a narrow window: a Multiview cell.)
  const float S = std::min(H, W * 0.75f);

  const Rgb purple{0.36f, 0.13f, 0.55f}, black{0, 0, 0}, white{1, 1, 1};
  // The dark first, what is on it in the fade's second half.
  const float dark = std::min(1.0f, s_level * 1.6f);
  const float on = std::clamp(s_level * 2.0f - 1.0f, 0.0f, 1.0f);
  const float cx = W * 0.5f, cy = H * 0.5f;
  dl->AddRectFilled(ImVec2(0, 0), size, Col(Mix(black, purple, 0.10f), dark));
  Glow(dl, ImVec2(cx, cy), ImVec2(W * 0.75f, H * 0.95f), Col(Mix(black, purple, 0.42f), on));

  // The words' line: two thin stripes rising to the right, a light running along them.
  const float line = cy + S * 0.20f;
  const float slope = -0.05f;
  const auto stripe = [&](float dy, float thick, float x0, float x1, ImU32 left, ImU32 right) {
    const auto y = [&](float x) { return line + dy + slope * (x - cx); };
    Quad(dl, ImVec2(x0, y(x0)), ImVec2(x1, y(x1)), ImVec2(x1, y(x1) + thick), ImVec2(x0, y(x0) + thick), left,
         right, right, left);
  };
  const Rgb bright = Mix(purple, white, 0.35f);
  for (const float dy : {-S * 0.082f, S * 0.076f})
  {
    const float thick = S * 0.006f, reach = S * 0.62f;
    stripe(dy, thick, cx - reach, cx, Col(bright, 0.0f), Col(bright, 0.8f * on));
    stripe(dy, thick, cx, cx + reach, Col(bright, 0.8f * on), Col(bright, 0.0f));
    const float t = std::fmod(s_up, 1.8f) / 1.2f;
    if (t < 1.0f)
    {
      const float x = cx - reach + 2.0f * reach * t, w = S * 0.14f;
      const float a = on * std::sin(t * 3.1415927f);
      stripe(dy, thick, x - w, x, Col(white, 0.0f), Col(white, a));
      stripe(dy, thick, x, x + w, Col(white, a), Col(white, 0.0f));
    }
  }

  ImFont* font = s_card_font ? s_card_font : ImGui::GetFont();
  constexpr const char* TEXT = "NEXT GAME COMING SOON";
  const float px = S * 0.092f;
  const ImVec2 text = font->CalcTextSizeA(px, W * 2.0f, 0.0f, TEXT);
  const ImVec2 at(cx - text.x * 0.5f, line - text.y * 0.5f);
  dl->AddText(font, px, ImVec2(at.x + S * 0.004f, at.y + S * 0.005f), Col(black, 0.65f * on), TEXT);
  dl->AddText(font, px, at, Col(Mix(white, purple, 0.08f), on), TEXT);

  // The emblem, on a soft light: the mask is dark, as the splash is.
  const auto& hooks = BrawlOnline::UI::GetHooks();
  const BrawlOnline::UI::IconTexture* mark = CardImage(hooks.splash_mark.empty() ? hooks.card_mark : hooks.splash_mark);
  if (mark && mark->Height() > 0)
  {
    const float breath = std::sin(s_up * 2.4f);
    const float h = S * 0.30f * (1.0f + 0.012f * breath), w = h * mark->Width() / mark->Height();
    const ImVec2 c(cx, cy - S * 0.11f);
    Glow(dl, c, ImVec2(w * 0.85f, h * 0.95f), Col(Mix(purple, white, 0.45f), (0.42f + 0.10f * breath) * on));
    dl->AddImage(static_cast<ImTextureID>(mark->Id()), ImVec2(c.x - w * 0.5f, c.y - h * 0.5f),
                 ImVec2(c.x + w * 0.5f, c.y + h * 0.5f), ImVec2(0, 0), ImVec2(1, 1), Col(white, on));
  }
}

void ClearMessages()
{
  {
    std::lock_guard lock{s_messages_mutex};
    s_messages.clear();
  }
  // The card's pictures are the video backend's textures too (Dolphin clears before it stops).
  std::lock_guard lock{s_card_images_mutex};
  s_card_images.clear();
}

void SetObscuredPixelsLeft(int width)
{
  s_obscured_pixels_left = width;
}

void SetObscuredPixelsTop(int height)
{
  s_obscured_pixels_top = height;
}
}  // namespace OSD
