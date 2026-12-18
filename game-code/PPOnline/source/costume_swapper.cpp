// Robin had no sound effects or voice online in Cobalt X in costumes 5-8 (bug report #820).
//
// Project+ Ex's "Character/Costume Swapper REVAMP" (Source/Community/Character-CostumeSwapper.asm,
// a C2 at 0x80946174, stLoaderPlayer's processBegin) changes the fighter a costume loads. Its one
// line, P+Ex's example, sends male Robin's (0x6E) costumes 4-7 to female Robin (0x5B). Cobalt's
// BOOST.txt (the Offline Launcher's codes) has the include commented out, as P+Ex ships it;
// NETBOOST.txt (the Netplay Launcher's, which online boots) has it on. Female Robin's
// FighterConfig (Fighter5B.dat) names sound bank 0x1B0, and the card has no pf/sfx/1B0.sawnd
// (Cobalt 1.35, 1.35.1 and 1.35.2), so the fighter played with no sound bank: no voice and no
// sounds of its own (the report's log: "load fighter sound kind:91", then "SDStreamOpen Failed:
// .../pf/sfx/1B0.sawnd"). Offline those costumes stay male Robin and P+Ex's "Soundbank Clone
// Fix" (SoundbankFix.asm, in both codesets) gives costumes 4-18 the female voice, 0x11AF.sawnd.
//
// The codesets are read once, as the game starts (Net-MultiGCT reads NETBOOST.GCT to 0x80550010
// in gfSceneManager::startSequence, before sqBoot), and the code handler writes only the hook's
// branch at 0x80946174 (every frame), never the code's own words. So on each setNextSequence (the
// first is sqBoot's, BootMenu's hook) the plugin checks that, where the codesets hold exactly
// that code (its C2 header and nine words as GCTRealMate builds them), its `li r4,0x5B` is a nop:
// the costume keeps the fighter the CSS gave it, as offline, on Dolphin and EmissaryRecomp
// alike. Any other swap, or the same code with other fighters, is left as it is. It changes which
// fighter plays, so both players of a match need it (the plugin of the same launcher release),
// and a replay or spectated game of a swapped Robin from before plays male Robin.
#include "costume_swapper.h"

#include <types.h>
#include <OS/OSCache.h>

namespace CostumeSwapper {

    // The expansion codeset (NETBOOST.GCT / BOOST.GCT, read to 0x80550010; Cobalt's runs to about
    // 0x80560BC0) and the main code list after it (from 0x80566528, up to 0x80597800 on REX).
    static const u32 CODES_START = 0x80550010;
    static const u32 CODES_END = 0x80597800;

    // C2 at 0x80946174, 5 lines: lbz r4,0(r31); %rangeSameCostume(0x6E,4,7,0x5B); stb r4,0(r31).
    static const u32 CODE[11] = {
        0xC2946174, 0x00000005,
        0x889F0000,   // lbz r4,0(r31)      the CSS's fighter (the original op)
        0x2C04006E,   // cmpwi r4,0x6E      male Robin
        0x40820018,   // bne- +0x18
        0x2C050004,   // cmpwi r5,4
        0x41800010,   // blt- +0x10
        0x2C050007,   // cmpwi r5,7
        0x41810008,   // bgt- +0x8
        0x3880005B,   // li r4,0x5B         female Robin
        0x989F0000,   // stb r4,0(r31)
    };
    static const int SWAP_WORD = 9;
    static const u32 NOP = 0x60000000;

    // Where the code was found; a build without it is looked through on its first few sequences
    // only (it is there from sqBoot's on).
    static u32 s_at = 0;
    static int s_looks = 0;
    static const int MAX_LOOKS = 4;

    static bool isCode(u32 at)
    {
        const u32* w = (const u32*)at;
        for (int i = 0; i < 11; i++)
            if (w[i] != CODE[i] && !(i == SWAP_WORD && w[i] == NOP)) return false;
        return true;
    }

    static void switchOff(u32 at)
    {
        u32* w = (u32*)at;
        if (w[SWAP_WORD] == NOP) return;
        w[SWAP_WORD] = NOP;
        DCFlushRange(&w[SWAP_WORD], 4);
        ICInvalidateRange(&w[SWAP_WORD], 4);
    }

    void apply()
    {
        if (s_at && isCode(s_at)) {
            switchOff(s_at);
            return;
        }
        if (s_looks >= MAX_LOOKS) return;
        s_looks++;
        for (u32 at = CODES_START; at + sizeof(CODE) <= CODES_END; at += 4) {
            if (*(const u32*)at != CODE[0] || !isCode(at)) continue;
            s_at = at;
            s_looks = 0;
            switchOff(at);
            return;
        }
    }
}
