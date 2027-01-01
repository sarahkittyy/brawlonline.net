#pragma once
#include "variant.h"
#include <types.h>

// P+'s "(X) STRIKE" over the stages of a stage select that strikes as P+ v3.2's does but shows no
// legend of its own (board card, 2026-12-08: vBrawl V4's), drawn from a copy of P+'s own art
// (sss_strike_hint.cpp).
namespace SssStrikeHint {
#if PPON_STRIKE_HINT
    void tick();                // every frame
    void taskGone(u8* task);    // the stage select task's destructor runs
#else
    inline void tick() {}
    inline void taskGone(u8*) {}
#endif
}
