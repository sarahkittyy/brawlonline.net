#pragma once
#include <sy_core.h>
#include <types.h>
#include "build.h"
#include "ppom.h"

// Per-port random character filter on the character select screen (random_filter.cpp).
//
// Each controller port (0-3 GameCube, 4-7 Wii Remote / Classic Controller) keeps an independent
// bitset of CSS slot ids in RAM (persists across matches and CSS visits, resets on power off;
// empty = vanilla random over the build's full roster):
//   - Hold coin over a character tile + tap L (GC / Classic): add or remove it from your pool.
//     The tap is L alone, let go within half a second on the same tile (tickTap).
//   - Hold coin over the '?' Random tile + tap L: clear your pool.
//   - While L is down with the coin in hand, and a moment after: the characters out of the pool are
//     grey on the grid (tickLook, filter_view.h). '?' always has the pool's size on it
//     (RoomBar::filterCounts).
//   - Drop coin on '?' Random: mystery random rolls from your pool (online lock-in & All-Star,
//     and offline deferred random via muSelCharPlayerArea+0x410).
//     Online a draw from a filter is shown to everyone, its player included, from the lock-in on
//     (OnlineMenu lockIn, showDraw); an unfiltered draw stays RANDOM until the match.
//   - Drop coin outside the grid (on builds with Melee Random): instant random rolls from your
//     pool as well.
//
// Works on every build Build:: supports (P+, Cobalt, P+Ex, REX, Combo Mode, vBrawl): candidate
// lists come from Build::randomPool, never from P+-only tables. When a filter toggle/clear
// consumes L, the press is stripped from gfPadSystem before OnlineMenu::tick runs so a room host
// editing their pool does not also toggle Public/Private.
namespace RandomFilter {
    const int PADS = PPOM::CSS_PADS;
    const int MASK_BYTES = Build::CSS_IDS / 8;   // 256 CSS slot ids -> 32 bytes per pad

    // Exposed via PPOnlineMain.map for harness tests. Zero-initialized in .bss: empty pools = off.
    struct State {
        u8 pools[PADS][MASK_BYTES];
        u32 toggles;
        u32 clears;
        u16 lastRoll[PADS];   // CSS slot id + 1 of last filtered/fallback roll, 0 none
    };

    void install(CoreApi* api);
    void tick();
    bool hasPool(int pad);
    int roll(int pad);
}

extern "C" RandomFilter::State g_randomFilter;
