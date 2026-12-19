#pragma once
#include <types.h>

// The room's bar and tags on the character select (board card on the in-game UI, 2026-12-18,
// after its mockups' third round): drawn by the plugin itself, the same on every build, instead
// of the lines and buttons the room had in each build's own bar.
//   The bar: black across the top from beside LEAVE to the screen's right edge, its left end
//   slanted. In it the room's code, a slanted stroke, the
//   status line, and four buttons of one look (dark, rounded, a light rim): RULES (an open book),
//   the mode (FFA / TEAMS / RANDOM as a word), the room's PUBLIC / FRIENDS / INVITE / PRIVATE
//   (an open or shut padlock, two people, an envelope) and SIT OUT (a chair; PLAY: someone sitting
//   on it). The button under the hand is filled with the accent and a white tag under it says
//   its word.
//   The tags: dark bands at the side, one per line, that fade out past their words (no edge or
//   accent of their own; under the character grid, so a long one never covers a portrait): the ruleset (a yellow book before it), the
//   set or the stage choice, and the host's hints (A open/close, Hold A kick) or the host's name.
//   REX's character select, whose four cards fill its lower half, has them left and right of its
//   READY banner.
// Text is drawn from the game's own fonts' sheets (Labels::glyph), the icons from Labels' shapes;
// nothing is loaded from the disc. The buttons answer the hand as the ones they stand for did
// (Brawl's hand buttons 0x19 ITEM, 0x1A STAGE, rules_button.cpp's 0x30 RULES and 0x31 SIT OUT),
// so their presses go where they went. While the bar is on, the build's own text in its bar (the
// status, the code, the host's and the ruleset's lines), ITEM and STAGE, the RULES / SIT OUT
// models and REX's words are not shown.
namespace RoomBar {
    // Every frame of a room's character select (online_menu.cpp tickRoom): in the room, and
    // something over the character select that the bar must not cover (the keypad).
    void tick(bool in, bool covered);
    // The bar is drawn on this character select (in a room, the font found): what it stands for
    // is not shown.
    bool on();
    // What it shows, from online_menu.cpp as it has it: the code ("" none), the status line (red:
    // an error), RoomPlay::cssLine's text, the host ("" this player), PUBLIC / FFA's states
    // (online_menu.cpp roomVisibility, roomTeamsKind) and RULES / SIT OUT's (rules_button.cpp).
    void code(const char* text);
    void status(const char* text, bool red);
    void play(const char* line);
    void host(bool isHost, const char* hostName);
    void header(bool show, int visibility, int teams, bool mayChange);
    void button(int handButton, bool show, bool enabled, bool state);
    // The hand's hit test (rules_button.cpp hkHit): the button under pos (hand units) and its rect
    // (left, right, top, bottom); -1 on the bar but on none of them; 0 off the bar.
    int at(u8* task, const float* pos, float* rect);
    // A button's rect as at() gives it (for the tests' rects, rules_button.cpp), or NULL: the bar
    // is off or the button not shown.
    const float* rect(int handButton);
    void taskGone(u8* task);
}
