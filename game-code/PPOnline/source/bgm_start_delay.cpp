// A match's song never started on EmissaryRecomp with Cobalt X 1.35 (board card 1485, 2026-12-09):
// menus had music, the waiting room and every match were silent, online and offline.
//
// A match's song is prepared as the match loads and started by sora_melee's song task (Cobalt's
// sora_melee, text around 0x8094CA30; its state byte +0x40). Once the stream is prepared (state
// 2) the task waits in state 3 until the match lets the song go (+0x5C), then counts +0x60 frames
// down and starts it (fn_800791D4, the prepared stream's StartPrepared). +0x60 is what
// fn_800791F0 returns right after the prepare: Brawl's own code reads the song's start delay, the
// u16 at +4 of its entry in the song table (the song manager at *0x805A01D8, its +0x170 the
// entry, 0 for a song the disc's table does not have, which is every song from a tracklist).
//
// Cobalt's BOOST.GCT and NETBOOST.GCT patch fn_800791F0 twice:
//  - P+'s My Music (Project+/MyMusic.asm, Netplay/Net-MyMusic.asm) writes `lis r3,0x8054;
//    lhz r3,-0x1024(r3)` over its first two words: the delay of the tracklist's song, at
//    0x8053EFDC, where P+'s tracklist code puts it;
//  - Project+ Ex's CustomEnding.asm, later in the same file, hooks its first word: r3 = the
//    manager's +0x170, or its +0x194 (the song table's start) when that is 0, then back to
//    0x800791F4, which meant the game's `lhz r3,4(r3)`.
// The code handler writes the codes in file order every frame, so the hook's branch wins and
// returns to My Music's `lhz r3,-0x1024(r3)`: the delay is the u16 0x1024 bytes below the song
// table's start, in whatever object the heap put there. On Dolphin that was a block of zeros in a
// match (0 frames: the song starts with the match); on EmissaryRecomp, whose heap is laid out
// otherwise, it was an object's unwritten padding, 0xCCCC: 52,428 frames, about 14.5 minutes, so
// no song started before the match ended. Project+ itself has My Music in NETBOOST.GCT and the
// hook in NETPLAY.GCT, so My Music's words win there and the tracklist's delay is read.
//
// So before a song is prepared (fn_80079104, the song manager's prepare), when 0x800791F0 branches
// to that exact hook body and My Music's load follows it, the body's first two words become
// `lis r3,0x8054; b` (to its return branch): fn_800791F0 then reads the tracklist's delay at
// 0x8053EFDC, as My Music meant, on every engine. A build with only one of the two codes, or none,
// is left as it is.
#include "bgm_start_delay.h"

#include <OS/OSCache.h>

namespace BgmStartDelay {

    static const u32 START_DELAY = 0x800791F0;   // fn_800791F0: the song manager's start delay
    static const u32 MY_MUSIC_LOAD = 0xA063EFDC;  // lhz r3,-0x1024(r3) (My Music, at +4)
    // Project+ Ex's CustomEnding.asm hook body at 0x800791F0, as GCTRealMate builds it (4 lines).
    static const u32 HOOK_BODY[7] = {
        0x81830170,   // lwz r12,0x170(r3)
        0x2C0C0000,   // cmpwi r12,0
        0x4182000C,   // beq- +0xC
        0x7D836378,   // mr r3,r12
        0x48000008,   // b +8 (%END%)
        0x80630194,   // lwz r3,0x194(r3)
        0x60000000,   // nop (padding); +0x1C the branch back to 0x800791F4
    };
    static const u32 LIS_R3_8054 = 0x3C608054;   // lis r3,0x8054: My Music's first word
    static const u32 B_TO_RETURN = 0x48000018;   // b +0x18: from the body's +4 to its +0x1C

    typedef int (*PrepareFn)(void* manager, int a, int b, int song);
    static PrepareFn s_origPrepare = 0;

    static u32 branchTarget(u32 at)
    {
        const u32 w = *(const u32*)at;
        if ((w >> 26) != 18 || (w & 3) != 0) return 0;   // b, not bl / ba
        s32 off = (s32)(w & 0x03FFFFFC);
        if (off & 0x02000000) off -= 0x04000000;
        return at + (u32)off;
    }

    static void repair()
    {
        if (*(const u32*)(START_DELAY + 4) != MY_MUSIC_LOAD) return;
        const u32 body = branchTarget(START_DELAY);
        if (body < 0x80000000 || body >= 0x81800000) return;
        u32* w = (u32*)body;
        for (int i = 0; i < 7; i++)
            if (w[i] != HOOK_BODY[i]) return;
        if (branchTarget(body + 0x1C) != START_DELAY + 4) return;
        w[0] = LIS_R3_8054;
        w[1] = B_TO_RETURN;
        DCFlushRange(w, 8);
        ICInvalidateRange(w, 8);
    }

    static int hkPrepare(void* manager, int a, int b, int song)
    {
        repair();
        return s_origPrepare(manager, a, b, song);
    }

    void install(CoreApi* api)
    {
        api->syReplaceFunc(0x80079104, reinterpret_cast<void*>(hkPrepare), (void**)&s_origPrepare);
    }
}
