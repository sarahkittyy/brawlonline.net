// Sheik's Chain froze Brawl for good (seen in the replay of bug report #1212, vBrawl).
//
// Sheik's Chain has four hitboxes, one per link. Her move script makes them once, and from then on
// her code (ft_zelda text+0x1E7DC) clears them and switches them back on as the links move, with
// soCollisionAttackModule::set(index, group): the one without data, for a hitbox that has been made.
// The script can miss them. In the air it makes them at frame 21, on the ground at frame 20, and
// landing at frame 20 goes on in the ground's animation at frame 20, past its line. Her code then
// switches four hitboxes on that were never made. If no earlier move of the match had that many, the
// group has no shape for them (0x8015C1EC returns null) and the hitbox's update calls through the
// null shape (0x80760524), in Brawl itself, with any mod.
//
// A hitbox without a shape was never made: there is nothing to switch on, and the call returns. With
// a shape nothing changes, so a game against a version without this stays the same.
#include <sy_core.h>
#include <types.h>

#include "attack_guard.h"

namespace AttackGuard {

    static const u32 SET_AGAIN = 0x3A0C4;    // sora_melee text: soCollisionAttackModuleImpl::set(index, group)
    static const u32 GROUPS = 0x70;          // the module's collision (+0x68), its array of groups (+8)
    static const u32 ARRAY_AT = 0xC;         // soArray's at(index), in its vtable
    static const u32 SHAPE_COUNT = 0x24;     // a group's list of shapes (+0x1C), its count (u16, +8)

    typedef void (*SetFn)(void*, u32, u32);
    static SetFn s_origSet = NULL;

    static void hkSet(void* module, u32 index, u32 group)
    {
        void* groups = *reinterpret_cast<void**>((u8*)module + GROUPS);
        typedef u8* (*AtFn)(void*, u32);
        const u8* g = (*reinterpret_cast<AtFn*>(*reinterpret_cast<u8**>(groups) + ARRAY_AT))(groups, group);
        if (index >= *reinterpret_cast<const u16*>(g + SHAPE_COUNT)) return;
        s_origSet(module, index, group);
    }

    void install(CoreApi* api)
    {
        api->syReplaceFuncRel(SET_AGAIN, reinterpret_cast<void*>(hkSet), reinterpret_cast<void**>(&s_origSet), 27 /* SORA_MELEE */);
    }
}
