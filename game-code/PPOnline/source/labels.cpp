// Labels drawn with the game's own font into the game's own textures (docs/design/rooms.md #2:
// "Labels are textures rendered from the game's own font ... No AI art").
//
// The font is Brawl's bold 32-pixel font (an RFNT, "RFNU" once loaded, in the MeleeFont heap: 32x32 cells, I4 glyph
// sheets, the heavy face of the character select's name plates), found once by scanning that
// heap. A label is laid out like the game's own button labels (rooms.md, the RE notes in
// docs/game-code.md): one or two lines, as large as the box allows, squeezed sideways (down to
// 0.6) before it is made smaller; each glyph is sampled bilinearly from its sheet into a coverage
// mask the size of the texture, the mask is grown by a round brush for the rim, and the result
// is written into the texture's own pixels in its own format and tiling:
//   RGB5A3 (the WITH FRIENDS buttons' labels MenMainWifi21/22/23): black letters, a white rim,
//          transparent elsewhere, as the game's labels are drawn;
//   I4     (the character select's "Seeking" MenSelchrWifi03): white letters (intensity is
//          colour and alpha there);
//   CMPR   (the panel states' "Selecting Character..." WifiInfWait05_0): white letters, a dark
//          rim, transparent elsewhere, in CMPR's 3-colour mode (black, white, grey, clear).
// Drawing allocates nothing for long: two masks from the Network heap, freed at once. The texture
// copies the menus keep come from copyBlock and are freed before fighters load (bug #75).
#include <OS/OSCache.h>
#include <OS/OSError.h>
#include <gf/gf_heap_manager.h>
#include <gf/gf_memory_pool.h>
#include <memory.h>
#include <string.h>
#include "font_cmap.h"
#include "other_fonts.h"
#include "labels.h"
#include "online.h"
#include "ppom.h"

namespace Labels {

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x94000000); }

    struct Font {
        u8* rfnt;
        u8* finf;
        u8* sheets;        // sheet images
        u32 sheetSize;
        u16 sheetNum, sheetFmt, rows, lines, sheetW, sheetH;
        u8 cellW, cellH;
        u16 alt;           // the glyph for unknown characters
        u32 cwdh, cmap;    // first CWDH / CMAP blocks (absolute)
        u8 baseline;       // the baseline, texels from a cell's top
    };
    static Font s_font;
    static Font s_regular;   // the heap's first font (Brawl's regular one; the bold one where it has no other)
    static bool s_fontTried = false;

    // g_HeapInfos (0x80494958): {name, pool, size, arena} x 0x48; MeleeFont is heap 0x30.
    // Brawl loads two fonts there, its regular one (20x24 cells) and then its bold 32-pixel one.
    // A build may load another second font: REX's MeleeFont heap is smaller (0.33 MB, P+'s 0.45),
    // and its second font has 20x24 cells too. The renderer works from any I4 font's own cells,
    // so: the bold 32-pixel font where there is one (P+ and its mods), else the heap's last font.
    static bool findFont()
    {
        if (s_font.rfnt) return true;
        u32* info = (u32*)(0x80494958 + 16 * 0x30);
        u32 start = info[1], size = info[2];
        if (!isPtr(start) || size < 0x100 || size > 0x200000) return false;
        Font last;
        last.rfnt = NULL;
        for (u32 a = start; a + 0x60 < start + size; a += 4) {
            u32 magic = *(u32*)a;   // RFNU once the game has loaded it (RFNT on disc)
            if ((magic != 0x52464E55 && magic != 0x52464E54) || *(u16*)(a + 4) != 0xFEFF) continue;
            u8* finf = (u8*)a + 0x10;
            if (*(u32*)finf != 0x46494E46 /* FINF */) continue;
            u32 glyph = *(u32*)(finf + 0x10);
            if (!isPtr(glyph)) continue;
            u8* tglp = (u8*)(glyph - 8);
            if (*(u32*)tglp != 0x54474C50 /* TGLP */) continue;
            // I4 sheets (the bold 32-pixel font: 32x32 cells)
            if (*(u16*)(tglp + 0x12) != 0 || tglp[8] < 8 || tglp[9] < 8) continue;
            Font f;
            f.rfnt = (u8*)a;
            f.finf = finf;
            f.cellW = tglp[8];
            f.cellH = tglp[9];
            f.sheetSize = *(u32*)(tglp + 0xC);
            f.sheetNum = *(u16*)(tglp + 0x10);
            f.sheetFmt = *(u16*)(tglp + 0x12);
            f.rows = *(u16*)(tglp + 0x14);
            f.lines = *(u16*)(tglp + 0x16);
            f.sheetW = *(u16*)(tglp + 0x18);
            f.sheetH = *(u16*)(tglp + 0x1A);
            f.sheets = *(u8**)(tglp + 0x1C);
            f.alt = *(u16*)(finf + 0xA);
            f.cwdh = *(u32*)(finf + 0x14);
            f.cmap = *(u32*)(finf + 0x18);
            f.baseline = tglp[0xA];
            if (!isPtr((u32)f.sheets) || !isPtr(f.cwdh) || !isPtr(f.cmap) || !f.rows || !f.lines) continue;
            if (!s_regular.rfnt) s_regular = f;
            // (a plugin not built for a build with other fonts takes the bold 32-pixel one alone)
            if (!OtherFonts::ANY_CELL && (f.cellW != 32 || f.cellH != 32)) continue;
            last = f;
            if (f.cellW == 32 && f.cellH == 32) break;
        }
        if (!last.rfnt) return false;
        s_font = last;
        if (!s_regular.rfnt) s_regular = last;
        return true;
    }

    // The glyph for `code` in the font's code maps, or 0xFFFF (a table map's 0xFFFF: none).
    static int findGlyph(u16 code, const Font& font = s_font)
    {
        const int g = FontCmap::index(font.cmap, code);
        return g >= 0 ? g : 0xFFFF;
    }

    // A character the font lacks (font_hira has no _ # $ ( ) ...) as the game now draws it
    // (Text::fallbackChar, online.cpp), else the font's glyph for unknown characters (a white cell).
    static int glyphIndex(u16 code, const Font& font = s_font)
    {
        int g = findGlyph(code, font);
        for (int k = 0; g == 0xFFFF && k < 2; k++) {
            const u16 f = Text::fallbackChar(code, k);
            if (f) g = findGlyph(f, font);
        }
        return g == 0xFFFF ? font.alt : g;
    }

    struct Width {
        s8 left;
        u8 glyph;
        s8 advance;
    };

    static Width glyphWidth(int idx, const Font& font = s_font)
    {
        u32 p = font.cwdh;
        for (int guard = 0; isPtr(p) && guard < 64; guard++) {
            u8* b = (u8*)p;
            u16 lo = *(u16*)b, hi = *(u16*)(b + 2);
            if (idx >= lo && idx <= hi) {
                u8* e = b + 8 + 3 * (idx - lo);
                Width w = {(s8)e[0], e[1], (s8)e[2]};
                return w;
            }
            p = *(u32*)(b + 4);
        }
        Width w = {(s8)font.finf[0xC], font.finf[0xD], (s8)font.finf[0xE]};
        return w;
    }

    bool glyph(int which, u16 code, Glyph* out)
    {
        if (!findFont()) return false;
        const Font& f = which == FONT_REGULAR ? s_regular : s_font;
        int g = glyphIndex(code, f);
        int perSheet = f.rows * f.lines;
        if (g < 0 || g >= perSheet * f.sheetNum) return false;
        int sheet = g / perSheet, cell = g % perSheet;
        Width w = glyphWidth(g, f);
        out->sheet = f.sheets + sheet * f.sheetSize;
        out->sheetW = f.sheetW;
        out->sheetH = f.sheetH;
        out->x = (u16)((cell % f.rows) * (f.cellW + 1));
        out->y = (u16)((cell / f.rows) * (f.cellH + 1));
        out->cellH = f.cellH;
        out->baseline = f.baseline;
        out->left = w.left;
        out->width = w.glyph;
        out->advance = w.advance;
        return true;
    }

    // An I4 sheet's texel (0-255) at (x, y): 8x8 blocks, two texels a byte, high nibble first.
    static int texel(int sheet, int x, int y)
    {
        if (x < 0 || y < 0 || x >= s_font.sheetW || y >= s_font.sheetH) return 0;
        const u8* d = s_font.sheets + sheet * s_font.sheetSize;
        u32 off = ((y >> 3) * (s_font.sheetW >> 3) + (x >> 3)) * 32 + (y & 7) * 4 + ((x & 7) >> 1);
        u8 v = d[off];
        return (x & 1) ? (v & 15) * 17 : (v >> 4) * 17;
    }

    static const int TRACK = -1;   // tighter than the font's own advance, as the game's labels
    static const int LINE_GAP = 2;
    static const int MAX_LINES = 2;
    static const int MAX_CHARS = 24;

    // Draw the coverage of `text` (lines split at '\n') into mask[w*h], fitted into the box.
    static void layout(u8* mask, int w, int h, const char* text, int bx0, int by0, int bx1, int by1)
    {
        int nl = 1;
        int idx[MAX_LINES][MAX_CHARS];
        Width wd[MAX_LINES][MAX_CHARS];
        int len[MAX_LINES] = {0, 0};
        int width[MAX_LINES] = {0, 0};
        for (int i = 0; text[i];) {
            u16 ch = PPOM::utf8Next(text, &i);   // (UTF-8: a ruleset's name may have kana)
            if (ch == '\n') {
                if (nl < MAX_LINES) nl++;
                continue;
            }
            int l = nl - 1;
            if (len[l] >= MAX_CHARS) continue;
            int g = glyphIndex(ch);
            idx[l][len[l]] = g;
            wd[l][len[l]] = glyphWidth(g);
            width[l] += wd[l][len[l]].advance + (len[l] ? TRACK : 0);
            len[l]++;
        }
        int maxW = 1;
        for (int l = 0; l < nl; l++) {
            if (width[l] > maxW) maxW = width[l];
        }
        float bw = (float)(bx1 - bx0), bh = (float)(by1 - by0);
        float th = (float)(s_font.cellH * nl + LINE_GAP * (nl - 1));
        float sy = bh / th, sx = sy;
        if (maxW * sx > bw) {
            sx = bw / maxW;
            if (sx < sy * 0.6f) {
                sx = sy * 0.6f;
                if (maxW * sx > bw) {
                    sy *= bw / (maxW * sx);
                    sx = bw / maxW;
                }
            }
        }
        float top = by0 + (bh - th * sy) * 0.5f;
        int perSheet = s_font.rows * s_font.lines;
        for (int l = 0; l < nl; l++) {
            float lx = bx0 + (bw - width[l] * sx) * 0.5f;
            float ly = top + l * (s_font.cellH + LINE_GAP) * sy;
            float pen = 0;
            for (int i = 0; i < len[l]; i++) {
                int g = idx[l][i];
                int sheet = g / perSheet, cell = g % perSheet;
                int cx = (cell % s_font.rows) * (s_font.cellW + 1);
                int cy = (cell / s_font.rows) * (s_font.cellH + 1);
                const Width& gw = wd[l][i];
                float gx0 = lx + (pen + gw.left) * sx;
                int X0 = (int)gx0 - 1, X1 = (int)(gx0 + gw.glyph * sx) + 2;
                int Y0 = (int)ly - 1, Y1 = (int)(ly + s_font.cellH * sy) + 2;
                for (int Y = Y0; Y < Y1; Y++) {
                    if (Y < 0 || Y >= h) continue;
                    float v = (Y + 0.5f - ly) / sy - 0.5f;
                    int iv = (int)(v + 8.0f) - 8;
                    float dv = v - iv;
                    for (int X = X0; X < X1; X++) {
                        if (X < 0 || X >= w) continue;
                        float u = (X + 0.5f - gx0) / sx - 0.5f;
                        int iu = (int)(u + 8.0f) - 8;
                        float du = u - iu;
                        int t00 = 0, t10 = 0, t01 = 0, t11 = 0;
                        if (iu >= 0 && iu < gw.glyph && iv >= 0 && iv < s_font.cellH) t00 = texel(sheet, cx + iu, cy + iv);
                        if (iu + 1 < gw.glyph && iu + 1 >= 0 && iv >= 0 && iv < s_font.cellH) t10 = texel(sheet, cx + iu + 1, cy + iv);
                        if (iu >= 0 && iu < gw.glyph && iv + 1 < s_font.cellH && iv + 1 >= 0) t01 = texel(sheet, cx + iu, cy + iv + 1);
                        if (iu + 1 < gw.glyph && iu + 1 >= 0 && iv + 1 < s_font.cellH && iv + 1 >= 0) t11 = texel(sheet, cx + iu + 1, cy + iv + 1);
                        float s = t00 * (1 - du) * (1 - dv) + t10 * du * (1 - dv) + t01 * (1 - du) * dv + t11 * du * dv;
                        int c = (int)s;
                        if (c > 255) c = 255;
                        u8& m = mask[Y * w + X];
                        if (c > m) m = (u8)c;
                    }
                }
                pen += gw.advance + TRACK;
            }
        }
    }

    // The rim: the mask grown by a round brush of radius `r` (pixels).
    static void grow(const u8* in, u8* out, int w, int h, int r)
    {
        int r2 = (r * 2 + 1) * (r * 2 + 1);   // (r + 0.5)^2 * 4
        for (int y = 0; y < h; y++) {
            for (int x = 0; x < w; x++) {
                int m = 0;
                for (int dy = -r; dy <= r; dy++) {
                    int yy = y + dy;
                    if (yy < 0 || yy >= h) continue;
                    for (int dx = -r; dx <= r; dx++) {
                        if (4 * (dx * dx + dy * dy) > r2) continue;
                        int xx = x + dx;
                        if (xx < 0 || xx >= w) continue;
                        int v = in[yy * w + xx];
                        if (v > m) m = v;
                    }
                }
                out[y * w + x] = (u8)m;
            }
        }
    }

    static bool renderImpl(u8* tex0, const char* text, int x0, int y0, int x1, int y1, int rim, int boxOnly,
                           bool pixel, bool darkIA4 = false, bool over = false);

    static int clampi(int v, int lo, int hi) { return v < lo ? lo : v > hi ? hi : v; }

    // A mask over part of the texture (x0, y0, w, h in texels); 0 outside it.
    struct Mask {
        const u8* m;
        int x0, y0, w, h;
        int at(int x, int y) const
        {
            x -= x0;
            y -= y0;
            return x >= 0 && y >= 0 && x < w && y < h ? m[y * w + x] : 0;
        }
    };

    bool render(u8* tex0, const char* text, int x0, int y0, int x1, int y1, int rim, bool darkIA4)
    {
        return renderImpl(tex0, text, x0, y0, x1, y1, rim, 0, false, darkIA4);
    }

    bool renderCells(u8* tex0, const char* text, int cellW)
    {
        const int w = *(u16*)(tex0 + 0x1C), h = *(u16*)(tex0 + 0x1E);
        if (!render(tex0, text, 3, 2, cellW - 3, h - 2, 0)) return false;
        u8* img = tex0 + 0x40;
        const int bpr = (w + 7) / 8, rows = (h + 7) / 8, cell = cellW / 8;   // I4: blocks of 8x8
        for (int by = 0; by < rows; by++) {
            for (int c = 1; (c + 1) * cell <= bpr; c++) {
                memcpy(img + (by * bpr + c * cell) * 32, img + by * bpr * 32, cell * 32);
            }
        }
        DCFlushRange(tex0, textureSize(tex0));
        return true;
    }

    bool renderInBox(u8* tex0, const char* text, int x0, int y0, int x1, int y1, int rim, bool pixel)
    {
        return renderImpl(tex0, text, x0, y0, x1, y1, rim, 1, pixel);
    }

    bool renderOver(u8* tex0, const char* text, int x0, int y0, int x1, int y1, int rim)
    {
        u32 fmt = *(u32*)(tex0 + 0x20);
        return (fmt == 5 || fmt == 2) && renderImpl(tex0, text, x0, y0, x1, y1, rim, 0, false, false, true);
    }


    // ---- Icons (iconImage: the room's bar, room_bar.cpp) ---------------------------------------
    // Each icon is a list of shapes in quarter texels, drawn in order into its width x 16 texels
    // (added, or cut out: a cut becomes the black outline where it is narrow), 4x4 samples a texel.
    // Shapes are the ones a 16-pixel icon is made of: boxes, discs, thick lines (segments with
    // round ends) and convex four-sided shapes (corners clockwise on screen).
    enum { SH_BOX, SH_DISC, SH_SEG, SH_QUAD, SH_CUT = 0x10 };
    struct Shape {
        u8 kind;
        s8 v[8];
    };
    static const int ICON_H = 16;
    // (box x0 y0 x1 y1, disc cx cy r, segment x0 y0 x1 y1 r, quad x0 y0 .. x3 y3)
    static const Shape SH_LOCK[] = {   // a closed padlock: the shackle, the body, its keyhole
        {SH_DISC, {32, 24, 20}}, {SH_DISC | SH_CUT, {32, 24, 12}}, {SH_BOX | SH_CUT, {0, 24, 80, 64}},
        {SH_BOX, {12, 24, 20, 34}}, {SH_BOX, {44, 24, 52, 34}},
        {SH_BOX, {8, 30, 56, 60}}, {SH_DISC | SH_CUT, {32, 40, 5}}, {SH_BOX | SH_CUT, {30, 40, 34, 52}},
    };
    static const Shape SH_UNLOCK[] = {   // an open one: the shackle up and out on the right
        {SH_DISC, {44, 16, 17}}, {SH_DISC | SH_CUT, {44, 16, 9}}, {SH_BOX | SH_CUT, {0, 16, 80, 64}},
        {SH_BOX, {27, 16, 35, 34}}, {SH_BOX, {53, 16, 61, 22}},
        {SH_BOX, {0, 30, 48, 60}}, {SH_DISC | SH_CUT, {24, 40, 5}}, {SH_BOX | SH_CUT, {22, 40, 26, 52}},
    };
    static const Shape SH_FRIENDS[] = {   // two people, one in front of the other
        {SH_DISC, {50, 16, 9}}, {SH_DISC, {52, 60, 19}},
        {SH_DISC | SH_CUT, {26, 22, 14}}, {SH_DISC | SH_CUT, {26, 66, 27}},
        {SH_DISC, {26, 22, 10}}, {SH_DISC, {26, 66, 23}}, {SH_BOX | SH_CUT, {0, 62, 80, 80}},
    };
    static const Shape SH_MAIL[] = {   // an envelope and its flap
        {SH_BOX, {2, 12, 62, 54}}, {SH_SEG | SH_CUT, {6, 18, 32, 36, 3}}, {SH_SEG | SH_CUT, {32, 36, 58, 18, 3}},
    };
    static const Shape SH_CHAIR[] = {   // a chair seen from 45 degrees, facing left: its back, the seat, three legs
        {SH_QUAD, {34, 1, 60, 8, 60, 37, 34, 30}},                                    // the back
        {SH_QUAD, {4, 36, 34, 29, 60, 36, 30, 43}},                                   // the seat
        {SH_QUAD, {30, 43, 60, 36, 60, 41, 30, 48}}, {SH_QUAD, {4, 36, 30, 43, 30, 48, 4, 41}},
        {SH_BOX, {55, 40, 60, 62}}, {SH_BOX, {28, 46, 33, 64}}, {SH_BOX, {4, 40, 9, 60}},
        {SH_SEG | SH_CUT, {55, 34, 34, 29, 2}},                                      // back from seat
    };
    static const Shape SH_SEATED[] = {   // someone sitting on that chair: head, back, thighs, shins
        {SH_QUAD, {34, 1, 60, 8, 60, 37, 34, 30}},
        {SH_QUAD, {4, 36, 34, 29, 60, 36, 30, 43}},
        {SH_QUAD, {30, 43, 60, 36, 60, 41, 30, 48}}, {SH_QUAD, {4, 36, 30, 43, 30, 48, 4, 41}},
        {SH_BOX, {55, 40, 60, 62}}, {SH_BOX, {28, 46, 33, 64}}, {SH_BOX, {4, 40, 9, 60}},
        {SH_SEG | SH_CUT, {55, 34, 34, 29, 2}},
        {SH_DISC | SH_CUT, {22, 8, 12}}, {SH_SEG | SH_CUT, {23, 19, 25, 32, 9}},
        {SH_SEG | SH_CUT, {25, 32, 9, 34, 9}}, {SH_SEG | SH_CUT, {9, 34, 6, 58, 9}},
        {SH_DISC, {22, 8, 7}}, {SH_SEG, {23, 19, 25, 32, 4}}, {SH_SEG, {25, 32, 9, 34, 4}},
        {SH_SEG, {9, 34, 6, 58, 4}},
    };
    static const Shape SH_BOOK[] = {   // an open book
        {SH_QUAD, {2, 12, 30, 16, 30, 56, 2, 52}}, {SH_QUAD, {34, 16, 62, 12, 62, 52, 34, 56}},
    };
    struct IconDef {
        const Shape* shapes;
        u8 count;
        u8 width;   // texels
    };
#define ICON(a, w) {a, (u8)(sizeof(a) / sizeof(a[0])), w}
    static const IconDef ICON_DEFS[ICON_COUNT] = {
        ICON(SH_LOCK, 16), ICON(SH_UNLOCK, 16), ICON(SH_FRIENDS, 20), ICON(SH_MAIL, 16),
        ICON(SH_CHAIR, 16), ICON(SH_SEATED, 16), ICON(SH_BOOK, 16),
    };
#undef ICON

    // Is the point (eighths of a texel) in the shape (quarter texels)?
    static bool inShape(const Shape& s, int x, int y)
    {
        const s8* v = s.v;
        switch (s.kind & 0x0F) {
            case SH_BOX: return x >= v[0] * 2 && x < v[2] * 2 && y >= v[1] * 2 && y < v[3] * 2;
            case SH_DISC: {
                int dx = x - v[0] * 2, dy = y - v[1] * 2, r = v[2] * 2;
                return dx * dx + dy * dy < r * r;
            }
            case SH_SEG: {
                float x0 = v[0] * 2, y0 = v[1] * 2, dx = v[2] * 2 - x0, dy = v[3] * 2 - y0, r = v[4] * 2;
                float len = dx * dx + dy * dy, t = len > 0 ? ((x - x0) * dx + (y - y0) * dy) / len : 0;
                t = t < 0 ? 0 : t > 1 ? 1 : t;
                float ex = x - x0 - t * dx, ey = y - y0 - t * dy;
                return ex * ex + ey * ey < r * r;
            }
            default: {   // SH_QUAD
                for (int i = 0; i < 4; i++) {
                    int ax = v[2 * i] * 2, ay = v[2 * i + 1] * 2, bx = v[(2 * i + 2) & 7] * 2, by = v[(2 * i + 3) & 7] * 2;
                    if ((bx - ax) * (y - ay) - (by - ay) * (x - ax) < 0) return false;
                }
                return true;
            }
        }
    }


    // Pixel letters for a word the font cannot fit (the room's RANDOM in 40 texels: its O and M
    // ran together): 11 rows, bit 7 the leftmost texel, 2-texel strokes as the game's own labels.
    struct PixelGlyph {
        char c;
        u8 width;
        u8 rows[11];
    };
    static const PixelGlyph PIXEL_GLYPHS[] = {
        {'R', 6, {0xF8, 0xFC, 0xCC, 0xCC, 0xFC, 0xF8, 0xD8, 0xD8, 0xCC, 0xCC, 0xCC}},
        {'A', 6, {0x78, 0xFC, 0xCC, 0xCC, 0xCC, 0xFC, 0xFC, 0xCC, 0xCC, 0xCC, 0xCC}},
        {'N', 6, {0xCC, 0xEC, 0xEC, 0xFC, 0xFC, 0xDC, 0xDC, 0xCC, 0xCC, 0xCC, 0xCC}},
        {'D', 5, {0xF0, 0xF8, 0xD8, 0xD8, 0xD8, 0xD8, 0xD8, 0xD8, 0xD8, 0xF8, 0xF0}},
        {'O', 5, {0x70, 0xF8, 0xD8, 0xD8, 0xD8, 0xD8, 0xD8, 0xD8, 0xD8, 0xF8, 0x70}},
        {'M', 7, {0xC6, 0xEE, 0xFE, 0xD6, 0xD6, 0xC6, 0xC6, 0xC6, 0xC6, 0xC6, 0xC6}},
    };

    static const PixelGlyph* pixelGlyph(char c)
    {
        for (u32 i = 0; i < sizeof(PIXEL_GLYPHS) / sizeof(PIXEL_GLYPHS[0]); i++)
            if (PIXEL_GLYPHS[i].c == c) return &PIXEL_GLYPHS[i];
        return NULL;
    }

    // `text` in pixel letters, a texel between two, centred in the box, into mask[w*h]; false if a
    // letter has none or the word does not fit.
    static bool pixelLayout(u8* mask, int w, int h, const char* text, int bx0, int by0, int bx1, int by1)
    {
        int width = 0, n = 0;
        for (const char* p = text; *p; p++, n++) {
            const PixelGlyph* g = pixelGlyph(*p);
            if (!g) return false;
            width += g->width + (n ? 1 : 0);
        }
        if (!n || width > bx1 - bx0 || 11 > by1 - by0) return false;
        int x = bx0 + (bx1 - bx0 - width) / 2, top = by0 + (by1 - by0 - 11 + 1) / 2;
        for (const char* p = text; *p; p++) {
            const PixelGlyph* g = pixelGlyph(*p);
            for (int r = 0; r < 11; r++) {
                for (int c = 0; c < g->width; c++) {
                    int X = x + c, Y = top + r;
                    if ((g->rows[r] & (0x80 >> c)) && X >= 0 && X < w && Y >= 0 && Y < h) mask[Y * w + X] = 255;
                }
            }
            x += g->width + 1;
        }
        return true;
    }

    // The 0-255 brightness of an RGB565 colour.
    static int luma565(u16 c)
    {
        int r = (c >> 11) * 255 / 31, g = ((c >> 5) & 63) * 255 / 63, b = (c & 31) * 255 / 31;
        return (r * 2 + g * 5 + b) / 8;
    }

    // A CMPR 4x4 sub-block (c0, c1, 2-bit indices) with its bright texels set to its darkest
    // colour: the rest of the game's own word next to renderInBox's box (the button's border
    // there is dark, its letters white).
    static void darkenBright(u8* e)
    {
        u16 c0 = *(u16*)e, c1 = *(u16*)(e + 2);
        int l0 = luma565(c0), l1 = luma565(c1);
        int lum[4] = {l0, l1, (l0 + l1) / 2, -1};   // c0 <= c1: the mix, then clear
        if (c0 > c1) {
            lum[2] = (2 * l0 + l1) / 3;
            lum[3] = (l0 + 2 * l1) / 3;
        }
        u32 dark = 0;
        for (u32 k = 1; k < 4; k++)
            if (lum[k] >= 0 && lum[k] < lum[dark]) dark = k;
        u32 idx = *(u32*)(e + 4), out = 0;
        for (int t = 15; t >= 0; t--) {
            u32 k = (idx >> (2 * t)) & 3;
            out = (out << 2) | (lum[k] > 100 ? dark : k);
        }
        *(u32*)(e + 4) = out;
    }

    static bool renderImpl(u8* tex0, const char* text, int x0, int y0, int x1, int y1, int rim, int boxOnly,
                           bool pixel, bool darkIA4, bool over)
    {
        if (!isPtr((u32)tex0) || *(u32*)tex0 != 0x54455830 /* TEX0 */) return false;
        if (!findFont()) return false;
        int w = *(u16*)(tex0 + 0x1C), h = *(u16*)(tex0 + 0x1E);
        u32 fmt = *(u32*)(tex0 + 0x20);
        u8* data = tex0 + *(u32*)(tex0 + 0x10);
        if (w <= 0 || h <= 0 || w > 1024 || h > 256) return false;   // (P+'s rules values: 800x40 strips)
        if (fmt != 5 && fmt != 0 && fmt != 14 && fmt != 2) return false;
        // Textures are stored in whole blocks (RGB5A3 4x4, IA4 8x4, I4 and CMPR 8x8): a size that
        // is no multiple of the block (the 88x20 "Seeking") has padding blocks at the right and
        // the bottom.
        const int bw = fmt == 5 ? 4 : 8, bh = fmt == 5 || fmt == 2 ? 4 : 8;
        const int bpr = (w + bw - 1) / bw;   // blocks per row
        // The masks cover only the box, with room for the glyphs' edges and the rim: they come
        // from the Network heap, which has about 60 KB free once a match has loaded Brawl's HOME
        // Menu archive into it, and the whole 800x40 strip's took 64000 bytes (prod 2026-10-12:
        // the RULESET line's text was no longer drawn after a game).
        const int pad = rim + 3;
        const int mx0 = clampi(x0 - pad, 0, w), my0 = clampi(y0 - pad, 0, h);
        const int mw = clampi(x1 + pad, 0, w) - mx0, mh = clampi(y1 + pad, 0, h) - my0;
        if (mw <= 0 || mh <= 0) return false;
        u32 n = (u32)(mw * mh);
        u8* buf = (u8*)gfHeapManager::alloc(Heaps::Network, n * 2);
        if (!buf) return false;
        u8* rimBuf = buf + n;
        memset(buf, 0, n);
        if (!pixel) {
            layout(buf, mw, mh, text, x0 - mx0, y0 - my0, x1 - mx0, y1 - my0);
        } else if (!pixelLayout(buf, mw, mh, text, x0 - mx0, y0 - my0, x1 - mx0, y1 - my0)) {
            free(buf);
            return false;
        }
        Mask mask = {buf, mx0, my0, mw, mh}, rimMask = {rimBuf, mx0, my0, mw, mh};
        if (fmt == 5) {
            grow(buf, rimBuf, mw, mh, rim);
            // RGB5A3, 4x4 blocks of u16: opaque 1rrrrrgggggbbbbb, else 0aaarrrrggggbbbb.
            u16* out = (u16*)data;
            for (int y = 0; y < h; y++) {
                for (int x = 0; x < w; x++) {
                    int m = mask.at(x, y), o = rimMask.at(x, y) * 2;
                    if (o > 255) o = 255;
                    if (over) {
                        // White letters with a black rim over what is there (renderOver).
                        if (!m && !o) continue;
                        u16& t = out[(u32)((y >> 2) * bpr + (x >> 2)) * 16 + (y & 3) * 4 + (x & 3)];
                        int r, g, b, a;
                        if (t & 0x8000) {
                            r = ((t >> 10) & 31) * 255 / 31, g = ((t >> 5) & 31) * 255 / 31, b = (t & 31) * 255 / 31, a = 255;
                        } else {
                            a = ((t >> 12) & 7) * 255 / 7, r = ((t >> 8) & 15) * 17, g = ((t >> 4) & 15) * 17, b = (t & 15) * 17;
                        }
                        r = r * (255 - o) / 255, g = g * (255 - o) / 255, b = b * (255 - o) / 255;   // the rim
                        a = a + (255 - a) * o / 255;
                        r += (255 - r) * m / 255, g += (255 - g) * m / 255, b += (255 - b) * m / 255;   // the letters
                        a = a + (255 - a) * m / 255;
                        t = a >= 0xF0 ? (u16)(0x8000 | ((r >> 3) << 10) | ((g >> 3) << 5) | (b >> 3))
                                      : (u16)(((a >> 5) << 12) | ((r >> 4) << 8) | ((g >> 4) << 4) | (b >> 4));
                        continue;
                    }
                    int a = m > o ? m : o;
                    int c = 255 - m;            // black letters on a white rim
                    u16 v;
                    if (a >= 0xF0) {
                        int c5 = c >> 3;
                        v = (u16)(0x8000 | (c5 << 10) | (c5 << 5) | c5);
                    } else {
                        int c4 = c >> 4;
                        v = (u16)(((a >> 5) << 12) | (c4 << 8) | (c4 << 4) | c4);
                    }
                    u32 blk = (u32)((y >> 2) * bpr + (x >> 2));
                    out[blk * 16 + (y & 3) * 4 + (x & 3)] = v;
                }
            }
            DCFlushRange(data, (u32)(bpr * ((h + bh - 1) / bh) * 32));
        } else if (fmt == 14) {
            // CMPR, 8x8 blocks of four 4x4 sub-blocks {u16 c0, u16 c1, u32 2-bit indices}. With
            // c0 = black <= c1 = white the palette is black, white, grey, transparent.
            grow(buf, rimBuf, mw, mh, rim);
            const int bpc = (h + bh - 1) / bh;
            for (int by = 0; by < bpc; by++) {
                for (int bx = 0; bx < bpr; bx++) {
                    u8* blk = data + (by * bpr + bx) * 32;
                    for (int sb = 0; sb < 4; sb++) {
                        int sx = bx * 8 + (sb & 1) * 4, sy = by * 8 + (sb >> 1) * 4;
                        // In a box (a button's own art around it): only the sub-blocks inside it,
                        // white letters on a black outline as Brawl's button labels; the ones
                        // just left and right of it lose the game's own letters.
                        if (boxOnly && (sx < x0 || sy < y0 || sx + 4 > x1 || sy + 4 > y1)) {
                            if (sy >= y0 && sy + 4 <= y1 && (sx + 4 == x0 || sx == x1)) darkenBright(blk + sb * 8);
                            continue;
                        }
                        u32 letter = boxOnly ? 1 : 0, outline = boxOnly ? 0 : 1;
                        u32 idx = 0;
                        for (int yy = 0; yy < 4; yy++) {
                            for (int xx = 0; xx < 4; xx++) {
                                int x = sx + xx, y = sy + yy;
                                u32 k = 3;
                                if (x < w && y < h) {
                                    int m = mask.at(x, y), o = rimMask.at(x, y);
                                    if (m >= 0xA0) k = letter;
                                    else if (m >= 0x50) k = 2;
                                    else if (o >= 0x40 || m >= 0x20) k = outline;
                                }
                                idx = (idx << 2) | k;
                            }
                        }
                        u8* e = blk + sb * 8;
                        *(u16*)e = 0x0000;
                        *(u16*)(e + 2) = 0xFFFF;
                        *(u32*)(e + 4) = idx;
                    }
                }
            }
            DCFlushRange(data, (u32)(bpr * bpc * 32));
        } else if (fmt == 2) {
            // IA4, 8x4 blocks, a texel a byte {alpha 4, intensity 4}: white letters, a black rim
            // (P+'s switch labels, MenMainSwitch11Panel "TOGGLE PAGE"); dark: black letters on a
            // white rim, as RGB5A3's (vanilla Brawl's WITH ANYONE buttons, "Basic Brawl"). In a box
            // (vanilla Brawl's and vBrawl's CSS buttons, MenSelchrWifi00Button11: a dark border
            // around clear texels and the word) only the box is drawn, clear around the letters.
            grow(buf, rimBuf, mw, mh, rim);
            for (int y = 0; y < h; y++) {
                for (int x = 0; x < w; x++) {
                    if (boxOnly && (x < x0 || y < y0 || x >= x1 || y >= y1)) continue;
                    int m = mask.at(x, y), o = rimMask.at(x, y) * 2;
                    if (o > 255) o = 255;
                    int a = m > o ? m : o;
                    int i = a ? m * 255 / a : 0;   // the letter's share of the coverage: white
                    if (darkIA4) i = 255 - m;
                    u32 blk = (u32)((y >> 2) * bpr + (x >> 3));
                    u8& t = data[blk * 32 + (y & 3) * 8 + (x & 7)];
                    if (over) {
                        // (renderOver: the letters over what is there)
                        if (!a) continue;
                        int ea = (t >> 4) * 17 * (255 - a) / 255, ei = (t & 15) * 17;
                        int ra = a + ea;
                        i = ra ? (i * a + ei * ea) / ra : 0;
                        a = ra > 255 ? 255 : ra;
                    }
                    t = (u8)(((a >> 4) << 4) | (i >> 4));
                }
            }
            DCFlushRange(data, (u32)(bpr * ((h + bh - 1) / bh) * 32));
        } else {
            // I4, 8x8 blocks, two texels a byte.
            for (int y = 0; y < h; y++) {
                for (int x = 0; x < w; x += 2) {
                    int a = mask.at(x, y) >> 4, b = x + 1 < w ? mask.at(x + 1, y) >> 4 : 0;
                    u32 blk = (u32)((y >> 3) * bpr + (x >> 3));
                    data[blk * 32 + (y & 7) * 4 + ((x & 7) >> 1)] = (u8)((a << 4) | b);
                }
            }
            DCFlushRange(data, (u32)(bpr * ((h + bh - 1) / bh) * 32));
        }
        free(buf);
        return true;
    }

    int rebindTexture(u8* mdl0, const char* name, u8* tex0)
    {
        if (!isPtr((u32)mdl0) || *(u32*)mdl0 != 0x4D444C30 /* MDL0 */) return 0;
        s32 off = *(s32*)(mdl0 + 0x10 + 9 * 4);
        if (off <= 0) return 0;
        u8* dic = mdl0 + off;
        u32 count = *(u32*)(dic + 4);
        int n = 0;
        for (u32 i = 1; i <= count && i < 256; i++) {
            u8* e = dic + 8 + 16 * i;
            if (strcmp((const char*)(dic + *(s32*)(e + 8)), name) != 0) continue;
            u8* link = dic + *(s32*)(e + 12);
            u32 pairs = *(u32*)link;   // {material, texture info} offsets from the link
            for (u32 k = 0; k < pairs && k < 16; k++) {
                u8* info = link + *(s32*)(link + 8 + 8 * k);
                *(u8**)(info + 8) = tex0;
                n++;
            }
        }
        return n;
    }

    // An I4 texel (0-15) of a w-wide image: 8x8 blocks, two texels a byte, high nibble first.
    static int i4Get(const u8* data, int w, int x, int y)
    {
        int bpr = (w + 7) / 8;
        u8 b = data[((y >> 3) * bpr + (x >> 3)) * 32 + (y & 7) * 4 + ((x & 7) >> 1)];
        return (x & 1) ? (b & 15) : (b >> 4);
    }

    static void i4Set(u8* data, int w, int x, int y, int v)
    {
        int bpr = (w + 7) / 8;
        u8* b = &data[((y >> 3) * bpr + (x >> 3)) * 32 + (y & 7) * 4 + ((x & 7) >> 1)];
        *b = (x & 1) ? (u8)((*b & 0xF0) | v) : (u8)((*b & 0x0F) | (v << 4));
    }

    int iconWidth(int icon) { return icon >= 0 && icon < ICON_COUNT ? ICON_DEFS[icon].width : 0; }

    bool iconImage(u8* image, int icon, int w, int h)
    {
        if (icon < 0 || icon >= ICON_COUNT || (w & 7) || (h & 7)) return false;
        const IconDef& d = ICON_DEFS[icon];
        // As large as fits, centred: `k` texels of the image to one of the icon's.
        float k = (float)w / d.width, kh = (float)h / ICON_H;
        if (kh < k) k = kh;
        float ox = (w - d.width * k) * 0.5f, oy = (h - ICON_H * k) * 0.5f;
        memset(image, 0, (u32)(w * h / 2));
        for (int Y = 0; Y < h; Y++) {
            for (int X = 0; X < w; X++) {
                int n = 0;
                for (int sy = 0; sy < 4; sy++) {
                    for (int sx = 0; sx < 4; sx++) {
                        // (the sample in eighths of the icon's texel, as inShape takes it)
                        int x = (int)(((X + (sx + 0.5f) * 0.25f) - ox) / k * 8.0f);
                        int y = (int)(((Y + (sy + 0.5f) * 0.25f) - oy) / k * 8.0f);
                        bool on = false;
                        for (int i = 0; i < d.count; i++)
                            if (inShape(d.shapes[i], x, y)) on = !(d.shapes[i].kind & SH_CUT);
                        n += on;
                    }
                }
                i4Set(image, w, X, Y, n * 15 / 16);
            }
        }
        return true;
    }

    // An RGB565 colour of hue `h` (0-359), fairly saturated so the letters stay readable.
    static u16 hueColour(int h)
    {
        h %= 360;
        int f = (h % 60) * 255 / 60, lo = 64, hi = 255;
        int up = lo + (hi - lo) * f / 255, down = hi - (hi - lo) * f / 255;
        int r, g, b;
        switch (h / 60) {
            case 0: r = hi; g = up; b = lo; break;
            case 1: r = down; g = hi; b = lo; break;
            case 2: r = lo; g = hi; b = up; break;
            case 3: r = lo; g = down; b = hi; break;
            case 4: r = up; g = lo; b = hi; break;
            default: r = hi; g = lo; b = down; break;
        }
        return (u16)(((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3));
    }

    bool rainbowInBox(u8* tex0, int x0, int y0, int x1, int y1)
    {
        if (!isPtr((u32)tex0) || *(u32*)tex0 != 0x54455830 /* TEX0 */) return false;
        int w = *(u16*)(tex0 + 0x1C), h = *(u16*)(tex0 + 0x1E);
        if (*(u32*)(tex0 + 0x20) != 14 || w <= 0 || h <= 0 || w > 1024 || h > 256 || x1 <= x0) return false;
        u8* data = tex0 + *(u32*)(tex0 + 0x10);
        const int bpr = (w + 7) / 8, bpc = (h + 7) / 8;
        for (int by = 0; by < bpc; by++) {
            for (int bx = 0; bx < bpr; bx++) {
                u8* blk = data + (by * bpr + bx) * 32;
                for (int sb = 0; sb < 4; sb++) {
                    int sx = bx * 8 + (sb & 1) * 4, sy = by * 8 + (sb >> 1) * 4;
                    if (sx < x0 || sy < y0 || sx + 4 > x1 || sy + 4 > y1) continue;
                    // renderInBox's palette: c0 black (the outline), c1 white (the letters), their
                    // mix, clear. Only c1 changes: c0 = 0 <= c1 keeps the 3-colour mode.
                    u8* e = blk + sb * 8;
                    if (*(u16*)e != 0x0000 || *(u16*)(e + 2) != 0xFFFF) continue;
                    u16 c = hueColour((sx + 2 - x0) * 300 / (x1 - x0));
                    *(u16*)(e + 2) = c ? c : 1;
                }
            }
        }
        DCFlushRange(data, (u32)(bpr * bpc * 32));
        return true;
    }

    bool mirroredIcon(u8* dst, const u8* src)
    {
        if (*(u32*)dst != 0x54455830 || *(u32*)src != 0x54455830) return false;
        if (*(u32*)(dst + 0x20) != 0 || *(u32*)(src + 0x20) != 0) return false;   // I4 only
        int dw = *(u16*)(dst + 0x1C), dh = *(u16*)(dst + 0x1E);
        int sw = *(u16*)(src + 0x1C), sh = *(u16*)(src + 0x1E);
        u8* dd = dst + *(u32*)(dst + 0x10);
        const u8* sd = src + *(u32*)(src + 0x10);
        int fw = sw * 2;   // the whole icon: the half and its mirror image
        // Tilted 30 degrees (mouth to the upper left), as the spectator button draws it, and
        // fitted into the texture: the tilted icon's bounding box, scaled, centred.
        const float C = 0.8660254f, S = 0.5f;
        // The drawn texels' extent once tilted (the half-icon has empty margins).
        float scx = fw * 0.5f, scy = sh * 0.5f;
        float minx = 1e9f, maxx = -1e9f, miny = 1e9f, maxy = -1e9f;
        for (int v = 0; v < sh; v++) {
            for (int u = 0; u < fw; u++) {
                if (i4Get(sd, sw, u < sw ? u : fw - 1 - u, v) < 4) continue;
                float ox = u + 0.5f - scx, oy = v + 0.5f - scy;
                float rx = ox * C + oy * S, ry = -ox * S + oy * C;   // forward of the mapping below
                if (rx < minx) minx = rx;
                if (rx > maxx) maxx = rx;
                if (ry < miny) miny = ry;
                if (ry > maxy) maxy = ry;
            }
        }
        if (maxx <= minx || maxy <= miny) return false;
        float scale = (dw - 4) / (maxx - minx);
        if ((dh - 4) / (maxy - miny) < scale) scale = (dh - 4) / (maxy - miny);
        // centre the extent: the texture centre maps to the extent's centre
        float cx = dw * 0.5f - (minx + maxx) * 0.5f * scale, cy = dh * 0.5f - (miny + maxy) * 0.5f * scale;
        u32 bytes = (u32)(((dw + 7) / 8) * ((dh + 7) / 8) * 32);
        memset(dd, 0, bytes);
        for (int y = 0; y < dh; y++) {
            for (int x = 0; x < dw; x++) {
                int sum = 0;
                for (int sub = 0; sub < 4; sub++) {   // 2x2 samples a texel
                    float px = (x + 0.25f + 0.5f * (sub & 1) - cx) / scale;
                    float py = (y + 0.25f + 0.5f * (sub >> 1) - cy) / scale;
                    // rotate back (the icon is turned counterclockwise on screen, y down)
                    float u = px * C - py * S + scx, v = px * S + py * C + scy;
                    int iu = (int)u, iv = (int)v;
                    if (u < 0 || v < 0 || iu >= fw || iv >= sh) continue;
                    int su = iu < sw ? iu : fw - 1 - iu;
                    sum += i4Get(sd, sw, su, iv);
                }
                i4Set(dd, dw, x, y, (sum + 2) / 4);
            }
        }
        // One texel bolder (the icon is drawn small in the circle, as the spiral): a 3x3 max,
        // from a copy of the rows above and the current one.
        u8 rows[3][128];
        for (int y = 0; y < dh && dw <= 128; y++) {
            for (int x = 0; x < dw; x++) {
                rows[0][x] = y > 0 ? rows[1][x] : 0;
                rows[1][x] = (u8)i4Get(dd, dw, x, y);
            }
            for (int x = 0; x < dw; x++) rows[2][x] = y + 1 < dh ? (u8)i4Get(dd, dw, x, y + 1) : 0;
            for (int x = 0; x < dw; x++) {
                int m = 0;
                for (int r = 0; r < 3; r++) {
                    for (int k = x - 1; k <= x + 1; k++) {
                        if (k >= 0 && k < dw && rows[r][k] > m) m = rows[r][k];
                    }
                }
                i4Set(dd, dw, x, y, m);
            }
        }
        DCFlushRange(dd, bytes);
        return true;
    }

    // The TEX0 bound to `name` in a model's materials: MDL0 section 9 (texture links, a ResDic)
    // -> the link's first {material, texture info} pair -> the texture info's bound TEX0 (+8).
    u8* boundTexture(u8* mdl0, const char* name)
    {
        if (!isPtr((u32)mdl0) || *(u32*)mdl0 != 0x4D444C30 /* MDL0 */) return NULL;
        s32 off = *(s32*)(mdl0 + 0x10 + 9 * 4);
        if (off <= 0) return NULL;
        u8* dic = mdl0 + off;
        u32 count = *(u32*)(dic + 4);
        for (u32 i = 1; i <= count && i < 256; i++) {
            u8* e = dic + 8 + 16 * i;
            const char* nm = (const char*)(dic + *(s32*)(e + 8));
            if (strcmp(nm, name) != 0) continue;
            u8* link = dic + *(s32*)(e + 12);
            if (*(u32*)link == 0) return NULL;
            u8* info = link + *(s32*)(link + 8);
            u8* tex = *(u8**)(info + 8);
            return isPtr((u32)tex) && *(u32*)tex == 0x54455830 ? tex : NULL;
        }
        return NULL;
    }
    u32 imageWord(const u8* tex0) { return ((u32)(tex0 + 0x40) & 0x1FFFFFFF) >> 5; }

    // The menus' texture copies (bug #75, docs/game-code.md §2 "Heap budget"). Brawl copies every
    // costume PAC into a block of the Network heap to decompress it (P+'s CompressPAC.asm treats
    // them all as compressed): FitSamus27.pac needs 1,096,170 bytes there. With the copies kept
    // for good (about 94 KB once the game had been online) the block did not fit, the copy went
    // to address 0 and the game froze while it loaded the fighters. So every copy the menus keep
    // comes from here, and releaseCopies frees them all before a scene that loads fighters.
    // They also sit at the bottom of the heap. gfMemoryPool::alloc (0x80025C58) takes a block
    // from the end of the first free block that fits, so the copies sat right under the plugin
    // (at the top) and blocks made after them for good went under the copies: Brawl's
    // muWifiInterfaceTask (4,224 bytes, made once the ONLINE page's pill was), whose block then
    // split the room the freed copies left from the rest (1,048,320 bytes the largest, measured).
    // A spacer over the top of the largest free block while the copy is made puts the copy at
    // its bottom; the spacer is freed at once.
    static void* s_copies[48];
    static int s_numCopies = 0;

    void* coverTop(u32 size)
    {
        gfMemoryPool* pool = (gfMemoryPool*)gfHeapManager::getHeap(Heaps::Network);
        u32 room = pool ? pool->getMaxFreeBlockSize() : 0;
        return room > size + 0x200 ? gfHeapManager::alloc(Heaps::Network, (room - size - 0x100) & ~31u) : NULL;
    }

    static void* allocLow(u32 size)
    {
        void* spacer = coverTop(size);
        void* m = gfHeapManager::alloc(Heaps::Network, size);
        if (spacer) free(spacer);
        return m ? m : gfHeapManager::alloc(Heaps::Network, size);
    }

    u8* copyBlock(u32 size)
    {
        if (s_numCopies >= (int)(sizeof(s_copies) / sizeof(s_copies[0]))) return NULL;
        u8* m = (u8*)allocLow(size + 32);
        if (!m) return NULL;
        s_copies[s_numCopies++] = m;
        return (u8*)(((u32)m + 31) & ~31u);
    }

    bool holdsCopies() { return s_numCopies > 0; }

    // Whether `p` is still one of the Network heap's blocks: gfMemoryPool's blocks from its sentinel
    // (pool +0x20), each {+0 the pool, +4 its size with the 0x20-byte header} (harness/ppharness
    // brawl.py, test_plugin_pool.py). Vanilla Brawl's scMemoryChange makes the menus' heaps again,
    // the Network heap with them (vBrawl V4: same place, new blocks) before releaseMenuCopies runs
    // on that scene's first frame, so the copies are gone with it and their "headers" are whatever
    // the new blocks put there. Freeing one then read a header that isn't one: "gfPoolFree Error"
    // twice on Dolphin, a wild read through it that ended EmissaryRecomp. P+'s Memory.asm keeps the
    // Network heap across scenes, so there every copy is still a block.
    static bool isNetworkBlock(void* p)
    {
        const HeapInfo& info = g_HeapInfos[Heaps::Network];
        u32 start = (u32)info.m_memoryPool, end = start + info.m_size;
        u32 want = (u32)p - 0x20;
        if (!isPtr(start) || !isPtr(end - 4) || want < start || want >= end) return false;
        u32 a = *(u32*)(start + 0x20);
        if (a < start || a + 0x20 > end) return false;
        if (*(u32*)(a + 4) == 0) a += 0x20;
        for (int n = 0; n < 4096 && a + 8 <= end && *(u32*)a == start; n++) {
            if (a == want) return true;
            u32 size = *(u32*)(a + 4);
            if (size < 0x20 || size > end - a) return false;
            a += size;
        }
        return false;
    }

    void releaseCopies()
    {
        for (int i = 0; i < s_numCopies; i++) {
            if (isNetworkBlock(s_copies[i])) {
                free(s_copies[i]);
            } else {
                OSReport("[PPOnline] menu copy %08x: the Network heap was made again, not freed\n", (u32)s_copies[i]);
            }
        }
        s_numCopies = 0;
    }

    u32 textureSize(const u8* tex0)
    {
        u32 fmt = *(u32*)(tex0 + 0x20);
        if (*(u32*)(tex0 + 0x10) != 0x40 || (fmt != 0 && fmt != 2)) return 0;   // I4, IA4
        int w = *(u16*)(tex0 + 0x1C), h = *(u16*)(tex0 + 0x1E), bh = fmt == 2 ? 4 : 8;
        return 0x40 + (u32)(((w + 7) / 8) * ((h + bh - 1) / bh) * 32);
    }

    u8* copyTextureTo(const u8* tex0, u8* dst, u32 room)
    {
        u32 n = textureSize(tex0);
        if (!n || !dst || n > room || ((u32)dst & 31)) return NULL;
        memcpy(dst, tex0, n);
        return dst;
    }

    u8* copyTexture(const u8* tex0)
    {
        u32 fmt = *(u32*)(tex0 + 0x20);
        if (*(u32*)(tex0 + 0x10) != 0x40 || (fmt != 0 && fmt != 2)) return NULL;   // I4, IA4
        int w = *(u16*)(tex0 + 0x1C), h = *(u16*)(tex0 + 0x1E), bh = fmt == 2 ? 4 : 8;
        u32 bytes = (u32)(((w + 7) / 8) * ((h + bh - 1) / bh) * 32);
        u8* c = copyBlock(0x40 + bytes);
        if (!c) return NULL;
        memcpy(c, tex0, 0x40 + bytes);
        return c;
    }

    static void retarget(u8* p, u32 size, u32 from, u32 to)
    {
        // As room_css.cpp: the GXTexObj image words and the display lists' texture image
        // registers (BP 0x61, 0x94-0x97 / 0xB4-0xB7).
        for (u32 off = 0; off + 4 <= size; off += 4) {
            if (*(u32*)(p + off) == from) *(u32*)(p + off) = to;
        }
        for (u32 off = 0; off + 5 <= size; off++) {
            u8* q = p + off;
            if (q[0] != 0x61 || !((q[1] >= 0x94 && q[1] <= 0x97) || (q[1] >= 0xB4 && q[1] <= 0xB7))) continue;
            if ((((u32)q[2] << 16) | ((u32)q[3] << 8) | q[4]) != (from & 0xFFFFFF)) continue;
            q[2] = (u8)(to >> 16);
            q[3] = (u8)(to >> 8);
            q[4] = (u8)to;
        }
    }

    bool bindModel(u8* mdl, const char* name, u8* want)
    {
        if (!isPtr((u32)mdl) || *(u32*)mdl != 0x4D444C30 /* MDL0 */) return false;
        u8* cur = boundTexture(mdl, name);
        if (!cur) return false;
        if (cur != want) {
            rebindTexture(mdl, name, want);
            u32 size = *(u32*)(mdl + 4);
            if (size > 0x40 && size < 0x100000) {
                retarget(mdl, size, imageWord(cur), imageWord(want));
                DCFlushRange(mdl, size);
            }
        }
        return true;
    }

    void bindTexture(u8* obj, const char* name, u8* want, const u32* from, int nFrom)
    {
        u8* mdl = *(u8**)(obj + 8);
        if (!bindModel(mdl, name, want)) return;
        u32 to = imageWord(want);
        u8* scn = *(u8**)(obj + 0xC);
        if (!isPtr((u32)scn)) return;
        u8* bufs[3] = {scn, *(u8**)(scn + 0x14C), *(u8**)(scn + 0x140)};
        for (int i = 0; i < 3; i++) {
            u8* p = bufs[i];
            if (!isPtr((u32)p)) continue;
            u32 len = i == 0 ? 0x2000 : 0x1000;
            for (u32 off = 0; off < len; off += 4) {
                u32 w = *(u32*)(p + off);
                u32 r = w >> 24;
                if (!((r >= 0x94 && r <= 0x97) || (r >= 0xB4 && r <= 0xB7))) continue;
                u32 a = w & 0xFFFFFF;
                if (a == to || !a) continue;
                for (int k = 0; k < nFrom; k++) {
                    if (from[k] && a == from[k]) {
                        *(u32*)(p + off) = (w & 0xFF000000u) | to;
                        break;
                    }
                }
            }
        }
    }
}
