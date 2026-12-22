// Per-port random character filter (random_filter.h).
#include <string.h>

#include "build.h"
#include "online.h"
#include "online_menu.h"
#include "random_filter.h"

extern "C" {
    extern u8 g_onlineCss;
    RandomFilter::State g_randomFilter;
    void* g_randFilterOrigSetChar = NULL;
}

namespace RandomFilter {
    static const u32 BTN_L = 0x0040;
    static const int HAND_GRID_HOLDING = 7;
    static const int SFX_ON = 0x26;      // menu "enter"
    static const int SFX_OFF = 0x28;     // menu "exit"
    static const int SFX_RESET = 0x25;   // menu "enter 3"
    static const int SFX_REPEAT = 2;     // stacked identical voices for tactile volume

    static const u32 SEL_CHAR_TEXT = 0x806828C4;
    static const u32 SEL_CHAR_TEXT_END = 0x806A07F0;
    static const u32 SET_CHAR_REL_OFF = 0x1469C;   // muSelCharPlayerArea::setChar (0x80696F60)
    static const u32 SET_CHAR_ADDR = SEL_CHAR_TEXT + SET_CHAR_REL_OFF;

    static u8* s_lastTask = NULL;
    static bool s_prevHuman[4];
    static u8 s_prevPad[4];
    static bool s_prevCoinMoving[4];
    static int s_prevChar[4];

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x94000000); }

    static u8* padSystem()
    {
        u32 p = *(u32*)0x805A0040;
        return isPtr(p) ? (u8*)p : NULL;
    }

    static u8* cssTask()
    {
        u32 mgr = *(u32*)0x805A0060;
        if (!isPtr(mgr)) return NULL;
        u32 scene = *(u32*)(mgr + 4);
        if (!isPtr(scene)) return NULL;
        u32 task = *(u32*)(scene + 0x400);
        return isPtr(task) ? (u8*)task : NULL;
    }

    static void playSfx(int id)
    {
        typedef void (*PlaySEFn)(void*, int, int, int, int, int);
        void* snd = *(void**)0x805A01D0;   // g_sndSystem
        if (!snd) return;
        for (int i = 0; i < SFX_REPEAT; i++) ((PlaySEFn)0x800742B0)(snd, id, -1, 0, 0, -1);
    }

    // Strip `mask` from this frame's pressed fields of `pad` (sys, game, menu) so neither Brawl
    // nor OnlineMenu::tickRoom acts on an L press already consumed by the filter. Online, also
    // clear the merged pads (OnlineMenu reads per-pad sys, Brawl menus may read merged).
    static void maskPadPressed(u8* ps, int pad, u32 mask, bool merged)
    {
        for (u32 base = 0x244; base < 0x844; base += 0x200) {
            u32* f = (u32*)(ps + base + 0x40 * pad);
            f[3] &= ~mask;
            f[5] &= ~mask;
        }
        if (merged) {
            for (u32 off = 0x844; off < 0x944; off += 0x40) {
                u32* f = (u32*)(ps + off);
                f[3] &= ~mask;
                f[5] &= ~mask;
            }
        }
    }

    static bool isSelected(int pad, int css)
    {
        if (pad < 0 || pad >= PADS || css < 0 || css >= Build::CSS_IDS) return false;
        return (g_randomFilter.pools[pad][css >> 3] & (1u << (css & 7))) != 0;
    }

    bool hasPool(int pad)
    {
        if (pad < 0 || pad >= PADS) return false;
        const u8* m = g_randomFilter.pools[pad];
        for (int i = 0; i < MASK_BYTES; i++) {
            if (m[i]) return true;
        }
        return false;
    }

    static bool inRandomPool(int css)
    {
        if (css < 0 || css >= Build::CSS_IDS || css == Build::CSS_NONE || css == Build::CSS_RANDOM) return false;
        u8 pool[Build::CSS_IDS];
        int n = Build::randomPool(pool);
        for (int i = 0; i < n; i++) {
            if (pool[i] == (u8)css) return true;
        }
        return false;
    }

    int roll(int pad)
    {
        typedef int (*RandiFn)(int);
        u8 pool[Build::CSS_IDS];
        int n = Build::randomPool(pool);
        if (n <= 0) return 0;

        int pick = -1;
        if (hasPool(pad)) {
            u8 filtered[Build::CSS_IDS];
            u8 seen[MASK_BYTES];
            memset(seen, 0, sizeof(seen));
            int m = 0;
            for (int i = 0; i < n; i++) {
                u8 css = pool[i];
                if (!isSelected(pad, css)) continue;
                if (seen[css >> 3] & (1u << (css & 7))) continue;
                seen[css >> 3] |= (u8)(1u << (css & 7));
                filtered[m++] = css;
            }
            if (m > 0) {
                int idx = ((RandiFn)0x8003FC7C)(m);
                pick = filtered[(u32)idx % (u32)m];
            }
        }
        if (pick < 0) {
            // Empty pool (or no saved pick exists on this build's roster): vanilla random order.
            int idx = ((RandiFn)0x8003FC7C)(n);
            pick = pool[(u32)idx % (u32)n];
        }
        if (pad >= 0 && pad < PADS) g_randomFilter.lastRoll[pad] = (u16)(pick + 1);
        return pick;
    }

    static void refreshPreRoll(u8* area, int pad)
    {
        *(int*)(area + 0x410) = roll(pad);
    }

    // P+'s All-Star hook inside setChar (0x806970EC) clobbers r15 (room_css.cpp); preserve r14-r31
    // around the original call so compiler-allocated callee-saved registers stay intact. Keep r5
    // intact too: P+'s "CSS keeps character choice for inactive ports" passes sentinel 0xC0DE in r5.
    __attribute__((naked)) static u32 callOrigSetChar(u8* area, int css, u32 r5, u32 target)
    {
        asm volatile(
            "stwu 1, -0x60(1)\n\t"
            "mflr 0\n\t"
            "stw 0, 0x64(1)\n\t"
            "stmw 14, 0x10(1)\n\t"
            "mtctr 6\n\t"
            "bctrl\n\t"
            "lmw 14, 0x10(1)\n\t"
            "lwz 0, 0x64(1)\n\t"
            "mtlr 0\n\t"
            "addi 1, 1, 0x60\n\t"
            "blr\n\t");
    }

    // Resolve the next handler behind our syReplaceFuncRel on setChar (0x80696F60). P+'s own
    // AsyncRSP plugin loads alphabetically before PPOnline and hooks setChar first, so Syringe's
    // trampoline copies AsyncRSP's PC-relative `b` word verbatim; running that word from the
    // trampoline's address would jump out of bounds. Follow a relative `b` from SET_CHAR_ADDR so
    // we chain cleanly into AsyncRSP (or any earlier plugin), else run the trampoline as usual.
    static u32 nextSetCharTarget()
    {
        u32 tramp = (u32)g_randFilterOrigSetChar;
        if (!isPtr(tramp)) return 0;
        u32 op = *(const u32*)tramp;
        if ((op & 0xFC000003u) == 0x48000000u) {
            s32 disp = (s32)(op & 0x03FFFFFCu);
            if (disp & 0x02000000) disp -= 0x04000000;
            u32 target = SET_CHAR_ADDR + (u32)disp;
            if (isPtr(target)) return target;
        }
        return tramp;
    }

    // Identify Melee Random Rewrite's call to setChar (0x80696F60) without depending on per-frame
    // A-press arming (which missed rapid B->A drops where area+0x1B8 still held the old character).
    // Melee Random runs from its Gecko code cave in MEM1 (outside sel_char), never passes the
    // 0xC0DE sentinel used by "CSS keeps character choice for inactive ports", and immediately
    // calls refreshPanel (0x806939BC: `ori rX, rX, 0x39BC`) right after setChar returns.
    static bool isMeleeRandomCaller(u32 lr, u32 r5)
    {
        if (r5 == 0xC0DEu) return false;
        if ((lr & 3u) != 0 || lr < 0x80001800u || lr >= 0x817FFFE0u) return false;
        if (lr >= SEL_CHAR_TEXT && lr < SEL_CHAR_TEXT_END) return false;
        const u32* code = (const u32*)lr;
        for (int i = 0; i < 6; i++) {
            if ((code[i] & 0xFC00FFFFu) == 0x600039BCu) return true;
        }
        return false;
    }

    // Intercept Melee Random's edge-drop instant pick without conflicting with its Gecko C2 hook
    // at 0x8068AE24 (which the code handler rewrites every frame). Swap its rolled CSS slot id
    // for a filtered roll before refreshPanel / incCostume / commit.
    static u32 hkSetChar(u8* area, int css, u32 r5)
    {
        u32 lr = (u32)__builtin_return_address(0);
        if (isPtr((u32)area) && *(const int*)area == 0 && *(const int*)(area + 0x1B4) == 1 &&
            isMeleeRandomCaller(lr, r5) &&
            css != Build::CSS_NONE && css != Build::CSS_RANDOM) {
            int pad = *(const int*)(area + 0x1DC);
            if (hasPool(pad)) {
                int pick = roll(pad);
                if (pick >= 0 && pick < Build::CSS_IDS && pick != Build::CSS_NONE && pick != Build::CSS_RANDOM)
                    css = pick;
            }
        }
        u32 target = nextSetCharTarget();
        return target ? callOrigSetChar(area, css, r5, target) : 0;
    }

    void install(CoreApi* api)
    {
        api->syReplaceFuncRel(SET_CHAR_REL_OFF, reinterpret_cast<void*>(hkSetChar),
                              &g_randFilterOrigSetChar, 10 /* sora_menu_sel_char */);
    }

    void tick()
    {
        if (!Online::inScene("scSelctCharacter")) {
            s_lastTask = NULL;
            for (int i = 0; i < 4; i++) s_prevHuman[i] = false;
            return;
        }
        u8* task = cssTask();
        u8* ps = padSystem();
        if (!task || !ps) return;

        const bool newTask = task != s_lastTask;
        s_lastTask = task;
        // Skip edits while P+'s Code Menu is open offline (0x804E0034 == 4, freeze flag 0x805B8A08)
        // or while an online overlay/lock owns the CSS.
        const bool codeMenuOpen = *(volatile const u32*)0x804E0034 == 4 && *(volatile const u32*)0x805B8A08 != 0;
        const bool blocked = codeMenuOpen || OnlineMenu::randomFilterBlocked();

        for (int port = 0; port < 4; port++) {
            u8* area = *(u8**)(task + 0x44 + 4 * port);
            if (!isPtr((u32)area) || *(const int*)area != 0 || *(const int*)(area + 0x1B4) != 1) {
                s_prevHuman[port] = false;
                continue;
            }
            const int pad = *(const int*)(area + 0x1DC);
            if (pad < 0 || pad >= PADS) {
                s_prevHuman[port] = false;
                continue;
            }

            u8* hand = *(u8**)(area + 0x1A8);
            const bool handOk = isPtr((u32)hand);
            const bool coinMoving = area[0x1F8] != 0 || area[0x1F9] != 0;
            const bool coinHeld = area[0x1F8] != 0 && area[0x1F9] == 0 && handOk && *(const u32*)(hand + 0xA0) != 0;
            const bool handFree = handOk && *(const int*)(hand + 0xA4) == 0;
            const int hovered = *(const int*)(area + 0x1B8);

            // Offline CSS: keep each port's deferred random pre-roll (area+0x410) drawn from its
            // filter at CSS entry and on every drop onto '?'. Empty pools leave Brawl untouched.
            if (!g_onlineCss) {
                const bool becameHuman = newTask || !s_prevHuman[port] || s_prevPad[port] != (u8)pad;
                const bool droppedOnRandom = !coinMoving && hovered == Build::CSS_RANDOM &&
                                             (s_prevCoinMoving[port] || s_prevChar[port] != Build::CSS_RANDOM);
                if ((becameHuman || droppedOnRandom) && hasPool(pad)) {
                    refreshPreRoll(area, pad);
                }
            }

            s_prevHuman[port] = true;
            s_prevPad[port] = (u8)pad;
            s_prevCoinMoving[port] = coinMoving;
            s_prevChar[port] = hovered;

            if (blocked || !handFree || !coinHeld) continue;

            const u8* st = ps + 0x244 + 0x40 * pad;
            if (*(volatile const s8*)(st + 0x38) == -1) continue;   // disconnected
            const u32 pressed = *(volatile const u32*)(st + 0xC);
            const int type = *(volatile const int*)(st + 0x3C);

            // GameCube (0) and Classic Controller (1): L (0x40) edits/clears this pad's pool
            // while holding the coin over a CSS grid tile (character or '?').
            // (On a sideways Wii Remote, type 2, bit 0x40 is not L.)
            if ((type == 0 || type == 1) && (pressed & BTN_L) && *(const int*)(hand + 0x80) == HAND_GRID_HOLDING) {
                if (hovered == Build::CSS_RANDOM) {
                    memset(g_randomFilter.pools[pad], 0, MASK_BYTES);
                    g_randomFilter.clears++;
                    if (!g_onlineCss) refreshPreRoll(area, pad);
                    playSfx(SFX_RESET);
                    maskPadPressed(ps, pad, BTN_L, g_onlineCss != 0);
                } else if (inRandomPool(hovered)) {
                    u8& byte = g_randomFilter.pools[pad][hovered >> 3];
                    const u8 bit = (u8)(1u << (hovered & 7));
                    byte ^= bit;
                    g_randomFilter.toggles++;
                    if (!g_onlineCss) refreshPreRoll(area, pad);
                    playSfx((byte & bit) ? SFX_ON : SFX_OFF);
                    maskPadPressed(ps, pad, BTN_L, g_onlineCss != 0);
                }
            }
        }
    }
}
