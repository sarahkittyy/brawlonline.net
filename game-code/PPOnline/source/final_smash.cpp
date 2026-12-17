// A fighter goes into its Final Smash only while it has one (board card, 2026-12-14: Combo Mode's
// Marth did his Final Smash from up taunt with B, no Smash Ball).
//
// Combo Mode 1.2.1's FitMarth.pac gives both up taunt subactions (AppealHi, 0x1BC and 0x1BD) a
// first event "change action to 0x116 on a B press" (02010300: 0x116, requirement 0x30 button
// press, button 1), and 0x116 is every fighter's Final Smash status (its unique status 4, after
// the specials 0x112-0x115). Such a term reaches the fighter through soStatusModuleImpl::
// checkTransition, which asks for the change with changeStatusRequest (this module's vtable
// +0x14, sora_melee .text+0x74B94). That is wrapped: a request for 0x116 from a taunt by a fighter
// without a Final Smash is refused, as if the term had not been met, and the taunt goes on.
//
// From a taunt only (Appeal 0x10C, Smash Appeal 0x10D): movesets use 0x116 as an action of their
// own too (bug report #784, 2026-12-17: Cobalt 1.35.1's Sora, FitSora.pac, ends two falling
// scripts of his air down special with "change action to 0x116 on ground", his landing). Refused
// in every status, that Sora fell on and stayed in his fall on the ground.
//
// "Has a Final Smash" is the game's own Final work flag (0x12000006). The fighter's setFinal
// (.text+0x12D228; ftManager::setFinal, as a broken Smash Ball) sets it with Final_Available, and
// it stays on through the Final Smash: startFinal (.text+0x12D7F0) only clears Final_Available.
// The request passes when the fighter has the flag or its entry's active fighter has it (Nana with
// Popo's). Only the fighters of g_ftEntryManager's entries are checked; items, articles and stage
// objects keep any status they ask for.
//
// Only on a build whose entry of mm's games table has `layout.finalSmashGuard` [1] (Combo Mode's;
// LAYOUT's finalSmashGuard, which Dolphin writes on the menus from mm's hello-resp): the quirk is
// one build's moveset, and no other build gets a rule of the game changed for it. Every machine of
// a match has the same entry, so the same rule; a Dolphin that has not heard from mm (offline, mm
// down) leaves it off, as on P+.
#include <ft/fighter.h>
#include <sy_core.h>

#include "final_smash.h"
#include "layout.h"

namespace FinalSmash {
    static const int STATUS_FINAL = 0x116;
    static const u32 FLAG_FINAL = 0x12000006;
    // soWorkManageModule's isFlag, as Fighter (.text+0x12D1A8) calls it. BrawlHeaders' class puts
    // it elsewhere, so it is called through the slot.
    static const u32 WORK_IS_FLAG = 0x4C;
    static const u32 STAGE_OBJECT_MODULES = 0x60;   // StageObject's soModuleAccesser*
    static const u32 STATUS_KIND = 0x34;            // soStatusModuleImpl's current status (harness brawl.py)
    static const int STATUS_APPEAL = 0x10C;
    static const int STATUS_SMASH_APPEAL = 0x10D;

    typedef bool (*ChangeStatusRequestFn)(void* statusModule, int status, soModuleAccesser* modules);
    static ChangeStatusRequestFn s_origChangeStatusRequest = NULL;

    static bool isRam(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x94000000); }

    // The entry whose fighter (any instance: Zelda/Sheik, the Trainer's Pokémon) this is, or NULL.
    // g_ftEntryManager's list (0x80624780 {entries, count}) has 9 entries in a 2-player Versus.
    static const ftEntry* entryOf(const void* object)
    {
        struct EntryList { ftEntry* entries; u32 count; };
        const EntryList& fighters = *reinterpret_cast<const EntryList*>(0x80624780);
        if (!isRam((u32)fighters.entries) || fighters.count > 32) return NULL;
        for (u32 i = 0; i < fighters.count; i++)
            for (int j = 0; j < 4; j++)
                if (fighters.entries[i].m_instances[j].m_fighter == object) return &fighters.entries[i];
        return NULL;
    }

    static bool hasFinal(const soModuleAccesser* modules)
    {
        if (!isRam((u32)modules)) return true;
        soWorkManageModule* work = modules->getWorkManageModule();
        if (!isRam((u32)work)) return true;
        typedef bool (*IsFlagFn)(soWorkManageModule*, u32);
        const IsFlagFn isFlag = *reinterpret_cast<IsFlagFn*>(*reinterpret_cast<u8**>(work) + WORK_IS_FLAG);
        return isFlag(work, FLAG_FINAL);
    }

    static bool hkChangeStatusRequest(void* statusModule, int status, soModuleAccesser* modules)
    {
        const int from = isRam((u32)statusModule) ? *reinterpret_cast<const int*>((const u8*)statusModule + STATUS_KIND) : -1;
        if (status == STATUS_FINAL && g_finalSmashGuard && (from == STATUS_APPEAL || from == STATUS_SMASH_APPEAL) && isRam((u32)modules)) {
            const ftEntry* entry = entryOf(modules->m_stageObject);
            if (entry && !hasFinal(modules)) {
                const Fighter* active = entry->m_instances[entry->m_activeInstanceIndex & 3].m_fighter;
                if (!active || (const void*)active == (const void*)modules->m_stageObject ||
                    !hasFinal(*reinterpret_cast<soModuleAccesser* const*>((const u8*)active + STAGE_OBJECT_MODULES)))
                    return false;
            }
        }
        return s_origChangeStatusRequest(statusModule, status, modules);
    }

    void install(CoreApi* api)
    {
        api->syReplaceFuncRel(0x00074B94, reinterpret_cast<void*>(hkChangeStatusRequest),
                              reinterpret_cast<void**>(&s_origChangeStatusRequest), 27 /* SORA_MELEE */);
    }
}
