// Per-port random character filter (random_filter.h).
#include <string.h>

#include "build.h"
#include "filter_view.h"
#include "online.h"
#include "online_menu.h"
#include "random_filter.h"
#include "room_bar.h"

extern "C" {
    extern u8 g_onlineCss;
    RandomFilter::State g_randomFilter;
    void pponline_filterSetChar();   // the setChar hook (below)
}

namespace RandomFilter {
    static const u32 BTN_L = 0x0040;
    static const u32 BTN_OTHERS = 0x1F3F;   // d-pad, Z, R, A, B, X, Y, START (not the sticks' bits)
    static const int TAP_FRAMES = 30;       // held longer, L is no tap
    static const int HAND_GRID_HOLDING = 7;
    static const int SFX_ON = 0x26;      // menu "enter"
    static const int SFX_OFF = 0x28;     // menu "exit"
    static const int SFX_RESET = 0x25;   // menu "enter 3"
    static const int SFX_REPEAT = 2;     // stacked identical voices for tactile volume

    static const u32 SEL_CHAR_TEXT = 0x806828C4;
    static const u32 SEL_CHAR_TEXT_END = 0x806A07F0;
    static const u32 SET_CHAR_REL_OFF = 0x1469C;   // muSelCharPlayerArea::setChar (0x80696F60)

    static u8* s_lastTask = NULL;
    static bool s_prevHuman[4];
    static u8 s_prevPad[4];
    static bool s_prevCoinMoving[4];
    static int s_prevChar[4];
    static u8 s_tap[4];        // frames L has been down as a tap that may still count, 0 none
    static int s_tapChar[4];   // the tile it went down on
    static const int LOOK_AFTER = 45;   // frames the filter stays shown once L is let go
    static bool s_look[4];     // that L is still down: its controller's filter is shown on the grid
    static u8 s_lookLeft[4];   // frames it still is after that
    static int s_lookPort = 0;   // the last port that asked: one filter is shown at a time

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

    // Melee Random's instant pick (the coin put down off the grid), drawn from the filter instead:
    // the CSS id setChar goes on with. Its Gecko C2 hook at 0x8068AE24 (which the code handler
    // writes again every frame) is left alone. `sp` is setChar's own frame. P+'s AsyncRSP plugin
    // replaces setChar and calls it on from its own code, so the caller is looked for one frame
    // further up too.
    extern "C" int pponline_filterSetCharCss(const u8* area, int css, u32 r5, u32 lr, const u32* sp)
    {
        if (css == Build::CSS_NONE || css == Build::CSS_RANDOM || !isPtr((u32)area) || *(const int*)area != 0 ||
            *(const int*)(area + 0x1B4) != 1)
            return css;
        const int pad = *(const int*)(area + 0x1DC);
        if (!hasPool(pad)) return css;
        if (!isMeleeRandomCaller(lr, r5)) {
            const u32 caller = sp[0];
            const u32 above = isPtr(caller) ? *(const u32*)caller : 0;
            if (!isPtr(above) || !isMeleeRandomCaller(*(const u32*)(above + 4), r5)) return css;
        }
        const int pick = roll(pad);
        return pick >= 0 && pick < Build::CSS_IDS && pick != Build::CSS_NONE && pick != Build::CSS_RANDOM ? pick : css;
    }

    // setChar(area, css, r5)'s second instruction, `mflr r0` (0x80696F64; back at +8). Not its
    // first: AsyncRSP replaces that one, and a second replacement is called through a copy of the
    // first one's branch, which goes nowhere from the copy's place. Whichever plugin loads last has
    // that copy (on REX's card AsyncRSP loads after this plugin, and the game crashed as its
    // character select opened). r5 is kept: P+'s "CSS keeps character choice for inactive ports"
    // passes 0xC0DE in it.
    extern "C" __attribute__((naked)) void pponline_filterSetChar()
    {
        asm volatile(
            "mflr 0\n\t"
            "mr 7, 1\n\t"
            "stwu 1, -0x20(1)\n\t"
            "stw 0, 0x8(1)\n\t"
            "stw 3, 0xC(1)\n\t"
            "stw 5, 0x10(1)\n\t"
            "mr 6, 0\n\t"
            "bl pponline_filterSetCharCss\n\t"
            "mr 4, 3\n\t"
            "lwz 3, 0xC(1)\n\t"
            "lwz 5, 0x10(1)\n\t"
            "lwz 0, 0x8(1)\n\t"
            "addi 1, 1, 0x20\n\t"
            "lis 12, 0x8069\n\t"
            "ori 12, 12, 0x6F68\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // L tapped alone with the coin in hand (GameCube, Classic Controller; a sideways Wii Remote's
    // bit 0x40 is not L) edits this pad's pool: the tile under the hand put in or taken out, '?'
    // the whole pool cleared. It counts when L is let go, on the tile it went down on, with no
    // other button down since and the coin still in the hand: P+'s Code Menu (L + R + D-pad Down)
    // and an L held while A puts the coin down edited the pool on L's press. An L pressed on a tile
    // is taken from the game's pads whether it ends as a tap or not, so a room's host does not
    // switch Public / Private with it.
    static void tickTap(int port, int pad, u8* area, u8* ps, bool canEdit, int hovered)
    {
        const u8* st = ps + 0x244 + 0x40 * pad;
        const int type = *(volatile const int*)(st + 0x3C);
        const bool onRandom = hovered == Build::CSS_RANDOM;
        if (!canEdit || *(volatile const s8*)(st + 0x38) == -1 /* unplugged */ || (type != 0 && type != 1) ||
            (!onRandom && !inRandomPool(hovered))) {
            s_tap[port] = 0;
            return;
        }
        const u32 held = *(volatile const u32*)(st + 0x0) | *(volatile const u32*)(st + 0x8);
        if (*(volatile const u32*)(st + 0xC) & BTN_L) {
            s_tap[port] = 1;
            s_tapChar[port] = hovered;
            s_look[port] = true;
            s_lookPort = port;
            maskPadPressed(ps, pad, BTN_L, g_onlineCss != 0);
        }
        if (!s_tap[port]) return;
        if ((held & BTN_OTHERS) || hovered != s_tapChar[port] || s_tap[port] > TAP_FRAMES) {
            s_tap[port] = 0;
            return;
        }
        if (held & BTN_L) {
            s_tap[port]++;
            return;
        }
        s_tap[port] = 0;
        int sfx = SFX_RESET;
        if (onRandom) {
            memset(g_randomFilter.pools[pad], 0, MASK_BYTES);
            g_randomFilter.clears++;
        } else {
            u8& byte = g_randomFilter.pools[pad][hovered >> 3];
            const u8 bit = (u8)(1u << (hovered & 7));
            byte ^= bit;
            g_randomFilter.toggles++;
            sfx = (byte & bit) ? SFX_ON : SFX_OFF;
        }
        if (!g_onlineCss) refreshPreRoll(area, pad);
        playSfx(sfx);
    }

    // The filter on the grid (filter_view.cpp): from an L that went down on a tile until a moment
    // after it is let go, so a tap shows what it did, for as long as the coin is in the hand.
    static void tickLook(int port, const u8* st, bool canLook)
    {
        if (!canLook) {
            s_look[port] = false;
            s_lookLeft[port] = 0;
            return;
        }
        if (s_look[port]) {
            s_lookLeft[port] = LOOK_AFTER;
            const u32 held = *(volatile const u32*)(st + 0x0) | *(volatile const u32*)(st + 0x8);
            if (!(held & BTN_L)) s_look[port] = false;
        } else if (s_lookLeft[port]) {
            s_lookLeft[port]--;
        }
    }

    static void stopPort(int port)
    {
        s_prevHuman[port] = false;
        s_tap[port] = 0;
        s_look[port] = false;
        s_lookLeft[port] = 0;
    }

    void install(CoreApi* api)
    {
        api->sySimpleHookRel(SET_CHAR_REL_OFF + 4, reinterpret_cast<void*>(pponline_filterSetChar),
                             10 /* sora_menu_sel_char */);
    }

    void tick()
    {
        if (!Online::inScene("scSelctCharacter")) {
            s_lastTask = NULL;
            for (int i = 0; i < 4; i++) stopPort(i);
            FilterView::reset();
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

        int counts[4] = {0, 0, 0, 0}, colours[4] = {0, 1, 2, 3};   // on '?' (RoomBar::filterCounts)
        const u8* shown = NULL;
        u32 shownVersion = 0;
        for (int port = 0; port < 4; port++) {
            u8* area = *(u8**)(task + 0x44 + 4 * port);
            if (!isPtr((u32)area) || *(const int*)area != 0 || *(const int*)(area + 0x1B4) != 1) {
                stopPort(port);
                continue;
            }
            const int pad = *(const int*)(area + 0x1DC);
            if (pad < 0 || pad >= PADS) {
                stopPort(port);
                continue;
            }

            const bool padBlocked = blocked || OnlineMenu::padHeldFromBefore(pad);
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

            tickTap(port, pad, area, ps,
                    !padBlocked && handFree && coinHeld && *(const int*)(hand + 0x80) == HAND_GRID_HOLDING, hovered);
            for (int css = 0; css < Build::CSS_IDS; css++) counts[port] += isSelected(pad, css) ? 1 : 0;
            colours[port] = (int)(*(const u32*)(area + 0x1B0) & 3);
            tickLook(port, ps + 0x244 + 0x40 * pad, !padBlocked && coinHeld);
            if (s_lookLeft[port] && (!shown || port == s_lookPort)) {
                shown = g_randomFilter.pools[pad];
                shownVersion = g_randomFilter.toggles + g_randomFilter.clears + ((u32)(pad + 1) << 24);
            }
        }
        FilterView::tick(task, shown, shownVersion);
        RoomBar::filterCounts(task, counts, colours);
    }
}
