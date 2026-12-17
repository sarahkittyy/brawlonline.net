// The places of the plugin's own things on a build's screens (layout.h): P+'s here, a build's own
// from its entry of mm's games table through Dolphin, which writes them over these in PPOM's
// LAYOUT (the groups the entry has; the others stay P+'s).
#include <string.h>

#include "layout.h"

namespace Layout {
    // P+'s own (the constants each screen had), in LAYOUT's order: the turn line in the stage
    // select's header strip, on the "STAGE SELECT" line; P+'s card, the pencil in a strip left of
    // the plate; P+'s bar (online_menu.cpp, "Where the rule line's windows go"). P+'s character
    // select has Brawl's online art: no word buttons (LAYOUT's cssButtons stay 0). Ranked's stage
    // select cards left and right of P+'s stage preview.
    static const float PPLUS[22] = {237.0f, -347.0f, 537.0f, -387.0f, 0.8f,
                                    -21.5f, 16.0f, 6.0f,
                                    -318.0f, 330.0f, 158.0f, 378.0f, -640.0f, -395.0f, 0.0f,
                                    -905.0f, -690.0f, 95.0f, -817.0f, 260.0f, 348.0f, 1.0f};
    static const float PPLUS_SSS_CARDS[5] = {-29.4f, 0.0f, 30.0f, 0.0f, 0.92f};
    // The room's lines on the character select: white, the ruleset line one line across.
    static const float PPLUS_CSS_TEXT[5] = {255.0f, 255.0f, 255.0f, 0.0f, 0.0f};
    // P+'s card's rects (room_css.cpp's hit tests: x -22 +- 7 from y -20 to -1.5, the plate
    // -21.5 +- 6 from y -21.1 to -17.75, the flag x -29.5..-23, y -6..-2.5 on P1's card) from
    // its card's place (-23.4, -12.8), over its scale (0.99). Used only where the cards are not
    // in P+'s row.
    static const float PPLUS_CARD_RECTS[3][4] = {{-5.66f, 8.48f, -7.27f, 11.41f},
                                                 {-4.14f, 7.98f, -8.38f, -5.0f},
                                                 {-6.16f, 0.40f, 6.87f, 10.40f}};
    // Into LAYOUT when the plugin is loaded, long before Dolphin writes a build's own there (on
    // the menus, once mm has answered).
    struct Init {
        Init()
        {
            memcpy(PPOM::g_block.layout.sssLine, PPLUS, sizeof(PPLUS));
            memcpy(PPOM::g_block.layout.sssCards, PPLUS_SSS_CARDS, sizeof(PPLUS_SSS_CARDS));
            memcpy(PPOM::g_block.layout.cssText, PPLUS_CSS_TEXT, sizeof(PPLUS_CSS_TEXT));
            PPOM::g_block.layout.hazards[0] = 0.0f;   // P+'s: per stage
            // P+'s stage select has its own "(X) STRIKE": none of the plugin's, except on a P+
            // v3.2 design without that legend, over its icons (sss_strike_hint.cpp).
            memset(PPOM::g_block.layout.sssHint, 0, sizeof(PPOM::g_block.layout.sssHint));
            PPOM::g_block.layout.autoLCancel[0] = 0.0f;   // P+'s online default: off
            memcpy(PPOM::g_block.layout.cardRects, PPLUS_CARD_RECTS, sizeof(PPLUS_CARD_RECTS));
            PPOM::g_block.layout.mkClause[0] = 0.0f;      // P+'s: the line is the game's own
            PPOM::g_block.layout.finalSmashGuard[0] = 0.0f;   // off: only Combo Mode's entry has it
        }
    };
    static Init s_init;
}
