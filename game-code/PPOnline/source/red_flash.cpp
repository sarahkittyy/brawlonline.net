// Gecko Codes > Red Flash on L-Cancel Failure (docs/game-code.md, Gecko Codes; GitHub issue #32,
// AlephZeroChill's patch there).
//
// Wraps the landing initializer (sora_melee +0x169A04). It calls the original, which runs P+'s
// L-cancel hook (0x8087459C), and flashes the fighter red when that landing raised the missed count: P+'s total and successful landing counters (work floats 0x1000002A / 0x1000002B),
// read before and after the call. So P+ decides what counts as a miss (its input window, empty and
// auto-cancelled landings), and nothing is polled per frame. P+'s own white flash on a successful
// L-cancel is untouched.
//
// The colour blend state the flash sets is rolled back with the landing and never feeds what the
// match computes or its checksum, so a player with it on plays anyone (test_online_red_flash.py).
// Whose fighter: online (a match or the waiting room) this player's own; offline every human
// player's, all of them at this machine, never a CPU's (Sarah's board, 2026-12-01: "doesn't seem
// like these codes apply in offline games, only online ... should work everywhere, no?"). Never in
// a replay or a watched game.
#include <ft/fighter.h>
#include <sy_core.h>

#include "online_menu.h"
#include "ppom.h"
#include "red_flash.h"
#include "training_room.h"

extern "C" {
    extern u8 g_onlineCss;
    extern u8 g_onlineMatchGame;
}

namespace RedFlash {
    static const u32 TOTAL_AERIAL_LANDINGS = 0x1000002A;
    static const u32 SUCCESSFUL_L_CANCELS = 0x1000002B;
    static const float FLASH_FRAMES = 6.0f;

    typedef void (*LandingInitFn)(void*, soModuleAccesser*);
    static LandingInitFn originalLandingInit = NULL;

    // The match setup's player state (gmGlobalModeMelee players[i] +1, docs/brawl-memory-map.md):
    // 0 human, 1 CPU, 3 none.
    static const u32 GAME_GLOBAL = 0x805A00E0, MODE_MELEE = 0x08, PLAYERS = 0x98, PLAYER_SIZE = 0x5C;
    static const u8 PLAYER_HUMAN = 0;

    static bool isRam(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x94000000); }

    static bool isHuman(int playerNo)
    {
        if (playerNo < 0 || playerNo >= 7) return false;
        const u32 gg = *reinterpret_cast<const u32*>(GAME_GLOBAL);
        if (!isRam(gg)) return false;
        const u32 melee = *reinterpret_cast<const u32*>(gg + MODE_MELEE);
        if (!isRam(melee)) return false;
        return *reinterpret_cast<const u8*>(melee + PLAYERS + playerNo * PLAYER_SIZE + 1) == PLAYER_HUMAN;
    }

    static bool shouldFlash(const soModuleAccesser& modules)
    {
        if (!(PPOM::g_block.local.codes & PPOM::CODE_RED_FLASH_L_CANCEL) || OnlineMenu::nobodyPlaysHere())
            return false;

        // The fighter itself, never Nana (only the entry's active instance).
        const Fighter* fighter = static_cast<const Fighter*>(modules.m_stageObject);
        struct EntryList { ftEntry* entries; u32 count; };
        const EntryList& fighters = *reinterpret_cast<const EntryList*>(0x80624780);
        const u32 entryIndex = fighter->m_entryId & 0xFF;
        if (entryIndex >= fighters.count) return false;
        const ftEntry& entry = fighters.entries[entryIndex];
        if (entry.m_instances[entry.m_activeInstanceIndex & 3].m_fighter != fighter) return false;

        // Online: this player's own fighter only (the others' players are at their own machines).
        const bool waiting = TrainingRoom::active();
        if (waiting || (g_onlineCss && g_onlineMatchGame)) {
            const int localPort = waiting ? 0 : PPOM::g_block.local.localPort;
            return localPort < 4 && entry.m_playerNo == localPort;
        }
        // Offline: every human player is at this machine.
        return isHuman(entry.m_playerNo);
    }

    static float missedLandings(const soModuleAccesser& modules)
    {
        soWorkManageModule& work = *modules.getWorkManageModule();
        return work.getFloat(TOTAL_AERIAL_LANDINGS) - work.getFloat(SUCCESSFUL_L_CANCELS);
    }

    static void flashRed(soColorBlendModule& colours)
    {
        GXColor red = {};
        red.r = 255;
        red.a = 220;
        GXColor transparentRed = red;
        transparentRed.a = 0;
        colours.setFlash(red, true);

        // BrawlHeaders' setFlashColorFrame declaration omits the float duration.
        struct FlashMethods {
            void* preceding[10];
            void (*setFlashColorFrame)(soColorBlendModule*, const GXColor*, bool, float);
        };
        const FlashMethods* methods = *reinterpret_cast<const FlashMethods**>(&colours);
        methods->setFlashColorFrame(&colours, &transparentRed, true, FLASH_FRAMES);
    }

    static void onLanding(void* process, soModuleAccesser* modules)
    {
        const bool enabled = shouldFlash(*modules);
        const float before = enabled ? missedLandings(*modules) : 0.0f;
        originalLandingInit(process, modules);
        if (enabled && missedLandings(*modules) > before)
            flashRed(*modules->getColorBlendModule());
    }

    void install(CoreApi* api)
    {
        // Wrap landing init; P+'s L-cancel hook at 0x8087459C stays inside the original call.
        api->syReplaceFuncRel(0x00169A04, reinterpret_cast<void*>(onLanding),
                              reinterpret_cast<void**>(&originalLandingInit), 27 /* SORA_MELEE */);
    }
}
