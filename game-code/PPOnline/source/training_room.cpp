// The waiting room (docs/game-code.md, "The waiting room"; include/training_room.h).
//
// Brawl's own "With Anyone" search waits in a room: sqNetAnyOkiraku (sora_scene module 1) goes
// from the CSS to state 5, which builds a one-player match on the Online Training stage (stage
// kind 0x37, players 1-6 none) and plays it as scMelee (states 6/7) until the network says every
// player is in; state 7 then takes the scene's exit code to state 8, the network match setup.
// Brawlback Gen 1 used that room the same way (Rollback_Hooks.cpp, setNextAnyOkirakuCaseFive).
//
// Ours, for Unranked and Ranked (not Direct, not rooms, not replays):
//  - the CSS's START locks in and searches as before, then leaves the CSS for the room
//    (OnlineMenu::startSearch -> enter(); state 3 -> state 5, onSelStage);
//  - state 5 is Brawl's own; at its end (hookAfterSetup) the CPU the player chose to fight goes
//    into the setup's second player (addCpu), else nothing changes in it;
//  - in the room the online menu's tick keeps polling the search and gives the banner its line
//    (OnlineMenu::tickWaitingRoom); this file spawns the Sandbag and prints the banner;
//  - the room ends as Brawl's own ends when its search has found everyone (the room operator's
//    result, end/tick); state 7 (hookState7) then goes on by how it was ended: to OnlineMatch's setup
//    (state 3, g_onlineMatchGame armed: Unranked), or back to the CSS (Ranked's game setup, a
//    cancel, an error), never to Brawl's network match setup (state 8).
//
// Dolphin never takes the room for the online match: its scMelee checks skip a match with one
// human on the Online Training stage (GameplayRollback.cpp IsWaitingRoom; a match on P+'s Training
// Room, the same stage, has two or more).
#include <memory.h>
#include <string.h>

#include <it/it_manager.h>
#include <mu/mu_msg.h>

#include "build.h"
#include "menu_song.h"
#include "online.h"
#include "online_menu.h"
#include "ppom.h"
#include "skins.h"
#include "training_room.h"

extern "C" {
    extern u8 g_onlineMatchGame;
}

namespace TrainingRoom {

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < MEM2_END); }

    enum State {
        ST_NONE = 0,
        ST_CSS_LEFT = 1,   // the CSS is leaving for the room (state 3 sets up the room)
        ST_SETUP = 2,      // state 5 ran: the room loads
        ST_ROOM = 3,       // the room's scMelee runs
    };
    static u8 s_state;
    static u8 s_end;            // End: how the room was ended (END_NONE: by the game itself)
    static u32 s_roomFrames;    // frames in the room's scMelee
    static u32 s_stopFrames;    // frames since the end was asked for

    // The banner (Brawl's own scrolling message line in the room).
    static MuMsg* s_bannerMsg;
    static u32 s_bannerWindow;
    static char s_banner[128];
    static bool s_bannerRed;
    static bool s_bannerDirty;
    // fitBanner: the banner whose box and scroll Brawl made (box half width, scroll rate) were read.
    static MuMsg* s_fitMsg;
    static float s_fitBox;
    static float s_fitRate;

    // The Sandbag (the Sandbag item, Item_Sandbag 0x31, in the middle of the stage).
    static const u32 SANDBAG_FIRST_FRAME = 30;      // after the room's start
    static const u32 SANDBAG_RESPAWN_FRAMES = 90;   // after it is gone (knocked out)
    // On a stage that makes its own Sandbag (stageMakesSandbag) the first one is the stage's: ours
    // waits until it is out and is made only while none is there.
    static const u32 SANDBAG_OWN_STAGE_FIRST_FRAME = 180;
    static u8 s_sandbagStep;        // 0 nothing, 1 archive asked for, 2 out
    static u32 s_sandbagWait;

    // sora_melee's player slots: the pointer at its .bss+0x5910 (sqNetAnyOkiraku's decide
    // function keeps its address in r28) points to seven objects whose +0x5D flags say whether the
    // slot is in use (0x04) or not (0x08). State 5 sets them for the room (slot 0 in use, the
    // others not), and nothing on the way into the match sets them back: the match then made no
    // fighters at all. So they are kept from before the room and put back after it.
    static const u32 SLOT_FLAGS = 0x5D, SLOT_USED = 0x04, SLOT_UNUSED = 0x08;
    // What a slot has loaded: its state (0 nothing, 2 loading, 3 loaded), the fighter and the
    // costume's file number, which the game compares with the match's player to keep it or load again
    // (0x809463BC..0x80946444).
    static const u32 SLOT_STATE = 0x44, SLOT_KIND = 0x5A, SLOT_COLOUR = 0x5B;
    static u8 s_slotFlags[7];
    static bool s_haveSlotFlags;

    static u8* meleeSlot(int i)
    {
        u32 m = *(u32*)0x800030C8;   // the loaded modules (OSModuleInfo list)
        for (int n = 0; isPtr(m) && n < 64; n++, m = *(u32*)(m + 4)) {
            if (*(u32*)m != 27) continue;   // sora_melee
            u32 nsec = *(u32*)(m + 0xC), secs = *(u32*)(m + 0x10);
            if (nsec <= 6 || !isPtr(secs)) return NULL;
            u32 bss = *(u32*)(secs + 6 * 8) & ~1u;   // OSLink puts the .bss address there
            u32 arr = isPtr(bss) ? *(u32*)(bss + 0x5910) : 0;
            u32 p = isPtr(arr) ? *(u32*)(arr + 4 * i) : 0;
            return isPtr(p) ? (u8*)p : NULL;
        }
        return NULL;
    }

    bool slotHolds(int slot, u8 kind, u8 file)
    {
        const u8* p = meleeSlot(slot);
        return p && (p[SLOT_STATE] == 2 || p[SLOT_STATE] == 3) && p[SLOT_KIND] == kind && (p[SLOT_COLOUR] & 0x7F) == file;
    }

    // A fighter with an effects file per costume (Fit<Name>Etc<NN>.pac: Sonic, Knuckles and R.O.B.
    // in P+, Zero in Cobalt too) has its effect bank registered once, under the costume's number. The
    // same costume in a second slot is a copy of the first's files whose bank is not registered
    // again, and a slot that gives its fighter up takes the bank out by name, for the other slot as
    // well. That happens from game 2 on: this player's fighter in slot 0 and the last match's P2 in
    // slot 1 are loaded as the CSS is left, and for a P2 who stays on that character both are theirs;
    // the setup then puts the opponent in slot 0, and P2 had none of those effects on that machine
    // (bug report #1217, Zero's saber slashes). Whether the kept `slot` has to load again for it: one
    // of the slots not in `kept` holds its fighter in its costume, and such a bank is registered
    // (EffectsEX.asm: Sonic's are the first, 0x237 + the costume). Other fighters share one file,
    // which the game counts the users of.
    static const u32 EFFECT_MANAGER = 0x805A0148;   // ecMgr: +0x58 its banks (0x18 each: +0 the archive, +0x10 the id), +0x5C how many
    static const u32 COSTUME_BANKS = 0x237;
    bool losesEffects(int slot, u8 kept)
    {
        const u8* p = meleeSlot(slot);
        if (!p) return false;
        bool shared = false;
        for (int i = 0; i < 4; i++)
            if (i != slot && !(kept & (1u << i)) && slotHolds(i, p[SLOT_KIND], p[SLOT_COLOUR] & 0x7F)) shared = true;
        const u32 mgr = *(u32*)EFFECT_MANAGER;
        if (!shared || !isPtr(mgr)) return false;
        const u32 banks = *(u32*)(mgr + 0x58), n = *(u32*)(mgr + 0x5C);
        for (u32 i = 0; isPtr(banks) && i < n && i < 64; i++)
            if (*(u32*)(banks + 0x18 * i) && *(u32*)(banks + 0x18 * i + 0x10) >= COSTUME_BANKS) return true;
        return false;
    }

    static void keepSlotFlags()
    {
        // (Four slots exist; the other pointers are null.)
        for (int i = 0; i < 7; i++) {
            u8* p = meleeSlot(i);
            s_slotFlags[i] = p ? p[SLOT_FLAGS] : 0;
        }
        s_haveSlotFlags = true;
    }

    static void restoreSlotFlags()
    {
        if (!s_haveSlotFlags) return;
        s_haveSlotFlags = false;
        for (int i = 0; i < 7; i++) {
            u8* p = meleeSlot(i);
            if (p) p[SLOT_FLAGS] = (u8)((p[SLOT_FLAGS] & ~(SLOT_USED | SLOT_UNUSED)) | (s_slotFlags[i] & (SLOT_USED | SLOT_UNUSED)));
        }
    }

    // ---- A CPU instead of the Sandbag (board card, 2027-01-01) ----
    // Settings > Game > Waiting Room (SKINS roomCpu, roomCpuKind). State 5 leaves every player but
    // the first empty: the CPU is made into the second at its end, as Brawl's Wi-Fi sequence makes
    // its own (state 8, text+0x374F0): state 1, the AI's behaviour and its rank. The room is a time
    // match without an end, so a CPU that is knocked out comes back by itself.
    static const u8 STATE_CPU = 1;
    static const u8 AI_FIGHT = 0, AI_STAND = 1;   // Training's CPU ACTION: 1 stands still, 2 walks, 3 jumps (tried in the room, 2027-01-01)
    typedef u8 (*CpuRankFn)(int level);           // 0-8 (levels 1-9) -> the AI's rank, 0-100
    static const u32 CPU_RANK = 0x80051F10;
    static bool s_cpu;       // this room has the CPU
    static u8 s_cpuLevel;    // 0-9
    static u8 s_cpuKind;     // gmCharacterKind

    // As the search starts, still on the CSS, whose roster RANDOM draws from.
    static void chooseCpu()
    {
        const PPOM::Skins& l = PPOM::g_block.skins;
        s_cpu = l.roomCpu >= 1 && l.roomCpu <= 10;
        if (!s_cpu) return;
        s_cpuLevel = (u8)(l.roomCpu - 1);
        const u8 kind = l.roomCpuKind == PPOM::ROOM_CPU_SAME ? PPOM::g_block.local.lockIn.charKind : l.roomCpuKind;
        // (A character this build has not, Roy in Brawl, is a random one too.)
        s_cpuKind = l.roomCpuKind != PPOM::ROOM_CPU_RANDOM && Build::playableCharKind(kind) ? kind
                                                                                            : Build::charKindOf(Build::randomCss());
        if (!Build::playableCharKind(s_cpuKind)) s_cpu = false;
    }

    // Its costume: the first, or the second beside a player in the first of the same character (the
    // same files twice would also share one effect bank: losesEffects).
    static u8 cpuCostume()
    {
        const PPOM::LockIn& li = PPOM::g_block.local.lockIn;
        return OnlineMatch::listedCostume(s_cpuKind, li.charKind == s_cpuKind && (li.costume & PPOM::COSTUME_COLOUR) == 0 ? 1 : 0);
    }

    static void addCpu()
    {
        const u32 gg = *(u32*)0x805A00E0;
        const u32 mm = isPtr(gg) ? *(u32*)(gg + 8) : 0;
        u8* slot = meleeSlot(1);
        if (!isPtr(mm) || !slot) {
            s_cpu = false;
            return;
        }
        u8* p = (u8*)mm + 0x98 + 0x5C;   // gmPlayerInitData 1
        const u8 costume = cpuCostume();
        p[0x00] = s_cpuKind;
        p[0x01] = STATE_CPU;
        p[0x05] = OnlineMatch::costumeFile(s_cpuKind, costume);
        p[0x06] = costume;
        p[0x07] = 0;       // no controller
        p[0x0B] = 1;       // (no team battle: as the other ports' own)
        p[0x18] = 0x78;    // no name tag
        p[0x1E] = s_cpuLevel ? AI_FIGHT : AI_STAND;
        p[0x1F] = s_cpuLevel ? ((CpuRankFn)CPU_RANK)(s_cpuLevel - 1) : 0;
        slot[SLOT_FLAGS] = (u8)((slot[SLOT_FLAGS] & ~SLOT_UNUSED) | SLOT_USED);
    }

    static void fadeOut();
    static bool fadedOut();
    static void fadeBackIn();

    bool active() { return s_state != ST_NONE; }

    bool running() { return s_state == ST_ROOM && Online::inScene("scMelee"); }

    void abandon()
    {
        if (s_state == ST_NONE) return;
        if (s_state == ST_CSS_LEFT) fadeBackIn();   // still on the CSS: it comes back out of the fade
        restoreSlotFlags();
        s_state = ST_NONE;
        s_end = END_NONE;
        s_bannerMsg = NULL;
        PPOM::g_block.debug.lastError = 0x7A1B;   // tests: the room was abandoned
    }

    void enter()
    {
        s_state = ST_CSS_LEFT;
        s_end = END_NONE;
        s_roomFrames = 0;
        s_stopFrames = 0;
        s_bannerMsg = NULL;
        s_fitMsg = NULL;
        s_banner[0] = 0;
        s_bannerDirty = true;
        s_sandbagStep = 0;
        s_sandbagWait = 0;
        chooseCpu();
        fadeOut();
        // tests: the room's flow: 0xF the step (State, 7 after the room), 0xF0 the room's
        // exit code, 0xF00 how it was ended, 0x10000 banner seen, 0x20000 Sandbag made, 0x40000
        // a Sandbag refused, 0x80000 the room's song played, 0x100000 a CPU in it. (scratch[5] is otherwise the
        // keypad's, which never runs meanwhile.)
        PPOM::g_block.debug.scratch[5] = 1;
    }

    // The room's operator, StOperatorInfoWifiPractice (scMelee+0x68; sora_melee, vtable at sec5
    // +0x53868). Its process (text+0x259188) is Brawl's network search, a state machine that runs
    // while OP_ACTIVE is set; it ends with OP_MATCHED (everyone found) or OP_ERROR, and clears
    // OP_ACTIVE. Its result (vtable +0x70, text+0x25A554) is the room's exit code: OP_ERROR 4-6 by
    // the network error, else OP_LEFT 3, else OP_MATCHED (1, "go on", state 7 -> 8). The room
    // ends once the operator is inactive with a result. Setting these is how the room is ended
    // here; the exit code does not matter (state 7 goes on by s_end). (Forcing the scene's exit
    // through the scene manager hung the game in the task scheduler's teardown.)
    static const u32 OP_ERROR = 0x14C, OP_LEFT = 0x14D, OP_MATCHED = 0x14E, OP_ACTIVE = 0x14F;

    static u8* roomOperator()
    {
        u32 mgr = *(u32*)0x805A0060;
        u32 scene = isPtr(mgr) ? *(u32*)(mgr + 4) : 0;
        u32 op = isPtr(scene) ? *(u32*)(scene + 0x68) : 0;
        if (!isPtr(op)) return NULL;
        u32 name = *(u32*)op;   // gfTask::m_taskName
        if (!isPtr(name) || strcmp((const char*)name, "StOperatorInfoWifiPractice") != 0) return NULL;
        return (u8*)op;
    }

    void end(int how)
    {
        if (s_state != ST_ROOM || s_end != END_NONE) return;
        s_end = (u8)how;
        s_stopFrames = 0;
        fadeOut();
        PPOM::g_block.debug.scratch[5] = (PPOM::g_block.debug.scratch[5] & ~0xF00u) | ((u32)how << 8);
    }

    void setBanner(const char* text, bool red)
    {
        if (!text) text = "";
        // The status line's break (U+2028, online_menu.cpp STATUS_BREAK) is a space in the
        // one-line banner.
        char t[sizeof(s_banner)];
        int n = 0;
        for (int i = 0; text[i] && n < (int)sizeof(t) - 1; i++) {
            if ((u8)text[i] == 0xE2 && (u8)text[i + 1] == 0x80 && (u8)text[i + 2] == 0xA8) {
                t[n++] = ' ';
                i += 2;
            } else {
                t[n++] = text[i];
            }
        }
        t[n] = 0;
        text = t;
        if (red == s_bannerRed && strncmp(text, s_banner, sizeof(s_banner) - 1) == 0) return;
        strncpy(s_banner, text, sizeof(s_banner) - 1);
        s_banner[sizeof(s_banner) - 1] = 0;
        s_bannerRed = red;
        s_bannerDirty = true;
    }

    const char* line(MuMsg* msg, u32 window, u32 line, const void* msbin)
    {
        if (s_state != ST_ROOM && s_state != ST_SETUP) return NULL;
        if (!Online::msbinLineContains(msbin, (int)line, "Registering")) return NULL;
        s_bannerMsg = msg;
        s_bannerWindow = window;
        s_bannerDirty = true;
        PPOM::g_block.debug.scratch[5] |= 0x10000;   // tests: the banner line was seen
        return s_banner[0] ? s_banner : NULL;
    }

    static void fitBanner();
    static void printBanner()
    {
        if (!s_bannerMsg || !s_bannerDirty) return;
        s_bannerDirty = false;
        fitBanner();
        if (s_bannerRed) s_bannerMsg->setFontColor(s_bannerWindow, 255, 0, 0, 255);
        else s_bannerMsg->setFontColor(s_bannerWindow, 255, 255, 255, 255);
        s_bannerMsg->printf(s_bannerWindow, "%s", s_banner);
    }

    // Brawl's own Online Training stage module (st_otrain.rel: the disc's room, which vBrawl's
    // waiting room plays, and R+'s own Online Training, 2026-12-10) makes a Sandbag of its own, as
    // Brawl's "With Anyone" room has. With ours too the room had two. gfModuleManager (*0x805A0038)
    // keeps 16 gfModuleInfo (60 bytes) from +8: the module at +0, its name at +0x1A.
    static bool stageMakesSandbag()
    {
        u32 mgr = *(u32*)0x805A0038;
        if (!isPtr(mgr)) return false;
        for (int i = 0; i < 16; i++) {
            u32 info = mgr + 8 + 60 * i;
            if (isPtr(*(u32*)info) && strncmp((const char*)(info + 0x1A), "st_otrain.rel", 14) == 0) return true;
        }
        return false;
    }

    // That stage's process (text+0x350) makes a Sandbag and, once it is gone, the next, while its byte
    // +0x1E4 is set: the read of it (text+0x370) gives 0 in a room with a CPU. The module is loaded
    // anew for every room.
    static const u32 OTRAIN_ID = 86, OTRAIN_READ = 0x370, OTRAIN_WORD = 0x880301E4;   // lbz r0, 0x1E4(r3)
    static void stopStageSandbags()
    {
        u32 m = *(u32*)0x800030C8;   // the loaded modules (OSModuleInfo list)
        for (int n = 0; isPtr(m) && n < 64; n++, m = *(u32*)(m + 4)) {
            if (*(u32*)m != OTRAIN_ID) continue;
            const u32 secs = *(u32*)(m + 0x10), text = isPtr(secs) ? *(u32*)(secs + 8) & ~1u : 0;
            u32* read = (u32*)(text + OTRAIN_READ);
            if (!isPtr(text) || *read != OTRAIN_WORD) return;
            *read = 0x38000000;   // li r0, 0
            DCFlushRange(read, 4);
            ICInvalidateRange(read, 4);
            return;
        }
    }

    // The Sandbag such a stage has made, out of the way of a CPU.
    static void removeStageSandbag()
    {
        stopStageSandbags();
        itManager* im = itManager::getInstance();
        if (!im || !isPtr((u32)im) || !im->getItemNum(Item_Sandbag)) return;
        // (volatile: its `at` is called through the game's own vtable, which no symbol names.)
        soArrayFixed<BaseItem*>* volatile items = &im->m_itemArrayList;
        soArrayFixed<BaseItem*>* list = items;
        for (u32 i = 0; i < list->size(); i++) {
            BaseItem* it = list->at(i);
            if (!it || it->m_kind != Item_Sandbag) continue;
            im->removeItem(it);
            return;
        }
    }

    static void tickSandbag(u32 frames, u8& step, u32& wait)
    {
        itManager* im = itManager::getInstance();
        if (!im || !isPtr((u32)im)) return;
        if (step == 2) {
            if (im->getItemNum(Item_Sandbag)) return;
            // Gone (knocked out): a new one after a while.
            step = 1;
            wait = SANDBAG_RESPAWN_FRAMES;
            return;
        }
        if (step == 0) {
            if (frames < (stageMakesSandbag() ? SANDBAG_OWN_STAGE_FIRST_FRAME : SANDBAG_FIRST_FRAME)) return;
            im->preloadItemKindArchive(Item_Sandbag, 0, itArchive::Common, false);
            step = 1;
            return;
        }
        if (wait) {
            wait--;
            return;
        }
        if (!im->isCompItemKindArchive(Item_Sandbag, 0, false)) return;
        if (im->getItemNum(Item_Sandbag)) {   // the stage's own: it is the room's
            PPOM::g_block.debug.scratch[5] |= 0x20000;   // tests: a Sandbag is out
            step = 2;
            return;
        }
        Vec3f pos = {0.0f, 20.0f, 0.0f};
        BaseItem* it = im->createItem(&pos, 1.0f, Item_Sandbag);
        PPOM::g_block.debug.scratch[5] |= it ? 0x20000 : 0x40000;   // tests: made / failed
        if (!it) {
            wait = SANDBAG_RESPAWN_FRAMES;
            return;
        }
        step = 2;
    }

    // The pair room's Sandbag (pairSandbag): its own state, in the plugin's .bss, which the
    // gameplay session rolls back with the match, and timed by the match's game frame, so every
    // machine and every resimulation makes it on the same frame. Its archive is asked for at frame
    // SANDBAG_FIRST_FRAME, and loads on the file thread, on each machine in its own time: made as
    // soon as it was there (the room's way), the Sandbag came a frame or two apart on the two
    // machines, and they desynced later, when a fighter's effect ran on one of them only (4 of 4
    // 80 s games in the harness; none without the Sandbag). So it is made at PAIR_SANDBAG_FRAME,
    // after the rollback session's start (game frame 120), where the session waits out every file
    // read still in flight on both machines.
    static const u32 PAIR_SANDBAG_FRAME = 130;
    static u8 s_pairBagStep;
    static u32 s_pairBagWait;

    void pairReset()
    {
        s_pairBagStep = 0;
        s_pairBagWait = 0;
    }

    void pairSandbag(u32 frame)
    {
        if (s_pairBagStep == 1 && frame < PAIR_SANDBAG_FRAME) return;
        tickSandbag(frame, s_pairBagStep, s_pairBagWait);
    }

    // ---- The fade (the user's, 2026-10-16) ----
    // Each way into and out of the room loads for a second or two, with the last frame frozen on
    // the screen. The screen goes black over FADE_OUT_FRAMES instead, stays black through the load,
    // and the next scene (the room, the match, the CSS) comes out of black over FADE_IN_FRAMES:
    // a black quad over the frame, drawn by MatchHud's frame hook (after the frame is drawn, before
    // its copy to the screen) with the alpha fadeAlpha gives. Out: from the START that searched,
    // and before the room ends (end() waits for it). In: from the first frame of the first scene
    // after a load screen. Only the picture changes; nothing of the game's state does.
    static const u32 FADE_OUT_FRAMES = 12, FADE_IN_FRAMES = 18;
    static const u32 FADE_MAX_FRAMES = 60 * 20;   // never stuck black: give up after 20 s
    enum Fade { FADE_NONE = 0, FADE_OUT = 1, FADE_IN = 2 };
    static u8 s_fade;
    static bool s_fadeLoaded;     // a load screen has run since the fade out began
    static bool s_fadePair;       // the fade is the pair room's: its match shows at PAIR_SHOW_FRAME
    static bool s_fadeWaitGame;   // in the next scMelee, waiting for its first game frame
    static u32 s_fadeGameFrame;   // the game frame counter when that scMelee was first seen
    static const u32 GAME_FRAME = 0x901812A4;    // g_GameFrame's frame counter
    static const u32 GAME_FRAME_P = 0x901812B4;  // its persistent counter (from the scene's start)
    static u32 s_fadeFrames;
    static u32 s_fadeTotal;

    // A 2v2 party's pair room has no countdown (OnlineMatch's pairNoCountdown): its players hold
    // still until the rollback session starts (game frame 120, Gprb DEFAULT_START_FRAME; until then
    // every machine runs the inputs held at the start), and the screen stays black until then.
    static const u32 PAIR_SHOW_FRAME = 120 - FADE_IN_FRAMES / 2;

    static void fadeOut()
    {
        s_fade = FADE_OUT;
        s_fadePair = false;
        s_fadeLoaded = false;
        s_fadeWaitGame = false;
        s_fadeFrames = 0;
        s_fadeTotal = 0;
    }

    static bool fadedOut() { return s_fade == FADE_OUT && s_fadeFrames >= FADE_OUT_FRAMES; }

    void fadeForPairRoom()
    {
        fadeOut();
        s_fadePair = true;
    }

    bool screenBlack() { return fadedOut(); }

    // A fade out given up before its load (the search cancelled on the CSS): back in from as dark
    // as it got.
    static void fadeBackIn()
    {
        if (s_fade != FADE_OUT) return;
        const u32 dark = FADE_IN_FRAMES * s_fadeFrames / FADE_OUT_FRAMES;   // in-frames of black left
        s_fade = FADE_IN;
        s_fadeFrames = FADE_IN_FRAMES - (dark < FADE_IN_FRAMES ? dark : FADE_IN_FRAMES);
    }

    static u8 fadeAlphaNow();
    u8 fadeAlpha()
    {
        const u8 a = fadeAlphaNow();
        // tests: the alpha drawn, scratch[5] bits 24-31
        PPOM::g_block.debug.scratch[5] = (PPOM::g_block.debug.scratch[5] & 0x00FFFFFFu) | ((u32)a << 24);
        return a;
    }

    static u8 fadeAlphaNow()
    {
        if (s_fade == FADE_NONE) return 0;
        if (++s_fadeTotal > FADE_MAX_FRAMES) {
            s_fade = FADE_NONE;
            return 0;
        }
        const char* scene = Online::currentSceneName();
        if (s_fade == FADE_OUT) {
            if (strcmp(scene, "scMemoryChange") == 0) {
                s_fadeLoaded = true;
            } else if (s_fadeLoaded) {
                // The next scene runs. An scMelee loads its stage and fighters first and shows
                // nothing meanwhile: it comes out of black at its first simulation frame, as
                // Dolphin's session finds it (GameplaySession IsSimStart: the frame counter has
                // started again while the persistent one runs on), with a counter new to this
                // scene (changed since the scene began).
                bool ready = true;
                if (strcmp(scene, "scMelee") == 0) {
                    const u32 gf = *(u32*)GAME_FRAME, pc = *(u32*)GAME_FRAME_P;
                    if (!s_fadeWaitGame) {
                        s_fadeWaitGame = true;
                        s_fadeGameFrame = gf;
                    }
                    ready = gf != s_fadeGameFrame && gf >= 1 && gf < 600 && pc > gf &&
                            (!s_fadePair || gf >= PAIR_SHOW_FRAME);
                }
                if (ready) {
                    s_fade = FADE_IN;
                    s_fadeFrames = 0;
                }
            }
        }
        if (s_fade == FADE_OUT) {
            if (s_fadeFrames < FADE_OUT_FRAMES) s_fadeFrames++;
            return (u8)(255 * s_fadeFrames / FADE_OUT_FRAMES);
        }
        if (++s_fadeFrames >= FADE_IN_FRAMES) {
            s_fade = FADE_NONE;
            return 0;
        }
        return (u8)(255 - 255 * s_fadeFrames / FADE_IN_FRAMES);
    }

    // The room's HUD (ifWifiprTask's interface object, the global at r13-0x4120 = 0x805A0300):
    // +0x18 the banner, +0x1C.. seven player panels ("Seeking...", the players' names), each a
    // small state machine (+8 its state; setState 0x800FD96C runs the new state's entry from the
    // table at 0x804090F0; 0 is none). The user does not want the panels in the room (2026-10-16):
    // every frame each one is put back to none; the banner stays.
    static const u32 WIFIPR_HUD = 0x805A0300;
    static void hidePanels()
    {
        typedef void (*SetStateFn)(void* panel, int state);
        u32 hud = *(u32*)WIFIPR_HUD;
        if (!isPtr(hud)) return;
        for (int i = 0; i < 7; i++) {
            u32 panel = *(u32*)(hud + 0x1C + 4 * i);
            if (isPtr(panel) && *(u32*)(panel + 8) != 0) ((SetStateFn)0x800FD96C)((void*)panel, 0);
        }
    }

    // The banner's letters keep one width however long its line is (board card, 2026-12-08: a
    // search of several games names them all, and the line got narrower with each game).
    // Brawl fits the line into its message window's box (width mode auto, MuMsg window setting
    // word 0 bits 0x0C000000 = 0; box +4..+0x10 = 320, -24, -320, 24), squeezing a long line, and
    // the banner's model scrolls that box across the screen (its node animation). The one-game
    // search's line, already squeezed into the box, is the normal width: a longer line gets a box
    // as many times wider as it has letters more. The box alone would put the line's ends on the
    // screen as the scroll starts and ends; the model alone would scroll its box further and
    // faster. So the model is scaled in x (ScnLeaf scale, +0xDC) as far as needed for the wider box
    // to start and end off a 16:9 screen, the box takes the rest, and the animation runs that much
    // slower (gfModelAnimation update rate) so the line moves at Brawl's speed. Measured in the
    // room: the box's centre starts 1030 units right of the screen's centre, a 16:9 screen reaches
    // 694 units each side (720 with a margin). The banner object (HUD +0x18): +0 its MuObject (+0x10
    // the model, +0x14 its animation), +4 its MuMsg.
    static const char BANNER_NORMAL[] = "UNRANKED - Searching for opponent - Hold START to cancel";
    static const float BANNER_START = 1030.0f;
    static const float SCREEN_HALF = 720.0f;

    static int letters(const char* s)
    {
        int n = 0;
        for (; *s; s++)
            if (((u8)*s & 0xC0) != 0x80) n++;   // UTF-8: not a continuation byte
        return n;
    }

    static void fitBanner()
    {
        typedef float (*GetRateFn)(u32 anim);
        typedef void (*SetRateFn)(u32 anim, float rate);
        u32 hud = *(u32*)WIFIPR_HUD;
        if (!isPtr(hud)) return;
        u32 banner = *(u32*)(hud + 0x18);
        if (!isPtr(banner) || *(MuMsg**)(banner + 4) != s_bannerMsg) return;
        u32 object = *(u32*)banner;
        if (!isPtr(object)) return;
        u32 model = *(u32*)(object + 0x10);
        u32 anim = *(u32*)(object + 0x14);
        u32 windows = *(u32*)((u32)s_bannerMsg + 0xC);   // the window settings, 0x48 bytes each
        if (!isPtr(model) || !isPtr(anim) || !isPtr(windows)) return;
        float* box = (float*)(windows + 0x48 * s_bannerWindow);
        if (s_fitMsg != s_bannerMsg) {
            s_fitMsg = s_bannerMsg;
            s_fitBox = box[1];
            s_fitRate = ((GetRateFn)0x80028744)(anim);   // gfModelAnimation::getUpdateRate
        }
        if (!(s_fitBox > 0.0f)) return;
        const float wider = (float)letters(s_banner) / (float)letters(BANNER_NORMAL);
        float model_x = 1.0f;
        if (wider > 1.0f) {
            model_x = (SCREEN_HALF + s_fitBox * wider) / BANNER_START;
            if (model_x > wider) model_x = wider;
            if (model_x < 1.0f) model_x = 1.0f;
        }
        const float box_x = wider > 1.0f ? wider / model_x : 1.0f;
        box[1] = s_fitBox * box_x;
        box[3] = -s_fitBox * box_x;
        *(float*)(model + 0xDC) = model_x;
        if (s_fitRate > 0.0f)
            ((SetRateFn)0x80028650)(anim, s_fitRate / model_x);   // gfModelAnimation::setUpdateRate
    }

    static void noteScene();
    void tick()
    {
        noteScene();
        if (!running()) return;
        s_roomFrames++;
        PPOM::g_block.debug.scratch[5] = (PPOM::g_block.debug.scratch[5] & ~0xFu) | ST_ROOM;
        hidePanels();
        printBanner();
        if (s_end == END_NONE) {
            if (s_cpu) {
                PPOM::g_block.debug.scratch[5] |= 0x100000;
                removeStageSandbag();
            } else {
                tickSandbag(s_roomFrames, s_sandbagStep, s_sandbagWait);
            }
            return;
        }
        // Ended: once the screen is black (the fade), the room's operator ends it, as when
        // Brawl's own search has found everyone (its result, below); asked again until it is
        // the operator's.
        s_stopFrames++;
        if (!fadedOut() && s_stopFrames < FADE_OUT_FRAMES + 30) return;   // (the fade is drawn per frame)
        u8* op = roomOperator();
        if (op && op[OP_ACTIVE]) {
            op[OP_MATCHED] = s_end == END_MATCH ? 1 : 0;
            op[OP_LEFT] = s_end == END_MATCH ? 0 : 1;
            op[OP_ACTIVE] = 0;
        }
    }

    // The room's player from this player's lock-in (the character, Random already drawn, and the
    // costume): Brawl's Wi-Fi CSS writes no selection when it leaves, and state 5 copies the
    // player from the CSS's record (gmSelCharData+0xB8: +0 character, +1 state, +5 colour).
    static void fillPlayer()
    {
        u32 gg = *(u32*)0x805A00E0;
        u32 selp = isPtr(gg) ? *(u32*)(gg + 0x10) : 0;
        if (!isPtr(selp)) return;
        const PPOM::LockIn& li = PPOM::g_block.local.lockIn;
        // (Any character the build can lock in, Build::playableCharKind: a mod's own fighters have
        // kinds past P+'s, and with P+'s bound the room came up with no fighter at all.)
        if (!li.ready || !Build::playableCharKind(li.charKind)) return;
        u8* rec = (u8*)selp + 0xB8;
        rec[0x00] = li.charKind;
        rec[0x01] = 0;                                   // human
        // The colour. In a skin (Skins) its own CSS slot, which the CSS's fighter already is and
        // only this machine sees here: the lock-in has the stock slot it stands in for, so the
        // room showed that one and the skin looked as if it did not load (bug reports #992, #993).
        const int own = Skins::ownCssSlot();
        rec[0x05] = own >= 0 && !(li.costume & PPOM::COSTUME_ALTS) ? (u8)own : li.costume & PPOM::COSTUME_COLOUR;
        // P+'s alt (hold Z / R on the search's START) from the lock-in, and none in the other
        // slots: P+ sets the costume from its alt words every frame, and the room's fighter (slot
        // 0) wore whatever alt the last online match had left on that slot (bug report #38).
        const u8 alt[4] = {(u8)(li.costume & PPOM::COSTUME_ALTS), 0, 0, 0};
        OnlineMatch::setAltCostumes(alt);
        // The name tag the search locked in with, whose controls the room's fighter gets (the
        // match setup gives the player's controller the tag's layout). The record still had the
        // tag the CSS was built with (OnlineMenu::restoreTag): the last lock-in's, none on the
        // boot's first CSS, so the room played a search behind (bug report #73).
        rec[0x18] = OnlineMenu::lockedTagRecord();
        // Its tag costume too (bug report #397): the room's fighter is slot 0, the CSS's fighter
        // kept, and the room loads no other (bug report #590: no reload byte for them).
        const u8 tags[4] = {rec[0x18], 0x78, 0x78, 0x78};
        // (The CPU's slot too when the last match's P2 in it was that fighter: it may have worn a skin.)
        const bool held = s_cpu && slotHolds(1, s_cpuKind, OnlineMatch::costumeFile(s_cpuKind, cpuCostume()));
        OnlineMatch::setTagCostumes(tags, 0, held ? 3 : 1);
        // The controller that searched (LOCAL lockPad: GameCube ports 0-3, Wii Remotes 4-7), as
        // the match's controller numbers are (the pad + 1: GameCube 1-4, Wii Remotes 5-8). State 5
        // copies the record's byte as it is; the Wi-Fi CSS leaves 0 there, which is no
        // controller: the room's fighter stood still.
        const u8 pad = PPOM::g_block.local.lockPad;
        rec[0x07] = (u8)((pad < 8 ? pad : 0) + 1);
    }

    int onSelStage(u8* seq)
    {
        if (s_state != ST_CSS_LEFT) return 0;
        fillPlayer();
        keepSlotFlags();
        *(u32*)(seq + 8) = 5;   // Brawl's own room setup
        PPOM::g_block.debug.scratch[5] = (PPOM::g_block.debug.scratch[5] & ~0xFu) | ST_CSS_LEFT;
        return 1;
    }

    void skipForMatch()
    {
        if (s_state != ST_CSS_LEFT) return;
        restoreSlotFlags();
        s_state = ST_NONE;
        s_end = END_NONE;
        s_bannerMsg = NULL;
        // tests: the match came first, no room (step 0: none)
        PPOM::g_block.debug.scratch[5] = (PPOM::g_block.debug.scratch[5] & ~0xFu) | 0x1000;
    }

    // ---- sora_scene hooks ----
    // At the end of state 5 (text+0x371C4 `li r0,8`, before it sets the load screen and state 6):
    // the room is set up.
    extern "C" void pptraining_afterSetup(u8* seq)
    {
        (void)seq;
        if (s_state != ST_CSS_LEFT) return;
        s_state = ST_SETUP;
        if (s_cpu) addCpu();
        PPOM::g_block.debug.scratch[5] = (PPOM::g_block.debug.scratch[5] & ~0xFu) | ST_SETUP;
    }

    __attribute__((naked)) void hookAfterSetup()
    {
        asm volatile(
            "mr 3, 15\n\t"
            "lis 12, pptraining_afterSetup@ha\n\t"
            "addi 12, 12, pptraining_afterSetup@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "li 0, 8\n\t"
            "lis 12, 0x806F\n\t"
            "ori 12, 12, 0x271C\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // The room's song ends with the room (bug report #147, 2026-10-25: "music from waiting room
    // sometimes carries over into the game"). sndSystem keeps the song that plays when it is asked
    // for the same id (playBGM 0x80073DB0 and its twin at 0x80074018 return at once when the id is
    // its +0x6E4), and the room goes straight into game 1, with no menu song between. P+ numbers
    // each tracklist's SD songs from F000, so the room's F002 (Lights, Camera, Action!) and
    // Battlefield's F002 are two songs with one id: game 1 then played on with the room's. Its
    // stopBGM (0x80073F84: the handle at +0x6E0 stopped over this many frames, +0x6E4 = -1) runs
    // before the next scene's pick, which then always starts its own song. (Offline P+ never goes
    // from one stage to another without a menu, whose songs are FC00..)
    static const int ROOM_SONG_FADE_FRAMES = 30;
    static void stopRoomSong() { MenuSong::stop(ROOM_SONG_FADE_FRAMES); }

    // State 6 (text+0x371E0) starts the room's scMelee: the room runs once it is the scene.
    // State 7 (text+0x371FC `lwz r0,0x284(r19)`): the room's scMelee has ended. Ours goes on by
    // how it was ended; 1 = state set (loop), 0 = Brawl's own.
    extern "C" int pptraining_afterRoom(u8* seq)
    {
        if (s_state == ST_NONE) return 0;
        u8* mgr = (u8*)*(u32*)0x805A0060;
        int code = isPtr((u32)mgr) ? *(int*)(mgr + 0x284) : -1;
        const u8 how = s_end;
        s_state = ST_NONE;
        s_end = END_NONE;
        s_bannerMsg = NULL;
        PPOM::g_block.debug.scratch[5] = (PPOM::g_block.debug.scratch[5] & 0xFFFF0F00u) | 7 | ((u32)(code & 0xF) << 4);
        restoreSlotFlags();
        stopRoomSong();
        OnlineMenu::waitingRoomEnded(how);
        if (how == END_MATCH && g_onlineMatchGame) {
            *(u32*)(seq + 8) = 3;   // OnlineMatch's setup (onSelStage), then the match
            return 1;
        }
        // Back to the CSS (load screen type 0xD, as from a match: OnlineMatch::backToCss), the
        // character still selected.
        OnlineMenu::restoreCss();
        *(u32*)(seq + 8) = 0xE;
        *(u32*)(seq + 0xC) = 1;
        seq[0x11] = 0xD;
        return 1;
    }

    // As OnlineMatch's PPON_STATE_HOOK: r15 = the sequence; 1 = loop again (r17 = 1, to the loop
    // test at text+0x37794 = 0x806F2CE8), 0 = the original instruction and on.
    __attribute__((naked)) void hookState7()
    {
        asm volatile(
            "mr 3, 15\n\t"
            "lis 12, pptraining_afterRoom@ha\n\t"
            "addi 12, 12, pptraining_afterRoom@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "cmpwi 3, 0\n\t"
            "beq 1f\n\t"
            "li 17, 1\n\t"
            "lis 12, 0x806F\n\t"
            "ori 12, 12, 0x2CE8\n\t"
            "mtctr 12\n\t"
            "bctr\n\t"
            "1:\n\t"
            "lwz 0, 0x284(19)\n\t"
            "lis 12, 0x806F\n\t"
            "ori 12, 12, 0x2754\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // ---- The stage module's name (bug reports #31, #32, #33, 2026-10-16) ----
    // sora_melee's stage loader (text+0x23F5C0) keeps the stage module's name at +0x88 from
    // moGetStageModuleName (text+0x23F734), loads that module, and when its stage is torn down
    // destroys the module by that name (text+0x23FA54, gfModuleManager::destroy). P+'s STEX hook
    // (Net-StageFiles.asm, 0x80043B28) returns a pointer into the stage's param file, which every
    // stage reads into the same buffer (0x8053F000). Unranked's room ends straight into game 1,
    // and game 1's setup reads its param before the room's scMelee is torn down: the room's loader
    // then destroyed game 1's module (not loaded) instead of its own, the room's st_mansion.rel
    // stayed loaded, and the next room did not load it again but had no stage class for it (the
    // stage factory, text+0x221A44, read through NULL: the game hung as the room loaded). The
    // loader gets its own copy of the name: it destroys the module it loaded.
    static char s_stageModuleNames[8][40];   // (P+'s names are at most 32 characters)
    static u8 s_stageModuleNext;

    extern "C" const char* pptraining_keepStageModuleName(const char* name)
    {
        if (!isPtr((u32)name)) return name;
        char* copy = s_stageModuleNames[s_stageModuleNext++ & 7];
        strncpy(copy, name, sizeof(s_stageModuleNames[0]) - 1);
        copy[sizeof(s_stageModuleNames[0]) - 1] = 0;
        return copy;
    }

    // text+0x23F73C (0x8094A150) `stw r3,0x88(r31)`, after `cmpwi r3,0`: the beq after it reads
    // cr0. r31 is the loader; nothing else volatile is live; the function saved LR.
    __attribute__((naked)) void hookStageModuleName()
    {
        asm volatile(
            "lis 12, pptraining_keepStageModuleName@ha\n\t"
            "addi 12, 12, pptraining_keepStageModuleName@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "stw 3, 0x88(31)\n\t"
            "cmpwi 3, 0\n\t"
            "lis 12, 0x8094\n\t"
            "ori 12, 12, 0xA154\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // ---- The room's song (2026-10-24: Brawl's own online waiting room music) ----
    // Brawl's own "With Anyone" room plays "Online Training Room" (X07, snd_bgm_X07_ONLINE). On P+
    // the stage's song comes from its tracklist (Training_Room.tlst: seven songs, X07 one of
    // them), read to 0x8053F200 with the stage's files: "TLST", +4 the count, entries from +0xC
    // of 16 bytes, +0 the song id, +7 its frequency. Brawl's song pick (0x8007923C, its "PlayID"
    // report) draws one by frequency in P+'s code (NETBOOST.GCT hooks 0x80079290-0x80079370),
    // which also sets that entry's stream file and title up. For the room (its pick runs in state
    // 5, before ST_SETUP; the scene asks again later with that id in r6) every entry but X07's
    // has frequency 0 during the pick, so P+ itself draws X07; as a vanilla song (no file name) it
    // streams from the disc, which every player has. The frequencies are put back after it. A
    // card whose tracklist has no X07 keeps its own pick, and songs the player chose for the room
    // are drawn by their own frequencies (roomOdds). Brawl's Music setting and ours (the
    // volume) still apply; the match after the room picks from its stage's list (s_state is none
    // by then). (The stage's song is started from the pick, not through sndSystem::playBGM.)
    static const u32 ROOM_BGM = 0x26FF;   // snd_bgm_X07_ONLINE
    static const u32 TLST = 0x8053F200, TLST_MAGIC = 0x544C5354, TLST_MAX = 128;
    typedef int (*PickBgmFn)(void* rate, int a, int b, int c);
    static PickBgmFn s_origPickBgm = NULL;
    static u8 s_tlstFrequency[TLST_MAX];

    // The player's own songs for the room (bug report #1021, 2026-12-24: "cant change music of
    // training room/online waiting room"). The launcher's Music tab has a list for the room beside
    // the stage Training Room's, and the game reads one file for both: after the names it has the
    // room's frequency of each song, one byte each, and "ROOM" as the last bytes of the file (+8:
    // its size, u16). Null: nothing was changed, and the room plays X07.
    static const u8* roomOdds(const u8* tl, u32 n)
    {
        const u32 size = *(const u16*)(tl + 8);
        if (n == 0 || size > 0x1000 || size < 0xC + 17 * n + 4) return NULL;
        const u8* end = tl + size - 4;
        if (end[0] != 'R' || end[1] != 'O' || end[2] != 'O' || end[3] != 'M') return NULL;
        const u8* odds = end - n;
        for (u32 i = 0; i < n; i++)
            if (odds[i] != 0) return odds;
        return NULL;
    }

    // A list's hidden songs (P+ hides ids of 0xFE00 and more; 2026-12-22). Brawl's pick skips the
    // songs its gmCheckBGMIDUseEnable refuses, both as it adds up the frequencies and as it walks
    // the list to the rolled one. P+'s MyMusic.asm takes the check out of the sum only (NOPs at
    // 0x8007929C and 0x800792A4), so a roll in a hidden song's share walked past the end of the list
    // to whatever was in memory: an invalid id, and a match without music (Smashville 6% of its
    // games, Fountain of Dreams, Mario Circuit, P+ Stadium, Skyworld 20%). So the songs the walk
    // skips have frequency 0 during the pick. The game's own check is asked, not the id: REX,
    // Raturdays and Combo Mode leave P+'s out, and their songs from 0xFE00 up do play.
    typedef int (*BgmEnabledFn)(u32 id);

    static int hkPickBgm(void* rate, int a, int b, int c)
    {
        u8* tl = (u8*)TLST;
        const u32 n = *(u32*)(tl + 4);
        if (*(u32*)tl != TLST_MAGIC || n > TLST_MAX) return s_origPickBgm(rate, a, b, c);
        bool forced = false;
        // (A 2v2 party's pair room is the room played together: its song too.)
        const bool room = (s_state != ST_NONE && s_end == END_NONE) || OnlineMatch::pairRoom();
        const u8* const odds = room ? roomOdds(tl, n) : NULL;
        for (u32 i = 0; room && !odds && i < n && !forced; i++) forced = *(u32*)(tl + 0xC + 16 * i) == ROOM_BGM && tl[0xC + 16 * i + 7] != 0;
        // A replay has the song its game had, when this machine's list has it (at any odds, 0 too).
#ifndef WII_PLAYER
        const u32 wanted = room ? 0 : PPOM::g_block.skins.songWanted;
#else
        const u32 wanted = 0;   // a console has no replays
#endif
        u32 replayed = n;
        for (u32 i = 0; wanted && i < n && replayed == n; i++) {
            const u8* e = tl + 0xC + 16 * i;
            if (MenuSong::keyOf(tl, e) == wanted && ((BgmEnabledFn)0x8004F978)(*(const u32*)e)) replayed = i;
        }
        // A menu keeps the song that plays, when its list has it (menu_song.cpp).
        const int kept = room || wanted ? -1 : MenuSong::kept(tl, n);
        if (kept >= 0 && ((BgmEnabledFn)0x8004F978)(*(const u32*)(tl + 0xC + 16 * kept))) replayed = (u32)kept;
        for (u32 i = 0; i < n; i++) {
            u8* e = tl + 0xC + 16 * i;
            const u32 song = *(u32*)e;
            s_tlstFrequency[i] = e[7];
            if (replayed < n) e[7] = i == replayed ? 1 : 0;
            if (odds) e[7] = odds[i];
            if ((forced && song != ROOM_BGM) || !((BgmEnabledFn)0x8004F978)(song)) e[7] = 0;
        }
        const int id = s_origPickBgm(rate, a, b, c);
        u32 picked = 0;
        for (u32 i = 0; i < n; i++) {
            u8* e = tl + 0xC + 16 * i;
            e[7] = s_tlstFrequency[i];
            if (!picked && *(u32*)e == (u32)id) picked = MenuSong::keyOf(tl, e);
        }
#ifndef WII_PLAYER
        PPOM::g_block.skins.songPicked = picked;
#endif
        if (forced && id == (int)ROOM_BGM) PPOM::g_block.debug.scratch[5] |= 0x80000;   // tests: the room's song
        return id;
    }

    // The room's scMelee is the scene: the room runs (state 6 set it as the next scene).
    static void noteScene()
    {
        if (s_state == ST_SETUP && Online::inScene("scMelee")) {
            s_state = ST_ROOM;
            s_roomFrames = 0;
        }
    }

    // The room's HUD (0x800FC43C) asks for its five files (info_wifi_practice.brres, ...) with its
    // "in the background" argument, 1, as the offset to read from (`mr r6,r30` before each request).
    // The disc ignores it; the File Patch Code reads a file of the card from its second byte, one byte
    // short: "Read Failed", then a crash on the HUD's missing models as the room opens. Brawl Minus's
    // card has the first of them. The offset is 0.
    static void readHudFilesWhole()
    {
        static const u32 AT[] = {0x800FC460, 0x800FC478, 0x800FC4AC, 0x800FC4B8, 0x800FC4CC};
        static const u32 FROM_ARG = 0x7FC6F378 /* mr r6,r30 */, FROM_START = 0x38C00000 /* li r6,0 */;
        for (int i = 0; i < 5; i++) {
            if (*(volatile u32*)AT[i] != FROM_ARG) continue;
            *(volatile u32*)AT[i] = FROM_START;
            DCFlushRange((void*)AT[i], 4);
            ICInvalidateRange((void*)AT[i], 4);
        }
    }

    void install(CoreApi* api)
    {
        readHudFilesWhole();
        api->sySimpleHookRel(0x000371C4, reinterpret_cast<void*>(hookAfterSetup), 1 /* SORA_SCENE */);
        api->sySimpleHookRel(0x000371FC, reinterpret_cast<void*>(hookState7), 1);
        api->sySimpleHookRel(0x0023F73C, reinterpret_cast<void*>(hookStageModuleName), 27 /* SORA_MELEE */);
        api->syReplaceFunc(0x8007923C, reinterpret_cast<void*>(hkPickBgm), (void**)&s_origPickBgm);
    }
}
