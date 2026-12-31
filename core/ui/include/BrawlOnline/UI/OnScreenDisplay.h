// Copyright 2008 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// On-screen messages (Dolphin's OSD), shared by both engines (core/ui, BrawlOnline/UI/Hooks.h):
// Dolphin's VideoCommon/OnScreenDisplay.h is this header.

#pragma once

#include <string>
#include <vector>

#include "Common/CommonTypes.h"

struct ImFont;

namespace OSD
{
enum class MessageType
{
  NetPlayPing,
  NetPlayBuffer,
  BrawlbackBuffer,
  // Spectating: a live game was picked and its first frames haven't come yet.
  SpectateWaiting,
  // Spectating: catching up to the live edge ("Catching up to live (5%). Click to watch").
  SpectateCatchUp,
  // Watching the room's game from the room CSS: the players' game is over (Online/RoomWatch.h).
  RoomWatch,
  // Highlights (Rollback/ReplayPlayback.h): loading or fast-forwarding to the next one.
  HighlightSeek,
  // Draws are left out while the shaders a new build doesn't have on disk compile (ShaderCache).
  CompilingShaders,
  // A room session's notice while the chat window doesn't show it (Rollback/MachineSession.cpp).
  MachineNotice,
  // A room's joiner waiting for a link to a member, or a starter at its first frame waiting for the
  // others, with the seconds left (MachineSession.cpp JoinNoLinkStep, ShowStartWait).
  MachineJoinWait,
  // An online match's way in standing still on the other players (the host's setup, the barriers),
  // with the seconds left (Rollback/GameplaySession.cpp ShowWait). Drawn in the bottom-right
  // corner (the chat window covers the top-left one).
  MatchStartWait,
  // A room's players standing still while a joiner gets the game state, with its progress
  // (MachineSession.cpp ShowJoinProgress).
  MachineImageSend,

  // This entry must be kept last so that persistent typed messages are
  // displayed before other messages
  Typeless,
};

namespace Color
{
constexpr u32 CYAN = 0xFF00FFFF;
constexpr u32 GREEN = 0xFF00FF00;
constexpr u32 RED = 0xFFFF0000;
constexpr u32 YELLOW = 0xFFFFFF30;
}  // namespace Color

namespace Duration
{
constexpr u32 SHORT = 2000;
constexpr u32 NORMAL = 5000;
constexpr u32 VERY_LONG = 10000;
}  // namespace Duration

// On-screen message display (colored yellow by default). `icon` is the engine's own image type
// (Dolphin: VideoCommon::CustomTextureData::ArraySlice::Level), drawn through
// BrawlOnline::UI::Hooks::make_icon; it must outlive the message.
void AddMessage(std::string message, u32 ms = Duration::SHORT, u32 argb = Color::YELLOW,
                const void* icon = nullptr);
void AddTypedMessage(MessageType type, std::string message, u32 ms = Duration::SHORT,
                     u32 argb = Color::YELLOW, const void* icon = nullptr);

// Draw the current messages on the screen. Only call once per frame.
// The messages start below min_top, the bottom edge of the top-left FPS box (0 for none).
void DrawMessages(float min_top = 0.0f);
void ClearMessages();
// A game switch's card (Online/GameSwitchKept.h; docs/design/game-switch.md §4.8): a banner in the
// game's colour with its picture and name swipes in from the left over a dark screen and waits;
// when the new game is up the picture slams, and the banner swipes out to the right. Both engines,
// after their other overlays.
void DrawGameSwitchCard();
// Spectating, between two games (Playback::BetweenGames): the game fades out to a splash in the
// emissary's purple, its emblem over "NEXT GAME COMING SOON", and the next match fades in. Behind
// every window (the chat, the seek bar). Both engines, once per frame, `shown` or not.
void DrawNextGameSplash(bool shown);
// The card's lettering (UI::AddFonts: Barlow Condensed Black Italic, where the engine's resources
// have it); null: the current font.
void SetCardFont(ImFont* font);
// The texts of the messages still up (not run out or replaced), for the harness (`osd_messages`):
// its screenshots don't show them.
std::vector<std::string> GetMessageTexts();

void SetObscuredPixelsLeft(int width);
void SetObscuredPixelsTop(int height);
}  // namespace OSD
