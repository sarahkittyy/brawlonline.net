#pragma once
#include <types.h>

// The random filter on the character select's grid (filter_view.cpp): while a controller's filter
// is looked at, the icons of the characters that are not in it are drawn grey and dark. '?' and a
// filter with nobody in it (the whole roster) are left as they are.
namespace FilterView {
    // Each frame of a character select. `pool`: the filter shown (a bit per CSS id), NULL none;
    // `version` changes with what is in it.
    void tick(u8* task, const u8* pool, u32 version);
    // No character select: its icons are gone.
    void reset();

    // Exposed via PPOnlineMain.map for harness tests.
    struct Debug {
        u32 icons;    // the grid's icons, as the last view found them
        u32 grey;     // of them drawn grey now
        u32 mats;     // the icon model's materials with a grey version, 0 none
    };
}

extern "C" FilterView::Debug g_filterView;
