#include "skins.h"
#include "ppom.h"
#include <memory.h>

// Skins in online matches (card 2202, docs/design/skins-sync.md §5). The launcher gives each of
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
}
