// PLAY ONLINE brought back on a main menu that took it off (restore_online.h; variant.h
// PPON_RESTORE_ONLINE: in the plugins built for such a build, empty in the others).
#include "variant.h"
#if PPON_RESTORE_ONLINE
#include <string.h>
#include <types.h>
#include "restore_online.h"

// The top page's ONLINE button on a build that took it off. muProcTop's six buttons are the
// first six MuObjects of its menu (page+0x64C): VERSUS, SOLO, ONLINE, VAULT, OPTIONS, DATA
// (MenMainIcon0001..0006_TopN), and the cursor goes between them by sora_menu_main's link
// table (.data+0x1DB0: per button up, down, left, right, each {u16 button, u8 wrap, pad}). Each
// button is placed by bone rotN in its six animations (<model>__0..__5: __0 / __2 enter, __1 /
// __3 leave, __4 chosen, __5 at rest). REX 0½ took ONLINE off its main menu: its animations put
// it at y -1000 and VAULT's and DATA's links skip it (VAULT's left is DATA, DATA's right VAULT),
// so once the cursor left it (the boot's ONLINE page, B) the way back was a new boot.
// A top page whose ONLINE rests off the screen gets it back at the start of the bottom row:
// every key of rotN's translation in its six animations moved by the same amount (its slides
// keep their shape) to VAULT's row, left of VAULT by 0.85 of the row's spacing (VAULT to
// OPTIONS: ONLINE's circle is the widest button), and the row (ONLINE to DATA) moved right as
// one to be centred again; then each button its own links name links back to it the other
// way (REX: VERSUS down and up, VAULT left, DATA right, as on P+). P+'s ONLINE rests on the
// screen and every link reaches it: nothing changes there.
// Combo Mode 1.2.1 (board card, 2026-12-13) took it off another way, on a top page of its own
// shape: VERSUS and SOLO at the left, OPTIONS in the middle, VAULT at the top right and DATA
// below it, further in (VAULT and DATA in no row). Its ONLINE rests at scale 0.1 at (-50, -50),
// a speck under the frame's corner, in every animation (its translation keys quantised, its
// chosen animation shrinking it again), and no link reaches it (VAULT and DATA link each other).
// A shrunk ONLINE on such a page takes DATA's six animations of rotN, moved right of DATA (the
// free bottom right corner) and scaled to about VAULT's size, so it enters, leaves and is chosen
// as DATA is; then DATA's right and VAULT's down link to it, and its own links go left to DATA,
// right to what DATA's right was (Combo: SOLO), up and down to VAULT.
namespace RestoreOnline {
    static bool menuPtr(u32 p) { return p >= 0x80000000 && p < 0x94000000; }

    const int ONLINE = 2, VAULT = 3, OPTIONS = 4, DATA = 5;
    const float OFF_SCREEN = 100.0f;   // rotN's units: the top page's buttons are within +-50
    const float SHRUNK = 0.5f;         // rotN's scale at rest below this: not a button to see

    // A brres ResDic's entry named `name` (exactly, or as a prefix with `prefix`): its data.
    static u8* dicFind(u8* dic, const char* name, bool prefix, int* from)
    {
        u32 n = *(u32*)(dic + 4);
        int len = (int)strlen(name);
        for (u32 k = from ? (u32)*from : 1; k <= n && k < 512; k++) {
            u8* e = dic + 8 + 16 * k;
            const char* nm = (const char*)(dic + *(s32*)(e + 8));
            if (prefix ? strncmp(nm, name, len) == 0 : strcmp(nm, name) == 0) {
                if (from) *from = (int)k + 1;
                return dic + *(s32*)(e + 0xC);
            }
        }
        return NULL;
    }

    // The animations' group of the brres a top-page button's MuObject was made from (+4).
    static u8* chrGroup(u8* obj)
    {
        u8* file = menuPtr((u32)obj) ? *(u8**)(obj + 4) : NULL;
        if (!menuPtr((u32)file) || *(u32*)file != 0x62726573 /* bres */) return NULL;
        u8* root = file + *(u16*)(file + 0xC);
        if (*(u32*)root != 0x726F6F74 /* root */) return NULL;
        return dicFind(root + 8, "AnmChr(NW4R)", false, NULL);
    }

    static const char* modelName(u8* obj)
    {
        u8* mdl = *(u8**)(obj + 8);
        if (!menuPtr((u32)mdl) || *(u32*)mdl != 0x4D444C30 /* MDL0 */) return NULL;
        u32 sections = *(u32*)(mdl + 8) >= 10 ? 14 : 11;
        return (const char*)(mdl + *(s32*)(mdl + 0x10 + 4 * sections));
    }

    static u8* rotEntry(u8* chr)
    {
        return dicFind(chr + *(s32*)(chr + 0x10), "rotN", false, NULL);
    }

    // An entry's components in the order of its words: scale, rotation, translation (code bits
    // 22..24), one word for all three axes where the code says so (bits 4..6), else x, y, z;
    // each a float where its axis is fixed (bits 13..21), else the offset of its keys from the
    // entry, in the format of code bits 25..26, 27..29, 30..31.
    struct Comp { u8 kind, axis, fixed, fmt; };   // kind 0 scale, 1 rotation, 2 translation
    static int comps(u32 code, Comp* out)
    {
        int n = 0;
        for (int kind = 0; kind < 3; kind++) {
            if (!(code >> (22 + kind) & 1)) continue;
            int axes = (code >> (4 + kind) & 1) ? 1 : 3;
            int fmt = kind == 0 ? (code >> 25 & 3) : kind == 1 ? (code >> 27 & 7) : (code >> 30 & 3);
            for (int a = 0; a < axes; a++) {
                Comp c = {(u8)kind, (u8)(axes == 1 ? 3 : a), (u8)(code >> (13 + 3 * kind + a) & 1), (u8)fmt};
                out[n++] = c;
            }
        }
        return n;
    }

    // Keys of format 1 (u32 frame / value / tangent: 8 / 12 / 12 bits), 2 (u16 frame, u16 value,
    // s16 tangent) after a header {u16 count, pad, f32 frame scale, f32 step, f32 base}: value =
    // base + step * value; format 3 after {u16 count, pad, f32 frame scale}: {frame, value, tangent}
    // floats. Their bytes (0: a format not seen for a translation).
    static u32 keysSize(u8* k, int fmt)
    {
        u16 n = *(u16*)k;
        if (n == 0 || n > 256) return 0;
        return fmt == 1 ? 0x10 + 4 * n : fmt == 2 ? 0x10 + 6 * n : fmt == 3 ? 8 + 12 * n : 0;
    }

    static bool firstKey(u8* k, int fmt, float* v)
    {
        if (!keysSize(k, fmt)) return false;
        float step = *(float*)(k + 8), base = *(float*)(k + 0xC);
        if (fmt == 1) *v = base + step * (float)(*(u32*)(k + 0x10) >> 12 & 0xFFF);
        else if (fmt == 2) *v = base + step * (float)*(u16*)(k + 0x12);
        else *v = *(float*)(k + 8 + 4);
        return true;
    }

    static void shiftKeys(u8* k, int fmt, float d)
    {
        u32 n = *(u16*)k;
        if (fmt == 3) {
            for (u32 i = 0; i < n && i < 256; i++) *(float*)(k + 8 + 12 * i + 4) += d;
        } else if (fmt == 1 || fmt == 2) {
            *(float*)(k + 0xC) += d;   // the keys are base + step * value
        }
    }

    // One axis of rotN at rest (<model>__5, its first key if keyed): translation x / y, scale x.
    static bool restValue(u8* e, int kind, int axis, float* v, float none)
    {
        Comp c[9];
        int n = comps(*(u32*)(e + 4), c);
        for (int i = 0; i < n; i++) {
            if (c[i].kind != kind || (c[i].axis != axis && c[i].axis != 3)) continue;
            u8* w = e + 8 + 4 * i;
            if (c[i].fixed) { *v = *(float*)w; return true; }
            return firstKey(e + *(s32*)w, c[i].fmt, v);
        }
        *v = none;
        return kind == 0;   // no scale of its own: 1
    }

    static u8* anim(u8* obj, int which)
    {
        u8* grp = chrGroup(obj);
        const char* name = grp ? modelName(obj) : NULL;
        if (!name) return NULL;
        char want[48];
        int n = (int)strlen(name);
        if (n > 40) return NULL;
        memcpy(want, name, n);
        want[n] = '_';
        want[n + 1] = '_';
        want[n + 2] = (char)('0' + which);
        want[n + 3] = 0;
        return dicFind(grp, want, false, NULL);
    }

    // rotN's resting place and scale (<model>__5).
    static bool rest(u8* obj, float* x, float* y, float* scale = NULL)
    {
        u8* chr = anim(obj, 5);
        u8* e = chr ? rotEntry(chr) : NULL;
        if (!e) return false;
        u32 code = *(u32*)(e + 4);
        if (!(code >> 24 & 1) || (code >> 6 & 1)) return false;   // no translation / one value for all axes
        float s;
        if (!restValue(e, 2, 0, x, 0.0f) || !restValue(e, 2, 1, y, 0.0f) || !restValue(e, 0, 0, &s, 1.0f)) return false;
        if (scale) *scale = s;
        return true;
    }

    // Move every key of rotN's x / y translation in one CHR0 by (dx, dy).
    static void shift(u8* chr, float dx, float dy)
    {
        u8* e = rotEntry(chr);
        if (!e) return;
        u32 code = *(u32*)(e + 4);
        if (!(code >> 24 & 1) || (code >> 6 & 1)) return;
        Comp c[9];
        int n = comps(code, c);
        for (int i = 0; i < n; i++) {
            if (c[i].kind != 2 || c[i].axis > 1) continue;
            float d = c[i].axis == 0 ? dx : dy;
            u8* w = e + 8 + 4 * i;
            if (c[i].fixed) *(float*)w += d;
            else shiftKeys(e + *(s32*)w, c[i].fmt, d);
        }
    }

    static void scaleKeys(u8* k, int fmt, float f)
    {
        u32 n = *(u16*)k;
        if (fmt == 3) {
            for (u32 i = 0; i < n && i < 256; i++) {
                *(float*)(k + 8 + 12 * i + 4) *= f;
                *(float*)(k + 8 + 12 * i + 8) *= f;   // its tangent
            }
        } else if (fmt == 1 || fmt == 2) {
            *(float*)(k + 8) *= f;     // step
            *(float*)(k + 0xC) *= f;   // base
        }
    }

    // Copies of another button's keys, moved or scaled (copyMotion): the menu's archive points at
    // them for as long as it is loaded; a new load of it is fixed again from the start.
    static u8 s_keys[1024] __attribute__((aligned(4)));
    static u32 s_keysUsed = 0;

    // rotN of `dst` (one of ONLINE's CHR0s) takes rotN of `src` (the same animation of another
    // button), moved by (mx, my) and scaled by `f`: its code, its fixed values, its rotation keys
    // where they are, its x / y translation and its scale keys copied into s_keys and changed (a
    // fixed scale of `f` for all axes where it has none). In place of its own words: false where
    // it would take more of them than `dst` has, or more room than is left; nothing is written
    // without `write`.
    static bool copyMotion(u8* dst, u8* src, float mx, float my, float f, bool write)
    {
        u8* de = dst ? rotEntry(dst) : NULL;
        u8* se = src ? rotEntry(src) : NULL;
        if (!de || !se) return false;
        u32 dcode = *(u32*)(de + 4), scode = *(u32*)(se + 4);
        if (!(scode >> 24 & 1) || (scode >> 6 & 1)) return false;   // no translation / one for all axes
        Comp dc[9], sc[9];
        int dn = comps(dcode, dc), sn = comps(scode, sc);
        u32 words[10];
        int n = 0;
        u32 code = scode;
        if (!(scode >> 22 & 1)) {   // no scale: one fixed for all axes (scale isotropic, fixed x)
            code = (scode | 1u << 22 | 1u << 4 | 1u << 13) & ~(1u << 3 | 3u << 25);   // (not "scale one")
            words[n++] = *(u32*)&f;
        }
        if (n + sn > dn) return false;
        u32 used = s_keysUsed;
        for (int i = 0; i < sn; i++) {
            u8* w = se + 8 + 4 * i;
            bool moved = sc[i].kind == 2 && sc[i].axis <= 1, scaled = sc[i].kind == 0;
            float d = sc[i].axis == 0 ? mx : my;
            if (sc[i].fixed) {
                float v = *(float*)w;
                if (moved) v += d;
                if (scaled) v *= f;
                words[n++] = *(u32*)&v;
                continue;
            }
            u8* k = se + *(s32*)w;
            if (!moved && !scaled) {
                words[n++] = (u32)(k - de);
                continue;
            }
            u32 size = keysSize(k, sc[i].fmt);
            if (!size || used + size > sizeof(s_keys)) return false;
            u8* copy = s_keys + used;
            used = (used + size + 3) & ~3u;
            words[n++] = (u32)(copy - de);
            if (!write) continue;
            memcpy(copy, k, size);
            if (moved) shiftKeys(copy, sc[i].fmt, d);
            if (scaled) scaleKeys(copy, sc[i].fmt, f);
        }
        s_keysUsed = used;
        if (!write) return true;
        *(u32*)(de + 4) = code;
        for (int i = 0; i < n; i++) *(u32*)(de + 8 + 4 * i) = words[i];
        return true;
    }

    // Move a button: rotN's translation in all its animations (<model>__0 .. __5).
    static void shiftModel(u8* obj, float dx, float dy)
    {
        u8* grp = chrGroup(obj);
        const char* name = grp ? modelName(obj) : NULL;
        if (!name) return;
        int from = 1;
        for (int i = 0; i < 8; i++) {
            u8* chr = dicFind(grp, name, true, &from);
            if (!chr) break;
            shift(chr, dx, dy);
        }
    }

    static u32 linkTable()
    {
        u32 m = *(u32*)0x800030C8;
        for (int n = 0; menuPtr(m) && n < 64; n++) {
            if (*(u32*)m == 2 /* sora_menu_main */) {
                u32 sec = *(u32*)(m + 0x10);
                u32 data = menuPtr(sec) && *(u32*)(m + 0xC) > 5 ? (*(u32*)(sec + 8 * 5) & ~1u) : 0;
                return data ? data + 0x1DB0 : 0;
            }
            m = *(u32*)(m + 4);
        }
        return 0;
    }

    // Every frame of the top page (a few name lookups): the menu loads its archive and module
    // again after a match, often at the same addresses. Once done, both checks find it done.
    void fix(u8* page)
    {
        u8** objs = *(u8***)(page + 0x64C);
        if (!menuPtr((u32)objs)) return;
        for (int b = ONLINE; b <= DATA; b++) {   // Brawl's buttons, in its order
            static const char NAME[] = "MenMainIcon000?_TopN";
            const char* n = chrGroup(objs[b]) ? modelName(objs[b]) : NULL;
            if (!n || strncmp(n, NAME, 14) != 0 || n[14] != '1' + b || strcmp(n + 15, NAME + 15) != 0) return;
        }
        u8* online = objs[ONLINE];
        float ox, oy, os, vx, vy, px, py, dx, dy;
        if (!rest(online, &ox, &oy, &os) || !rest(objs[VAULT], &vx, &vy) || !rest(objs[OPTIONS], &px, &py) ||
            !rest(objs[DATA], &dx, &dy))
            return;
        // VAULT and DATA in no row: Combo Mode's top page (above). Else VAULT, OPTIONS and DATA
        // are the bottom row (P+, REX).
        bool staggered = vy - dy > 5.0f || dy - vy > 5.0f;
        bool off = oy > OFF_SCREEN || oy < -OFF_SCREEN || ox > OFF_SCREEN || ox < -OFF_SCREEN;
        if (staggered && (off || os < SHRUNK)) {
            // Right of DATA, a unit above its row (clear of the frame's bottom edge), at about
            // VAULT's size: its circle at 1.0 is wider than the room DATA leaves before the
            // screen's edge (Combo: x 31, DATA 15.8, VAULT 24.5).
            float mx = 1.75f * (vx - dx), my = 1.0f, f = 0.75f;
            for (int pass = 0; pass < 2; pass++) {   // checked first: all six or none
                s_keysUsed = 0;
                for (int k = 0; k < 6; k++) {
                    if (!copyMotion(anim(online, k), anim(objs[DATA], k), mx, my, f, pass == 1)) return;
                }
            }
            if (!rest(online, &ox, &oy, &os) || os < SHRUNK) return;
        } else if (!staggered && off && os >= SHRUNK) {
            float tx = vx - 0.85f * (px - vx), ty = vy;
            float centre = -(tx + dx) * 0.5f;   // the row's ends either side of the middle
            shiftModel(online, tx + centre - ox, ty - oy);
            for (int b = VAULT; b <= DATA; b++) shiftModel(objs[b], centre, 0.0f);
            if (!rest(online, &ox, &oy) || oy > OFF_SCREEN || oy < -OFF_SCREEN) return;
        } else if (off || os < SHRUNK) {
            return;   // (a shrunk ONLINE in P+'s row: not seen)
        }
        u32 links = linkTable();
        if (!links) return;
        u8* L = (u8*)links;   // button b, direction d (up, down, left, right): L + 16 b + 4 d
        for (int i = 0; i < 24; i++) {   // (a build whose table is elsewhere: left alone)
            if (*(u16*)(L + 4 * i) >= 6 || L[4 * i + 2] > 1 || L[4 * i + 3]) return;
        }
        for (int b = 0; b < 6; b++) {
            for (int d = 0; d < 4; d++) {
                if (b != ONLINE && *(u16*)(L + 16 * b + 4 * d) == ONLINE) return;   // reachable
            }
        }
        if (staggered) {   // in DATA's row, out from VAULT
            u8* on = L + 16 * ONLINE;
            u8* dataRight = L + 16 * DATA + 4 * 3;
            *(u16*)(on + 0) = VAULT;  on[2] = 0;   // up
            *(u16*)(on + 4) = VAULT;  on[6] = 0;   // down
            *(u16*)(on + 8) = DATA;   on[10] = 0;  // left
            *(u16*)(on + 12) = *(u16*)dataRight;   // right: what DATA's right was
            on[14] = dataRight[2];
            *(u16*)dataRight = ONLINE;
            dataRight[2] = 0;
            u8* vaultDown = L + 16 * VAULT + 4 * 1;
            *(u16*)vaultDown = ONLINE;
            vaultDown[2] = 0;
            return;
        }
        for (int d = 0; d < 4; d++) {   // each button it names links back the other way
            u8* mine = L + 16 * ONLINE + 4 * d;
            u16 other = *(u16*)mine;
            if (other >= 6 || other == ONLINE) continue;
            u8* back = L + 16 * other + 4 * (d ^ 1);   // up <-> down, left <-> right
            *(u16*)back = ONLINE;
            back[2] = mine[2];   // wrapping as its own link
        }
    }
}
#endif
