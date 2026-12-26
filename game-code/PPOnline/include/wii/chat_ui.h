#pragma once
#include "wii/chat_quick.h"
// The chat window, the quick chat menu and the on-screen keyboard (PC: OnlineChatUI.cpp, QuickChatUI.cpp).
namespace wii { namespace chat {
// Every game frame, before pads(). `css`: an online character select (a room's, a set's, or the one after a set)
// with no rules menu or keypad over it. `match`: an online match runs.
void where(bool css,bool match);
void pads(unsigned ms,bool busy);                       // right after the game read its controllers
void draw();                                  // after the frame is drawn (match_hud.cpp's frame hook)
void disable(bool off);                       // Settings > Disable Chat
void fold(bool on);                           // only the title bar, with the unread count
bool typing();
} }
