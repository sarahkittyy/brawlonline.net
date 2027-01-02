// The stage's clock in online matches and replays (board card, 2026-12-09: REX Raturdays' Fancy
// Ruins, the island from Ittle Dew 2, desynced every time it was picked).
//
// A stage module that reads the console's clock sees each machine's own: Dolphin's Wii clock is
// the PC's local time (the recomp keeps its own), and nothing makes it the same for two players.
// Raturdays' st_fancyruins.rel reads OSGetTime once as the stage is built and works the date out
// of it (its fancyGetDate, text+0x10E4): from 6:00 to 18:59 it builds the stage's DayRoot, at any
// other hour its NightRoot, and on one day of the year its ValRoot (Valentine's, by the name).
// Two players whose hours fell on either side of those played two different stages from the
// first frame: a desync within a dozen frames of every game on it (prod, 2026-12-09: Raturdays
// Direct games ending in a desync at frame 11-12).
//
// OSGetTime (0x801E1B34) is replaced: called from a stage module (st_*.rel, whose code range is
// noted as it loads) while an online match is set up or runs (also a replay's and a watched
// game's), it returns STAGE_TIME, the same on every machine and in every replay; any other caller,
// and every stage offline, gets the console's clock as before (an offline match's replay tells its stage
// the time the match's was told). The caller is told by the return
// address (OSGetTime saves no LR and the replacement is entered by a plain branch, so LR is still
// the caller's).
//
// STAGE_TIME is a Wednesday, 2001-06-13, at 12:30 (OSGetTime counts the bus clock / 4 from
// 2000-01-01; half past, as Fancy Ruins' own date arithmetic comes out a little short and read
// 12:00 as hour 11): the stage's daytime, and no date any stage is known to make special (Fancy Ruins'
// day, Smashville's Saturday evening). It does not move: a stage reads it to pick how it looks,
// and anything a stage timed by it would have run differently on every machine anyway.
// The other stage modules that read the clock (2026-12-09): the disc's st_village.rel and P+'s
// st_smashville_ht, st_smashville_bigblue and st_rainbowcruise (Smashville's time of day and
// K.K. Slider). Online they are at 12:30 too: Smashville shows its daytime to everyone, where each
// player used to see their own hour.
#include <string.h>
#include "ppom.h"
#include "stage_clock.h"

extern "C" {
    extern u8 g_onlineCss;
    extern u8 g_onlineMatchGame;

    typedef s64 (*PpStageClockGetTimeFn)();
    // The code of the stage module loaded last, [start, end); one stage module is loaded at a time
    // (sora_melee's stage loader destroys the last one before it loads the next). Read by
    // hkGetTime's assembly, hence C names.
    u32 ppstageclock_textStart = 0, ppstageclock_textEnd = 0;
    PpStageClockGetTimeFn ppstageclock_origGetTime = 0;
}

namespace StageClock {

    static const s64 TIMER_CLOCK = 243000000 / 4;   // OS_TIMER_CLOCK (Wii: the 243 MHz bus / 4)
    static const s64 STAGE_DAYS = 366 + 31 + 28 + 31 + 30 + 31 + 12;   // 2000-01-01 to 2001-06-13
    static const s64 STAGE_TIME = (STAGE_DAYS * 86400 + 12 * 3600 + 30 * 60) * TIMER_CLOCK;
    static_assert(STAGE_TIME == 0x0009DFCD9ADF2180LL, "the replays recorded with it");

    static const u32 OS_GET_TIME = 0x801E1B34;
    // gfModuleInfo +0x1A: the module's name as it was asked for ("st_fancyruins.rel"; the name
    // gfModuleManager::isLoaded compares, 0x80027300).
    static const u32 INFO_NAME = 0x1A;

    struct SectionInfo {
        u32 offset;   // bit 0: executable
        u32 size;
    };

    // An offset of a REL header: an address once the module is linked, else from the header
    // (gfModuleHeader::getTextSectionAddr, 0x80026478, takes both).
    static u32 inModule(const gfModuleHeader* h, u32 offset)
    {
        return offset < (u32)h ? (u32)h + offset : offset;
    }

    static void onModuleLoaded(gfModuleInfo* info)
    {
        if (!info || !info->m_module || !info->m_module->header) return;
        const char* name = (const char*)info + INFO_NAME;
        if (strncmp(name, "st_", 3) != 0) return;
        const gfModuleHeader* h = info->m_module->header;
        const SectionInfo* sec = (const SectionInfo*)inModule(h, h->sectionInfoOffset);
        u32 start = 0xFFFFFFFF, end = 0;
        for (u32 i = 0; i < h->numSections && i < 32; i++) {
            if (!(sec[i].offset & 1) || !sec[i].size) continue;
            const u32 a = inModule(h, sec[i].offset & ~1u);
            if (a < start) start = a;
            if (a + sec[i].size > end) end = a + sec[i].size;
        }
        if (start < end) {
            ppstageclock_textStart = 0xFFFFFFFF;   // no range while it changes
            ppstageclock_textEnd = end;
            ppstageclock_textStart = start;
        }
        PPOM::g_block.skins.stageTime[0] = PPOM::g_block.skins.stageTime[1] = 0;
    }

    // What a stage module is told. Offline the console's clock, the match's first answer kept for the
    // match's replay (ppom.h stageTime), which tells its stage the same.
    extern "C" __attribute__((used)) s64 ppstageclock_forStage()
    {
        if (g_onlineCss && g_onlineMatchGame) return STAGE_TIME;
        PPOM::Skins& sk = PPOM::g_block.skins;
#ifndef WII_PLAYER
        if (sk.stageTimeWanted[0] | sk.stageTimeWanted[1]) {
            return ((s64)sk.stageTimeWanted[0] << 32) | sk.stageTimeWanted[1];
        }
#endif
        const s64 now = ppstageclock_origGetTime();
        if (!(sk.stageTime[0] | sk.stageTime[1])) {
            sk.stageTime[0] = (u32)(now >> 32);
            sk.stageTime[1] = (u32)now;
        }
        return now;
    }

    // OSGetTime's replacement. Naked, using only r4, r5 and cr0: OSGetTime itself changes r3-r5 and
    // cr0, and hand-written callers (P+'s codes) may count on the rest. LR is the caller's return
    // address. A stage's call goes on to ppstageclock_forStage, a plain function (the stage modules are
    // compiled code); any other to the original (its trampoline). Both return to the caller.
    __attribute__((naked)) static void hkGetTime()
    {
        asm volatile(
            "mflr 5\n\t"
            "lis 4, ppstageclock_textStart@ha\n\t"
            "lwz 4, ppstageclock_textStart@l(4)\n\t"
            "cmplw 5, 4\n\t"
            "blt 1f\n\t"
            "lis 4, ppstageclock_textEnd@ha\n\t"
            "lwz 4, ppstageclock_textEnd@l(4)\n\t"
            "cmplw 5, 4\n\t"
            "bge 1f\n\t"
            "b ppstageclock_forStage\n\t"
            "1:\n\t"
            "lis 5, ppstageclock_origGetTime@ha\n\t"
            "lwz 5, ppstageclock_origGetTime@l(5)\n\t"
            "mtctr 5\n\t"
            "bctr\n\t");
    }

    void install(CoreApi* api)
    {
        api->syReplaceFunc(OS_GET_TIME, reinterpret_cast<void*>(hkGetTime), (void**)&ppstageclock_origGetTime);
        api->moduleLoadEventSubscribe(onModuleLoaded);
    }
}
