#include "skins.h"
#include "ppom.h"
#include "sss_portraits.h"
#include <memory.h>
#include <string.h>

// Tests (harness, through PPOnlineMain.map): a skin's pictures in the match.
extern "C" struct SkinPicsDebug {
    u32 reads;       // ports whose pictures were asked for (picsWant)
    u32 loaded;      // taken with at least one picture
    u32 empty;       // Dolphin said they're there, but no picture in them
    u32 portraits;   // battle portraits shown from a skin's file
    u32 stocks;      // stock icons shown from a skin's file
    u8 state[4];     // per port: 0 none, 1 asked for, 2 pictures, 3 none in the file
    u8 has[4];       // per port: bit 0 battle portrait, bit 1 stock icon
    u32 off;         // 1: the memory for them is not there on this boot (not P+'s MEM2)
} g_skinPics = {0, 0, 0, 0, 0, {0, 0, 0, 0}, {0, 0, 0, 0}, 0};

// Skins in online matches (card 2202, docs/design/skins-sync.md Â§5). The launcher gives each of
// this machine's extra CSS slots (the skin library's, past the stock list) a map entry in SKINS:
// the stock slot it stands in for and, for a skin of our server's catalog, its id. The lock-in
// carries the stock slot, so no other machine ever sees a slot it does not have; the skin goes
// to the game through P+'s Tag Based Costumes (online_match.cpp): a lent tag record whose name
// is a marker makes P+'s loader open Fit<Name>$<the name in hex>.pac, which the launcher put on
// the card, and keep the plain costume when the card has none.
namespace Skins {

    static u32 s_pendingSkin = 0;
    static u8 s_pendingSlot = 0;

    static void flush(void* p, u32 n)
    {
        u32 a = (u32)p & ~31;
        u32 end = (u32)p + n;
        for (; a < end; a += 32) asm volatile("dcbst 0, %0" : : "r"(a) : "memory");
        asm volatile("sync" ::: "memory");
    }

    int lockCostume(u8 kind, int slot)
    {
        s_pendingSkin = 0;
        s_pendingSlot = 0;
        const PPOM::Skins& k = PPOM::g_block.skins;
        int n = k.count < PPOM::SKIN_MAP ? k.count : PPOM::SKIN_MAP;
        for (int i = 0; i < n && slot >= 0; i++) {
            const PPOM::SkinSlot& e = k.map[i];
            if (e.kind != kind || e.slot != slot || e.baseSlot >= 0x20) continue;
            s_pendingSkin = e.catalogId & 0xFFFFFF;
            s_pendingSlot = (s_pendingSkin || !(e.flags & PPOM::SKIN_SHOWN_ONLINE)) ? 0 : (u8)slot;
            return e.baseSlot;
        }
        return (slot >= 0 && slot < 0x20) ? slot : 0;
    }

    void takeOwn(bool ready)
    {
        PPOM::Skins& k = PPOM::g_block.skins;
        k.ownSkin = ready ? s_pendingSkin : 0;
        k.ownSlot = ready ? s_pendingSlot : 0;
        flush(&k.ownSkin, 4);
        flush(&k.ownSlot, 1);
    }

    bool tagName(int port, bool own, u16* out)
    {
        const PPOM::Skins& k = PPOM::g_block.skins;
        memset(out, 0, (PPOM::TAG_CHARS + 1) * 2);
        if (port < 0 || port >= PPOM::SESSION_PLAYERS) return false;
        u32 id = k.portSkin[port] & 0xFFFFFF;
        // This player's own catalog skin that not every machine had: shown here only, as a skin
        // only this player has would be (the others play the stock slot).
        if (own && !id) id = k.ownSkin & 0xFFFFFF;
        else if (id && !((k.portOk >> port) & 1)) id = 0;
        if (id) {
            out[0] = PPOM::SKIN_MARK_CATALOG;
            out[1] = (u16)(0xE000 | ((id >> 12) & 0xFFF));
            out[2] = (u16)(0xE000 | (id & 0xFFF));
            return true;
        }
        if (own && k.ownSlot) {
            out[0] = PPOM::SKIN_MARK_LOCAL;
            out[1] = (u16)(0xE000 | k.ownSlot);
            return true;
        }
        return false;
    }

    // ---- Pictures (docs/design/skins-sync.md §10) -------------------------------------------
    // A port that plays a skin shows the skin's battle portrait and stock icons, from the skin's
    // pictures file, which the launcher made from the skin's own pictures (sync::pictures: a BRRES
    // with textures "bp" and "stc", C8 with their palettes). At the match's setup the plugin says
    // which skin each port plays (SKINS picsWant), and Dolphin copies that skin's file into the
    // port's 64 KB buffer and says so (picsHave; GameBridge SyncSkinPictures), on every machine
    // that has the skin. The buffers are at 0x937C0000, in the MEM2 past the plugin's pool that
    // IOS keeps for itself on a Wii and Dolphin's never uses (PPOnlineLoader pluginHeap): no heap
    // of the game's is touched, no file is read through the game, and nothing of it is in a
    // match's saved state. Everything here only draws: a machine without the file shows the stock
    // pictures, and the match is the same.
    //
    // Brawl's HUD sets both through MuObject 0x800B7224(obj, material, texture name, ResFile*)
    // (measured with a breakpoint in an online match): the portrait as "InfFace.<n>" from the
    // port's portrait file, the stock icons (P+'s code, 0x80570D38) as "InfStc.<n>" from
    // StockFaceTex. The portrait's ResFile is part of the port's IfPlayer part (+0x294), which
    // has the port at +0x24, the five stock icon objects at +0x8C..+0x9C and the portrait's at
    // +0xB8. P+ sets the icons first, so the port's icons are set again with its portrait, and
    // any icon set later on one of those objects gets the skin's too.
    static const u32 PICS_BASE = 0x937C0000, PICS_SIZE = 0x10000;
    static const u8 HAS_BP = 1, HAS_STC = 2;
    typedef void (*ResInitFn)(u32* res);
    typedef void (*SetTexFn)(u8* obj, u32 mat, const char* tex, u32* res);
    static const ResInitFn RES_INIT = (ResInitFn)0x8018EA08;        // nw4r::g3d::ResFile::Init
    static SetTexFn s_origSetTex = NULL;

    struct Pics {
        u32 key;       // the key whose file was taken (ResFile::Init), 0 none
        u32 res;       // the file (a ResFile value)
        u8* ifp;       // the port's IfPlayer part, once its portrait is set
    };
    static Pics s_pics[4];

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x94000000); }
    static u8* picsBuf(int port) { return (u8*)(PICS_BASE + port * PICS_SIZE); }

    // That memory is free: MEM2 past what the game was given (OS globals: 0x80003120 its end,
    // 0x80003128 the arena's end, 0x80003118 MEM2's size), past the loader's 128 KB gap and 1 MB
    // pool, and this plugin in that pool (a build whose loader made its own Network heap there has
    // the pool higher up).
    static bool memOk()
    {
        u32 mem2End = *(u32*)0x80003120, arenaEnd = *(u32*)0x80003128, mem2Size = *(u32*)0x80003118;
        u32 me = (u32)&s_pics;
        return mem2End >= 0x90000000 && arenaEnd <= mem2End && mem2End + 0x120000 <= PICS_BASE &&
               me < mem2End + 0x120000 && mem2Size >= 0x03800000;
    }

    static void dropCache(void* p, u32 n)
    {
        u32 a = (u32)p & ~31;
        u32 end = (u32)p + n;
        for (; a < end; a += 32) asm volatile("dcbf 0, %0" : : "r"(a) : "memory");
        asm volatile("sync" ::: "memory");
    }

    void setPictures(int port, const u16* name)
    {
        if (port < 0 || port >= 4) return;
        PPOM::Skins& k = PPOM::g_block.skins;
        u32 key = 0;
        if (name && name[0] == PPOM::SKIN_MARK_CATALOG) key = ((u32)(name[1] & 0xFFF) << 12) | (name[2] & 0xFFF);
        else if (name && name[0] == PPOM::SKIN_MARK_LOCAL) key = PPOM::SKIN_PICS_OWN | (name[1] & 0xFF);
        if (!k.picsBase) key = 0;
        s_pics[port].key = 0;
        s_pics[port].res = 0;
        s_pics[port].ifp = NULL;
        k.picsWant[port] = key;
        flush(&k.picsWant[port], 4);
        g_skinPics.state[port] = key ? 1 : 0;
        g_skinPics.has[port] = 0;
        if (key) g_skinPics.reads++;
    }

    // Port `port`'s pictures when Dolphin put them in its buffer (taken once a game).
    static u8 picsOf(u32 port)
    {
        const PPOM::Skins& k = PPOM::g_block.skins;
        Pics& s = s_pics[port];
        u32 want = k.picsWant[port];
        if (!want || k.picsHave[port] != want) return 0;
        if (s.key != want) {
            u8* b = picsBuf(port);
            dropCache(b, PICS_SIZE);
            u8 has = 0;
            if (*(u32*)b == 0x62726573 /* bres */) {
                if (SssPortraits::bresHas(b, PICS_SIZE, "Textures(NW4R)", "bp")) has |= HAS_BP;
                if (SssPortraits::bresHas(b, PICS_SIZE, "Textures(NW4R)", "stc")) has |= HAS_STC;
            }
            s.key = want;
            s.res = (u32)b;
            if (has) {
                RES_INIT(&s.res);
                g_skinPics.loaded++;
            } else {
                g_skinPics.empty++;
            }
            g_skinPics.state[port] = has ? 2 : 3;
            g_skinPics.has[port] = has;
        }
        return g_skinPics.has[port];
    }

    static void hkSetTex(u8* obj, u32 mat, const char* tex, u32* res)
    {
        if (isPtr((u32)tex) && tex[0] == 'I' && tex[1] == 'n' && tex[2] == 'f') {
            if (!strncmp(tex, "InfFace", 7) && isPtr((u32)res)) {
                u8* x = (u8*)res - 0x294;
                u32 port = isPtr((u32)x) ? *(u32*)(x + 0x24) : 4;
                u8 has = port < 4 && *(u8**)(x + 0xB8) == obj ? picsOf(port) : 0;
                if (has) {
                    Pics& s = s_pics[port];
                    s.ifp = x;
                    if (has & HAS_STC) {
                        for (int k = 0; k < 5; k++) {
                            u8* o = *(u8**)(x + 0x8C + 4 * k);
                            if (!isPtr((u32)o)) continue;
                            s_origSetTex(o, 0, "stc", &s.res);
                            g_skinPics.stocks++;
                        }
                    }
                    if (has & HAS_BP) {
                        s_origSetTex(obj, mat, "bp", &s.res);
                        g_skinPics.portraits++;
                        return;
                    }
                }
            } else if (!strncmp(tex, "InfStc", 6)) {
                for (int p = 0; p < 4; p++) {
                    Pics& s = s_pics[p];
                    if (!s.ifp || !(g_skinPics.has[p] & HAS_STC)) continue;
                    for (int k = 0; k < 5; k++) {
                        if (*(u8**)(s.ifp + 0x8C + 4 * k) != obj) continue;
                        s_origSetTex(obj, mat, "stc", &s.res);
                        g_skinPics.stocks++;
                        return;
                    }
                }
            }
        }
        s_origSetTex(obj, mat, tex, res);
    }

    void install(CoreApi* api)
    {
        PPOM::Skins& k = PPOM::g_block.skins;
        k.picsBase = memOk() ? PICS_BASE : 0;
        g_skinPics.off = k.picsBase ? 0 : 1;
        api->syReplaceFunc(0x800B7224, reinterpret_cast<void*>(hkSetTex), (void**)&s_origSetTex);
    }
}
