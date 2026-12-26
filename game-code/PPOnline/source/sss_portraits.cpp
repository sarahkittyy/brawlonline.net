// Ranked's stage select shows who plays whom (the user's, 2026-10-16: game 1's strikes start the
// moment the queue pops, so the opponent's character was never seen before striking). Left and
// right of the stage preview stands each player's card as the CSS shows it (the game's own
// elements), in the colour of the port that player gets in
// the match, the account name on its plate; this player on the left. Games 2+ show that game's
// characters (both are picked before the stages). A room's 1v1 set shows them too (bug report
// #668: from game 2 the loser picks after the winner and goes straight to the stage select, so
// the winner struck without ever seeing the loser's character); a room set of more players, a
// room game outside a set and the rest of Unranked show none.
//
// A player locked in on RANDOM gets the CSS's RANDOM card on both machines (the user's,
// 2026-10-16): the character is drawn at lock-in, and that player sees only RANDOM until the
// match. The CSS's frames for it, read off a live CSS with the coin on RANDOM (getStockFrameID has
// no CharNo for it): Cname4 PAT0 501, Cmark4 PAT0 30 and CLR0 5 (grey, whatever the port), and
// the portrait MenSelchrFaceB.501, which is in the CSS file itself (no portrait file).
//
// The players come with Dolphin's step (GameStep pv, each with its in-game port: a room's players
// sit on their slots' ports, so a room's 1v1 can be P2 and P4).
//
// The card is the CSS's own: the MuObjects muSelCharPlayerArea makes (area +0xB0..+0xD0, measured
// on a live CSS) from the main brres of P+'s /menu2/sc_selcharacter.pac, each given its
// "<model>__0" animations at the frames the CSS leaves them on:
//   Cbase4 (the striped base: VIS0 / CHR0 15, the end of its intro; CLR0 the port), Cplynm4 (the
//   name plate: PAT0 the port), Cmark4 (the series symbol: PAT0 fn_800AF6F0(stock) + 1, as
//   dispMarkKind; CLR0 the port), Cchar4 (the portrait: CLR0 0), Cchareff4 (CLR0 20), Cname4 (the
//   character's name: PAT0 CharNo * 10 + 1, as setCharPic), Centry4 (CLR0 0), Chuman4 (VIS0 2,
//   CHR0 1, PAT0 0, CLR0 0).
// The portrait goes onto Cchar4's materials Card06 and Card006_sdw as setCharPic puts it
// (sel_char text+0x14B68: MuObject fn_800B7224(obj, the material's index, "MenSelchrFaceB.%03d",
// the portrait file)), from P+'s /menu/common/char_bust_tex/MenSelchrFaceB<CharNo>0.brres (P+'s
// AsyncRSP plugin's files; CharNo = muMenu::getStockFrameID(exchangeMuSelchkind2MuStockchkind(
// selchkind)), the texture CharNo * 10 + 1 + the costume).
//
// The files are read through the game's file system (gfFileIOHandle::readRequest, asynchronous,
// so P+'s SD redirection applies and nothing stalls): the CSS file into Fighter4Resoruce, the
// portraits into Fighter3Resoruce (the two fighter heaps a 1v1 never uses; nothing of a match is
// loaded during its stage select), and the CSS file is decompressed into Fighter3Resoruce a
// slice per frame (CXReadUncompLZ, P+'s LZ). The cards are MuObjects in the stage select's scene
// group (as its own, heap MenuInstance), deleted in the stage select task's destructor before
// Brawl deletes its own, and every file freed then.
//
// A portrait that does not come (Sarah's board, 2026-10-29: a Ranked set's game 2 showed the
// opponent's Mario card with no portrait on their opponent's Windows machine, not reproduced in
// the harness): a read that fails is asked once more, into Fighter4Resoruce (the CSS file's,
// freed once decompressed), and a costume the portrait file has no texture for shows the
// character's first. Either is written to the log (OSReport, "sss cards: ...").
//
// Ranked's rank badges (card 2177): each player's badge (the launcher's art, rank_badge_art.h)
// stands over the pencil at the left end of their plate, no number, 40 of the screen's 480 lines
// tall on P+'s cards as on the CSS (badgeAt, in the card's units: the card's scale makes it
// smaller on a build whose cards are). Dolphin says which (GameStep pvBadge): none while placing,
// none at all unless the player's Ranked Opponent is Full (Name Only and Blind show neither theirs
// nor this player's), and this player's own only with Show Ranking on. How they are drawn: at
// "The rank badges" below.
//
// Ranked's Blind (GameStep hiddenNames): the opponent's name under their damage is "[Hidden]"
// (match_hud.cpp reads hiddenNames()); on the plate Dolphin already sends "????".
#include <OS/OSCache.h>
#include <OS/OSError.h>
#include <string.h>

#include <mu/mu_msg.h>

#include "build.h"
#include "layout.h"
#include "online.h"
#include "online_menu.h"
#include "ppom.h"
#include "sss_cursors.h"
#include "sss_strike_hint.h"
#ifndef WII_NATIVE
#include "rank_badge_art.h"
#endif
#include "sss_portraits.h"
#include "skins.h"

extern "C" int sprintf(char* buf, const char* fmt, ...);

// Tests and tuning (harness, through PPOnlineMain.map). Side 0 is this player (left).
extern "C" struct SssPortraitsDebug {
    u32 shown;           // stage selects the cards were made on
    u32 loads;           // files requested
    u32 failed;          // files, textures or objects missing
    u32 made;            // cards made
    u32 deleted;         // cards deleted with the stage select
    u32 freed;           // files freed
    u16 texNo[2];        // per side: the portrait shown (MenSelchrFaceB.<n>), 0 none
    u8 port[2];          // per side: the in-game port (its colour), 0xFF none
    u8 state;            // 0 idle, 1 reading, 2 decompressing, 3 ready, 4 shown
    u8 remake;           // nonzero: delete the cards and make them again (cleared)
    float pos[2][3];     // per side: where the card stands (the stage select's units); set from
    float scale;         // the build's layout (g_sssCards) when the cards are made, then free to tune
    s32 plateFrame;      // Cplynm4's PAT0 frame (-1: the port's)
    u32 objs;            // the card objects alive
    u32 obj[2][8];       // per side: the card's MuObjects (PARTS order)
    u8 dropRead;         // tests: bit n set, side n's first portrait read is taken as failed
    u8 retried;          // portrait reads asked again
    u8 fallbacks;        // costumes shown as the character's first
    u8 pad;
    // Ranked's badges (card 2177), per side: the badge drawn (rank_badge_art.h 1..19, 0 none: from
    // GameStep pvBadge when the stage select starts, then free to tune), frames
    // drawn, and the ports whose HUD name is hidden (GameStep hiddenNames).
    u8 badge[2];
    u8 hiddenNames;
    u8 pad2;
    u32 badgeDrawn[2];
    float badgeAt[3];    // the badge's centre x, y and its height, in the card's units (set as the
                         // cards are made, by build; tunable after)
} g_sssPortraits = {0, 0, 0, 0, 0, 0, {0, 0}, {0xFF, 0xFF}, 0, 0,
                    {{-29.4f, 0.0f, 0.0f}, {30.0f, 0.0f, 0.0f}}, 0.92f,
                    -1, 0, {{0}, {0}}, 0, 0, 0, 0,
                    {0, 0}, 0, 0, {0, 0}, {-6.2f, -8.1f, 4.65f}};

namespace SssPortraits {

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x93400000); }

    // ---- The players ------------------------------------------------------------------------
    static PPOM::GameStep::PreviewPlayer s_pv[2];   // kept for this stage select
    static int s_pvPort[2];                          // each one's in-game port
    static bool s_havePreview = false;

    // Ranked's step, or a room set's on its stage select (OnlineMenu::rankedStep).
    const PPOM::GameStep* previewStep()
    {
        const PPOM::GameStep* st = OnlineMenu::rankedStep();
        return st && st->pvCount ? st : NULL;
    }

    // The other player's entry is that machine's bytes: only what this CSS could lock in.
    static bool validPlayer(const PPOM::GameStep::PreviewPlayer& pv)
    {
        if (pv.present != 1 || !OnlineMenu::selectableCharKind(pv.charKind)) return false;
        return (pv.costume & PPOM::COSTUME_ALTS) != PPOM::COSTUME_ALTS;
    }

    static const PPOM::GameStep::PreviewPlayer* sidePlayer(int side, int* port)
    {
        for (int k = 0; k < 2; k++) {
            if (validPlayer(s_pv[k]) && s_pvPort[k] >= 0 && s_pvPort[k] < 4 &&
                (s_pv[k].local ? 0 : 1) == side) {
                if (port) *port = s_pvPort[k];
                return &s_pv[k];
            }
        }
        return NULL;
    }

    // ---- The game's functions ---------------------------------------------------------------
    typedef int (*ExchangeFn)(int);
    static const ExchangeFn GM_TO_SELCH = (ExchangeFn)0x800AF708;     // exchangeGmCharacterKind2MuSelchkind
    static const ExchangeFn SELCH_TO_STOCK = (ExchangeFn)0x800AF82C;  // exchangeMuSelchkind2MuStockchkind
    static const ExchangeFn STOCK_FRAME = (ExchangeFn)0x800AF600;     // getStockFrameID
    static const ExchangeFn STOCK_MARK = (ExchangeFn)0x800AF6F0;      // the series symbol (dispMarkKind)
    static const int RANDOM_TEX = 501, RANDOM_MARK = 30, RANDOM_MARK_CLR = 5;   // the CSS's, on RANDOM

    static bool isRandom(const PPOM::GameStep::PreviewPlayer& pv) { return (pv.costume & PPOM::COSTUME_RANDOM) != 0; }

    typedef bool (*ReadRequestFn)(void* handle, const char* path, int heap, int length, int offset);
    typedef bool (*HandleBoolFn)(void* handle);
    typedef void* (*HandlePtrFn)(void* handle);
    typedef int (*HandleIntFn)(void* handle);
    typedef void (*HandleVoidFn)(void* handle);
    typedef void* (*AllocFn)(int heap, u32 size);
    typedef void (*FreeFn)(void* p);
    static const ReadRequestFn READ_REQUEST = (ReadRequestFn)0x80021498;   // gfFileIOHandle::readRequest(path, HeapType, len, off)
    static const HandleBoolFn IS_READY = (HandleBoolFn)0x80021F38;         // gfFileIOHandle::isReady
    static const HandlePtrFn GET_BUFFER = (HandlePtrFn)0x80021F94;         // gfFileIOHandle::getBuffer
    static const HandleIntFn GET_SIZE = (HandleIntFn)0x80021F88;           // gfFileIOHandle::getSize
    static const HandleVoidFn RELEASE = (HandleVoidFn)0x80021FAC;          // gfFileIOHandle::release (the request only)
    static const AllocFn HEAP_ALLOC = (AllocFn)0x800249E4;                 // gfHeapManager::alloc(HeapType, size)
    static const FreeFn HEAP_FREE = (FreeFn)0x80024A4C;                    // gfHeapManager::free
    static const int HEAP_FIGHTER3 = 20, HEAP_FIGHTER4 = 21, MENU_HEAP = 0x2A;

    typedef u32 (*UncompSizeFn)(const void* src);
    typedef void (*UncompInitFn)(void* ctx, void* dst);
    typedef s32 (*UncompReadFn)(void* ctx, const void* src, u32 len);
    static const UncompSizeFn CX_SIZE = (UncompSizeFn)0x80205FD8;          // CXGetUncompressedSize
    static const UncompInitFn CX_INIT_LZ = (UncompInitFn)0x80205554;       // CXInitUncompContextLZ
    static const UncompReadFn CX_READ_LZ = (UncompReadFn)0x80205860;       // CXReadUncompLZ: 0 done, <0 error

    typedef u8* (*CreateFn)(void* modelRes, const char* name, int priority, void* texRes, int heap);
    typedef void (*NameFn)(u8* obj, const char* name);
    typedef void (*FrameFn)(u8* obj, float frame);
    typedef void (*MtxIdentFn)(float* m);
    typedef void (*MtxSrtFn)(float* m, const float* scale, const float* rot, const float* trans);
    typedef void (*SetMtxFn)(void* scnObj, int type, const float* m);
    typedef void (*ResInitFn)(void* resFile);
    typedef u32 (*GetResMatFn)(void* resMdl, const char* name);
    typedef void (*SetTexFn)(u8* obj, u32 matIndex, const char* texName, void* texRes);
    typedef void (*SetVisFn)(void* scnObj, bool vis);
    typedef void* (*DtorFn)(u8* task, int flags);
    static const CreateFn MU_CREATE = (CreateFn)0x800B2394;            // MuObject::create(ResFile*, name, ...)
    static const NameFn CHANGE_ANIM = (NameFn)0x800B534C;              // MuObject::changeAnimN
    static const NameFn CHANGE_CLR_ANIM = (NameFn)0x800B50CC;          // MuObject::changeClrAnimN
    static const FrameFn SET_FRAME_VIS = (FrameFn)0x800B784C;          // MuObject::setFrameVisible (anim +0x08)
    static const FrameFn SET_FRAME_NODE = (FrameFn)0x800B7798;         // (anim +0x0C, CHR0)
    static const FrameFn SET_FRAME_TEX = (FrameFn)0x800B7900;          // MuObject::setFrameTex (anim +0x10, PAT0)
    static const FrameFn SET_FRAME_COL = (FrameFn)0x800B7A18;          // MuObject::setFrameMatCol (anim +0x18, CLR0)
    static const MtxIdentFn MTX_IDENTITY = (MtxIdentFn)0x8003E35C;
    static const MtxSrtFn MTX_SRT = (MtxSrtFn)0x8003F0FC;              // as MuObject::setPos builds its matrix
    static const SetMtxFn SET_MTX = (SetMtxFn)0x801AAF04;              // ScnObj::SetMtx(MTX_LOCAL)
    static const ResInitFn RES_INIT = (ResInitFn)0x8018EA08;           // nw4r::g3d::ResFile::Init
    static const GetResMatFn GET_RES_MAT = (GetResMatFn)0x8018F258;    // nw4r::g3d::ResMdl::GetResMat(name)
    static const SetTexFn SET_TEX = (SetTexFn)0x800B7224;              // the material's texture, as setCharPic
    static const SetVisFn SET_VIS = (SetVisFn)0x80043D20;              // nwSMSetVisibility

    // The names, as the CSS writes a name tag on a card's plate: muSelCharPlayerArea's message
    // (sel_char text+0x11524: MuMsg::create(3, MenuInstance, 0x2B), its window 0 attached to
    // Chuman4's ScnMdl, text node 0, size 0.0625, face 1), the window's own settings otherwise.
    // One window per card. An attach chains the message into the model's draw callback
    // (ScnMdlSimple+0xD4): put back before the message is deleted.
    typedef MuMsg* (*MsgCreateFn)(u32, u32, u32);
    typedef void (*MsgAllocFn)(MuMsg*, u32 size, u32 count);
    typedef void (*MsgAttachFn)(MuMsg*, u32 window, void* scnMdl, u32 textNode, float size);
    typedef void (*MsgSetFaceFn)(MuMsg*, u32 window, u32 face);
    typedef void (*MsgDeleteFn)(MuMsg*, int);
    static const MsgCreateFn MSG_CREATE = (MsgCreateFn)0x800B8930;
    static const MsgAllocFn MSG_ALLOC = (MsgAllocFn)0x800B8B08;
    static const MsgAttachFn MSG_ATTACH = (MsgAttachFn)0x800B8C90;      // attachScnMdlSimple
    static const MsgSetFaceFn MSG_SET_FACE = (MsgSetFaceFn)0x800B9488;
    static const MsgDeleteFn MSG_DELETE = (MsgDeleteFn)0x800B8A0C;
    static MuMsg* s_msg = NULL;
    static u8* s_msgMdl[2];
    static u32 s_msgOldCallback[2], s_msgCallback[2];

    // ---- Files ------------------------------------------------------------------------------
    struct Read {
        u32 handle;          // gfFileIOHandle: its gfFileIORequest*
        bool pending;
        u8* buf;             // the file once read (freed by us)
        u32 size;
    };
    static Read s_cssRead, s_picRead[2];
    static u8* s_css = NULL;         // the decompressed CSS archive
    static u32 s_cssSize = 0, s_cssDone = 0;
    static u8 s_ctx[0x40] __attribute__((aligned(8)));   // CXUncompContextLZ
    static u32 s_cssRes = 0;         // its main brres (a ResFile value)
    static u32 s_picRes[2];          // the portrait files (ResFile values)
    static u16 s_texNo[2];
    static s16 s_charNo[2];          // the portrait file's CharNo, -1 none
    static bool s_picRetried[2];

    static void request(Read& r, const char* path, int heap)
    {
        r.handle = 0;
        r.buf = NULL;
        r.size = 0;
        r.pending = READ_REQUEST(&r.handle, path, heap, 0, 0);
        if (r.pending) g_sssPortraits.loads++;
        else g_sssPortraits.failed++;
    }

    static bool poll(Read& r)
    {
        if (!r.pending || !IS_READY(&r.handle)) return false;
        r.buf = (u8*)GET_BUFFER(&r.handle);
        r.size = (u32)GET_SIZE(&r.handle);
        RELEASE(&r.handle);
        r.handle = 0;
        r.pending = false;
        if (!isPtr((u32)r.buf) || r.size < 0x40) {
            r.buf = NULL;
            g_sssPortraits.failed++;
        }
        return true;
    }

    static void freeBuf(u8*& p)
    {
        if (!p) return;
        HEAP_FREE(p);
        p = NULL;
        g_sssPortraits.freed++;
    }

    // An ARC's entry (Brawl's archive: "ARC\0", u16 count at +6, entries from +0x40, a 0x20
    // header {u16 type, u16 index, u32 size} each, 0x20-aligned) that is a brres holding `model`.
    static u32 arcBres(const u8* arc, u32 size, const char* model)
    {
        if (size < 0x40 || *(const u32*)arc != 0x41524300) return 0;
        u16 n = *(const u16*)(arc + 6);
        u32 off = 0x40;
        for (u16 i = 0; i < n && off + 0x20 <= size; i++) {
            u32 sz = *(const u32*)(arc + off + 4);
            const u8* e = arc + off + 0x20;
            if (sz > size - off - 0x20) return 0;
            if (*(const u32*)e == 0x62726573 /* bres */ && bresHas(e, sz, "3DModels(NW4R)", model)) return (u32)e;
            off += 0x20 + ((sz + 0x1F) & ~0x1Fu);
        }
        return 0;
    }

    // nw4r's dictionaries: the root's at +0x18 ("root" at +0x10), {u32 size, u32 n, then n + 1
    // entries of 0x10}, each entry's name and data offsets (+8, +12) from its dictionary's start.
    // The offsets are signed (nw4r adds them): a file can keep its names before the dictionary,
    // as REX Raturdays' sc_selcharacter.pac does (every name offset of its card models'
    // dictionary is negative), so any offset is taken that lands inside the file.
    bool bresHas(const u8* b, u32 size, const char* group, const char* name)
    {
        if (size < 0x40 || *(const u32*)(b + 0x10) != 0x726F6F74 /* root */) return false;
        const u8* end = b + size;
        const u8* root = b + 0x18;
        u32 n = *(const u32*)(root + 4);
        for (u32 i = 1; i <= n && i < 16; i++) {
            const u8* e = root + 8 + 0x10 * i;
            s32 no = *(const s32*)(e + 8), dof = *(const s32*)(e + 12);
            const char* g = (const char*)(root + no);
            const u8* d = root + dof;
            if (no == 0 || (const u8*)g < b || (const u8*)g >= end || d < b || d + 8 > end) continue;
            if (strcmp(g, group) != 0) continue;
            u32 m = *(const u32*)(d + 4);
            for (u32 k = 1; k <= m && k < 1024 && d + 8 + 0x10 * (k + 1) <= end; k++) {
                s32 fn = *(const s32*)(d + 8 + 0x10 * k + 8);
                const char* f = (const char*)(d + fn);
                if (fn != 0 && (const u8*)f >= b && (const u8*)f < end && strcmp(f, name) == 0) return true;
            }
        }
        return false;
    }

    // ---- The cards --------------------------------------------------------------------------
    enum { F_NONE = -1, F_PORT = -2, F_MARK = -3, F_NAME = -4, F_PLATE = -5 };
    // portClr: the part's colour animation is "<model>__<port>" (its CLR0s __0..__3+), not __0.
    // priority: the CSS's draw priority for the part (its ScnObj +0xD0 / +0xD1, opaque and
    // translucent, measured; MuObject::create's priority). The parts lie in one plane: at one
    // priority for all they z-fought, worst with the C-stick tilting the stage select's camera
    // (the user's, 2026-10-16).
    struct Part { const char* model; s16 vis, node, pat, clr; bool portClr; u8 priority; };
    static const Part PARTS[] = {
        {"MenSelchrCbase4_TopN", 15, 15, F_NONE, F_PORT, false, 0x0C},
        {"MenSelchrCplynm4_TopN", F_NONE, F_NONE, F_PLATE, F_NONE, false, 0x0D},
        {"MenSelchrCmark4_TopN", F_NONE, F_NONE, F_MARK, F_PORT, false, 0x0D},
        {"MenSelchrCchar4_TopN", F_NONE, F_NONE, F_NONE, 0, false, 0x0F},
        {"MenSelchrCchareff4_TopN", F_NONE, F_NONE, F_NONE, 20, false, 0x15},
        {"MenSelchrCname4_TopN", F_NONE, F_NONE, F_NAME, F_NONE, false, 0x10},
        {"MenSelchrCentry4_TopN", F_NONE, F_NONE, F_NONE, 0, true, 0x10},
        {"MenSelchrChuman4_TopN", 2, 1, 0, 0, true, 0x11},
    };
    static const int N_PARTS = sizeof(PARTS) / sizeof(PARTS[0]);
    static const int MARK_PART = 2, PORTRAIT_PART = 3;
    static u8* s_obj[2][N_PARTS];
    static u8* s_task = NULL;
    static DtorFn s_origDtor = NULL;

    static u8* stageSelectTask()
    {
        u32 mgr = *(u32*)0x805A0060;
        u32 scene = isPtr(mgr) ? *(u32*)(mgr + 4) : 0;
        u32 task = isPtr(scene) ? *(u32*)(scene + 0x3AC) : 0;
        return isPtr(task) ? (u8*)task : NULL;
    }

    // A frame on one of the object's animations (anim +slot), held there: rate 0 (FrameCtrl at
    // +0x18 of nw4r's AnmObj: frame, rate, start, end).
    static void setFrame(u8* obj, u32 slot, FrameFn set, float frame)
    {
        u8* anim = *(u8**)(obj + 0x14);
        if (!isPtr((u32)anim)) return;
        u8* a = *(u8**)(anim + slot);
        if (!isPtr((u32)a)) return;
        set(obj, frame);
        *(float*)(a + 0x1C) = 0.0f;
    }

    static void place(int side)
    {
        float m[12];
        float k = g_sssPortraits.scale;
        float sc[3] = {k, k, k};
        float rot[3] = {0, 0, 0};
        MTX_IDENTITY(m);
        MTX_SRT(m, sc, rot, g_sssPortraits.pos[side]);
        for (int i = 0; i < N_PARTS; i++) {
            u8* obj = s_obj[side][i];
            if (!obj) continue;
            SET_MTX(*(void**)(obj + 0xC), 0, m);
            u8* scn = *(u8**)(obj + 0x10);
            if (!isPtr((u32)scn)) continue;
            typedef void (*ProcFn)(u8*, int, int);
            ((ProcFn)(*(u32*)(*(u32*)scn + 0x20)))(scn, 2, 0);
            ((ProcFn)(*(u32*)(*(u32*)scn + 0x20)))(scn, 5, 0);
        }
    }

    static const int PLATE_PART = 7;   // Chuman4

    static void writeName(int side, const PPOM::GameStep::PreviewPlayer& pv)
    {
        u8* plate = s_obj[side][PLATE_PART];
        u8* mdl = plate ? *(u8**)(plate + 0x10) : NULL;
        if (!isPtr((u32)mdl)) return;
        if (!s_msg) {
            s_msg = MSG_CREATE(3, MENU_HEAP, 0x2B);
            if (!s_msg) return;
            MSG_ALLOC(s_msg, 0x100, 2);
        }
        s_msgMdl[side] = mdl;
        s_msgOldCallback[side] = *(u32*)(mdl + 0xD4);
        MSG_ATTACH(s_msg, side, mdl, 0, 0.0625f);
        MSG_SET_FACE(s_msg, side, 1);
        s_msgCallback[side] = *(u32*)(mdl + 0xD4);
        char name[PPOM::NAME_LEN * 3 + 1];
        PPOM::u16ToUtf8(name, sizeof(name), pv.name, PPOM::NAME_LEN);
        if (!name[0]) strcpy(name, pv.local ? "You" : "Opponent");
        s_msg->printf(side, "%s", name);
    }

    static void deleteNames()
    {
        if (!s_msg) return;
        for (int side = 0; side < 2; side++) {
            u8* mdl = s_msgMdl[side];
            if (mdl && *(u32*)(mdl + 0xD4) == s_msgCallback[side]) *(u32*)(mdl + 0xD4) = s_msgOldCallback[side];
            s_msgMdl[side] = NULL;
        }
        MSG_DELETE(s_msg, 1);
        s_msg = NULL;
    }

    static void makeCard(u8* task, int side)
    {
        int port = -1;
        const PPOM::GameStep::PreviewPlayer* pv = sidePlayer(side, &port);
        if (!pv || !s_cssRes) return;
        bool random = isRandom(*pv);
        int stock = SELCH_TO_STOCK(GM_TO_SELCH(pv->charKind));
        int charNo = STOCK_FRAME(stock);
        float portF = (float)(port + 1);
        float markF = random ? (float)RANDOM_MARK : (float)(STOCK_MARK(stock) + 1);
        float nameF = random ? (float)RANDOM_TEX : (float)(charNo * 10 + 1);
        float plateF = g_sssPortraits.plateFrame >= 0 ? (float)g_sssPortraits.plateFrame : portF;
        u8* group = *(u8**)(task + 0x50);
        for (int i = 0; i < N_PARTS; i++) {
            const Part& p = PARTS[i];
            u8* obj = MU_CREATE(&s_cssRes, p.model, p.priority, &s_cssRes, MENU_HEAP);
            if (!isPtr((u32)obj)) {
                g_sssPortraits.failed++;
                continue;
            }
            s_obj[side][i] = obj;
            g_sssPortraits.obj[side][i] = (u32)obj;
            g_sssPortraits.objs++;
            char anim[48];
            sprintf(anim, "%s__0", p.model);
            CHANGE_ANIM(obj, anim);
            if (p.portClr && port > 0) {
                sprintf(anim, "%s__%d", p.model, port);
                CHANGE_CLR_ANIM(obj, anim);
            }
            const s16 want[4] = {p.vis, p.node, p.pat, p.clr};
            const u32 slots[4] = {0x08, 0x0C, 0x10, 0x18};
            const FrameFn sets[4] = {SET_FRAME_VIS, SET_FRAME_NODE, SET_FRAME_TEX, SET_FRAME_COL};
            for (int k = 0; k < 4; k++) {
                if (want[k] == F_NONE) continue;
                float f = want[k] == F_PORT ? portF : want[k] == F_MARK ? markF : want[k] == F_NAME ? nameF
                        : want[k] == F_PLATE ? plateF : (float)want[k];
                if (random && i == MARK_PART && k == 3) f = (float)RANDOM_MARK_CLR;
                setFrame(obj, slots[k], sets[k], f);
            }
            u32* picRes = random ? &s_cssRes : &s_picRes[side];
            if (i == PORTRAIT_PART && *picRes && s_texNo[side]) {
                char tex[24];
                sprintf(tex, "MenSelchrFaceB.%03d", s_texNo[side]);
                // P+'s portrait file holds a texture per costume of its list; a costume past it
                // gets the character's first.
                if (!random && !bresHas((const u8*)*picRes, s_picRead[side].size, "Textures(NW4R)", tex)) {
                    OSReport("sss cards: %s is not in MenSelchrFaceB%02d0.brres (%u bytes), costume %d: the first\n",
                             tex, s_charNo[side], s_picRead[side].size, pv->costume);
                    s_texNo[side] = (u16)(s_charNo[side] * 10 + 1);
                    sprintf(tex, "MenSelchrFaceB.%03d", s_texNo[side]);
                    g_sssPortraits.failed++;
                    g_sssPortraits.fallbacks++;
                }
                static const char* const MATS[2] = {"Card06", "Card006_sdw"};
                for (int m = 0; m < 2; m++) {
                    u32 mat = GET_RES_MAT(obj + 8, MATS[m]);
                    if (isPtr(mat)) SET_TEX(obj, *(u32*)(mat + 0xC), tex, picRes);
                }
            }
            u8* scn = *(u8**)(obj + 0x10);
            if (isPtr((u32)group) && isPtr((u32)scn)) {
                typedef bool (*InsertFn)(u8*, u32, u8*);
                ((InsertFn)(*(u32*)(*(u32*)group + 0x34)))(group, *(u32*)(group + 0xE4), scn);
            }
        }
        writeName(side, *pv);
        g_sssPortraits.made++;
        g_sssPortraits.port[side] = (u8)port;
        g_sssPortraits.texNo[side] = s_texNo[side];
        place(side);
    }

    static void deleteBadgeModel();

    static void deleteCards()
    {
        deleteNames();
        deleteBadgeModel();
        for (int side = 0; side < 2; side++) {
            bool any = false;
            for (int i = 0; i < N_PARTS; i++) {
                u8* obj = s_obj[side][i];
                if (!obj) continue;
                typedef void (*DelFn)(u8*, int);
                ((DelFn)(*(u32*)(*(u32*)(obj + 0x5C) + 8)))(obj, 1);
                s_obj[side][i] = NULL;
                g_sssPortraits.obj[side][i] = 0;
                g_sssPortraits.objs--;
                any = true;
            }
            if (any) g_sssPortraits.deleted++;
            g_sssPortraits.texNo[side] = 0;
            g_sssPortraits.port[side] = 0xFF;
        }
    }

    // Everything of this stage select's: the files (a read still out is freed when it lands).
    static void freeAll()
    {
        freeBuf(s_cssRead.buf);
        freeBuf(s_css);
        s_cssRes = 0;
        for (int side = 0; side < 2; side++) {
            freeBuf(s_picRead[side].buf);
            s_picRes[side] = 0;
        }
        g_sssPortraits.state = 0;
    }

    static void requestPortrait(int side, int heap)
    {
        char path[64];
        sprintf(path, "/menu/common/char_bust_tex/MenSelchrFaceB%02d0.brres", s_charNo[side]);
        request(s_picRead[side], path, heap);
        if (!s_picRead[side].pending) OSReport("sss cards: no read of %s (heap %d)\n", path, heap);
    }

    static void start()
    {
        g_sssPortraits.shown++;
        g_sssPortraits.state = 1;
        request(s_cssRead, "/menu2/sc_selcharacter.pac", HEAP_FIGHTER4);
        for (int side = 0; side < 2; side++) {
            int port = -1;
            const PPOM::GameStep::PreviewPlayer* pv = sidePlayer(side, &port);
            s_texNo[side] = 0;
            s_charNo[side] = -1;
            s_picRetried[side] = false;
            if (!pv) continue;
            if (isRandom(*pv)) {
                s_texNo[side] = RANDOM_TEX;   // one picture, in the CSS file
                continue;
            }
            // (A mod's added characters have three digits: Cobalt's Lyn is 111, MenSelchrFaceB1110.brres
            // with MenSelchrFaceB.1111..; bug #606.)
            int charNo = STOCK_FRAME(SELCH_TO_STOCK(GM_TO_SELCH(pv->charKind)));
            if (charNo < 0 || charNo > 999) continue;
            s_texNo[side] = (u16)(charNo * 10 + 1 + Skins::panelCostume(port, pv->costume));
            s_charNo[side] = (s16)charNo;
            requestPortrait(side, HEAP_FIGHTER3);
        }
    }

#ifdef WII_NATIVE   // (a Wii refuses Ranked: no badges, their memory for the match)
    u8 hiddenNames() { return 0; }
    static void deleteBadgeModel() {}
#else
    // ---- The rank badges (card 2177) ---------------------------------------------------------
    // Drawn as room_bar.cpp draws the CSS's badge: from the draw callback (timing C, translucent
    // pass) of a model of our own over the cards, each badge in its card's units (the card base's
    // ScnObj +0x6C: the camera's times the card's matrix), then nw4r's GX state cache dropped
    // (G3DState::Invalidate) so what is drawn after sets its own again. Found on P+'s stage select
    // (card 2177's harness runs): GX drawn from the cards' own parts' callbacks broke the parts
    // drawn after it, and a quad with a texture coordinate in its vertices drew nothing at all
    // there (flat quads did), so the texture coordinate comes from the position (texQuadSetup).
    typedef void (*LoadMtxFn)(const float* mtx, u32 id);
    typedef void (*U32Fn)(u32);
    typedef void (*VoidFn)();
    typedef void (*ZModeFn)(u8 enable, u32 func, u8 update);
    typedef void (*InitTexFn)(void* obj, const void* image, u16 w, u16 h, u32 fmt, u32 s, u32 t, u8 mip);
    typedef void (*InitLodFn)(void* obj, u32 minF, u32 magF, float minLod, float maxLod, float bias, u8 clamp,
                              u8 edge, u32 aniso);
    typedef void (*LoadTexFn)(void* obj, u32 map);
    typedef void (*BeginFn)(u32 prim, u32 fmt, u16 n);
    static const LoadMtxFn LOAD_POS_MTX = (LoadMtxFn)0x801F51DC;     // GXLoadPosMtxImm
    static const U32Fn SET_CURRENT_MTX = (U32Fn)0x801F52E4;          // GXSetCurrentMtx
    static const U32Fn SET_CULL = (U32Fn)0x801F136C;                 // GXSetCullMode
    static const ZModeFn SET_Z_MODE = (ZModeFn)0x801F4774;           // GXSetZMode
    static const InitTexFn INIT_TEX = (InitTexFn)0x801F28F0;         // GXInitTexObj
    static const InitLodFn INIT_LOD = (InitLodFn)0x801F2B44;         // GXInitTexObjLOD
    static const LoadTexFn LOAD_TEX = (LoadTexFn)0x801F2FB0;         // GXLoadTexObj
    static const BeginFn GX_BEGIN = (BeginFn)0x801F1088;             // GXBegin
    static const U32Fn G3D_INVALIDATE = (U32Fn)0x801A12AC;           // nw4r::g3d::G3DState::Invalidate
    typedef void (*IntFn)(int);
    typedef void (*Int2Fn)(int, int);
    typedef void (*VtxAttrFmtFn)(int fmt, int attr, int cnt, int type, int frac);
    typedef void (*ChanCtrlFn)(int chan, int enable, int ambSrc, int matSrc, u32 lightMask, int diffFn, int attnFn);
    typedef void (*TexCoordGenFn)(int dst, int func, int src, int mtx, int normalize, int ptMtx);
    typedef void (*TevOrderFn)(int stage, int coord, int map, int color);
    typedef void (*BlendModeFn)(int type, int src, int dst, int logicOp);
    typedef void (*AlphaCompareFn)(int comp0, u8 ref0, int op, int comp1, u8 ref1);
    static const VoidFn CLEAR_VTX_DESC = (VoidFn)0x801EFB10;               // GXClearVtxDesc
    static const Int2Fn SET_VTX_DESC = (Int2Fn)0x801EF280;                 // GXSetVtxDesc
    static const VtxAttrFmtFn SET_VTX_ATTR_FMT = (VtxAttrFmtFn)0x801EFB44;  // GXSetVtxAttrFmt
    static const IntFn SET_NUM_CHANS = (IntFn)0x801F2644;                  // GXSetNumChans
    static const ChanCtrlFn SET_CHAN_CTRL = (ChanCtrlFn)0x801F2668;        // GXSetChanCtrl
    static const IntFn SET_NUM_TEX_GENS = (IntFn)0x801F0480;               // GXSetNumTexGens
    static const TexCoordGenFn SET_TEX_COORD_GEN = (TexCoordGenFn)0x801F0258;   // GXSetTexCoordGen2
    static const IntFn SET_NUM_IND_STAGES = (IntFn)0x801F3ADC;             // GXSetNumIndStages
    static const IntFn SET_TEV_DIRECT = (IntFn)0x801F3AFC;                 // GXSetTevDirect
    static const IntFn SET_NUM_TEV_STAGES = (IntFn)0x801F41F8;             // GXSetNumTevStages
    static const TevOrderFn SET_TEV_ORDER = (TevOrderFn)0x801F409C;        // GXSetTevOrder
    static const Int2Fn SET_TEV_OP = (Int2Fn)0x801F3B9C;                   // GXSetTevOp
    static const BlendModeFn SET_BLEND_MODE = (BlendModeFn)0x801F46CC;     // GXSetBlendMode
    static const AlphaCompareFn SET_ALPHA_COMPARE = (AlphaCompareFn)0x801F3FD8;   // GXSetAlphaCompare
    static const IntFn SET_COLOR_UPDATE = (IntFn)0x801F471C;               // GXSetColorUpdate
    static volatile u32* const WGPIPE = (volatile u32*)0xCC008000;

    // GX's state for a textured quad: position and colour in the vertex, the texture coordinate
    // the position's x and y (the quad is the unit square, put in place by its matrix), the
    // texture times the colour, alpha blended, no depth, no culling; CharWriter's 2D state under
    // it (fog off, the TEV swap tables), as match_hud.cpp's quads.
    static void texQuadSetup()
    {
        MatchHud::charWriterGX();
        CLEAR_VTX_DESC();
        SET_VTX_DESC(9 /* GX_VA_POS */, 1 /* GX_DIRECT */);
        SET_VTX_DESC(11 /* GX_VA_CLR0 */, 1);
        SET_VTX_ATTR_FMT(0, 9, 1 /* GX_POS_XYZ */, 4 /* GX_F32 */, 0);
        SET_VTX_ATTR_FMT(0, 11, 1 /* GX_CLR_RGBA */, 5 /* GX_RGBA8 */, 0);
        SET_NUM_CHANS(1);
        SET_CHAN_CTRL(4 /* GX_COLOR0A0 */, 0, 0 /* GX_SRC_REG */, 1 /* GX_SRC_VTX */, 0, 0, 2 /* GX_AF_NONE */);
        SET_NUM_TEX_GENS(1);
        SET_TEX_COORD_GEN(0, 1 /* GX_TG_MTX2x4 */, 0 /* GX_TG_POS */, 60 /* GX_IDENTITY */, 0, 125 /* GX_PTIDENTITY */);
        SET_NUM_IND_STAGES(0);
        SET_TEV_DIRECT(0);
        SET_NUM_TEV_STAGES(1);
        SET_TEV_ORDER(0, 0 /* GX_TEXCOORD0 */, 0 /* GX_TEXMAP0 */, 4 /* GX_COLOR0A0 */);
        SET_TEV_OP(0, 0 /* GX_MODULATE */);
        SET_BLEND_MODE(1 /* GX_BM_BLEND */, 4 /* GX_BL_SRCALPHA */, 5 /* GX_BL_INVSRCALPHA */, 0xF);
        SET_ALPHA_COMPARE(7 /* GX_ALWAYS */, 0, 0, 7, 0);
        SET_COLOR_UPDATE(1);
        SET_Z_MODE(0, 7 /* GX_ALWAYS */, 0);
        SET_CULL(0);
    }
    static inline void putF(float f) { *(volatile float*)WGPIPE = f; }
    static inline void putU(u32 v) { *WGPIPE = v; }

    static const u32 BADGE_MTX = 27;      // GX_PNMTX9
    // Where a badge goes on its card (centre x, y and height, card units): 40 of 480 lines tall at
    // P+'s card scale (0.92), over the pencil (measured on screenshots of each build).
    static const float PPLUS_BADGE_AT[3] = {-6.2f, -8.1f, 4.65f};
    static const float BRAWL_BADGE_AT[3] = {6.0f, -6.4f, 4.65f};
    static const u8 BADGE_PRIORITY = 0x16;   // over every part of the cards (Cchareff4's 0x15 the last)
    static u8 s_hiddenNames = 0;
    static u8* s_badgeObj = NULL;          // our model, its draws the badges' (off the screen)
    static bool s_badgesFlushed = false;

    u8 hiddenNames() { return s_hiddenNames; }

    struct Callback {
        void* const* vtable;
    };

    // One side's badge on its card: in the card's units (its base's view matrix: the camera's
    // times the card's matrix).
    static void drawBadge(int side)
    {
        int b = g_sssPortraits.badge[side];
        if (b < 1 || b > RankBadgeArt::COUNT) return;
        u8* base = s_obj[side][0] ? *(u8**)(s_obj[side][0] + 0x10) : NULL;
        if (!isPtr((u32)base)) return;
        // the unit square (y down: the picture's top row at y 0) to the badge's place on the card:
        // the view matrix times translate (cx - h, cy + h) and scale (2h, -2h)
        const float* at = g_sssPortraits.badgeAt;
        const float h = at[2] * 0.5f, x0 = at[0] - h, y0 = at[1] + h;
        const float* v = (const float*)(base + 0x6C);
        float m[12];
        for (int r = 0; r < 3; r++) {
            m[r * 4 + 0] = v[r * 4 + 0] * 2.0f * h;
            m[r * 4 + 1] = v[r * 4 + 1] * -2.0f * h;
            m[r * 4 + 2] = v[r * 4 + 2];
            m[r * 4 + 3] = v[r * 4 + 0] * x0 + v[r * 4 + 1] * y0 + v[r * 4 + 3];
        }
        LOAD_POS_MTX(m, BADGE_MTX);
        SET_CURRENT_MTX(BADGE_MTX);
        u32 obj[8];
        INIT_TEX(obj, RankBadgeArt::BADGES[b - 1], RankBadgeArt::SIZE, RankBadgeArt::SIZE, 5 /* GX_TF_RGB5A3 */,
                 0, 0, 0);
        INIT_LOD(obj, 1, 1, 0.0f, 0.0f, 0.0f, 0, 0, 0);
        LOAD_TEX(obj, 0);
        static const float px[4] = {0, 1, 1, 0}, py[4] = {0, 0, 1, 1};
        GX_BEGIN(0x80 /* GX_QUADS */, 0 /* GX_VTXFMT0 */, 4);
        for (int i = 0; i < 4; i++) {
            putF(px[i]);
            putF(py[i]);
            putF(0.0f);
            putU(0xFFFFFFFFu);
        }
        g_sssPortraits.badgeDrawn[side]++;
    }

    static void drawBadges()
    {
        if (!g_sssPortraits.badge[0] && !g_sssPortraits.badge[1]) return;
        if (!s_badgesFlushed) {   // (GX reads the pictures from memory)
            DCFlushRange((void*)RankBadgeArt::BADGES, sizeof(RankBadgeArt::BADGES));
            s_badgesFlushed = true;
        }
        texQuadSetup();
        drawBadge(0);
        drawBadge(1);
        SET_CURRENT_MTX(0);
        G3D_INVALIDATE(0x7FF);
    }

    // The callback (nw4r g3d IScnObjCallback): at timing C of the translucent pass, where the
    // cards' parts are drawn (the opaque pass's draw would be under them).
    static void cbNop(Callback*, u32, u8*, u32, void*) {}
    static void cbDtor(Callback*, int) {}
    static void cbDraw(Callback*, u32 timing, u8*, u32, void*)
    {
        if (timing == 4) drawBadges();
    }
    static void* const BADGE_VTABLE[8] = {NULL, NULL, (void*)cbDtor, (void*)cbNop, (void*)cbNop, (void*)cbNop,
                                          (void*)cbNop, (void*)cbDraw};
    static Callback s_badgeCallback = {BADGE_VTABLE};

    // Our model (a card's base made again, as room_bar.cpp makes its own) in the stage select's
    // scene group at a priority over the cards, moved off the screen.
    static void makeBadgeModel(u8* task)
    {
        if (s_badgeObj || !s_cssRes || (!g_sssPortraits.badge[0] && !g_sssPortraits.badge[1])) return;
        u8* obj = MU_CREATE(&s_cssRes, PARTS[0].model, BADGE_PRIORITY, &s_cssRes, MENU_HEAP);
        if (!isPtr((u32)obj)) return;
        u8* scn = *(u8**)(obj + 0x10);
        u8* group = *(u8**)(task + 0x50);
        if (!isPtr((u32)scn) || !isPtr((u32)group)) {
            typedef void (*DelFn)(u8*, int);
            ((DelFn)(*(u32*)(*(u32*)(obj + 0x5C) + 8)))(obj, 1);
            return;
        }
        float m[12];
        float sc[3] = {1, 1, 1}, rot[3] = {0, 0, 0}, far[3] = {500.0f, 500.0f, 0.0f};
        MTX_IDENTITY(m);
        MTX_SRT(m, sc, rot, far);
        SET_MTX(*(void**)(obj + 0xC), 0, m);
        typedef void (*ProcFn)(u8*, int, int);   // (as place())
        ((ProcFn)(*(u32*)(*(u32*)scn + 0x20)))(scn, 2, 0);
        ((ProcFn)(*(u32*)(*(u32*)scn + 0x20)))(scn, 5, 0);
        typedef bool (*InsertFn)(u8*, u32, u8*);
        ((InsertFn)(*(u32*)(*(u32*)group + 0x34)))(group, *(u32*)(group + 0xE4), scn);
        *(Callback**)(scn + 0xD4) = &s_badgeCallback;
        scn[0xD8] = 0x04;               // timing C
        scn[0xD9] = 0;                  // not deleted with the model
        *(u16*)(scn + 0xDA) = 0x003F;   // every operation (the draws come to cbDraw, the rest do nothing)
        s_badgeObj = obj;
    }

    static void deleteBadgeModel()
    {
        if (!s_badgeObj) return;
        u8* scn = *(u8**)(s_badgeObj + 0x10);
        if (isPtr((u32)scn) && *(Callback**)(scn + 0xD4) == &s_badgeCallback) *(u32*)(scn + 0xD4) = 0;
        typedef void (*DelFn)(u8*, int);
        ((DelFn)(*(u32*)(*(u32*)(s_badgeObj + 0x5C) + 8)))(s_badgeObj, 1);
        s_badgeObj = NULL;
    }

#endif
    static const u32 SLICE = 0x10000;   // compressed bytes decompressed per frame
    static const u32 CSS_FRONT = 0x480000;   // of a CSS file too big to unpack whole (the portraits need the rest)

    void tick()
    {
        // Reads out land even after the stage select: freed at once then.
        bool inSss = Online::inScene("scSelStage");
        if (poll(s_cssRead) && (!inSss || !s_havePreview)) freeBuf(s_cssRead.buf);
        for (int side = 0; side < 2; side++) {
            if (poll(s_picRead[side]) && (!inSss || !s_havePreview)) freeBuf(s_picRead[side].buf);
        }
        if (!inSss) {
            if (s_havePreview) {
                s_havePreview = false;
                deleteCards();   // the destructor has run (nothing left), or never made
                freeAll();
            }
            return;
        }
        if (!s_havePreview) {
            const PPOM::GameStep* st = previewStep();
            if (!st) return;
            memcpy(s_pv, st->pv, sizeof(s_pv));
            for (int k = 0; k < 2; k++) s_pvPort[k] = st->pvPortOf(k);
#ifndef WII_NATIVE
            // Ranked's badges by side (this player's entry on the left) and the hidden names.
            g_sssPortraits.badge[0] = g_sssPortraits.badge[1] = 0;
            for (int k = 0; k < 2; k++) {
                u8 b = st->pvBadge[k];
                if (s_pv[k].present == 1 && b >= 1 && b <= RankBadgeArt::COUNT)
                    g_sssPortraits.badge[s_pv[k].local ? 0 : 1] = b;
            }
            s_hiddenNames = st->hiddenNames & 0x0F;
            g_sssPortraits.hiddenNames = s_hiddenNames;
#endif
            s_havePreview = true;
            s_task = NULL;
            start();
        }
        u8* task = stageSelectTask();
        if (!task) return;
        if (g_sssPortraits.remake) {
            g_sssPortraits.remake = 0;
            deleteCards();
            if (g_sssPortraits.state == 4) g_sssPortraits.state = 3;
        }
        switch (g_sssPortraits.state) {
        case 1:   // the CSS file
            if (s_cssRead.pending) return;
            if (!s_cssRead.buf) {
                g_sssPortraits.state = 0;
                return;
            }
            if (*(u32*)s_cssRead.buf == 0x41524300 /* ARC: not compressed */) {
                s_css = s_cssRead.buf;
                s_cssRead.buf = NULL;
                s_cssSize = s_cssRead.size;
                s_cssDone = s_cssSize;
            } else {
                s_cssSize = CX_SIZE(s_cssRead.buf);
                s_css = s_cssSize > 0x40 && s_cssSize < 0x800000 ? (u8*)HEAP_ALLOC(HEAP_FIGHTER3, s_cssSize + 0x20) : NULL;
                // Too big for the heap (0x553400): its front, which has the cards' brres. Brawl
                // Minus's file is 5.6 MB unpacked, 10 KB over, and its cards end at 4.3 MB.
                bool front = !s_css && s_cssSize > CSS_FRONT && s_cssSize < 0x800000;
                if (front) {
                    s_cssSize = CSS_FRONT;
                    s_css = (u8*)HEAP_ALLOC(HEAP_FIGHTER3, CSS_FRONT + 0x20);
                }
                if (!s_css) {
                    g_sssPortraits.failed++;
                    freeBuf(s_cssRead.buf);
                    g_sssPortraits.state = 0;
                    return;
                }
                CX_INIT_LZ(s_ctx, s_css);
                if (front) *(s32*)(s_ctx + 8) = CSS_FRONT;   // forceDestCount: unpack this much, then done
                s_cssDone = 0;
            }
            g_sssPortraits.state = 2;
            return;
        case 2:   // decompressing, a slice a frame
            if (s_cssRead.buf) {
                u32 n = s_cssRead.size - s_cssDone < SLICE ? s_cssRead.size - s_cssDone : SLICE;
                s32 r = CX_READ_LZ(s_ctx, s_cssRead.buf + s_cssDone, n);
                s_cssDone += n;
                if (r > 0 && s_cssDone < s_cssRead.size) return;
                freeBuf(s_cssRead.buf);
                if (r < 0) {
                    g_sssPortraits.failed++;
                    freeAll();
                    return;
                }
                DCFlushRange(s_css, s_cssSize);
            }
            s_cssRes = arcBres(s_css, s_cssSize, "MenSelchrCbase4_TopN");
            if (!s_cssRes) {
                g_sssPortraits.failed++;
                freeAll();
                return;
            }
            RES_INIT(&s_cssRes);
            g_sssPortraits.state = 3;
            return;
        case 3:   // the portraits, then the cards
            for (int side = 0; side < 2; side++) {
                if (s_picRead[side].pending) return;
            }
            for (int side = 0; side < 2; side++) {
                if ((g_sssPortraits.dropRead & (1 << side)) && s_picRead[side].buf) {
                    g_sssPortraits.dropRead &= ~(1 << side);
                    freeBuf(s_picRead[side].buf);
                    g_sssPortraits.failed++;
                }
            }
            // A portrait that did not come is asked once more, into the CSS file's heap (its
            // compressed file is freed by now).
            {
                bool again = false;
                for (int side = 0; side < 2; side++) {
                    if (s_charNo[side] < 0 || s_picRead[side].buf || s_picRetried[side]) continue;
                    s_picRetried[side] = true;
                    g_sssPortraits.retried++;
                    OSReport("sss cards: the portrait MenSelchrFaceB%02d0.brres did not come: read again\n", s_charNo[side]);
                    requestPortrait(side, HEAP_FIGHTER4);
                    again = again || s_picRead[side].pending;
                }
                if (again) return;
            }
            for (int side = 0; side < 2; side++) {
                s_picRes[side] = (u32)s_picRead[side].buf;
            }
            s_task = task;
            // Where this build's stage select has room for them (layout.h g_sssCards: P+'s
            // beside the stage preview; REX's and vBrawl's icons are there).
            for (int side = 0; side < 2; side++) {
                g_sssPortraits.pos[side][0] = g_sssCards[2 * side];
                g_sssPortraits.pos[side][1] = g_sssCards[2 * side + 1];
                g_sssPortraits.pos[side][2] = 0.0f;
            }
            g_sssPortraits.scale = g_sssCards[4];
            // The badges over the plate's pencil: at its left end on P+'s card, its right end on
            // Brawl's own (Cobalt, Brawl Minus: layout.cardPlates' plate ends left of the pencil,
            // narrower than P+'s 6.0), whose left end has the controller's icon.
#ifndef WII_NATIVE
            memcpy(g_sssPortraits.badgeAt, g_cardPlates[2] < 5.9f ? BRAWL_BADGE_AT : PPLUS_BADGE_AT,
                   sizeof(g_sssPortraits.badgeAt));
#endif
            makeCard(task, 0);
            makeCard(task, 1);
            g_sssPortraits.state = 4;
            return;
        case 4:
            place(0);
            place(1);
#ifndef WII_NATIVE
            makeBadgeModel(s_task);   // (once a badge is set: tests set them here)
#endif
            return;
        default:
            return;
        }
    }

    // The stage select task's destructor (sel_stage text+0x368): our cards first, as the task
    // deletes its own (each MuObject: vtable at +0x5C, entry +8, with 1 = delete), while its scene
    // group (+0x50) is still there; then the files.
    static void* hkTaskDtor(u8* task, int flags)
    {
        SssCursors::taskGone(task);
        SssStrikeHint::taskGone(task);
        if (task && task == s_task) {
            deleteCards();
            freeAll();
            s_task = NULL;
        }
        return s_origDtor(task, flags);
    }

    void install(CoreApi* api)
    {
        api->syReplaceFuncRel(0x368, reinterpret_cast<void*>(hkTaskDtor), (void**)&s_origDtor, 11 /* sora_menu_sel_stage */);
    }
}
