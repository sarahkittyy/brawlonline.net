// P+'s older stage select design and Project M's on the same pages (build_parts.h; build.cpp
// "Stage select" has the designs' places; variant.h PPON_OLD_STAGE_SELECT: in the plugins built for a build of that design,
// empty in the others, to which such a build has no stage select and needs another plugin).
#include "variant.h"
#if PPON_OLD_STAGE_SELECT
#include <types.h>
#include <string.h>
#include "build.h"
#include "build_parts.h"

namespace Build {
    static const u32 OLD_SLOTS_PTR = 0x80495D00, OLD_PAGES_PTR = 0x80495D04;
    static const u32 OLD_COUNT_1 = 0x806B929C, OLD_COUNT_2 = 0x806B92A4, OLD_COUNT_EX = 0x80496002;

    static bool codePtr(u32 p) { return p >= 0x80000000 && p < 0x81800000; }

    // The slot table's and every page's pointer set (by the codeset).
    static bool pointersSet()
    {
        for (int i = 0; i <= STAGE_PAGES; i++) {
            if (!codePtr(*(const u32*)(OLD_SLOTS_PTR + 4 * i))) return false;
        }
        return true;
    }

    bool olderDesign() { return pointersSet() && hasRssPath(OLD_STAGE_PATH); }

    // "Stage Striking & Page Switch" of Project M (SSSbuttons.asm): a Gecko hook in the stage
    // select's button code whose body takes Brawl's own random switch (`ori r26, r26, 0xBE70`).
    // The stage select's module is only loaded with it, but the code handler writes the branch
    // every frame. The answer is kept: a codeset does not change while the game runs.
    bool projectMDesign()
    {
        static const u32 STRIKE_HOOK = 0x806B586C, ORI_SWITCH = 0x635ABE70;
        static const int BODY_WORDS = 24;   // (the 14th of Brawl Minus 5.1.5's)
        static bool s_found = false;
        if (s_found) return true;
        if (!pointersSet() || hasRssPath(OLD_STAGE_PATH)) return false;
        const u32 branch = *(const u32*)STRIKE_HOOK;
        if ((branch >> 26) != 18 || (branch & 3)) return false;
        const u32 body = STRIKE_HOOK + (u32)((s32)(branch << 6) >> 6);
        if (!codePtr(body)) return false;
        for (int i = 0; i < BODY_WORDS && !s_found; i++) s_found = ((const u32*)body)[i] == ORI_SWITCH;
        return s_found;
    }

    bool olderPages() { return olderDesign() || projectMDesign(); }

    int olderPageCount(int page)
    {
        return page == 0 ? *(const u8*)OLD_COUNT_1 : page == 1 ? *(const u8*)OLD_COUNT_2
                                                             : *(const u8*)(OLD_COUNT_EX + page - 2);
    }

    int olderSlotAt(int page, int pos) { return ((const u8*)*(const u32*)(OLD_PAGES_PTR + 4 * page))[pos]; }

    const u8* olderSlots() { return (const u8*)*(const u32*)OLD_SLOTS_PTR; }

    // The codeset's line `006B929C 000000nn` (a byte written every frame) that sets the page's
    // count, a little after the pages, which are data between its lines (StageTable.asm): the
    // count's place alone would have the codeset's again a frame later. NULL: not there.
    static u32* countLine(int page)
    {
        static const int SCAN_WORDS = 0x100;
        const u32 at = page == 0 ? OLD_COUNT_1 : page == 1 ? OLD_COUNT_2 : OLD_COUNT_EX + page - 2;
        u32* w = (u32*)(*(const u32*)OLD_PAGES_PTR & ~3u);
        for (int i = 0; i < SCAN_WORDS; i++) {
            if (w[i] == (at & 0x01FFFFFF) && w[i + 1] <= 0xFF) return w + i + 1;
        }
        return NULL;
    }

    bool projectMPagesWritable()
    {
        if (!projectMDesign()) return false;
        for (int page = 0; page < STAGE_PAGES; page++) {
            if (!countLine(page)) return false;
        }
        return true;
    }

    void writeProjectMPage(int page, const u8* slots, int n)
    {
        u32* line = countLine(page);
        if (!line) return;
        memcpy((void*)*(const u32*)(OLD_PAGES_PTR + 4 * page), slots, n);
        *line = (u32)n;
        // This frame's too: the stage select reads it before the codeset's lines run again.
        *(u8*)(page == 0 ? OLD_COUNT_1 : page == 1 ? OLD_COUNT_2 : OLD_COUNT_EX + page - 2) = (u8)n;
    }
}
#endif
