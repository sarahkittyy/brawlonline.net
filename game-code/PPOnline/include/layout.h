#pragma once
#include <types.h>

// Where the plugin's own things go on a build's screens: the places that depend on the build's
// menu art, which nothing in the game says. The plugin has P+'s; a build whose art differs has
// its own in its entry of mm's games table (`layout`, docs/design/pplus-mods.md section 3), as
// numbers, and Dolphin writes them into PPOM's LAYOUT (ppom.h). So a build with other art needs
// no change here: its places are data of its entry.
//
// The groups, each P+'s unless the build's entry has it (in the units each is used in). They
// are PPOM's LAYOUT itself (ppom.h Layout: no second copy; the plugin's memory is the Network
// heap's, which the biggest costumes need too): layout.cpp puts P+'s there when the plugin is
// loaded, and Dolphin writes the build's own over the groups its entry has:
//   g_sssLine         the stage select's turn line: its window's x1 y1 x2 y2 and its scale
//                     (stage_legal.cpp showTurn)
//   g_cardPlates      a room's cards' name plates: P1's plate's middle, the step to the next
//                     card's, half its width (room_css.cpp plateUnderHand)
//   g_cssPlaces       the character select's bar: the status line, the own code, the room's
//                     lines and their text size (online_menu.cpp, where each number is said)
//   g_cssTextButtons  the room's buttons as words, on a character select without Brawl's online
//                     art: per button (RULES, PUBLIC, SIT OUT, FFA) the window's x1 x2 y and the
//                     hand's rect (rules_button.cpp)
//   g_sssCards        Ranked's stage select cards: where this player's (left) and the other's
//                     (right) stand, x y each, and their scale, in the stage select's units
//                     (sss_portraits.cpp). P+'s are beside its stage preview; a build whose
//                     stage icons are there has its own
//   g_cssText         the room's own lines on the character select (the host's / "Hold A: kick",
//                     the ruleset and the set): their colour (r g b, 0..255; P+'s white), whether
//                     the ruleset line is a column of short lines (1: the ruleset's name and the
//                     set each on lines of their own, left-aligned in g_cssPlaces [10] .. [11] from
//                     [12]; 0: P+'s one line across, two when long) and that column's text size (0:
//                     the line's own). A build whose grid covers the line or whose art is light
//                     has its own (online_menu.cpp roomButtons). The colour, where not white, is
//                     the stage select's turn line's too (stage_legal.cpp showTurn)
//   g_sssHint         where the stage select's "(X) STRIKE" goes (sss_strike_hint.cpp): its middle
//                     x and y and the button's height, in the stage select's units. Height 0:
//                     P+'s rule (drawn only on P+ v3.2's design without P+'s own legend, over the
//                     icons). A build whose stage select has no such legend has its own (REX
//                     Raturdays: below the title in the top right, where P+'s is); there it is
//                     in g_cssText's colour
//   g_cardRects       a room's cards where they are not in P+'s row (room_css.cpp, own places):
//                     the hand's rects on a card, each x0 x1 y0 y1 from the card's own place in
//                     its own units (hand units over the card's scale): the card (A on another's
//                     opens, closes or kicks), its name plate (A sits out) and the team flag. P+'s
//                     card's are the default; a build whose card art is its own (Combo Mode) has
//                     its own
#include "ppom.h"
#define g_sssLine (PPOM::g_block.layout.sssLine)
#define g_cardPlates (PPOM::g_block.layout.cardPlates)
#define g_cssPlaces (PPOM::g_block.layout.cssBar)
#define g_cssTextButtons (PPOM::g_block.layout.cssButtons)
#define g_sssCards (PPOM::g_block.layout.sssCards)
#define g_cssText (PPOM::g_block.layout.cssText)
#define g_sssHint (PPOM::g_block.layout.sssHint)
#define g_cardRects (PPOM::g_block.layout.cardRects)
// What the build's stages do with hazards: 0 P+'s, per stage (the STAGE SWITCH's Z on a stage and on
// its top row), 1 none (REX, Raturdays, vBrawl: every stage plays its hazards whatever the hazard
// bit says, so the STAGE SWITCH has no hazards). mm holds the rules played to it
// (common::rooms::hazards_for).
#define g_hazardKind ((int)PPOM::g_block.layout.hazards[0])
enum { HAZARDS_PER_STAGE = 0, HAZARDS_NONE = 1 };
// Whether the build plays auto L-cancel before a match has the server's rules (the waiting room's
// practice match, which plays before any ticket): 0 P+'s, off; 1 on (Cobalt, whose matches play
// it on: mm sends it from the build's Unranked rules, not from games.json's layout).
#define g_autoLCancelDefault (PPOM::g_block.layout.autoLCancel[0] != 0.0f)
// Whether the rules menu's DAMAGE GAUGE line (MORE RULES' fifth, set rule +0xC) is the MK stage
// clause in a room (1: vBrawl's, the rules' mkStageClause, SESSION's Special.mkClause; the gauge
// is then always on) or the game's own (0, P+'s).
#define g_mkClauseLine (PPOM::g_block.layout.mkClause[0] != 0.0f)
// Whether a fighter without a Final Smash is kept from going from a taunt to 0x116, its Final Smash
// status (1: Combo Mode, whose Marth's up taunt does it on B; final_smash.cpp), or not (0: every
// other build, whose movesets may use 0x116 as an action of their own).
#define g_finalSmashGuard (PPOM::g_block.layout.finalSmashGuard[0] != 0.0f)
