#pragma once
#include "wii/chat_core.h"
// Quick chat: the D-pad's 16 messages on the character select (docs/design/quick-chat.md), the PC client's
// QuickChat.cpp. The first press opens a direction's group, the second sends, B closes, 3 s close it too.
// (The older wii/quick_chat.h is not used: it differs on two directions at once, a held B and a refused line.)
namespace wii { namespace quick {
enum : unsigned { Up,Right,Down,Left,Messages=16,OpenMs=3000,StaleMs=500,Pool=2048 };
enum : unsigned { PadLeft=1,PadRight=2,PadDown=4,PadUp=8,PadB=0x200 };       // a GameCube pad's bits
struct View { bool open; unsigned group,since,lastPress; };
// The player's own messages: {"version":1,"messages":[16 strings]}, the PC launcher's quick-chat.json. False and no
// change for anything else. Without a call the 16 defaults are in place.
bool setMessages(const char* json,unsigned n);
const char* message(unsigned slot);           // "" for an empty one; slot = 4 * group + direction
void defaults();
void onCss(bool on);                          // the online character select, with no rules menu or keypad over it
void shown(bool on,unsigned ms);              // the chat window is drawn this frame
bool usable(unsigned ms);
// One port's buttons as the game is about to read them: takes the D-pad (and B while a group is open) away from it.
void filterPad(int port,unsigned short* buttons,unsigned ms);
// Once a frame, after the pads. `result` is written when a message was sent or refused.
const View& tick(unsigned ms,chat::Sent* result);
void sendWith(chat::Sent (*send)(const char*,unsigned));                     // for the test; null: chat::send
} }
