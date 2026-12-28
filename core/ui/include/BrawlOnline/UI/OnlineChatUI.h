// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The online chat window (docs/design/chat.md, docs/chat-protocol.md §6), drawn with the OSD's
// ImGui over the game: the room's or the match's chat, names to click (ignore, report), the box to
// type in. Online::Chat holds the state; this is only its view. Shared by Dolphin and
// EmissaryRecomp (core/ui, BrawlOnline/UI/Hooks.h): "under the ImGui lock" is, in the recomp, on
// the thread that draws its ImGui frame.
//
// Peer text is only ever drawn with TextUnformatted / AddText, never passed as a format string or
// as a widget label (ImGui reads "##" in labels as an id).

#pragma once

#include <array>
#include <functional>
#include <string>
#include <string_view>
#include <vector>

struct ImFont;

namespace VideoCommon::OnlineChatUI
{
// The system clipboard, for the box's Cut, Copy and Paste (menu and Ctrl+X/C/V) and the lines'
// Copy (text selected with the mouse: right-click menu and Ctrl+C). Without one,
// ImGui's own: Win32's on Windows, else a clipboard inside Dolphin only. DolphinQt gives Qt's.
// Both functions are called on the thread that draws ImGui, under the ImGui lock, and must not
// block on the GUI thread.
struct Clipboard
{
  std::function<std::string()> get;
  std::function<void(const std::string&)> set;
};
// Any thread, before or after the renderer starts.
void SetClipboard(Clipboard clipboard);
// Points a new ImGui context at it (OnScreenUI, under the ImGui lock).
void InstallClipboard();
// The chat font (Noto Sans + Noto Sans JP), loaded by OnScreenUI. Under the ImGui lock.
void SetFont(ImFont* font);
// Draws the window if the player is in a chat group and chat is not disabled ([Online]
// DisableChat). Under the ImGui lock, once per frame.
void Display(float scale);
// The "Activate NetPlay Chat" hotkey: open the box (any thread). A folded window opens until the
// box lets go of the keyboard.
void Activate();
// The hotkey's binding (HotkeyManagerEmu::LoadConfig), for the title bar's "Chat (T)". Any thread.
void SetChatKey(std::string_view expression);
// What the title shows for a binding: the key's label for a single key of any input backend
// ("`T`", "RETURN", "`DInput/0/Keyboard Mouse:GRAVE`" read T, Enter, `), the expression itself for
// anything else, "" for none. The launcher's chatKeyLabel (launcher/src/common/chat_key.ts).
std::string KeyLabel(std::string_view expression);
// Folded, the window is only its title bar, at the top of the screen right of the FPS box. Before
// Display, each frame: that box's right edge, 0 when there is none in the top-left corner.
void SetTopLeftBoxRight(float right);
// After Display: the folded title bar's bottom edge when it sits in the top-left corner itself (no
// FPS box there), for the OSD messages to go under it; else 0.
float CornerBarBottom();
// The last frame drew the window open (any thread): a line added to the chat is seen there. Not
// while folded, with chat disabled or out of a chat group (Rollback/MachineSession's notices then
// go on screen too, bug report #175).
bool ShowsLines();
// The box has the keyboard (any thread): the game gets no keyboard or mouse input meanwhile.
bool IsTyping();

// ---- What each frame drew, while recording (harness `chat_ui`, UnitTests/VideoCommon/
// OnlineChatUITest.cpp) ----
struct TestFrame
{
  struct Name
  {
    std::string uid;
    float x0 = 0, y0 = 0, x1 = 0, y1 = 0;  // screen pixels
  };
  int frame = 0;  // ImGui's frame count
  float display_w = 0, display_h = 0;
  float mouse_x = 0, mouse_y = 0;
  int mouse_down = 0;  // bit 0 left, 1 right, 2 middle
  bool shown = false;  // the window was drawn
  std::vector<Name> names;  // the clickable names
  // The small Wii before the name of each member on a real Wii (x0, y0, x1, y1).
  std::vector<std::array<float, 4>> wii_icons;
  // The lines' text the mouse can select, one piece per row drawn ("bob:", then the message's
  // rows), what is selected (as Copy takes it), and the lines' right-click menu's Copy item.
  struct Text
  {
    std::string text;
    float x0 = 0, y0 = 0, x1 = 0, y1 = 0;  // screen pixels
  };
  std::vector<Text> texts;
  std::string selection;
  std::array<float, 4> copy_item{};
  bool member_menu_open = false;
  std::string menu_uid;
  std::array<float, 4> ignore_item{};  // the menu's Ignore / Unignore item (x0, y0, x1, y1)
  std::array<float, 4> report_item{};    // its Report... item
  std::array<float, 4> report_button{};  // the Report button of its question (zero until asked)
  // The menu bar's Options (its label), whether its menu is open, and its text size items.
  std::array<float, 4> options_menu{};
  bool options_menu_open = false;
  std::array<float, 4> increase_item{};
  std::array<float, 4> decrease_item{};
  float font_px = 0;  // the chat's text height, screen pixels
  float x = 0, y = 0, w = 0, h = 0;
  bool collapsed = false;
  bool focused = false;
  float alpha = 1;
  bool typing = false;
  std::string title;  // the title bar's text
  int unread = 0;     // messages that came while it was folded
  // Spectator chat: the eye (click: the Spectators window), and that window if open: where, the
  // rows it drew this frame (only those on screen), the names loaded and whether more can come.
  std::array<float, 4> spectators_icon{};
  std::array<float, 4> spectators_window{};
  int spectators_rows = 0;
  int spectators_loaded = 0;
  bool spectators_more = false;
  // Quick chat's menu (QuickChatUI): 0 not drawn, 1 a group open; the group (a
  // QuickChat::Direction) and where the panel is.
  int quick_chat = 0;
  int quick_chat_group = 0;
  std::array<float, 4> quick_chat_rect{};
};
// Any thread. At most the last 600 frames are kept.
void SetRecording(bool on);
std::vector<TestFrame> TakeRecordedFrames();
// Forgets the window's state and records each frame from now on (ImGui lock).
void ResetForTesting();
TestFrame LastFrameForTesting();
}  // namespace VideoCommon::OnlineChatUI
