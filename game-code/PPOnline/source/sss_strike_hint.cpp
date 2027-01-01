// P+'s "(X) STRIKE" on a stage select without P+'s legend (sss_strike_hint.h; board card,
// 2026-12-08: vBrawl V4's stage select strikes with X as P+'s does, and nothing on it says so).
//
// Which stage selects: P+ v3.2's design (Build::stageDesign, its strike table) whose background
// model, MenSelmapBack, has none of P+'s legend art (its brres has no CornerInfo texture: P+'s and
// Cobalt's have it, vBrawl's has not). REX's older design gets none. It shows while X strikes
// (StageLegal::xStrikes: P+'s own striking, as in Versus, or a set's strike step; not on a room
// loser's list, where the stages off it are struck and X does nothing), centred over the page's
// icons and just above their top row.
//
// A build whose entry in mm's games table has its place (layout sssHint, layout.h g_sssHint) gets
// it there on any design, in the build's text colour (REX Raturdays, 2026-12-09: its stage select is
// REX's older design, with no legend; the hint goes under its title in the top right, where P+'s
// legend is, white).
//
// The art: three pieces of P+'s legend (the X button, the strike icon, the word), cut out of P+
// v3.2's CornerButtons and CornerInfo by tools/gamecode/strike_hint_art.py (strike_hint_art.h), laid
// out on one line as P+'s corner does. They are drawn as page_hints.cpp draws the rules menu's L / R:
// a draw callback (nw4r IScnObjCallback, timing C) on MenSelmapBack, whose world matrix is
// identity, so its view matrix (ScnObj +0x6C) is the camera's and the quads are in the stage
// select's own units (its icons' places: x about -7..31, the top row's centre y 14.5 on vBrawl).
#include "variant.h"
#if PPON_STRIKE_HINT
#include <OS/OSCache.h>
#include <string.h>

#include "build.h"
#include "layout.h"
#include "online.h"
#include "sss_strike_hint.h"
#include "stage_legal.h"
#include "strike_hint_art.h"

extern "C" {
    // Tests and tuning.
    struct SssStrikeHintDebug {
        u32 drawn;         // frames it was drawn
        u8 state;          // this stage select: 0 not looked at yet, 1 the hint, 2 its own legend, 3 none
        u8 on;             // striking is on (gfSceneManager +0x284)
        u8 icons;          // the icons it was placed over
        u8 pad;
        float x, y, size;  // where it went: its centre and the button's height (stage select units)
        float tune[3];     // x, y, size used instead when not 0 (tests)
        u32 colour;        // the icon's and the word's colour (RGBA)
    };
    SssStrikeHintDebug g_sssStrikeHint __attribute__((used)) = {0, 0, 0, 0, 0, 0, 0, 0, {0, 0, 0}, 0x3C3C3CFF};
}

namespace SssStrikeHint {

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < MEM2_END); }

    typedef void (*VoidFn)();
    typedef void (*LoadMtxFn)(const float* mtx, u32 id);
    typedef void (*U32Fn)(u32);
    typedef void (*InitTexFn)(void* obj, const void* image, u16 w, u16 h, u32 fmt, u32 s, u32 t, u8 mip);
    typedef void (*InitLodFn)(void* obj, u32 minF, u32 magF, float minLod, float maxLod, float bias, u8 clamp,
                              u8 edge, u32 aniso);
    typedef void (*LoadTexFn)(void* obj, u32 map);
    typedef void (*InitTexCIFn)(void* obj, const void* image, u16 w, u16 h, u32 fmt, u32 s, u32 t, u8 mip, u32 tlut);
    typedef void (*InitTlutFn)(void* obj, const void* lut, u32 fmt, u16 entries);
    typedef void (*BeginFn)(u32 prim, u32 fmt, u16 n);
    static const VoidFn SETUP_2D_TEX = (VoidFn)0x8001A7AC;   // gfDrawSetVtxPosColorTexPrimEnvironment
    static const LoadMtxFn LOAD_POS_MTX = (LoadMtxFn)0x801F51DC;   // GXLoadPosMtxImm
    static const U32Fn SET_CURRENT_MTX = (U32Fn)0x801F52E4;        // GXSetCurrentMtx
    static const U32Fn SET_CULL = (U32Fn)0x801F136C;               // GXSetCullMode
    static const InitTexFn INIT_TEX = (InitTexFn)0x801F28F0;       // GXInitTexObj
    static const InitTexCIFn INIT_TEX_CI = (InitTexCIFn)0x801F2AFC;   // GXInitTexObjCI
    static const InitTlutFn INIT_TLUT = (InitTlutFn)0x801F3004;    // GXInitTlutObj
    static const LoadTexFn LOAD_TLUT = (LoadTexFn)0x801F302C;      // GXLoadTlut
    static const InitLodFn INIT_LOD = (InitLodFn)0x801F2B44;       // GXInitTexObjLOD
    static const LoadTexFn LOAD_TEX = (LoadTexFn)0x801F2FB0;       // GXLoadTexObj
    static const BeginFn GX_BEGIN = (BeginFn)0x801F1088;           // GXBegin
    static const U32Fn G3D_INVALIDATE = (U32Fn)0x801A12AC;         // nw4r::g3d::G3DState::Invalidate
    static const u32 MU_OBJECT_VTABLE = 0x80455D70;                // MuObject's (its +0x5C)

    static volatile u32* const WGPIPE = (volatile u32*)0xCC008000;
    static inline void putF(float f) { *(volatile float*)WGPIPE = f; }
    static inline void putU(u32 v) { *WGPIPE = v; }

    // The stage select task's MuObjects (sel_stage keeps them from +0x54 to +0x214).
    static const u32 OBJECTS_FROM = 0x40, OBJECTS_TO = 0x220;
    // P+'s icon model's half size (its vertices: x +-3.2, y +-2.8), times the icon's scale.
    static const float ICON_HALF_W = 3.2f, ICON_HALF_H = 2.8f;
    // Icons off the page (P+ puts a page's unused ones at x 60) are left out.
    static const float ON_SCREEN_X = 45.0f;

    struct Piece {
        const unsigned char* data;
        u16 w, h, tw, th;
        u32 fmt, bytes;
    };
    static const Piece PIECES[3] = {
        {StrikeHintArt::BUTTON, StrikeHintArt::BUTTON_W, StrikeHintArt::BUTTON_H, StrikeHintArt::BUTTON_TW,
         StrikeHintArt::BUTTON_TH, StrikeHintArt::BUTTON_FMT, sizeof(StrikeHintArt::BUTTON)},
        {StrikeHintArt::MARK, StrikeHintArt::MARK_W, StrikeHintArt::MARK_H, StrikeHintArt::MARK_TW,
         StrikeHintArt::MARK_TH, StrikeHintArt::MARK_FMT, sizeof(StrikeHintArt::MARK)},
        {StrikeHintArt::WORD, StrikeHintArt::WORD_W, StrikeHintArt::WORD_H, StrikeHintArt::WORD_TW,
         StrikeHintArt::WORD_TH, StrikeHintArt::WORD_FMT, sizeof(StrikeHintArt::WORD)},
    };
    // The line, in the pieces' texels (P+'s corner: the button, the icon and the word side by side,
    // the icon and the word centred on the button's height).
    static const float GAP_BUTTON = 7.0f, GAP_MARK = 5.0f;

    struct Callback {
        void* const* vtable;
    };

    static struct {
        u8* task;
        u8* scn;          // MenSelmapBack's model, the callback on it
        u8 oldFlags[4];
        bool flushed;
    } s;

    static const char* modelName(u32 obj)
    {
        u32 mdl0 = *(const u32*)(obj + 8);
        if (!isPtr(mdl0) || *(const u32*)mdl0 != 0x4D444C30 /* MDL0 */) return NULL;
        u32 sections = *(const u32*)(mdl0 + 8) >= 10 ? 14 : 11;   // (the name follows the section offsets)
        s32 off = *(const s32*)(mdl0 + 0x10 + 4 * sections);   // (signed: Raturdays' names are before it)
        if (off == 0 || off > 0x800000 || off < -0x800000 || !isPtr(mdl0 + off)) return NULL;
        return (const char*)(mdl0 + off);
    }

    // The task's MuObject at `off`, or null.
    static u8* object(u8* task, u32 off)
    {
        u32 o = *(u32*)(task + off);
        if (!isPtr(o) || *(u32*)(o + 0x5C) != MU_OBJECT_VTABLE || !isPtr(*(u32*)(o + 0x10))) return NULL;
        return (u8*)o;
    }

    static u8* find(u8* task, const char* name)
    {
        for (u32 off = OBJECTS_FROM; off < OBJECTS_TO; off += 4) {
            u8* o = object(task, off);
            const char* n = o ? modelName((u32)o) : NULL;
            if (n && strcmp(n, name) == 0) return o;
        }
        return NULL;
    }

    // An index group's entry named `name` (brres groups: entries 16 bytes from +0x18, offsets from the group).
    static const u8* groupEntry(const u8* group, const char* name)
    {
        u32 n = *(const u32*)(group + 4);
        if (n > 4096) return NULL;
        for (u32 i = 1; i <= n; i++) {
            const u8* e = group + 8 + 16 * i;
            const char* en = (const char*)(group + *(const s32*)(e + 8));
            if (isPtr((u32)en) && strcmp(en, name) == 0) return group + *(const s32*)(e + 12);
        }
        return NULL;
    }

    static bool hasTexture(u32 res, const char* name)
    {
        if (!isPtr(res) || *(const u32*)res != 0x62726573 /* bres */) return false;
        const u8* root = (const u8*)res + *(const u16*)(res + 0xC);
        const u8* textures = groupEntry(root + 8, "Textures(NW4R)");
        return textures && groupEntry(textures, name) != NULL;
    }

    static bool ownPlace() { return g_sssHint[2] > 0.0f; }

    // 1 the hint, 2 a legend of its own, 3 none; 0 not yet (no background yet).
    static u8 decide(u8* task)
    {
        if (!ownPlace() && (Build::stageDesign() != Build::STAGES_PPLUS)) return 3;
        u8* back = find(task, "MenSelmapBack");
        if (!back) return 0;
        if (ownPlace()) return 1;
        return hasTexture(*(u32*)(back + 4), "CornerInfo") ? 2 : 1;
    }

    // The icons' box: left, right, top (false: no icon on the page).
    static bool iconsBox(u8* task, float* left, float* right, float* top)
    {
        int n = 0;
        for (u32 off = OBJECTS_FROM; off < OBJECTS_TO; off += 4) {
            u8* o = object(task, off);
            const char* name = o ? modelName((u32)o) : NULL;
            if (!name || strcmp(name, "MenSelmapIcon") != 0) continue;
            const float* w = (const float*)(*(u8**)(o + 0x10) + 0x3C);   // ScnObj's world matrix
            float x = w[3], y = w[7];
            if ((x == 0.0f && y == 0.0f) || x > ON_SCREEN_X || x < -ON_SCREEN_X) continue;   // (not placed)
            float l = x - ICON_HALF_W * w[0], r = x + ICON_HALF_W * w[0], t = y + ICON_HALF_H * w[5];
            if (n == 0 || l < *left) *left = l;
            if (n == 0 || r > *right) *right = r;
            if (n == 0 || t > *top) *top = t;
            n++;
        }
        g_sssStrikeHint.icons = (u8)n;
        return n > 0;
    }

    // A piece at (x0..x1, y0..y1), in `colour` (the button keeps its own: white).
    static void quad(int k, float x0, float y0, float x1, float y1, u32 colour)
    {
        const Piece& P = PIECES[k];
        u32 obj[8];
        if (P.fmt == 8 /* GX_TF_C4: the button */) {
            u32 tlut[3];
            INIT_TLUT(tlut, StrikeHintArt::BUTTON_PALETTE, 0 /* GX_TL_IA8 */, 16);
            LOAD_TLUT(tlut, 0 /* GX_TLUT0 */);
            INIT_TEX_CI(obj, P.data, P.tw, P.th, P.fmt, 0, 0, 0, 0);
        } else {
            INIT_TEX(obj, P.data, P.tw, P.th, P.fmt, 0, 0, 0);
        }
        INIT_LOD(obj, 1, 1, 0.0f, 0.0f, 0.0f, 0, 0, 0);
        LOAD_TEX(obj, 0);
        float u1 = (float)P.w / P.tw, v1 = (float)P.h / P.th;
        float px[4] = {x0, x1, x1, x0}, py[4] = {y1, y1, y0, y0};   // top left, top right, bottom right, bottom left
        float uu[4] = {0, u1, u1, 0}, vv[4] = {0, 0, v1, v1};
        GX_BEGIN(0x80 /* GX_QUADS */, 1 /* GX_VTXFMT1 */, 4);
        for (int i = 0; i < 4; i++) {
            putF(px[i]);
            putF(py[i]);
            putF(0.0f);
            putU(colour);
            putF(uu[i]);
            putF(vv[i]);
        }
    }

    static void draw(u8* scn)
    {
        if (!s.task || !g_sssStrikeHint.on) return;
        float left = 0, right = 0, top = 0;
        if (!iconsBox(s.task, &left, &right, &top) && !ownPlace()) return;
        if (!s.flushed) {   // (GX reads the pictures from memory)
            for (int k = 0; k < 3; k++) DCFlushRange((void*)PIECES[k].data, PIECES[k].bytes);
            DCFlushRange((void*)StrikeHintArt::BUTTON_PALETTE, sizeof(StrikeHintArt::BUTTON_PALETTE));
            s.flushed = true;
        }
        // The button's height, and the line over the icons, centred on them.
        const float* tune = g_sssStrikeHint.tune;
        float size = tune[2] != 0.0f ? tune[2] : ownPlace() ? g_sssHint[2] : 2.5f;
        float unit = size / StrikeHintArt::BUTTON_H;   // per texel
        float width = unit * (StrikeHintArt::BUTTON_W + GAP_BUTTON + StrikeHintArt::MARK_W + GAP_MARK +
                              StrikeHintArt::WORD_W);
        float cx = tune[0] != 0.0f ? tune[0] : ownPlace() ? g_sssHint[0] : (left + right) * 0.5f;
        float cy = tune[1] != 0.0f ? tune[1] : ownPlace() ? g_sssHint[1] : top + 0.5f + size * 0.5f;
        g_sssStrikeHint.x = cx;
        g_sssStrikeHint.y = cy;
        g_sssStrikeHint.size = size;

        SETUP_2D_TEX();
        SET_CULL(0);
        LOAD_POS_MTX((const float*)(scn + 0x6C), 0);
        SET_CURRENT_MTX(0);
        // The icon's and the word's colour: P+'s dark grey on vBrawl's white art; at a build's own place
        // the build's text colour (layout.h g_cssText: white on Raturdays' dark stage select).
        u32 colour = g_sssStrikeHint.colour;
        if (ownPlace()) {
            colour = 0xFF;
            for (int i = 0; i < 3; i++) {
                float v = g_cssText[i];
                colour |= (u32)(v <= 0.0f ? 0 : v >= 255.0f ? 0xFF : (u8)v) << (24 - 8 * i);
            }
        }
        float x = cx - width * 0.5f;
        float h = unit * StrikeHintArt::BUTTON_H;
        quad(0, x, cy - h * 0.5f, x + unit * StrikeHintArt::BUTTON_W, cy + h * 0.5f, 0xFFFFFFFFu);
        x += unit * (StrikeHintArt::BUTTON_W + GAP_BUTTON);
        h = unit * StrikeHintArt::MARK_H;
        quad(1, x, cy - h * 0.5f, x + unit * StrikeHintArt::MARK_W, cy + h * 0.5f, colour);
        x += unit * (StrikeHintArt::MARK_W + GAP_MARK);
        h = unit * StrikeHintArt::WORD_H;
        quad(2, x, cy - h * 0.5f, x + unit * StrikeHintArt::WORD_W, cy + h * 0.5f, colour);
        G3D_INVALIDATE(0x7FF);
        g_sssStrikeHint.drawn++;
    }

    // The callback (nw4r g3d IScnObjCallback): it draws at timing C (after the model's own).
    static void cbNop(Callback*, u32, u8*, u32, void*) {}
    static void cbDtor(Callback*, int) {}
    static void cbDraw(Callback*, u32 timing, u8* scn, u32, void*)
    {
        if (timing == 4) draw(scn);
    }
    static void* const VTABLE[8] = {NULL, NULL, (void*)cbDtor, (void*)cbNop, (void*)cbNop, (void*)cbNop,
                                    (void*)cbDraw, (void*)cbDraw};
    static Callback s_callback = {VTABLE};

    static void attach(u8* task)
    {
        if (s.scn) return;
        u8* back = find(task, "MenSelmapBack");
        u8* scn = back ? *(u8**)(back + 0x10) : NULL;
        if (!scn || *(u32*)(scn + 0xD4) != 0) return;   // (someone's callback is on it)
        memcpy(s.oldFlags, scn + 0xD8, 4);
        *(Callback**)(scn + 0xD4) = &s_callback;
        scn[0xD8] = 0x04;               // timing C
        scn[0xD9] = 0;                  // not deleted with the model
        *(u16*)(scn + 0xDA) = 0x003F;   // every operation (the draws come to cbDraw, the rest do nothing)
        s.scn = scn;
    }

    static void detach()
    {
        if (s.scn && *(Callback**)(s.scn + 0xD4) == &s_callback) {
            *(u32*)(s.scn + 0xD4) = 0;
            memcpy(s.scn + 0xD8, s.oldFlags, 4);
        }
        s.scn = NULL;
    }

    static u8* stageSelectTask()
    {
        u32 mgr = *(u32*)0x805A0060;
        u32 scene = isPtr(mgr) ? *(u32*)(mgr + 4) : 0;
        u32 task = isPtr(scene) ? *(u32*)(scene + 0x3AC) : 0;
        return isPtr(task) ? (u8*)task : NULL;
    }

    void tick()
    {
        u8* task = Online::inScene("scSelStage") ? stageSelectTask() : NULL;
        if (task != s.task) {
            // (a stage select left without its destructor running: its models are gone)
            s.scn = NULL;
            s.task = task;
            g_sssStrikeHint.state = 0;
        }
        if (!task) return;
        if (g_sssStrikeHint.state == 0) g_sssStrikeHint.state = decide(task);
        if (g_sssStrikeHint.state != 1) return;
        g_sssStrikeHint.on = StageLegal::xStrikes();
        attach(task);
    }

    void taskGone(u8* task)
    {
        if (task && task == s.task) {
            detach();
            s.task = NULL;
            g_sssStrikeHint.state = 0;
        }
    }
}
#endif
