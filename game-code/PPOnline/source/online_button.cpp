// The top page's ONLINE button (online_button.h).
//
// Its picture is the menu's own textures (sora_menu_main's MenMainIcon0003_TopN, the third of
// muProcTop's buttons, page+0x64C, bound to the menu archive's MenMainFrTop*): the disc, the Wi-Fi
// arcs (MenMainFrTop06 and 06_01, I4) and the label (MenMainFrTop15: P+'s PLAY ONLINE, RGB5A3
// 127x96). The label is drawn again where the menu loaded it, as netmenu.cpp draws WITH FRIENDS
// and WITH ANYONE: the emblem (online_button_art.h) at its top and BRAWL ONLINE over its lower
// part, white with a black rim; the arcs are cleared. The menu loads its archive again after a
// match (often at the same place), so a mark in the label's first texel (clear, with colour bits
// no picture has there) says whether the picture is still ours. Combo Mode's label is IA4 (grey
// with alpha): the emblem goes there in greys. A label of another format is left as it is.
#include <OS/OSCache.h>
#include <string.h>

#include "labels.h"
#include "online_button.h"
#include "online_button_art.h"

extern "C" {
    // For tests: times the label was drawn, its format, width and height (0 none found).
    struct OnlineButtonDebug {
        u32 drawn;
        u32 format;
        u32 w, h;
    };
    OnlineButtonDebug g_onlineButton __attribute__((used));
}

namespace OnlineButton {

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x94000000); }

    static const int ONLINE = 2;           // muProcTop's buttons: VERSUS, SOLO, ONLINE, VAULT, OPTIONS, DATA
    static const u16 MARK = 0x0ABC;        // the label's first texel once ours (RGB5A3: alpha 0)
    static const u8 MARK_IA4 = 0x0A;       // (IA4: alpha 0)
    static const u32 RGB5A3 = 5, IA4 = 2;
    static const int RIM = 3;

    static const char* modelName(u8* mdl)
    {
        if (!isPtr((u32)mdl) || *(u32*)mdl != 0x4D444C30 /* MDL0 */) return NULL;
        u32 sections = *(u32*)(mdl + 8) >= 10 ? 14 : 11;
        return (const char*)(mdl + *(s32*)(mdl + 0x10 + 4 * sections));
    }

    // An RGB5A3 texel of a w-wide image (4x4 tiles).
    static u16& texel(u8* data, int w, int x, int y)
    {
        int bpr = (w + 3) / 4;
        return ((u16*)data)[(u32)((y >> 2) * bpr + (x >> 2)) * 16 + (y & 3) * 4 + (x & 3)];
    }

    // An IA4 texel of a w-wide image (8x4 tiles, a byte {alpha 4, intensity 4}).
    static u8& texelIA4(u8* data, int w, int x, int y)
    {
        int bpr = (w + 7) / 8;
        return data[(u32)((y >> 2) * bpr + (x >> 3)) * 32 + (y & 3) * 8 + (x & 7)];
    }

    // An RGB5A3 texel as IA4: its grey (the channels' weighted sum) and its alpha.
    static u8 toIA4(u16 c)
    {
        int r, g, b, a;
        if (c & 0x8000) {
            r = (c >> 10) & 31; g = (c >> 5) & 31; b = c & 31;
            r = r * 255 / 31; g = g * 255 / 31; b = b * 255 / 31;
            a = 255;
        } else {
            a = ((c >> 12) & 7) * 255 / 7;
            r = ((c >> 8) & 15) * 17; g = ((c >> 4) & 15) * 17; b = (c & 15) * 17;
        }
        int i = (r * 77 + g * 150 + b * 29) >> 8;
        return (u8)(((a >> 4) << 4) | (i >> 4));
    }

    static bool marked(u8* tex, u32 fmt, int w)
    {
        u8* data = tex + *(u32*)(tex + 0x10);
        return fmt == IA4 ? texelIA4(data, w, 0, 0) == MARK_IA4 : texel(data, w, 0, 0) == MARK;
    }

    static void drawLabel(u8* tex, u32 fmt)
    {
        int w = *(u16*)(tex + 0x1C), h = *(u16*)(tex + 0x1E);
        u8* data = tex + *(u32*)(tex + 0x10);
        u32 bytes = fmt == IA4 ? (u32)(((w + 7) / 8) * ((h + 3) / 4) * 32) : (u32)(((w + 3) / 4) * ((h + 3) / 4) * 32);
        memset(data, 0, bytes);
        using namespace OnlineButtonArt;
        // the emblem at the top, across the middle (cut where the label is smaller)
        int ex = (w - EMBLEM_W) / 2;
        for (int y = 0; y < EMBLEM_H && y < h; y++) {
            for (int x = 0; x < EMBLEM_W; x++) {
                int X = ex + x;
                if (X < 0 || X >= w) continue;
                u16 c = EMBLEM[y * EMBLEM_W + x];
                if (fmt == IA4) texelIA4(data, w, X, y) = toIA4(c);
                else texel(data, w, X, y) = c;
            }
        }
        DCFlushRange(data, bytes);
        // BRAWL ONLINE over its lower part (the game's bold font, as the menu's own words)
        Labels::renderOver(tex, "BRAWL\nONLINE", RIM, h * 56 / 100, w - RIM, h - 1, RIM);
        if (fmt == IA4) texelIA4(data, w, 0, 0) = MARK_IA4;
        else texel(data, w, 0, 0) = MARK;
        DCFlushRange(data, bytes);
        g_onlineButton.drawn++;
    }

    // An I4 texture's picture cleared (each frame: a reloaded menu has it again).
    static void clear(u8* tex)
    {
        if (!tex || *(u32*)(tex + 0x20) != 0 /* I4 */) return;
        int w = *(u16*)(tex + 0x1C), h = *(u16*)(tex + 0x1E);
        u8* data = tex + *(u32*)(tex + 0x10);
        u32 bytes = (u32)(((w + 7) / 8) * ((h + 7) / 8) * 32);
        if (bytes > 0x4000) return;
        for (u32 i = 0; i < bytes; i++) {
            if (data[i]) {
                memset(data, 0, bytes);
                DCFlushRange(data, bytes);
                return;
            }
        }
    }

    void tick(u8* page)
    {
        u8** objs = isPtr((u32)page) ? *(u8***)(page + 0x64C) : NULL;
        u8* obj = isPtr((u32)objs) ? objs[ONLINE] : NULL;
        u8* mdl = isPtr((u32)obj) ? *(u8**)(obj + 8) : NULL;
        const char* name = modelName(mdl);
        if (!name || strcmp(name, "MenMainIcon0003_TopN") != 0) return;
        u8* label = Labels::boundTexture(mdl, "MenMainFrTop15");
        if (!label) return;
        g_onlineButton.format = *(u32*)(label + 0x20);
        g_onlineButton.w = *(u16*)(label + 0x1C);
        g_onlineButton.h = *(u16*)(label + 0x1E);
        const u32 fmt = g_onlineButton.format;
        if ((fmt != RGB5A3 && fmt != IA4) || g_onlineButton.w < 64 || g_onlineButton.h < 48) return;
        if (!marked(label, fmt, (int)g_onlineButton.w)) drawLabel(label, fmt);
        clear(Labels::boundTexture(mdl, "MenMainFrTop06"));
        clear(Labels::boundTexture(mdl, "MenMainFrTop06_01"));
    }
}
