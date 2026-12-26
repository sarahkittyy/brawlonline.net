// PPOnline: Slippi-style online menus built from Brawl/P+'s own screens, fonts and messages.
//
// Hooks (all verified clear of P+ v3.2 codeset patches with tools/gamecode/pplus_hooks.py):
//   MuMsg::printIndex      0x800B91B8  replace  -> relabel message lines (Text::overrideFor)
//   gfPadSystem::updateSystem 0x8002A210 replace -> per-frame tick (menus; mailbox polling; potato mode)
//   MuMsg::beginPrint      0x800B8EE8  replace  -> debug log of MuMsg::printf callers
//   MuMsg::create          0x800B8930  replace  -> debug log of message objects
//   gfSceneManager::setNextSequence 0x8002D640 replace -> boot to the ONLINE page (boot_menu.cpp)
//   gfPadSystem::startMotor x2 0x8002A9E8 / 0x8002A948, stopMotor 0x8002AA8C, stopMotorH 0x8002AB00
//                          replace -> a port outside 0-7 does nothing (it overwrote the pad thread)
//   PADControlMotor        0x802162A4  replace  -> online match: only this player's port rumbles,
//                          on the controller they locked in with
//   ResFont code map lookup 0x8015E410 replace -> a character the font lacks is drawn as a
//                          fullwidth form or a lookalike it has (Text::fallbackChar)
#include <gf/gf_scene.h>
#include <memory.h>
#include <mu/mu_msg.h>
#include <string.h>

#include "bgm_start_delay.h"
#include "own_songs.h"
#include "build.h"
#include "potato.h"
#include "local_aspect.h"
#include "screen_shake.h"
#include "sound_groups.h"
#include "stage_clock.h"
#include "online.h"
#include "online_menu.h"
#include "netmenu.h"
#include "ppom.h"
#include "random_filter.h"
#include "sss_cursors.h"
#include "sss_strike_hint.h"
#include "skins.h"
#include "sss_portraits.h"
#include "stage_legal.h"

namespace Rpc { void tick(); }

namespace Text { void installFontFallback(CoreApi* api); }

namespace Online {

    typedef bool (*PrintIndexFn)(MuMsg*, u32, u32, void*);
    typedef void (*PadUpdateFn)(void*);
    typedef void (*BeginPrintFn)(MuMsg*, u32);
    typedef MuMsg* (*MsgCreateFn)(u32, u32, u32);

    static PrintIndexFn s_origPrintIndex = NULL;
    static PadUpdateFn s_origPadUpdate = NULL;
    static BeginPrintFn s_origBeginPrint = NULL;
    static MsgCreateFn s_origMsgCreate = NULL;

    static void logEntry(u32 lr, u32 msg, u32 window, s16 line, u32 data)
    {
        PPOM::Debug& dbg = PPOM::g_block.debug;
        if (!(dbg.cfg & PPOM::CFG_LOG)) return;
        PPOM::PrintLog& e = dbg.log[dbg.printCount % PPOM::DEBUG_LOG];
        e.lr = lr;
        e.msg = msg;
        e.window = (u16)window;
        e.line = line;
        e.data = data;
        dbg.printCount++;
    }


    const char* currentSceneName()
    {
        u32 mgr = *(u32*)0x805A0060;
        if (!isPtr(mgr)) return "";
        u32 scene = *(u32*)(mgr + 4);
        if (!isPtr(scene)) return "";
        u32 name = *(u32*)scene;
        if (!isPtr(name)) return "";
        return (const char*)name;
    }

    bool inScene(const char* name) { return strcmp(currentSceneName(), name) == 0; }

    const char* msbinLine(const void* msbin, int line, int* outLen)
    {
        if (!msbin || line < 0) return NULL;
        const u32* offs = (const u32*)msbin;
        u32 n = offs[0] / 4;   // the offset table is followed directly by the text
        if ((u32)line + 1 >= n) return NULL;
        if (outLen) *outLen = (int)(offs[line + 1] - offs[line]);
        return (const char*)msbin + offs[line];
    }

    bool msbinLineContains(const void* msbin, int line, const char* needle)
    {
        int len = 0;
        const char* s = msbinLine(msbin, line, &len);
        if (!s) return false;
        int nl = strlen(needle);
        // (no memcmp in the DOL; a call to it would stay unresolved)
        for (int i = 0; i + nl <= len; i++) {
            int k = 0;
            while (k < nl && s[i + k] == needle[k]) k++;
            if (k == nl) return true;
        }
        return false;
    }

    // MuMsg::attachScnMdlSimple (0x800B8C90) attaches a window through Message::attachMsgBuf
    // (0x8006B518): the window's draw callback (its buffer, Message+0x1D8 [window], +0x20) goes at
    // the head of the model's callback chain (ScnObj +0xD4), with the callback that was there as
    // its next (+0x18). Nothing takes it out first, so a window attached again to a model that had
    // it already made the chain a loop, and the next draw's callbacks (Message's 0x8006B9BC, which
    // calls its next before drawing) called each other until the stack ran out (bug report #812:
    // R+'s bar places came with the server's hello after the character select had attached the
    // bar's windows, which re-attached them; EmissaryRecomp closed with a stack overflow). So a
    // window already in the chain is taken out of it first, and the attach is as the first one.
    static const u32 MSG_DRAW_CALLBACK = 0x8006B9BC;   // a message callback's vtable +0x1C
    void attachMsgWindow(MuMsg* msg, u32 window, u32 scnMdl, u32 node, float size)
    {
        u8* message = msg ? (u8*)msg->m_message : NULL;
        u32 bufs = isPtr((u32)message) ? *(u32*)(message + 0x1D8) : 0;
        u32 buf = isPtr(bufs) ? *(u32*)(bufs + 4 * window) : 0;
        if (isPtr(buf) && isPtr(scnMdl)) {
            const u32 own = buf + 0x20;
            u32* link = (u32*)(scnMdl + 0xD4);
            // Through the chain's message callbacks (another kind's next is not at +0x18).
            for (int i = 0; i < 32 && isPtr(*link); i++) {
                const u32 cb = *link;
                if (cb == own) {
                    *link = *(u32*)(own + 0x18);
                    break;
                }
                const u32 vt = *(u32*)cb;
                if (!isPtr(vt) || *(u32*)(vt + 0x1C) != MSG_DRAW_CALLBACK) break;
                link = (u32*)(cb + 0x18);
            }
        }
        typedef void (*AttachFn)(MuMsg*, u32, u32 scnMdl, u32 node, float size);
        ((AttachFn)0x800B8C90)(msg, window, scnMdl, node, size);
    }

    static bool hkPrintIndex(MuMsg* self, u32 window, u32 line, void* msbin)
    {
        PPOM::Debug& dbg = PPOM::g_block.debug;
        u32 lr = (u32)__builtin_return_address(0);
        logEntry(lr, (u32)self, window, (s16)line, (u32)(msbin ? msbin : self->m_msgData));
        if (dbg.cfg & PPOM::CFG_TEXT) {
            // A NULL msbin means "the MuMsg's own data" (MuMsg::setMsgData).
            const void* data = msbin ? msbin : self->m_msgData;
            const char* text = Text::overrideFor(self, window, line, data, lr);
            if (text) {
                dbg.overrides++;
                Text::printStyled(self, window, data, line, text);
                return true;
            }
        }
        return s_origPrintIndex(self, window, line, msbin);
    }

    // The player's own song odds (bug report #443, 2026-12-02: "plz let me change the stage music
    // odds"). P+'s My Music (sora_menu_main.rel, also reached from the stage select) saves a stage's
    // odds to /sound/tracklist/<stage>.tlst, but the netplay codeset (NETBOOST.GCT,
    // Net-StageFiles.asm's FileNameLocation3) reads every tracklist, My Music's own list included,
    // from /sound/netplaylist/, so online a change was written and never read: the menu showed the
    // old odds again and the stages drew from them. The folder's name is a string in the codeset's
    // copy in RAM, pointed to by 0x8053CFF8 (the code handler stores that pointer every frame, the
    // string is never written again): it now says /sound/tracklist/, as offline P+ (BOOST.GCT) has
    // it. The two folders are the same on a stock card. Netplay used its own list so lockstep
    // players draw the same song; here each player's song is their own (one-song tracklists
    // against stock ones played without a checksum mismatch, docs/gameplay-rollback-status.md
    // Phase 20), the RNG is seeded again at the stage's construction, and the codeset's RAM is
    // outside the rollback set. In an Other Games room every player has the host's card.
    static void useOwnTracklists()
    {
        static const char NETPLAY_FOLDER[] = "/sound/netplaylist/";
        static const char OWN_FOLDER[] = "/sound/tracklist/";
        const u32 p = *(u32*)0x8053CFF8;
        if (!isPtr(p) || !isPtr(p + sizeof(NETPLAY_FOLDER))) return;
        char* folder = (char*)p;
        if (strcmp(folder, NETPLAY_FOLDER) == 0)
            memcpy(folder, OWN_FOLDER, sizeof(OWN_FOLDER));
    }

    // gfPadSystem::updateSystem runs once per game frame on the main thread: our tick.
    static void hkPadUpdate(void* padSystem)
    {
        s_origPadUpdate(padSystem);
        PPOM::g_block.debug.frames++;
        useOwnTracklists();
        Build::soloPokemonModules();
        Build::repairBufferedDashes();
        Build::publish();
        RandomFilter::tick();
        OnlineMenu::tick();
        StageLegal::tick();
        SssPortraits::tick();
        SssCursors::tick();
        SssStrikeHint::tick();
        Rpc::tick();
        Potato::tick();
    }

    // gfPadSystem's rumble: startMotor(port, frames) 0x8002A9E8, startMotor(port) 0x8002A948,
    // stopMotor(port) 0x8002AA8C and stopMotorH(port) 0x8002AB00 store to m_padMotorMasks[port]
    // (u16, +0xB58 + 2 * port) with no bounds check, and the word before the array (+0xB54) is the
    // pad thread the pad alarm resumes. The stage select rumbles the port that pressed A or START,
    // and with any controller in charge (0xF0) it finds it by scanning the pads: -1 when no pad
    // pressed it, as for the A the ranked stage select leaves with once the steps are done
    // (stage_legal.cpp). startMotor(-1, 10) wrote 0x000A over the pointer's low half (0x805BA100
    // became 0x805B000A), the pad thread never ran again and the controllers were dead for the
    // rest of the run (players' logs 2026-10-11/12, after game 1's stage pick timed out or the
    // opponent picked). A port outside 0-7 does nothing.
    typedef void (*MotorFramesFn)(void*, int, u16);
    typedef void (*MotorFn)(void*, int);
    static MotorFramesFn s_origStartMotorFrames = NULL;
    static MotorFn s_origStartMotor = NULL;
    static MotorFn s_origStopMotor = NULL;
    static MotorFn s_origStopMotorH = NULL;

    static void hkStartMotorFrames(void* ps, int port, u16 frames)
    {
        if ((u32)port < 8) s_origStartMotorFrames(ps, port, frames);
    }
    static void hkStartMotor(void* ps, int port)
    {
        if ((u32)port < 8) s_origStartMotor(ps, port);
    }
    static void hkStopMotor(void* ps, int port)
    {
        if ((u32)port < 8) s_origStopMotor(ps, port);
    }
    static void hkStopMotorH(void* ps, int port)
    {
        if ((u32)port < 8) s_origStopMotorH(ps, port);
    }

    // PADControlMotor(chan, command) 0x802162A4 (0 stop, 1 rumble, 2 stop hard) is where every
    // rumble reaches a GameCube controller: gfPadSystem's startMotor / stopMotor / stopMotorH /
    // stopMotorAllForce / maskMotor, the pad thread's motor timers (updateGame) and pauseNotify,
    // all with the in-game port as the channel. It sends the command only to a channel with a
    // controller plugged in (the SDK's EnabledBits). Online the in-game ports are the session's
    // players, not this machine's controllers: this player's controller is the one that locked in
    // (LOCAL lockPad, which Dolphin's session reads), at any port. So P2 playing with the controller
    // in port 1 got P1's rumble, and none of their own (bug report, 2026-10-20). In an online
    // match (setRumblePorts) only this player's in-game port rumbles, on their controller; every
    // other port's commands are dropped (also in a replay or a watched game: nobody's).
    // A Wii Remote's rumble goes the same way through the SDK's WPADControlMotor(chan, command)
    // (0x8021A558), which gfPadSystem calls for its pads 4-7 (chan = pad - 4): a player on a Wii
    // Remote has their port's Wii Remote pad in the match (OnlineMatch's setup), and their
    // controller may be a Wii Remote or a GameCube port of this machine.
    typedef void (*PadMotorFn)(int, u32);
    static PadMotorFn s_origPadControlMotor = NULL;
    static PadMotorFn s_origWpadControlMotor = NULL;
    static volatile u8 s_rumbleMapped = 0;
    static volatile u8 s_rumbleFrom = 0xFF;   // the pad (0-7) the local player's port rumbles
    static volatile u8 s_rumbleTo = 0xFF;     // their controller (LOCAL lockPad, 0-7)

    static void motor(int pad, u32 command)
    {
        if (pad >= 0 && pad < 4) s_origPadControlMotor(pad, command);
        else if (pad >= 4 && pad < 8) s_origWpadControlMotor(pad - 4, command);
    }

    static void routeMotor(int pad, u32 command)
    {
        if (s_rumbleMapped) {
            if ((u32)pad != s_rumbleFrom || s_rumbleTo >= 8) return;
            pad = s_rumbleTo;
        }
        motor(pad, command);
    }

    static void hkPadControlMotor(int chan, u32 command) { routeMotor(chan, command); }
    static void hkWpadControlMotor(int chan, u32 command) { routeMotor(chan + 4, command); }

    void setRumblePorts(bool mapped, u8 from, u8 to)
    {
        if (!mapped) from = to = 0xFF;
        if ((mapped ? 1 : 0) == s_rumbleMapped && from == s_rumbleFrom && to == s_rumbleTo) return;
        // A change (into or out of an online match): stop every motor, so none started under the
        // old mapping keeps running (its stop would now go elsewhere or be dropped).
        s_rumbleMapped = 0;
        for (int pad = 0; pad < 8; pad++) motor(pad, 0);
        s_rumbleFrom = from;
        s_rumbleTo = to;
        s_rumbleMapped = mapped ? 1 : 0;
    }

    // MuMsg::beginPrint: log MuMsg::printf calls (line = -2, data = printf's caller).
    static void hkBeginPrint(MuMsg* self, u32 window)
    {
        u32 lr = (u32)__builtin_return_address(0);
        if (lr >= 0x800B9230 && lr < 0x800B92D8) {
            u32 caller = *(u32*)(*(u32*)(*(u32*)__builtin_frame_address(0)) + 4);
            logEntry(caller, (u32)self, window, -2, 0);
            StageLegal::onSssPrint(caller);
        }
        s_origBeginPrint(self, window);
    }

    // MuMsg::create: log message objects (line = -3, window = their window count).
    static MuMsg* hkMsgCreate(u32 font, u32 heap, u32 windows)
    {
        MuMsg* m = s_origMsgCreate(font, heap, windows);
        logEntry((u32)__builtin_return_address(0), (u32)m, windows, -3, font);
        StageLegal::onMsgCreate(m, (u32)__builtin_return_address(0));
        return m;
    }

    void install(CoreApi* api)
    {
        PPOM::g_block.debug.cfg = PPOM::CFG_TEXT | PPOM::CFG_WIFI_HOOKS | PPOM::CFG_LOG;
        PPOM::g_block.local.lockTeam = PPOM::TEAM_NONE;   // no team picked (the CSS has no team control yet)
        api->syReplaceFunc(0x800B91B8, reinterpret_cast<void*>(hkPrintIndex), (void**)&s_origPrintIndex);
        api->syReplaceFunc(0x8002A210, reinterpret_cast<void*>(hkPadUpdate), (void**)&s_origPadUpdate);
        api->syReplaceFunc(0x800B8EE8, reinterpret_cast<void*>(hkBeginPrint), (void**)&s_origBeginPrint);
        api->syReplaceFunc(0x800B8930, reinterpret_cast<void*>(hkMsgCreate), (void**)&s_origMsgCreate);
        api->syReplaceFunc(0x8002A9E8, reinterpret_cast<void*>(hkStartMotorFrames), (void**)&s_origStartMotorFrames);
        api->syReplaceFunc(0x8002A948, reinterpret_cast<void*>(hkStartMotor), (void**)&s_origStartMotor);
        api->syReplaceFunc(0x8002AA8C, reinterpret_cast<void*>(hkStopMotor), (void**)&s_origStopMotor);
        api->syReplaceFunc(0x8002AB00, reinterpret_cast<void*>(hkStopMotorH), (void**)&s_origStopMotorH);
        api->syReplaceFunc(0x802162A4, reinterpret_cast<void*>(hkPadControlMotor), (void**)&s_origPadControlMotor);
        api->syReplaceFunc(0x8021A558, reinterpret_cast<void*>(hkWpadControlMotor), (void**)&s_origWpadControlMotor);
        NetMenu::install(api);
        OnlineMenu::install(api);
        RandomFilter::install(api);
        StageLegal::install(api);
        SssPortraits::install(api);
        Skins::install(api);
        AnyoneMenu::install(api);
        BootMenu::install(api);
        LocalAspect::install(api);
        ScreenShake::install(api);
        SoundGroups::install(api);
        BgmStartDelay::install(api);
        OwnSongs::install(api);
        StageClock::install(api);
        Text::installFontFallback(api);
    }
}

namespace Text {

    // A message command's length in bytes, as Brawl's own text walker counts it (fn_8006CF54,
    // which printMsgBuf runs over a line to measure it; its jump table at 0x804541F8), or 0 for
    // a byte that ends the walk there (0x00, 0x01, 0x05, 0x06, 0x09, 0x15, 0x17-0x1A, the line
    // break 0x0A and anything printable).
    static int commandLength(const u8* p, int left)
    {
        static const u8 LEN[0x1E] = {0, 0, 2, 3, 5, 0, 0, 2, 2, 0, 0, 0, 5, 3, 2, 3,
                                     3, 5, 2, 1, 0, 0, 0, 0, 0, 0, 0, 2, 3, 2};
        if (left < 1 || p[0] >= 0x1E) return 0;
        if (p[0] == 0x0B) return left >= 3 ? 3 + p[1] + p[2] : 0;
        if (p[0] == 0x14 || p[0] == 0x16) {
            if (left < 2) return 0;
            int fields = (p[1] & 1) + ((p[1] >> 1) & 1) + ((p[1] >> 2) & 1);
            return 2 + (p[0] == 0x14 ? 2 : 4) * fields;
        }
        return LEN[p[0]];
    }

    // A message line is "<style commands><text>\x13" (Brawl msbin: \x12 opens a style group,
    // \x13 closes it; the CSS's rule line is 12 02 0C 00 00 00 FF <text> 13: its colour black).
    // An override keeps the line's commands and puts its own text after them. They go through
    // MuMsg::printf's "%s", where a 00 ends the string, so they are copied command by command
    // (their parameters can be any byte): a colour's 00 is written as 01 (the same colour to
    // the eye), any other command with a 00 in it is left out whole. Bug report #272: the old
    // copy walked back from the line's end over printable bytes and stopped at the colour's 00,
    // so the rule line kept 12 02 0C without the colour's four bytes and the game read the first
    // four bytes of our text as the colour. With an opponent's Japanese name first on the line
    // (the loser's "<name> is picking, then you"), the game's text walker (fn_8006CF54) then
    // stood on the middle byte of a character, where it never moves on: the game froze on the
    // CSS. (ASCII only lost its first four letters for a frame; the " " this once returned froze
    // the same way, walking past the line's end.) Writes the prefix into `out` (room for
    // `room`), returns its length: 0 for a line with no style group or one this walk does not
    // know, which then prints as plain text.
    static int stylePrefix(const char* s, int len, char* out, int room)
    {
        const u8* p = (const u8*)s;
        if (len <= 0 || p[0] != 0x12) return 0;
        int i = 0, n = 0;
        while (i < len && p[i] < 0x20 && p[i] != 0x13) {
            int k = commandLength(p + i, len - i);
            if (k <= 0 || i + k > len) return 0;
            const bool colour = p[i] == 0x0C || p[i] == 0x04;   // RGBA (Message::setColor's)
            bool nul = false;
            for (int j = 1; j < k; j++) nul |= p[i + j] == 0;
            if (!nul || colour) {
                if (n + k > room) return 0;
                for (int j = 0; j < k; j++) out[n++] = (char)(p[i + j] ? p[i + j] : 1);
            }
            i += k;
        }
        return i < len && p[i] >= 0x20 ? n : 0;
    }

    static char s_buf[256];

    void printStyled(MuMsg* msg, u32 window, const void* msbin, u32 line, const char* text)
    {
        int len = 0;
        const char* orig = Online::msbinLine(msbin, line, &len);
        int n = orig ? stylePrefix(orig, len, s_buf, 64) : 0;
        const bool group = n > 0;
        for (int i = 0; text[i] && n < (int)sizeof(s_buf) - 2; i++) s_buf[n++] = text[i];
        if (group) s_buf[n++] = 0x13;
        s_buf[n] = 0;
        msg->printf(window, "%s", s_buf);
    }

    // A character a font has no glyph for came out as the font's "unknown" glyph: in font_hira,
    // the heavy face of the character select's name plates and of most menus, a solid white cell
    // (underscores in names showed in the game as big white rectangles). An
    // account name may have any ASCII but \ and ` (server/crates/common codes.rs is_name_char),
    // and font_hira has no # $ ( ) * < > [ ] ^ _ { | }. It has the fullwidth forms of
    // # $ ( ) ^ _ (＿ is a full-cell underscore), so those are drawn instead; the rest get a
    // lookalike it has. A fullwidth character a font lacks falls back to its ASCII form. The k-th
    // replacement for `c` (k = 0, 1), or 0 when there is none.
    u16 fallbackChar(u16 c, int k)
    {
        if (c >= 0x21 && c <= 0x7E) {
            if (k == 0) return (u16)(c + 0xFEE0);   // ！ .. ～
            switch (c) {
                case '*': return 0x00D7;                 // ×
                case '[': case '{': return 0xFF08;       // （
                case ']': case '}': return 0xFF09;       // ）
                case '<': return 0x2190;                 // ←
                case '>': return 0x2192;                 // →
                case '|': return 'l';
                case '`': return 0x2032;                 // ′
                default: return 0;
            }
        }
        if (k == 0 && c >= 0xFF01 && c <= 0xFF5E) return (u16)(c - 0xFEE0);
        if (k == 0 && c == 0x3000) return ' ';   // the ideographic space
        return 0;
    }

    // nw4r::ut::ResFontBase's code map lookup (0x8015E410: font, map, character -> glyph index or
    // 0xFFFF), which Brawl's GetGlyph, GetCharWidth and GetCharWidths call for the first map whose
    // range has the character, and whose 0xFFFF they turn into the font's alterCharIndex (all
    // three cache the result per font, at +0x18/+0x1A, for the character asked). On a 0xFFFF the
    // replacements are looked up the same way, in the same font; only text drawing reads this.
    typedef u16 (*FindGlyphFn)(void* font, const u8* map, u16 c);
    static FindGlyphFn s_origFindGlyph = NULL;

    static u16 findInFont(void* font, u16 c)
    {
        const u32 info = *(u32*)((u8*)font + 0x14);   // FontInformation
        if (!Online::isPtr(info)) return 0xFFFF;
        u32 m = *(u32*)(info + 0x10);                 // its first FontCodeMap (+8 the next)
        for (int guard = 0; Online::isPtr(m) && guard < 64; guard++, m = *(u32*)(m + 8)) {
            const u8* map = (const u8*)m;
            if (c >= *(const u16*)map && c <= *(const u16*)(map + 2)) return s_origFindGlyph(font, map, c);
        }
        return 0xFFFF;
    }

    static u16 hkFindGlyph(void* font, const u8* map, u16 c)
    {
        u16 g = s_origFindGlyph(font, map, c);
        for (int k = 0; g == 0xFFFF && k < 2; k++) {
            const u16 f = fallbackChar(c, k);
            if (f) g = findInFont(font, f);
        }
        return g;
    }

    void installFontFallback(CoreApi* api)
    {
        api->syReplaceFunc(0x8015E410, reinterpret_cast<void*>(hkFindGlyph), (void**)&s_origFindGlyph);
    }
}
