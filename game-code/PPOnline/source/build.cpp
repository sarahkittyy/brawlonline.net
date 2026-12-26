// What the build of the game offers (build.h). The plugin ran on P+ v3.2 alone until 2026-11-14,
// with P+'s roster and its slot table's address written into it; a P+ mod then could lock in
// none of its own characters (Cobalt: 41 of them, ids up to 0x7F), and its tables are elsewhere.
//
// Every Brawl build keeps the character select's slot table behind the same two functions of
// main.dol, which P+ and BrawlEx patch in place rather than replace:
//   0x800AF708  exchangeGmCharacterKind2MuSelchkind: searches the table for a character kind
//               (lis r4 / li r0,<count> / addi r4: the table and how many slots it searches; Brawl
//               and P+ compare eight slots a turn, BrawlEx one)
//   0x800AF80C  exchangeMuSelchkind2GmCharacterKind: the slot's kind (hooked by both)
// P+'s table is at 0x80585B00 (0x38 slots searched), Cobalt's at 0x817D52A0 (0x80) and REX's at
// 0x817D2C60 (0x100), with the same 16-byte entries. So the table and its length are read from
// that code.
#include <string.h>
#include <OS/OSCache.h>

#include "variant.h"
#include "build.h"
#include "build_parts.h"
#include "button_art.h"
#include "online.h"
#include "ppom.h"

namespace Build {
    // A pointer into the game's memory (MEM1 or MEM2).
    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x94000000); }

    static const u32 TO_SELCH = 0x800AF708;
    static const u32 TO_KIND = 0x800AF80C;

    u32 slotTable()
    {
        u32 hi = *(u32*)TO_SELCH, lo = *(u32*)(TO_SELCH + 8);
        if ((hi & 0xFFFF0000) != 0x3C800000 || (lo & 0xFFFF0000) != 0x38840000) return 0;   // lis r4 / addi r4,r4
        u32 t = (hi << 16) + (u32)(s32)(s16)(lo & 0xFFFF);
        int n = slotCount();
        return n > 0 && isPtr(t) && isPtr(t + n * 0x10 - 1) ? t : 0;
    }

    int slotCount()
    {
        u32 li = *(u32*)(TO_SELCH + 4);
        if ((li & 0xFFFF0000) != 0x38000000) return 0;        // li r0, count
        int n = (int)(li & 0xFFFF);
        // Brawl's loop compares eight slots a turn (its fourth compare loads +0x10 of the table);
        // BrawlEx branches out of the first pair to the loop's end: one slot a turn.
        if ((*(u32*)(TO_SELCH + 0x2C) >> 26) == 34) n *= 8;   // lbz
        return n > 0 && n <= CSS_IDS ? n : 0;
    }

    u8 charKindOf(int css)
    {
        typedef int (*ExchangeFn)(int);
        return (u8)((ExchangeFn)TO_KIND)(css);
    }

    static bool realSlot(int css)
    {
        return css >= 0 && css < slotCount() && css != CSS_NONE && css != CSS_RANDOM;
    }

    int cssOfKind(int kind)
    {
        u32 t = slotTable();
        int n = slotCount();
        if (!t || kind < 0 || kind >= 0xFF) return -1;   // 0xFF: "no second character" in the table
        // A BrawlEx fighter's own slot has the fighter's id (CSS slot 0x6C plays fighter 0x6C), and
        // that slot is the one the roster shows. Another slot can play the same fighter: Cobalt's
        // slots 0x38-0x3B, on none of its rosters, play 0x6A-0x6D (bug report #553). The first of
        // them was taken: a room CSS panel showed fighter 0x6C on slot 0x3A, whose portrait P+'s
        // AsyncRSP loads from char_bust_alt, a folder Cobalt has not (a blank card on Dolphin,
        // EmissaryRecomp crashed), and a match took that slot's costume list. Brawl, P+, vBrawl
        // and REX have no such second slot (their tables, 2026-12-09): for them this is the first.
        if (kind < n && realSlot(kind) && *(const u8*)(t + kind * 0x10) == kind) return kind;
        int second = -1;
        for (int css = 0; css < n; css++) {
            if (!realSlot(css)) continue;
            const u8* e = (const u8*)(t + css * 0x10);
            if (e[0] == kind) return css;
            if (e[1] == kind && second < 0) second = css;
        }
        return second;
    }

    // P+Ex's kinds of the banned BrawlEx forms (build.h), as REX's and Raturdays' slots have them
    // (each L-load slot's fighter is its own CSS id there; the CosmeticConfig names them): Giga
    // Dry Bowser, Super Sonic, Super Shadow, Brawl Meta Knight, Giant D.K., Mega Lucario, Mega
    // Charizard X, Mega Mewtwo Y, Giant Jigglypuff. None is on any build's roster as a slot of its
    // own; the rest of those builds' L-loads (Metal Mario, Suitless Samus, Dark Pit...) are played.
    static const u8 BANNED_EX_FORMS[] = {0x99, 0x8A, 0xBD, 0x9B, 0xA6, 0xA3, 0x94, 0x9F, 0x9C};

    bool bannedForm(int kind)
    {
        if (kind < 0 || kind > 0xFF) return false;
        if (kind == KIND_GIGA_BOWSER || kind == KIND_WARIOMAN) return true;
        if (PPOM::g_block.build.bannedKinds[kind >> 3] & (1 << (kind & 7))) return true;
        for (u32 i = 0; i < sizeof(BANNED_EX_FORMS); i++) {
            if (kind == BANNED_EX_FORMS[i]) return true;
        }
        return false;
    }

    // ---- BrawlEx's sub-slots (build.h) ------------------------------------------------------------
    // SlotEx.asm ("SlotsEX Rewrite", REX's v1.0.3 L-Load variant, Cobalt's v1.1.1) hooks
    // exchangePoke3ToGmCharKind (0x806948C4, in sora_menu_sel_character.rel) and keeps its table's
    // address in the function's next word (".BA -> $806948C8"): a u32 per CSS slot, its four bytes
    // the slot and its sub-slots 1-3, 0xFF none (REX 242 entries, Cobalt 128). Its L hook
    // (buttonProc, 0x80689B28) steps the panel's +0x1F0 through them (Combo Mode's DLC.asm: L+X /
    // L+Y, skipping an entry that repeats the one before); the game's own conversions
    // (exchangeCharKindDetail, sendSystemCharKind) play the sub-slot. Only an entry whose first byte
    // is its own slot is one (the table's length is the codeset's: an entry past it is never
    // that); Cobalt's one (the alloys' slot 0x38) is on no roster of Cobalt's.
    static const u32 SUBSLOT_HOOK = 0x806948C4, SUBSLOT_TABLE = 0x806948C8;
    static u32 s_subSlots = 0;

    static const u8* subSlotEntry(int css)
    {
        if (!s_subSlots && Online::inScene("scSelctCharacter")) {
            u32 op = *(const u32*)SUBSLOT_HOOK, t = *(const u32*)SUBSLOT_TABLE;
            if ((op >> 26) == 18 && (t & 3) == 0 && t >= 0x80000000 && t < 0x81800000) s_subSlots = t;
        }
        if (!s_subSlots || !realSlot(css)) return NULL;
        const u8* e = (const u8*)(s_subSlots + 4 * css);
        return e[0] == css ? e : NULL;
    }

    // P+Ex's CSS ids of Giga Bowser (0x30) and Wario-Man (0x35), which SlotEx tables list as
    // Bowser's and Wario's L-loads. Banned online whatever kind the build's slot table gives them:
    // Combo Mode has no CSS slot config of Wario-Man, so its table has him as Wario (0x17), and the
    // game then loaded slot 0x3B, which has no fighter (its waiting room never came up).
    static bool exFormSlot(int c) { return c == 0x30 || c == 0x35; }

    int subSlotCss(int css, int sub)
    {
        const u8* e = subSlotEntry(css);
        if (!e || sub < 1 || sub > 3) return css;
        return e[sub] != 0xFF && realSlot(e[sub]) && !exFormSlot(e[sub]) ? e[sub] : css;
    }

    bool subSlotBanned(int css, int sub)
    {
        const u8* e = subSlotEntry(css);
        if (!e || sub < 1 || sub > 3 || e[sub] == 0xFF || e[sub] == css || !realSlot(e[sub])) return false;
        return exFormSlot(e[sub]) || !playableCharKind(charKindOf(e[sub]));
    }

    // sel_char's sendSystemCharKind (0x80696570, muSelCharPlayerArea*): copies the panel's
    // character, its sub-slot through SlotEx's table, into the CSS's player record, which the
    // way out of the CSS plays (Combo Mode's DLC.asm calls it after L+X / L+Y the same way).
    static const u32 SEND_SYSTEM_CHAR_KIND = 0x80696570;

    void sendPanelChar(u8* area)
    {
        if (!isPtr((u32)area) || !Online::inScene("scSelctCharacter")) return;
        if ((*(const u32*)SEND_SYSTEM_CHAR_KIND >> 16) != 0x9421) return;   // stwu r1,-n(r1)
        typedef void (*SendFn)(u8*);
        ((SendFn)SEND_SYSTEM_CHAR_KIND)(area);
    }

    bool hasSubSlots(int css)
    {
        const u8* e = subSlotEntry(css);
        for (int sub = 1; e && sub <= 3; sub++) {
            if (e[sub] != 0xFF && e[sub] != css && realSlot(e[sub])) return true;
        }
        return false;
    }

    int subSlotBase(int css, int* sub)
    {
        if (!realSlot(css)) return -1;
        for (int base = 0; base < slotCount(); base++) {
            if (base == css) continue;
            for (int k = 1; k <= 3; k++) {
                if (subSlotCss(base, k) == css) {
                    if (sub) *sub = k;
                    return base;
                }
            }
        }
        return -1;
    }

    // ---- Brawl's own forms on one slot (build.h) ----------------------------------------------
    // sel_char's exchangeCharKindDetail (text+0x12010, 0x806948D4) gives the CSS id a panel plays
    // from its slot and its card: Zelda's slot (0x0E) plays its +0x1E8's entry of {Zelda, Sheik},
    // Samus's (0x03) its +0x1EC's of {Samus, ZSS} (the CSS only ever writes 0 there) and Pokémon
    // Trainer's (0x1B) its +0x1F0's of {Trainer, Charizard, Squirtle, Ivysaur}; the CSS's exit
    // (text+0x1E3C) then plays a Trainer on 0 as the Pokémon the panel drew (+0x418, 1-3), and a
    // Samus as ZSS while the panel's controller holds shield (text+0x1EF8..0x1F6C: the pad's
    // current buttons, getSysPadStatus +4, against the mask its type has in the table at
    // 0x806A0800). P+ replaces that check with its own hold-shield code (branches at 0x806847BC and
    // 0x8068482C), so it is looked for word by word, as the function is.
    static const u32 KIND_DETAIL = 0x806948D4;
    static const u32 SEL_EXIT_SAMUS = 0x806847BC, SEL_EXIT_ZSS = 0x8068482C;
    static const u32 SHIELD_MASKS = 0x806A0800;
    static const int CSS_SAMUS = 0x03, CSS_ZSS = 0x04, CSS_ZELDA = 0x0E, CSS_SHEIK = 0x0F;
    static const int CSS_TRAINER = 0x1B;

    static bool brawlCardForms()
    {
        return Online::inScene("scSelctCharacter") && *(const u32*)KIND_DETAIL == 0x2C04000E &&
               *(const u32*)(KIND_DETAIL + 0x2C) == 0x800301E8 && *(const u32*)(KIND_DETAIL + 0x3C) == 0x800301EC &&
               *(const u32*)(KIND_DETAIL + 0x4C) == 0x800301F0;
    }

    static int playableForm(int form, int css)
    {
        return form != css && realSlot(form) && playableCharKind(charKindOf(form)) ? form : css;
    }

    int cardForm(const u8* area, int css)
    {
        if (!isPtr((u32)area) || (css != CSS_ZELDA && css != CSS_TRAINER) || !brawlCardForms()) return css;
        const int zelda = *(const int*)(area + 0x1E8), poke = *(const int*)(area + 0x1F0);
        if (zelda < 0 || zelda > 1 || poke < 0 || poke > 3) return css;
        typedef u8 (*DetailFn)(const u8*, int);
        return playableForm(((DetailFn)KIND_DETAIL)(area, css), css);
    }

    // Combo Mode's "Extra Fighters on Random Select" (its Source/P+Ex/DLC.asm): L+X / L+Y on the
    // RANDOM slot step the panel's +0x1E8 through a byte table whose address the codeset keeps at
    // 0x804ECFC0 (".BA -> $804ECFC0"): RANDOM first, then up to 31 CSS ids, 0xFF after the last
    // (Combo 1.2.1: Olimar, Ven, Greninja, on no slot of its grid). Its hook on
    // exchangeCharKindDetail (0x806948D4) plays the entry, and its initCharKind hook (0x80693D18)
    // puts such a CSS id back as RANDOM with its index, as the game's way back from a match does.
    static const u32 RANDOM_EXTRA_PTR = 0x804ECFC0, INIT_CHAR_KIND = 0x80693D18;
    static const int RANDOM_EXTRA_MAX = 32;

    static const u8* randomExtras()
    {
        if (!Online::inScene("scSelctCharacter")) return NULL;
        if ((*(const u32*)KIND_DETAIL >> 26) != 18 || (*(const u32*)INIT_CHAR_KIND >> 26) != 18) return NULL;
        const u32 t = *(const u32*)RANDOM_EXTRA_PTR;
        if (!isPtr(t) || !isPtr(t + RANDOM_EXTRA_MAX - 1)) return NULL;
        const u8* e = (const u8*)t;
        return e[0] == CSS_RANDOM ? e : NULL;
    }

    int randomExtraForm(const u8* area, int css)
    {
        if (css != CSS_RANDOM || !isPtr((u32)area)) return css;
        const u8* e = randomExtras();
        const int k = *(const int*)(area + 0x1E8);
        if (!e || k < 1 || k >= RANDOM_EXTRA_MAX) return css;
        for (int i = 1; i <= k; i++) {
            if (e[i] == 0xFF) return css;
        }
        return playableForm(e[k], css);
    }

    // The table as the codeset wrote it, kept while online (filterRandomExtras): the entries that
    // play online are written over it in their order, the 0xFF after them; the rest is the
    // codeset's again once not online.
    //
    // L+X / L+Y step +0x1E8 up to the codeset's own last index (its MaxChar, Combo 1.2.1's 3),
    // not to the table's 0xFF: its X hook (C2 at 0x80689D40) has `lwz r4,0x1E8(r3)` then
    // `cmpwi r4,MaxChar` (beq, addi r4,r4,1, b, li r4,0), its Y hook (0x80689D4C) `lwz
    // r4,0x1E8(r3)`, `cmpwi r4,0`, beq, addi r4,r4,-1, b, `li r4,MaxChar`. Those two immediates
    // are the online table's last index while it is shorter, and the codeset's again after.
    static const u32 EXTRA_X_HOOK = 0x80689D40, EXTRA_Y_HOOK = 0x80689D4C;
    static const u32 LWZ_R4_1E8_R3 = 0x808301E8;
    static u32 branchTarget(u32 at);
    static u32 s_extrasAt = 0;
    static u8 s_extrasSaved[RANDOM_EXTRA_MAX];
    static u32 s_extraMaxAt[2], s_extraMaxSaved[2];

    static u32 findExtraMax(u32 hook, bool dec)
    {
        const u32 t = branchTarget(hook);
        if (!t) return 0;
        for (int i = 0; i < 64; i++) {
            const u32* w = (const u32*)(t + 4 * i);
            if (!isPtr((u32)(w + 6)) || w[0] != LWZ_R4_1E8_R3) continue;
            if (!dec && (w[1] >> 16) == 0x2C04 && w[2] == 0x4182000C) return (u32)(w + 1);
            if (dec && w[1] == 0x2C040000 && w[2] == 0x4182000C && (w[5] >> 16) == 0x3880) return (u32)(w + 5);
        }
        return 0;
    }

    static void writeWord(u32 at, u32 v)
    {
        if (*(volatile u32*)at == v) return;
        *(volatile u32*)at = v;
        DCFlushRange((void*)at, 4);
        ICInvalidateRange((void*)at, 4);
    }

    static void restoreRandomExtras()
    {
        if (!s_extrasAt) return;
        memcpy((u8*)s_extrasAt, s_extrasSaved, sizeof(s_extrasSaved));
        for (int i = 0; i < 2; i++) {
            if (s_extraMaxAt[i]) writeWord(s_extraMaxAt[i], s_extraMaxSaved[i]);
            s_extraMaxAt[i] = 0;
        }
        s_extrasAt = 0;
    }

    void filterRandomExtras(bool online)
    {
        if (!online) {
            restoreRandomExtras();
            return;
        }
        u8* e = (u8*)randomExtras();
        if (!e) return;
        if ((u32)e != s_extrasAt) {
            restoreRandomExtras();
            memcpy(s_extrasSaved, e, sizeof(s_extrasSaved));
            s_extrasAt = (u32)e;
            const u32 hooks[2] = {EXTRA_X_HOOK, EXTRA_Y_HOOK};
            for (int i = 0; i < 2; i++) {
                s_extraMaxAt[i] = findExtraMax(hooks[i], i == 1);
                if (s_extraMaxAt[i]) s_extraMaxSaved[i] = *(const u32*)s_extraMaxAt[i];
            }
        }
        int n = 1;
        for (int i = 1; i < RANDOM_EXTRA_MAX && s_extrasSaved[i] != 0xFF; i++) {
            const u8 css = s_extrasSaved[i];
            if (playableForm(css, CSS_RANDOM) == css) e[n++] = css;
        }
        if (n < RANDOM_EXTRA_MAX) e[n] = 0xFF;
        // The steps' last index: the online table's, never past the codeset's own.
        for (int i = 0; i < 2; i++) {
            if (!s_extraMaxAt[i]) continue;
            const u32 own = s_extraMaxSaved[i] & 0xFFFF;
            const u32 last = (u32)(n - 1) < own ? (u32)(n - 1) : own;
            writeWord(s_extraMaxAt[i], (s_extraMaxSaved[i] & 0xFFFF0000) | last);
        }
    }

    bool hasRandomExtras()
    {
        const u8* e = randomExtras();
        return e && e[1] != 0xFF;
    }

    bool randomExtra(int css)
    {
        const u8* e = randomExtras();
        if (!e || css == CSS_RANDOM || css < 0 || css > 0xFF) return false;
        for (int i = 1; i < RANDOM_EXTRA_MAX && e[i] != 0xFF; i++) {
            if (e[i] == css) return true;
        }
        return false;
    }

    int trainerPokemon(const u8* area, int css)
    {
        if (css != CSS_TRAINER || !isPtr((u32)area) || !brawlCardForms()) return css;
        const int drawn = *(const int*)(area + 0x418);
        return playableForm(CSS_TRAINER + (drawn >= 1 && drawn <= 3 ? drawn : 2), css);
    }

    // Where a `b` (a Gecko C2 hook) at `at` goes; 0 when the word is no such branch.
    static u32 branchTarget(u32 at)
    {
        const u32 op = *(const u32*)at;
        if ((op & 0xFC000003) != 0x48000000) return 0;
        s32 d = (s32)(op & 0x03FFFFFC);
        if (d & 0x02000000) d -= 0x04000000;
        const u32 t = at + (u32)d;
        return isPtr(t) && isPtr(t + 0x20) ? t : 0;
    }

    // Cobalt's "BrawlEX Hold Shield Rewrite v4 Clone Fix" (the card's Source/ProjectM/CSS.asm):
    // nops Brawl's Samus check (0x806847B8..C0), so the exit's held-shield branch is taken for every
    // character, and its hook on the ZSS line (0x8068482C) plays the CSS id the GCT's own table has
    // for the slot (Cobalt's L-loads: Mario 0x00 -> 0x7C, Bowser 0x0C -> 0x30, ...; 128 bytes):
    //   cmpwi r29,<count> / bge- / bl 4 / mflr r4 / addi r4,r4,<off> / lbzx r29,r29,r4
    // The table is the hook's mflr address plus <off> (after the hook's branch back and the GOTO
    // over the table). Its hook at 0x80685BE4 puts the slot back on the way back to the CSS.
    static u32 exitShieldTable(int* count)
    {
        if (!Online::inScene("scSelctCharacter")) return 0;
        const u32 h = branchTarget(SEL_EXIT_ZSS);
        if (!h) return 0;
        const u32* w = (const u32*)h;
        if ((w[0] & 0xFFFF0000) != 0x2C1D0000 || w[2] != 0x48000005 || w[3] != 0x7C8802A6 ||
            (w[4] & 0xFFFF0000) != 0x38840000 || w[5] != 0x7FBD20AE) {
            return 0;
        }
        const int n = (int)(w[0] & 0xFFFF);
        const u32 t = h + 0xC + (u32)(s32)(s16)(w[4] & 0xFFFF);
        if (n <= 0 || n > CSS_IDS || !isPtr(t) || !isPtr(t + n - 1)) return 0;
        *count = n;
        return t;
    }

    // The form the character select's exit plays for slot `css` while shield is held; `css` when
    // it plays none (or a banned one: Giga Bowser, Wario-Man and the like play their slot).
    static int exitShieldForm(int css)
    {
        int n = 0;
        const u32 t = exitShieldTable(&n);
        if (t) return css >= 0 && css < n ? playableForm(((const u8*)t)[css], css) : css;
        if (css != CSS_SAMUS || !Online::inScene("scSelctCharacter") ||
            *(const u32*)SEL_EXIT_SAMUS != 0x2C030003 || *(const u32*)SEL_EXIT_ZSS != 0x3BA00004 ||
            *(const u32*)(SEL_EXIT_SAMUS - 0xC8) != 0x3C00806A || *(const u32*)(SEL_EXIT_SAMUS - 0x90) != 0x38630800) {
            return css;
        }
        return playableForm(CSS_ZSS, css);
    }

    // The exit's shield buttons for a controller type (the table at 0x806A0800). Legacy TE's
    // "Restrict Special Character Selection to L" (Cobalt's Source/P+Ex/HiddenAltSets.asm) hooks
    // the load (0x8068480C: lwzx r0,r3,r0 / li r12,-0x21 / and r0,r0,r12) to take R out, which is
    // its AltR costume button there: L alone on a GameCube controller.
    static const u32 SEL_EXIT_MASK = 0x8068480C;
    static u32 exitShieldMask(int type)
    {
        u32 mask = *(const u32*)(SHIELD_MASKS + 4 * type);
        const u32 h = branchTarget(SEL_EXIT_MASK);
        if (h) {
            const u32* w = (const u32*)h;
            if (w[0] == 0x7C03002E && (w[1] & 0xFFFF0000) == 0x39800000 && w[2] == 0x7C006038) {
                mask &= (u32)(s32)(s16)(w[1] & 0xFFFF);
            }
        }
        return mask;
    }

    int shieldForm(const u8* area, int css)
    {
        if (!isPtr((u32)area)) return css;
        const int form = exitShieldForm(css);
        if (form == css) return css;
        const int pad = *(const int*)(area + 0x1DC);
        const u32 ps = *(const u32*)0x805A0040;
        if (pad < 0 || pad >= 8 || !isPtr(ps)) return css;
        const u8* st = (const u8*)(ps + 0x244 + 0x40 * pad);
        const int type = *(const int*)(st + 0x3C);
        if (*(const s8*)(st + 0x38) != 0 || type < 0 || type > 3) return css;
        return *(const u32*)(st + 4) & exitShieldMask(type) ? form : css;
    }

    bool hasShieldForm(int css)
    {
        return exitShieldForm(css) != css;
    }

    int formSlot(int css)
    {
        if (css == CSS_SHEIK) return CSS_ZELDA;
        if (css == CSS_ZSS) return CSS_SAMUS;
        if (css > CSS_TRAINER && css <= CSS_TRAINER + 3) return CSS_TRAINER;
        return -1;
    }

    bool playableCharKind(int kind)
    {
        if (kind < 0 || kind > 0xFF || bannedForm(kind)) return false;
        // A build whose slot table this cannot find (another patch at 0x800AF708): P+ v3.2's
        // roster, which is also what Dolphin checks by when the game published none (publish).
        if (!slotTable()) return kind <= 0x11 || (kind >= 0x13 && kind <= 0x2B) || kind == 0x32 || kind == 0x33 || kind == 0x35;
        return cssOfKind(kind) >= 0;
    }

    // The character select's task (the scene's +0x400), on the character select only.
    static u8* cssTask()
    {
        if (!Online::inScene("scSelctCharacter")) return NULL;
        u32 mgr = *(u32*)0x805A0060;
        if (!isPtr(mgr)) return NULL;
        u32 scene = *(u32*)(mgr + 4);
        if (!isPtr(scene)) return NULL;
        u32 task = *(u32*)(scene + 0x400);
        return isPtr(task) ? (u8*)task : NULL;
    }

    static bool drawable(int css)
    {
        return realSlot(css) && playableCharKind(charKindOf(css));
    }

    // ---- The character select's models (build.h) ------------------------------------------------
    // P+ v3.2's places in muSelCharTask, in the enum's order (a build whose task keeps them
    // elsewhere: found by name, build_parts.h).
    static const u16 CSS_MODEL_V32[CSS_MODELS] = {0x150, 0x3C8, 0x418, 0x158, 0x15C, 0x420, 0x424, 0x3C4};
    u8* cssModel(u8* task, int which)
    {
        if ((which == CSS_ITEM || which == CSS_STAGE) && isPtr((u32)task)) {
            u8* art = ButtonArt::model(task, which);
            if (art) return art;
        }
        return cssModelOwn(task, which);
    }

    u8* cssModelOwn(u8* task, int which)
    {
        if (!isPtr((u32)task) || which < 0 || which >= CSS_MODELS) return NULL;
        u8* named;
        if (cssModelByName(task, which, &named)) return named;
        return *(u8**)(task + CSS_MODEL_V32[which]);
    }

    int randomPool(u8* pool)
    {
        int n = 0;
        u8* task = cssTask();
        // BrawlEx's own random list where the character select has its roster file (build_parts.h).
        int listed = task ? rosterRandomList(task, pool) : -1;
        if (listed >= 0) {
            for (int i = 0; i < listed; i++) {
                if (drawable(pool[i])) pool[n++] = pool[i];   // (kept in place: n <= i)
            }
        } else if (task) {
            // Brawl and P+: the icons' ids at +0x70 (32 bits each, room for 50), their count at
            // +0x138 (P+ v3.2: 0x2B, read live). +0x13C is the task's first model (rules_button.cpp),
            // a pointer: read as the count, it left the pool empty, and every P+ RANDOM drew from
            // the fallback below, P+'s hold-shield slot 0x37 (solo Popo) too (bug report #587).
            u32 count = *(u32*)(task + 0x138);
            if (count > 50) count = 0;
            for (u32 i = 0; i < count; i++) {
                u32 css = *(u32*)(task + 0x70 + 4 * i);
                if (css < (u32)CSS_IDS && drawable((int)css)) pool[n++] = (u8)css;
            }
        }
        if (n == 0) {
            // Not on a character select (or one this does not know): any slot of a playable kind.
            for (int css = 0; css < slotCount(); css++) {
                if (drawable(css)) pool[n++] = (u8)css;
            }
        }
        return n;
    }

    int randomCss()
    {
        typedef int (*RandiFn)(int);
        u8 pool[CSS_IDS];
        int n = randomPool(pool);
        if (n == 0) return 0;
        int i = ((RandiFn)0x8003FC7C)(n);
        return pool[(u32)i % (u32)n];
    }

    bool rosterHas(u8* task, int icon)
    {
        if (!task) return false;
        int has = brawlexRosterHas(task, icon);
        if (has >= 0) return has != 0;
        int icons = *(int*)(task + 0x138);
        const int* roster = (const int*)(task + 0x70);
        for (int i = 0; i < icons; ++i) {
            if (roster[i] == icon) return true;
        }
        return false;
    }

    void publish()
    {
        PPOM::Build& b = PPOM::g_block.build;
        // The table is the build's own data, set up while it boots: once published it is looked
        // at again about once a second, not every frame (this runs in matches and in every
        // re-run frame of a rollback too).
        if (b.seq != 0 && (PPOM::g_block.debug.frames & 63) != 0) return;
        // No table found: no character is published (Dolphin then keeps P+ v3.2's list, as
        // before the game told it), but the profile is, which says so.
        u32 t = slotTable();
        // The stage select's kinds, every page (none: all 0, and Dolphin keeps its own range).
        // Not while a stage select is up: Ranked's shows the set's stages in P+'s first page
        // (StageLegal::setPage) until it is gone.
        u8 stages[sizeof(b.stageKinds)];
        memset(stages, 0, sizeof(stages));
        if (b.seq != 0 && Online::inScene("scSelStage")) memcpy(stages, b.stageKinds, sizeof(stages));
        for (int page = 0; page < STAGE_PAGES && !(b.seq != 0 && Online::inScene("scSelStage")); page++) {
            for (int pos = 0; pos < stagePageCount(page); pos++) {
                int kind = stageKindOfSlot(stageSlotAt(page, pos));
                if (kind > 0) stages[kind >> 3] |= (u8)(1 << (kind & 7));
            }
        }
        u8 kinds[sizeof(b.charKinds)];
        memset(kinds, 0, sizeof(kinds));
        // One pass over the slots: each slot's two characters, as playableCharKind has them.
        int n = t ? slotCount() : 0;
        for (int css = 0; css < n; css++) {
            if (css == CSS_NONE || css == CSS_RANDOM) continue;
            const u8* e = (const u8*)(t + css * 0x10);
            for (int k = 0; k < 2; k++) {
                u8 kind = e[k];
                if (kind == 0xFF || bannedForm(kind)) continue;
                kinds[kind >> 3] |= (u8)(1 << (kind & 7));
            }
        }
        bool same = b.seq != 0;
        for (u32 i = 0; same && i < sizeof(kinds); i++) same = kinds[i] == b.charKinds[i];
        for (u32 i = 0; same && i < sizeof(stages); i++) same = stages[i] == b.stageKinds[i];
        const u32 word = profile();
        if (same && word == b.profile) return;
        memcpy(b.charKinds, kinds, sizeof(kinds));
        memcpy(b.stageKinds, stages, sizeof(stages));
        b.slots = (u16)n;
        b.profile = word;
        b.seq++;
        if (b.seq == 0) b.seq = 1;
    }

    // P+ (LegacyTE/AltCostume.asm): the hook at 0x8068478C (the character select being left)
    // stores a word per slot at gmSelCharData + 0x43AD8 + slot * 0x5C, and its Gecko lines set
    // the slot's costume from it every frame.
    static const u32 PPLUS_ALT_HOOK = 0x8068478C;
    static const u32 PPLUS_ALT_WORDS = 0x901C4618;
    static const u32 PPLUS_ALT_STEP = 0x5C;
    // P+Ex's (Hidden Alt Costume Sets, in Cobalt and P+Ex): request bytes, build_parts.h.
    // ---------------------------------------------------------------------------------------
    // Stage select. Two designs of P+'s stage select codes are known (build.h; a third, Project
    // M's, below), with the same
    // pieces at other addresses (the codesets' Random.asm aliases):
    //                         P+ v3.2 and its mods         P+'s older design (REX 0.5)
    //   pages                 0x8042C524: 5 x {count,      0x80495D04: 5 pointers to slot
    //                         slot[39]}                    arrays; counts at 0x806B929C and
    //                                                      0x806B92A4 (pages 1-2, the stage
    //                                                      select's page records) and 0x80496002..
    //   slot -> {kind, cos.}  0x8042C5EC                   *(0x80495D00)
    //   random switch         0x8042C4E8                   0x806AEDA0
    //   .rss path             0x8042C808                   0x806AEDE0
    // and, in both, the page index, the strike table and the random bonus byte 0x19, 0x1A and
    // 0x38 after the .rss path (in v3.2's design the random's last slot at 0x18 too) ("%s%s%s%s/%s%02X.rss", RSS_EXDATA_PATH_FULL). That string where a
    // design keeps it says the random switch and strike table are there too. A build with
    // neither has no stage select this knows (STAGES_NONE): every table reads as empty, nothing
    // is written, and the build does not meet the contract (build.h). It read P+ v3.2's pages
    // at their address before, whatever the build kept there.
    // (The older design's own places and reads: source/variant/old_stage_select.cpp, in the
    // plugins built for such a build; to the others a build of that design has no stage select,
    // and profile() says it needs another plugin.)
    static const u32 V32_PAGES = 0x8042C524, V32_SLOTS = 0x8042C5EC, V32_SWITCH = 0x8042C4E8,
                     V32_PATH = 0x8042C808;
    static const u32 PATH_TO_LAST = 0x18, PATH_TO_PAGE_INDEX = 0x19, PATH_TO_STRIKE = 0x1A, PATH_TO_BONUS = 0x38;

    int stageDesign()
    {
        if (olderDesign()) return STAGES_PPLUS_OLD;
        if (projectMDesign()) return STAGES_PROJECT_M;
        return hasRssPath(V32_PATH) ? STAGES_PPLUS : STAGES_NONE;
    }

    int stagePageCount(int page)
    {
        if (page < 0 || page >= STAGE_PAGES) return 0;
        int n;
        if (olderPages()) n = olderPageCount(page);
        else if (stageDesign() == STAGES_PPLUS) n = *(const u8*)(V32_PAGES + 0x28 * page);
        else return 0;   // (STAGES_NONE)
        return n > STAGE_PAGE_MAX ? STAGE_PAGE_MAX : n;
    }

    int stageSlotAt(int page, int pos)
    {
        if (pos < 0 || pos >= stagePageCount(page)) return -1;
        if (olderPages()) return olderSlotAt(page, pos);
        return *(const u8*)(V32_PAGES + 0x28 * page + 1 + pos);
    }

    int stageKindOfSlot(int slot)
    {
        if (slot < 0 || slot >= 0x80 || stageDesign() == STAGES_NONE) return -1;
        const u8* t = olderPages() ? olderSlots() : (const u8*)V32_SLOTS;
        return t[2 * slot];
    }

    static const int PAGE_SIZE = 1 + STAGE_PAGE_MAX;   // {count, slot[39]}, as P+ v3.2's table has them

    bool saveStagePages(u8* out)
    {
        const int design = stageDesign();
        if (design != STAGES_PPLUS && !(design == STAGES_PROJECT_M && projectMPagesWritable())) return false;
        if (design == STAGES_PPLUS) {
            memcpy(out, (const void*)V32_PAGES, STAGE_PAGES * PAGE_SIZE);
            return true;
        }
        memset(out, 0, STAGE_PAGES * PAGE_SIZE);
        for (int page = 0; page < STAGE_PAGES; page++, out += PAGE_SIZE) {
            out[0] = (u8)stagePageCount(page);
            for (int i = 0; i < out[0]; i++) out[1 + i] = (u8)stageSlotAt(page, i);
        }
        return true;
    }

    // Project M's pages are only as long as their stages.
    int stagePageRoom(const u8* saved, int page)
    {
        return stageDesign() == STAGES_PPLUS ? STAGE_PAGE_MAX : saved[PAGE_SIZE * page];
    }

    void writeStagePage(int page, const u8* slots, int n)
    {
        if (stageDesign() == STAGES_PROJECT_M) {
            writeProjectMPage(page, slots, n);
            return;
        }
        if (stageDesign() != STAGES_PPLUS) return;
        u8* p = (u8*)(V32_PAGES + PAGE_SIZE * page);
        p[0] = (u8)n;
        memcpy(p + 1, slots, n);
    }

    void restoreStagePages(const u8* saved)
    {
        if (stageDesign() == STAGES_PPLUS) {
            memcpy((void*)V32_PAGES, saved, STAGE_PAGES * PAGE_SIZE);
            return;
        }
        for (int page = 0; page < STAGE_PAGES; page++)
            writeStagePage(page, saved + PAGE_SIZE * page + 1, saved[PAGE_SIZE * page]);
    }

    static u32 rssPath()
    {
        if (olderDesign()) return OLD_STAGE_PATH;
        return hasRssPath(V32_PATH) ? V32_PATH : 0;
    }
    // P+'s designs: page p at +6p, a StageMask of the page's positions.
    static u32 pageSwitch() { return olderDesign() ? OLD_STAGE_SWITCH : V32_SWITCH; }

    // Project M's design (SSSbuttons.asm, Random.asm): a bit per slot, in a table of
    //   +0   u8[3], big endian: slots 31..41 (bit 0 = 31), and bit 10 (slot 41's) in the switch the
    //        stage builder's stages
    //   +4   u32: slots 0..30
    //   +8   u32: slots 43.. (strikes only: its random draws none of these)
    //   +0xC u32: strikes only, a timer
    // The switch is Brawl's own, in the save data; the byte before the strikes is the page index.
    static const u32 PM_SWITCH = 0x9017BE70, PM_STRIKES = 0x8053E570;
    static const int PM_SWITCH_BYTES = 8;
    static const u8 PM_BUILDER_BIT = 0x04;   // of byte +1
    struct SlotBits { u32 brawl, melee, more; };

    // The slots on some page whose bit in the page's mask is set.
    static SlotBits slotBits(const StageMask* on)
    {
        SlotBits b = {0, 0, 0};
        for (int page = 0; page < STAGE_PAGES; page++) {
            const int n = stagePageCount(page);
            for (int pos = 0; pos < n; pos++) {
                const bool set = pos < 31 ? (on[page].main >> pos) & 1 : (on[page].ext >> (pos - 31)) & 1;
                if (!set) continue;
                const int slot = stageSlotAt(page, pos);
                if (slot < 31) b.brawl |= 1u << slot;
                else if (slot < 43) b.melee |= 1u << (slot - 31);
                else if (slot < 75) b.more |= 1u << (slot - 43);
            }
        }
        return b;
    }

    static bool put8(u32 at, u8 v)
    {
        if (*(u8*)at == v) return false;
        *(u8*)at = v;
        return true;
    }
    static bool put16(u32 at, u16 v)
    {
        if (*(u16*)at == v) return false;
        *(u16*)at = v;
        return true;
    }
    static bool put32(u32 at, u32 v)
    {
        if (*(u32*)at == v) return false;
        *(u32*)at = v;
        return true;
    }
    static bool put24(u32 at, u32 v)
    {
        bool changed = put8(at, (u8)(v >> 16));
        changed |= put16(at + 1, (u16)v);
        return changed;
    }
    // Halfword stores: P+'s tables are only 2-aligned.
    static bool putPages(u32 at, const StageMask* m, u16 flip)
    {
        bool changed = false;
        for (int page = 0; page < STAGE_PAGES; page++, at += 6) {
            changed |= put16(at, (u16)(m[page].ext ^ flip));
            changed |= put16(at + 2, (u16)((m[page].main >> 16) ^ flip));
            changed |= put16(at + 4, (u16)(m[page].main ^ flip));
        }
        return changed;
    }

    bool stageTables() { return stageDesign() != STAGES_NONE; }

    void setStageSwitch(const StageMask* on)
    {
        if (!stageTables()) return;
        if (stageDesign() != STAGES_PROJECT_M) {
            putPages(pageSwitch(), on, 0);
            return;
        }
        const SlotBits b = slotBits(on);
        const bool builder = builderRandom();
        put24(PM_SWITCH, b.melee);
        put32(PM_SWITCH + 4, b.brawl);
        setBuilderRandom(builder);
    }

    bool setStageStrikes(const StageMask* on)
    {
        if (!stageTables()) return false;
        if (stageDesign() != STAGES_PROJECT_M) return putPages(rssPath() + PATH_TO_STRIKE, on, 0xFFFF);
        const SlotBits b = slotBits(on);
        bool changed = put24(PM_STRIKES, ~b.melee);
        changed |= put32(PM_STRIKES + 4, ~b.brawl);
        changed |= put32(PM_STRIKES + 8, ~b.more);
        return changed;
    }

    void clearStageStrikes()
    {
        if (!stageTables()) return;
        if (stageDesign() == STAGES_PROJECT_M) memset((void*)PM_STRIKES, 0, 16);
        else memset((void*)(rssPath() + PATH_TO_STRIKE), 0, STAGE_PAGES * 6);
    }

    void saveStageSwitch(u8* out)
    {
        if (!stageTables()) return;
        if (stageDesign() == STAGES_PROJECT_M) memcpy(out, (const void*)PM_SWITCH, PM_SWITCH_BYTES);
        else memcpy(out, (const void*)pageSwitch(), STAGE_SWITCH_BYTES);
    }

    void restoreStageSwitch(const u8* in)
    {
        if (!stageTables()) return;
        if (stageDesign() == STAGES_PROJECT_M) memcpy((void*)PM_SWITCH, in, PM_SWITCH_BYTES);
        else memcpy((void*)pageSwitch(), in, STAGE_SWITCH_BYTES);
    }

    // P+'s designs keep it as bit 0 of a byte after the strikes.
    bool builderRandom()
    {
        if (!stageTables()) return false;
        if (stageDesign() == STAGES_PROJECT_M) return (*(const u8*)(PM_SWITCH + 1) & PM_BUILDER_BIT) != 0;
        return (*(const u8*)(rssPath() + PATH_TO_BONUS) & 1) != 0;
    }

    void setBuilderRandom(bool on)
    {
        if (!stageTables()) return;
        const bool pm = stageDesign() == STAGES_PROJECT_M;
        u8* at = (u8*)(pm ? PM_SWITCH + 1 : rssPath() + PATH_TO_BONUS);
        const u8 bit = pm ? PM_BUILDER_BIT : 1;
        *at = (u8)(on ? *at | bit : *at & ~bit);
    }

    u32 stageStrikePageIndex()
    {
        if (!stageTables()) return 0;
        return stageDesign() == STAGES_PROJECT_M ? PM_STRIKES - 1 : rssPath() + PATH_TO_PAGE_INDEX;
    }

    bool secretStageLists() { return stageDesign() != STAGES_PROJECT_M; }

    // (build.h) sora_menu_rule's table of the bit of each Brawl tile (u32; the Melee tiles' are in
    // order), where P+'s older design has its switch.
    static const u32 TILE_BITS = OLD_STAGE_SWITCH;
    bool ownSwitchPage() { return stageDesign() == STAGES_PROJECT_M; }
    int ownSwitchKind(int tile)
    {
        if (tile < 0 || tile > 40) return -1;
        return stageKindOfSlot(tile < 31 ? *(const int*)(TILE_BITS + 4 * tile) : tile);
    }
    u32 stageRandomLast() { return stageDesign() == STAGES_PPLUS ? V32_PATH + PATH_TO_LAST : 0; }

    static int altCostumes()
    {
        if (hiddenAltRequests()) return ALTS_HIDDEN_SETS;
        return *(const u32*)PPLUS_ALT_HOOK >> 26 == 18 ? ALTS_PPLUS : ALTS_NONE;
    }

    void setAltCostumes(const u8* alt)
    {
        switch (altCostumes()) {
        case ALTS_HIDDEN_SETS: {
            u8* req = hiddenAltRequests();
            for (int i = 0; i < 4; i++) req[i] = alt[i];
            break;
        }
        case ALTS_PPLUS:
            for (int i = 0; i < 4; i++) *(volatile u32*)(PPLUS_ALT_WORDS + i * PPLUS_ALT_STEP) = alt[i];
            break;
        }
    }

    // P+'s ASL Helper (LegacyTE/ASLHelper.asm): its hook at 0x800B99FC keeps the buttons held on
    // the stage select in a word of the function it replaced (0x800B9EA2), which P+'s stage file
    // loader reads. Without that hook the address is the game's own code (Brawl's disc:
    // `stw r0,0x20(r30)`), so the word is written only where the hook is.
    static const u32 ASL_HOOK = 0x800B99FC, ASL_BUTTONS = 0x800B9EA2;
    static bool stageAlternates() { return (*(const u32*)ASL_HOOK >> 26) == 18; }

    // (build.h) A branch at P+'s "Reflect is Bunny" hook in sqSpMelee (sora_scene, loaded for good).
    static const u32 PPLUS_SPECIAL_HOOK = 0x806DF23C;
    bool pplusSpecial() { return (*(const u32*)PPLUS_SPECIAL_HOOK >> 26) == 18; }

    // (build.h) A branch at P+'s Teams.asm hook in sqVsMelee::setupMelee (sora_scene, loaded for
    // good); Brawl's own code there is the `lbz` of gmSelCharData+0x33.
    static const u32 TEAM_KINDS_HOOK = 0x806DCEF8;
    bool teamKinds() { return (*(const u32*)TEAM_KINDS_HOOK >> 26) == 18; }

    // (build.h) P+'s "Ignore Damage Gauge Setting" (Project+/L-Cancel.asm): `li r3, 1` over the
    // game's own code at 0x8005063C, so the damage is shown whatever the set rule's +0xC says.
    static const u32 DAMAGE_GAUGE_READ = 0x8005063C, LI_R3_1 = 0x38600001;
    bool damageAlwaysShown() { return *(const u32*)DAMAGE_GAUGE_READ == LI_R3_1; }
    bool lCancelRules() { return damageAlwaysShown(); }

    // (build.h) The hook's branch (sora_melee, loaded for good) to the code: `lwz r4,0x10(r4)`
    // (gmSelCharData) and `addi r4,r4,0xDE` (its first record's handicap) are its 4th and 6th words.
    static const u32 BUFFER_HOOK = 0x8085B784;
    bool handicapIsBuffer()
    {
        const u32 w = *(const u32*)BUFFER_HOOK;
        if ((w >> 26) != 18 || (w & 3)) return false;
        const u32 code = BUFFER_HOOK + (((s32)(w << 6)) >> 6);
        if (code < 0x80003000 || code >= 0x81800000 - 24) return false;
        return ((const u32*)code)[3] == 0x80840010 && ((const u32*)code)[5] == 0x388400DE;
    }

    // (build.h) Brawl Minus's "Buffered Dashes" (the card's Source/codes/Minus/PSA.asm, at
    // 0x807812DC in sora_melee, loaded for good): when a fighter goes into a walk (1) or a slow turn
    // (6) and the stick was flicked in the last 10 frames, it makes that a dash (3) or a dash turn
    // (7). It does so only for transitions checked without a kind filter: r25 points at that filter,
    // a halfword on the caller's stack (Brawl reads it with lha, 0x807B5D80), and the code tests it
    // with lwz, so with the two bytes after it, which nothing sets. They are 0 most of the time and
    // otherwise what earlier calls and interrupts left there, which differs between two machines: one
    // dashed, the other walked, and the game desynced. With lha it tests the filter alone.
    static const u32 BUFFERED_DASHES = 0x807812DC, LWZ_R4_R25 = 0x80990000, LHA_R4_R25 = 0xA8990000;
    void repairBufferedDashes()
    {
        const u32 code = branchTarget(BUFFERED_DASHES);
        if (!code) return;
        const u32* w = (const u32*)code;   // cmplwi r3,1 / bne / lwz r4,0(r25) / cmpwi r4,0
        if (w[0] == 0x28030001 && w[2] == LWZ_R4_R25 && w[3] == 0x2C040000 && w[5] == 0x83980000)
            writeWord(code + 8, LHA_R4_R25);
    }

    // (build.h) Bug report #679. A fighter's module file comes from a table of names by fighter
    // kind, which sora_melee's loader reads at 0x8084E59C (`lis r3` / `rlwinm r0,r4,2` / `addi
    // r3,r3` / `lwzx r4,r3,r0`): Brawl's own at 0x80AD80A0, a char* per kind into its strings,
    // where Pokémon Trainer and its three Pokémon (kinds 0x1C-0x1F) share one "ft_poke.rel".
    // BrawlEx points that code at its own table (Combo Mode 1.2.1's at 0x817C82C0), a 32-byte
    // buffer per kind filled at boot from Brawl's names or the kind's FighterConfig.
    //
    // P+'s "Solo Pokemon Trainer Pokemon" (Project+/PokeTrainer.asm) makes each Pokémon a
    // fighter of its own (`byte 0x6C @ $8082C5DB`) and points kinds 0x1D-0x1F at their own
    // copies of the module (ft_pokelizardon.rel, ft_pokezenigame.rel, ft_pokefushigisou.rel:
    // ft_poke.rel with the other two Pokémon's few functions stubbed out); REX and Cobalt name
    // the same files in their FighterConfig (Fighter1D-1F.dat). Combo Mode 1.2.1 has the byte
    // and the files on its card, but its PokeTrainer.asm lacks the names and it has no
    // FighterConfig for those kinds, so its Pokémon all loaded one ft_poke.rel. Two of them in a
    // match shared it, in the overlay heap of the slot that loaded first; when that player then
    // picked another fighter while the other Pokémon stayed (fighters unchanged on the CSS stay
    // loaded), the module was still in that heap and the new fighter's did not fit:
    // "gfModule::create Error : Can't Alloc Heap Buffer", PPCHalt, the game closed (Dolphin
    // too). So on a build with that byte, a Pokémon still named "ft_poke.rel" gets P+'s name: in
    // its own buffer where the kind has one (BrawlEx), else pointed at the name (Brawl's table,
    // as P+ does). The same on every machine: the same plugin, the same card.
    static const u32 SOLO_POKEMON_BYTE = 0x8082C5DB;
    static const u32 MODULE_NAME_LOOKUP = 0x8084E59C;
    static const int KIND_POKE_LIZARDON = 0x1D;   // then Zenigame 0x1E, Fushigisou 0x1F
    static const char* const POKEMON_MODULES[3] = {"ft_pokelizardon.rel", "ft_pokezenigame.rel",
                                                   "ft_pokefushigisou.rel"};

    static u32 moduleNames()
    {
        u32 hi = *(const u32*)MODULE_NAME_LOOKUP, lo = *(const u32*)(MODULE_NAME_LOOKUP + 8);
        if ((hi & 0xFFFF0000) != 0x3C600000 || (lo & 0xFFFF0000) != 0x38630000) return 0;   // lis r3 / addi r3,r3
        u32 t = (hi << 16) + (u32)(s32)(s16)(lo & 0xFFFF);
        return isPtr(t) && isPtr(t + 4 * 0x40) ? t : 0;
    }

    void soloPokemonModules()
    {
        if (*(const u8*)SOLO_POKEMON_BYTE != 0x6C) return;
        const u32 t = moduleNames();
        if (!t) return;
        char** names = (char**)(t + 4 * KIND_POKE_LIZARDON);
        for (int i = 0; i < 3; i++) {
            char* p = names[i];
            if (!isPtr((u32)p) || strcmp(p, "ft_poke.rel") != 0) continue;
            // The next kind's name starts where this one's room ends (BrawlEx: 0x20 on); Brawl's
            // strings are shared or packed, too short for the longer name.
            const s32 room = (s32)((u32)names[i + 1] - (u32)p);
            if (room > (s32)strlen(POKEMON_MODULES[i]) && room <= 0x100) strcpy(p, POKEMON_MODULES[i]);
            else names[i] = (char*)POKEMON_MODULES[i];
        }
    }

    bool setStageAlternate(u16 buttons)
    {
        if (!stageAlternates()) return false;
        *(u16*)ASL_BUTTONS = buttons;
        return true;
    }

    // ---------------------------------------------------------------------------------------
    // The profile and the contract (build.h).
    // P+'s Code Menu (online_menu.cpp): loaded at 0x804E0000, its header's +4 the main page.
    static bool codeMenu()
    {
        u32 page = *(const u32*)0x804E0004;
        return page > 0x804E0000 && page < 0x804F0000;
    }
    // The File Patch Code's folder ("/Project+/", "/Cobalt/./"), which names the build to mm
    // (Dolphin's GameBuild): a path of at least a letter between slashes.
    static bool cardFolder()
    {
        const char* p = (const char*)0x80406920;
        return p[0] == '/' && p[1] > ' ' && p[1] != '/';
    }

    u32 profile()
    {
        const u32 design = (u32)stageDesign();
        u32 w = design | ((u32)altCostumes() << 2) | (codeMenu() ? 0x10 : 0) | (stageAlternates() ? 0x20 : 0);
        w |= cardFolder() ? 0x40 : 0x400;
        w |= slotTable() ? 0x80 : 0x100;
        if (design == STAGES_NONE) w |= 0x200;
        // A build of a kind this variant leaves to another (variant.h): BrawlEx's slot search
        // (one slot a turn where Brawl's and P+'s compare eight: slotCount) under Project+'s own
        // plugin, whose RANDOM and alt costumes would be P+'s; P+'s older stage select under a
        // plugin that knows v3.2's alone.
        if (!PPON_BRAWLEX && (*(const u32*)(TO_SELCH + 0x2C) >> 26) != 34) w |= 0x800;
        if (!PPON_OLD_STAGE_SELECT && hasRssPath(OLD_STAGE_PATH)) w |= 0x800;
        return w | ((u32)PPON_VARIANT << 16);
    }

    bool conforms() { return (profile() & 0xFF00) == 0; }

    const char NOT_ONLINE[] = "This game can't play online here.";
}
