// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/UI/OnlineChatUI.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <cctype>
#include <cfloat>
#include <cmath>
#include <cstdio>
#include <deque>
#include <initializer_list>
#include <iterator>
#include <mutex>
#include <optional>
#include <set>
#include <string>
#include <string_view>
#include <utility>

#include <fmt/format.h>
#include <imgui.h>
#include <imgui_internal.h>

#include "Common/CommonTypes.h"
#include "Common/Config/Config.h"
#include "Common/Timer.h"
#include "BrawlOnline/Config/OnlineSettings.h"
#include "BrawlOnline/Engine.h"
#include "BrawlOnline/Online/Chat.h"
#include "BrawlOnline/Online/ChatText.h"
#include "BrawlOnline/Online/QuickChat.h"
#include "BrawlOnline/Online/Rooms.h"
#include "BrawlOnline/Online/SpectatorChat.h"
#include "BrawlOnline/UI/Hooks.h"
#include "BrawlOnline/UI/QuickChatUI.h"

namespace VideoCommon::OnlineChatUI
{
namespace
{
using Online::Chat::Line;

// In a match, an idle window fades to this after FADE_AFTER_MS without a new message.
constexpr float FADED_ALPHA = 0.35f;
constexpr u64 FADE_AFTER_MS = 8000;
u64 s_fade_after_ms = FADE_AFTER_MS;  // 0 in unit tests
constexpr u64 NOTICE_MS = 3000;
// The saved geometry: "2 x y w h collapsed", fractions of the window in 1/10000. The leading 2 is
// the format's version: layouts saved before it (five numbers, from when the text and the default
// window were about twice as big) are dropped for the new default.
constexpr int GEOMETRY_VERSION = 2;
constexpr int GEOMETRY_UNIT = 10000;
// Frames the box may take to get the keyboard back after a message is sent (SetKeyboardFocusHere
// activates it a frame or two later); the game's keyboard stays blocked meanwhile.
constexpr int REFOCUS_FRAMES = 4;
// The window's ImGui id (its title changes: "Chat (T) - 2 unread").
constexpr const char* WINDOW_ID = "###OnlineChat";

// Port colours (P1 red, P2 blue, P3 yellow, P4 green), by joining order.
constexpr std::array<ImU32, 4> NAME_COLORS = {
    IM_COL32(255, 110, 110, 255),
    IM_COL32(110, 160, 255, 255),
    IM_COL32(245, 215, 90, 255),
    IM_COL32(110, 215, 120, 255),
};
constexpr ImU32 SYSTEM_COLOR = IM_COL32(170, 170, 180, 255);
constexpr ImU32 SPOILER_COLOR = IM_COL32(58, 60, 68, 255);
constexpr ImU32 SPOILER_HOVER_COLOR = IM_COL32(78, 80, 90, 255);
// The chat's text height, in logical pixels (times the backbuffer scale, the screen's DPI scale):
// about standard ImGui's 13 px in a 720-line window, growing with the cube root-ish of the
// window's height (14.7 at 1080, 16 at 1440, 18 at 2160), so a big window doesn't get big text.
constexpr float FONT_BASE_PX = 13.0f;
constexpr float FONT_BASE_HEIGHT = 720.0f;
constexpr float FONT_GROWTH = 0.3f;
constexpr float MIN_FONT_PX = 12.0f;
constexpr float MAX_FONT_PX = 18.0f;
// The player's text size (Options > Increase / Decrease font size, [Online] ChatTextSize), a
// percentage of that height. A saved value between two steps goes to the next step from it.
constexpr std::array<int, 9> TEXT_SIZE_STEPS = {70, 80, 90, 100, 110, 125, 150, 175, 200};

#ifdef __APPLE__
constexpr const char* SHORTCUT_PREFIX = "Cmd+";
#else
constexpr const char* SHORTCUT_PREFIX = "Ctrl+";
#endif

std::atomic<bool> s_activate{false};
std::atomic<bool> s_typing{false};
// The last frame drew the window open, its lines in view (ShowsLines).
std::atomic<bool> s_lines_shown{false};
ImFont* s_font = nullptr;

// The chat key's label for the title ("T": Dolphin's default binding, until LoadConfig says).
std::mutex s_key_mutex;
std::string s_key_label = "T";
// The FPS box's right edge this frame (0: none in the corner), and the folded title bar's bottom
// when it took the corner itself (ImGui lock).
float s_top_left_right = 0;
float s_corner_bar_bottom = 0;

// The clipboard (SetClipboard), and ImGui's own functions for when there is none.
std::mutex s_clipboard_mutex;
Clipboard s_clipboard;
const char* (*s_default_get_clipboard)(ImGuiContext*) = nullptr;
void (*s_default_set_clipboard)(ImGuiContext*, const char*) = nullptr;
std::string s_clipboard_text;  // what the last get returned (under the ImGui lock)

struct Geometry
{
  ImVec2 pos;
  ImVec2 size;
  bool collapsed = false;
};

// What the box's callback does once the box has focus again (its menu, or after a message).
enum class Edit : u8
{
  None,
  Cut,        // delete the selection (already copied)
  Paste,      // the clipboard over the selection
  SelectAll,  // select everything
  Restore,    // the selection as it was (Copy)
  End,        // the cursor at the end, nothing selected (after Enter)
};

struct UiState
{
  std::optional<Online::Chat::View> view;
  u64 serial = 0;
  std::set<u64> revealed;  // ids of ignored players' lines clicked open
  std::array<char, Online::ChatText::MAX_MESSAGE_BYTES + 1> input{};
  bool focus_input = false;
  int refocus_frames = 0;
  bool was_typing = false;
  bool hovered = false;
  bool at_bottom = true;
  bool scroll_to_bottom = false;
  u64 newest_line = 0;

  // The box: Ctrl+W this frame, the menu's edit waiting for focus, the selection when it last had
  // focus (bytes), and whether it had focus when its menu was opened.
  bool delete_word = false;
  Edit edit = Edit::None;
  int sel_start = 0;
  int sel_end = 0;
  bool menu_was_typing = false;

  // Geometry: placed for this window size; what was applied; the player moving it.
  bool placed = false;
  ImVec2 display{};
  Geometry applied;
  bool interacting = false;

  // Folded to the title bar (at the top of the screen): what the last frame drew; opened by the
  // chat key while folded, until the box lets go of the keyboard (the saved state stays folded);
  // folding back next frame. read_up_to: the newest line the open window showed.
  bool drawn_collapsed = false;
  bool peek = false;
  bool fold_back = false;
  u64 read_up_to = 0;

  // Collapsed because every other member is ignored: the group it was decided for, and whether the
  // window is collapsed by that (not by the player) so the next group can open it again.
  u64 group_number = 0;
  bool all_ignored = false;
  bool collapse = false;
  bool expand = false;
  bool auto_collapsed = false;

  // The name menu.
  bool open_menu = false;
  std::string menu_uid;
  bool confirm_report = false;
  // A name pressed (its item id and the button), opened on release over it.
  ImGuiID name_press_id = 0;
  int name_press_button = -1;

  // Text selected in the lines with the mouse: where the press was and where the mouse is (a
  // line's id, a byte in its CopyText), the mouse held (by characters; a double or triple click's
  // word or line is not dragged), and the line a right click was on (its menu's Copy without a
  // selection). The runs drawn this frame, for the mouse and the highlight.
  struct SelPoint
  {
    u64 id = 0;
    size_t offset = 0;
  };
  std::optional<SelPoint> sel_anchor;
  SelPoint sel_head;
  bool selecting = false;
  bool selecting_chars = false;
  u64 menu_line = 0;
  struct Run
  {
    size_t line = 0;    // index in view->lines
    size_t offset = 0;  // byte in the line's CopyText where `text` starts
    std::string text;
    ImVec2 pos;  // top left, screen pixels
    float width = 0;
  };
  std::vector<Run> runs;

  std::string notice;
  u64 notice_until = 0;
  // Quick chat's last send that failed, shown under its messages while they are open.
  std::string quick_notice;

  // Spectator chat's Spectators window (a click on the eye).
  std::optional<Online::SpectatorChat::List> list;
  u64 list_serial = 0;
};
UiState s;

// Harness and unit tests: what each frame drew, while recording.
constexpr size_t MAX_RECORDED_FRAMES = 600;
std::atomic<bool> s_recording{false};
TestFrame s_frame;  // the frame being drawn (ImGui lock)
std::mutex s_frames_mutex;
std::deque<TestFrame> s_frames;

void SetNotice(std::string text)
{
  s.notice = std::move(text);
  s.notice_until = Common::Timer::NowMs() + NOTICE_MS;
}

float FontPx(float display_h, float scale)
{
  const float dpi = scale > 0.0f ? scale : 1.0f;
  const float logical_h = std::max(display_h / dpi, 1.0f);
  return dpi * std::clamp(FONT_BASE_PX * std::pow(logical_h / FONT_BASE_HEIGHT, FONT_GROWTH),
                          MIN_FONT_PX, MAX_FONT_PX);
}

int TextSizePercent()
{
  return std::clamp(Config::Get(Config::ONLINE_CHAT_TEXT_SIZE), TEXT_SIZE_STEPS.front(),
                    TEXT_SIZE_STEPS.back());
}

// The step above (up) or below the current size, the same one at the end of the steps.
int NextTextSize(int percent, bool up)
{
  if (up)
  {
    const auto it = std::ranges::upper_bound(TEXT_SIZE_STEPS, percent);
    return it == TEXT_SIZE_STEPS.end() ? TEXT_SIZE_STEPS.back() : *it;
  }
  const auto it = std::ranges::lower_bound(TEXT_SIZE_STEPS, percent);
  return it == TEXT_SIZE_STEPS.begin() ? TEXT_SIZE_STEPS.front() : *std::prev(it);
}

void SetTextSize(int percent)
{
  Config::SetBaseOrCurrent(Config::ONLINE_CHAT_TEXT_SIZE, percent);
  Config::Save();
}

// The Options menu's text size items. They leave the menu open, so several clicks in a row step
// through the sizes.
void DrawTextSizeItems()
{
  const int percent = TextSizePercent();
  ImGui::PushItemFlag(ImGuiItemFlags_AutoClosePopups, false);
  if (ImGui::MenuItem("Increase font size", nullptr, false, percent < TEXT_SIZE_STEPS.back()))
    SetTextSize(NextTextSize(percent, true));
  if (s_recording)
  {
    s_frame.increase_item = {ImGui::GetItemRectMin().x, ImGui::GetItemRectMin().y,
                             ImGui::GetItemRectMax().x, ImGui::GetItemRectMax().y};
  }
  if (ImGui::MenuItem("Decrease font size", nullptr, false, percent > TEXT_SIZE_STEPS.front()))
    SetTextSize(NextTextSize(percent, false));
  if (s_recording)
  {
    s_frame.decrease_item = {ImGui::GetItemRectMin().x, ImGui::GetItemRectMin().y,
                             ImGui::GetItemRectMax().x, ImGui::GetItemRectMax().y};
  }
  if (ImGui::MenuItem(fmt::format("Reset font size ({}%)", percent).c_str(), nullptr, false,
                      percent != 100))
  {
    SetTextSize(100);
  }
  ImGui::PopItemFlag();
}

std::optional<Geometry> LoadGeometry(ImVec2 display)
{
  const std::string text = Config::Get(Config::ONLINE_CHAT_WINDOW);
  int version, x, y, w, h, c;
  if (text.size() > 64 ||
      std::sscanf(text.c_str(), "%d %d %d %d %d %d", &version, &x, &y, &w, &h, &c) != 6 ||
      version != GEOMETRY_VERSION)
  {
    return std::nullopt;
  }
  const auto in_range = [](int v) { return v >= 0 && v <= GEOMETRY_UNIT; };
  if (!in_range(x) || !in_range(y) || !in_range(w) || !in_range(h) || w < GEOMETRY_UNIT / 50 ||
      h < GEOMETRY_UNIT / 50)
  {
    return std::nullopt;
  }
  const auto f = [](int v, float total) { return v * total / GEOMETRY_UNIT; };
  return Geometry{{f(x, display.x), f(y, display.y)}, {f(w, display.x), f(h, display.y)}, c != 0};
}

void SaveGeometry(const Geometry& g, ImVec2 display)
{
  if (display.x <= 0 || display.y <= 0)
    return;
  const auto u = [](float v, float total) {
    return std::clamp(static_cast<int>(v / total * GEOMETRY_UNIT + 0.5f), 0, GEOMETRY_UNIT);
  };
  Config::SetBaseOrCurrent(Config::ONLINE_CHAT_WINDOW,
                           fmt::format("{} {} {} {} {} {}", GEOMETRY_VERSION, u(g.pos.x, display.x),
                                       u(g.pos.y, display.y), u(g.size.x, display.x),
                                       u(g.size.y, display.y), g.collapsed ? 1 : 0));
  Config::Save();
}

// In the side bar when the game is 4:3 in a wider window, else the game's top-left corner. A few
// lines of a few words: it covers little of the game (the player can make it bigger).
Geometry DefaultGeometry(ImVec2 display, float scale, float font_px)
{
  const auto& game_rect = BrawlOnline::UI::GetHooks().game_rect;
  BrawlOnline::UI::Rect r = game_rect ? game_rect() : BrawlOnline::UI::Rect{};
  if (r.right <= r.left || r.bottom <= r.top)
    r = {0, 0, static_cast<int>(display.x), static_cast<int>(display.y)};
  const float game_w = static_cast<float>(r.right - r.left);
  const float game_h = static_cast<float>(r.bottom - r.top);
  const float bar = static_cast<float>(r.left);
  Geometry g;
  if (bar >= 170.0f * scale)
  {
    g.pos = {8.0f * scale, r.top + 8.0f * scale};
    g.size = {std::min(bar - 16.0f * scale, 24.0f * font_px),
              std::min(16.0f * font_px, game_h * 0.45f)};
  }
  else
  {
    g.pos = {r.left + 12.0f * scale, r.top + 12.0f * scale};
    g.size = {std::min(22.0f * font_px, game_w * 0.32f), std::min(12.0f * font_px, game_h * 0.35f)};
  }
  return g;
}

bool Differs(const Geometry& a, const Geometry& b)
{
  const auto apart = [](float x, float y) { return std::abs(x - y) > 1.0f; };
  return apart(a.pos.x, b.pos.x) || apart(a.pos.y, b.pos.y) || apart(a.size.x, b.size.x) ||
         apart(a.size.y, b.size.y) || a.collapsed != b.collapsed;
}

const Online::Chat::Member* FindMember(std::string_view uid)
{
  if (!s.view)
    return nullptr;
  const auto it = std::ranges::find(s.view->members, uid, &Online::Chat::Member::uid);
  return it == s.view->members.end() ? nullptr : &*it;
}

// Everyone else in the group is ignored (the opponent of a 1v1, every other player of a room).
bool AllOthersIgnored(const Online::Chat::View& v)
{
  bool anyone = false;
  for (const Online::Chat::Member& m : v.members)
  {
    if (m.is_me)
      continue;
    if (!m.hidden)
      return false;
    anyone = true;
  }
  return anyone;
}

// Other players' messages that came while the window was folded (an ignored player's don't count).
int UnreadCount()
{
  int unread = 0;
  for (auto it = s.view->lines.rbegin(); it != s.view->lines.rend() && it->id > s.read_up_to; ++it)
  {
    if (it->kind != Line::Kind::Message)
      continue;
    const Online::Chat::Member* m = FindMember(it->uid);
    if (!(m ? m->hidden : Online::Chat::IsHidden(it->uid)))
      ++unread;
  }
  return unread;
}

// "Chat (T)", and "Chat (T) - 2 unread" while folded with messages waiting ("Chat": no key).
std::string Title(int unread)
{
  std::string key;
  {
    std::lock_guard lk(s_key_mutex);
    key = s_key_label;
  }
  std::string title = key.empty() ? "Chat" : fmt::format("Chat ({})", key);
  if (unread > 0)
    title += fmt::format(" - {} unread", unread);
  return title;
}

ImU32 ColorOf(int color)
{
  return NAME_COLORS[static_cast<size_t>(color) % NAME_COLORS.size()];
}

// The Control key itself (ImGui swaps Control and Command on macOS, so there it reads as Super).
bool ControlKeyDown()
{
  const ImGuiIO& io = ImGui::GetIO();
  return io.ConfigMacOSXBehaviors ? io.KeySuper : io.KeyCtrl;
}

// A name drawn as text that can be clicked, left or right (an InvisibleButton under it: the name
// is never a widget label). Clicking another player's name opens their menu: on release over the
// name, whatever else holds ImGui's active item (the box keeps it after a message is sent) or
// whatever popup is open. The button covers the drawn text (drawn `y_offset` lower on the menu
// bar). On a line (`line`: its index), the name is selectable text too (Run).
void NameButton(std::string_view text, ImU32 color, const std::string& uid, bool clickable,
                float y_offset = 0.0f, std::optional<size_t> line = std::nullopt)
{
  const ImVec2 size = ImGui::CalcTextSize(text.data(), text.data() + text.size());
  ImVec2 pos = ImGui::GetCursorScreenPos();
  ImGui::InvisibleButton("##name", ImVec2(std::max(size.x, 1.0f), size.y + y_offset),
                         ImGuiButtonFlags_MouseButtonLeft | ImGuiButtonFlags_MouseButtonRight);
  const ImGuiID id = ImGui::GetItemID();
  // Also over a menu already open: clicking another name opens that player's menu instead of
  // only closing the open one.
  // Not while text is selected with the mouse held: the drag goes over names.
  const bool hovered = clickable && !s.selecting &&
                       ImGui::IsItemHovered(ImGuiHoveredFlags_AllowWhenBlockedByActiveItem |
                                            ImGuiHoveredFlags_AllowWhenBlockedByPopup);
  bool clicked = false;
  for (const ImGuiMouseButton button : {ImGuiMouseButton_Left, ImGuiMouseButton_Right})
  {
    if (hovered && ImGui::IsMouseClicked(button))
    {
      s.name_press_id = id;
      s.name_press_button = button;
    }
    if (s.name_press_id == id && s.name_press_button == button && ImGui::IsMouseReleased(button))
    {
      s.name_press_id = 0;
      clicked = hovered;
    }
  }
  pos.y += y_offset;
  ImDrawList* draw = ImGui::GetWindowDrawList();
  // Through GetColorU32: the window's alpha (faded in a match) applies to drawn text too.
  const ImU32 col = ImGui::GetColorU32(color);
  draw->AddText(pos, col, text.data(), text.data() + text.size());
  if (line)
  {
    const float width = ImGui::GetFont()
                            ->CalcTextSizeA(ImGui::GetFontSize(), FLT_MAX, 0.0f, text.data(),
                                            text.data() + text.size())
                            .x;
    s.runs.push_back({*line, 0, std::string(text), pos, width});
  }
  if (hovered)
    draw->AddLine({pos.x, pos.y + size.y}, {pos.x + size.x, pos.y + size.y}, col);
  if (s_recording && clickable)
  {
    const ImVec2 a = ImGui::GetItemRectMin();
    const ImVec2 b = ImGui::GetItemRectMax();
    s_frame.names.push_back({uid, a.x, a.y, b.x, b.y});
  }
  if (clicked && clickable)
  {
    s.open_menu = true;
    s.menu_uid = uid;
    s.confirm_report = false;
  }
}

// A line's text as it is copied: "bob: hello", "bob:" for an ignored player's hidden message, a
// system line's own text.
std::string CopyText(const Line& line)
{
  if (line.kind == Line::Kind::System)
    return line.text;
  const bool hidden = line.kind != Line::Kind::Own && !s.revealed.contains(line.id) && [&] {
    const Online::Chat::Member* m = FindMember(line.uid);
    return m ? m->hidden : Online::Chat::IsHidden(line.uid);
  }();
  return hidden ? line.name + ":" : line.name + ": " + line.text;
}

// Where a line's text starts in its CopyText.
size_t TextOffset(const Line& line)
{
  return line.kind == Line::Kind::System ? 0 : line.name.size() + 2;
}

// What TextUnformatted draws with the wrap position at the window's edge (PushTextWrapPos(0)),
// laid out here with ImGui's own wrapping (ImFont::CalcWordWrapPosition, blanks skipped where a
// row wraps) so each row is a Run of line `line` the mouse can select.
void DrawText(const std::string& text, ImU32 color, size_t line, size_t offset)
{
  ImGuiWindow* const window = ImGui::GetCurrentWindow();
  ImFont* const font = ImGui::GetFont();
  const float size = ImGui::GetFontSize();
  const ImVec2 at(window->DC.CursorPos.x,
                  window->DC.CursorPos.y + window->DC.CurrLineTextBaseOffset);
  const float wrap = ImGui::CalcWrapWidthForPos(window->DC.CursorPos, 0.0f);
  const size_t first_run = s.runs.size();
  const char* const begin = text.data();
  const char* const end = begin + text.size();
  float y = at.y;
  float widest = 0.0f;
  const char* p = begin;
  do
  {
    const char* const newline = std::find(p, end, '\n');
    const char* row = p;
    do
    {
      const char* const eol = font->CalcWordWrapPosition(size, row, newline, wrap);
      const float w = font->CalcTextSizeA(size, FLT_MAX, 0.0f, row, eol).x;
      widest = std::max(widest, w);
      s.runs.push_back({line, offset + static_cast<size_t>(row - begin), std::string(row, eol),
                        ImVec2(at.x, y), w});
      y += size;
      row = eol;
      while (row < newline && (*row == ' ' || *row == '\t'))
        ++row;
    } while (row < newline);
    p = newline < end ? newline + 1 : end;
  } while (p < end);

  // As TextEx: the item's size (the width rounded up, as CalcTextSize does), then drawn.
  const ImVec2 text_size(std::trunc(widest + 0.99999f), y - at.y);
  const ImRect bb(at, ImVec2(at.x + text_size.x, at.y + text_size.y));
  ImGui::ItemSize(text_size, 0.0f);
  if (!ImGui::ItemAdd(bb, 0))
    return;
  // Through GetColorU32, as TextUnformatted applies the window's alpha to the text colour.
  const ImU32 col = ImGui::GetColorU32(color);
  ImDrawList* const draw = ImGui::GetWindowDrawList();
  for (size_t i = first_run; i < s.runs.size(); ++i)
  {
    const UiState::Run& r = s.runs[i];
    draw->AddText(font, size, r.pos, col, r.text.data(), r.text.data() + r.text.size());
  }
}

void DrawLine(const Line& line, size_t index, float scale)
{
  if (line.kind == Line::Kind::System)
  {
    DrawText(line.text, SYSTEM_COLOR, index, 0);
    return;
  }
  ImGui::PushID(static_cast<int>(line.id));
  const bool own = line.kind == Line::Kind::Own;
  NameButton(line.name + ":", ColorOf(line.color), line.uid, !own, 0.0f, index);
  ImGui::SameLine(0.0f, ImGui::CalcTextSize(" ").x);

  // A sender who has left the group is no member any more: ask Chat (rare).
  const Online::Chat::Member* m = FindMember(line.uid);
  const bool ignored = !own && (m ? m->hidden : Online::Chat::IsHidden(line.uid)) &&
                       !s.revealed.contains(line.id);
  if (ignored)
  {
    // The spoiler: a box the size the text would take; a click shows this message only.
    const float avail = std::max(ImGui::GetContentRegionAvail().x, 1.0f);
    ImVec2 size = ImGui::CalcTextSize(line.text.data(), line.text.data() + line.text.size(), false,
                                      avail);
    size.x = std::max(size.x, 8.0f * scale);
    const ImVec2 pos = ImGui::GetCursorScreenPos();
    if (ImGui::InvisibleButton("##spoiler", size))
      s.revealed.insert(line.id);
    ImGui::GetWindowDrawList()->AddRectFilled(
        pos, {pos.x + size.x, pos.y + size.y},
        ImGui::GetColorU32(ImGui::IsItemHovered() ? SPOILER_HOVER_COLOR : SPOILER_COLOR),
        4.0f * scale);
  }
  else
  {
    DrawText(line.text, ImGui::GetColorU32(ImGuiCol_Text), index, TextOffset(line));
  }
  ImGui::PopID();
}

// ---- Text selected in the lines with the mouse ----

const Line* FindLine(u64 id)
{
  const auto it = std::ranges::find(s.view->lines, id, &Line::id);
  return it == s.view->lines.end() ? nullptr : &*it;
}

// The width of a run's first `bytes` bytes, as AddText draws them.
float RunWidth(const UiState::Run& r, size_t bytes)
{
  return ImGui::GetFont()
      ->CalcTextSizeA(ImGui::GetFontSize(), FLT_MAX, 0.0f, r.text.data(),
                      r.text.data() + std::min(bytes, r.text.size()))
      .x;
}

// The byte of a run nearest `x` (from the run's left), between two characters.
size_t RunByteAt(const UiState::Run& r, float x)
{
  float left = 0.0f;
  size_t pos = 0;
  while (pos < r.text.size())
  {
    size_t next = pos + 1;
    while (next < r.text.size() && (static_cast<u8>(r.text[next]) & 0xC0) == 0x80)
      ++next;
    const float right = RunWidth(r, next);
    if (x < (left + right) / 2.0f)
      return pos;
    left = right;
    pos = next;
  }
  return r.text.size();
}

// The line and byte at the mouse, or nearest it: above the lines, the first's start; below them,
// the last's end; left or right of a row, its start or end.
std::optional<UiState::SelPoint> HitTest(ImVec2 m)
{
  if (s.runs.empty())
    return std::nullopt;
  const auto point = [](const UiState::Run& r, size_t at) {
    return UiState::SelPoint{s.view->lines[r.line].id, r.offset + at};
  };
  const UiState::Run& last = s.runs.back();
  if (m.y < s.runs.front().pos.y)
    return point(s.runs.front(), 0);
  if (m.y >= last.pos.y + ImGui::GetFontSize())
    return point(last, last.text.size());
  // The row: the last one starting above the mouse (the space under a row is that row's).
  size_t i = s.runs.size() - 1;
  while (i > 0 && s.runs[i].pos.y > m.y)
    --i;
  size_t first = i;
  while (first > 0 && s.runs[first - 1].pos.y == s.runs[i].pos.y)
    --first;
  for (size_t k = first; k <= i; ++k)
  {
    const UiState::Run& r = s.runs[k];
    if (m.x < r.pos.x)
    {
      if (k == first)
        return point(r, 0);
      // Between "bob:" and the message: the nearer one.
      const UiState::Run& prev = s.runs[k - 1];
      return m.x - (prev.pos.x + prev.width) < r.pos.x - m.x ? point(prev, prev.text.size()) :
                                                               point(r, 0);
    }
    if (m.x < r.pos.x + r.width)
      return point(r, RunByteAt(r, m.x - r.pos.x));
  }
  return point(s.runs[i], s.runs[i].text.size());
}

// The selection in view order (lines' indices and bytes in their CopyText), none when empty or
// when a line it ends on has left the chat.
struct Selected
{
  size_t from_line = 0, from = 0, to_line = 0, to = 0;
};
std::optional<Selected> Selection()
{
  if (!s.sel_anchor)
    return std::nullopt;
  const auto index = [](u64 id) -> std::optional<size_t> {
    const Line* line = FindLine(id);
    if (!line)
      return std::nullopt;
    return static_cast<size_t>(line - s.view->lines.data());
  };
  const auto a = index(s.sel_anchor->id);
  const auto b = index(s.sel_head.id);
  if (!a || !b)
  {
    s.sel_anchor.reset();
    return std::nullopt;
  }
  Selected sel{*a, s.sel_anchor->offset, *b, s.sel_head.offset};
  if (std::pair(sel.to_line, sel.to) < std::pair(sel.from_line, sel.from))
    sel = {sel.to_line, sel.to, sel.from_line, sel.from};
  if (sel.from_line == sel.to_line && sel.from == sel.to)
    return std::nullopt;
  return sel;
}

// What Copy takes: each line's part, one line of text each.
std::string SelectedText(const Selected& sel)
{
  std::string out;
  for (size_t i = sel.from_line; i <= sel.to_line; ++i)
  {
    const std::string text = CopyText(s.view->lines[i]);
    const size_t from = std::min(i == sel.from_line ? sel.from : 0, text.size());
    const size_t to = std::min(i == sel.to_line ? sel.to : text.size(), text.size());
    if (from < to)
      out.append(text, from, to - from);
    if (i < sel.to_line)
      out += '\n';
  }
  return out;
}

// The selection's background, under the text (the lines' draw list's channel 0), in the box's
// selection colour. A row selected past its end reaches the next piece of its row, or a space
// further for the line's end.
void DrawSelection(const Selected& sel)
{
  ImDrawList* const draw = ImGui::GetWindowDrawList();
  const ImU32 col = ImGui::GetColorU32(ImGuiCol_TextSelectedBg);
  const float h = ImGui::GetFontSize();
  const float space = ImGui::GetFont()->CalcTextSizeA(h, FLT_MAX, 0.0f, " ").x;
  for (size_t k = 0; k < s.runs.size(); ++k)
  {
    const UiState::Run& r = s.runs[k];
    if (r.line < sel.from_line || r.line > sel.to_line)
      continue;
    const size_t from = r.line == sel.from_line ? sel.from : 0;
    const size_t to = r.line == sel.to_line ? sel.to : SIZE_MAX;
    const size_t end = r.offset + r.text.size();
    const size_t a = std::max(from, r.offset);
    const size_t b = std::min(to, end);
    const bool through = to > end;
    if (a > end || (a >= b && !through))
      continue;
    const float x0 = r.pos.x + RunWidth(r, a - r.offset);
    float x1 = r.pos.x + RunWidth(r, b - r.offset);
    if (through)
    {
      const bool next_on_row = k + 1 < s.runs.size() && s.runs[k + 1].pos.y == r.pos.y;
      x1 = next_on_row ? s.runs[k + 1].pos.x : x1 + space;
    }
    draw->AddRectFilled({x0, r.pos.y}, {x1, r.pos.y + h}, col);
  }
}

void CopySelection()
{
  if (const auto sel = Selection())
    ImGui::SetClipboardText(SelectedText(*sel).c_str());
}

// The mouse on the lines, after they are drawn (in the lines' child window): a press on text
// starts a selection (a double click selects a word, a triple click the line), dragging extends
// it (scrolling past the top or bottom), a press anywhere else clears it, Ctrl+C copies it and a
// right click opens a menu with Copy. Names and an ignored player's hidden messages, drawn first,
// keep their clicks; the space under the last line still moves the window.
void SelectText()
{
  ImGuiWindow* const window = ImGui::GetCurrentWindow();
  const ImGuiIO& io = ImGui::GetIO();
  bool pressed = false;
  if (!s.runs.empty())
  {
    const ImGuiID id = window->GetID("##select");
    const ImRect rows(window->InnerRect.Min.x, s.runs.front().pos.y, window->InnerRect.Max.x,
                      s.runs.back().pos.y + ImGui::GetFontSize());
    if (ImGui::ItemAdd(rows, id, nullptr, ImGuiItemFlags_NoNav))
    {
      bool hovered = false;
      bool held = false;
      pressed = ImGui::ButtonBehavior(rows, id, &hovered, &held,
                                      ImGuiButtonFlags_MouseButtonLeft |
                                          ImGuiButtonFlags_MouseButtonRight |
                                          ImGuiButtonFlags_PressedOnClick);
    }
  }
  const auto at = pressed ? HitTest(io.MousePos) : std::nullopt;
  if (at && ImGui::IsMouseClicked(ImGuiMouseButton_Left))
  {
    const int clicks = ImGui::GetMouseClickedCount(ImGuiMouseButton_Left);
    s.sel_anchor = *at;
    s.sel_head = *at;
    s.selecting = true;
    s.selecting_chars = clicks < 2;
    if (clicks >= 2)
    {
      const std::string text = CopyText(*FindLine(at->id));
      size_t a = std::min(at->offset, text.size());
      size_t b = a;
      if (clicks == 2)
      {
        while (a > 0 && text[a - 1] != ' ')
          --a;
        while (b < text.size() && text[b] != ' ')
          ++b;
      }
      else
      {
        a = 0;
        b = text.size();
      }
      s.sel_anchor->offset = a;
      s.sel_head.offset = b;
    }
  }
  else if (at && ImGui::IsMouseClicked(ImGuiMouseButton_Right))
  {
    s.menu_line = at->id;
    ImGui::OpenPopup("##linesmenu");
  }
  else if (ImGui::IsMouseClicked(ImGuiMouseButton_Left) && !ImGui::IsPopupOpen("##linesmenu"))
  {
    s.sel_anchor.reset();
  }

  if (s.selecting && ImGui::IsMouseDown(ImGuiMouseButton_Left))
  {
    if (s.selecting_chars)
    {
      if (const auto p = HitTest(io.MousePos))
        s.sel_head = *p;
    }
    // Held above or below the lines: they scroll that way, faster further out.
    const ImRect inner = window->InnerRect;
    const float out = io.MousePos.y < inner.Min.y ? io.MousePos.y - inner.Min.y :
                      io.MousePos.y > inner.Max.y ? io.MousePos.y - inner.Max.y :
                                                    0.0f;
    if (out != 0.0f)
    {
      const float speed = (std::abs(out) + ImGui::GetFontSize()) * 8.0f * io.DeltaTime;
      ImGui::SetScrollY(std::clamp(ImGui::GetScrollY() + std::copysign(speed, out), 0.0f,
                                   ImGui::GetScrollMaxY()));
    }
  }
  else
  {
    s.selecting = false;
  }

  // Not while the box has the keyboard: its own Ctrl+C copies what is selected there.
  if (!s.was_typing && ControlKeyDown() && !io.KeyAlt && ImGui::IsKeyPressed(ImGuiKey_C, false))
    CopySelection();
}

// The lines' right-click menu: Copy the selection, or without one the line clicked.
void DrawLinesMenu()
{
  if (!ImGui::BeginPopup("##linesmenu"))
    return;
  const bool copy = ImGui::MenuItem("Copy", fmt::format("{}C", SHORTCUT_PREFIX).c_str());
  if (s_recording)
  {
    const ImVec2 a = ImGui::GetItemRectMin();
    const ImVec2 b = ImGui::GetItemRectMax();
    s_frame.copy_item = {a.x, a.y, b.x, b.y};
  }
  if (copy)
  {
    if (Selection())
      CopySelection();
    else if (const Line* line = FindLine(s.menu_line))
      ImGui::SetClipboardText(CopyText(*line).c_str());
  }
  if (ImGui::IsKeyPressed(ImGuiKey_Escape, false))
    ImGui::CloseCurrentPopup();
  ImGui::EndPopup();
}

// A padlock drawn from shapes (no icon font), the height of a text line, at the cursor; hovering
// it says what it means.
void LockIcon(float scale)
{
  const float h = ImGui::GetTextLineHeight();
  const float w = 0.75f * h;
  const ImVec2 item = ImGui::GetCursorScreenPos();
  ImGui::InvisibleButton("##lock", ImVec2(w, h));
  if (ImGui::IsItemHovered())
  {
    ImGui::BeginTooltip();
    ImGui::TextUnformatted("Chat is E2E encrypted.");
    ImGui::EndTooltip();
  }
  // On the menu bar's text line, as the names.
  const ImVec2 p{item.x, item.y + ImGui::GetStyle().FramePadding.y};
  const ImU32 col = ImGui::GetColorU32(SYSTEM_COLOR);
  ImDrawList* draw = ImGui::GetWindowDrawList();
  const float body_top = p.y + 0.45f * h;
  const float cx = p.x + 0.5f * w;
  const float r = 0.3f * w;
  const float thick = std::max(1.5f * scale, 0.1f * h);
  // The shackle: one path, left leg, round top, right leg (the arc starts where the left leg
  // ends; adding that point twice drew a nub at the join).
  draw->PathLineTo({cx - r, body_top});
  draw->PathArcTo({cx, p.y + 0.3f * h}, r, 3.14159265f, 2.0f * 3.14159265f);
  draw->PathLineTo({cx + r, body_top});
  draw->PathStroke(col, ImDrawFlags_None, thick);
  // The body and its keyhole.
  draw->AddRectFilled({p.x, body_top}, {p.x + w, p.y + h}, col, 0.12f * h);
  draw->AddCircleFilled({cx, body_top + 0.27f * h}, 0.09f * h,
                        ImGui::GetColorU32(ImGuiCol_MenuBarBg));
}

// A member who plays on a real Wii (docs/wii.md): the console in its stand seen from the side with
// a Wii Remote in front, in the member's colour before their name. The launcher's picture of it is
// launcher/src/renderer/components/wii_icon.tsx, whose numbers these are: 15 x 17.5 units, lines
// 1.2 wide. Centred on the names' capital letters, its lines on whole pixels. At the smallest text
// as large as the menu bar lets it be: under a pixel a unit the remote is a blot.
void WiiIcon(ImU32 color)
{
  const float line_h = ImGui::GetTextLineHeight();
  const float text_y = ImGui::GetStyle().FramePadding.y;
  const float unit =
      std::max(1.15f * line_h, std::min(17.5f, line_h + 2.0f * text_y - 1.0f)) / 17.5f;
  const float thick = std::max(1.0f, 0.5f * std::floor(2.4f * unit));
  const float w = std::round(15.0f * unit);
  const ImVec2 item = ImGui::GetCursorScreenPos();
  ImGui::InvisibleButton("##wii", ImVec2(w, line_h + text_y));
  if (ImGui::IsItemHovered())
  {
    ImGui::BeginTooltip();
    ImGui::TextUnformatted("Wii");
    ImGui::EndTooltip();
  }
  const ImFontGlyph* const cap = ImGui::GetFontBaked()->FindGlyph('H');
  const float middle = item.y + text_y + 0.5f * (cap->Y0 + cap->Y1);
  // The drawing's lines go from x 1.5 to 14.5 and from y 1.5 to 16.5: its middle is (8, 9).
  // The middle of a line an odd number of pixels wide is in the middle of a pixel.
  const bool odd = std::fmod(std::floor(thick), 2.0f) == 1.0f;
  const auto snap = [odd](float v) { return odd ? std::ceil(v) - 0.5f : std::round(v); };
  const float left = std::round(item.x);
  const auto at = [&](float x, float y) {
    return ImVec2(snap(left + (x - 0.5f) * unit), snap(middle + (y - 9.0f) * unit));
  };
  const ImU32 col = ImGui::GetColorU32(color);
  ImDrawList* draw = ImGui::GetWindowDrawList();
  const auto path = [&](std::initializer_list<ImVec2> points, ImDrawFlags flags) {
    draw->AddPolyline(points.begin(), static_cast<int>(points.size()), col, flags, thick);
  };
  // The front with its disc slot, the side's edges and the stand.
  path({at(3.6f, 1.9f), at(7.4f, 1.5f), at(6.5f, 11.5f), at(2.5f, 11.5f)}, ImDrawFlags_Closed);
  path({at(5.4f, 4.0f), at(5.0f, 8.8f)}, ImDrawFlags_None);
  path({at(7.4f, 1.5f), at(12.0f, 5.0f), at(12.0f, 6.5f)}, ImDrawFlags_None);
  path({at(1.5f, 11.5f), at(6.5f, 11.5f), at(6.5f, 16.5f), at(1.5f, 16.5f)}, ImDrawFlags_Closed);
  path({at(6.5f, 11.5f), at(9.5f, 11.5f)}, ImDrawFlags_None);
  path({at(6.5f, 16.5f), at(9.5f, 16.0f)}, ImDrawFlags_None);
  // The Wii Remote, its A button and a small one below.
  const ImVec2 r0 = at(9.5f, 6.5f);
  const ImVec2 r1 = at(14.5f, 16.5f);
  draw->PathRect(r0, r1, unit);  // AddRect would move it half a pixel in
  draw->PathStroke(col, ImDrawFlags_Closed, thick);
  const float cx = 0.5f * (r0.x + r1.x);
  draw->AddCircleFilled({cx, std::round(r0.y + 0.3f * (r1.y - r0.y))}, 0.85f * unit, col);
  draw->AddCircleFilled({cx, std::round(r0.y + 0.7f * (r1.y - r0.y))}, 0.85f * unit, col);
  if (s_recording)
    s_frame.wii_icons.push_back({item.x, item.y, item.x + w, item.y + line_h + text_y});
}

// Quick chat's D-pad (Online/QuickChat.h), drawn from shapes, `h` high, its top-left at `p`.
void DrawDPadGlyph(ImDrawList* draw, ImVec2 p, float h, ImU32 col, ImU32 hole)
{
  const float arm = std::round(h / 3.0f);
  const float x = std::round(p.x);
  const float y = std::round(p.y + (h - 3.0f * arm) * 0.5f);
  const float round = 0.3f * arm;
  draw->AddRectFilled({x + arm, y}, {x + 2.0f * arm, y + 3.0f * arm}, col, round);
  draw->AddRectFilled({x, y + arm}, {x + 3.0f * arm, y + 2.0f * arm}, col, round);
  draw->AddCircleFilled({x + 1.5f * arm, y + 1.5f * arm}, 0.28f * arm, hole);
}

// Width of the D-pad glyph for a text line.
float DPadWidth()
{
  return 3.0f * std::round(0.8f * ImGui::GetTextLineHeight() / 3.0f);
}

// On the menu bar while quick chat can be used here (the CSS, a message set): the D-pad, its
// tooltip naming it as the title names the chat key.
void QuickChatIcon()
{
  const float h = ImGui::GetTextLineHeight();
  const float w = DPadWidth();
  const ImVec2 item = ImGui::GetCursorScreenPos();
  ImGui::InvisibleButton("##quickchat", ImVec2(w, h));
  if (ImGui::IsItemHovered())
  {
    ImGui::BeginTooltip();
    ImGui::TextUnformatted("Quick Chat (D-Pad)");
    ImGui::EndTooltip();
  }
  DrawDPadGlyph(ImGui::GetWindowDrawList(),
                {item.x, item.y + ImGui::GetStyle().FramePadding.y + 0.1f * h}, 0.8f * h,
                ImGui::GetColorU32(SYSTEM_COLOR), ImGui::GetColorU32(ImGuiCol_MenuBarBg));
}

// Who watches, in the eye's tooltip: "name (code)" in their colours, in columns of 20 when there
// are many, and "+N" for those the list leaves out.
void DrawSpectatorList(const Online::Chat::View& v)
{
  constexpr size_t PER_COLUMN = 20;
  const size_t n = v.watching.size();
  const int columns = static_cast<int>(std::clamp<size_t>((n + PER_COLUMN - 1) / PER_COLUMN, 1, 5));
  if (n > 0 && ImGui::BeginTable("##watching", columns, ImGuiTableFlags_SizingFixedFit))
  {
    const size_t rows = (n + static_cast<size_t>(columns) - 1) / static_cast<size_t>(columns);
    for (size_t row = 0; row < rows; ++row)
    {
      ImGui::TableNextRow();
      for (int col = 0; col < columns; ++col)
      {
        const size_t i = static_cast<size_t>(col) * rows + row;
        ImGui::TableSetColumnIndex(col);
        if (i >= n)
          continue;
        const Online::Chat::Member& m = v.watching[i];
        const std::string who = m.code.empty() ? m.name : fmt::format("{} ({})", m.name, m.code);
        ImGui::PushStyleColor(ImGuiCol_Text, ColorOf(m.color));
        ImGui::TextUnformatted(who.data(), who.data() + who.size());
        ImGui::PopStyleColor();
      }
    }
    ImGui::EndTable();
  }
  if (v.spectators > n)
  {
    const std::string more = fmt::format("+{}", v.spectators - n);
    ImGui::PushStyleColor(ImGuiCol_Text, SYSTEM_COLOR);
    ImGui::TextUnformatted(more.data(), more.data() + more.size());
    ImGui::PopStyleColor();
  }
}

// The eye's width for a text line `h` tall: whole pixels, an even number (its middle on a pixel
// edge, as its top and bottom).
float EyeWidth(float h)
{
  return 2.0f * std::round(0.42f * h);
}

// Spectator chat's place for the padlock (it isn't end-to-end encrypted): an eye drawn from
// shapes and how many watch; hovering it lists who, a click opens (or closes) the Spectators
// window.
void SpectatorsIcon(const Online::Chat::View& v, float scale)
{
  const float h = ImGui::GetTextLineHeight();
  const float eye_w = EyeWidth(h);
  const float gap = 4.0f * scale;
  const std::string count = fmt::format("{}", v.spectators);
  const float count_w = ImGui::CalcTextSize(count.data(), count.data() + count.size()).x;
  const ImVec2 item = ImGui::GetCursorScreenPos();
  if (ImGui::InvisibleButton("##spectators", ImVec2(eye_w + gap + count_w, h)))
  {
    if (s.list && s.list->open)
      Online::SpectatorChat::CloseList();
    else
      Online::SpectatorChat::OpenList();
  }
  const bool hovered = ImGui::IsItemHovered();
  if (s_recording)
  {
    s_frame.spectators_icon = {ImGui::GetItemRectMin().x, ImGui::GetItemRectMin().y,
                               ImGui::GetItemRectMax().x, ImGui::GetItemRectMax().y};
  }
  if (hovered)
  {
    ImGui::BeginTooltip();
    DrawSpectatorList(v);
    ImGui::EndTooltip();
  }
  // On the menu bar's text line, as the names. Filled shapes on whole pixels (a thin outline at
  // this size was a blur): the eye, its iris cut out in the bar's colour, and the pupil.
  const ImVec2 p{item.x, item.y + ImGui::GetStyle().FramePadding.y};
  const ImU32 col = hovered ? ImGui::GetColorU32(ImGuiCol_Text) : ImGui::GetColorU32(SYSTEM_COLOR);
  ImDrawList* draw = ImGui::GetWindowDrawList();
  const float x0 = std::round(p.x);
  const float x1 = x0 + eye_w;
  const float cx = x0 + 0.5f * eye_w;
  const float cy = std::round(p.y + 0.5f * h);
  // A quadratic curve bulges half as far as its control point: the eye is 0.64 of a line tall.
  const float lid = 0.64f * h;
  draw->PathLineTo({x0, cy});
  draw->PathBezierQuadraticCurveTo({cx, cy - lid}, {x1, cy});
  draw->PathBezierQuadraticCurveTo({cx, cy + lid}, {x0, cy});
  draw->PathFillConvex(col);
  draw->AddCircleFilled({cx, cy}, std::max(0.2f * h, 2.0f), ImGui::GetColorU32(ImGuiCol_MenuBarBg));
  draw->AddCircleFilled({cx, cy}, std::max(0.11f * h, 1.2f), col);
  draw->AddText({x1 + gap, p.y}, col, count.data(), count.data() + count.size());
}

// The widest "name (code)" a spectator can have, at the current font size: a display name is at
// most 15 printable ASCII, hiragana or katakana characters and a connect code at most 8 (up to 4
// letters, '#', up to 3 digits, or 3 letters and 4 digits; server/crates/common/src/codes.rs).
// Every character the widest one allowed, each part measured in the font.
float WidestSpectatorRow()
{
  static float s_size = -1.0f;
  static float s_width = 0.0f;
  const float size = ImGui::GetFontSize();
  if (size == s_size)
    return s_width;
  ImFontBaked* const font = ImGui::GetFontBaked();
  const auto widest = [font](ImWchar first, ImWchar last) {
    float w = 0.0f;
    for (ImWchar c = first; c <= last; ++c)
    {
      if (c != '\\' && c != '`')
        w = std::max(w, font->GetCharAdvance(c));
    }
    return w;
  };
  constexpr int NAME_CHARS = 15;
  const float name_char =
      std::max({widest(0x20, 0x7E), widest(0x3041, 0x3093), widest(0x30A1, 0x30F4),
                widest(0x30FB, 0x30FC)});
  const float letter = widest('A', 'Z');
  const float digit = widest('0', '9');
  const float code =
      std::max(4.0f * letter + 3.0f * digit, 3.0f * letter + 4.0f * digit) +
      font->GetCharAdvance('#');
  s_width = NAME_CHARS * name_char + font->GetCharAdvance(' ') + font->GetCharAdvance('(') + code +
            font->GetCharAdvance(')');
  s_size = size;
  return s_width;
}

// The Spectators window (a click on the eye): everyone watching, loaded a page at a time as it is
// scrolled to the end of what is there ("..." while there is more), and only the rows on screen
// drawn, so thousands of names cost no more than a screenful. Next to the chat window when opened.
void DrawSpectatorsWindow(float scale, ImVec2 chat_pos, ImVec2 chat_size)
{
  if (auto l = Online::SpectatorChat::GetList(s.list_serial))
  {
    s.list_serial = l->serial;
    s.list = std::move(*l);
  }
  if (!s.list || !s.list->open)
    return;
  const ImGuiIO& io = ImGui::GetIO();
  const ImGuiStyle& style = ImGui::GetStyle();
  const float line = ImGui::GetTextLineHeightWithSpacing();
  // Exactly as wide as the widest name can be (and its scrollbar); only its height can change.
  const float width = std::ceil(WidestSpectatorRow() + 2.0f * style.WindowPadding.x +
                                style.ScrollbarSize + 2.0f * style.WindowBorderSize);
  const ImVec2 size{width, 14.0f * line};
  const float gap = 8.0f * scale;
  ImVec2 pos{chat_pos.x + chat_size.x + gap, chat_pos.y};
  if (pos.x + size.x > io.DisplaySize.x)
    pos.x = std::max(0.0f, chat_pos.x - size.x - gap);
  ImGui::SetNextWindowPos(pos, ImGuiCond_Appearing);
  ImGui::SetNextWindowSize(size, ImGuiCond_Appearing);
  ImGui::SetNextWindowSizeConstraints({width, 4.0f * line}, {width, FLT_MAX});
  bool open = true;
  if (ImGui::Begin("Spectators###SpectatorsList", &open,
                   ImGuiWindowFlags_NoCollapse | ImGuiWindowFlags_NoSavedSettings))
  {
    const auto& names = s.list->names;
    int drawn = 0;
    ImGuiListClipper clipper;
    clipper.Begin(static_cast<int>(names.size()));
    while (clipper.Step())
    {
      for (int i = clipper.DisplayStart; i < clipper.DisplayEnd; ++i)
      {
        const Online::Chat::Member& m = names[static_cast<size_t>(i)];
        const std::string who = m.code.empty() ? m.name : fmt::format("{} ({})", m.name, m.code);
        ImGui::PushStyleColor(ImGuiCol_Text, ColorOf(m.color));
        ImGui::TextUnformatted(who.data(), who.data() + who.size());
        ImGui::PopStyleColor();
        ++drawn;
      }
    }
    clipper.End();
    if (s.list->more || s.list->loading)
    {
      ImGui::PushStyleColor(ImGuiCol_Text, SYSTEM_COLOR);
      ImGui::TextUnformatted("...");
      ImGui::PopStyleColor();
      // Scrolled to the end of what is loaded: the next page.
      if (ImGui::IsItemVisible() && !s.list->loading)
        Online::SpectatorChat::LoadMore();
    }
    if (s_recording)
    {
      const ImVec2 wp = ImGui::GetWindowPos();
      const ImVec2 ws = ImGui::GetWindowSize();
      s_frame.spectators_window = {wp.x, wp.y, ws.x, ws.y};
      s_frame.spectators_rows = drawn;
      s_frame.spectators_loaded = static_cast<int>(names.size());
      s_frame.spectators_more = s.list->more;
    }
  }
  ImGui::End();
  if (!open)
    Online::SpectatorChat::CloseList();
}

// Spectator chat's menu bar after Options: nobody's names (a crowd), only the eye at the right.
void DrawMenuBarSpectators(float scale)
{
  const auto& v = *s.view;
  const std::string count = fmt::format("{}", v.spectators);
  const float w = EyeWidth(ImGui::GetTextLineHeight()) + 4.0f * scale +
                  ImGui::CalcTextSize(count.data(), count.data() + count.size()).x;
  const float right = ImGui::GetCursorPosX() + ImGui::GetContentRegionAvail().x;
  if (right - w > ImGui::GetCursorPosX() + 8.0f * scale)
    ImGui::SetCursorPosX(right - w);
  SpectatorsIcon(v, scale);
}

// In the menu bar after Options: the other players' names (click: their menu), then the room's
// code (or the opponent's connect code) at the right with the padlock after it.
void DrawMenuBarPlayers(float scale)
{
  const auto& v = *s.view;
  if (v.spectate)
  {
    DrawMenuBarSpectators(scale);
    return;
  }
  bool anyone = false;
  for (const Online::Chat::Member& m : v.members)
  {
    if (m.is_me)
      continue;
    anyone = true;
    ImGui::PushID(m.uid.c_str());
    if (m.wii)
    {
      WiiIcon(ColorOf(m.color));
      ImGui::SameLine(0.0f, 5.0f * scale);
    }
    // On the menu bar's text line (Options' label sits FramePadding.y below the item's top).
    NameButton(m.name, ColorOf(m.color), m.uid, true, ImGui::GetStyle().FramePadding.y);
    if (m.hidden || !m.has_key)
    {
      ImGui::PushStyleColor(ImGuiCol_Text, SYSTEM_COLOR);
      ImGui::TextUnformatted(m.hidden ? "(ignored)" : "(connecting)");
      ImGui::PopStyleColor();
    }
    ImGui::PopID();
  }
  if (!anyone)
  {
    ImGui::PushStyleColor(ImGuiCol_Text, SYSTEM_COLOR);
    ImGui::TextUnformatted("Nobody else here yet");
    ImGui::PopStyleColor();
  }
  // What doesn't fit after the names goes, the code first, then the padlock; the D-pad stays as
  // long as it fits, since it says quick chat can be used here.
  const float gap = 6.0f * scale;
  const float lock_w = 0.75f * ImGui::GetTextLineHeight();
  const float code_w =
      v.code.empty() ? 0.0f : ImGui::CalcTextSize(v.code.data(), v.code.data() + v.code.size()).x;
  const bool quick = Online::QuickChat::Usable(Common::Timer::NowMs());
  const float right = ImGui::GetCursorPosX() + ImGui::GetContentRegionAvail().x;
  const float min_start = ImGui::GetCursorPosX() + 8.0f * scale;
  bool code = !v.code.empty();
  bool lock = true;
  const auto start = [&] {
    const float after_quick = (code ? code_w + gap : 0.0f) + (lock ? lock_w : 0.0f);
    const float quick_w = quick ? DPadWidth() + (after_quick > 0.0f ? 2.0f * gap : 0.0f) : 0.0f;
    return right - quick_w - after_quick;
  };
  if (start() <= min_start)
    code = false;
  if (quick && start() <= min_start)
    lock = false;
  if (start() <= min_start)
    return;
  ImGui::SetCursorPosX(start());
  if (quick)
  {
    QuickChatIcon();
    if (code || lock)
      ImGui::SameLine(0.0f, 2.0f * gap);
  }
  if (code)
  {
    ImGui::PushStyleColor(ImGuiCol_Text, SYSTEM_COLOR);
    ImGui::TextUnformatted(v.code.data(), v.code.data() + v.code.size());
    ImGui::PopStyleColor();
    ImGui::SameLine(0.0f, gap);
  }
  if (lock)
    LockIcon(scale);
}

void DrawMemberMenu()
{
  if (s.open_menu)
  {
    ImGui::OpenPopup("##member");
    s.open_menu = false;
  }
  if (!ImGui::BeginPopup("##member"))
    return;
  const Online::Chat::Member* m = FindMember(s.menu_uid);
  if (s_recording)
  {
    s_frame.member_menu_open = true;
    s_frame.menu_uid = s.menu_uid;
  }
  if (!m || ImGui::IsKeyPressed(ImGuiKey_Escape, false))
  {
    ImGui::CloseCurrentPopup();
    ImGui::EndPopup();
    return;
  }
  const std::string who = m->code.empty() ? m->name : fmt::format("{} ({})", m->name, m->code);
  ImGui::PushStyleColor(ImGuiCol_Text, ColorOf(m->color));
  ImGui::TextUnformatted(who.data(), who.data() + who.size());
  ImGui::PopStyleColor();
  ImGui::Separator();
  if (!s.confirm_report)
  {
    const bool toggled = ImGui::MenuItem(m->hidden ? "Unignore user" : "Ignore user");
    if (s_recording)
    {
      s_frame.ignore_item = {ImGui::GetItemRectMin().x, ImGui::GetItemRectMin().y,
                             ImGui::GetItemRectMax().x, ImGui::GetItemRectMax().y};
    }
    if (toggled)
    {
      // Ignoring starts from all of their messages covered again.
      if (!m->hidden)
        s.revealed.clear();
      Online::Chat::SetHidden(m->uid, !m->hidden);
      ImGui::CloseCurrentPopup();
    }
    // It leaves the menu open for the question below: a menu item closes its popup, and the next
    // click on a name starts the menu without the question, so no report was ever sent.
    ImGui::PushItemFlag(ImGuiItemFlags_AutoClosePopups, false);
    if (ImGui::MenuItem("Report..."))
      s.confirm_report = true;
    ImGui::PopItemFlag();
    if (s_recording)
    {
      s_frame.report_item = {ImGui::GetItemRectMin().x, ImGui::GetItemRectMin().y,
                             ImGui::GetItemRectMax().x, ImGui::GetItemRectMax().y};
    }
  }
  else
  {
    ImGui::TextUnformatted("Send their recent messages to the moderators?");
    const bool report = ImGui::Button("Report");
    if (s_recording)
    {
      s_frame.report_button = {ImGui::GetItemRectMin().x, ImGui::GetItemRectMin().y,
                               ImGui::GetItemRectMax().x, ImGui::GetItemRectMax().y};
    }
    if (report)
    {
      if (!Online::Chat::Report(m->uid, ""))
        SetNotice("Nothing to report.");
      ImGui::CloseCurrentPopup();
    }
    ImGui::SameLine();
    if (ImGui::Button("Cancel"))
      ImGui::CloseCurrentPopup();
  }
  ImGui::EndPopup();
}

// Clipboard text as the box takes it: line breaks and tabs become spaces, other controls and
// invalid UTF-8 are dropped, and at most `max_code_points` code points and `max_bytes` bytes.
std::string ForTheBox(std::string_view clip, size_t max_code_points, size_t max_bytes)
{
  std::string out;
  size_t code_points = 0;
  size_t pos = 0;
  while (pos < clip.size() && code_points < max_code_points)
  {
    const size_t start = pos;
    const auto c = Online::ChatText::DecodeUtf8(clip, &pos);
    if (!c)
    {
      ++pos;
      continue;
    }
    std::string_view bytes = clip.substr(start, pos - start);
    if (*c == '\n' || *c == '\r' || *c == '\t')
      bytes = " ";
    else if (*c < 0x20 || *c == 0x7F)
      continue;
    if (out.size() + bytes.size() > max_bytes)
      break;
    out.append(bytes);
    ++code_points;
  }
  return out;
}

// The box's callback, every frame it has focus: the menu's edit, Ctrl+W, the length limit, and
// the selection kept for the menu.
int BoxCallback(ImGuiInputTextCallbackData* data)
{
  namespace CT = Online::ChatText;
  const auto text = [data] {
    return std::string_view(data->Buf, static_cast<size_t>(data->BufTextLen));
  };
  if (s.edit != Edit::None)
  {
    const int a = std::clamp(std::min(s.sel_start, s.sel_end), 0, data->BufTextLen);
    const int b = std::clamp(std::max(s.sel_start, s.sel_end), 0, data->BufTextLen);
    switch (s.edit)
    {
    case Edit::Cut:
      data->DeleteChars(a, b - a);
      break;
    case Edit::Paste:
    {
      const char* clip = ImGui::GetClipboardText();
      data->DeleteChars(a, b - a);
      data->CursorPos = a;
      const size_t used_bytes = text().size();
      const size_t used_code_points = CT::CountCodePoints(text());
      const std::string paste =
          ForTheBox(clip ? clip : "",
                    CT::MAX_MESSAGE_CODE_POINTS - std::min(used_code_points,
                                                           CT::MAX_MESSAGE_CODE_POINTS),
                    CT::MAX_MESSAGE_BYTES - std::min(used_bytes, CT::MAX_MESSAGE_BYTES));
      data->InsertChars(a, paste.data(), paste.data() + paste.size());
      break;
    }
    case Edit::SelectAll:
      data->SelectAll();
      data->CursorPos = data->BufTextLen;
      break;
    case Edit::Restore:
      data->SelectionStart = a;
      data->SelectionEnd = b;
      data->CursorPos = b;
      break;
    case Edit::End:
      data->CursorPos = data->BufTextLen;
      data->SelectionStart = data->SelectionEnd = data->CursorPos;
      break;
    case Edit::None:
      break;
    }
    s.edit = Edit::None;
  }
  if (s.delete_word)
  {
    // Ctrl+W, as in a terminal: the selection if there is one, else back to the word's start.
    s.delete_word = false;
    if (data->HasSelection())
    {
      const int a = std::min(data->SelectionStart, data->SelectionEnd);
      data->DeleteChars(a, std::abs(data->SelectionEnd - data->SelectionStart));
    }
    else
    {
      const int cursor = std::clamp(data->CursorPos, 0, data->BufTextLen);
      const int start =
          static_cast<int>(CT::WordRuboutStart(text(), static_cast<size_t>(cursor)));
      data->DeleteChars(start, cursor - start);
    }
  }
  // At most 100 code points (the cleaner's limit), cut on a code point boundary.
  const std::string_view kept =
      CT::Truncate(text(), CT::MAX_MESSAGE_CODE_POINTS, CT::MAX_MESSAGE_BYTES);
  if (kept.size() < text().size())
  {
    data->DeleteChars(static_cast<int>(kept.size()),
                      static_cast<int>(text().size() - kept.size()));
  }
  s.sel_start = data->SelectionStart;
  s.sel_end = data->SelectionEnd;
  return 0;
}

// The box's right-click menu. Returns whether it is open. Must follow the box (the last item).
bool DrawBoxMenu()
{
  if (ImGui::IsItemClicked(ImGuiMouseButton_Right))
    s.menu_was_typing = s.was_typing;
  if (!ImGui::BeginPopupContextItem("##boxmenu"))
    return false;
  const std::string_view text(s.input.data());
  const int len = static_cast<int>(text.size());
  const int a = std::clamp(std::min(s.sel_start, s.sel_end), 0, len);
  const int b = std::clamp(std::max(s.sel_start, s.sel_end), 0, len);
  // The selection only counts if the box had focus (it isn't drawn otherwise).
  const bool selection = s.menu_was_typing && a < b;
  const std::string selected(text.substr(static_cast<size_t>(a), static_cast<size_t>(b - a)));
  const char* clip = ImGui::GetClipboardText();
  const bool can_paste = clip && clip[0] != '\0' && len < Online::ChatText::MAX_MESSAGE_BYTES;
  const auto item = [](const char* label, char key, bool enabled) {
    return ImGui::MenuItem(label, fmt::format("{}{}", SHORTCUT_PREFIX, key).c_str(), false,
                           enabled);
  };
  Edit edit = Edit::None;
  bool chosen = false;
  if (item("Cut", 'X', selection))
  {
    ImGui::SetClipboardText(selected.c_str());
    edit = Edit::Cut;
    chosen = true;
  }
  if (item("Copy", 'C', selection))
  {
    ImGui::SetClipboardText(selected.c_str());
    edit = Edit::Restore;
    chosen = true;
  }
  if (item("Paste", 'V', can_paste))
  {
    if (!s.menu_was_typing)
      s.sel_start = s.sel_end = len;  // at the end, where the cursor shows when the box opens
    edit = Edit::Paste;
    chosen = true;
  }
  ImGui::Separator();
  if (item("Select all", 'A', len > 0))
  {
    edit = Edit::SelectAll;
    chosen = true;
  }
  if (chosen)
  {
    // Done by the box's callback once it has focus again (the menu took it).
    s.edit = edit;
    s.focus_input = true;
    s.refocus_frames = REFOCUS_FRAMES;
  }
  if (ImGui::IsKeyPressed(ImGuiKey_Escape, false))
    ImGui::CloseCurrentPopup();
  ImGui::EndPopup();
  return true;
}

void Submit()
{
  const std::string text(s.input.data());
  switch (Online::Chat::Send(text))
  {
  case Online::Chat::SendResult::Sent:
  case Online::Chat::SendResult::Empty:
    s.input.fill(0);
    break;
  case Online::Chat::SendResult::NoGroup:
    // (Spectating: the stream is over. accounts' words for a spectator not watching.)
    SetNotice(s.view && s.view->spectate ? "Watch the game to chat." : "Not in a room or match.");
    break;
  case Online::Chat::SendResult::NoReaders:
    SetNotice("Nobody can read chat yet.");
    break;
  case Online::Chat::SendResult::TooFast:
    SetNotice("You're sending messages too fast.");
    break;
  }
}

// The game's keyboard and mouse while the box has the keyboard (the engine's hook).
void BlockKeyboardMouse(bool blocked)
{
  if (const auto& block = BrawlOnline::UI::GetHooks().block_keyboard_mouse)
    block(blocked);
}

void StopTyping()
{
  s.was_typing = false;
  s.refocus_frames = 0;
  s.edit = Edit::None;
  s_typing = false;
  BlockKeyboardMouse(false);
}

// A new view: what changed for the ignored-players collapse.
void OnNewView()
{
  const bool ignored = AllOthersIgnored(*s.view);
  if (s.view->group_number != s.group_number)
  {
    // A new group: collapsed if everyone else in it is ignored, else open again if it was only
    // collapsed for the last group's ignored players.
    s.group_number = s.view->group_number;
    s.collapse = ignored;
    s.expand = !ignored && s.auto_collapsed;
  }
  else if (ignored && !s.all_ignored)
  {
    // The player (here or in the launcher) ignored the last one they were hearing from.
    s.collapse = true;
    s.expand = false;
  }
  s.all_ignored = ignored;
}
}  // namespace

void SetClipboard(Clipboard clipboard)
{
  std::lock_guard lk(s_clipboard_mutex);
  s_clipboard = std::move(clipboard);
}

void InstallClipboard()
{
  ImGuiPlatformIO& pio = ImGui::GetPlatformIO();
  if (pio.Platform_GetClipboardTextFn != nullptr && s_default_get_clipboard == nullptr)
  {
    s_default_get_clipboard = pio.Platform_GetClipboardTextFn;
    s_default_set_clipboard = pio.Platform_SetClipboardTextFn;
  }
  pio.Platform_GetClipboardTextFn = [](ImGuiContext* ctx) -> const char* {
    std::function<std::string()> get;
    {
      std::lock_guard lk(s_clipboard_mutex);
      get = s_clipboard.get;
    }
    if (!get)
      return s_default_get_clipboard ? s_default_get_clipboard(ctx) : nullptr;
    s_clipboard_text = get();
    return s_clipboard_text.c_str();
  };
  pio.Platform_SetClipboardTextFn = [](ImGuiContext* ctx, const char* text) {
    std::function<void(const std::string&)> set;
    {
      std::lock_guard lk(s_clipboard_mutex);
      set = s_clipboard.set;
    }
    if (set)
      set(text ? text : "");
    else if (s_default_set_clipboard)
      s_default_set_clipboard(ctx, text);
  };
}

void SetFont(ImFont* font)
{
  s_font = font;
}

void Activate()
{
  s_activate = true;
}

std::string KeyLabel(std::string_view expression)
{
  constexpr std::string_view SPACES = " \t\r\n";
  const size_t first = expression.find_first_not_of(SPACES);
  if (first == std::string_view::npos)
    return "";
  expression = expression.substr(first, expression.find_last_not_of(SPACES) - first + 1);
  // One key: `name` or a bare name, its device qualifier ("DInput/0/Keyboard Mouse:") dropped.
  std::string_view name;
  if (expression.size() >= 2 && expression.front() == '`' && expression.back() == '`' &&
      expression.substr(1, expression.size() - 2).find('`') == std::string_view::npos)
  {
    name = expression.substr(1, expression.size() - 2);
  }
  else if (std::ranges::all_of(expression, [](char c) {
             return (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
                    c == '_';
           }))
  {
    name = expression;
  }
  else
  {
    return std::string(expression);
  }
  name = name.substr(name.rfind(':') + 1);
  if (name.size() == 1 && std::isalnum(static_cast<unsigned char>(name[0])))
    return std::string(1, static_cast<char>(std::toupper(static_cast<unsigned char>(name[0]))));
  // DirectInput's (Windows), Quartz's (macOS) and XInput2's (Linux, XKeysymToString) names; a name
  // that is its own label ("-", "F5", "ESCAPE") is shown as it is.
  using Name = std::pair<std::string_view, std::string_view>;
  static constexpr Name NAMES[] = {
      {"RETURN", "Enter"},   {"Return", "Enter"},      {"TAB", "Tab"},
      {"SPACE", "Space"},    {"space", "Space"},       {"GRAVE", "`"},
      {"Tilde", "`"},        {"grave", "`"},           {"MINUS", "-"},
      {"minus", "-"},        {"EQUALS", "="},          {"equal", "="},
      {"LBRACKET", "["},     {"bracketleft", "["},     {"RBRACKET", "]"},
      {"bracketright", "]"}, {"BACKSLASH", "\\"},      {"backslash", "\\"},
      {"SEMICOLON", ";"},    {"semicolon", ";"},       {"APOSTROPHE", "'"},
      {"apostrophe", "'"},   {"COMMA", ","},           {"comma", ","},
      {"PERIOD", "."},       {"period", "."},          {"SLASH", "/"},
      {"slash", "/"},        {"exclam", "!"},          {"quotedbl", "\""},
      {"numbersign", "#"},   {"dollar", "$"},          {"percent", "%"},
      {"ampersand", "&"},    {"parenleft", "("},       {"parenright", ")"},
      {"asterisk", "*"},     {"plus", "+"},            {"colon", ":"},
      {"less", "<"},         {"greater", ">"},         {"question", "?"},
      {"at", "@"},           {"asciicircum", "^"},     {"underscore", "_"},
      {"braceleft", "{"},    {"bar", "|"},             {"braceright", "}"},
      {"asciitilde", "~"},
  };
  const auto it = std::ranges::find(NAMES, name, &Name::first);
  return std::string(it != std::end(NAMES) ? it->second : name);
}

void SetChatKey(std::string_view expression)
{
  std::string label = KeyLabel(expression);
  // Never "##" in the window's title (ImGui reads it as an id).
  if (label.find("##") != std::string::npos)
    label.clear();
  std::lock_guard lk(s_key_mutex);
  s_key_label = std::move(label);
}

void SetTopLeftBoxRight(float right)
{
  s_top_left_right = right;
}

float CornerBarBottom()
{
  return s_corner_bar_bottom;
}

bool ShowsLines()
{
  return s_lines_shown;
}

bool IsTyping()
{
  return s_typing;
}

void ResetForTesting()
{
  s = UiState{};
  s_fade_after_ms = 0;
  TakeRecordedFrames();
  SetRecording(true);
}

TestFrame LastFrameForTesting()
{
  std::lock_guard lk(s_frames_mutex);
  return s_frames.empty() ? TestFrame{} : s_frames.back();
}

void SetRecording(bool on)
{
  s_recording = on;
}

std::vector<TestFrame> TakeRecordedFrames()
{
  std::lock_guard lk(s_frames_mutex);
  std::vector<TestFrame> out(s_frames.begin(), s_frames.end());
  s_frames.clear();
  return out;
}

namespace
{
void DisplayFrame(float scale);

// Quick chat (Online/QuickChat.h): its menu over the CSS, in the player's colour; a message it
// couldn't send says why, under its messages and in the window as a typed one would.
void DrawQuickChat(float scale, float font_px, u64 now)
{
  Online::QuickChat::SetChatShown(!s.view->spectate, now);
  auto result = Online::QuickChat::Result::None;
  const Online::QuickChat::View qc = Online::QuickChat::Tick(now, &result);
  switch (result)
  {
  case Online::QuickChat::Result::None:
    break;
  case Online::QuickChat::Result::Sent:
    s.quick_notice.clear();
    break;
  case Online::QuickChat::Result::NoGroup:
    s.quick_notice = "Not in a room or match.";
    break;
  case Online::QuickChat::Result::NoReaders:
    s.quick_notice = "Nobody can read chat yet.";
    break;
  case Online::QuickChat::Result::TooFast:
    s.quick_notice = "You're sending messages too fast.";
    break;
  }
  if (!s.quick_notice.empty() && result != Online::QuickChat::Result::None)
    SetNotice(s.quick_notice);
  if (qc.state != Online::QuickChat::View::State::Open)
    s.quick_notice.clear();
  int color = 0;
  for (const Online::Chat::Member& m : s.view->members)
  {
    if (m.is_me)
      color = m.color;
  }
  const BrawlOnline::UI::QuickChatUI::Drawn drawn =
      BrawlOnline::UI::QuickChatUI::Draw(qc, scale, font_px, ColorOf(color), s.quick_notice, now);
  if (s_recording)
  {
    s_frame.quick_chat = drawn.shown ? static_cast<int>(qc.state) : 0;
    s_frame.quick_chat_group = qc.group;
    s_frame.quick_chat_rect = drawn.rect;
  }
}
}

namespace
{
// "v0.7.1" from the engine's version ("0.7.1", "v0.7.1+771c27b"); empty when it is no version (our
// Dolphin's is a commit).
std::string ShownVersion(std::string v)
{
  v = v.substr(0, v.find_first_of("+ "));
  if (!v.empty() && v[0] == 'v')
    v.erase(v.begin());
  const bool version = !v.empty() && std::isdigit(static_cast<unsigned char>(v[0])) &&
                       std::ranges::count(v, '.') == 2 &&
                       std::ranges::all_of(v, [](char c) { return std::isdigit(static_cast<unsigned char>(c)) || c == '.'; });
  return version ? "v" + v : std::string();
}

// EmissaryRecomp's "Update Available" (Online::Rooms::GetEmissaryUpdate, mm's emissary-update;
// docs/design/brawl-recompiled.md §16): a small box in the bottom-right corner of the picture,
// "Update Available" / "v0.7.1 → v0.7.2" / Update Now, and an X that hides it until a newer
// release. Only while the game isn't busy (never in a match, a search or a set); Update Now asks
// the launcher (game-status.json), which closes the game and starts the new version.
std::string s_update_dismissed;

void DrawEmissaryUpdate(float scale)
{
  const Online::Rooms::EmissaryUpdate update = Online::Rooms::GetEmissaryUpdate();
  if (update.version.empty() || update.busy || update.version == s_update_dismissed || !s_font)
    return;
  const ImGuiIO& io = ImGui::GetIO();
  const float font_px = FontPx(io.DisplaySize.y, scale) * TextSizePercent() / 100.0f;
  const float main_scale = ImGui::GetStyle().FontScaleMain > 0 ? ImGui::GetStyle().FontScaleMain : 1.0f;
  ImGui::PushFont(s_font, font_px / main_scale);
  const auto& game_rect = BrawlOnline::UI::GetHooks().game_rect;
  BrawlOnline::UI::Rect r = game_rect ? game_rect() : BrawlOnline::UI::Rect{};
  if (r.right <= r.left || r.bottom <= r.top)
    r = {0, 0, static_cast<int>(io.DisplaySize.x), static_cast<int>(io.DisplaySize.y)};
  const float margin = 12.0f * scale;
  ImGui::SetNextWindowPos(ImVec2(r.right - margin, r.bottom - margin), ImGuiCond_Always,
                          ImVec2(1.0f, 1.0f));
  ImGui::SetNextWindowBgAlpha(0.92f);
  ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(0.8f * font_px, 0.6f * font_px));
  ImGui::PushStyleVar(ImGuiStyleVar_WindowRounding, 0.35f * font_px);
  constexpr ImGuiWindowFlags flags =
      ImGuiWindowFlags_NoTitleBar | ImGuiWindowFlags_NoResize | ImGuiWindowFlags_NoMove |
      ImGuiWindowFlags_NoCollapse | ImGuiWindowFlags_NoSavedSettings |
      ImGuiWindowFlags_AlwaysAutoResize | ImGuiWindowFlags_NoFocusOnAppearing |
      ImGuiWindowFlags_NoNav | ImGuiWindowFlags_NoScrollbar;
  if (ImGui::Begin("###EmissaryUpdate", nullptr, flags))
  {
    const char* arrow = s_font->IsGlyphInFont(0x2192) ? " → " : " -> ";
    const std::string from = ShownVersion(BrawlOnline::ThisEngine().version);
    const std::string versions =
        from.empty() ? update.version : fmt::format("{}{}{}", from, arrow, update.version);
    const float x_size = ImGui::GetTextLineHeight();
    ImGui::TextUnformatted("Update Available");
    // The X at the right of the first line.
    const float right = std::max(ImGui::CalcTextSize(versions.c_str()).x,
                                 ImGui::CalcTextSize("Update Available").x + x_size * 1.6f);
    ImGui::SameLine(ImGui::GetStyle().WindowPadding.x + right - x_size);
    const ImVec2 p = ImGui::GetCursorScreenPos();
    if (ImGui::InvisibleButton("##dismiss", ImVec2(x_size, x_size)))
      s_update_dismissed = update.version;
    const ImU32 x_col = ImGui::GetColorU32(ImGui::IsItemHovered() ? ImGuiCol_Text : ImGuiCol_TextDisabled);
    const float pad = x_size * 0.28f;
    ImDrawList* dl = ImGui::GetWindowDrawList();
    dl->AddLine(ImVec2(p.x + pad, p.y + pad), ImVec2(p.x + x_size - pad, p.y + x_size - pad), x_col,
                1.5f * scale);
    dl->AddLine(ImVec2(p.x + x_size - pad, p.y + pad), ImVec2(p.x + pad, p.y + x_size - pad), x_col,
                1.5f * scale);
    ImGui::PushStyleColor(ImGuiCol_Text, ImGui::GetColorU32(ImGuiCol_TextDisabled));
    ImGui::TextUnformatted(versions.c_str());
    ImGui::PopStyleColor();
    ImGui::Dummy(ImVec2(0, 0.15f * font_px));
    ImGui::BeginDisabled(update.requested);
    if (ImGui::Button(update.requested ? "Updating###UpdateNow" : "Update Now###UpdateNow",
                      ImVec2(right, 0)))
    {
      Online::Rooms::RequestEmissaryUpdate();
    }
    ImGui::EndDisabled();
  }
  ImGui::End();
  ImGui::PopStyleVar(2);
  ImGui::PopFont();
}
}  // namespace

void Display(float scale)
{
  DrawEmissaryUpdate(scale);
  if (!s_recording)
  {
    DisplayFrame(scale);
    return;
  }
  const ImGuiIO& io = ImGui::GetIO();
  s_frame = {};
  s_frame.frame = ImGui::GetFrameCount();
  s_frame.display_w = io.DisplaySize.x;
  s_frame.display_h = io.DisplaySize.y;
  s_frame.mouse_x = io.MousePos.x;
  s_frame.mouse_y = io.MousePos.y;
  for (int i = 0; i < 3; ++i)
    s_frame.mouse_down |= io.MouseDown[i] ? 1 << i : 0;
  DisplayFrame(scale);
  s_frame.typing = s.was_typing;
  std::lock_guard lk(s_frames_mutex);
  s_frames.push_back(s_frame);
  while (s_frames.size() > MAX_RECORDED_FRAMES)
    s_frames.pop_front();
}

namespace
{
void DisplayFrame(float scale)
{
  // Let go of while the lines weren't drawn (folded, hidden): no selection is being dragged.
  if (!ImGui::IsMouseDown(ImGuiMouseButton_Left))
    s.selecting = false;
  if (auto view = Online::Chat::GetView(s.serial))
  {
    s.serial = view->serial;
    s.view = std::move(view);
    std::erase_if(s.revealed, [](u64 id) {
      return std::ranges::none_of(s.view->lines, [id](const Line& l) { return l.id == id; });
    });
    const u64 newest = s.view->lines.empty() ? 0 : s.view->lines.back().id;
    if (newest != s.newest_line)
    {
      s.newest_line = newest;
      if (s.at_bottom)
        s.scroll_to_bottom = true;
    }
    OnNewView();
  }
  const bool in_match = Online::Rooms::GetScreen() == Online::Rooms::Screen::Match;
  s_corner_bar_bottom = 0;
  const bool shown = s.view && s.view->active && !Config::Get(Config::ONLINE_DISABLE_CHAT);
  if (!shown)
  {
    Online::QuickChat::SetChatShown(false, Common::Timer::NowMs());
    s_lines_shown = false;
    s_activate = false;
    StopTyping();
    // Opened by the chat key when it went: folded again when it comes back.
    if (s.peek)
    {
      s.peek = false;
      s.fold_back = true;
    }
    return;
  }

  const ImGuiIO& io = ImGui::GetIO();
  const u64 now = Common::Timer::NowMs();
  const float font_px = FontPx(io.DisplaySize.y, scale) * TextSizePercent() / 100.0f;
  // PushFont's size is before the style's scale (the backbuffer scale).
  const float main_scale = ImGui::GetStyle().FontScaleMain > 0 ? ImGui::GetStyle().FontScaleMain : 1.0f;
  ImGui::PushFont(s_font, font_px / main_scale);
  DrawQuickChat(scale, font_px, now);

  // Folded or not as ImGui will draw it unless told otherwise: a click on the collapse arrow last
  // frame takes effect in this Begin. That is the player's: the chat key's opening ends.
  const ImGuiWindow* const window = ImGui::FindWindowByName(WINDOW_ID);
  bool collapsed = window && window->Collapsed != window->WantCollapseToggle;
  if (window && window->WantCollapseToggle)
    s.peek = false;

  // Where: the saved place (fractions of the window), else the default; again when the window
  // changes size.
  bool place = false;
  if (!s.placed || io.DisplaySize.x != s.display.x || io.DisplaySize.y != s.display.y)
  {
    s.display = io.DisplaySize;
    s.applied =
        LoadGeometry(io.DisplaySize).value_or(DefaultGeometry(io.DisplaySize, scale, font_px));
    if (!Config::Get(Config::ONLINE_CHAT_IN_MATCHES))
    {
      // "Show during matches" was turned off, an option there is no more: folded instead.
      s.applied.collapsed = true;
      Config::DeleteKey(Config::GetActiveLayerForConfig(Config::ONLINE_CHAT_IN_MATCHES),
                        Config::ONLINE_CHAT_IN_MATCHES);
      SaveGeometry(s.applied, io.DisplaySize);
    }
    collapsed = (s.applied.collapsed || s.auto_collapsed) && !s.peek;
    s.placed = true;
    place = true;
  }
  if (s.fold_back)
  {
    collapsed = true;
    s.fold_back = false;
  }
  if (s.collapse)
  {
    // Not saved: the next group opens as the player left it.
    collapsed = true;
    s.auto_collapsed = true;
    s.collapse = false;
    s.peek = false;
  }
  else if (s.expand)
  {
    collapsed = s.applied.collapsed && !s.peek;
    s.auto_collapsed = false;
    s.expand = false;
  }
  if (s_activate.exchange(false))
  {
    // Folded: open until the box lets go of the keyboard.
    if (collapsed)
      s.peek = true;
    collapsed = false;
    // The hotkey's own key press must not land in the box.
    ImGui::GetIO().ClearInputKeys();
    s.focus_input = true;
    s.refocus_frames = REFOCUS_FRAMES;
  }

  const int unread = collapsed ? UnreadCount() : 0;
  // Folded with quick chat usable: the D-pad at the title bar's end (QuickChatIcon).
  const bool quick_folded = collapsed && Online::QuickChat::Usable(now);
  const std::string title = Title(unread);
  ImGui::SetNextWindowCollapsed(collapsed, ImGuiCond_Always);
  if (collapsed)
  {
    // The title bar alone, as wide as its text, at the top of the screen right of the FPS box
    // (PerformanceMetrics' 8 px from the edges), as a taskbar's entry.
    const ImGuiStyle& style = ImGui::GetStyle();
    const float pad = 8.0f * scale;
    const float w = 3.0f * style.FramePadding.x + ImGui::GetFontSize() + style.ItemInnerSpacing.x +
                    ImGui::CalcTextSize(title.c_str()).x +
                    (quick_folded ? DPadWidth() + 2.0f * style.ItemInnerSpacing.x : 0.0f);
    ImGui::SetNextWindowPos(ImVec2(s_top_left_right > 0 ? s_top_left_right + pad : pad, pad),
                            ImGuiCond_Always);
    ImGui::SetNextWindowSize(ImVec2(std::ceil(w), ImGui::GetFrameHeight()), ImGuiCond_Always);
  }
  else
  {
    // Opened: back where the player put it.
    if (place || s.drawn_collapsed)
    {
      ImGui::SetNextWindowPos(s.applied.pos, ImGuiCond_Always);
      ImGui::SetNextWindowSize(s.applied.size, ImGuiCond_Always);
    }
    ImGui::SetNextWindowSizeConstraints(ImVec2(8.0f * font_px, 5.0f * font_px), io.DisplaySize);
  }

  // Not while the mouse is over the window or the player holds it (a press on a name, the
  // scrollbar or the resize grip, or a drag that left the window), nor folded.
  const bool faded = in_match && !collapsed && !s.was_typing && !s.hovered && !s.interacting &&
                     now - s.view->last_message_ms >= s_fade_after_ms &&
                     !ImGui::IsPopupOpen("", ImGuiPopupFlags_AnyPopupId);
  if (faded)
    ImGui::PushStyleVar(ImGuiStyleVar_Alpha, FADED_ALPHA);
  ImGui::SetNextWindowBgAlpha(in_match ? 0.55f : 0.85f);

  // Folded, it stays at the top.
  const ImGuiWindowFlags flags =
      ImGuiWindowFlags_NoFocusOnAppearing | ImGuiWindowFlags_NoSavedSettings |
      ImGuiWindowFlags_MenuBar | ImGuiWindowFlags_NoNav |
      (collapsed ? ImGuiWindowFlags_NoMove : ImGuiWindowFlags_None);
  bool typing = false;
  const bool open = ImGui::Begin(fmt::format("{}{}", title, WINDOW_ID).c_str(), nullptr, flags);
  // A double click on the title bar folds or unfolds it in this Begin, not foreseen above (the
  // player's too). Unfolded from the top: where the player put it (its size from the next frame).
  const bool now_collapsed = ImGui::IsWindowCollapsed();
  if (now_collapsed && quick_folded)
  {
    // The folded bar's D-pad, at its right end (its width counted it above).
    ImGuiWindow* const w = ImGui::GetCurrentWindow();
    const ImRect bar = w->TitleBarRect();
    const float h = 0.8f * ImGui::GetTextLineHeight();
    const float x = bar.Max.x - ImGui::GetStyle().FramePadding.x - DPadWidth();
    w->DrawList->PushClipRect(bar.Min, bar.Max);
    DrawDPadGlyph(w->DrawList, {x, bar.Min.y + (bar.GetHeight() - h) * 0.5f}, h,
                  ImGui::GetColorU32(SYSTEM_COLOR), ImGui::GetColorU32(ImGuiCol_TitleBgCollapsed));
    w->DrawList->PopClipRect();
  }
  if (now_collapsed != collapsed)
  {
    s.peek = false;
    if (!now_collapsed)
    {
      ImGui::SetWindowPos(s.applied.pos, ImGuiCond_Always);
      ImGui::SetWindowSize(s.applied.size, ImGuiCond_Always);
    }
  }
  if (open)
  {
    // Opened by the player (or the hotkey, for good): it is theirs again.
    if (!s.peek)
      s.auto_collapsed = false;
    s.read_up_to = s.newest_line;

    if (ImGui::BeginMenuBar())
    {
      if (s_recording)
      {
        const ImVec2 at = ImGui::GetCursorScreenPos();
        const ImVec2 label = ImGui::CalcTextSize("Options");
        s_frame.options_menu = {at.x, at.y, at.x + label.x, at.y + ImGui::GetFrameHeight()};
      }
      if (ImGui::BeginMenu("Options"))
      {
        if (s_recording)
          s_frame.options_menu_open = true;
        DrawTextSizeItems();
        ImGui::EndMenu();
      }
      DrawMenuBarPlayers(scale);
      ImGui::EndMenuBar();
    }

    const bool notice = now < s.notice_until;
    const float input_h = ImGui::GetFrameHeightWithSpacing() +
                          (notice ? ImGui::GetTextLineHeightWithSpacing() : 0.0f);
    if (ImGui::BeginChild("##lines", ImVec2(0.0f, -input_h), ImGuiChildFlags_None,
                          ImGuiWindowFlags_NoNav))
    {
      // The text on channel 1, the selection's background under it on channel 0.
      s.runs.clear();
      ImDrawList* const draw = ImGui::GetWindowDrawList();
      draw->ChannelsSplit(2);
      draw->ChannelsSetCurrent(1);
      for (size_t i = 0; i < s.view->lines.size(); ++i)
        DrawLine(s.view->lines[i], i, scale);
      SelectText();
      draw->ChannelsSetCurrent(0);
      const auto selected = Selection();
      if (selected)
        DrawSelection(*selected);
      draw->ChannelsMerge();
      if (s_recording)
      {
        for (const UiState::Run& r : s.runs)
        {
          s_frame.texts.push_back(
              {r.text, r.pos.x, r.pos.y, r.pos.x + r.width, r.pos.y + ImGui::GetFontSize()});
        }
        s_frame.selection = selected ? SelectedText(*selected) : "";
      }
      DrawLinesMenu();
      if (s.scroll_to_bottom)
      {
        ImGui::SetScrollHereY(1.0f);
        s.scroll_to_bottom = false;
      }
      s.at_bottom = ImGui::GetScrollY() >= ImGui::GetScrollMaxY() - 1.0f;
    }
    ImGui::EndChild();

    if (notice)
    {
      ImGui::PushStyleColor(ImGuiCol_Text, SYSTEM_COLOR);
      ImGui::TextUnformatted(s.notice.data(), s.notice.data() + s.notice.size());
      ImGui::PopStyleColor();
    }

    ImGui::SetNextItemWidth(-FLT_MIN);
    if (s.focus_input)
    {
      ImGui::SetKeyboardFocusHere();
      s.focus_input = false;
    }
    // Ctrl+W (the Control key on every platform, not Alt Gr): the callback deletes the word.
    s.delete_word =
        ControlKeyDown() && !io.KeyAlt && ImGui::IsKeyPressed(ImGuiKey_W, true);
    const bool enter = ImGui::InputTextWithHint(
        "##input", "Message", s.input.data(), s.input.size(),
        ImGuiInputTextFlags_EnterReturnsTrue | ImGuiInputTextFlags_CallbackEdit |
            ImGuiInputTextFlags_CallbackAlways,
        BoxCallback);
    s.delete_word = false;
    const bool active = ImGui::IsItemActive();
    if (active)
      s.refocus_frames = 0;
    else if (s.refocus_frames > 0 && --s.refocus_frames == 0)
      s.edit = Edit::None;  // it didn't get focus back (clicked away): forget the edit
    typing = active || s.refocus_frames > 0;
    if (DrawBoxMenu() && s.menu_was_typing)
      typing = true;  // the menu took the focus from the box: still typing
    if (enter)
    {
      if (!Online::ChatText::Clean(s.input.data()))
      {
        // Enter on an empty box: back to the game, the box lets go of the keyboard.
        s.input.fill(0);
        ImGui::SetWindowFocus(nullptr);
        s.refocus_frames = 0;
        s.edit = Edit::None;
        typing = false;
      }
      else
      {
        // Sent (or kept, with a notice saying why): the box keeps the keyboard for the next one.
        Submit();
        s.focus_input = true;
        s.refocus_frames = REFOCUS_FRAMES;
        s.edit = Edit::End;
        typing = true;
      }
    }
    DrawMemberMenu();
  }

  // The player moving, resizing or collapsing the window: saved once the mouse is let go. A
  // collapse for ignored players is not the player's: the saved state stays as they left it.
  if (s_recording)
  {
    s_frame.x = ImGui::GetWindowPos().x;
    s_frame.y = ImGui::GetWindowPos().y;
    s_frame.w = ImGui::GetWindowSize().x;
    s_frame.h = ImGui::GetWindowSize().y;
    s_frame.collapsed = ImGui::IsWindowCollapsed();
    s_frame.shown = true;
    s_frame.focused = ImGui::IsWindowFocused(ImGuiFocusedFlags_RootAndChildWindows);
    s_frame.alpha = ImGui::GetStyle().Alpha;
    s_frame.font_px = font_px;
    s_frame.title = title;
    s_frame.unread = unread;
  }
  // Folded, the window is at the top: the place it opens at stays the saved one. The fold is saved
  // at once (a click on the arrow is no drag), unless it is for ignored players or the chat key
  // opened it.
  Geometry now_geometry = s.applied;
  if (!now_collapsed)
  {
    now_geometry.pos = ImGui::GetWindowPos();
    now_geometry.size = ImGui::GetWindowSize();
  }
  if (!s.auto_collapsed && !s.peek && now_collapsed != s.applied.collapsed)
  {
    s.applied.collapsed = now_collapsed;
    SaveGeometry(s.applied, io.DisplaySize);
  }
  now_geometry.collapsed = s.applied.collapsed;
  s.drawn_collapsed = now_collapsed;
  s_lines_shown = !now_collapsed;
  if (now_collapsed && s_top_left_right <= 0)
    s_corner_bar_bottom = ImGui::GetWindowPos().y + ImGui::GetWindowSize().y;
  // Hovered also while one of its items is held: without that, a press on a name (or anywhere that
  // makes an item active) read as the mouse leaving, and a faded window flashed back to faded
  // for as long as the button was down.
  s.hovered = ImGui::IsWindowHovered(ImGuiHoveredFlags_RootAndChildWindows |
                                     ImGuiHoveredFlags_AllowWhenBlockedByActiveItem |
                                     ImGuiHoveredFlags_AllowWhenBlockedByPopup);
  if (ImGui::IsMouseDown(ImGuiMouseButton_Left) && (s.hovered || s.interacting))
  {
    s.interacting = true;
  }
  else if (s.interacting)
  {
    s.interacting = false;
    if (Differs(now_geometry, s.applied))
    {
      s.applied = now_geometry;
      SaveGeometry(now_geometry, io.DisplaySize);
    }
  }
  const ImVec2 chat_pos = ImGui::GetWindowPos();
  const ImVec2 chat_size = ImGui::GetWindowSize();
  ImGui::End();
  if (s.view->spectate)
    DrawSpectatorsWindow(scale, chat_pos, chat_size);
  ImGui::PopFont();
  if (faded)
    ImGui::PopStyleVar();

  if (!typing)
    s.refocus_frames = 0;
  // The keyboard stays the box's until Enter or Esc is let go, so the key that ended typing
  // doesn't reach the game (Enter is START in the default keyboard mapping).
  const bool guard = s.was_typing && !typing &&
                     (ImGui::IsKeyDown(ImGuiKey_Enter) || ImGui::IsKeyDown(ImGuiKey_KeypadEnter) ||
                      ImGui::IsKeyDown(ImGuiKey_Escape));
  const bool was_typing = s.was_typing;
  s.was_typing = typing || guard;
  s_typing = s.was_typing;
  // The box let go of the keyboard after the chat key opened the folded window: folded again,
  // unless that was a click in the window (a name, the lines: the player wants it open).
  if (s.peek && was_typing && !s.was_typing)
  {
    s.peek = false;
    s.fold_back = !(s.hovered && (ImGui::IsMouseDown(ImGuiMouseButton_Left) ||
                                  ImGui::IsMouseReleased(ImGuiMouseButton_Left)));
  }
  BlockKeyboardMouse(s.was_typing);
}
}  // namespace
}  // namespace VideoCommon::OnlineChatUI
