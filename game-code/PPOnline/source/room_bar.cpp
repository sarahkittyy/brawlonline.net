// The room character select's own bar and tags (room_bar.h).
//
// How it is drawn: a model of our own (ITEM's, made again as rules_button.cpp makes RULES, moved
// off the screen) in the character select's scene group at draw priority 73: over the character
// grid (22-72) and the build's bar art, under the coins (91-94) and the hand (99), with a
// draw callback (as page_hints.cpp's) that draws quads at timing C in the character select's own
// units: its camera looks down z from 142 away, so world units at z 0 are the hand's units (the
// hand at +0x90 / +0x94 of muSelCharHand). Each quad samples one I4 texture: a white disc (its
// quarters are the round corners, its middle the solid colour of the bars and boxes), an icon
// (Labels::iconImage), or a sheet of the game's font (Labels::glyph). The screen's edges come
// from the camera's projection, as page_hints.cpp's.
//   The scene draws its opaque pass first, every model's opaque materials by priority, then the
// translucent pass the same way. Our model has translucent materials alone, so we draw in the
// second. The hand's model (muSelCharHand +0x44, priority 99) is the hand in the opaque pass and
// its player tag ("P1") in the translucent one: the bar covered the hand and not its tag. While
// the bar is on, each hand's model draws its opaque materials in its translucent pass, before
// its own translucent ones, at translucent priority 74 (handsAfterBar): the whole hand is over the
// bar, and under what the translucent pass drew over its hand before (a carried coin, 91-94). The
// word of the button under the hand is drawn by a second model of ours at priority 100, over the
// hand and its tag, and the tags' soft panel by a third at priority 21, under the grid's portraits
// (drawn in the translucent pass too), so it fades out behind them; the tags' words are drawn
// with the bar, and end before the grid (Look::gridLeft). On a Wii the panel is drawn with the bar
// too, over the portraits: at 4:3 the words reach them. The quads neither test nor write depth.
#include <OS/OSCache.h>
#include <string.h>

#include "build.h"
#include "button_art.h"
#include "labels.h"
#include "layout.h"
#include "ppom.h"
#ifndef WII_NATIVE
#include "rank_badge_art.h"
#endif
#include "room_bar.h"
#include "word_buttons.h"

extern "C" {
    // For tests: whether the bar is on and drawn, the buttons' rects (left, right, top, bottom in
    // hand units: RULES, the mode, the room's PUBLIC..., SIT OUT; 0 when not shown), the hand's
    // button, the look (0 P+, 1 Combo Mode, 2 vBrawl, 3 REX's, 4 Brawl Minus), the screen's edges,
    // what the bar and the tags show.
    struct RoomBarDebug {
        u32 on;
        u32 drawn;
        u32 made;
        u32 look;
        float rect[4][4];
        s32 hovered;
        float edge[2];
        u32 tags;
        u32 statusLines;
        char code[8];
        char status[96];
        char tag[5][112];
    };
    RoomBarDebug g_roomBar __attribute__((used));
#ifndef WII_NATIVE
    // For tests: the Ranked rating's plate (rankPlate): the badge asked for (0 none), frames drawn,
    // models made, the badge's box and the plate's (left, bottom, right, top; hand units), the look
    // it is drawn in (room_bar.cpp LOOKS) and the number's width.
    struct RankBadgeDebug {
        u32 badge;
        u32 drawn;
        u32 made;
        float box[4];
        float plate[4];
        u32 look;
        float numberWidth;
    };
    RankBadgeDebug g_rankBadge __attribute__((used));
    // The plate's look (hand units; a table so that tests can try other values): [0] the badge's
    // size (about 40 of the screen's 480 lines), [1] the plate's height (about 4/5 of the status
    // bar's), [2] the number's capitals, [3] the number's gap after the badge, [4] the plate's room
    // after the number, [5] the pair's middle right of the free space's, [6] the plate's rim, [7] its
    // ends' slant over its height (P+'s and Combo Mode's status bars' "/"), [8] the number's second
    // stroke right of its first.
    float g_rankPlate[9] = {4.15f, 2.50f, 1.50f, 0.50f, 0.62f, 0.99f, 0.21f, 0.38f, 0.09f};
#endif
}

#ifdef WII_NATIVE
#include "wii/rooms_pictures.h"
#endif
namespace RoomBar {

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < MEM2_END); }

    typedef u8* (*CreateFn)(void* modelRes, const char* name, int priority, void* texRes, int heap);
    typedef void (*NameFn)(u8* obj, const char* name);
    typedef void (*RateFn)(void* anim, float rate);
    typedef void (*SetPosFn)(u8* obj, float* pos);
    typedef void (*SetVisFn)(u8* scn, bool visible);
    static const CreateFn MU_CREATE = (CreateFn)0x800B2394;
    static const NameFn CHANGE_ANIM = (NameFn)0x800B534C;
    static const RateFn SET_UPDATE_RATE = (RateFn)0x80028650;
    static const SetPosFn SET_POS = (SetPosFn)0x800B6838;
    static const SetVisFn SET_VIS = (SetVisFn)0x80043D20;   // nwSMSetVisibility

    typedef void (*VoidFn)();
    typedef void (*LoadMtxFn)(const float* mtx, u32 id);
    typedef void (*U32Fn)(u32);
    typedef void (*InitTexFn)(void* obj, const void* image, u16 w, u16 h, u32 fmt, u32 s, u32 t, u8 mip);
    typedef void (*InitLodFn)(void* obj, u32 minF, u32 magF, float minLod, float maxLod, float bias, u8 clamp,
                              u8 edge, u32 aniso);
    typedef void (*LoadTexFn)(void* obj, u32 map);
    typedef void (*BeginFn)(u32 prim, u32 fmt, u16 n);
    typedef void (*ZModeFn)(u8 enable, int func, u8 update);
    static const VoidFn SETUP_2D_TEX = (VoidFn)0x8001A7AC;   // gfDrawSetVtxPosColorTexPrimEnvironment
    static const LoadMtxFn LOAD_POS_MTX = (LoadMtxFn)0x801F51DC;
    static const U32Fn SET_CURRENT_MTX = (U32Fn)0x801F52E4;
    static const U32Fn SET_CULL = (U32Fn)0x801F136C;
    static const ZModeFn SET_Z_MODE = (ZModeFn)0x801F4774;   // GXSetZMode
    static const InitTexFn INIT_TEX = (InitTexFn)0x801F28F0;
    static const InitLodFn INIT_LOD = (InitLodFn)0x801F2B44;
    static const LoadTexFn LOAD_TEX = (LoadTexFn)0x801F2FB0;
    static const BeginFn GX_BEGIN = (BeginFn)0x801F1088;
    static const U32Fn G3D_INVALIDATE = (U32Fn)0x801A12AC;

    static volatile u32* const WGPIPE = (volatile u32*)0xCC008000;
    static inline void putF(float f) { *(volatile float*)WGPIPE = f; }
    static inline void putU(u32 v) { *WGPIPE = v; }

    static const u32 TASK_RULES_OPEN = 0x630;   // muSelCharTask: P+'s rules menu is open
    static const int PRIORITY = 73;
    static const int TIP_PRIORITY = 100;   // the hover word: after the hand (99)
    static const int TAGS_PRIORITY = 21;   // the tags: under the character grid (22-72)
    // The hand goes no further right than this (hand units, found live on P+): the rightmost
    // button's middle stays inside it at any width of the screen.
    static const float HAND_RIGHT = 32.0f;
    enum { B_RULES, B_MODE, B_ROOM, B_SIT, BUTTONS };
    static const int HAND_BUTTON[BUTTONS] = {0x30, 0x1A, 0x19, 0x31};

    // ---- The look ---------------------------------------------------------------------------------
    // Sizes are the mockup's pixels at 2484 x 1440 (round 3), in world units by the menu's scale
    // there: 30.08 px a unit across, 28.76 down.
    static const float PX = 1.0f / 30.08f, PY = 1.0f / 28.76f;
    struct Look {
        float left;       // the bar's left end (its bottom corner)
        float mid;        // its middle
        u32 accent;
        float tagGap;     // the tags' top under the bar's bottom
        float tagMargin;  // ... their side from the screen's edge
        float splitTop;   // REX's: the tags beside its READY banner, their top (0: a column under the bar)
        float gridLeft;   // where the character grid starts: the tags' words end before it (0: not known)
    };
    // P+ (and the mods that have its bar), Combo Mode, vBrawl, REX's (REX 0.5, Raturdays, R+), Brawl
    // Minus (P+'s places, the accent its READY TO FIGHT band's).
    static const Look LOOKS[5] = {
        // (P+'s grid: Mario's and Pikachu's diamonds start at x -28.0, Mario's glove at -27.5)
        {-20.0f, 19.15f, 0x3FC7B4FF, 2.50f, 36 * PX, 0.0f, -28.4f},
        {-20.0f, 19.15f, 0x62D1A4FF, 1.20f, 24 * PX, 0.0f, 0.0f},
        {-20.0f, 18.70f, 0xC0607EFF, 2.08f, 22 * PX, 0.0f, 0.0f},
        {-33.0f, 21.05f, 0x9A6BFFFF, 0.0f, 20 * PX, -1.03f, 0.0f},
        {-20.0f, 19.15f, 0xC060DCFF, 2.50f, 36 * PX, 0.0f, -28.4f},
    };
    static const u32 BAR_BG = 0x08080AFF, BTN_BG = 0x2A2B30FF, BTN_RIM = 0x5A5C64FF;
    static const u32 WHITE = 0xFFFFFFFF, STATUS = 0xF4F4F4FF, RED = 0xFF5050FF;
    // The tags' panel, words and the words' rim: white on a dark panel, or (vBrawl's light character
    // select, whose own lines are dark) dark on a light one.
    struct TagInk {
        u32 panel, words, rim;
    };
    static const TagInk DARK_TAGS = {0x000000B0, 0xF2F2F2FF, 0x00000070};
    static const TagInk LIGHT_TAGS = {0xFFFFFFA0, 0x1E1E24FF, 0xFFFFFF80};
    static const TagInk& tagInk(int look) { return look == 2 ? LIGHT_TAGS : DARK_TAGS; }
    static const u32 GREY = 0x8C8E96FF, BOOK = 0xFFD52EFF, BADGE = 0x2FBF63FF, INK = 0x111111FF;
    static const u32 RAINBOW[5] = {0xFF5A5AFF, 0x6A9BFFFF, 0xFFD84AFF, 0x5AD86AFF, 0xFF5A5AFF};

    // The look by what the build's layout already says of it (games.json `layout`, layout.h): REX's
    // character select has no online art (its buttons were words), vBrawl's alone has the MK clause
    // line, Combo Mode's alone the Final Smash guard, Brawl Minus alone has its input buffer in the
    // handicap; every other build's is P+'s.
    static int lookOf(u8* task)
    {
        if (WordButtons::artlessCss(task)) return 3;
        if (g_mkClauseLine) return 2;
        if (g_finalSmashGuard) return 1;
        if (Build::handicapIsBuffer()) return 4;
        return 0;
    }

    // ---- What it shows ------------------------------------------------------------------------------
    static struct {
        char code[8];
        char status[164];
        bool red;
        char play[192];
        bool isHost;
        char hostName[40];
        int visibility, teams;
        bool show[BUTTONS], enabled[BUTTONS], state[BUTTONS];
    } in;

    static void copy(char* dst, const char* src, u32 size)
    {
        strncpy(dst, src ? src : "", size - 1);
        dst[size - 1] = 0;
    }
    void code(const char* text) { copy(in.code, text, sizeof(in.code)); }
    void status(const char* text, bool red)
    {
        copy(in.status, text, sizeof(in.status));
        in.red = red;
    }
    void play(const char* line) { copy(in.play, line, sizeof(in.play)); }
    void host(bool isHost, const char* hostName)
    {
        in.isHost = isHost;
        copy(in.hostName, hostName, sizeof(in.hostName));
    }
    void header(bool show, int visibility, int teams, bool mayChange)
    {
        in.visibility = visibility >= 0 && visibility <= 3 ? visibility : 0;
        in.teams = teams >= 0 && teams <= 4 ? teams : 0;
        for (int b = B_MODE; b <= B_ROOM; b++) {
            in.show[b] = show;
            in.enabled[b] = mayChange;
        }
    }
    void button(int handButton, bool show, bool enabled, bool state)
    {
        int b = handButton == 0x30 ? B_RULES : handButton == 0x31 ? B_SIT : -1;
        if (b < 0) return;
        in.show[b] = show;
        in.enabled[b] = enabled;
        in.state[b] = state;
    }

    // ---- The textures -------------------------------------------------------------------------------
    // The round ones are their top left quarter: GX mirrors it across and down (loadTexture).
    static const int DISC = 32, SOFT = 32;
    static u8 s_disc[DISC * DISC / 2] __attribute__((aligned(32)));
    static u8 s_soft[SOFT * SOFT] __attribute__((aligned(32)));   // (I8: a smooth fade)
#ifdef WII_NATIVE
    // Drawn 13 to 19 lines tall at 480p, so half the PC's size does. Beside the room block in the Sound heap
    // (rooms_load.cpp). Null without it: no icons, and no room either.
    static const int ICON_W = 40, ICON_H = 32;
    static u8 (*s_icons)[ICON_W * ICON_H / 2];
    static_assert(Labels::ICON_COUNT * ICON_W * ICON_H / 2 <= wii::roomsCode::Pictures, "rooms_load.cpp gives less");
#else
    static const int ICON_W = 80, ICON_H = 64;
    static u8 s_icons[Labels::ICON_COUNT][ICON_W * ICON_H / 2] __attribute__((aligned(32)));
#endif
    static bool s_texMade = false;

    static void i4Set(u8* data, int w, int x, int y, int v)
    {
        int bpr = (w + 7) / 8;
        u8* b = &data[((y >> 3) * bpr + (x >> 3)) * 32 + (y & 7) * 4 + ((x & 7) >> 1)];
        *b = (x & 1) ? (u8)((*b & 0xF0) | v) : (u8)((*b & 0x0F) | (v << 4));
    }

    static void makeTextures()
    {
        if (s_texMade) return;
        // A disc filling the (mirrored) texture, its rim smoothed (4x4 samples a texel).
        const float r = DISC;
        for (int y = 0; y < DISC; y++) {
            for (int x = 0; x < DISC; x++) {
                int n = 0;
                for (int sy = 0; sy < 4; sy++) {
                    for (int sx = 0; sx < 4; sx++) {
                        float dx = x + (sx + 0.5f) * 0.25f - r, dy = y + (sy + 0.5f) * 0.25f - r;
                        if (dx * dx + dy * dy < r * r) n++;
                    }
                }
                i4Set(s_disc, DISC, x, y, n * 15 / 16);
            }
        }
        // A soft disc: full in its middle, fading to nothing at its rim (smoothstep of the distance).
        const float sr = SOFT;
        for (int y = 0; y < SOFT; y++) {
            for (int x = 0; x < SOFT; x++) {
                float dx = x + 0.5f - sr, dy = y + 0.5f - sr;
                float d2 = (dx * dx + dy * dy) / (sr * sr), v = 0.0f;
                if (d2 < 1.0f) {
                    float t = 1.0f, lo = 0.0f, hi = 1.0f;   // t = sqrt(d2), by bisection (no sqrt here)
                    for (int k = 0; k < 12; k++) {
                        t = (lo + hi) * 0.5f;
                        if (t * t > d2) hi = t;
                        else lo = t;
                    }
                    v = 1.0f - t * t * (3.0f - 2.0f * t);
                }
                s_soft[((y >> 2) * (SOFT / 8) + (x >> 3)) * 32 + (y & 3) * 8 + (x & 7)] = (u8)(v * 255.0f + 0.5f);
            }
        }
#ifdef WII_NATIVE
        s_icons = (u8 (*)[ICON_W * ICON_H / 2])wii::roomsCode::pictures;
        if (s_icons)
#endif
        for (int i = 0; i < Labels::ICON_COUNT; i++) Labels::iconImage(s_icons[i], i, ICON_W, ICON_H);
        DCFlushRange(s_soft, sizeof(s_soft));
        DCFlushRange(s_disc, sizeof(s_disc));
        if (s_icons) DCFlushRange(s_icons, Labels::ICON_COUNT * ICON_W * ICON_H / 2);
        s_texMade = true;
    }

    static const void* s_loaded = NULL;
    static float s_across = 1.0f;   // the loaded texture's times across (and down) the whole picture
    static void loadTexture(const void* image, int w, int h, u32 format = 0 /* GX_TF_I4 */, bool mirror = false)
    {
        if (image == s_loaded) return;
        s_across = mirror ? 2.0f : 1.0f;
        u32 obj[8];
        const u32 wrap = mirror ? 2 /* GX_MIRROR */ : 0 /* GX_CLAMP */;
        INIT_TEX(obj, image, (u16)w, (u16)h, format, wrap, wrap, 0);
        INIT_LOD(obj, 1, 1, 0.0f, 0.0f, 0.0f, 0, 0, 0);
        LOAD_TEX(obj, 0);
        s_loaded = image;
    }
    static void loadDisc() { loadTexture(s_disc, DISC, DISC, 0 /* GX_TF_I4 */, true); }

    // ---- Shapes ---------------------------------------------------------------------------------------
    // A quad: corners top left, top right, bottom right, bottom left (world units, y up), one
    // colour, the picture's (u0, v0) .. (u1, v1).
    static void quad4(const float* xs, const float* ys, u32 rgba, float u0, float v0, float u1, float v1)
    {
        float uu[4] = {u0, u1, u1, u0}, vv[4] = {v0, v0, v1, v1};
        GX_BEGIN(0x80 /* GX_QUADS */, 1 /* GX_VTXFMT1 */, 4);
        for (int k = 0; k < 4; k++) {
            putF(xs[k]);
            putF(ys[k]);
            putF(0.0f);
            putU(rgba);
            putF(uu[k] * s_across);
            putF(vv[k] * s_across);
        }
    }
    // Solid (the disc's middle): a box, with `slantL` its top left corner moved right and `slantR`
    // its bottom right corner moved left.
    static void box(float x0, float y0, float x1, float y1, u32 rgba, float slantL = 0.0f, float slantR = 0.0f)
    {
        loadDisc();
        float xs[4] = {x0 + slantL, x1, x1 - slantR, x0}, ys[4] = {y1, y1, y0, y0};
        quad4(xs, ys, rgba, 0.5f, 0.5f, 0.5f, 0.5f);
    }
    // A panel with soft edges: solid over (x0, y0) .. (x1, y1), fading to nothing over rx across
    // and ry down around it, its corners round (the soft disc's quarters, its edges the disc's
    // middle lines stretched).
    static void softPanel(float x0, float y0, float x1, float y1, float rx, float ry, u32 rgba)
    {
        loadTexture(s_soft, SOFT, SOFT, 1 /* GX_TF_I8 */, true);
        const float xs[4] = {x0 - rx, x0, x1, x1 + rx}, ys[4] = {y1 + ry, y1, y0, y0 - ry};
        const float us[4] = {0.0f, 0.5f, 0.5f, 1.0f};
        for (int r = 0; r < 3; r++) {
            for (int c = 0; c < 3; c++) {
                float qx[4] = {xs[c], xs[c + 1], xs[c + 1], xs[c]}, qy[4] = {ys[r], ys[r], ys[r + 1], ys[r + 1]};
                quad4(qx, qy, rgba, us[c], us[r], us[c + 1], us[r + 1]);
            }
        }
    }
    // A box with round corners (radius rx across, ry down).
    static void rounded(float x0, float y0, float x1, float y1, float rx, float ry, u32 rgba)
    {
        box(x0 + rx, y0, x1 - rx, y1, rgba);
        box(x0, y0 + ry, x0 + rx, y1 - ry, rgba);
        box(x1 - rx, y0 + ry, x1, y1 - ry, rgba);
        float cx[2] = {x0, x1 - rx}, cy[2] = {y1 - ry, y0};
        for (int i = 0; i < 2; i++) {
            for (int j = 0; j < 2; j++) {
                float xs[4] = {cx[i], cx[i] + rx, cx[i] + rx, cx[i]}, ys[4] = {cy[j] + ry, cy[j] + ry, cy[j], cy[j]};
                quad4(xs, ys, rgba, i * 0.5f, j * 0.5f, i * 0.5f + 0.5f, j * 0.5f + 0.5f);
            }
        }
    }
    static void disc(float cx, float cy, float rx, float ry, u32 rgba)
    {
        loadDisc();
        float xs[4] = {cx - rx, cx + rx, cx + rx, cx - rx}, ys[4] = {cy + ry, cy + ry, cy - ry, cy - ry};
        quad4(xs, ys, rgba, 0.0f, 0.0f, 1.0f, 1.0f);
    }
    // An icon `h` tall (its 16 texels), its middle at (cx, cy).
    static float iconWidth(int icon, float h) { return h * Labels::iconWidth(icon) / 16.0f * (PX / PY); }
    static void icon(int icon, float cx, float cy, float h, u32 rgba)
    {
        if (icon < 0 || icon >= Labels::ICON_COUNT) return;
        if (!s_icons) return;
        loadTexture(s_icons[icon], ICON_W, ICON_H);
        // (Labels::iconImage fits it to the image's height and centres it across)
        float used = Labels::iconWidth(icon) * ((float)ICON_H / 16.0f) / ICON_W;
        if (used > 1.0f) used = 1.0f;
        float hw = iconWidth(icon, h) * 0.5f, hh = h * 0.5f;
        float xs[4] = {cx - hw, cx + hw, cx + hw, cx - hw}, ys[4] = {cy + hh, cy + hh, cy - hh, cy - hh};
        quad4(xs, ys, rgba, 0.5f - used * 0.5f, 0.0f, 0.5f + used * 0.5f, 1.0f);
    }

    // ---- Text -------------------------------------------------------------------------------------------
    // Drawn glyph by glyph from the font's sheets. `cap` is the height of the capitals in world
    // units; the font's own (in texels) is found once from its H.
    static float s_capTexels[2] = {0.0f, 0.0f};
    static float capTexels(int font)
    {
        if (s_capTexels[font] > 0.0f) return s_capTexels[font];
        Labels::Glyph g;
        if (!Labels::glyph(font, 'H', &g)) return 0.0f;
        int top = g.baseline;
        for (int y = 0; y < g.baseline && top == g.baseline; y++) {
            for (int x = 0; x < g.width; x++) {
                int X = g.x + x, Y = g.y + y;
                u32 off = ((Y >> 3) * (g.sheetW >> 3) + (X >> 3)) * 32 + (Y & 7) * 4 + ((X & 7) >> 1);
                u8 v = g.sheet[off];
                if (((X & 1) ? (v & 15) : (v >> 4)) > 6) {
                    top = y;
                    break;
                }
            }
        }
        s_capTexels[font] = top < g.baseline ? (float)(g.baseline - top) : g.baseline * 0.75f;
        return s_capTexels[font];
    }

    static const u16 BADGE_CHAR = 1;   // in a text: the A button's badge (a green disc with an A)

    // The text's width (world units) at `cap`, `squeeze` across; drawn when `draw`, its left at x
    // and its capitals' middle at y, in `rgba` or a colour a letter from `letters` (5, repeated).
    // Only the first line ('\n') is measured or drawn.
    static float text(const char* t, int font, float x, float y, float cap, float squeeze, u32 rgba, bool draw,
                      const u32* letters = NULL)
    {
        float ct = capTexels(font);
        if (ct <= 0.0f || !t) return 0.0f;
        float sy = cap / ct, sx = sy * squeeze * (PX / PY);
        float base = y - cap * 0.5f;
        float pen = x;
        int n = 0;
        for (int i = 0; t[i];) {
            u16 ch = PPOM::utf8Next(t, &i);
            if (ch == '\n') break;
            if (ch == BADGE_CHAR) {
                float d = cap * 1.6f, dx = d * (PX / PY) * squeeze;
                if (draw && (rgba & 0xFF) != 0xFF) {
                    disc(pen + dx * 0.5f, y, dx * 0.5f, d * 0.5f, rgba);   // (a shadow pass: the disc's)
                } else if (draw) {
                    disc(pen + dx * 0.5f, y, dx * 0.5f, d * 0.5f, BADGE);
                    float aw = text("A", Labels::FONT_BOLD, 0, 0, cap, squeeze, 0, false);
                    text("A", Labels::FONT_BOLD, pen + (dx - aw) * 0.5f, y, cap, squeeze, WHITE, true);
                }
                pen += dx;
                continue;
            }
            Labels::Glyph g;
            if (!Labels::glyph(font, ch, &g) && !Labels::glyph(font, '?', &g)) break;   // (a letter the font lacks)
            if (draw && g.width) {
                loadTexture(g.sheet, g.sheetW, g.sheetH);
                float x0 = pen + g.left * sx, x1 = x0 + g.width * sx;
                float top = base + g.baseline * sy, bottom = top - g.cellH * sy;
                float xs[4] = {x0, x1, x1, x0}, ys[4] = {top, top, bottom, bottom};
                quad4(xs, ys, letters ? letters[n % 5] : rgba, (float)g.x / g.sheetW, (float)g.y / g.sheetH,
                      (float)(g.x + g.width) / g.sheetW, (float)(g.y + g.cellH) / g.sheetH);
            }
            pen += g.advance * sx;
            n++;
        }
        return pen - x;
    }

    // ---- The layout (each frame in tick; draw draws it) ----------------------------------------------
    static struct {
        u8* task;
        u8* obj;
        u8* tip;   // the hover word's model (NULL: drawn with the bar)
        u8* tags;  // the tags' model (NULL: drawn with the bar)
        bool on;
        bool covered;
        u32 frame, drawnFrame, tipFrame, tagsFrame;
        int look;
        float edge[2];
        bool hidden;   // ITEM and STAGE hidden by us
        bool failed;   // no model could be made on this task
    } s = {NULL, NULL, NULL, NULL, false, false, 0, 0, 0, 0, 0, {-41.3f, 41.3f}, false};

    struct Tag {
        char text[112];   // (a set's line with two 15-kana names is 70 bytes)
        bool book;
        float x0, y0, x1, y1;   // its box
        char shown[112];   // what is drawn: the text, or its start and "..." (not to the grid)
        float squeeze, size;   // its letters narrowed, and made smaller (both ways)
        bool right;   // (REX's host tags: right of its READY banner, at the screen's right)
    };
    static const int MAX_TAGS = 5;
    static struct {
        float x0, y0, x1, y1;   // the bar (x0: its bottom left corner)
        float mid;              // its content's middle
        float codeX, sepX, statusX;
        char line[2][100];
        int lines;
        float statusCap, statusSqueeze;
        float btn[BUTTONS][4];  // left, right, top, bottom
        int hovered;            // the button under the hand, or -1
        Tag tags[MAX_TAGS];
        int nTags;
    } L;

    static const char* const VIS_WORD[4] = {"PRIVATE", "PUBLIC", "FRIENDS", "INVITE"};
    static const char* const TEAMS_WORD[5] = {"FFA", "TEAMS", "TEAMS", "RANDOM", "RANDOM"};
    static const int VIS_ICON[4] = {Labels::ICON_LOCK, Labels::ICON_UNLOCK, Labels::ICON_FRIENDS, Labels::ICON_MAIL};

    static const char* word(int b)
    {
        switch (b) {
            case B_RULES: return "RULES";
            case B_MODE: return TEAMS_WORD[in.teams];
            case B_ROOM: return VIS_WORD[in.visibility];
            default: return in.state[B_SIT] ? "PLAY" : "SIT OUT";
        }
    }

    static bool handOn(u8* task, int id)
    {
        int n = *(int*)(task + 0x648);   // the task's areas
        for (int i = 0; i < n && i < 4; i++) {
            u8* a = *(u8**)(task + 0x44 + 4 * i);
            if (!isPtr((u32)a)) continue;
            u8* hand = *(u8**)(a + 0x1A8);
            if (isPtr((u32)hand) && *(int*)(hand + 0xAC) == id) return true;
        }
        return false;
    }

    // The status in one line at the bar's size, else two smaller, else narrowed to fit.
    static void layStatus(float room)
    {
        const float CAP = 35 * PY, CAP2 = 27 * PY;
        L.lines = 1;
        copy(L.line[0], in.status, sizeof(L.line[0]));
        for (char* q = L.line[0]; *q; q++) if (*q == '\n') *q = ' ';
        L.line[1][0] = 0;
        L.statusCap = CAP;
        L.statusSqueeze = 1.0f;
        float w = text(L.line[0], Labels::FONT_REGULAR, 0, 0, CAP, 1.0f, 0, false);
        if (w <= room || room <= 0.0f) return;
        // two lines: after " - " where there is one, else at the space nearest the middle
        int len = (int)strlen(L.line[0]), best = -1;
        for (int i = 1; i < len - 1; i++) {
            if (L.line[0][i] != ' ') continue;
            if (best < 0 || (i - len / 2) * (i - len / 2) < (best - len / 2) * (best - len / 2)) best = i;
        }
        for (int i = 2; i < len - 1; i++) {
            if (L.line[0][i - 1] == '-' && L.line[0][i - 2] == ' ' && L.line[0][i] == ' ') best = i;
        }
        if (best > 0) {
            copy(L.line[1], L.line[0] + best + 1, sizeof(L.line[1]));
            L.line[0][best] = 0;
            L.lines = 2;
            L.statusCap = CAP2;
            float w0 = text(L.line[0], Labels::FONT_REGULAR, 0, 0, CAP2, 1.0f, 0, false);
            float w1 = text(L.line[1], Labels::FONT_REGULAR, 0, 0, CAP2, 1.0f, 0, false);
            w = w0 > w1 ? w0 : w1;
        }
        if (w > room) L.statusSqueeze = room / w;
    }

    static void addTag(const char* t, bool book)
    {
        if (L.nTags >= MAX_TAGS || !t[0]) return;
        Tag& g = L.tags[L.nTags++];
        copy(g.text, t, sizeof(g.text));
        g.book = book;
    }

#ifdef WII_NATIVE
    // How far from the screen's sides everything to read or press stays: a tube TV hides the
    // picture's sides, about 5% on each and often more. Brawl's own LEAVE and player cards start
    // 6% in at 4:3. 16:9 (some 82 units across, 4:3 some 66) is mostly a flat TV, which hides less.
    static float safe()
    {
        const float across = s.edge[1] - s.edge[0];
        return across * (across < 74.0f ? 0.07f : 0.05f);
    }
#endif

    // A tag is a line of words. Each side's tags share one dark panel with soft round edges
    // (softPanel), PANEL_IN around their words and fading out over PANEL_RX / PANEL_RY past that,
    // with no edge or colour of its own; it starts half the look's margin in from the screen's edge.
    static const float TAG_H = 60 * PY, TAG_GAP = 10 * PY, TAG_CAP = 28 * PY;
    static const float TAG_PAD = 18 * PX, BOOK_H = 40 * PY;
    static const float PANEL_IN = 10 * PX, PANEL_RX = 44 * PX, PANEL_RY = 34 * PY, PANEL_INSET_Y = 10 * PY;
    static const float TAG_MAX = 14.0f;   // a tag's widest (a long ruleset's name is narrowed)
#ifdef WII_NATIVE
    static const float TAG_MIN = 7.5f;    // (they start further in, see safe())
#else
    static const float TAG_MIN = 8.0f;
#endif

    static const float TAG_SQUEEZE = 0.8f, TAG_SMALL = 0.75f;   // the narrowest letters, the smallest

    static float wordsWidth(const char* t, float squeeze, float size)
    {
        return text(t, Labels::FONT_REGULAR, 0, 0, TAG_CAP * size, squeeze, 0, false);
    }

    // The tag's words fitted into `most` across (its pad and book too): narrowed to TAG_SQUEEZE,
    // then smaller to TAG_SMALL, then cut short with "..."; its width.
    static float fitTag(Tag& g, float most)
    {
        copy(g.shown, g.text, sizeof(g.shown));
        g.squeeze = g.size = 1.0f;
        float other = TAG_PAD + (g.book ? iconWidth(Labels::ICON_BOOK, BOOK_H) + 16 * PX : 0.0f);
        float room = most - other, tw = wordsWidth(g.shown, 1.0f, 1.0f);
        if (tw <= room || tw <= 0.0f) return other + tw;
        float r = room / tw;
        if (r >= TAG_SQUEEZE) {
            g.squeeze = r;
            return most;
        }
        g.squeeze = TAG_SQUEEZE;
        if (r >= TAG_SQUEEZE * TAG_SMALL) {
            g.size = r / TAG_SQUEEZE;
            return most;
        }
        g.size = TAG_SMALL;
        int len = (int)strlen(g.shown);
        while (len > 0) {
            do len--;
            while (len > 0 && (g.shown[len] & 0xC0) == 0x80);   // (a whole UTF-8 letter)
            while (len > 0 && g.shown[len - 1] == ' ') len--;
            if (len + 4 > (int)sizeof(g.shown)) continue;
            strcpy(g.shown + len, "...");
            tw = wordsWidth(g.shown, g.squeeze, g.size);
            if (tw <= room) break;
        }
        return other + tw;
    }

    // The words' side from the screen's edge: the panel's soft edge fits in the look's margin.
    static float tagInset(const Look& look)
    {
        const float in = look.tagMargin * 0.5f + PANEL_RX + PANEL_IN;
#ifdef WII_NATIVE
        if (in < safe()) return safe();
#endif
        return in;
    }

    static void layTags(const Look& look)
    {
        L.nTags = 0;
        // RoomPlay::cssLine: "Ruleset: <name>", and the set or the stage choice on a second line.
        const char* p = in.play;
        static const char RULESET[] = "Ruleset: ";
        if (!strncmp(p, RULESET, sizeof(RULESET) - 1)) p += sizeof(RULESET) - 1;
        char first[112];
        int n = 0;
        while (p[n] && p[n] != '\n' && n < (int)sizeof(first) - 1) {
            first[n] = p[n];
            n++;
        }
        first[n] = 0;
        addTag(first, true);
        if (p[n] == '\n') addTag(p + n + 1, false);
        const int playTags = L.nTags;
        // the host's hints, or who the host is (online_menu.cpp roomButtons' lines, the A a badge)
        if (in.isHost) {
            addTag("\x01 open/close", false);
            addTag("Hold \x01 kick", false);
        } else if (in.hostName[0]) {
            char hostLine[64];
            strcpy(hostLine, "Host: ");
            copy(hostLine + 6, in.hostName, sizeof(hostLine) - 6);
            addTag(hostLine, false);
        }
        // Where they go: a column under the bar at the screen's left, or (REX's) the ruleset's left
        // of the READY banner and the host's right of it.
        const bool split = look.splitTop != 0.0f;
        // The widest a tag may be: to the grid (its words stay off the portraits), though never
        // narrower than TAG_MIN (a 4:3 screen, where the grid nearly meets its edge). A text that
        // fits nowhere (a cut ruleset name) still names the ruleset in the RULES menu.
        float most = TAG_MAX;
        if (look.gridLeft != 0.0f && !split) {
            most = look.gridLeft - (s.edge[0] + tagInset(look));
            if (most > TAG_MAX) most = TAG_MAX;
            if (most < TAG_MIN) most = TAG_MIN;
        }
        for (int i = 0; i < L.nTags; i++) {
            Tag& g = L.tags[i];
            float w = fitTag(g, most);
            const bool right = split && i >= playTags;
            g.right = right;
            const int row = right ? i - playTags : i;
            float top = (split ? look.splitTop : L.y0 - look.tagGap) - row * (TAG_H + TAG_GAP);
            if (right) {
                g.x1 = s.edge[1] - tagInset(look);
                g.x0 = g.x1 - w;
            } else {
                g.x0 = s.edge[0] + tagInset(look);
                g.x1 = g.x0 + w;
            }
            g.y1 = top;
            g.y0 = top - TAG_H;
        }
    }

    static const float CODE_CAP = 43 * PY, MODE_CAP = 32 * PY;

    static void layout(u8* task)
    {
        const Look& look = LOOKS[s.look];
        const float BAR_H = 112 * PY;
        L.x0 = look.left;
        L.x1 = s.edge[1] + 1.0f;
        L.y1 = look.mid + BAR_H * 0.5f;
        L.y0 = look.mid - BAR_H * 0.5f;
        L.mid = (L.y1 + L.y0) * 0.5f;
        L.codeX = L.x0 + 64 * PX;
        if (in.code[0]) {
            L.sepX = L.codeX + text(in.code, Labels::FONT_BOLD, 0, 0, CODE_CAP, 1.0f, 0, false) + 22 * PX;
            L.statusX = L.sepX + 10 * PX + 28 * PX;
        } else {
            L.sepX = L.statusX = L.codeX;   // (an invite-only room: no code)
        }
        // the buttons from the screen's right edge leftwards: SIT OUT, the room's, the mode, RULES
        const float BW = 92 * PX, BH = 92 * PY, GAP = 14 * PX;
#ifdef WII_NATIVE
        float right = s.edge[1] - safe();
#else
        float right = s.edge[1] - 26 * PX;
#endif
        if (right > HAND_RIGHT + BW * 0.5f - 0.3f) right = HAND_RIGHT + BW * 0.5f - 0.3f;
        float top = L.mid + BH * 0.5f, bottom = L.mid - BH * 0.5f;
        for (int b = BUTTONS - 1; b >= 0; b--) {
            float w = BW;
            if (b == B_MODE) {
                w = text(word(B_MODE), Labels::FONT_BOLD, 0, 0, MODE_CAP, 1.0f, 0, false) + 44 * PX;
                if (w < BW) w = BW;
            }
            L.btn[b][0] = right - w;
            L.btn[b][1] = right;
            L.btn[b][2] = top;
            L.btn[b][3] = bottom;
            if (in.show[b]) right -= w + GAP;
        }
        layStatus(right + GAP - 20 * PX - L.statusX);
        L.hovered = -1;
        for (int b = 0; b < BUTTONS; b++) {
            if (in.show[b] && handOn(task, HAND_BUTTON[b])) L.hovered = b;
        }
        layTags(look);
    }

    // ---- Drawing ------------------------------------------------------------------------------------------
    static void drawButton(int b, const Look& look)
    {
        const float* r = L.btn[b];
        const bool lit = L.hovered == b && in.enabled[b];
        const float RX = 20 * PX, RY = 20 * PY, RIM_X = 4 * PX, RIM_Y = 4 * PY;
        rounded(r[0], r[3], r[1], r[2], RX, RY, lit ? WHITE : BTN_RIM);
        rounded(r[0] + RIM_X, r[3] + RIM_Y, r[1] - RIM_X, r[2] - RIM_Y, RX - RIM_X, RY - RIM_Y, lit ? look.accent : BTN_BG);
        const u32 ink = in.enabled[b] ? WHITE : GREY;
        const float cx = (r[0] + r[1]) * 0.5f, cy = (r[2] + r[3]) * 0.5f;
        if (b == B_MODE) {
            const char* w = word(B_MODE);
            float tw = text(w, Labels::FONT_BOLD, 0, 0, MODE_CAP, 1.0f, 0, false);
            const bool rainbow = in.enabled[b] && (in.teams == 1 || in.teams == 3);
            text(w, Labels::FONT_BOLD, cx - tw * 0.5f, cy, MODE_CAP, 1.0f, ink, true, rainbow ? RAINBOW : NULL);
            return;
        }
        int ic = b == B_RULES ? Labels::ICON_BOOK : b == B_ROOM ? VIS_ICON[in.visibility]
                 : in.state[B_SIT] ? Labels::ICON_SEATED : Labels::ICON_CHAIR;
        icon(ic, cx, cy, 58 * PY, ink);
    }

    // The word of the button under the hand, on a white tag under it.
    static void drawHoverTag()
    {
        if (L.hovered < 0) return;
        const float* r = L.btn[L.hovered];
        const char* w = word(L.hovered);
        const float cap = 28 * PY, padX = 18 * PX, h = 56 * PY;
        float tw = text(w, Labels::FONT_BOLD, 0, 0, cap, 1.0f, 0, false);
        float cx = (r[0] + r[1]) * 0.5f, top = r[2] - 104 * PY;
        float x0 = cx - tw * 0.5f - padX, x1 = cx + tw * 0.5f + padX;
#ifdef WII_NATIVE
        const float edge = s.edge[1] - safe();
#else
        const float edge = s.edge[1] - 6 * PX;
#endif
        if (x1 > edge) {   // (SIT OUT's, at the screen's edge)
            x0 -= x1 - edge;
            x1 = edge;
        }
        rounded(x0, top - h - 4 * PY, x1, top - 4 * PY, 10 * PX, 10 * PY, 0x00000099);   // its shadow
        rounded(x0, top - h, x1, top, 10 * PX, 10 * PY, WHITE);
        text(w, Labels::FONT_BOLD, x0 + padX, top - h * 0.5f, cap, 1.0f, INK, true);
    }


    static void drawWords(const Tag& g)
    {
        float x = g.right ? g.x0 + TAG_PAD : g.x0, cy = (g.y0 + g.y1) * 0.5f;
        if (g.book) {
            float bw = iconWidth(Labels::ICON_BOOK, BOOK_H);
            icon(Labels::ICON_BOOK, x + bw * 0.5f, cy, BOOK_H, BOOK);
            x += bw + 16 * PX;
        }
        // (a dark rim and a drop shadow, as the game's own lines have)
        const float cap = TAG_CAP * g.size;
        static const float RIM[5][2] = {{-2, 0}, {2, 0}, {0, 2}, {0, -2}, {3, -3}};
        for (int k = 0; k < 5; k++)
            text(g.shown, Labels::FONT_REGULAR, x + RIM[k][0] * PX, cy + RIM[k][1] * PY, cap, g.squeeze, tagInk(s.look).rim, true);
        text(g.shown, Labels::FONT_REGULAR, x, cy, cap, g.squeeze, tagInk(s.look).words, true);
    }

    // The panels (under the grid when the tags have a model of their own) and the words (with the
    // bar: over the grid's lines, and they end before its portraits).
    static void drawBands()
    {
        for (int side = 0; side < 2; side++) {
            float x0 = 0, y0 = 0, x1 = 0, y1 = 0;
            bool any = false;
            for (int i = 0; i < L.nTags; i++) {
                const Tag& g = L.tags[i];
                if (g.right != (side == 1)) continue;
                float a = g.right ? g.x0 + TAG_PAD : g.x0, b = g.right ? g.x1 : g.x1 - TAG_PAD;
                if (!any || a < x0) x0 = a;
                if (!any || b > x1) x1 = b;
                if (!any || g.y0 < y0) y0 = g.y0;
                if (!any || g.y1 > y1) y1 = g.y1;
                any = true;
            }
            if (any)
                softPanel(x0 - PANEL_IN, y0 + PANEL_INSET_Y, x1 + PANEL_IN, y1 - PANEL_INSET_Y, PANEL_RX, PANEL_RY, tagInk(s.look).panel);
        }
    }
    static void drawAllWords()
    {
        for (int i = 0; i < L.nTags; i++) drawWords(L.tags[i]);
    }

    // a = b * c (3x4 affine)
    static void mul(float* a, const float* b, const float* c)
    {
        for (int r = 0; r < 3; r++) {
            for (int k = 0; k < 4; k++) {
                float v = b[r * 4 + 0] * c[0 * 4 + k] + b[r * 4 + 1] * c[1 * 4 + k] + b[r * 4 + 2] * c[2 * 4 + k];
                if (k == 3) v += b[r * 4 + 3];
                a[r * 4 + k] = v;
            }
        }
    }

    static bool inverse(float* o, const float* m)
    {
        float a = m[0], b = m[1], c = m[2], d = m[4], e = m[5], f = m[6], g = m[8], h = m[9], i = m[10];
        float A = e * i - f * h, B = -(d * i - f * g), C = d * h - e * g;
        float det = a * A + b * B + c * C;
        if (det > -1e-8f && det < 1e-8f) return false;
        float inv = 1.0f / det;
        float r[9] = {A * inv, -(b * i - c * h) * inv, (b * f - c * e) * inv,
                      B * inv, (a * i - c * g) * inv, -(a * f - c * d) * inv,
                      C * inv, -(a * h - b * g) * inv, (a * e - b * d) * inv};
        for (int k = 0; k < 3; k++) {
            o[k * 4 + 0] = r[k * 3 + 0];
            o[k * 4 + 1] = r[k * 3 + 1];
            o[k * 4 + 2] = r[k * 3 + 2];
            o[k * 4 + 3] = -(r[k * 3 + 0] * m[3] + r[k * 3 + 1] * m[7] + r[k * 3 + 2] * m[11]);
        }
        return true;
    }

    // Each of our models' draws: the camera, the screen's edges and GX's state for the quads.
    static bool camera(u8* scn, float z = 0);
    static bool begin(u8* scn)
    {
        if (!s.on || s.covered || !s.task) return false;
        if (*(u32*)(s.task + TASK_RULES_OPEN) != 0) return false;
        return camera(scn);
    }
    // `z`: how far before the screen's plane what follows is drawn. Not 0: it is under what is drawn
    // already and nearer (the hands, in the opaque pass before).
    static bool camera(u8* scn, float z)
    {
        // The camera: our model's view matrix over its own world matrix (ours sits off the screen).
        float inv[12], cam[12];
        if (!inverse(inv, (const float*)(scn + 0x3C))) return false;
        mul(cam, (const float*)(scn + 0x6C), inv);
        // The screen's edges at z 0 (page_hints.cpp: the perspective camera's half width there is
        // its depth over the projection's first number).
        u8* gx;
        asm volatile("lwz %0, -0x5b70(2)" : "=r"(gx));
        if (isPtr((u32)gx)) {
            const float* proj = (const float*)(gx + 0x52C);
            float depth = -cam[11];
            if (*(u32*)(gx + 0x528) == 0 && proj[0] > 0.001f && depth > 1.0f) {
                float half = depth / proj[0];
                s.edge[0] = -half - cam[3];
                s.edge[1] = half - cam[3];
            }
        }
        SETUP_2D_TEX();
        SET_CULL(0);
        SET_Z_MODE(z != 0, z != 0 ? 3 /* GX_LEQUAL */ : 7 /* GX_ALWAYS */, 0);
        for (int i = 0; i < 3; i++) cam[4 * i + 3] += cam[4 * i + 2] * z;
        LOAD_POS_MTX(cam, 0);
        SET_CURRENT_MTX(0);
        s_loaded = NULL;
        return true;
    }

    static void draw(u8* scn)
    {
        if (s.drawnFrame == s.frame || !begin(scn)) return;
        s.drawnFrame = s.frame;
        const Look& look = LOOKS[s.look];
        // the bar, the code and its stroke
        const float SLANT = 40 * PX;
        box(L.x0, L.y0, L.x1, L.y1, BAR_BG, SLANT);
        if (in.code[0]) {
            text(in.code, Labels::FONT_BOLD, L.codeX, L.mid, CODE_CAP, 1.0f, WHITE, true);
            const float SH = 84 * PY, SKEW = 84 * 0.364f * PX, SW = 10 * PX;   // (skewed 20 degrees)
            float y0 = L.mid - SH * 0.5f, y1 = L.mid + SH * 0.5f;
            float xs[4] = {L.sepX + SKEW, L.sepX + SKEW + SW, L.sepX + SW, L.sepX}, ys[4] = {y1, y1, y0, y0};
            loadDisc();
            quad4(xs, ys, look.accent, 0.5f, 0.5f, 0.5f, 0.5f);
        }
        // the status
        const u32 colour = in.red ? RED : STATUS;
        if (L.lines == 1) {
            text(L.line[0], Labels::FONT_REGULAR, L.statusX, L.mid, L.statusCap, L.statusSqueeze, colour, true);
        } else {
            const float step = L.statusCap * 1.5f;
            text(L.line[0], Labels::FONT_REGULAR, L.statusX, L.mid + step * 0.5f, L.statusCap, L.statusSqueeze, colour, true);
            text(L.line[1], Labels::FONT_REGULAR, L.statusX, L.mid - step * 0.5f, L.statusCap, L.statusSqueeze, colour, true);
        }
        for (int b = 0; b < BUTTONS; b++) {
            if (in.show[b]) drawButton(b, look);
        }
        if (!s.tags) drawBands();   // (no model of their own: over the grid)
        drawAllWords();
        if (!s.tip) drawHoverTag();   // (no model of its own: under the hand)
        G3D_INVALIDATE(0x7FF);
        g_roomBar.drawn++;
    }

    static void drawTip(u8* scn)
    {
        if (L.hovered < 0 || s.tipFrame == s.frame || !begin(scn)) return;
        s.tipFrame = s.frame;
        drawHoverTag();
        G3D_INVALIDATE(0x7FF);
    }

    static void drawTagsModel(u8* scn)
    {
        if (s.tagsFrame == s.frame || !begin(scn)) return;
        s.tagsFrame = s.frame;
        drawBands();
        G3D_INVALIDATE(0x7FF);
    }

    struct Callback {
        void* const* vtable;
    };
    static void cbNop(Callback*, u32, u8*, u32, void*) {}
    static void cbDtor(Callback*, int) {}
    static void cbDraw(Callback*, u32 timing, u8* scn, u32, void*)
    {
        if (timing == 4) draw(scn);
    }
    static void cbDrawTip(Callback*, u32 timing, u8* scn, u32, void*)
    {
        if (timing == 4) drawTip(scn);
    }
    static void cbDrawTags(Callback*, u32 timing, u8* scn, u32, void*)
    {
        if (timing == 4) drawTagsModel(scn);
    }
    static void* const VTABLE[8] = {NULL, NULL, (void*)cbDtor, (void*)cbNop, (void*)cbNop, (void*)cbNop,
                                    (void*)cbDraw, (void*)cbDraw};
    static void* const TIP_VTABLE[8] = {NULL, NULL, (void*)cbDtor, (void*)cbNop, (void*)cbNop, (void*)cbNop,
                                        (void*)cbDrawTip, (void*)cbDrawTip};
    static void* const TAGS_VTABLE[8] = {NULL, NULL, (void*)cbDtor, (void*)cbNop, (void*)cbNop, (void*)cbNop,
                                         (void*)cbDrawTags, (void*)cbDrawTags};
    static Callback s_callback = {VTABLE};
    static Callback s_tipCallback = {TIP_VTABLE};
    static Callback s_tagsCallback = {TAGS_VTABLE};

#ifndef WII_NATIVE   // (a Wii refuses Ranked: no plate, its memory for the match)
    // ---- The Ranked rating's plate (rankPlate) ------------------------------------------------------
    // The badge and the rating on a plate in the build's own status bar's look (bug report #884): a
    // small twin of the "Press START" bar beside it, its colours and its shape (P+'s and Combo
    // Mode's slanted bar, vBrawl's white pill), the number in the bar's black, the badge over the
    // plate's left end. A model of its own (made as the bar's, at the bar's priority) on any
    // character select that asks for it. Not under P+'s rules menu.
    struct PlateInk {
        u32 rim, top, bottom, words;
        bool pill;
    };
    // By LOOKS, then Cobalt's (sampled from each build's status bar at 2484 x 1440).
    enum { INK_COBALT = 5 };
    static const PlateInk PLATE_INK[6] = {
        {0x202020FF, 0x80E0CEFF, 0x72A69DFF, 0x101010FF, false},
        {0x202020FF, 0xF0F0F078, 0xF0F0F078, 0x101010FF, false},   // (Combo Mode's bar: white, half seen through)
        {0x868B83FF, 0xFFFFFFFF, 0xECECECFF, 0x141414FF, true},
        {0x101010FF, 0x8F8D90FF, 0x838287FF, 0x101010FF, false},
        {0x000000FF, 0x282828FF, 0x282828FF, 0xFFFFFFFF, false},   // (white words on a dark bar)
        {0x202020FF, 0x6D9696FF, 0x6D9696FF, 0x101010FF, false},
    };
    // The plate's ink on this character select: its look's, but Cobalt's bar is P+'s in a greyer
    // teal. Of the builds with Ranked, Cobalt alone has P+'s look and BrawlEx's 0x80 slots.
    static int plateInk(int look)
    {
        return look == 0 && Build::slotCount() == 0x80 ? (int)INK_COBALT : look;
    }
    // REX's free space (its LEAVE's right edge to its status bar's slanted end, hand units): its
    // status bar starts right after LEAVE, not where the own window's span is on the other builds.
    static const float REX_SPAN[2] = {-34.0f, -20.0f};
    static struct {
        u8* task;
        u8* obj;
        int badge;        // 1..RankBadgeArt::COUNT; 0 none
        int look;
        int ink;          // PLATE_INK
        char number[24];
        float span[2];    // the free space's left and right (hand units)
        u32 frame, drawnFrame;
        bool failed;
    } s_badge;

    bool loadRankBadge(int badge)
    {
        using namespace RankBadgeArt;
        static_assert((int)COUNT == (int)RANK_BADGES, "room_bar.h");
        typedef void (*InitTexCIFn)(void* obj, const void* image, u16 w, u16 h, u32 fmt, u32 s, u32 t, u8 mip, u32 tlut);
        typedef void (*InitTlutFn)(void* obj, const void* lut, u32 fmt, u16 entries);
        static const InitTexCIFn INIT_TEX_CI = (InitTexCIFn)0x801F2AFC;   // GXInitTexObjCI
        static const InitTlutFn INIT_TLUT = (InitTlutFn)0x801F3004;       // GXInitTlutObj
        static const LoadTexFn LOAD_TLUT = (LoadTexFn)0x801F302C;         // GXLoadTlut
        static bool flushed = false;
        if (badge < 1 || badge > COUNT) return false;
        if (!flushed) {   // (GX reads them from memory)
            DCFlushRange((void*)BADGES, sizeof(BADGES));
            DCFlushRange((void*)PALETTES, sizeof(PALETTES));
            flushed = true;
        }
        u32 tlut[3], obj[8];
        INIT_TLUT(tlut, PALETTES[(badge - 1) / 3], 2 /* GX_TL_RGB5A3 */, 256);
        LOAD_TLUT(tlut, 0 /* GX_TLUT0 */);
        INIT_TEX_CI(obj, BADGES[badge - 1], SIZE, SIZE, 9 /* GX_TF_C8 */, 0, 0, 0, 0 /* GX_TLUT0 */);
        INIT_LOD(obj, 1, 1, 0.0f, 0.0f, 0.0f, 0, 0, 0);
        LOAD_TEX(obj, 0);
        return true;
    }

    // A band of a plate whose left end runs from (x0, y0) to (x0 + slant, y1) and its right from
    // (x1 - slant, y0) to (x1, y1): its part from ya to yb.
    static void plateBand(float x0, float y0, float x1, float y1, float slant, float ya, float yb, u32 rgba)
    {
        const float h = y1 - y0;
        if (h <= 0.0f || yb <= ya) return;
        const float la = x0 + slant * (ya - y0) / h, lb = x0 + slant * (yb - y0) / h;
        const float xs[4] = {lb, lb + (x1 - x0 - slant), la + (x1 - x0 - slant), la}, ys[4] = {yb, yb, ya, ya};
        loadDisc();
        quad4(xs, ys, rgba, 0.5f, 0.5f, 0.5f, 0.5f);
    }

    static void drawBadge(u8* scn)
    {
        u8* task = s_badge.task;
        if (s_badge.drawnFrame == s_badge.frame || s_badge.badge < 1 || s_badge.badge > RankBadgeArt::COUNT ||
            !task || *(u32*)(task + TASK_RULES_OPEN) != 0 || !camera(scn))
            return;
        s_badge.drawnFrame = s_badge.frame;
        makeTextures();
        const float* k = g_rankPlate;
        const PlateInk& ink = PLATE_INK[s_badge.ink];
        const float mid = LOOKS[s_badge.look].mid;   // the status bar's middle line
        const float B = k[0], H = k[1], gap = k[3], room = k[4], e = k[6];
        const float slant = ink.pill ? 0.0f : H * k[7] * (PX / PY);
        const float tw = text(s_badge.number, Labels::FONT_REGULAR, 0, 0, k[2], 1.0f, 0, false) + k[8];
        // [badge][plate: under the badge's right half, the number, its room]
        const float plateW = B * 0.5f + gap + tw + room + slant;
        const float total = B * 0.5f + plateW;
        const float* span = s_badge.look == 3 ? REX_SPAN : s_badge.span;
        float left = (span[0] + span[1]) * 0.5f + k[5] - total * 0.5f;
        if (left + total > span[1]) left = span[1] - total;
        if (left < span[0]) left = span[0];
        const float px0 = left + B * 0.5f, px1 = px0 + plateW, y0 = mid - H * 0.5f, y1 = mid + H * 0.5f;
        const float ex = e * (PY / PX);   // the rim as wide as it is tall on the screen
        if (ink.pill) {
            const float ry = H * 0.5f, rx = ry * (PX / PY);
            rounded(px0, y0, px1, y1, rx, ry, ink.rim);
            const float iry = ry - e, irx = iry * (PX / PY);
            rounded(px0 + ex, y0 + e, px1 - ex, y1 - e, irx, iry, ink.top);
        } else {
            // the rim, a frame (a face seen through shows what is behind it, not the rim): its top
            // and bottom, then its ends along their slant
            plateBand(px0, y0, px1, y1, slant, y0, y0 + e, ink.rim);
            plateBand(px0, y0, px1, y1, slant, y1 - e, y1, ink.rim);
            const float ya = y0 + e, yb = y1 - e;
            const float la = px0 + slant * e / H, lb = px0 + slant * (H - e) / H, ra = la + (px1 - px0 - slant),
                        rb = lb + (px1 - px0 - slant);
            const float lx[4] = {lb, lb + ex, la + ex, la}, rx[4] = {rb - ex, rb, ra, ra - ex}, ey[4] = {yb, yb, ya, ya};
            quad4(lx, ey, ink.rim, 0.5f, 0.5f, 0.5f, 0.5f);
            quad4(rx, ey, ink.rim, 0.5f, 0.5f, 0.5f, 0.5f);
            // the face: inside the rim, lighter above, as the status bar's
            const float fx0 = px0 + ex + slant * e / H, fx1 = px1 - ex - slant * e / H;
            const float fs = slant * (H - 2.0f * e) / H, split = y1 - e - (H - 2.0f * e) * 0.42f;
            plateBand(fx0, y0 + e, fx1, y1 - e, fs, split, y1 - e, ink.top);
            plateBand(fx0, y0 + e, fx1, y1 - e, fs, y0 + e, split, ink.bottom);
        }
        // (the regular font struck twice a little apart: the status bar's weight, between the
        // regular font's and the bold one's)
        for (int pass = 0; pass < 2; pass++)
            text(s_badge.number, Labels::FONT_REGULAR, px0 + B * 0.5f + gap + pass * k[8], mid, k[2], 1.0f, ink.words,
                 true);
        loadRankBadge(s_badge.badge);
        s_loaded = NULL;
        s_across = 1.0f;
        const float bx[4] = {left, left + B, left + B, left}, by[4] = {mid + B * 0.5f, mid + B * 0.5f, mid - B * 0.5f,
                                                                     mid - B * 0.5f};
        quad4(bx, by, WHITE, 0.0f, 0.0f, 1.0f, 1.0f);
        G3D_INVALIDATE(0x7FF);
        g_rankBadge.box[0] = left;
        g_rankBadge.box[1] = mid - B * 0.5f;
        g_rankBadge.box[2] = left + B;
        g_rankBadge.box[3] = mid + B * 0.5f;
        g_rankBadge.plate[0] = px0;
        g_rankBadge.plate[1] = y0;
        g_rankBadge.plate[2] = px1;
        g_rankBadge.plate[3] = y1;
        g_rankBadge.look = (u32)s_badge.look;
        g_rankBadge.numberWidth = tw;
        g_rankBadge.drawn++;
    }
    static void cbDrawBadge(Callback*, u32 timing, u8* scn, u32, void*)
    {
        if (timing == 4) drawBadge(scn);
    }
    static void* const BADGE_VTABLE[8] = {NULL, NULL, (void*)cbDtor, (void*)cbNop, (void*)cbNop, (void*)cbNop,
                                          (void*)cbDrawBadge, (void*)cbDrawBadge};
    static Callback s_badgeCallback = {BADGE_VTABLE};

#endif
    // A model's draws to `cb` (once: the model keeps it).
    static void attach(u8* obj, Callback* cb)
    {
        u8* scn = obj ? *(u8**)(obj + 0x10) : NULL;
        if (isPtr((u32)scn) && *(u32*)(scn + 0xD4) == 0) {
            *(Callback**)(scn + 0xD4) = cb;
            scn[0xD8] = 0x04;               // timing C
            scn[0xD9] = 0;                  // not deleted with the model
            *(u16*)(scn + 0xDA) = 0x003F;   // every operation (the draws come to the callback)
        }
    }

    static void destroy(u8* obj)
    {
        typedef void (*DelFn)(u8*, int);
        ((DelFn)(*(u32*)(*(u32*)(obj + 0x5C) + 8)))(obj, 1);
    }

    // ---- The hands over the bar ----------------------------------------------------------------------
    // A hand's model is a ScnMdlSimple: +0xE8 its ResMdl ("MDL0"), +0x110 / +0x114 the byte code its
    // opaque and translucent passes draw (the ResMdl's DrawOpa / DrawXlu: 8-byte DRAW entries,
    // 0x04 material shape node priority, then 0x01). While the bar is on, its opaque pass draws
    // nothing and its translucent pass draws both lists, the opaque one first, in the order the
    // ResMdl gives them (the scene's translucent pass is drawn unsorted: draw mode 0), at priority
    // 74 (ScnObj +0xD1) instead of 99: right after the bar, so the models the translucent pass drew
    // over the hand (the coins, 91-94) still are. Taken back when the bar is off; a hand of a task
    // that is gone is forgotten with the task.
    static const u32 SCN_RESMDL = 0xE8, SCN_DRAW_OPA = 0x110, SCN_DRAW_XLU = 0x114, SCN_PRIORITY_XLU = 0xD1;
    static const u8 HAND_PRIORITY = PRIORITY + 1;
    static const u32 MDL0 = 0x4D444C30;
    static const int HAND_CODE = 160;   // (P+'s hand: 4 + 9 entries)
    static const u8 s_noDraw[4] = {0x01, 0, 0, 0};
    static struct HandCode {
        u8* scn;
        const u8* opa;
        const u8* xlu;
        u8 priority;
        u8 code[HAND_CODE];
    } s_hands[4];

    // The bytes of a list's DRAW entries (before its 0x01), or -1: not a list of DRAW entries.
    static int drawLen(const u8* code)
    {
        for (int n = 0; n < HAND_CODE; n += 8) {
            if (code[n] == 0x01) return n;
            if (code[n] != 0x04) return -1;
        }
        return -1;
    }

    static u8* handModel(u8* task, int i)
    {
        if (i >= *(int*)(task + 0x648)) return NULL;   // the task's areas
        u8* a = *(u8**)(task + 0x44 + 4 * i);
        u8* hand = isPtr((u32)a) ? *(u8**)(a + 0x1A8) : NULL;
        u8* scn = isPtr((u32)hand) ? *(u8**)(hand + 0x44) : NULL;
        if (!isPtr((u32)scn)) return NULL;
        u8* mdl = *(u8**)(scn + SCN_RESMDL);
        return isPtr((u32)mdl) && *(u32*)mdl == MDL0 ? scn : NULL;
    }

    static void handsAfterBar(u8* task, bool on)
    {
        for (int i = 0; i < 4; i++) {
            HandCode& h = s_hands[i];
            u8* scn = task ? handModel(task, i) : NULL;
            const u8** opa = scn ? (const u8**)(scn + SCN_DRAW_OPA) : NULL;
            const u8** xlu = scn ? (const u8**)(scn + SCN_DRAW_XLU) : NULL;
            const bool ours = scn && h.scn == scn && *opa == s_noDraw && *xlu == h.code;
            if (!on) {
                if (ours) {
                    *opa = h.opa;
                    *xlu = h.xlu;
                    scn[SCN_PRIORITY_XLU] = h.priority;
                }
                h.scn = NULL;
                continue;
            }
            if (!scn || ours) continue;
            h.scn = NULL;
            if (!isPtr((u32)*opa) || !isPtr((u32)*xlu)) continue;
            int no = drawLen(*opa), nx = drawLen(*xlu);
            if (no < 0 || nx < 0 || no + nx + 1 > HAND_CODE) continue;
            memcpy(h.code, *opa, no);
            memcpy(h.code + no, *xlu, nx);
            h.code[no + nx] = 0x01;
            h.scn = scn;
            h.opa = *opa;
            h.xlu = *xlu;
            h.priority = scn[SCN_PRIORITY_XLU];
            *opa = s_noDraw;
            *xlu = h.code;
            scn[SCN_PRIORITY_XLU] = HAND_PRIORITY;
        }
    }

    // Our model: ITEM's, made again at our priority, its animation stopped, off the screen. On a
    // character select whose own ITEM has no such model (REX), the one made from the disc
    // (button_art.h), once it is there.
    static u8* make(u8* task, int priority)
    {
        if (ButtonArt::pending(task)) return NULL;
        u8* item = Build::cssModel(task, Build::CSS_ITEM);
        if (!isPtr((u32)item)) return NULL;
        u8* obj = MU_CREATE(item + 4, "MenSelchrState0005_TopN", priority, NULL, 0x2A);
        if (!isPtr((u32)obj)) return NULL;
        if (!isPtr(*(u32*)(obj + 0x10))) {   // (no scene model to draw from)
            destroy(obj);
            s.failed = true;
            return NULL;
        }
        CHANGE_ANIM(obj, "MenSelchrState0005_TopN__0");
        void* anim = *(void**)(obj + 0x14);
        if (isPtr((u32)anim)) SET_UPDATE_RATE(anim, 0.0f);
        u8* group = *(u8**)(task + 0x6C);
        u8* scn = *(u8**)(obj + 0x10);
        if (isPtr((u32)group) && isPtr((u32)scn)) {
            typedef bool (*InsertFn)(u8*, u32, u8*);
            ((InsertFn)(*(u32*)(*(u32*)group + 0x34)))(group, *(u32*)(group + 0xE4), scn);
        }
        float far[3] = {500.0f, 500.0f, 0.0f};
        SET_POS(obj, far);
        g_roomBar.made++;
        return obj;
    }

    // Brawl's ITEM and STAGE (or the ones made from the disc) shown or not.
    static void showHeader(u8* task, bool show)
    {
        for (int k = 0; k < 2; k++) {
            u8* obj = Build::cssModel(task, k ? Build::CSS_STAGE : Build::CSS_ITEM);
            if (!isPtr((u32)obj)) continue;
            for (int off = 0xC; off <= 0x10; off += 4) {
                u8* scn = *(u8**)(obj + off);
                if (isPtr((u32)scn)) SET_VIS(scn, show);
            }
        }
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

    bool on() { return s.on && s.task && s.task == cssTask(); }

    void tick(bool inRoom, bool covered)
    {
        u8* task = cssTask();
        if (task != s.task) {
            s.task = task;
            s.obj = NULL;   // (the old ones went with their task: taskGone)
            s.tip = NULL;
            s.tags = NULL;
            for (int i = 0; i < 4; i++) s_hands[i].scn = NULL;
            s.hidden = false;
            s.failed = false;
        }
        s.on = false;
        g_roomBar.on = 0;
        if (task && inRoom) {
            makeTextures();
            Labels::Glyph g;
            if (Labels::glyph(Labels::FONT_REGULAR, 'A', &g) && Labels::glyph(Labels::FONT_BOLD, 'A', &g)) {
                if (!s.obj && !s.failed) {
                    s.obj = make(task, PRIORITY);
                    if (s.obj) s.tip = make(task, TIP_PRIORITY);   // (none: the word drawn with the bar)
#ifndef WII_NATIVE
                    // (none, or REX's tags beside its READY banner: drawn with the bar)
                    if (s.obj && LOOKS[lookOf(task)].splitTop == 0.0f) s.tags = make(task, TAGS_PRIORITY);
#endif   // (a Wii: with the bar, over the grid)
                }
                s.on = s.obj != NULL;
            }
        }
        // ITEM and STAGE hidden while the bar is on (every frame: the game may show them again)
        if (task && (s.on || s.hidden)) {
            showHeader(task, !s.on);
            s.hidden = s.on;
        }
        // (while the bar is drawn: not under the keypad or P+'s rules menu)
        if (task) handsAfterBar(task, s.on && !covered && *(u32*)(task + TASK_RULES_OPEN) == 0);
        if (!s.on) return;
        s.covered = covered;
        s.frame++;
        s.look = lookOf(task);
        attach(s.obj, &s_callback);
        attach(s.tip, &s_tipCallback);
        attach(s.tags, &s_tagsCallback);
        layout(task);
        // for tests
        g_roomBar.on = 1;
        g_roomBar.look = (u32)s.look;
        for (int b = 0; b < BUTTONS; b++) {
            for (int k = 0; k < 4; k++) g_roomBar.rect[b][k] = in.show[b] ? L.btn[b][k] : 0.0f;
        }
        g_roomBar.hovered = L.hovered >= 0 ? HAND_BUTTON[L.hovered] : 0;
        g_roomBar.edge[0] = s.edge[0];
        g_roomBar.edge[1] = s.edge[1];
        g_roomBar.tags = (u32)L.nTags;
        g_roomBar.statusLines = (u32)L.lines;
        copy(g_roomBar.code, in.code, sizeof(g_roomBar.code));
        copy(g_roomBar.status, in.status, sizeof(g_roomBar.status));
        for (int i = 0; i < 5; i++) copy(g_roomBar.tag[i], i < L.nTags ? L.tags[i].text : "", sizeof(g_roomBar.tag[i]));
    }

    const float* rect(int handButton)
    {
        if (!on()) return NULL;
        for (int b = 0; b < BUTTONS; b++) {
            if (HAND_BUTTON[b] == handButton) return in.show[b] ? L.btn[b] : NULL;
        }
        return NULL;
    }

    int at(u8* task, const float* pos, float* rect)
    {
        if (!on() || task != s.task || s.covered || *(u32*)(task + TASK_RULES_OPEN) != 0) return 0;
        for (int b = 0; b < BUTTONS; b++) {
            const float* r = L.btn[b];
            if (!in.show[b] || pos[0] < r[0] || pos[0] > r[1] || pos[1] > r[2] || pos[1] < r[3]) continue;
            if (!in.enabled[b]) return -1;   // (greyed: the hand passes over it)
            if (rect)
                for (int k = 0; k < 4; k++) rect[k] = r[k];
            return HAND_BUTTON[b];
        }
        return pos[0] >= L.x0 && pos[1] >= L.y0 && pos[1] <= L.y1 ? -1 : 0;
    }

#ifdef WII_NATIVE
    void rankPlate(int, const char*, float, float) {}
#endif
    // The plate's model: a copy of the character select's rule line (every build has one; REX's
    // has no ITEM until a room's buttons are read from the disc), off the screen: only its draws
    // are wanted (the callback draws in the camera's units, wherever the model is).
    static u8* makePlateModel(u8* task)
    {
        u8* rule = Build::cssModelOwn(task, Build::CSS_RULE);
        if (!isPtr((u32)rule)) return NULL;
        u8* obj = MU_CREATE(rule + 4, "MenSelchrRule_TopN", PRIORITY, NULL, 0x2A);
        if (!isPtr((u32)obj)) return NULL;
        u8* scn = *(u8**)(obj + 0x10);
        if (!isPtr((u32)scn)) {
            destroy(obj);
            return NULL;
        }
        u8* group = *(u8**)(task + 0x6C);
        if (isPtr((u32)group)) {
            typedef bool (*InsertFn)(u8*, u32, u8*);
            ((InsertFn)(*(u32*)(*(u32*)group + 0x34)))(group, *(u32*)(group + 0xE4), scn);
        }
        float far[3] = {500.0f, 500.0f, 0.0f};
        SET_POS(obj, far);
        return obj;
    }

#ifndef WII_NATIVE
    void rankPlate(int badge, const char* number, float spanLeft, float spanRight)
    {
        u8* task = cssTask();
        if (task != s_badge.task) {
            s_badge.task = task;
            s_badge.obj = NULL;   // (the old one went with its task: taskGone)
            s_badge.failed = false;
        }
        s_badge.badge = task && badge >= 1 && badge <= RankBadgeArt::COUNT ? badge : 0;
        g_rankBadge.badge = (u32)s_badge.badge;
        if (!s_badge.badge) return;
        if (!s_badge.obj && !s_badge.failed) {
            s_badge.obj = makePlateModel(task);
            if (s_badge.obj) {
                g_rankBadge.made++;
            } else {
                s_badge.failed = true;   // (no model to draw from on this task: no plate)
            }
        }
        if (!s_badge.obj) return;
        copy(s_badge.number, number, sizeof(s_badge.number));
        s_badge.span[0] = spanLeft;
        s_badge.span[1] = spanRight;
        s_badge.look = lookOf(task);
        s_badge.ink = plateInk(s_badge.look);
        s_badge.frame++;
        attach(s_badge.obj, &s_badgeCallback);
    }

#endif

    // ---- The random filters' counts on '?' (random_filter.cpp) ----------------------------------------
    // A disc in the player's colour for each player with a filter, how many characters are in it in
    // white, at '?''s corners: P1's left and P2's right at its top, P3's and P4's at its bottom.
    // Over the grid (22-72), under the coins and the hands. The tile is Brawl's own rect of it.
    static const u32 PLAYER_INK[4] = {0xD62828FFu, 0x2F5BE0FFu, 0xC99700FFu, 0x1F9A46FFu};
    static struct {
        u8* task;
        u8* obj;
        bool failed;
        u32 frame, drawnFrame;
        int counts[4], colours[4];
        float tile[4];   // left, right, top, bottom
    } s_counts;

    static void drawCounts(u8* scn)
    {
        if (s_counts.drawnFrame == s_counts.frame || !s_counts.task ||
            *(u32*)(s_counts.task + TASK_RULES_OPEN) != 0 || !camera(scn, 0.5f))
            return;
        s_counts.drawnFrame = s_counts.frame;
        makeTextures();
        const float* t = s_counts.tile;
        const float cx = (t[0] + t[1]) * 0.5f, cy = (t[2] + t[3]) * 0.5f;
        const float hw = (t[1] - t[0]) * 0.5f, hh = (t[2] - t[3]) * 0.5f;
        float r = hh * 0.45f;
        if (r < 0.9f) r = 0.9f;
        if (r > 1.35f) r = 1.35f;
        const float rim = r * 0.16f, across = PX / PY;
        for (int i = 0; i < 4; i++) {
            int n = s_counts.counts[i];
            if (n <= 0) continue;
            if (n > 999) n = 999;
            char num[4];
            int len = 0;
            if (n >= 100) num[len++] = (char)('0' + n / 100);
            if (n >= 10) num[len++] = (char)('0' + n / 10 % 10);
            num[len++] = (char)('0' + n % 10);
            num[len] = 0;
            const float x = cx + (i & 1 ? hw : -hw) * 0.6f, y = cy + (i & 2 ? -hh : hh) * 0.6f;
            disc(x, y, (r + rim) * across, r + rim, WHITE);
            disc(x, y, r * across, r, PLAYER_INK[s_counts.colours[i] & 3]);
            const float cap = r * 1.02f, squeeze = len == 1 ? 1.0f : len == 2 ? 0.86f : 0.62f;
            const float w = text(num, Labels::FONT_BOLD, 0, 0, cap, squeeze, 0, false);
            text(num, Labels::FONT_BOLD, x - w * 0.5f, y, cap, squeeze, WHITE, true);
        }
        G3D_INVALIDATE(0x7FF);
    }
    static void cbDrawCounts(Callback*, u32 timing, u8* scn, u32, void*)
    {
        if (timing == 4) drawCounts(scn);
    }
    static void* const COUNTS_VTABLE[8] = {NULL, NULL, (void*)cbDtor, (void*)cbNop, (void*)cbNop, (void*)cbNop,
                                           (void*)cbDrawCounts, (void*)cbDrawCounts};
    static Callback s_countsCallback = {COUNTS_VTABLE};

    void filterCounts(u8* task, const int* counts, const int* colours)
    {
        if (task != s_counts.task) {
            s_counts.task = task;
            s_counts.obj = NULL;   // (the old one went with its task: taskGone)
            s_counts.failed = false;
        }
        if (!task || (counts[0] <= 0 && counts[1] <= 0 && counts[2] <= 0 && counts[3] <= 0)) return;
        typedef int (*IconOfFn)(u8*, int);
        typedef void (*TileRectFn)(u8*, float*, int);
        if (((IconOfFn)0x80690318)(task, Build::CSS_RANDOM) < 0) return;   // (a grid without '?')
        ((TileRectFn)0x80690484)(task, s_counts.tile, Build::CSS_RANDOM);
        if (!s_counts.obj && !s_counts.failed) {
            s_counts.obj = makePlateModel(task);
            if (!s_counts.obj) s_counts.failed = true;
        }
        if (!s_counts.obj) return;
        memcpy(s_counts.counts, counts, sizeof(s_counts.counts));
        memcpy(s_counts.colours, colours, sizeof(s_counts.colours));
        s_counts.frame++;
        attach(s_counts.obj, &s_countsCallback);
    }

    // The task's destructor: our model goes with it (rules_button.cpp's hook calls this first; the
    // scene group is already gone, so it is deleted as the task deletes its own).
    void taskGone(u8* task)
    {
        if (task && task == s_counts.task) {
            if (s_counts.obj) destroy(s_counts.obj);
            s_counts.obj = NULL;
            s_counts.task = NULL;
        }
#ifndef WII_NATIVE
        if (task && task == s_badge.task) {
            if (s_badge.obj) destroy(s_badge.obj);
            s_badge.obj = NULL;
            s_badge.task = NULL;
            s_badge.badge = 0;
        }
#endif
        if (task && task == s.task && s.obj) {
            destroy(s.obj);
            if (s.tip) destroy(s.tip);
            if (s.tags) destroy(s.tags);
            s.obj = NULL;
            s.tip = NULL;
            s.tags = NULL;
            for (int i = 0; i < 4; i++) s_hands[i].scn = NULL;
            s.task = NULL;
            s.on = false;
            s.hidden = false;
        }
    }
}
