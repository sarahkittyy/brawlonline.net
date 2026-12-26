#pragma once
#include <types.h>

namespace Labels {
    // Draw `text` (one or two lines, split at '\n') with the game's bold font into the TEX0's
    // own image, fitted into the box (texture pixels). RGB5A3: black letters, a white rim of
    // `rim` pixels; IA4: white letters, a black rim, or with `darkIA4` black letters, a white rim
    // (vanilla Brawl's own IA4 button labels, vBrawl's menus, are black); I4: white letters.
    // False if the texture or the font is not there.
    bool render(u8* tex0, const char* text, int x0, int y0, int x1, int y1, int rim, bool darkIA4 = false);
    // An I4 strip of a rules row's values side by side, `cellW` texels each (the row's animation
    // scrolls one into view): the text in every cell.
    bool renderCells(u8* tex0, const char* text, int cellW);
    // CMPR or IA4: the label inside the box (CMPR: 4-texel aligned), the texture's own art around
    // it kept; white letters with a black outline (Brawl's button labels, e.g. the CSS's ITEM: P+'s
    // are CMPR, vanilla Brawl's and vBrawl's IA4, clear around the letters). CMPR: the texel
    // columns just left and right of the box lose the game's own word there (its bright texels go
    // dark: the ends of the CSS's "STAGE" stood out as white dashes). `pixel`: the word
    // in pixel letters drawn by hand (11 texels tall, as the game's own "STAGE"), for a word too
    // long for the font at this size (RANDOM); false if one of its letters has none.
    bool renderInBox(u8* tex0, const char* text, int x0, int y0, int x1, int y1, int rim, bool pixel = false);
    // RGB5A3 and IA4 only: white letters with a black rim of `rim` pixels over what the texture has, the
    // text (one or two lines) fitted into the box as render() fits it.
    bool renderOver(u8* tex0, const char* text, int x0, int y0, int x1, int y1, int rim);
    // The room's bar's icons (room_bar.cpp): a padlock shut and open, two people, an envelope, a
    // chair, someone sitting on one, an open book; each a few shapes, 16 texels tall.
    enum Icon { ICON_LOCK, ICON_UNLOCK, ICON_FRIENDS, ICON_MAIL, ICON_CHAIR, ICON_SEATED, ICON_BOOK, ICON_COUNT };
    // The icon as an I4 image (w x h texels, multiples of 8; the image only, no TEX0 header):
    // white where it is, as large as fits, centred. iconWidth: its width in texels to 16 tall.
    bool iconImage(u8* image, int icon, int w, int h);
    int iconWidth(int icon);
    // A glyph of the game's bold font (FONT_BOLD, the one render() draws with) or its regular one
    // (FONT_REGULAR: the heap's first font, the bold one where there is no other), for text drawn
    // as quads from the font's own sheets (room_bar.cpp). False: no such font yet.
    enum { FONT_BOLD, FONT_REGULAR };
    struct Glyph {
        const u8* sheet;     // its I4 sheet
        u16 sheetW, sheetH;
        u16 x, y;            // its cell's top left in the sheet
        u8 cellH, baseline;  // the cell's height and its baseline from the cell's top
        s8 left;             // the glyph's start from the pen, its width and the pen's advance
        u8 width;
        s8 advance;
    };
    bool glyph(int font, u16 code, Glyph* out);
    // After renderInBox: the letters in the box in rainbow colours, red at x0 to violet at x1, a
    // colour per 4-texel column, the black outline kept (the room's rainbow TEAMS, as P+'s own
    // rainbow TEAM BATTLE button).
    bool rainbowInBox(u8* tex0, int x0, int y0, int x1, int y1);
    // The TEX0 a model's materials use under `name` (bound by the game at load), or NULL.
    u8* boundTexture(u8* mdl0, const char* name);
    // Bind `name` in a model to another TEX0 (the texture links' texture infos): for a model
    // copied out of its archive, whose materials then get the image too (see netmenu.cpp).
    int rebindTexture(u8* mdl0, const char* name, u8* tex0);
    // An I4 icon made from an I4 half-icon and its mirror image (Brawl draws some icons as one
    // half twice), fitted and centred in `dst`'s own size.
    bool mirroredIcon(u8* dst, const u8* srcHalf);
    // A TEX0's image word (its physical address >> 5), as the GXTexObjs and display lists hold it.
    u32 imageWord(const u8* tex0);
    // A copy of an I4 or IA4 TEX0 (header and image, 32-byte aligned, a copyBlock), or NULL.
    u8* copyTexture(const u8* tex0);
    // The bytes an I4 or IA4 TEX0 takes with its header (0 for another format), and a copy of it
    // into `dst` (32-byte aligned, `room` bytes; NULL if it does not fit): for copies kept
    // elsewhere than the Network heap (rules_pages.cpp: the rules menu's own, while it is open).
    u32 textureSize(const u8* tex0);
    u8* copyTextureTo(const u8* tex0, u8* dst, u32 room);
    // A 32-byte aligned block of `size` bytes in the Network heap for a copy the menus keep, or
    // NULL. Kept until releaseCopies, which frees every one (OnlineMenu::tick, before any scene
    // that loads fighters: Brawl decompresses costumes in the Network heap, bug #75); the
    // modules forget theirs first (forgetCopies) and make them again on the next menu.
    u8* copyBlock(u32 size);
    // Takes the top of the Network heap's largest free block, all but room for one block of `size`
    // bytes: what is allocated before the caller frees it goes to the bottom. NULL: no room.
    void* coverTop(u32 size);
    bool holdsCopies();
    void releaseCopies();
    // Point a MuObject's model `name` at `want` (the MDL0's texture links and lists), and its
    // ScnMdl's own copies of the texture objects (ScnMdl and its material buffers +0x14C / +0x140)
    // from any of `from` to it. Call every frame: the ScnMdl fills its copies after it is made.
    void bindTexture(u8* obj, const char* name, u8* want, const u32* from, int nFrom);
    // The MDL0 part of bindTexture alone (a model whose MuObject is gone). False: not bound.
    bool bindModel(u8* mdl0, const char* name, u8* want);
}
