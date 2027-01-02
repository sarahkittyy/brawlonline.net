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
#ifdef WII_NATIVE
#include "wii/menu.h"
#include <OS/OSCache.h>
#include <OS/OSError.h>
#ifdef WII_STAGING
namespace wii { void stagingTick(unsigned); }
#else
#include "wii/player.h"
namespace wii { void liveTick(unsigned); }
#ifdef WII_PLAYER
class CoreApi;
#include "wii/chat_api.h"
#include "wii/rooms_api.h"
#include "wii/rb_api.h"
#include "wii/offline_replay.h"
#include "wii/game_log.h"
#include "room_rules.h"
#ifdef WII_CHAT_DEMO
namespace wii { void heapWatch(const char* scene); }
#endif
namespace wii { void gameTick(unsigned); void installUnpack(CoreApi*); void installIpcGuard(CoreApi*); }
#endif
#endif
#endif
#include <gf/gf_scene.h>
#include <memory.h>
#include <mu/mu_msg.h>
#include <string.h>

#include "bgm_start_delay.h"
#include "menu_song.h"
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
#ifdef WII_PLAYER
#include "wii/gcadapter.h"
#include "wii/bench.h"
#endif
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

#if defined(WII_NATIVE) && defined(WII_PLAYER)
    // The ONLINE page's line while it says what keeps this Wii offline. The game prints a line only when the cursor
    // moves, so without noticeTick an error stayed there long after the Wii was online.
    static struct { MuMsg* msg; u32 window, line; void* msbin; const char* text; } s_notice;
    static const char* offlineNotice()
    {
        const auto& menu=wii::menu;
        if(menu.net && menu.account && !menu.needsClose) return NULL;
        return menu.loginNotice?menu.loginNotice:"Checking your Brawl Online account...";
    }
    static void noticeTick()
    {
        if(!s_notice.msg) return;
        typedef void (*PrintIndexFn)(MuMsg*, u32, u32, void*);
        if(!Online::inScene("muMenuMain")) s_notice.msg=NULL;
        else if(offlineNotice()!=s_notice.text)
            ((PrintIndexFn)0x800B91B8)(s_notice.msg,s_notice.window,s_notice.line,s_notice.msbin);
    }
#endif

    static bool hkPrintIndex(MuMsg* self, u32 window, u32 line, void* msbin)
    {
#if defined(WII_NATIVE) && defined(WII_PLAYER)
        if(self==s_notice.msg && window==s_notice.window) s_notice.msg=NULL;   // another line takes its place
#endif
        PPOM::Debug& dbg = PPOM::g_block.debug;
        u32 lr = (u32)__builtin_return_address(0);
        logEntry(lr, (u32)self, window, (s16)line, (u32)(msbin ? msbin : self->m_msgData));
        if (dbg.cfg & PPOM::CFG_TEXT) {
            // A NULL msbin means "the MuMsg's own data" (MuMsg::setMsgData).
            const void* data = msbin ? msbin : self->m_msgData;
            const char* text = Text::overrideFor(self, window, line, data, lr);
#if defined(WII_NATIVE) && defined(WII_PLAYER)
            if (text && Online::inScene("muMenuMain")) {
                bool friends=!strcmp(text,"Play a specific person.");
                if(friends || !strcmp(text,"Compete against online opponents.") || !strcmp(text,"Play ranked matches.")) {
                    // Signed in: the PC client's own caption. Otherwise what keeps it offline.
                    if(const char* why=offlineNotice()) {
                        text=why;
                        s_notice.msg=self; s_notice.window=window; s_notice.line=line;
                        s_notice.msbin=msbin; s_notice.text=why;
                    }
                }
            }
#endif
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
#if defined(WII_PLAYER) && defined(WII_ROLLBACK)
        // A frame played again: only what follows the match. The rest is for the menus or for once a frame.
        if (wii::rb::api && *wii::rb::api->rerun) { OnlineMenu::tick(); return; }
#endif
        useOwnTracklists();
        Build::soloPokemonModules();
#ifndef WII_NATIVE
        Build::repairBufferedDashes(); // Brawl Minus only
#endif
        Build::publish();
#ifdef WII_NATIVE
        // The PowerPC time base runs at 60.75 MHz. Accumulate deltas so
        // the low word wrapping every 70 seconds does not reset timeouts.
        static unsigned last,ms,rest;
        unsigned tick;
        asm volatile("mftb %0" : "=r"(tick));
        unsigned elapsed=tick-last;
        last=tick;
        ms+=elapsed/60750;
        rest+=elapsed%60750;
        if(rest>=60750) { ++ms; rest-=60750; }
#ifdef WII_STAGING
        wii::stagingTick(ms);
#else
#ifdef WII_PLAYER
        wii::gca::tick();
#ifdef WII_BENCH
        wii::bench::tick();
#endif
        wii::gamelog::tick(ms);
        if(Online::inScene("muMenuMain")) wii::roomsCode::load();
        wii::playerTick(ms);
        wii::roomsCode::tick(ms);
        wii::gameTick(ms);
        noticeTick();
#ifdef WII_CHAT_DEMO
        if(Online::inScene("muMenuMain")) wii::chat::load();
        wii::chat::demo(ms);
        wii::heapWatch(currentSceneName());
#endif
        wii::chat::pads(ms,RoomRules::isOpen() || CodeEntry::active() || !Online::inScene("scSelctCharacter"));
#endif
        wii::liveTick(ms);
#endif
        wii::menu.tick(PPOM::g_block.mailbox,ms,&PPOM::g_block.local);
#ifdef WII_PLAYER
        wii::roomsCode::publish(ms);
#endif
#endif
        RandomFilter::tick();
        OnlineMenu::tick();
        OnlineMatch::tickResults();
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
#ifdef WII_PLAYER
        if (pad >= 0 && pad < 4) wii::gca::rumble(pad, command == 1);
#endif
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
#ifdef WII_PLAYER
    // PADRead(PADStatus[4]) 0x80215FC4, called once a pass by gfPadSystem::updateLowGC: a port without a
    // controller takes the one in that port of a Wii U's GameCube adapter (wii/gcadapter.cpp), before the
    // game and P+'s codes (light presses, layouts) see it. So it is a GameCube controller to everything.
    typedef u32 (*PadReadFn)(wii::gca::PadStatus*);
    static PadReadFn s_origPadRead = NULL;
    static u32 hkPadRead(wii::gca::PadStatus* status)
    {
        const u32 motors = s_origPadRead(status);
#ifdef WII_BENCH
        return wii::bench::pads(status, motors | wii::gca::fill(status));
#else
        return motors | wii::gca::fill(status);
#endif
    }
#endif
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

#if defined(WII_STAGING) || defined(WII_PLAYER)
    // Match the desktop pacing hooks in HLE_Misc.cpp. Brawl can normally
    // run several logic ticks after one controller pass when a VI is late.
    extern "C" { unsigned boDriveGame=0; }
    // Same main-loop boundary as the desktop client. Dispatch before
    // updateGame reads its slots. Preserve volatile registers around C++.
    __attribute__((naked)) static void loopHook() {
        asm volatile(
            "stwu 1,-96(1)\n\t"
            "stw 0,8(1)\n\t"
            "mflr 0\n\t"
            "stw 0,12(1)\n\t"
            "mfcr 0\n\t"
            "stw 0,16(1)\n\t"
            "mfxer 0\n\t"
            "stw 0,20(1)\n\t"
            "stw 3,24(1)\n\tstw 4,28(1)\n\tstw 5,32(1)\n\tstw 6,36(1)\n\t"
            "stw 7,40(1)\n\tstw 8,44(1)\n\tstw 9,48(1)\n\tstw 10,52(1)\n\t"
            "stw 11,56(1)\n\tstw 12,60(1)\n\t"
            "bl boLoopTick\n\t"
            "lwz 3,24(1)\n\tlwz 4,28(1)\n\tlwz 5,32(1)\n\tlwz 6,36(1)\n\t"
            "lwz 7,40(1)\n\tlwz 8,44(1)\n\tlwz 9,48(1)\n\tlwz 10,52(1)\n\t"
            "lwz 11,56(1)\n\tlwz 12,60(1)\n\t"
            "lwz 0,20(1)\n\tmtxer 0\n\t"
            "lwz 0,16(1)\n\tmtcr 0\n\t"
            "lwz 0,12(1)\n\tmtlr 0\n\t"
            "lwz 0,8(1)\n\taddi 1,1,96\n\t"
            "lis 25,0x8001\n\tori 25,25,0x71b8\n\tmtctr 25\n\t"
            "li 25,1\n\tbctr\n\t");
    }
    __attribute__((naked)) static void elapsedHook() {
        asm volatile(
            "mfcr 12\n\t"
            "lis 3, boDriveGame@ha\n\t"
            "lwz 3, boDriveGame@l(3)\n\t"
            "cmpwi 3,0\n\t"
            "beq 1f\n\t"
            "li 20,1\n\t"
            "1: mtcr 12\n\t"
            "mr 3,26\n\t"
            "lis 12,0x8001\n\t"
            "ori 12,12,0x72d4\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }
    __attribute__((naked)) static void stepsHook() {
        asm volatile(
            "mfcr 12\n\t"
            "lis 3, boDriveGame@ha\n\t"
            "lwz 3, boDriveGame@l(3)\n\t"
            "cmpwi 3,0\n\t"
            "beq 2f\n\t"
            // 1 runs one confirmed step. 2 stops after a failed barrier.
            "andi. 20,3,1\n\t"
            "lhz 3,0xf8(23)\n\t"
            "stw 3,0xfc(23)\n\t"
            "b 1f\n\t"
            "2: lhz 3,0xf8(23)\n\t"
            "1: mtcr 12\n\t"
            "lis 12,0x8001\n\t"
            "ori 12,12,0x7310\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }
#endif
#if defined(WII_STAGING) || defined(WII_PLAYER)
    // P+ returns here after updateLow. The preceding call already clobbers
    // volatile registers. Restore LR and replay the displaced lbz.
    __attribute__((naked)) static void padPassHook() {
        asm volatile(
            "stwu 1,-32(1)\n\t"
            "mflr 0\n\t"
            "stw 0,28(1)\n\t"
            "bl boRestorePads\n\t"
            "lwz 0,28(1)\n\t"
            "mtlr 0\n\t"
            "addi 1,1,32\n\t"
            "lbz 0,0x340(31)\n\t"
            "lis 12,0x8002\n\t"
            "ori 12,12,0xba88\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }
#endif
#ifdef WII_NATIVE
    // Wii 3.2.1 CSE.asm ReadSoundInfo. During a scene change the
    // match field can be the sentinel 1 (DAR 0x41 at 0x80573f70).
    // Use CSE's own doNotForce path for low values. Never edit the card.
    static void guardSoundScene()
    {
        static const u32 expected[] = {
            0x3d80805a,0x818c0060,0x818c0004,0x818c004c,
            0x2c0c0000,0x41820044,0x818c0040,0x2c0c0000,0x4082002c
        };
        u32* code=reinterpret_cast<u32*>(0x80573f58);
        if (*reinterpret_cast<volatile u32*>(0x80573e00)!=0xc21c7d00) return;
        for(unsigned i=0;i<sizeof(expected)/sizeof(*expected);i++)
            if(code[i]!=expected[i]) return;
        code[4]=0x280c1000; // cmplwi r12,4096
        code[5]=0x41800044; // blt doNotForce
        DCFlushRange(code+4,8);
        ICInvalidateRange(code+4,8);
        OSReport("[BO-Wii] CSE scene guard active\n");
    }
#endif
#ifdef WII_PLAYER
    // gfSceneManager's part of each step of the game: a late console runs several of them after one look at the
    // controllers, and the replay of an offline match has a frame for each (wii/offline_replay.inc).
    static int (*s_origStep)(void*);
    static int hkStep(void* scenes)
    {
        wii::offline::step();
        return s_origStep(scenes);
    }
    // The last thing of a step, after its tasks.
    static void (*s_origStepEnd)(void*);
    static void hkStepEnd(void* scenes)
    {
        s_origStepEnd(scenes);
        wii::offline::made();
    }
#endif
    void install(CoreApi* api)
    {
#ifdef WII_NATIVE
        guardSoundScene();
#endif
#ifdef WII_PLAYER
        if(*(volatile u32*)0x8002d1a0==0x9421ffe0 && *(volatile u32*)0x8002d32c==0x9421ffe0) {
            api->syReplaceFunc(0x8002d1a0,reinterpret_cast<void*>(hkStep),(void**)&s_origStep);
            api->syReplaceFunc(0x8002d32c,reinterpret_cast<void*>(hkStepEnd),(void**)&s_origStepEnd);
        }
#endif
#if defined(WII_STAGING) || defined(WII_PLAYER)
        if(*(volatile u32*)0x800171b4==0x3b200001)
            api->sySimpleHook(0x800171b4,reinterpret_cast<void*>(loopHook));
        else OSReport("[BO-Wii] loop hook mismatch\n");
        if(*(volatile u32*)0x8002ba84==0x881f0340) {
            api->sySimpleHook(0x8002ba84,reinterpret_cast<void*>(padPassHook));
        } else OSReport("[BO-Wii] pad hook mismatch\n");
        if(*(volatile u32*)0x800172d0==0x7f43d378 && *(volatile u32*)0x8001730c==0xa07700f8) {
            api->sySimpleHook(0x800172d0,reinterpret_cast<void*>(elapsedHook));
            api->sySimpleHook(0x8001730c,reinterpret_cast<void*>(stepsHook));
        }
#endif
#if defined(WII_NATIVE) && defined(WII_PLAYER)
        wii::installUnpack(api);
        wii::installIpcGuard(api);
#ifdef WII_BENCH
        if(*(volatile u32*)0x801d8a44==0x9421ffd0)
            api->syReplaceFunc(0x801d8a44,reinterpret_cast<void*>(wii::bench::crashed),(void**)&wii::bench::crash);
#else
        if(*(volatile u32*)0x801d8a44==0x9421ffd0)
            api->syReplaceFunc(0x801d8a44,reinterpret_cast<void*>(wii::gamelog::crashed),(void**)&wii::gamelog::crash);
#endif
#endif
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
#ifdef WII_PLAYER
        if (*(volatile u32*)0x80215FC4 == 0x9421FFB0 && *(volatile u32*)0x80029598 == 0x481ECA2D)
            api->syReplaceFunc(0x80215FC4, reinterpret_cast<void*>(hkPadRead), (void**)&s_origPadRead);
        // (another build of the game: no adapter)
#endif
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
        MenuSong::install(api);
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
