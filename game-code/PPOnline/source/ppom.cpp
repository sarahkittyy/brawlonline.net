#include "ppom.h"
#include <memory.h>
#include <stddef.h>

namespace PPOM {

    // LOCAL's and SESSION's sizes at a version (OLDEST_CORE_VERSION on): what a core of that
    // version checks a header's sizes against (GameBridge.cpp LocalSize, SessionSize).
    constexpr u16 localSizeAt(u16 v) { return v >= 15 ? 0x1A4 : v >= 14 ? 0x1A0 : v >= 13 ? 0x180 : 0xF8; }
    constexpr u16 sessionSizeAt(u16 v) { return v >= 13 ? 0x640 : 0x420; }
    // A version that changes a size adds it above (and a compat header below).
    static_assert(localSizeAt(VERSION) == sizeof(Local) && sessionSizeAt(VERSION) == sizeof(Session),
                  "PPOM sizes by version");

    // The header for version `v` at `at` bytes into the block: every version's points at the same
    // mailbox, LOCAL, SESSION and DEBUG.
    constexpr Header headerAt(u16 v, u32 at) {
        return Header{
            MAGIC,
            v,
            (u16)(sizeof(Block) - at),
            (u16)(__builtin_offsetof(Block, mailbox) - at), (u16)sizeof(Mailbox),
            (u16)(__builtin_offsetof(Block, session) - at), sessionSizeAt(v),
            (u16)(__builtin_offsetof(Block, local) - at), localSizeAt(v),
            (u16)(__builtin_offsetof(Block, debug) - at), (u16)sizeof(Debug),
            (u16)(__builtin_offsetof(Block, build) - at), (u16)sizeof(Build),
            (u16)(__builtin_offsetof(Block, layout) - at), (u16)sizeof(Layout),
#ifdef WII_PLAYER
            0, 0,
#else
            (u16)(__builtin_offsetof(Block, skins) - at), (u16)sizeof(Skins),
#endif
        };
    }
    const u32 COMPAT_AT = __builtin_offsetof(Block, compat);

    // Aggregate-initialised so it lives in .data with its headers already set: the harness (and
    // a core) can find it before the plugin's prolog has run any code. Newest first: a core takes
    // the first header it knows.
    static_assert(VERSION - OLDEST_CORE_VERSION == 3,
                  "one compat header per version from VERSION - 1 down to OLDEST_CORE_VERSION");
    Block g_block __attribute__((aligned(32))) = {
        headerAt(VERSION, 0),
        {headerAt(14, COMPAT_AT), headerAt(13, COMPAT_AT + sizeof(Header)),
         headerAt(12, COMPAT_AT + 2 * sizeof(Header))},
    };

    // The contract with Dolphin (GameBridge.cpp): sizes and the mailbox/LOCAL adjacency.
    static_assert(sizeof(Mailbox) == 0x410, "mailbox");
    static_assert(sizeof(Build) == 0x6C && __builtin_offsetof(Build, charKinds) == 4 &&
                  __builtin_offsetof(Build, stageKinds) == 0x28 && __builtin_offsetof(Build, profile) == 0x48 &&
                  __builtin_offsetof(Header, buildOff) == 0x18 && sizeof(Header) == 0x24, "build");
    static_assert(sizeof(Layout) == 0x144 && __builtin_offsetof(Layout, mkClause) == 0x13C &&
                  __builtin_offsetof(Layout, finalSmashGuard) == 0x140 && __builtin_offsetof(Layout, cssButtons) == 0x60 &&
                  __builtin_offsetof(Layout, sssCards) == 0xD0 && __builtin_offsetof(Layout, cssText) == 0xE4 &&
                  __builtin_offsetof(Layout, hazards) == 0xF8 && __builtin_offsetof(Layout, sssHint) == 0xFC &&
                  __builtin_offsetof(Layout, autoLCancel) == 0x108 && __builtin_offsetof(Layout, cardRects) == 0x10C &&
                  __builtin_offsetof(Header, layoutOff) == 0x1C, "layout");
    static_assert(sizeof(Skins) == 0x254 && sizeof(SkinSlot) == 8 && __builtin_offsetof(Skins, ownSlot) == 0x15 &&
                  __builtin_offsetof(Skins, stageTimeWanted) == 0x244 && __builtin_offsetof(Skins, stageTime) == 0x24C &&
                  __builtin_offsetof(Skins, panels) == 4 && __builtin_offsetof(Skins, ports) == 8 &&
                  __builtin_offsetof(Skins, map) == 0x20 && __builtin_offsetof(Skins, roomCpu) == 0x1C &&
                  __builtin_offsetof(Skins, picsBase) == 0x220 && __builtin_offsetof(Skins, picsWant) == 0x224 &&
                  __builtin_offsetof(Skins, picsHave) == 0x234 &&
                  __builtin_offsetof(Header, skinsOff) == 0x20, "skins");
    static_assert(sizeof(Special) == 0x40 && __builtin_offsetof(Special, noMaxAura) == 0x2A, "special");
    static_assert(sizeof(LockIn) == 0x0C, "lock-in");
    static_assert(sizeof(PortValues) == 0x3C, "port values");
    static_assert(sizeof(Local) == 0x1A4 && sizeof(CssPick) == 4 && __builtin_offsetof(Local, cssPicks) == 0x180 &&
                  __builtin_offsetof(Local, lockAslHigh) == 0x1A0 &&
                  __builtin_offsetof(Local, ownExtra) == 0x80 &&
                  __builtin_offsetof(Local, ownMore) == 0xF8 &&
                  __builtin_offsetof(Local, aspect) == 0xF4 &&
                  __builtin_offsetof(Local, potato) == 0xF0 &&
                  __builtin_offsetof(Local, readySeconds) == 0xF1 && __builtin_offsetof(Local, readyPorts) == 0xF2 &&
                  __builtin_offsetof(Local, codes) == 0xF3,
                  "local");
    static_assert(sizeof(SssCursor) == 8 && __builtin_offsetof(Local, ownCursor) == 0xC8 &&
                  __builtin_offsetof(Local, cursors) == 0xD0, "local cursors");
    static_assert(sizeof(PortExtra) == 0x48 && __builtin_offsetof(PortExtra, roster) == 8 &&
                  sizeof(RosterMore) == 0x88 && __builtin_offsetof(Session, more) == 0x420, "port extra");
    static_assert(sizeof(Special) == 0x40 && __builtin_offsetof(Special, bans) == 9 &&
                  __builtin_offsetof(Special, strikes) == 0x0C && __builtin_offsetof(Special, roomHp) == 0x1C &&
                  __builtin_offsetof(Special, alternates) == 0x24 && __builtin_offsetof(Special, aslHigh) == 0x25 &&
                  __builtin_offsetof(Special, scoreDisplay) == 0x26 && __builtin_offsetof(Special, hideDamage) == 0x27 &&
                  __builtin_offsetof(Special, mkClause) == 0x28, "special");
    static_assert(__builtin_offsetof(Session, special) == 0x2C0 && __builtin_offsetof(Session, extra) == 0x300, "session special");
    static_assert(sizeof(RoomFormatRequest) == 0x18 && __builtin_offsetof(RoomRulesRequest, special) == 0x24 &&
                  __builtin_offsetof(RoomRulesRequest, scoreDisplay) == 0x2D &&
                  __builtin_offsetof(RoomRulesRequest, mkClause) == 0x2F, "room format");
    static_assert(__builtin_offsetof(Local, lockPad) == 0x35, "lock pad");
    static_assert(sizeof(SessionPlayer) == 0x80, "session player");
    static_assert(sizeof(Session) == 0x640, "session");
    static_assert(sizeof(RoomStages) == 0x40 && __builtin_offsetof(Session, stages) == 0x280, "session room stages");
    static_assert(sizeof(RoomPlay) == 0x40 && __builtin_offsetof(Session, play) == 0x240, "session room play");
    static_assert(__builtin_offsetof(RoomPlay, setOn) == 0x2C && __builtin_offsetof(RoomPlay, anyonePicks) == 0x36 &&
                      __builtin_offsetof(RoomPlay, leftWithStocks) == 0x37,
                  "room play set");
    static_assert(sizeof(RulesetList) <= sizeof(((Response*)0)->payload), "ruleset list");
    static_assert(sizeof(Rules) == 0x20 && __builtin_offsetof(Session, rules) == 0x220, "session rules");
    static_assert(__builtin_offsetof(Rules, hazards) == 0x10, "rules hazards");
    static_assert(__builtin_offsetof(Rules, hazardStages) == 0x18, "rules hazard stages");
    static_assert(__builtin_offsetof(Session, gone) == 0x20C, "session gone flags");
    static_assert(__builtin_offsetof(SessionPlayer, picksStage) == 0x36, "session player stage pick");
    static_assert(__builtin_offsetof(Local, lockTeam) == 0x34, "lock-in team");
    // v5: rooms (docs/rooms-game-interface.md), all in v4's spare bytes.
    static_assert(__builtin_offsetof(Local, screen) == 0x36 && __builtin_offsetof(Local, roomJoin) == 0x37 &&
                  __builtin_offsetof(Local, room) == 0x38 && __builtin_offsetof(Local, own) == 0x40, "local rooms");
    static_assert(__builtin_offsetof(Local, directJoin) == 0x39 && __builtin_offsetof(Local, directPrefix) == 0x3A &&
                  __builtin_offsetof(Local, directNumber) == 0x3E, "local direct invite");
    static_assert(__builtin_offsetof(Local, roomCreate) == 0x7E, "local launcher create");
    static_assert(__builtin_offsetof(SessionPlayer, roomSlot) == 0x38 && __builtin_offsetof(SessionPlayer, roomTeam) == 0x39 &&
                  __builtin_offsetof(SessionPlayer, roomChar) == 0x3A && __builtin_offsetof(SessionPlayer, roomCostume) == 0x3B &&
                  __builtin_offsetof(SessionPlayer, pv) == 0x40, "session player rooms");
    static_assert(__builtin_offsetof(Session, roomFlags) == 0x213 && __builtin_offsetof(Session, roomCode) == 0x214 &&
                  __builtin_offsetof(Session, roomHost) == 0x218 && __builtin_offsetof(Session, roomStatus) == 0x219 &&
                  __builtin_offsetof(Session, roomMode) == 0x21A, "session rooms");
    // The pause screen's quit in a 3-4 player match (Dolphin: GameBridge.h SESSION_QUIT*,
    // GameBridge.cpp L_QUIT_LEFT).
    static_assert(__builtin_offsetof(Session, quitPorts) == 0x21B && __builtin_offsetof(Session, quitStays) == 0x21C &&
                  __builtin_offsetof(Local, quitLeft) == 0x7F, "pause-screen quit");
    static_assert(sizeof(RoomRequest) == 0x18 && sizeof(RoomRequest) <= REQ_PAYLOAD, "room request");
    static_assert(sizeof(RoomStatus) == 0x88 && sizeof(RoomStatus) <= RESP_PAYLOAD, "room status");
    static_assert(__builtin_offsetof(Block, local) == __builtin_offsetof(Block, mailbox) + sizeof(Mailbox), "local after mailbox");

    static u32 s_lastSeq = 0;
    static const Response* s_last = NULL;

    static void flushRange(void* p, u32 n)
    {
        // Dolphin's memory interface is coherent with the emulated CPU unless the (off by
        // default) write-back cache emulation is on; dcbst keeps us correct even then.
        u32 a = (u32)p & ~31;
        u32 end = (u32)p + n;
        for (; a < end; a += 32) {
            asm volatile("dcbst 0, %0" : : "r"(a) : "memory");
        }
        asm volatile("sync" ::: "memory");
    }

    u32 post(u8 cmd, const void* payload, u32 size)
    {
        Mailbox& mb = g_block.mailbox;
        u32 seq = ++s_lastSeq;
        Request& r = mb.req[(seq - 1) % REQ_SLOTS];
        if (size > REQ_PAYLOAD) {
            size = REQ_PAYLOAD;
        }
        memset(&r, 0, sizeof(r));
        r.cmd = cmd;
        if (payload && size) {
            memcpy(r.payload, (void*)payload, size);
        }
        asm volatile("" ::: "memory");   // (built with -Os: keep the stores in this order)
        r.seq = seq; // written last: a reader that sees seq sees the whole request
        mb.reqWrite = seq;
        flushRange(&mb, sizeof(mb));
        return seq;
    }

    const Response* pollResponse()
    {
        Mailbox& mb = g_block.mailbox;
        u32 n = *(volatile u32*)&mb.respCount;
        if (n == mb.respSeen) {
            return NULL;
        }
        mb.respSeen = n;
        flushRange(&mb.respSeen, 4);
        s_last = &mb.resp;
        return s_last;
    }

    const Response* lastResponse() { return s_last; }

    static bool samePv(const PortValues& a, const PortValues* b)
    {
        const u8* x = (const u8*)&a;
        const u8* y = (const u8*)b;
        for (u32 i = 0; i < sizeof(PortValues); i++) {
            if (x[i] != (b ? y[i] : 0)) return false;
        }
        return true;
    }

    static bool sameBytes(const void* a, const void* b, u32 n)
    {
        const u8* x = (const u8*)a;
        const u8* y = (const u8*)b;
        for (u32 i = 0; i < n; i++) {
            if (x[i] != (b ? y[i] : 0)) return false;
        }
        return true;
    }

    void rememberCssPick(int pad, const CssPick& pick)
    {
        // Any slot of the build's table but none (0x28) and 0xFF (past Dolphin's MAX_CSS_ID): a
        // mod's own characters have slots from 0x40 (bug report #531: a Cobalt character from there
        // was never kept, and the CSS put back the player's last P+ pick after every match).
        if (pad < 0 || pad >= CSS_PADS || pick.present != 1 || pick.css == 0x28 || pick.css == 0xFF) return;
        CssPick& saved = g_block.local.cssPicks[pad];
        if (sameBytes(&saved, &pick, sizeof(pick))) return;
        saved = pick;
        flushRange(&saved, sizeof(saved));
    }

    void writeLockIn(bool ready, u8 cssChar, u8 charKind, u8 costume, u16 stagePick, u16 asl, u8 game,
                     const PortValues* pv, u8 pad, const Picks* ex)
    {
        const u8 aslLow = (u8)asl, aslHigh = (u8)(asl >> 8);
        LockIn& l = g_block.local.lockIn;
        PortValues& own = g_block.local.own;
        PortExtra& ownExtra = g_block.local.ownExtra;
        RosterMore& ownMore = g_block.local.ownMore;
        if (l.seq && l.ready == (ready ? 1 : 0) && l.cssChar == cssChar && l.charKind == charKind &&
            l.costume == costume && l.stagePick == stagePick && l.asl == aslLow &&
            g_block.local.lockAslHigh == aslHigh && l.game == game &&
            samePv(own, pv) && sameBytes(&ownExtra, ex ? &ex->ex : NULL, sizeof(ownExtra)) &&
            sameBytes(&ownMore, ex ? &ex->more : NULL, sizeof(ownMore)) && g_block.local.lockPad == pad) {
            return;
        }
        g_block.local.lockPad = pad;
        flushRange(&g_block.local.lockPad, 1);
        g_block.local.lockAslHigh = aslHigh;
        flushRange(&g_block.local.lockAslHigh, 1);
        if (pv) memcpy(&own, (void*)pv, sizeof(own));
        else memset(&own, 0, sizeof(own));
        flushRange(&own, sizeof(own));
        if (ex) memcpy(&ownExtra, (void*)&ex->ex, sizeof(ownExtra));
        else memset(&ownExtra, 0, sizeof(ownExtra));
        flushRange(&ownExtra, sizeof(ownExtra));
        if (ex) memcpy(&ownMore, (void*)&ex->more, sizeof(ownMore));
        else memset(&ownMore, 0, sizeof(ownMore));
        flushRange(&ownMore, sizeof(ownMore));
        l.ready = ready ? 1 : 0;
        l.cssChar = cssChar;
        l.charKind = charKind;
        l.costume = costume;
        l.stagePick = stagePick;
        l.asl = aslLow;
        l.game = game;
        asm volatile("" ::: "memory");
        l.seq++;     // written last
        flushRange(&l, sizeof(l));
    }

    void setLockInStage(u16 stagePick, u16 asl)
    {
        LockIn& l = g_block.local.lockIn;
        const u8 aslLow = (u8)asl, aslHigh = (u8)(asl >> 8);
        if (l.stagePick == stagePick && l.asl == aslLow && g_block.local.lockAslHigh == aslHigh) return;
        g_block.local.lockAslHigh = aslHigh;
        flushRange(&g_block.local.lockAslHigh, 1);
        l.stagePick = stagePick;
        l.asl = aslLow;
        asm volatile("" ::: "memory");
        l.seq++;     // written last
        flushRange(&l, sizeof(l));
    }

    void asciiToU16(u16* dst, const char* src, int max)
    {
        int i = 0;
        for (; i < max - 1 && src[i]; i++) {
            dst[i] = (u8)src[i];
        }
        for (; i < max; i++) {
            dst[i] = 0;
        }
    }

    void u16ToAscii(char* dst, const u16* src, int max)
    {
        int i = 0;
        for (; i < max - 1 && src[i]; i++) {
            u16 c = src[i];
            if (c == 0xFF03) {
                c = '#'; // full-width number sign, as Slippi uses
            }
            dst[i] = (c < 0x80) ? (char)c : '?';
        }
        dst[i] = 0;
    }

    // Names and lines from Dolphin, the server and other players in the game's own text: MuMsg::printf
    // prints UTF-8 (the keypad's text is full-width UTF-8), and the game's font draws what it has
    // (Latin-1, kana) and its ■ for the rest (kanji, hangul). Control characters (the message
    // system reads them as commands), lone surrogates and the bidi controls become '?'.
    bool putUtf8(char* dst, int* o, int size, u16 c)
    {
        if (c < 0x20 || c == 0x7F || (c >= 0x80 && c < 0xA0) || (c >= 0xD800 && c < 0xE000) ||
            (c >= 0x202A && c <= 0x202E) || (c >= 0x2066 && c <= 0x2069) || c == 0xFEFF) {
            c = '?';
        }
        int n = c < 0x80 ? 1 : c < 0x800 ? 2 : 3;
        if (*o + n >= size) return false;
        char* d = dst + *o;
        if (n == 1) {
            d[0] = (char)c;
        } else if (n == 2) {
            d[0] = (char)(0xC0 | (c >> 6));
            d[1] = (char)(0x80 | (c & 0x3F));
        } else {
            d[0] = (char)(0xE0 | (c >> 12));
            d[1] = (char)(0x80 | ((c >> 6) & 0x3F));
            d[2] = (char)(0x80 | (c & 0x3F));
        }
        *o += n;
        return true;
    }

    void u16ToUtf8(char* dst, int size, const u16* src, int units)
    {
        int o = 0;
        for (int i = 0; i < units && src[i]; i++) {
            u16 c = src[i];
            if (c == 0xFF03) c = '#';   // full-width number sign, as Slippi uses
            if (!putUtf8(dst, &o, size, c)) break;
        }
        dst[o] = 0;
    }

    int utf8Fit(const char* s, int n)
    {
        int p = n;
        while (p > 0 && ((u8)s[p - 1] & 0xC0) == 0x80) p--;
        if (p == 0 || (p == n && (u8)s[p - 1] < 0x80)) return n;
        u8 lead = (u8)s[p - 1];
        int len = lead >= 0xF0 ? 4 : lead >= 0xE0 ? 3 : lead >= 0xC0 ? 2 : 1;
        return p - 1 + len > n ? p - 1 : n;
    }

    u16 utf8Next(const char* s, int* i)
    {
        const u8* p = (const u8*)s + *i;
        if (p[0] < 0x80) {
            *i += 1;
            return p[0];
        }
        if ((p[0] & 0xE0) == 0xC0 && (p[1] & 0xC0) == 0x80) {
            *i += 2;
            return (u16)(((p[0] & 0x1F) << 6) | (p[1] & 0x3F));
        }
        if ((p[0] & 0xF0) == 0xE0 && (p[1] & 0xC0) == 0x80 && (p[2] & 0xC0) == 0x80) {
            *i += 3;
            return (u16)(((p[0] & 0x0F) << 12) | ((p[1] & 0x3F) << 6) | (p[2] & 0x3F));
        }
        *i += 1;
        return '?';
    }
}
