// The random filter shown on the character select's grid (filter_view.h).
//
// The grid's icons are MuObjects of one model (MenSelchrFace*: the tile, the face, the frame, on
// some builds a name), in an array in muSelCharTask: +0x16C on Brawl's grid, elsewhere on a build
// that made room for more (REX: +0x110, 242 of them), so its place is read from the game's own
// code. Which icon has a CSS id is Brawl's own answer (sel_char 0x80690318), which the builds with
// larger grids patch for theirs.
//
// A model's materials are shared by all its icons, but each icon's ScnMdl has a table of pointers
// to its own copies of the materials' parts (nw4r's DrawResMdlReplacement at +0x144; what is NULL
// comes from the model). Brawl's icons have their own textures and colours there and take the
// GenMode (+0x15C, 8 bytes a material) and the TEV stages (+0x174, 0x200 bytes a material: a
// ResTevData) from the model. A grey icon gets ours in those two: the same materials with stages
// that add up the texture's and the channel's red, green and blue, at half the brightness. So the
// icon keeps its shape, animations and place in the drawing order, whatever the build's art. One
// set does for every grey icon. nw4r writes the model's own over a copy only where a flag
// (+0x140) says it changed, which nothing sets for these two.
#include "filter_view.h"

#include <OS/OSCache.h>
#include <string.h>

#include "build.h"

extern "C" {
    FilterView::Debug g_filterView;
}

namespace FilterView {
    typedef int (*IconOfFn)(u8* task, int css);
    static const IconOfFn ICON_OF = (IconOfFn)0x80690318;
    static const int MAX_ICONS = 256;

    static const u32 SCN_MDL = 0xE8, SCN_GEN_MODES = 0x15C, SCN_TEVS = 0x174;
    static const int MAX_MATS = 8;
    static const u32 TEV_SIZE = 0x200;

    static u8 s_tevs[MAX_MATS * TEV_SIZE] __attribute__((aligned(32)));
    static u8 s_genModes[MAX_MATS * 8] __attribute__((aligned(32)));
    static const u8* s_mdl = NULL;      // the model they are made from
    static u8* s_task = NULL;
    static u32 s_icons = 0;             // where the task's array of icons starts, 0 unknown
    static bool s_shown = false;
    static u32 s_version = 0;

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x94000000); }

    // ---- The stages -------------------------------------------------------------------------
    // Colour inputs (a, b, c, d of d + a * (1 - c) + b * c), and the registers a stage writes.
    enum { IN_PREV = 0, IN_C2 = 6, IN_TEX = 8, IN_TEXA = 9, IN_RAS = 10, IN_HALF = 13, IN_KONST = 14, IN_ZERO = 15 };
    enum { OUT_PREV = 0, OUT_C2 = 3 };
    enum { SCALE_1 = 0, SCALE_HALF = 3 };
    static const u32 K_HALF = 4, K_QUARTER = 6;   // konst selections 1/2, 1/4

    struct Stage {
        u32 order;    // texture map, coordinate, enable, channel: 10 bits (RAS1_TREF)
        u32 konst;    // konst colour and alpha selections: 10 bits
        u32 colour;   // the colour stage (24 bits)
        u32 alpha;    // the alpha stage, with the swap tables (24 bits)
    };

    static u32 colour(int a, int b, int c, int d, int scale, int out)
    {
        return ((u32)out << 22) | ((u32)scale << 20) | (1u << 19) | (a << 12) | (b << 8) | (c << 4) | d;
    }

    static const u32 ALPHA_KEEP = (1u << 19) | (7 << 13) | (7 << 10) | (7 << 7);   // the last stage's

    // The three stages that add up a quarter of `in`'s red, half its green and a quarter of its
    // blue. The swap tables 1-3 give one colour in all three: every g3d material sets them so.
    static int luma(Stage* s, const Stage& first, int in, int out, int scale)
    {
        for (int i = 0; i < 3; i++) {
            const bool last = i == 2;
            s[i].order = first.order;
            s[i].konst = (i == 1 ? K_HALF : K_QUARTER) | (first.konst & 0x3E0);
            s[i].colour = colour(IN_ZERO, in, IN_KONST, i == 0 ? IN_ZERO : IN_PREV,
                                 last ? scale : SCALE_1, last ? out : OUT_PREV);
            s[i].alpha = ALPHA_KEEP | ((u32)(i + 1) << 2) | (u32)(i + 1);
        }
        return 3;
    }

    static bool takes(u32 colourStage, int in)
    {
        for (int k = 0; k < 16; k += 4) {
            if ((int)((colourStage >> k) & 15) == in) return true;
        }
        return false;
    }

    // The grey version of a material's stages: its texture, its channel colour or the two
    // multiplied, which is what the icons' one-stage materials draw. One with more stages keeps
    // them and is only darkened. 0: neither can be done.
    static int greyStages(const Stage* from, int count, Stage* to)
    {
        if (count < 1 || count > 15) return 0;
        const bool tex = takes(from[0].colour, IN_TEX) && (from[0].order & 0x40);
        const bool ras = takes(from[0].colour, IN_RAS);
        if (count > 1 || (!tex && !ras)) {
            memcpy(to, from, sizeof(Stage) * count);
            Stage& s = to[count];
            s.order = 0x3BF;   // no texture, no channel
            s.konst = 0;
            s.colour = colour(IN_ZERO, IN_PREV, IN_HALF, IN_ZERO, SCALE_1, OUT_PREV);
            s.alpha = ALPHA_KEEP;
            return count + 1;
        }
        int n = 0;
        if (tex && ras) {
            n += luma(to, from[0], IN_TEX, OUT_C2, SCALE_1);
            n += luma(to + n, from[0], IN_RAS, OUT_PREV, SCALE_1);
            Stage& s = to[n++];
            s.order = 0x3BF;
            s.konst = 0;
            s.colour = colour(IN_ZERO, IN_PREV, IN_C2, IN_ZERO, SCALE_HALF, OUT_PREV);
            s.alpha = ALPHA_KEEP;
        } else {
            n += luma(to, from[0], tex ? IN_TEX : IN_RAS, OUT_PREV, SCALE_HALF);
        }
        // The alpha is made in the first stage, as before (every swap table keeps the alpha).
        to[0].alpha = (from[0].alpha & ~0xFu) | (to[0].alpha & 0xFu);
        return n;
    }

    // ---- ResTevData: +4 the offset back to the model, +0xC the stages' number, +0x20 a display
    // list of BP registers at fixed places: the swap tables to +0x70, IREF, and from +0x80 the
    // stages in pairs, 0x30 bytes each.
    static u8* putBp(u8* p, u32 reg, u32 value)
    {
        p[0] = 0x61;
        p[1] = (u8)reg;
        p[2] = (u8)(value >> 16);
        p[3] = (u8)(value >> 8);
        p[4] = (u8)value;
        return p + 5;
    }

    static int readStages(const u8* tev, Stage* s)
    {
        const int count = tev[0xC];
        if (count < 1 || count > 16) return 0;
        memset(s, 0, sizeof(Stage) * 16);
        for (int pair = 0; pair < (count + 1) / 2; pair++) {
            const u8* p = tev + 0x80 + 0x30 * pair;
            // (5 bytes a register; the places of a pair's missing second stage are 0)
            for (const u8* end = p + 0x30; p + 5 <= end; p += 5) {
                if (*p != 0x61) continue;
                const u32 reg = p[1], v = ((u32)p[2] << 16) | ((u32)p[3] << 8) | p[4];
                Stage* two = s + 2 * pair;
                if (reg == 0xF6u + pair) {
                    two[0].konst = (v >> 4) & 0x3FF;
                    two[1].konst = (v >> 14) & 0x3FF;
                } else if (reg == 0x28u + pair) {
                    two[0].order = v & 0x3FF;
                    two[1].order = (v >> 12) & 0x3FF;
                } else if (reg >= 0xC0u + 4 * pair && reg < 0xC4u + 4 * pair) {
                    Stage& one = two[(reg >> 1) & 1];
                    if (reg & 1) one.alpha = v;
                    else one.colour = v;
                }
            }
        }
        return count;
    }

    static void writeStages(u8* tev, const Stage* s, int count)
    {
        tev[0xC] = (u8)count;
        memset(tev + 0x80, 0, TEV_SIZE - 0x80);
        for (int pair = 0; pair < (count + 1) / 2; pair++) {
            const Stage* two = s + 2 * pair;
            const bool both = 2 * pair + 1 < count;
            u8* p = tev + 0x80 + 0x30 * pair;
            p = putBp(p, 0xFE, 0xFFFFF0);   // (the swap tables share these registers: kept)
            p = putBp(p, 0xF6 + pair, (two[0].konst << 4) | (both ? two[1].konst << 14 : 0));
            p = putBp(p, 0x28 + pair, two[0].order | ((both ? two[1].order : 0x3BFu) << 12));
            for (int i = 0; i < (both ? 2 : 1); i++) {
                p = putBp(p, 0xC0 + 4 * pair + 2 * i, two[i].colour);
                p = putBp(p, 0xC1 + 4 * pair + 2 * i, two[i].alpha);
            }
            for (int i = 0; i < (both ? 2 : 1); i++) p = putBp(p, 0x10 + 2 * pair + i, 0);
        }
    }

    // The materials of `mdl` (an MDL0) in grey. False when it is not a model this knows.
    static bool make(const u8* mdl)
    {
        s_mdl = NULL;
        g_filterView.mats = 0;
        if (*(const u32*)mdl != 0x4D444C30 /* MDL0 */) return false;
        const u32 version = *(const u32*)(mdl + 8);
        if (version < 8 || version > 11) return false;
        const u32 off = *(const u32*)(mdl + 0x10 + 4 * (version >= 10 ? 8 : 6));
        if (off == 0) return false;
        const u8* group = mdl + off;
        const u32 mats = *(const u32*)(group + 4);
        if (mats < 1 || mats > (u32)MAX_MATS) return false;
        for (u32 i = 0; i < mats; i++) {
            const u8* mat = group + *(const u32*)(group + 8 + 16 * (i + 1) + 12);
            const u32 id = *(const u32*)(mat + 0xC);
            if (id >= mats) return false;
            const u8* tev = mat + *(const s32*)(mat + 0x28);
            if (*(const u32*)tev != TEV_SIZE) return false;
            Stage from[16], to[16];
            const int count = readStages(tev, from);
            const int n = count ? greyStages(from, count, to) : 0;
            if (n == 0) return false;
            u8* own = s_tevs + TEV_SIZE * id;
            memcpy(own, tev, TEV_SIZE);
            *(s32*)(own + 4) = (s32)(mdl - own);
            writeStages(own, to, n);
            u8* gen = s_genModes + 8 * id;
            memcpy(gen, mat + 0x14, 8);
            gen[2] = (u8)n;
        }
        DCFlushRange(s_tevs, sizeof(s_tevs));
        s_mdl = mdl;
        g_filterView.mats = mats;
        return true;
    }

    // ---- The icons --------------------------------------------------------------------------
    // The array's place, from the game's function for an icon's rectangle: addi r0, r3, A (the
    // icon) at 0x806904B8 and lwz r3, B(r3) at 0x806904D0, of task + 4 * r0. 0 on a build that
    // changed them to something else, which then shows no grey.
    static u32 iconArray()
    {
        const u32 add = *(const u32*)0x806904B8, load = *(const u32*)0x806904D0;
        if ((add >> 16) != 0x3803 || (load >> 16) != 0x8063) return 0;
        return (load & 0xFFFF) + 4 * (add & 0xFFFF);
    }

    static u8* scnOf(u8* task, int icon)
    {
        u8* obj = *(u8**)(task + s_icons + 4 * icon);
        if (!isPtr((u32)obj)) return NULL;
        u8* scn = *(u8**)(obj + 0x10);
        const u32 mdl = *(u32*)(obj + 8);
        return isPtr((u32)scn) && isPtr(mdl) && *(u32*)(scn + SCN_MDL) == mdl ? scn : NULL;
    }

    static void setGrey(u8* scn, bool grey)
    {
        u32& gen = *(u32*)(scn + SCN_GEN_MODES);
        u32& tevs = *(u32*)(scn + SCN_TEVS);
        const bool ours = tevs == (u32)s_tevs;
        if (grey && !ours && gen == 0 && tevs == 0) {
            gen = (u32)s_genModes;
            tevs = (u32)s_tevs;
        } else if (!grey && ours) {
            gen = 0;
            tevs = 0;
        }
        if (tevs == (u32)s_tevs) g_filterView.grey++;
    }

    static void show(u8* task, const u8* pool)
    {
        // Each icon: 0 none, 1 out of the filter, 2 in it (or '?'). Several ids can be one icon's
        // (Zelda and Sheik on Brawl's grid).
        u8 icons[MAX_ICONS];
        memset(icons, 0, sizeof(icons));
        g_filterView.icons = 0;
        g_filterView.grey = 0;
        bool any = false;
        for (int i = 0; pool && i < Build::CSS_IDS / 8; i++) any = any || pool[i] != 0;
        for (int css = 0; css < Build::CSS_IDS; css++) {
            if (css == Build::CSS_NONE) continue;
            const int icon = ICON_OF(task, css);
            if (icon < 0 || icon >= MAX_ICONS) continue;
            if (!icons[icon]) {
                icons[icon] = 1;
                g_filterView.icons++;
            }
            if (!any || css == Build::CSS_RANDOM || (pool[css >> 3] & (1u << (css & 7)))) icons[icon] = 2;
        }
        for (int i = 0; i < MAX_ICONS; i++) {
            u8* scn = icons[i] ? scnOf(task, i) : NULL;
            if (!scn) continue;
            const u8* mdl = *(const u8**)(scn + SCN_MDL);
            const bool grey = icons[i] == 1 && (mdl == s_mdl || (!s_mdl && make(mdl)));
            setGrey(scn, grey);
        }
    }

    void tick(u8* task, const u8* pool, u32 version)
    {
        if (task != s_task) {
            reset();
            s_task = task;
            s_icons = iconArray();
        }
        if (s_icons == 0) return;
        if (!pool && !s_shown) return;
        if (pool && s_shown && version == s_version) return;
        show(task, pool);
        s_shown = pool != NULL;
        s_version = version;
    }

    void reset()
    {
        s_task = NULL;
        s_mdl = NULL;
        s_shown = false;
        memset(&g_filterView, 0, sizeof(g_filterView));
    }
}
