// Online matches started from the online character select (docs/backend-design.md 5.1 C, the
// gameplay-only session; docs/game-code.md "Online matches").
//
// Slippi's flow, in Brawl's Wi-Fi scene sequence (sqNetAnyOkiraku, sora_scene module 1). Its
// scene-decide function (text+0x36D74) is a state machine on seq+8 (jump table 0x80703B3C):
//    1/2   scSelctCharacter, then its exit code (gfSceneManager+0x284): 1 = go on (state 3)
//    3/4   scSelStage ("vote"), then its exit code
//    5     training room setup (Brawl's own "waiting for others" room) -> 6/7 scMelee
//    8     the real Wi-Fi match setup from the network -> 9/10 scMelee
//    11-13 scVsResult, then back to 1 (the CSS)
//    14/15 scMemoryChange (load screen) of type seq+0x11, then seq+0xC is the next state
//    16    back to the menus (sqMenuMain)
//
// What we change, only while our online flow owns the CSS (g_onlineCss):
//  - the CSS (online_menu.cpp) leaves with exit code 1 once SESSION has the setup of the game it
//    is locked in for (or to the stage select, for Direct's loser's pick);
//  - state 3: no stage select for a match: the match is set up at once (setupMatch);
//  - state 4: after the loser's stage select: back to the CSS, locked in with that stage
//    (Slippi's ExitSSSUponStageSelect);
//  - state 5 (never reached in our flow; kept as a fallback): set up the match;
//  - state 10: after the match: straight back to the CSS, no results screen (Slippi's
//    VSSceneDecide: "default to going back to CSS" for Unranked/Direct), or on to the results
//    screen with the player's own setting (showResults);
//  - state 13: after the results screen: back to the CSS, as state 10.
//
// The match itself is an ordinary Versus match built by the Versus sequence's own setup
// function (sqVsMelee, sora_scene text+0x218E40 = 0x806DCE94, which P+ also patches): from
// gmSelCharData (the players, which we fill from SESSION in in-game port order: the host is P1)
// and the rules (OnlineMenu::applyRules). Both machines build it from the same SESSION, so the
// setup the gameplay session compares at its barrier is the same.
#include "skins.h"
#include <memory.h>
#include <string.h>

#include "build.h"
#include "online.h"
#include "menu_song.h"
#include "attack_guard.h"
#include "meter_hud.h"
#include "online_menu.h"
#include "ppom.h"
#include "final_smash.h"
#include "red_flash.h"
#include "stage_legal.h"
#include "training_room.h"
#include "all_star.h"

extern "C" {
    extern u8 g_onlineCss;
    // The game number of the match the online CSS started (0 = none); set by the CSS when it
    // leaves for the match, read by the sequence hooks below.
    u8 g_onlineMatchGame = 0;
    // The CSS left for the stage select for Direct's loser's pick.
    u8 g_onlinePickStage = 0;
}

#if defined(WII_STAGING) || defined(WII_PLAYER)
#include <OS/OSError.h>
#ifdef WII_PLAYER
#include "wii/rooms_api.h"
#include "wii/offline_replay.h"
#define OSReport(...) ((void)0)
#endif
namespace wii { void observeStocks(unsigned,int); bool trialRunning(); bool traceDesktop(); void stagingStage(unsigned char*); void stagingInit(unsigned char*); void stagingMatch(unsigned,const unsigned char*,const unsigned char*); void stagingResult(unsigned,unsigned,int,int,unsigned,unsigned); }
#endif
namespace OnlineMatch {

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < MEM2_END); }

    static u8* gameGlobal()
    {
        u32 gg = *(u32*)0x805A00E0;
        return isPtr(gg) ? (u8*)gg : NULL;
    }
    static u8* gg(u32 off)
    {
        u8* g = gameGlobal();
        if (!g) return NULL;
        u32 p = *(u32*)(g + off);
        return isPtr(p) ? (u8*)p : NULL;
    }
    static u8* sceneManager()
    {
        u32 m = *(u32*)0x805A0060;
        return isPtr(m) ? (u8*)m : NULL;
    }

    static const u32 SEL_PLAYERS = 0xB8;       // gmSelCharData: gmPlayerInitData[7] at +0xB8
    static const u32 PLAYER_SIZE = 0x5C;
    static const u32 MM_PLAYERS = 0x98;        // gmGlobalModeMelee players
    static const u32 MM_TIME_LIMIT = 0x20;     // gmGlobalModeMelee: the time limit (s32 frames)
    static const u32 MM_HANDICAP = 0x26;       // gmPlayerInitData: the handicap (u16; P+: tenths of a stock)
    static const u32 MM_NAME = 0x0C;           // gmPlayerInitData: the name tag's name (wchar[5] + 0)
    // P+'s alt costume word per slot (LegacyTE/AltCostume.asm: gmSelCharData + 0x43AD8 + slot *
    // 0x5C, which its Gecko lines read as 0x90180F20 + 0x436F8): 1 AltZ, 2 AltR, else none. Every
    // frame, while it is 1 or 2, P+ sets the slot's costume in gmGlobalModeMelee to 62 (AltZ) or
    // 61 (AltR), and the loader then takes Fit<Char>AltZ/AltR.pac. P+ writes the words when its
    // CSS is left; the online CSS never is, so setupMatch writes all four from SESSION
    // (Build::setAltCostumes, which also knows P+Ex's own alt code).

    // gmSelCharData of the local CSS, saved before the match overwrites it and put back after,
    // so the CSS comes back with this player's own character and not the host's.
    static u8 s_savedSel[4 * PLAYER_SIZE];
    static u8 s_savedTeams = 0;
    static u8 s_savedCss[4];
    static bool s_haveSaved = false;
    // gmSelCharData+0x33: the CSS's team battle switch; sqVsMelee's setup copies it into the
    // match (gmMeleeInitData.m_isTeams, sora_scene text+0x219A4). Each player's team is its
    // record's +0x0B, which the setup copies too.
    static const u32 SEL_TEAMS = 0x33;
    // gmSelCharData+0x0A + slot * 4: the CSS id on each slot's coin (the stage select's strip
    // draws its icons from it; sssRecords).
    static const u32 SEL_CSS = 0x0A;
    static void saveSel(const u8* sel)
    {
        if (s_haveSaved) return;
        memcpy(s_savedSel, sel + SEL_PLAYERS, sizeof(s_savedSel));
        s_savedTeams = sel[SEL_TEAMS];
        for (int i = 0; i < 4; i++) s_savedCss[i] = sel[SEL_CSS + i * 4];
        s_haveSaved = true;
    }
    static u16 s_pickedStage = 0xFFFF;
    static u16 s_pickedAsl = 0;   // PPOM::aslWord's
    // The buttons held at the last A/START press on the online stage select (noteSssButtons). P+'s
    // ASL Helper (LegacyTE/ASLHelper.asm, a hook at 0x800B99FC) writes the held buttons to
    // its buttons word (Build::setStageAlternate) only in sqVsMelee, sqSpMelee, sqTraining and a few other sequences, not in
    // sqNetAnyOkiraku, so online the address kept 0 (the stage load clears it) and every pick
    // was the base stage. Its low byte is what P+ v3.2's stage files select by: L 0x40,
    // R 0x20, Z 0x10 (the D-pad below them); the mods' also X 0x400, Y 0x800 and START 0x1000
    // (PPOM::aslWord: the byte, and those above it).
    static u16 s_sssAsl = 0;
    static int s_discFrames = -1;   // frames since the opponent was lost in a match
    // A pause-screen quit waiting for the rollback session to end (pponline_pauseResult).
    static u8* s_quitOp = NULL;   // the operator a quit is pending on
    static u8 s_quitKind = 0;     // the pause screen's result: 3 or 4
    static u16 s_quitFrames = 0;
    // This match's quits, for the game's own end (afterMatch): SESSION's quitBy, quitRunback and
    // quitPorts are rewritten by Dolphin as soon as the session ends, before the scene leaves the
    // match. Like the pending quit, these are in the rolled-back .bss.
    static u8 s_matchQuitBy = 0;      // SESSION quitBy of the quit that ended the match
    static u8 s_matchQuitRunback = 0;
    static u8 s_matchQuitPorts = 0;   // 3-4 players: the ports that quit
    // Unranked's quit without a pause (clientPause): marked on the operator, the match ended
    // once the session is over (tickMatch); frames since, for an end without one.
    static const u16 QUIT_MAX_FRAMES = 600;   // a quit's end without the session's (an older Dolphin)
    // Whether the match's session still runs. On the PC, LOCAL says so. A Wii's LOCAL stays "in the match" as long as the
    // match is on the screen, which a quit waits to leave: both waited until QUIT_MAX_FRAMES.
#ifdef WII_PLAYER
    } namespace wii { bool matchOver(); } namespace OnlineMatch {
    static bool sessionRuns() { return PPOM::g_block.local.state == PPOM::LS_IN_MATCH && !wii::matchOver(); }
#else
    static bool sessionRuns() { return PPOM::g_block.local.state == PPOM::LS_IN_MATCH; }
#endif
    static u8 s_clientQuit = 0;
    static u16 s_clientQuitFrames = 0;
    static u8 s_hintPorts = 0;        // Unranked: the ports whose START shows the quit hint
    static u8 s_startPorts = 0;       // Unranked: the ports holding START last frame
    // Unranked's hint as Settings > Game > Pause Behavior: Hold has it (clientPause): the ports whose
    // held START shows it, the ports whose START went down with it hidden (the press that may become
    // the hold), and the frames each port has held START. Every machine keeps both this and
    // s_hintPorts from the session's inputs (rolled back with the plugin's .bss); only which one the
    // local player sees is this machine's setting (LOCAL.codes CODE_HOLD_TO_PAUSE).
    static u8 s_holdHintPorts = 0;
    static u8 s_holdArmed = 0;
    static u8 s_startFrames[4] = {0, 0, 0, 0};
    // A 2v2 party's pair room (pairHoldStart): the frames each port has held START (rolled back).
    static u8 s_pairStartFrames[4] = {0, 0, 0, 0};
    // The match was set up as a pair room, to its end (SESSION's mode is the party's again as soon
    // as the session is gone: hkReadyGoProcess, afterMatch).
    static bool s_pairMatch = false;
    static u32 s_seen = 0;          // ports seen with stocks in this match (tickPlayers)
    static bool s_inMatch = false;  // a match ran since the last frame outside scMelee (offMatch)
#ifdef WII_NATIVE
    // What the PC's session rolls back of this file, with the rest of the plugin's .bss: the quits,
    // the held STARTs and SESSION's record of them. On a Wii the same module holds the live
    // connection, so these are kept by name (wii/rb_match.inc). Returns the bytes used.
    static bool s_resultReported;   // this match's end was handed on (rolled back too: a corrected frame may undo it)
    unsigned rolledBack(unsigned char* at, bool restore)
    {
        struct { void* data; unsigned bytes; } const all[] = {
            {&s_quitOp, sizeof s_quitOp}, {&s_quitKind, sizeof s_quitKind}, {&s_quitFrames, sizeof s_quitFrames},
            {&s_resultReported, sizeof s_resultReported}, {&s_matchQuitBy, sizeof s_matchQuitBy}, {&s_matchQuitRunback, sizeof s_matchQuitRunback},
            {&s_matchQuitPorts, sizeof s_matchQuitPorts}, {&s_clientQuit, sizeof s_clientQuit},
            {&s_clientQuitFrames, sizeof s_clientQuitFrames}, {&s_hintPorts, sizeof s_hintPorts},
            {&s_startPorts, sizeof s_startPorts}, {&s_holdHintPorts, sizeof s_holdHintPorts},
            {&s_holdArmed, sizeof s_holdArmed}, {s_startFrames, sizeof s_startFrames},
            {s_pairStartFrames, sizeof s_pairStartFrames}, {&s_seen, sizeof s_seen},
            {&PPOM::g_block.session.quitPorts, 1}, {&PPOM::g_block.session.quitStays, 1},
            {&PPOM::g_block.session.quitBy, 1}, {&PPOM::g_block.session.quitRunback, 1},
        };
        unsigned used = 0;
        for (const auto& v : all) {
            unsigned char* p = (unsigned char*)v.data;
            for (unsigned i = 0; i < v.bytes; i++, used++) {
                if (restore) p[i] = at[used];
                else at[used] = p[i];
            }
        }
        return used;
    }
#endif
    static bool s_restore = false;  // this match plays a desynced game again (SESSION restore)

    // Each port's controls for this match (SESSION's port values, kept at the setup: SESSION is
    // the same on both machines, so are these). Applied by the ipPadConfig hook below.
    static u8 s_portLayout[4][PPOM::LAYOUT_SIZE];
    static u8 s_portHasLayout[4];
    // Each port's controller in this match (SESSION's port values, the same on every machine):
    // its pad, the port's GameCube pad (0-3) or, for a player who locked in with a Wii Remote
    // (PV_WII), the port's Wii Remote pad (4-7). The match's controller number is the pad + 1.
    static u8 s_portPad[4] = {0, 1, 2, 3};

    // A layout from another machine reaches the game only as its own menus could have set it
    // (Orca's NameTags.cpp LayoutByte): actions up to 0xE ("none"), the flag bytes only their
    // flags (GameCube and Classic tap jump 0x80 plus P+'s "controls set" 0x70; Nunchuk 0xC3),
    // else the game's default byte. Every machine sanitises the same bytes the same way.
    static u8 layoutByte(int i, u8 v, u8 def)
    {
        if (i == 0x0B || i == 0x2C) return v & 0xF0;   // GameCube / Classic flags
        if (i == 0x1F) return v & 0xC3;                // Nunchuk flags
        return v <= 0x0E ? v : def;
    }

    static void keepPortValues(const PPOM::Session& se)
    {
        const u8* def = (const u8*)0x80406938;   // the game's default layout (new tags copy it)
        PPOM::g_block.debug.scratch[13] = 0;
        for (int i = 0; i < 4; i++) {
            const PPOM::PortValues& pv = se.players[i].pv;
            s_portHasLayout[i] = (i < se.numPlayers && se.players[i].present && (pv.flags & PPOM::PV_TAG)) ? 1 : 0;
            for (int k = 0; k < PPOM::LAYOUT_SIZE; k++) {
                s_portLayout[i][k] = s_portHasLayout[i] ? layoutByte(k, pv.layout[k], def[k]) : def[k];
            }
        }
    }

    typedef void (*VsSetupFn)(void* seq, int stageKind);
    static const u32 VS_SETUP = 0x806DCE94;    // sqVsMelee's match setup (sora_scene)
    // sqSpMelee's (Special Versus): the Versus setup plus the special rows (the set rule's
    // +0x18..+0x1F) made into the match, with P+'s hooks for its special modes inside it (stamina,
    // regen, random element, All-Star). Its first argument is not read either.
    static const u32 SP_SETUP = 0x806DEE98;
    // The match's Pokemon and Assist Trophy lists (gmGlobalModeMelee +0x38 / +0x3C) are the
    // stage's row of Brawl's item table (fn_80055998, which both setups call), with each of the
    // six unlockable Assist Trophies taken out while this machine's save has not unlocked it:
    // unlock ids 0-5 (fn_8004F3BC: bit id of the global record's +0x26C words), Assist Trophy
    // bits 0x8, 0x80000, 0x800000, 0x2, 0x4, 0x200000. P+ makes that check always true, so its
    // lists never depend on the save; vBrawl keeps Brawl's, so a player who had not unlocked them
    // got other lists than the other player and every match was refused at the barrier (bug
    // report #539: Assist Trophies 07ffffff against 0777fff5). The setup runs with the six ids
    // unlocked and the save's word put back after it: every machine has the stage's whole row,
    // as a save with everything unlocked has.
    static const u32 RECORD_UNLOCKS = 0x26C;    // gmGlobalRecord (GameGlobal+0x24): unlock bits
    static const u32 ASSIST_UNLOCKS = 0x3F;     // unlock ids 0-5: the unlockable Assist Trophies
    static const u32 PLAYER_HP = 0x24;         // gmPlayerInitData: hitPointMax (stamina), u16; the CSS's default 150

    // gfCameraManager (made once at boot, *0x8059FFC0) and its aspect setter (fn_8001A108: 0
    // 16:9, else 4:3): the six cameras' aspect (+0xE4), the manager's +0x738 / +0x73C, and the
    // video mode's width (the application's render mode, *0x805A0098, then VIConfigure).
    typedef void* (*GetCameraManagerFn)();
    typedef void (*SetCameraAspectFn)(void* mgr, int standard);
    static const u32 CAMERA_MANAGER = 0x80019FA4;   // gfCameraManager::getManager
    static const u32 CAMERA_ASPECT = 0x8001A108;
    static const u32 MANAGER_ASPECT = 0x738;        // 16/9 or 4/3
    // Options > Screen's setting (gmGlobalRecord, GameGlobal+0x24): bit 0x80 is Wide, all the game reads.
    static const u32 RECORD_SCREEN = 0x838;
    static const u8 SCREEN_WIDE = 0x80;
    static bool s_standardCamera;   // setupMatch took this machine's camera from 4:3 (afterMatch)

    // Options > Screen > Standard's camera and setting back after an online match, as the menu left
    // them (board card 2484: the menus and the character select were the 16:9 ones pressed into a
    // 4:3 picture from the first match to the game's end). The next match's setup makes the camera
    // 16:9 again before anything of the match is made, as it does for a set's first game.
    // The replay of an offline match (PPOM MODE_OFFLINE). Its match is set up as any replay's, and then
    // nothing of an online match is in it: g_onlineCss is off while it runs, so the pause, the HUD, the
    // stage's clock, the skins' files and the rest are as in the match that was recorded.
#ifdef WII_PLAYER
    enum { s_offlineReplay = 0 };            // (a console plays no replays)
    static void offlineReplayOver() {}
#else
    static bool s_offlineReplay = false;
    static bool s_offlineStandard = false;   // ... and this machine's camera is 4:3 for it

    // (before anything the sequence does next)
    static void offlineReplayOver()
    {
        if (!s_offlineReplay) return;
        s_offlineReplay = false;
        g_onlineCss = 1;
        if (!s_offlineStandard) return;
        s_offlineStandard = false;
        ((SetCameraAspectFn)CAMERA_ASPECT)(((GetCameraManagerFn)CAMERA_MANAGER)(), 0);
        u8* record = gg(0x24);
        if (record) record[RECORD_SCREEN] |= SCREEN_WIDE;
    }
#endif

    static void restoreStandardCamera()
    {
        if (!s_standardCamera) return;
        s_standardCamera = false;
        ((SetCameraAspectFn)CAMERA_ASPECT)(((GetCameraManagerFn)CAMERA_MANAGER)(), 1);
        // Dolphin pinned the setting to Wide for the match (PinScreenSetting); it goes with the
        // camera (match_hud's text is squeezed by it).
        u8* record = gg(0x24);
        if (record) record[RECORD_SCREEN] &= (u8)~SCREEN_WIDE;
#ifdef WII_NATIVE
        PPOM::g_block.local.aspect = 0.0f;
        PPOM::g_block.local.standard = 0;
#endif
    }

#ifdef WII_NATIVE
    // What Dolphin does for a PC's match, on a console. The setting is pinned to Wide with the camera
    // (PinScreenSetting), and a player on Standard, a 4:3 TV, gets the match drawn for it
    // (local_aspect.cpp; GameBridge's PutAspect): nobody said so here, and the 16:9 picture was
    // squeezed into the 4:3 one. The TV shows as much of the picture's width in both shapes as the video
    // mode's scale says (render mode +0x44), so the picture's own shape is 4/3 of that.
    // That scale is in the cameras' aspect too, and not the same everywhere: 0.974 on a PC and at 60 Hz, 0.969
    // on a console at PAL's 50 Hz. A screen KO is placed by it, so the match has the PC's.
    static const u32 RENDER_MODE = 0x805A0098;
    static const u32 MANAGER_SCALE = 0x73C, CAMERA_SIZE = 0x134, CAMERA_OWN_ASPECT = 0xE4;
    static void drawForTv(u8* camera)
    {
        static const float SCALE = 0.97443181f;      // what the game has for 16:9 at 60 Hz, to the bit
        *(float*)(camera + MANAGER_SCALE) = SCALE;
        for (int i = 0; i < 6; i++) *(float*)(camera + i * CAMERA_SIZE + CAMERA_OWN_ASPECT) = 16.0f / 9.0f * SCALE;
        u8* record = gg(0x24);
        if (record) record[RECORD_SCREEN] |= 0xC0;   // as the boot writes 16:9
        if (!s_standardCamera) return;
        PPOM::g_block.local.aspect = 4.0f / 3.0f * *(const float*)(*(const u32*)RENDER_MODE + 0x44);
        PPOM::g_block.local.standard = 1;
    }
#endif

    typedef void (*PlaySEFn)(void*, int, int, int, int, int);
    static void playSE(int id)
    {
        void* snd = *(void**)0x805A01D0;   // g_sndSystem
        if (snd) ((PlaySEFn)0x800742b0)(snd, id, -1, 0, 0, -1);
    }

    // The menu's song ends as the match is set up (bug report #620, 2026-12-11: on Cobalt a Castle
    // Siege match played the CSS's song). sndSystem keeps the song that plays when it is asked for
    // the same id (playBGM 0x80073DB0 returns at once when the id is its +0x6E4), and P+ numbers
    // each tracklist's SD songs from F000. Cobalt's Menu.tlst is one of those lists (F000..F06x;
    // P+'s menu songs are FC00..), so the CSS's F001 (Kirby Air Riders - Menu) and Castle_Siege.tlst's
    // F001 are two songs with one id: the match opened no stream and the CSS's song went on. Offline
    // the stage select fades the menu's song out on its pick; online every player goes from the CSS
    // straight into the match (the stage's picker from the stage select, which leaves the song alone
    // online: menu_song.cpp). stopBGM (0x80073F84: the handle at +0x6E0 stopped over 30 frames, +0x6E4
    // = -1) runs before the match's pick, which then always starts its own song, as after the
    // waiting room (training_room.cpp, bug report #147).
    static void stopMenuSong() { MenuSong::stop(30); }

    static void memoryChangeTo(u8* seq, u32 next, u8 type)
    {
        *(u32*)(seq + 8) = 0xE;      // scMemoryChange ...
        *(u32*)(seq + 0xC) = next;   // ... then this state
        seq[0x11] = type;
    }

    // The character's costume list in the build's CSS slot table (Build::slotTable; P+ v3.2's is
    // at 0x80585B00, a P+Ex build's elsewhere, the same entries): slot * 0x10, +8: 2-byte entries
    // whose first byte is the costume's colour, ending with colour 0x0C (Legacy TE
    // UnboundedTeamEngine.asm). 0 without one.
    static u32 costumeListOf(u8 charKind)
    {
        u32 table = Build::slotTable();
        int slot = Build::cssOfKind(charKind);
        if (!table || slot < 0) return 0;
        u32 list = *(u32*)(table + 8 + (u32)slot * 0x10);
        return isPtr(list) ? list : 0;
    }

    // Its length and each costume's colour.
    static int costumeList(u8 charKind, u8* colours)
    {
        u32 list = costumeListOf(charKind);
        if (!list) return 0;
        int n = 0;
        for (; n < 0x20; n++) {
            u8 c = *(u8*)(list + 2 * n);
            if (c == 0x0C) break;
            colours[n] = c;
        }
        return n;
    }

    // The costume file a costume number loads: the second byte of its entry in the same list (the
    // Versus setup turns the record's costume number into it; Falcon's 17 is FitCaptain44.pac).
    // `costume` itself if the list has no such entry.
    u8 costumeFile(u8 charKind, u8 costume)
    {
        u32 list = costumeListOf(charKind);
        if (!list || costume >= 0x20) return costume;
        for (int n = 0; n <= costume; n++) {
            if (*(u8*)(list + 2 * n) == 0x0C) return costume;
        }
        return *(u8*)(list + 2 * costume + 1);
    }

    u8 listedCostume(u8 charKind, u8 costume)
    {
        u8 colours[0x20];
        int n = costumeList(charKind, colours);
        return n > 0 && costume >= n ? 0 : costume;
    }

    // A player's costume in a team battle in the teams' costumes (the room's TEAMS, 2026-10-21; until
    // 2026-10-12 every room team battle): the one the CSS would give them for their team. The CSS
    // calls muMenu::findCharTeamColorNo (0x800AF520) with the CSS character, the team and P+'s "team
    // set" (which of the team's costumes), and P+ v3.2 replaces that function (Legacy TE
    // UnboundedTeamEngine.asm) with a walk over the character's costume list (costumeList); a
    // team's colour is the byte at r2 - 0x7130 + team (0x805A21F0: 0 red, 1 blue, 3 green). The
    // same walk here: the player's own costume if it already has the team's colour (they picked
    // that shade, e.g. P+'s second green), else the character's first costume of it.
    int teamShadeOf(u8 charKind, u8 team, u8 costume)
    {
        if (team >= PPOM::TEAM_COUNT) return -1;
        u8 colours[0x20];
        int n = costumeList(charKind, colours);
        u8 colour = *(u8*)(0x805A21F0 + team);
        if (costume >= n || colours[costume] != colour) return -1;
        int shade = 0;
        for (int i = 0; i < costume; i++) {
            if (colours[i] == colour) shade++;
        }
        return shade;
    }

    u8 teamShadeCostume(u8 charKind, u8 team, int shade, u8 costume)
    {
        if (team >= PPOM::TEAM_COUNT) return costume;
        u8 colours[0x20];
        int n = costumeList(charKind, colours);
        u8 colour = *(u8*)(0x805A21F0 + team);
        int count = 0;
        for (int i = 0; i < n; i++) {
            if (colours[i] == colour) count++;
        }
        if (!count) return costume;
        shade %= count;
        if (shade < 0) shade += count;
        for (int i = 0; i < n; i++) {
            if (colours[i] == colour && shade-- == 0) return (u8)i;
        }
        return costume;
    }

    u8 teamCostume(u8 charKind, u8 team, u8 costume)
    {
        if (team >= PPOM::TEAM_COUNT) return costume;
        u8 colours[0x20];
        int n = costumeList(charKind, colours);
        u8 colour = *(u8*)(0x805A21F0 + team);
        if (costume < n && colours[costume] == colour) return costume;
        for (int i = 0; i < n; i++) {
            if (colours[i] == colour) return (u8)i;
        }
        return costume;
    }

    // Two players with the same character and costume keep it, and the later ones are shaded
    // (setupMatch, the colour clash below; the user's, 2026-12-11). From 2026-10-10 to 2026-12-11 the
    // later player was given the next free costume instead, as P+'s Versus CSS does, but online the
    // pick is blind (Ranked's game 1, rooms), so a player could end up in another colour without
    // seeing it (board card: a Marth mirror, both brown, one played blue).
    // P+'s alts (PPOM::COSTUME_ALT_Z / _R in `alt`): an alt is one look whatever the colour number
    // (P+ sets the costume to 62 / 61), so it clashes only with the same alt of the same character
    // (offline P+ lets two players hold Z on one character too).
    static bool sameLook(const u8* costume, const u8* alt, int i, int j)
    {
        return alt[i] == alt[j] && (alt[i] != 0 || costume[i] == costume[j]);
    }

    // P+'s Tag Based Costumes (CodeMenu.asm "[CM: Tag Based Costumes]"): the fighter loader
    // (setTagCostume, a hook at 0x8084D0D4) takes Fit<Char><NN>$<the tag's name in hex>.pac from
    // the SD card when the slot's byte here (ftSlot::m_slotNo +0x174, the match's player slot)
    // holds a save tag index below 0x78. P+ writes it only when a tag is picked on a CSS panel
    // (recordActiveTags, sel_char text+0x1DE54), at the panel's number, and sets the slot's byte
    // in TAG_COSTUME_RELOAD so the next match loads the slot's fighter files again
    // (reloadCostumeAfterTagSelect, 0x8094641C). The online CSS gives its panel the tag from
    // gmSelCharData (OnlineMenu::restoreTag) without that, and it is always panel 1: a tag picked
    // there by hand was slot 0's costume in the match, the opponent's for a joiner (bug report
    // #397). So every fighter load from the online CSS writes all four: this player's slot gets
    // the tag they locked in with (this machine's save, as P+'s netplay does), every other player's
    // slot the tag of their name (OnlineMenu::tagRecords), so a costume the card has for that name
    // (Cobalt's card ships some) shows on every machine that has the file. Without the file P+'s
    // loader keeps the plain costume. The file name is the name's UTF-16 units in hex, so another
    // machine's name can only pick a file of that form under pf/fighter.
    // The reload byte goes only to a `kept` slot, one whose fighter is already loaded and stays
    // that fighter (bug report #590): P+ checks it once the slot has its fighter, and a set byte
    // makes it take the fighter out and load it again. A slot that loads its fighter from scratch
    // reads the tag byte as it loads, so for it the byte was a second load in the middle of the
    // first. The room's fighter is slot 0 and a joiner is slot 1 in the match, so every room
    // into a joiner's game 1 with a tag loaded both fighters twice, and on REX two sound banks
    // from the card overlapped: its soundbank loader (ReplacementSoundbankEngine.asm, one status
    // buffer and one card stream for every bank) then wrote two lengths over the start of the
    // sound archive's INFO section (0x90243748), and from then on no song could start (nw4r
    // start result 3, no such sound) until the game closed.
    static const u32 TAG_COSTUME_TAG = 0x804E0774;
    static const u32 TAG_COSTUME_RELOAD = 0x804E025C;
    static const u8 TAG_NONE = 0x78;
    // R+ changed that loader (its apply_tag_costume_fix.ps1): it takes the name from the slot's record
    // in gmSelCharData (+0x0C, as a match player's MM_NAME) and never looks at the tag byte. Online
    // those records have no name, so no tag costume loaded there in any online match (board card,
    // 2027-01-01). So each record gets its slot's name too. No other build reads it: the match
    // setup takes a name only from the save, through the record's tag index (hkMatchPlayers).
    //
    // But for the tag CAPS (also CAPs): R+'s card has an invisible Jigglypuff for it (the plain one with
    // every material's faces culled). That is no costume but an advantage, so online its player has the plain one.
    static bool invisibleCostume(const u16* t)
    {
        return t[0] == 0xFF23 && t[1] == 0xFF21 && t[2] == 0xFF30 && (t[3] == 0xFF33 || t[3] == 0xFF53) && t[4] == 0;
    }

    static void setRecordNames(const u8* tags)
    {
        u8* sel = gg(0x10);
        if (!sel) return;
        for (int i = 0; i < 4; i++) {
            u16* name = (u16*)(sel + SEL_PLAYERS + i * PLAYER_SIZE + MM_NAME);
            const u16* t = OnlineMenu::tagName(tags[i]);
            if (t && invisibleCostume(t)) t = NULL;
            for (int k = 0; k <= PPOM::TAG_CHARS; k++) name[k] = t && k < PPOM::TAG_CHARS ? t[k] : 0;
        }
    }

    void setTagCostumes(const u8* tags, u8 renamed, u8 kept)
    {
        setRecordNames(tags);
        for (int i = 0; i < 4; i++) {
            const u8 want = tags[i] < TAG_NONE ? tags[i] : TAG_NONE;
            volatile u8* cur = (volatile u8*)(TAG_COSTUME_TAG + i);
            volatile u8* reloadByte = (volatile u8*)(TAG_COSTUME_RELOAD + i);
            if (!(kept & (1u << i))) {
                *cur = want;
                *reloadByte = 0;
                continue;
            }
            const bool reload = ((renamed >> i) & 1) && want < TAG_NONE;   // the record was given a new name
            if (!reload && (*cur == want || (*cur >= TAG_NONE && want >= TAG_NONE))) continue;
            *cur = want;
            *reloadByte = 1;
        }
    }

    // Skins in the teams' costumes (bug report #1081: "it'll show the ui for it [...] But it was just
    // a default skin"). P+'s tag loader (above) does nothing in its plain team battle, SEL_TEAMS 1,
    // while its Code Menu line is at its default, as it is online, and our skins load through it: the
    // match had their pictures and the stock costume. That line can't be set for such a match: Dolphin
    // compares the lines between the machines, and only the ones with the skin would have it. So
    // SEL_TEAMS is 0 while the game asks for a fighter's files (sora_melee text+0x1444C4: the path is
    // made in that call) and what it was right after. Only in a match with a skin in it, where
    // setupMatch gives the plain team battle no tags but the skins' own.
    typedef int (*FighterFilesFn)(void* mgr, int kind, int slot, int a3, u32 files, int costume, int a6, int a7, u32 a8);
    static FighterFilesFn s_origFighterFiles = NULL;
    static bool s_plainTeamSkins = false;
    static int hkFighterFiles(void* mgr, int kind, int slot, int a3, u32 files, int costume, int a6, int a7, u32 a8)
    {
        u8* sel = s_plainTeamSkins ? gg(0x10) : NULL;
        if (!sel || sel[SEL_TEAMS] != 1) return s_origFighterFiles(mgr, kind, slot, a3, files, costume, a6, a7, a8);
        sel[SEL_TEAMS] = 0;
        const int r = s_origFighterFiles(mgr, kind, slot, a3, files, costume, a6, a7, a8);
        sel[SEL_TEAMS] = 1;
        return r;
    }

    u16 pickedStage() { return s_pickedStage; }
    u16 pickedAsl() { return s_pickedAsl; }

    // The match setup and waiting room write all four, since P+ applies them every frame.
    void setAltCostumes(const u8* alt)
    {
        u8 a[4];
        for (int i = 0; i < 4; i++) a[i] = alt[i] == PPOM::COSTUME_ALT_Z ? 1 : alt[i] == PPOM::COSTUME_ALT_R ? 2 : 0;
        Build::setAltCostumes(a);
    }
    void clearPickedStage() { s_pickedStage = 0xFFFF; s_pickedAsl = 0; }
    void noteSssButtons(u16 held, u32 pressed)
    {
        if (g_onlineCss && g_onlinePickStage && (pressed & (0x100u | 0x1000u))) s_sssAsl = held;
    }
    u16 sssAsl() { return s_sssAsl; }
    // An entry of P+'s secret stage list taken on the stage select (stage_legal.cpp): the pick's
    // asl (PPOM::ASL_SECRET), noted after this frame's buttons.
    void setSssAsl(u8 asl) { s_sssAsl = asl; }

    // P+'s slot colours for the match (online_menu.cpp, PortValues.slotColour), the same on every
    // machine: each player's pick on their port, a player without one their port's own colour,
    // or, when a pick has it (P1 picked blue, P2 did not), the first of red, blue, yellow, green
    // nobody has. Outside rooms the CSS shows everyone without a pick in red, whatever port they
    // get, so there (PV_SHOWN_RED from every player) such a player always gets the first free of
    // the four: red, or blue when the other is red too. (Bug report #1200: a player who never
    // changed their colour was red, but blue as P2 against anyone who had picked cyan.) A player
    // on an older build sends no PV_SHOWN_RED, and every machine then keeps to the ports' colours:
    // the lines are in the setup the machines compare.
    // Two who picked the same colour keep it, as offline. A team battle is drawn in
    // the team colours whatever the lines say (P+'s code reads their defaults then).
    static void slotColours(const PPOM::Session& se)
    {
        s8 colour[4] = {-1, -1, -1, -1};
        bool used[PPOM::SLOT_COLOURS] = {};
        bool shownRed = true;
        for (int i = 0; i < se.numPlayers && i < 4; i++) {
            if (!se.players[i].present) continue;
            if (!(se.players[i].pv.flags & PPOM::PV_SHOWN_RED)) shownRed = false;
            u8 c = se.players[i].pv.slotColour;
            if (c == 0 || c > PPOM::SLOT_COLOURS) continue;
            colour[i] = (s8)(c - 1);
            used[c - 1] = true;
        }
        for (int i = 0; i < se.numPlayers && i < 4; i++) {
            if (!se.players[i].present || colour[i] >= 0) continue;
            int c = shownRed ? 0 : i;
            for (int d = 0; d < 4 && used[c]; d++) c = d;
            colour[i] = (s8)c;
            used[c] = true;
        }
        OnlineMenu::setSlotColours(colour);
    }

    // Each present player's name tag from their lock-in's port values into the player records at
    // `players` (gmPlayerInitData +0x0C, 5 UTF-16 characters and a 0; zeros without a tag). The name
    // is another machine's bytes and the HUD prints it as a format string, so '%' and control
    // characters become spaces.
    static void putNames(const PPOM::Session& se, u8* players)
    {
        for (int i = 0; i < se.numPlayers && i < 4; i++) {
            if (!se.players[i].present) continue;
            u16* name = (u16*)(players + i * PLAYER_SIZE + MM_NAME);
            const PPOM::PortValues& pv = se.players[i].pv;
            int n = 0;
            for (; (pv.flags & PPOM::PV_TAG) && n < PPOM::TAG_CHARS && pv.tag[n]; n++) {
                u16 c = pv.tag[n];
                name[n] = (c < 0x20 || c == '%') ? (u16)' ' : c;
            }
            for (; n <= PPOM::TAG_CHARS; n++) name[n] = 0;
        }
    }

    // The names are in the match players while the setup runs, too (bug report #699). P+'s "BOSS
    // Characters in Special Modes" (Project+/Boss.asm, a hook at 0x806DF2D4 at the end of the Special
    // setup's per-player loop) reads every match player's name: when one is ＢＯＳＳ, ｂｏｓｓ, Ｂｏｓｓ
    // or ボス, only that player keeps the special rows (size, gravity, stamina, ...) and the others
    // are set back to plain. Written only after the setup, every name was empty there: nobody was the
    // boss and every player got the special rows. Both setups (Versus 0x806DCE94, Special 0x806DEE98)
    // first make the match players from the CSS's records with fn_8005033C, which starts each one
    // empty and takes its name only from this machine's save, through the record's tag index (0x78,
    // none, online); a name in the CSS's record is not read. So the names go in right after it,
    // while setupMatch runs a setup (s_namesFor), the same on every machine.
    typedef void (*MatchPlayersFn)(u8* mm);
    static MatchPlayersFn s_origMatchPlayers = NULL;
    static const PPOM::Session* s_namesFor = NULL;
    static void hkMatchPlayers(u8* mm)
    {
        s_origMatchPlayers(mm);
        if (s_namesFor && mm && mm == gg(0x08)) putNames(*s_namesFor, mm + MM_PLAYERS);
    }

    // Fill gmSelCharData from SESSION and run the Versus setup.
    static bool setupMatch(u8* seq)
    {
        PPOM::Session& se = PPOM::g_block.session;
        u8* sel = gg(0x10);
        u8* mm = gg(0x08);
        if (!sel || !mm || se.state != PPOM::SS_MATCH_READY || se.game != g_onlineMatchGame) {
            PPOM::g_block.debug.lastError = 0x5E70;   // "setup": no ready session
            return false;
        }
        // SESSION's setup is the host's decision and its characters, costumes and stage are the
        // players' lock-ins: another machine's bytes. The game indexes its tables with them, so
        // only what this game's own menus could produce is used (Dolphin checks the same ranges
        // when it receives them, Gprb::PeerData). Anything else: no match, back to the CSS (the
        // other machine then fails the barrier's setup check and the session ends).
        if (!StageLegal::selectableKind(se.stageKind) || se.numPlayers < 1 || se.numPlayers > 4) {
            PPOM::g_block.debug.lastError = 0x5E71;   // "setup": a stage this SSS cannot pick
            return false;
        }
        // 2 to 4 players on their own ports (gaps allowed: P1, P3, P4), a free-for-all or a team
        // battle, where every player has one of Brawl's three team colours (Dolphin refuses a
        // team battle with everyone on one colour, "Pick different teams", before it gets here).
        const bool teams = se.teams != 0;
        // The room's TEAMS in the teams' costumes: every player in their team's (no alts, P+'s
        // AltZ / AltR having no team colours), and two of a character on one team the game's
        // shading tells apart, as P+'s plain team battle.
        const bool teamColours = se.teams == PPOM::TEAMS_COLORS;
        const u8 teamKind = se.teams == PPOM::TEAMS_RAINBOW && Build::teamKinds() ? 2 : teams ? 1 : 0;   // (SEL_TEAMS, below)
        for (int i = 0; i < se.numPlayers; i++) {
            const PPOM::SessionPlayer& pl = se.players[i];
            if (!pl.present) continue;
            if (!OnlineMenu::selectableCharKind(pl.charKind) || (pl.costume & ~PPOM::COSTUME_ALTS) > PPOM::COSTUME_COLOUR ||
                (pl.costume & PPOM::COSTUME_ALTS) == PPOM::COSTUME_ALTS ||
                (teams && pl.team >= PPOM::TEAM_COUNT)) {
                PPOM::g_block.debug.lastError = 0x5E72;   // "setup": a character or team this CSS cannot pick
                return false;
            }
        }
        saveSel(sel);
        // Every player record starts from the same fixed template on every machine: the empty
        // record the online CSS starts with (no character, no name tag: m_nameIndex 0x78), so
        // that nothing of this machine's own CSS (a name tag and its controls, rumble) gets into
        // the match. Per-player name tags and controls would be the design's port values (5.1),
        // not done yet: every player has the default controls.
        static const u8 TEMPLATE[PLAYER_SIZE] = {
            0x3E, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0x78, 0, 0, 0, 0, 0, 0, 0x08, 0, 0, 0, 0, 0, 0x96};
        u8 tmpl[PLAYER_SIZE];
        memcpy(tmpl, TEMPLATE, PLAYER_SIZE);
        // Brawl Minus's input buffer, everyone's its own 10 frames (0 here was a match without any).
        if (Build::handicapIsBuffer()) *(u16*)(tmpl + MM_HANDICAP) = 100;
        u8 costume[4];
        u8 alt[4] = {0, 0, 0, 0};
        // Each port's controller (s_portPad): the port's GameCube pad, or its Wii Remote pad for
        // a player who locked in with a Wii Remote (Dolphin writes each player's input into that
        // pad by its controller type). The Versus setup takes the record's controller (+0x07)
        // into the match player's controller numbers, and the game's controls setter
        // (fn_8004A2C8) gives a Wii Remote pad the Wii layouts of the player's tag.
        for (int i = 0; i < 4; i++) {
            const bool wii = i < se.numPlayers && (se.players[i].pv.controller & PPOM::PV_WII);
            s_portPad[i] = (u8)(wii ? i + 4 : i);
        }
        for (int i = 0; i < 4; i++) {
            u8* p = sel + SEL_PLAYERS + i * PLAYER_SIZE;
            memcpy(p, tmpl, PLAYER_SIZE);
            se.players[i].out = 0;
            se.gone[i] = 0;
            if (i < se.numPlayers && se.players[i].present) {
                const PPOM::SessionPlayer& pl = se.players[i];
                // The player's own costume, in a team battle too (the user's, 2026-10-12: any
                // costume on any team; Brawl's team battle CSS would give the team's).
                costume[i] = pl.costume & PPOM::COSTUME_COLOUR;
                alt[i] = pl.costume & PPOM::COSTUME_ALTS;
                if (teamColours) {
                    costume[i] = teamCostume(pl.charKind, pl.team, costume[i]);
                    alt[i] = 0;
                }
                p[0x00] = pl.charKind;
                p[0x01] = 0;                         // human
                p[0x05] = costume[i];                // colour number
                p[0x07] = s_portPad[i];              // controller (its pad)
                p[0x0B] = teams ? pl.team : 0;       // team
            } else {
                p[0x00] = 0x28;
                p[0x01] = 3;                         // none
            }
        }
        for (int i = 0; i < se.numPlayers && i < 4; i++) {
            if (se.players[i].present) sel[SEL_PLAYERS + i * PLAYER_SIZE + 0x05] = costume[i];
        }
        // P+'s alt words for all four slots, the same on every machine: an empty slot and a player
        // without an alt 0. (Left over from offline play, P+'s CSS leaves 2 in empty slots and the
        // last offline pick's in the others, which gave this machine alone an alt costume.) Offline
        // play does not read them back: P+'s CSS writes all four again when it is left.
        setAltCostumes(alt);
        // P+'s tag costumes: every player's slot gets their tag, this player's the record they
        // locked in with, the others' (and every player's in a replay or a watched room game,
        // whose save has none of their tags, bug report #398) a record of their tag's name.
        {
            const u8 me = PPOM::g_block.local.localPort;
            const bool replay = OnlineMenu::playsReplay();
            const bool ownSlot = !OnlineMenu::nobodyPlaysHere() && me < 4;
            const u16* names[4] = {NULL, NULL, NULL, NULL};
            // This player's skin (Skins, PPOM SKINS) takes the place of their tag: a record named with
            // its marker, so P+'s loader opens the skin's file the launcher put on the card.
            // Another player's skin that this machine has on too, likewise (§8.1). Not in the teams' costumes
            // when that gives the player another costume than the one the skin stands for. And not in
            // All-Star: the marker and the pictures are the port's, for the skin of the last coin placed,
            // so every fighter of the roster had that skin's portrait and stock icons on the machines
            // that have it and their own on the others (bug report #1068).
            const bool allStar = AllStar::on(se);
            // P+'s plain team battle shows no tag costumes: only the skins have a record there (hkFighterFiles).
            const bool plainTeams = teamKind == 1;
            static u16 skinName[4][PPOM::TAG_CHARS + 1];
            bool skinned = false;   // (this player's own port)
            bool inSkins[4] = {false, false, false, false};
            for (int i = 0; i < se.numPlayers && i < 4; i++) {
                if (!se.players[i].present) continue;
                const bool ownCostume = costume[i] == (se.players[i].costume & PPOM::COSTUME_COLOUR);
                if (!allStar && ownSlot && !replay && i == me && ownCostume && Skins::tagName(skinName[i])) {
                    names[i] = skinName[i];
                    skinned = inSkins[i] = true;
                } else if (!allStar && !(ownSlot && !replay && i == me) && ownCostume && !alt[i] &&
                           Skins::portTagName(i, skinName[i])) {
                    names[i] = skinName[i];
                    inSkins[i] = true;
                } else if (!plainTeams && (se.players[i].pv.flags & PPOM::PV_TAG) && !(ownSlot && i == me)) {
                    names[i] = se.players[i].pv.tag;
                }
            }
            for (int i = 0; i < 4; i++)
                Skins::setPictures(i, se.players[i].charKind, inSkins[i] ? skinName[i] : NULL);
            s_plainTeamSkins = plainTeams && (inSkins[0] || inSkins[1] || inSkins[2] || inSkins[3]);
            u8 tags[4];
            u8 renamed = 0;
            OnlineMenu::tagRecords(names, tags, &renamed);
            if (!plainTeams && ownSlot && me < se.numPlayers && se.players[me].present && !skinned &&
                (se.players[me].pv.flags & PPOM::PV_TAG))
                tags[me] = OnlineMenu::lockedTagRecord();
            // The fighters loaded before an online match: the lock-in's in slot 0 (the online CSS's
            // panel 1, the waiting room's fighter), which keeps it when its player has that
            // character in that costume (not in a skin: that is the extra slot's, and the match has
            // the stock one), and from game 2 on the last match's P2 in slot 1, which the game loads
            // as the CSS is left. A P2 in a skin (or a tag costume) had it in game 1 and the stock
            // costume in every game after, their slot's reload byte never set (bug reports #992,
            // #993). So the slots are asked. A replay's playback keeps the old rule (a slot whose
            // byte changes loads again) for its recorder's slot, the only one it had; the other
            // players' slots load theirs from scratch (bug report #590).
            const PPOM::LockIn& li = PPOM::g_block.local.lockIn;
            const bool inSkin = PPOM::g_block.skins.ownSlot && !(li.costume & PPOM::COSTUME_ALTS);
            const bool keeps0 = se.numPlayers > 0 && se.players[0].present && se.players[0].charKind == li.charKind &&
                                costume[0] == (li.costume & PPOM::COSTUME_COLOUR) &&
                                alt[0] == (li.costume & PPOM::COSTUME_ALTS) && !inSkin;
            u8 kept = keeps0 ? 1 : 0;
            for (int i = 0; i < se.numPlayers && i < 4; i++) {
                if (!se.players[i].present) continue;
                // (P+'s alts are files 62 and 61.)
                const u8 file = alt[i] == PPOM::COSTUME_ALT_Z ? 62 : alt[i] == PPOM::COSTUME_ALT_R ? 61
                                : costumeFile(se.players[i].charKind, costume[i]);
                if (TrainingRoom::slotHolds(i, se.players[i].charKind, file)) kept |= (u8)(1u << i);
            }
            setTagCostumes(tags, renamed, replay ? (me < 4 ? (u8)(1u << me) : 0) : kept);
            // (after the tags: they clear the byte of a slot that is not kept, and leave it on no change)
            for (int i = 0; i < 4 && !replay; i++)
                if ((kept & (1u << i)) && TrainingRoom::losesEffects(i, kept)) *(volatile u8*)(TAG_COSTUME_RELOAD + i) = 1;
        }
        // P+'s team battle kind (Project+/Teams.asm, which its CSS writes here from task+0x5CB): 1
        // its plain team battle, 2 its rainbow one, where Fighter::start and ::restart give each
        // fighter its team's glow (effect 0x88 + team), the outline of the user's request
        // (2026-10-21). Any non-zero is a team battle to the Versus setup. A replay recorded
        // before then (TEAMS_LEGACY) plays as it was: 1, no glow. A build without P+'s team kinds
        // (vBrawl: Build::teamKinds) gets 1, its only team battle (2 was none to its setup).
        sel[SEL_TEAMS] = teamKind;
        se.outCount = 0;
        se.play.leftWithStocks = 0;
        se.quitPorts = 0;
        se.quitStays = 0;
        se.quitBy = 0;
        se.quitRunback = 0;
        s_seen = 0;
        // (a secret stage: 0x8000 / 0x4000 + its index)
        Build::setStageAlternate(PPOM::aslButtons(PPOM::aslWord(se.asl, se.special.aslHigh)));
        keepPortValues(se);
        PPOM::g_block.local.hudDisconnected = 0;
        // The online ruleset, written again right before the setup reads it: nothing set on this
        // machine since the Wi-Fi sequence started (or left over from offline play) gets in.
        // (Team attack is on in P+'s set rule; it only matters in a team battle.)
        OnlineMenu::applyRules(se.stageKind);
        StageLegal::notePlayed(se.stageKind);
        slotColours(se);
        // Every machine's camera framed for 16:9, as a boot on the launcher's pinned 16:9 Wii
        // frames it. Options > Screen (sora_menu_main) applies a change at once through the
        // camera's aspect setter, and the manager lives until the game is closed: a player who
        // picked Standard (4:3) there played every match with a 4:3 camera, though Dolphin pins
        // the screen setting itself (PinScreenSetting), and a screen KO, which places the fighter
        // from the camera, desynced (MATT#695, 2026-11-02: 30 of 220 games). The setter with 0,
        // as the boot runs it on a 16:9 Wii; it touches the video mode only when it changes.
        // A 4:3 camera is put back once the match is over (restoreStandardCamera).
        void* camera = ((GetCameraManagerFn)CAMERA_MANAGER)();
        if (*(const float*)((const u8*)camera + MANAGER_ASPECT) < 1.5f) s_standardCamera = true;
#ifdef WII_PLAYER
        ((SetCameraAspectFn)CAMERA_ASPECT)(camera, 0);
#else
        const bool standard = se.mode == PPOM::MODE_OFFLINE && se.special.standardCamera;
        s_offlineStandard = standard && !s_standardCamera;
        ((SetCameraAspectFn)CAMERA_ASPECT)(camera, standard ? 1 : 0);
        if (standard && gg(0x24)) gg(0x24)[RECORD_SCREEN] &= (u8)~SCREEN_WIDE;
#endif
#ifdef WII_NATIVE
        drawForTv((u8*)camera);
#endif
        // P+'s special modes (docs/design/special-rules.md): Brawl's Special setup. In a stamina
        // match each player's HP is their pick on their panel (Session.extra, carried by their
        // lock-in; none: the CSS's default, the template's 150), and in All-Star each player's
        // roster goes into P+'s tables, which its setup hook reads.
        const bool special = OnlineMenu::specialOn();
        if (special) {
            for (int i = 0; i < se.numPlayers && i < 4; i++) {
                if (!se.players[i].present) continue;
                u16 hp = se.extra[i].hp;
                if (hp >= 1 && hp <= PPOM::MAX_PICKED_HP) *(u16*)(sel + SEL_PLAYERS + i * PLAYER_SIZE + PLAYER_HP) = hp;
            }
            AllStar::writeTables(se);
        }
        u8* record = gg(0x24);
        u32* unlocks = record ? (u32*)(record + RECORD_UNLOCKS) : NULL;
        const u32 savedUnlocks = unlocks ? *unlocks : 0;
        if (unlocks) *unlocks = savedUnlocks | ASSIST_UNLOCKS;
        s_namesFor = &se;   // hkMatchPlayers: the names go in as the setup makes the players
        ((VsSetupFn)(special ? SP_SETUP : VS_SETUP))(seq, se.stageKind);
        s_namesFor = NULL;
        if (unlocks) *unlocks = savedUnlocks;
        // The match's controller numbers follow the in-game ports on both machines: the pad + 1
        // (gmPlayerInitData +0x07: GameCube 1-4, Wii Remotes 5-8).
        for (int i = 0; i < se.numPlayers && i < 4; i++) {
            if (se.players[i].present) mm[MM_PLAYERS + i * PLAYER_SIZE + 0x07] = (u8)(s_portPad[i] + 1);
        }
        // Each player's name tag over their fighter, as offline (Sarah, 2026-10-23): the tag picked
        // on the CSS, carried by the lock-in's port values, as the match player's name
        // (gmPlayerInitData +0x0C, 5 UTF-16 characters and a 0), which the HUD renders into the
        // tag over the fighter (fn_800E10B0; match_hud.cpp makes sure it is drawn). The tag index
        // (+0x18) stays 0x78: nothing reads this machine's save for another player's tag, and no
        // tag records are written. They went in as the setup made the players (hkMatchPlayers, for
        // P+'s BOSS tags) and are written again here, as the setup leaves them.
        putNames(se, mm + MM_PLAYERS);
        // Stock control (the rules' stockControl, in a stock match or with regen as FRAME CONTROL:
        // set rule +5 = 2, applyRules):
        // each player's count, picked on their panel's STOCKS box and carried by their lock-in's
        // port values, into their match player's handicap (+0x26, u16, in tenths as the CSS keeps
        // it: 10 = 1 stock). P+'s "Handicap = Stock Count" (Handicap.asm, hook 0x8094690C) makes
        // that the player's stocks when the fighter is made; 0 (none picked) leaves the rules'.
        // Written for every present player whatever the setup copied, so every machine has the
        // same (Dolphin's setup key compares it under stock control).
        const bool stockControl = OnlineMenu::stockControlOn();
        for (int i = 0; i < se.numPlayers && i < 4 && stockControl; i++) {
            if (!se.players[i].present) continue;
            u8 n = se.players[i].pv.stocks;
            *(u16*)(mm + MM_PLAYERS + i * PLAYER_SIZE + MM_HANDICAP) = (u16)(n <= PPOM::MAX_PICKED_STOCKS ? n * 10 : 0);
        }
        // A desynced game played again (SESSION restore; docs/game-code.md, desync recovery): a
        // fresh game with each player's stocks at the agreed frame (a player out of the game
        // starts with one and leaves at RESTORE_FRAME, tickPlayers) and the time left then. The
        // damage follows at RESTORE_FRAME. Stocks and time are in the setup the barrier compares.
        s_restore = se.restore != 0;
        if (s_restore) {
            for (int i = 0; i < se.numPlayers && i < 4; i++) {
                if (!se.players[i].present) continue;
                u8 st = se.players[i].restoreStocks;
                u8* pm = mm + MM_PLAYERS + i * PLAYER_SIZE;
                pm[0x04] = (u8)(st == 0 ? 1 : st > 99 ? 99 : st);
                // A handicap (stock control's count) would be the player's stocks instead (P+'s
                // hook reads +0x26 when the fighter is made, over +0x04): the agreed stocks there too.
                u16* hc = (u16*)(pm + MM_HANDICAP);
                if (*hc != 0) *hc = (u16)(pm[0x04] * 10);
            }
            s32* limit = (s32*)(mm + MM_TIME_LIMIT);
            u32 left = se.rules.restoreFrames;
            if (*limit > 0 && left > 0 && left < (u32)*limit) *limit = (s32)left;
            PPOM::g_block.debug.scratch[10] |= 0x400000;   // tests: this match is a restart
        }
        // Colour clash: two or more players with the same character and costume. Each later one in
        // port order is shaded, as Slippi does online and as Brawl's team battles shade a
        // character's repeats. gmPlayerInitData +0x0A is the shade; the fighter's colour blend
        // module draws it (sub colour, alpha 0x80) and sets it again after a respawn: 1 darker
        // (000000), 2 grey (808080), 3 lighter (FFFFFF). The order is Slippi's and Melee's, lighter
        // first, then darker (the user's, 2026-12-11; nearly every clash is two players). Slippi
        // gives the 2nd Melee's shade 1, which Melee draws lighter, the 3rd shade 2, darker
        // (EXI_DeviceSlippi.cpp). P+'s team battles go darker first: the game gives a character's
        // 2nd, 3rd and 4th fighter 1, 2 and 3, whatever the team (measured 2026-12-11,
        // harness/tools/nplayer_setup.py look-teams-red3 and look-rainbow-cross). A team battle is
        // left to the game, which shades over anything written here.
        // Two players who look the same on this machine alone clash too: one skin on two costumes
        // (SKINS looks; the user's, 2026-12-23: the one has it as an extra costume, the other in
        // the place of a costume). There the shades are this machine's own, as the skin is: they
        // are for drawing alone, and the setup the machines compare leaves them out. Each player
        // gets the first shade that no earlier one they clash with has.
        static const u8 SHADES[4] = {0, 3, 1, 2};
        u8 shadeOf[4] = {0, 0, 0, 0};
        for (int i = 0; i < se.numPlayers && i < 4 && !teams; i++) {
            if (!se.players[i].present) continue;
            const u8* looks = PPOM::g_block.skins.looks;
            u32 taken = 0;   // bit k: an earlier one has SHADES[k]
            for (int j = 0; j < i; j++) {
                if (se.players[j].present && se.players[j].charKind == se.players[i].charKind &&
                    (sameLook(costume, alt, i, j) || (looks[i] && looks[i] == looks[j]))) taken |= 1u << shadeOf[j];
            }
            int n = 0;
            while (taken & (1u << n)) n++;   // (at most the three before)
            shadeOf[i] = (u8)n;
            mm[MM_PLAYERS + i * PLAYER_SIZE + 0x0A] = SHADES[n];
        }
        PPOM::g_block.debug.scratch[11] = ((u32)se.stageKind << 16) |
                                          ((u32)se.players[0].charKind << 8) | se.players[1].charKind;
#if defined(WII_STAGING) || defined(WII_PLAYER)
        wii::stagingInit(mm+8);
#endif
        stopMenuSong();
        memoryChangeTo(seq, 9, 0);   // then state 9: scMelee
        s_discFrames = -1;
        s_quitOp = NULL;
        s_matchQuitBy = s_matchQuitRunback = s_matchQuitPorts = 0;
        s_clientQuit = s_hintPorts = s_startPorts = s_holdHintPorts = s_holdArmed = 0;
        s_clientQuitFrames = 0;
        memset(s_startFrames, 0, sizeof(s_startFrames));
        memset(s_pairStartFrames, 0, sizeof(s_pairStartFrames));
        s_pairMatch = se.mode == PPOM::MODE_PAIR;
        TrainingRoom::pairReset();
#ifndef WII_PLAYER
        s_offlineReplay = se.mode == PPOM::MODE_OFFLINE;
        if (s_offlineReplay) g_onlineCss = 0;
#endif
        return true;
    }

    // Back from a match (or the loser's stage select): the CSS with this player's own record.
    static void backToCss(u8* seq)
    {
        u8* sel = gg(0x10);
        if (sel && s_haveSaved) {
            memcpy(sel + SEL_PLAYERS, s_savedSel, sizeof(s_savedSel));
            sel[SEL_TEAMS] = s_savedTeams;
            for (int i = 0; i < 4; i++) sel[SEL_CSS + i * 4] = s_savedCss[i];
        }
        s_haveSaved = false;
        OnlineMenu::restoreCss();
        memoryChangeTo(seq, 1, 0xD);
    }

    // The players as the stage select shows them. Brawl's own stage select has a strip with the
    // mode, the stocks and each port's character (P1-P4): a port whose record (+0x01) is a player,
    // with the icon of the CSS id on its coin (gmSelCharData+0x0A + port * 4). P+ hides it, Combo
    // Mode 1.2.1 shows it (board card, 2026-12-13). The online CSS's are not the match's: record 0
    // is this player's own whatever their port, a room's CSS marks 1-3 players
    // (RoomCss::prepareRecords), and the coins stay 0, Mario's id, so the strip showed Mario for
    // the others. So each port is the player who plays there, as far as this machine knows before
    // the match: Ranked's players (GameStep pv), the next game's once it is set up (SESSION), else
    // the lock-ins (SESSION's room fields: a room's slots, 2v2's players, Direct's; its players are
    // empty between games, so Direct's strip had none, bug report #1111); RANDOM's icon for
    // a player on RANDOM (nobody sees the character before the match), none for a port nobody plays
    // from. The CSS's are saved first and come back with it (backToCss); the match's setup writes
    // the records again.
    static void sssRecords(u8* sel)
    {
        saveSel(sel);
        const PPOM::Session& se = PPOM::g_block.session;
        const PPOM::GameStep* st = OnlineMenu::rankedStep();
        const bool room = OnlineMenu::roomCss();
        for (int i = 0; i < 4; i++) {
            int kind = -1, costume = 0;
            const PPOM::SessionPlayer& pl = se.players[i];
            if (room) {
                if ((pl.roomSlot & PPOM::SLOT_READY) && !(pl.roomSlot & PPOM::SLOT_SITTING_OUT) && pl.roomChar != 0xFF) {
                    kind = pl.roomChar;
                    costume = pl.roomCostume;
                }
            } else if (st && st->pvCount) {
                for (int k = 0; k < st->pvCount && k < 2; k++) {
                    if (st->pvPortOf(k) == i && st->pv[k].present) {
                        kind = st->pv[k].charKind;
                        costume = st->pv[k].costume;
                    }
                }
            } else if (i < se.numPlayers && pl.present) {
                kind = pl.charKind;
                costume = pl.costume;
            } else if ((pl.roomSlot & PPOM::SLOT_READY) && pl.roomChar != 0xFF) {
                kind = pl.roomChar;
                costume = pl.roomCostume;
            }
            const int css = kind >= 0 && OnlineMenu::selectableCharKind(kind) ? Build::cssOfKind(kind) : -1;
            u8* p = sel + SEL_PLAYERS + i * PLAYER_SIZE;
            if (css >= 0) {
                p[0x00] = (u8)kind;
                p[0x01] = 0;                 // human
                p[0x05] = (u8)(costume & PPOM::COSTUME_COLOUR);
                sel[SEL_CSS + i * 4] = (u8)((costume & PPOM::COSTUME_RANDOM) ? Build::CSS_RANDOM : css);
            } else {
                p[0x00] = 0x28;
                p[0x01] = 3;                 // none
                sel[SEL_CSS + i * 4] = (u8)Build::CSS_NONE;
            }
        }
    }

    typedef void (*SetNextSceneFn)(void* mgr, const char* name, int arg);
    typedef void (*VoidFn)();

    int onSelStage(u8* seq)
    {
        offlineReplayOver();
        // The CSS left for the waiting room, but the search's match was set up and armed while the
        // CSS was still fading out (OnlineMenu::tickConnected): that match, and no room (bug report
        // #628). The room's state 5 would have been taken by onSetup's match anyway, and the
        // room, never built and never ended, stayed armed through the match: back on the CSS
        // after it, the CSS left for the room, and the player waited there for good while the
        // opponent waited on the CSS for the next game.
        if (g_onlineCss && g_onlineMatchGame) TrainingRoom::skipForMatch();
        // The CSS left for the waiting room (Unranked / Ranked search): Brawl's room setup.
        if (g_onlineCss && TrainingRoom::onSelStage(seq)) return 1;
        if (g_onlineCss && g_onlinePickStage && !g_onlineMatchGame) {
            // Direct's loser picks the stage on P+'s stage select, opened as the Versus sequence
            // opens it (sqVsMelee state 5: text+0x3D2D8 then setNextScene("scSelStage", 0)). The
            // Wi-Fi sequence opens it with 1, Brawl's network stage vote, which waits for the
            // other players' votes forever.
            u8* mgr = sceneManager();
            u8* sel = gg(0x10);
            if (!mgr || !sel) return 0;
            // gmSelCharData+4 is the menus' mode: 0x10 Wi-Fi (sqNetAnyOkiraku state 1 sets it on
            // every CSS entry), 0 Versus (sqVsMelee state 3). The stage select runs its Wi-Fi
            // paths on 0x10 even when opened with 0.
            sel[4] = 0;
            sssRecords(sel);
            ((VoidFn)0x806F882C)();
            ((SetNextSceneFn)0x8002D5AC)(mgr, "scSelStage", 0);
            *(u32*)(seq + 8) = 4;
            PPOM::g_block.debug.scratch[10] = (PPOM::g_block.debug.scratch[10] & ~0xFF) | 0x33;
            return 2;   // state set; leave the decide function (the stage select runs now)
        }
        if (!g_onlineCss) return 0;
        if (!g_onlineMatchGame) {
            // The CSS was left by the game's own path (its READY TO FIGHT start: A on the banner,
            // or any other way), not by ours: no match and no stage pick is armed. Brawl's state
            // 3 would open its network stage vote (scSelStage with 1 in Wi-Fi mode), which hangs
            // the game. Online the game's own start never runs: straight back to the CSS.
            PPOM::g_block.debug.scratch[10] = (PPOM::g_block.debug.scratch[10] & ~0xFF) | 0x3F;
            PPOM::g_block.debug.lastError = 0x5E7F;   // "setup": the CSS left by its own start
            backToCss(seq);
            return 1;
        }
        PPOM::g_block.debug.scratch[10] = (PPOM::g_block.debug.scratch[10] & ~0xFF) | 3;
        if (setupMatch(seq)) return 1;
        // No setup (should not happen; or a 2v2 party's pair room whose session ended as its match
        // was being set up): back to the CSS instead of Brawl's stage vote.
        const bool pair = PPOM::g_block.session.mode == PPOM::MODE_PAIR || OnlineMenu::currentMode() == PPOM::MODE_TWOS;
        g_onlineMatchGame = 0;
        if (pair) OnlineMenu::pairRoomEnded();
        backToCss(seq);
        return 1;
    }

    int afterSelStage(u8* seq)
    {
        offlineReplayOver();
        if (!g_onlineCss || !g_onlinePickStage) return 0;
        g_onlinePickStage = 0;
        u8* mgr = sceneManager();
        int code = mgr ? *(int*)(mgr + 0x284) : 0;
        PPOM::g_block.debug.scratch[10] = (PPOM::g_block.debug.scratch[10] & ~0xFF) | 4 | (code << 8);
        // Ranked (and a room's set): the steps decide the stage (GameSetup); the stage select's own
        // pick is not kept.
        if (!OnlineMenu::stepsDecideStage()) {
            // The stage select keeps its choice where sqVsMelee's setup reads it (GameGlobal+0x14,
            // +0x22); the alternate-stage buttons are the ones held on the pick. Left with B: no
            // pick.
            u8* st = gg(0x14);
            bool picked = (code == 1 || code == 3) && st;
            s_pickedStage = picked ? *(u16*)(st + 0x22) : OnlineMatch::PICK_CANCELLED;
            // The held buttons always: Dolphin's host plays them only where the match has
            // alternate stages (Direct, Teams, a room whose ruleset has them on).
            s_pickedAsl = picked ? s_sssAsl : 0;
        }
        s_sssAsl = 0;
#ifdef WII_NATIVE
        // Both players locked before the simultaneous stage vote (Ranked:
        // before the last strike, ban or pick). Once the host decision
        // has arrived, use the ordinary validated setup directly rather than
        // loading the CSS just to leave it again.
        const auto& ready = PPOM::g_block.session;
        const bool direct = ready.mode == PPOM::MODE_DIRECT && ready.play.anyonePicks &&
                            ready.state == PPOM::SS_MATCH_READY && ready.game;
        if ((direct || OnlineMenu::rankedMatchReady()) && PPOM::g_block.local.state == PPOM::LS_CONNECTED) {
            g_onlineMatchGame = ready.game;
            clearPickedStage();
            if (setupMatch(seq)) return 1;
            g_onlineMatchGame = 0;
        }
#endif
        backToCss(seq);
        return 1;
    }

    int onSetup(u8* seq)
    {
        offlineReplayOver();
        if (!g_onlineCss || !g_onlineMatchGame) return 0;
        return setupMatch(seq) ? 1 : 0;
    }

    static bool roomSetPlaying();

    // ---- The results screen (CODE_RESULTS_SCREEN, the player's own setting; off by default) ----
    // Brawl's own, in the Wi-Fi sequence's states 11 (its setup), 12 (scVsResult) and 13 (its exit
    // code), which the CSS otherwise comes straight after (state 10). Only this machine's: the
    // session is over, and the next game waits for this player's START as it does for anyone's.
    // - The Wi-Fi task is taken away for it (netmenu.cpp dropWifiTaskOffline says why: with one the
    //   screen counts down and waits on the network) and made again on the way to the CSS.
    // - It goes on once every human port has pressed A twice. The other ports' players are not here,
    //   so this player's controller is every port's (tickResults).
    // - It leaves by itself: others may be waiting. Sooner where a 45 s timer runs for the next game
    //   (Ranked's and a room set's characters, 2v2's ready): about half of it is left on the CSS.
    // - LOCAL.results tells Dolphin, and Dolphin the other players (resultsPorts on their CSS).
    static const u16 RESULTS_MAX_FRAMES = 60 * 30, RESULTS_MAX_FRAMES_TIMED = 60 * 20;
    static u16 s_resultsFrames = 0;
    static u16 s_resultsMax = RESULTS_MAX_FRAMES;
    static const u32 BTN_MINUS_REMOTE = 0x80000;

    static bool resultsWanted()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        return (PPOM::g_block.local.codes & PPOM::CODE_RESULTS_SCREEN) && !OnlineMenu::nobodyPlaysHere() && se.mode != PPOM::MODE_PAIR &&
               !PPOM::g_block.local.quitLeft;
    }

    static void showResults(u8* seq)
    {
        PPOM::g_block.local.results = 1;
        s_resultsFrames = 0;
        const u8 mode = PPOM::g_block.session.mode;
        s_resultsMax = mode == PPOM::MODE_RANKED || mode == PPOM::MODE_TWOS || roomSetPlaying() ? RESULTS_MAX_FRAMES_TIMED
                                                                                                : RESULTS_MAX_FRAMES;
        NetMenu::dropWifiTask();
        *(u32*)(seq + 8) = 11;
    }

    bool resultsShown() { return PPOM::g_block.local.results != 0; }

    void tickResults()
    {
        if (!resultsShown()) return;
        // (until the CSS is there: the screens that load before and after it are part of it)
        if (Online::inScene("scSelctCharacter")) PPOM::g_block.local.results = 0;
        if (!Online::inScene("scVsResult")) return;
        u32 ps = *(u32*)0x805A0040;
        u8 own = PPOM::g_block.local.lockPad;
        if (!isPtr(ps) || own >= 8) return;
        ++s_resultsFrames;
        const u32 BTN_A = 0x100;
        // The panels' "REPLAY" (Z, a Wii Remote's -) does nothing: Brawl's recorder took the match down
        // as the rollback session played it, corrected frames and all, so its replay is none.
        const u32 REPLAY = 0x10 | BTN_MINUS_REMOTE;
        for (u32 off = 0x244; off < 0x844; off += 0x200) {
            u32* mine = (u32*)(ps + off + 0x40 * own);
            for (int k = 0; k < 6; k++) mine[k] &= ~REPLAY;
            for (int p = 0; p < 8; p++) {
                if (p != own) memcpy((void*)(ps + off + 0x40 * p), mine, 0x40);
            }
        }
        // Once over, an A twice a second on every pad: the first opens the numbers, the second is
        // ready. As a hand presses it, down for 6 frames, in the words a press is in (current,
        // current2, held, pressed, released, pressed2): without "current2" and "held" none was seen.
        if (s_resultsFrames <= s_resultsMax) return;
        const int at = (s_resultsFrames - s_resultsMax) % 30;
        if (at > 6) return;
        for (u32 off = 0x44; off < 0x944; off += 0x40) {
            u32* f = (u32*)(ps + off);
            if (at == 6) {
                f[4] |= BTN_A;
                continue;
            }
            f[0] |= BTN_A;
            f[1] |= BTN_A;
            f[2] |= BTN_A;
            if (at == 0) {
                f[3] |= BTN_A;
                f[5] |= BTN_A;
            }
        }
    }

    // State 13: the results screen has ended, whatever its exit code.
    int afterResults(u8* seq)
    {
        if (!resultsShown()) return 0;
        NetMenu::ensureWifiTask();
        backToCss(seq);
        return 1;
    }

    int afterMatch(u8* seq)
    {
        offlineReplayOver();
        if (!g_onlineCss || !g_onlineMatchGame) return 0;
        PPOM::g_block.debug.scratch[10] = (PPOM::g_block.debug.scratch[10] & ~0xFF) | 10;
        const PPOM::Session& se = PPOM::g_block.session;
        const u8 played = g_onlineMatchGame;
        g_onlineMatchGame = 0;
        const bool pair = s_pairMatch || se.mode == PPOM::MODE_PAIR;
        s_pairMatch = false;
        const bool lost = s_discFrames >= 0;   // DISCONNECTED or a desync: no result to show
        s_discFrames = -1;
        s_plainTeamSkins = false;
        // The other players' tag names lent to this save's empty records for their costumes
        // (setupMatch): gone before any menu can write the save. A replay keeps them (its own save).
        if (!OnlineMenu::playsReplay()) OnlineMenu::releaseBorrowedTags();
        // P+'s salty runback (pponline_pauseResult): where it restarts (Unranked, Direct, a room's
        // game, 3-4 players too), Dolphin has set the next game up as this one again (same players, stage
        // and alternate stage) when the session ended, the same on every machine: straight into
        // it, as P+'s own runback, without the CSS. Ranked counts it as a lost game and sets
        // nothing up: the CSS as after any quit.
        if (s_matchQuitBy && s_matchQuitRunback && se.state == PPOM::SS_MATCH_READY && se.game == played + 1) {
            g_onlineMatchGame = se.game;
            PPOM::g_block.debug.scratch[10] = (PPOM::g_block.debug.scratch[10] & ~0xFF) | 0x1B;
            if (setupMatch(seq)) return 1;
            g_onlineMatchGame = 0;
        }
        // Who quit, for the CSS's status line (both machines; a 3-4 player match: the first port
        // that quit).
        int quitter = s_matchQuitBy ? s_matchQuitBy - 1 : -1;
        for (int p = 0; quitter < 0 && p < PPOM::SESSION_PLAYERS; p++) {
            if ((s_matchQuitPorts >> p) & 1) quitter = p;
        }
#ifdef WII_NATIVE
        // Never let the returning grid consume the same MATCH_READY twice.
        // A negotiated next game (including runback) belongs to the peer.
        auto& current = PPOM::g_block.session;
        if (current.state == PPOM::SS_MATCH_READY && current.game == played &&
            (current.mode == PPOM::MODE_DIRECT || current.mode == PPOM::MODE_UNRANKED)) {
            current.state = PPOM::SS_LOBBY;
            current.game = 0;
            ++current.seq;
        }
#endif
        if (pair) OnlineMenu::pairRoomEnded();
        else if (quitter >= 0) OnlineMenu::noteQuit(quitter);
        // (a replay's next game would only turn it back)
        if (!OnlineMenu::playsReplay()) restoreStandardCamera();
        if (!lost && quitter < 0 && resultsWanted()) {
            showResults(seq);
            return 1;
        }
        backToCss(seq);
        return 1;
    }

    // The match's stOperatorInfoMelee (scMelee+0x68, sora_melee vtable data+0x53100): its flags
    // byte +0x11B is 0x80 running, 0x40 stop requested (its stopOperatorRequest, vtable slot 24 =
    // text+0x257574), 0x20|0x10 quit by the pause screen's L+R+A+START (text+0x256F60). Its
    // process (text+0x256B70) ends the match on the next frame when 0x40 is set (text+0x25748C)
    // and getEndType (text+0x257534) then reads 3: no "GAME!", no announcer, results decision 9
    // (no contest), and the scene leaves scMelee about 17 frames later through Brawl's ordinary end
    // (scMemoryChange, then the sequence's next state: state 10, afterMatch, online).
    // Leaving the scene directly (the scene manager's exit code) hangs in scMelee's teardown.
    static u8* operatorInfo()
    {
        u32 mgr = *(u32*)0x805A0060;
        u32 scene = isPtr(mgr) ? *(u32*)(mgr + 4) : 0;
        u32 oi = isPtr(scene) ? *(u32*)(scene + 0x68) : 0;
        if (!isPtr(oi)) return NULL;
        u32 name = *(u32*)oi;   // gfTask::m_taskName
        if (!isPtr(name) || strncmp((const char*)name, "StOperatorInfoMelee", 19) != 0) return NULL;
        return (u8*)oi;
    }

    static const int DISC_END_FRAMES = 90;   // Slippi: the end screen of an LRAS-type end, 1.5 s

    // ---- 3-4 players: a dropped player's fighter leaves the match; the elimination order ----
    // The fighters (sora_melee, at fixed addresses during a match): the ftEntryManager at
    // 0x80624780 (+0 its ftEntry array, stride 0x244, +4 the number of entries: 9 in a match, the
    // used ones first, in port order, with no entry for an empty port); an ftEntry's +0x04 is
    // its entry id, +0x58 its player number (the in-game port), +0x28 its ftOwner, whose data
    // (+0) has the stock count at +0x34.
    static const u32 FT_ENTRIES = 0x80624780;
    static const u32 FT_MANAGER = 0x80B87C28;   // g_ftManager
    static const u32 SET_DEAD = 0x80816018;     // ftManager::setDead (sora_melee text+0x10B604)
    // A small Fighter function (sora_melee text+0x12D188): its status module changes to status
    // 0x10B, the status a fighter whose last stock was lost stays in (not drawn, not on the
    // stage, out of the camera; checked against a fighter that fell off the stage on its last
    // stock: 0xBD, the dead status, then 0x10B).
    static const u32 SET_OUT = 0x80837B9C;
    static const u32 GAME_FRAME = 0x901812A4;   // g_GameFrame's frame counter (rolled back)
    // ftOwner::setDamage(float damage, bool log) (sora_melee text+0x1113B8, the ftOwner vtable's
    // slot 4 at 0x80B05F58; seen live: slot 5 is getDamage, text+0x111850): stores the damage
    // (data+0x24) and tells the HUD; `log` also adds the change to the match's stats.
    static const u32 SET_DAMAGE = 0x8081BDCC;
    // A desynced game played again (setupMatch): every fighter exists by game frame 92 of the
    // countdown, and the rollback session starts at 120 (Gprb DEFAULT_START_FRAME): the restored
    // damage is applied between the two, on the same frame on every machine, before anything can
    // be rolled back. The players out of the game leave from that frame on as a dropped player
    // does, which is at GO (canLeaveYet).
    static const u32 RESTORE_FRAME = 100;
    static const u32 STATUS_OUT = 0x10B;

    // A match on the clock (bug report #599): the rule of the match's setup (gmGlobalModeMelee
    // +0x09, its top 3 bits: 0 time, 1 stock, 2 coin) is not stock. Its fighters have no stocks
    // (the count is -1) and come back after every fall, so a player who leaves cannot be put on
    // a last stock.
    static bool clockMatch()
    {
        u8* mm = gg(0x08);
        return mm && (mm[0x09] >> 5) != 1;
    }

    // A fighter's status kind (Fighter +0x60 its accesser, +0xD8 the module enumeration, +0x70 the
    // status module, +0x34 the kind; as Dolphin's ReadFighterFields), or -1.
    static s32 fighterStatus(u32 fighter)
    {
        if (!isPtr(fighter)) return -1;
        u32 acc = *(u32*)(fighter + 0x60);
        if (!isPtr(acc)) return -1;
        u32 en = *(u32*)(acc + 0xD8);
        if (!isPtr(en)) return -1;
        u32 st = *(u32*)(en + 0x70);
        return isPtr(st) ? *(s32*)(st + 0x34) : -1;
    }

    // Whether a fighter can be taken out of the match yet (bug report #776, R+ in a room of
    // four: a player who dropped at the barrier was gone from the session's first frame, game
    // frame 120, and the game crashed in setDead). Brawl never KOs a fighter before GO: until
    // then the fighters make their entrance (status 0x10E), and ftManager::setDead's dead event
    // removes the fighter's entrance article (Fighter's module enumeration +0x84, the article
    // manage module, with the id from a per-kind table at 0x80AD8904: Mario's pipe, the Arwing,
    // Wario's bike, Peach's article 0, ...) as a wnSimple (__dynamic_cast, sora_melee
    // text+0x18C9B0), then calls it without a check. R+'s Peach's is no wnSimple: a jump to
    // address 0. So a fighter leaves from GO on, the moment the game itself could first KO it:
    // stOperatorReadyGo (scMelee+0x48, the task "OperatorGo"; below, at the pair room) at state 4
    // (GO!) or 5 (over), and the fighter out of its entrance. A scene without that operator
    // counts as past GO. The operator and the status are the match's rolled-back state: every
    // machine and every resimulation takes the fighter out on the same frame.
    static const s32 STATUS_ENTRY = 0x10E;
    static bool canLeaveYet(u32 fighter)
    {
        if (fighterStatus(fighter) == STATUS_ENTRY) return false;
        u32 mgr = *(u32*)0x805A0060;
        u32 scene = isPtr(mgr) ? *(u32*)(mgr + 4) : 0;
        u32 op = isPtr(scene) ? *(u32*)(scene + 0x48) : 0;
        u32 name = isPtr(op) ? *(u32*)op : 0;   // gfTask::m_taskName
        if (!isPtr(name) || strcmp((const char*)name, "OperatorGo") != 0) return true;
        return ((const u8*)op)[0x40] >= 4;
    }

    // Every frame of an online match (also resimulated ones), at the start of the frame
    // (gfPadSystem::updateSystem, before the frame's game code), from the rolled-back state only,
    // so every machine and every resimulation does the same on the same frame:
    //  - a port whose SESSION gone flag is set and whose fighter still has stocks leaves the match
    //    as a fighter that loses its last stock does, without the blast-zone death: put on its
    //    last stock, ftManager::setDead with reason 5 and no killer (Fighter text+0x131220 calls
    //    it so: the stock count, no KO credited to anyone), then the fighter's status 0x10B, which
    //    a fighter out of stocks stays in (setDead alone left it standing on the stage). Its HUD
    //    panel breaks as on any elimination; the game ends by itself once one player or team is
    //    left (Brawl's own game set). Not before GO (canLeaveYet): a port gone earlier leaves at GO.
    //    In a match on the clock (time, coin) the fighter is put in status 0x10B and kept there
    //    (no setDead: nothing is counted, and the game would bring it back as after any fall);
    //    its score stays what it was, and the others play on to the time limit.
    //  - SESSION's `out`: the order in which the ports ran out of stocks (Dolphin's placings).
    // s_seen: ports seen with stocks in this match, so that what an earlier match left in the
    // fighter tables before this one builds its own is never read as "out".
#ifdef WII_CORRECTION_TEST
    extern "C" void boTrialSample(u32 frame) {
        u32 entries=*(u32*)FT_ENTRIES,n=*(u32*)(FT_ENTRIES+4);
        if(!isPtr(entries) || n>9) return;
        for(u32 k=0;k<n;++k) {
            u8* e=(u8*)(entries+k*0x244);
            u32 p=*(u32*)(e+0x58);
            if(p>1) continue;
            u32 fighter=*(u32*)(e+0x34+8*(e[0xa]&3));
            u32 acc=isPtr(fighter)?*(u32*)(fighter+0x60):0;
            u32 modules=isPtr(acc)?*(u32*)(acc+0xd8):0;
            u32 pose=isPtr(modules)?*(u32*)(modules+0xc):0;
            u32 status=isPtr(modules)?*(u32*)(modules+0x70):0;
            if(isPtr(pose) && isPtr(status))
                OSReport("[BO-Wii] trial sample game=%u port=%u x=%08x y=%08x lr=%08x action=%u\n",frame,p,
                    *(u32*)(pose+0xc),*(u32*)(pose+0x10),*(u32*)(pose+0x40),*(u32*)(status+0x34));
        }
    }
#endif
    static void tickPlayers()
    {
        typedef void (*SetDeadFn)(u32 mgr, int entryId, int reason, int killer);
        typedef void (*SetOutFn)(u32 fighter);
        PPOM::Session& se = PPOM::g_block.session;
        PPOM::Debug& dbg = PPOM::g_block.debug;
        u32 test = 0;
        const bool testKoOnly = (dbg.testGonePorts & PPOM::TEST_GONE_KO_ONLY) != 0;
        if (dbg.cfg & PPOM::CFG_TEST_GONE) {
            u32 t = dbg.testGonePorts;
            s32 f = (s32)(*(u32*)GAME_FRAME - dbg.testGoneFrame);
            if (f >= 0) test = t & 0xF;
            if (f >= (s32)(t >> 16)) test |= (t >> 8) & 0xF;
        }
        u32 entries = *(u32*)FT_ENTRIES;
        u32 n = *(u32*)(FT_ENTRIES + 4);
        u32 mgr = *(u32*)FT_MANAGER;
        if (!isPtr(entries) || !isPtr(mgr) || n > 9) return;   // 9 entries in a match; unused ones have no player number
        u8 next = se.outCount + 1;   // ports out on the same frame share their place in the order
        // A desynced game played again (setupMatch): from RESTORE_FRAME on, the players who were
        // out of the game leave it as a dropped player does; on that frame the others get their
        // damage back.
        const u32 frame = *(u32*)GAME_FRAME;
        const bool restoreNow = s_restore && g_onlineCss && g_onlineMatchGame && frame >= RESTORE_FRAME;
        const bool clock = clockMatch();
        u32 clockSeen = 0;
        for (u32 k = 0; k < n; k++) {
            u8* e = (u8*)(entries + k * 0x244);
            u32 p = *(u32*)(e + 0x58);
            u32 owner = *(u32*)(e + 0x28);
            u32 data = isPtr(owner) ? *(u32*)owner : 0;
            if (p > 3 || !isPtr(data)) continue;
            s32* stocks = (s32*)(data + 0x34);
#if defined(WII_STAGING) || defined(WII_PLAYER)
#ifdef WII_CORRECTION_TEST
            if(wii::trialRunning()) continue;
#ifdef WII_PREDICT_TEST
            // Require a fresh in-range pose before predicting. A fighter
            // may disappear or respawn without a usable position.
            if(g_onlineCss && g_onlineMatchGame && frame>=120) wii::observeStocks(p,0);
#endif
#endif
            if((frame%30==0 || wii::traceDesktop()) && g_onlineCss && g_onlineMatchGame && (*stocks>0 || (wii::traceDesktop() && frame>=180 && frame<4000))) {
                OSReport("[BO-Wii] fighter port=%u stocks=%d gameframe=%u damage=%08x\n",p,*stocks,frame,*(u32*)(data+0x24));
                // P+ 3.2.1 repeated move history. Only log changed
                // queue indices and populated records, never pointers.
                if(p<2 && wii::traceDesktop() && isPtr(data+0xd40) && !(data&3)) {
                    static u32 old[2],previousMoves[2];
                    const volatile u32* pending=(const volatile u32*)(data+0xc44);
                    // Compare changes, never dump the underlying owner data.
                    u32 digest=2166136261u;
                    for(unsigned j=2;j<33;++j) digest=(digest^pending[j])*16777619u;
                    if(previousMoves[p]!=digest || frame==120) {
                        previousMoves[p]=digest;
                        OSReport("[BO-Wii] moves f=%u p=%u head=%04x hash=%08x record=%u\n",
                            frame,p,unsigned(pending[2]>>16),digest,unsigned(*(u8*)(owner+0xa)));
                    }
                    volatile u32* q=(volatile u32*)(data+0xcc8);
                    if(q[0]==0x80b23930 && (frame==120 || old[p]!=q[2])) {
                        old[p]=q[2];
                        unsigned head=(old[p]>>27)%9;
                        OSReport("[BO-Wii] queue f=%u p=%u index=%04x first=%08x,%08x mode=%02x record=%u\n",
                            frame,p,unsigned(old[p]>>16),q[3+3*head],q[4+3*head],unsigned(*(u8*)(data+0xd40)),unsigned(*(u8*)(owner+0xa)));
                    }
                }
                // Same read-only chain as the desktop harness read_entry.
                u32 fighter=*(u32*)(e+0x34+8*(e[0xa]&3));
                if(frame==120 && p<2 && isPtr(fighter) && isPtr(fighter+0x10c)) {
                    // Match the object lookup used by the damage event.
                    typedef u32 (*FindObject)(u32);
                    u32 object=*(u32*)(fighter+0x28);
                    u32 found=((FindObject)0x8002dc40)(object);
                    OSReport("[BO-Wii] lookup p=%u entry=%08x object=%08x same=%u type=%08x\n",
                        p,*(u32*)(e+4),object,unsigned(found==fighter),
                        isPtr(found)?*(u32*)(found+0x2c):0);
                }
                u32 acc=isPtr(fighter)?*(u32*)(fighter+0x60):0;
                u32 modules=isPtr(acc)?*(u32*)(acc+0xd8):0;
                u32 pose=isPtr(modules)?*(u32*)(modules+0xc):0;
                u32 status=isPtr(modules)?*(u32*)(modules+0x70):0;
#ifdef WII_PREDICT_TEST
                if(frame>=120 && isPtr(pose) && isPtr(status)) {
                    // The stage-5 trace diverged by one percent after a
                    // correction deep below the stage. Use confirmed pads
                    // outside the central region. No writes to fighters.
                    const float x=*(float*)(pose+0xc), y=*(float*)(pose+0x10);
                    // Direct rematch trace 24 diverged on the transition
                    // from 69 to 73 after replaying 69. Wait for actual
                    // inputs in both states until their timers round-trip.
                    const u32 action=*(u32*)(status+0x34);
                    if(action!=69 && action!=73 &&
                       x>=-96.f && x<=96.f && y>=-16.f && y<=96.f)
                        wii::observeStocks(p,*stocks);
                }
#endif
                if(isPtr(pose) && isPtr(status))
                    OSReport("[BO-Wii] pose frame=%u port=%u x=%08x y=%08x lr=%08x action=%u\n",frame,p,
                        *(u32*)(pose+0xc),*(u32*)(pose+0x10),*(u32*)(pose+0x40),*(u32*)(status+0x34));
            }
#endif
            const PPOM::SessionPlayer& rp = se.players[p];
            if (clock) {
                // Only this match's entries: an entry an earlier match freed (id -1) keeps its
                // player number and its stale pointers; the first entry for a port is its own
                // (as Dolphin's ReadFighterFields).
                if (*(s32*)(e + 0x04) == -1 || ((clockSeen >> p) & 1)) continue;
                clockSeen |= 1u << p;
                if ((int)p >= se.numPlayers || !rp.present) continue;
                u32 fighter = *(u32*)(e + 0x34 + 8 * (e[0x0A] & 3));
                bool quit = (se.quitPorts >> p) & 1;
                bool tested = (test >> p) & 1;
                if (!(se.gone[p] || quit || tested) || !isPtr(fighter)) continue;
                if (tested && !testKoOnly) se.gone[p] = 1;
                if (se.gone[p] || quit) se.play.leftWithStocks |= (u8)(1u << p);
                if (fighterStatus(fighter) != (s32)STATUS_OUT) ((SetOutFn)SET_OUT)(fighter);
                u32 nana = *(u32*)(e + 0x3C);
                if (*(u32*)(e + 0x5C) == 0x10 && isPtr(nana) && fighterStatus(nana) != (s32)STATUS_OUT)
                    ((SetOutFn)SET_OUT)(nana);
                continue;
            }
            const bool restored = restoreNow && (int)p < se.numPlayers && rp.present;
            if (restored && frame == RESTORE_FRAME && rp.restoreStocks > 0 && *stocks > 0) {
                typedef void (*SetDamageFn)(u32 owner, float damage, int log);
                float d = rp.restoreDamage;
                if (d >= 0.0f && d <= 999.0f) {
                    ((SetDamageFn)SET_DAMAGE)(owner, d, 0);
                    dbg.scratch[10] |= 0x800000;   // tests: the damage was restored
                }
            }
            if (*stocks > 0) {
                s_seen |= 1u << p;
                u32 fighter = *(u32*)(e + 0x34 + 8 * (e[0x0A] & 3));   // the active instance
                bool quit = (se.quitPorts >> p) & 1;   // the pause screen's quit (pponline_pauseResult)
                bool out = restored && rp.restoreStocks == 0;   // out at the agreed frame
                // TEST_GONE_KO_ONLY: the port loses its last stock but is not gone, and only
                // while it has 2 or more (not again in the sudden death after a double KO).
                bool tested = ((test >> p) & 1) && (!testKoOnly || *stocks >= 2);
                bool leaving = (se.gone[p] || quit || out || tested) && isPtr(fighter);
                if (leaving && !canLeaveYet(fighter)) {
                    leaving = false;
                    dbg.scratch[13] |= 0x10000u << p;   // tests: this port's removal waited for GO
                }
                if (leaving) {
                    if (tested && !testKoOnly) se.gone[p] = 1;
                    // Left (dropped or quit) with stocks: a 2v2 leaver's loss (docs/design/2v2.md);
                    // one already out of stocks never gets here.
                    if (se.gone[p] || quit) se.play.leftWithStocks |= (u8)(1u << p);
                    *stocks = 1;
                    ((SetDeadFn)SET_DEAD)(mgr, *(int*)(e + 0x04), 5, -1);
                    ((SetOutFn)SET_OUT)(fighter);
                    // Ice Climbers (gmCharacterKind 0x10, ftEntry+0x5C): Nana is the entry's
                    // second fighter (+0x3C, ftManager::getSubFighter) and leaves too.
                    u32 nana = *(u32*)(e + 0x3C);
                    if (*(u32*)(e + 0x5C) == 0x10 && isPtr(nana)) ((SetOutFn)SET_OUT)(nana);
                }
            }
            if (*stocks <= 0 && ((s_seen >> p) & 1) && !se.players[p].out) {
                se.players[p].out = next;
                se.outCount = next;
            }
        }
    }

    // How many players (free-for-all) or teams (team battle) are still in the match once the
    // ports in `leaving` are out: fighters with stocks whose port has not dropped or quit (in a
    // match on the clock, which has no stocks, every fighter of the match's players). From the
    // rolled-back state only.
    static int sidesLeftWithout(u32 leaving)
    {
        const PPOM::Session& se = PPOM::g_block.session;
        u32 entries = *(u32*)FT_ENTRIES;
        u32 n = *(u32*)(FT_ENTRIES + 4);
        if (!isPtr(entries) || n > 9) return 0;
        const bool clock = clockMatch();
        u32 sides = 0;
        for (u32 k = 0; k < n; k++) {
            u8* e = (u8*)(entries + k * 0x244);
            u32 p = *(u32*)(e + 0x58);
            u32 owner = *(u32*)(e + 0x28);
            u32 data = isPtr(owner) ? *(u32*)owner : 0;
            if (p > 3 || !isPtr(data)) continue;
            if (clock ? *(s32*)(e + 0x04) == -1 || (int)p >= se.numPlayers || !se.players[p].present
                      : *(s32*)(data + 0x34) <= 0)
                continue;
            if (se.gone[p] || (((se.quitPorts | leaving) >> p) & 1)) continue;
            u8 team = se.players[p].team;
            sides |= se.teams && team < PPOM::TEAM_COUNT ? 0x10u << team : 1u << p;
        }
        int count = 0;
        for (; sides; sides &= sides - 1) count++;
        return count;
    }

    // P+'s "Allow Pausing When Set to Off" (NETPLAY.txt, a hook at 0x800505C8) writes 2 to
    // 0x80584084 in a match whose pause is off (Unranked, Ranked, Teams), and its "Hold Start to
    // Pause" (0x801E6D24) then takes START out of the pad reads until it has been held 50 frames,
    // in every scene while the word is 2. Only its "Match Win/Loss Clears Pause Address" hooks
    // put it back to 0, so a match that ends without a winner (the pause screen's L+R+A+START
    // after a held START, the DISCONNECTED and DESYNC DETECTED ends) left START dead in the menus:
    // START on the Direct CSS no longer opened the keypad. Cleared here once the match is left.
    static const u32 PPLUS_PAUSE_OFF = 0x80584084;

    // Ranked has no pause at all, as Slippi's (InitPause.asm: no pause in ranked, not even its
    // client pause; the user's, 2026-10-14: a player could pause a ranked game and never unpause,
    // and the opponent's only way out was to leave, which abandons the set). P+ has no pause that
    // is off: the game's pause rule 0 is P+'s hold, which the hook above turns into a pause after
    // START is held 50 frames. Its hold timers (u32 at 0x80584080 + 8 * pad, counted in the pad
    // read at 0x801E6D24 while the word is 2) are set back to 0 every ranked match frame, so START
    // never reaches the game and nothing pauses; with no pause there is no in-game quit either.
    // The timers are in the rollback set (gp-v23), and SESSION's mode is the same on both
    // machines, so a resimulated frame does the same.
    static const u32 PPLUS_PAUSE_HOLD = 0x80584080;
    static const u32 PPLUS_PAUSE_HOLD_FRAMES = 50;

    static void clientPause();

    // Unranked has no pause either (the user's, 2026-10-14), but keeps Slippi's client pause
    // (clientPause): its quit needs START in the session's inputs, so P+'s hold is switched off
    // instead (its word cleared, every hold timer at 50: START goes into the pad slots as it is)
    // and START is taken out of the game's pads after the quit check. The pad thread reads the
    // word and the timers on its own, but only this machine's controllers before the session
    // takes their input: at worst a START press reaches the inputs a frame late.
    //
    // Settings > Game > Pause Behavior: Hold (LOCAL.codes CODE_HOLD_TO_PAUSE) in a match with a real
    // pause (Direct, Teams, rooms): this player's START pauses only once held 50 frames, whatever the
    // match's pause rule, and everyone else's as the rule says. That is P+'s own hold above, turned
    // on for this machine alone: its word set to 2 every match frame. The hook takes START out of
    // this machine's own controllers' pass only (the session writes every player's inputs over the
    // pad slots after each pass, and sends the pass's pad), so START reaches the session's inputs
    // 50 frames late, on every machine at once: with a press pause rule they all pause on it, and
    // nothing they compute differs. The word only steers that hook (P+'s pause rule read at
    // 0x800505C8 returns the rule, not the word), and Dolphin's host decode reads it the same way
    // (HostDecodeHoldsStart). A rule that is already P+'s hold (or pause off: Teams) has the word
    // at 2 anyway: one hook, one timer, still 50 frames, never 100. Paused, the hook lets START
    // through (unpausing is a press). Cleared with the rest when the match is left (offMatch).
    static void pairHoldStart();
    static void noPause()
    {
        const u8 mode = PPOM::g_block.session.mode;
        if (mode == PPOM::MODE_RANKED) {
            for (u32 pad = 0; pad < 4; pad++) *(volatile u32*)(PPLUS_PAUSE_HOLD + 8 * pad) = 0;
        } else if (mode == PPOM::MODE_UNRANKED || mode == PPOM::MODE_TWOS || mode == PPOM::MODE_PAIR) {
            // (2v2 the same, 2026-11-02: no pause, just the local L+R+A+START overlay)
            *(volatile u32*)PPLUS_PAUSE_OFF = 0;
            for (u32 pad = 0; pad < 4; pad++) {
                *(volatile u32*)(PPLUS_PAUSE_HOLD + 8 * pad) = PPLUS_PAUSE_HOLD_FRAMES;
            }
            if (mode == PPOM::MODE_PAIR) pairHoldStart();
            else clientPause();
        } else if ((PPOM::g_block.local.codes & PPOM::CODE_HOLD_TO_PAUSE) && !OnlineMenu::nobodyPlaysHere()) {
            *(volatile u32*)PPLUS_PAUSE_OFF = 2;
        }
    }

    // The HOME Menu is banned for the whole online match (a crash on pausing, 2026-10-12).
    // sora_melee lifts its own ban (bit 1) and calls gfHomeMenu's preload
    // (0x800377D4) on every pause (text+0x256F24) and at the match's end (text+0x2574A8), and
    // bans it again with an unload (0x80037BE4) on the unpause: an asynchronous read of
    // /system/homebutton/home_eng.pac (0xD0260 bytes, about 40 frames) into the Network heap,
    // with a 0x1D000 buffer. gfHomeMenu (DOL .bss 0x80495510), the Network heap and the file
    // thread are outside the rollback set, while the pause that loads and unloads it is rolled
    // back, so rollbacks across a pause or an unpause left a loaded archive the menu no longer
    // knew of: the next pause's load found no room ("File Read (DVD): Alloc Buffer failed"), and
    // the game hung or crashed. Any ban bit makes preload return at once (and HOME shows the
    // game's "cannot be used" icon). Bit 6 is the collection viewer's (sora_menu_collect_viewer),
    // never set in a match; it is set here every match frame (gfHomeMenu is not rolled back, so
    // it holds) and cleared once when the match is left. The CSS after an online match no longer
    // keeps the archive in the Network heap either.
    static const u32 HOME_MENU = 0x805A0090;   // gfHomeMenu* g_gfHomeMenu
    static const u32 HOME_MENU_SET_BAN = 0x80037D44;
    static const u32 HOME_BAN_BIT = 6;
    typedef int (*SetBanFn)(void*, u32, u32);

    static void banHomeMenu(bool ban)
    {
        u32 hm = *(u32*)HOME_MENU;
        if (isPtr(hm)) ((SetBanFn)HOME_MENU_SET_BAN)((void*)hm, ban ? 1 : 0, HOME_BAN_BIT);
    }

    void offMatch()
    {
        s_seen = 0;
        Online::setRumblePorts(false, 0, 0);
        if (s_inMatch) {
            *(volatile u32*)PPLUS_PAUSE_OFF = 0;
            banHomeMenu(false);
            s_inMatch = false;
        }
    }

    // The online match is a 2v2 party's pair room (SESSION's mode, the same on every machine).
    bool pairRoom()
    {
        return g_onlineCss && g_onlineMatchGame && PPOM::g_block.session.mode == PPOM::MODE_PAIR;
    }

#ifndef WII_NATIVE
    // Pokemon Stadium 2 without its transformations on Brawl Minus (bug report #1049), when the
    // rules have its hazards off (`hazardStages`: Minus's Ranked and 2v2 lists). Minus has no
    // hazard switch: it plays the disc's stage module (st_stadium.rel), which never reads the
    // stage select's hazard bit. The stage counts down to the next transformation in its
    // grTenganEvent at +0x1DC (stStadium::update, module text+0x27E0: once it has run out, and none
    // is under way, the next one starts); stopped (its state 0, as grTenganEvent::end leaves it) it
    // never runs out. The stage is in the memory the session rolls back, and the rules are the same
    // on every machine and in the replay. Minus's stage select (Project M's) only: P+'s Stadium
    // 2 reads the hazard bit itself. The big screen (the event at +0x6E8) goes on as before.
    static void freezeStadium()
    {
        static const int PS2 = 0x14;
        // g_stLoaderManager (sora_melee .bss+0x5910), its stage loader; the loader's module name
        // and Stage (stLoaderStage::entryEntity, text+0x23FB80), the Stage's srStageKind.
        static const u32 LOADER_MANAGER = 0x80B8A6D0, MANAGER_STAGE = 0x1C, LOADER_MODULE = 0x88,
                         LOADER_STAGE = 0xC4, STAGE_KIND = 0x44;
        static const u32 NEXT_CHANGE = 0x1DC, EVENT_LEFT = 0x0C, EVENT_STATE = 0xA4;
        const PPOM::Rules& ru = PPOM::g_block.session.rules;
        if (!ru.valid || PPOM::hazardsOn(ru, PS2) || Build::stageDesign() != Build::STAGES_PROJECT_M) return;
        const u32 mgr = *(u32*)LOADER_MANAGER;
        const u32 loader = isPtr(mgr) ? *(u32*)(mgr + MANAGER_STAGE) : 0;
        const u32 stage = isPtr(loader) ? *(u32*)(loader + LOADER_STAGE) : 0;
        const u32 module = isPtr(loader) ? *(u32*)(loader + LOADER_MODULE) : 0;
        if (!isPtr(stage) || *(int*)(stage + STAGE_KIND) != PS2 || !isPtr(module) ||
            strncmp((const char*)module, "st_stadium", 10) != 0) return;
        if (*(u32*)(stage + NEXT_CHANGE + EVENT_STATE) == 0) return;
        *(u32*)(stage + NEXT_CHANGE + EVENT_STATE) = 0;
        *(float*)(stage + NEXT_CHANGE + EVENT_LEFT) = 0.0f;
    }

#endif
#if defined(WII_STAGING) || defined(WII_PLAYER)
    // What the PC client reads at a loop top (GameplayRollback.cpp IsGameSet, SuddenDeathFollows, SceneShowsGameSet):
    // 1 the rule's game set, 2 a tie that goes on to sudden death, 4 the scene shows its game set.
    unsigned endFlags(bool beforeSuddenDeath, bool& timedOut)
    {
        timedOut = false;
        u8* manager = sceneManager();
        const u32 scene = manager ? *(u32*)(manager + 4) : 0;
        if (!isPtr(scene) || !Online::inScene("scMelee")) return 0;
        unsigned flags = *(u8*)(scene + 0xD8) & 0x80 ? 4 : 0;
        const u32 rule = *(u32*)(scene + 0x54);
        if (!isPtr(rule)) return flags;
        if (*(u8*)(rule + 0x74)) flags |= 1;
        const u32 mode = *(u32*)(rule + 0x44), info = *(u32*)(rule + 0xCC);
        if (!isPtr(mode) || !isPtr(info)) return flags;
        const u8 *m = (const u8*)mode, *r = (const u8*)info, kind = (m[8] >> 2) & 0x3F;
        if ((kind == 0 || kind == 1 || kind == 0xE || kind == 0x17 || kind == 0x18 || kind == 0x1C) && !m[0x14] &&
            (r[2] ? r[0x10] : r[0xF]) > 1) flags |= 2;
#ifdef WII_PLAYER
        // GameplaySession: at the very same loop top, including resimulation. A stock
        // timeout with a unique winner must not advance to the sudden-death stage.
        if (beforeSuddenDeath && (flags & 1)) {
            const u8* mm = gg(8);
            timedOut = mm && (mm[9] >> 5) == 1 && *(const s32*)(mm + 0x20) > 0 &&
                       *(const u32*)(rule + 0xE0) == 0;
            if (timedOut && (flags & 2) && wii::roomsCode::api && wii::roomsCode::api->timeoutDecided()) {
                *(u8*)(info + (r[2] ? 0x10 : 0x0F)) = 1;
                flags &= ~2u;
            }
        }
#endif
        return flags;
    }
#ifdef WII_PLAYER
    // A player has quit the match (GameplayRollback.cpp IsQuitRequested).
    bool quitAsked()
    {
        const u8* oi = operatorInfo();
        return oi && (oi[0x11B] & 0x30) != 0;
    }
#endif
    // The match is over: its result, from the state of this loop top.
    void reportEnd()
    {
        u32 entries=*(u32*)FT_ENTRIES, count=*(u32*)(FT_ENTRIES+4);
        unsigned seen=0, damage[2]={};
        int stocks[2]={};
        if(!clockMatch() && isPtr(entries) && count<=9) {
            for(unsigned k=0;k<count;++k) {
                u8* e=(u8*)(entries+k*0x244);
                u32 port=*(u32*)(e+0x58), owner=*(u32*)(e+0x28);
                if(port>1 || *(s32*)(e+4)==-1 || !isPtr(owner)) continue;
                u32 data=*(u32*)owner;
                if(!isPtr(data) || (seen & (1u<<port))) { seen=0; break; }
                stocks[port]=*(s32*)(data+0x34);
                damage[port]=*(u32*)(data+0x24);
                seen|=1u<<port;
            }
        }
        if(seen==3) wii::stagingResult(*(u32*)GAME_FRAME,PPOM::g_block.session.stageKind,
                                      stocks[0],stocks[1],damage[0],damage[1]);
        else wii::stagingResult(*(u32*)GAME_FRAME,PPOM::g_block.session.stageKind,0,0,0,0);   // on the clock: no stocks
    }
#endif
    // In a match (scMelee), every frame, also in resimulated frames: nothing here may depend on
    // anything that differs between the machines while the match runs under rollback. LOCAL's
    // `disconnected` only changes once Dolphin has ended the rollback session.
    // DEBUG cfg CFG_TEST_DISCONNECT (tests): act as if disconnected now, in any scMelee (also a
    // local Versus match); cleared when seen.
    void tickMatch()
    {
        PPOM::Debug& dbg = PPOM::g_block.debug;
        s_inMatch = true;
#if defined(WII_STAGING) || defined(WII_PLAYER)
        if(g_onlineCss && g_onlineMatchGame) {
#ifdef WII_PLAYER
            // A quit that ends the match for everyone (1v1, a room's set) ends it here, as the PC does; else this side
            // waited for inputs that no longer come. A game set: wii::matchEnd, at the loop top.
            if(PPOM::g_block.session.quitBy!=0) {
                if(!s_resultReported) {
                    s_resultReported=true;
                    wii::stagingResult(*(u32*)GAME_FRAME,PPOM::g_block.session.stageKind,0,0,0,0);
                }
            } else {
                s_resultReported=false;
                wii::stagingMatch(*(u32*)GAME_FRAME,gg(8),gg(0x1c));
            }
#else
            wii::stagingMatch(*(u32*)GAME_FRAME,gg(8),gg(0x1c));
#endif
        }
#endif
        // Rumble: only this player's port (its pad in the match), on their controller
        // (online.cpp, PADControlMotor / WPADControlMotor). It differs between the machines but
        // only reaches the controllers, never the game.
        const PPOM::Local& me = PPOM::g_block.local;
        const u8 mePort = OnlineMenu::nobodyPlaysHere() ? 0xFF : me.localPort;
        Online::setRumblePorts((g_onlineCss || s_offlineReplay) && g_onlineMatchGame, mePort < 4 ? s_portPad[mePort] : 0xFF,
                               me.lockPad);
#ifdef WII_PLAYER
        // On console PPOnline lives in Network. In local Versus the pause
        // and Game Set preloads of home_eng.pac need 0xd0260 bytes after
        // the 0x1d000 scratch block, but v41 only had 0x9ada0 free.
        // Use the same temporary HOME ban as online. offMatch clears it.
        banHomeMenu(true);
        if (g_onlineCss && g_onlineMatchGame) noPause();
#else
        if (g_onlineCss && g_onlineMatchGame) {
            banHomeMenu(true);
            noPause();
#ifndef WII_NATIVE
            freezeStadium();
#endif
        }
#endif
        if ((g_onlineCss && g_onlineMatchGame) || (dbg.cfg & PPOM::CFG_TEST_GONE)) tickPlayers();
        if (pairRoom()) TrainingRoom::pairSandbag(*(u32*)GAME_FRAME);
        // This player quit a 3-4 player match (pponline_pauseResult) and Dolphin has ended the
        // session for this machine (LOCAL, set only after the session ended): the match ends here
        // as the quit's own end does (no "GAME!", no contest), then the CSS. The others play on.
        if ((g_onlineCss || s_offlineReplay) && g_onlineMatchGame && PPOM::g_block.local.quitLeft) {
            u8* oi = operatorInfo();
            if (oi && !(oi[0x11B] & 0x40)) {
                oi[0x11B] |= 0x70;   // quit (0x30, as L+R+A+START) and stop now (0x40)
                dbg.scratch[10] |= 0x200000;
            }
            return;
        }
        // Unranked's quit (clientPause): once the session has ended on it (LOCAL, set only after
        // that, as for quitLeft), or after QUIT_MAX_FRAMES without, the match ends as the pause
        // screen's quit does (no "GAME!", no contest), then the CSS or the runback (afterMatch).
        if (g_onlineCss && g_onlineMatchGame && s_clientQuit) {
            u8* oi = operatorInfo();
            bool over = !sessionRuns();
            if (oi && !(oi[0x11B] & 0x40) && (over || ++s_clientQuitFrames >= QUIT_MAX_FRAMES)) {
                oi[0x11B] |= 0x70;
                dbg.scratch[10] |= 0x80000;
            }
            return;
        }
        bool test = (dbg.cfg & PPOM::CFG_TEST_DISCONNECT) != 0;
        if (test && s_discFrames >= DISC_END_FRAMES) s_discFrames = -1;   // a new test
        if (s_discFrames >= 0) return;   // counted in onFrameDrawn
        const PPOM::Local& lo = PPOM::g_block.local;
        if (!test) {
            if (!(g_onlineCss || s_offlineReplay) || !g_onlineMatchGame || !(lo.disconnected || lo.desynced)) return;
        }
        dbg.cfg &= ~(u32)PPOM::CFG_TEST_DISCONNECT;
        // Slippi (design 5.6): the error sound, DISCONNECTED in red at the top, the game ends as
        // an LRAS-type end (no "GAME!") after a 90-frame end screen, then the CSS (state 10,
        // afterMatch) without a results screen. A desync (Dolphin ended the session because the
        // machines' game states differ) ends the same way with DESYNC DETECTED, as Slippi's hard
        // desync does; the connection stays, so the CSS is ready for the next game.
        bool desync = !test && !lo.disconnected;
        // 2: that desync cancelled the Ranked set (its third): "Game cancelled" instead.
        bool cancelled = desync && lo.desynced == 2;
        s_discFrames = 0;
        playSE(3);
        MatchHud::show(true, desync, cancelled);
        dbg.scratch[10] |= desync ? 0x100000 : 0x10000;
        if (cancelled) dbg.scratch[10] |= 0x2000000;
    }

    // Every drawn frame (MatchHud's frame hook in gfApplication's loop): the 90-frame end screen,
    // then the LRAS-type end.
    void onFrameDrawn()
    {
        if (s_discFrames < 0 || s_discFrames >= DISC_END_FRAMES) return;
        if (!Online::inScene("scMelee")) { s_discFrames = DISC_END_FRAMES; return; }
        PPOM::Debug& dbg = PPOM::g_block.debug;
        if (++s_discFrames < DISC_END_FRAMES) return;
        u8* oi = operatorInfo();
        if (!oi) { dbg.lastError = 0xD15C; s_discFrames--; return; }   // try again next frame
        oi[0x11B] |= 0x70;   // quit (0x30, as L+R+A+START) and stop now (0x40)
        dbg.scratch[10] |= 0x20000;
    }

    bool disconnectShown() { return s_discFrames >= 0; }

    // ---- The pause screen's quit (L+R+A+START) in an online match ----
    // While the game is paused, the operator's process (text+0x256B70) asks the pause screen
    // for its result every frame (text+0x256EE4) and switches on it at text+0x256EF0: 2 resume,
    // 3 quit (sound 0x2052, flags |= 0x30), 4 the other quit (sound 0x13, flags |= 0x20); both
    // quits jump to the operator's end (text+0x25748C) in the same frame, and the match is torn
    // down 4 frames later (ftManager::removeEntry). The rollback session cannot confirm the quit
    // that fast: the other machine learns of it up to the prediction window plus the input delay
    // later and has to roll back across the teardown, which hangs it (docs/game-code.md).
    // So online the quit is only marked when it is chosen: the quit bits are set (Dolphin ends
    // the session MAX_ROLLBACK_FRAMES + 12 frames later, as after a game set) and its sound
    // plays, while the game stays paused and every other pause result is ignored. The operator's
    // own end runs once LOCAL says the session is over, or after QUIT_MAX_FRAMES with an older
    // Dolphin. The pending quit lives in the plugin's .bss, which the session rolls back.
    //
    // A match of 3-4 players: the quit takes only the player who paused out (the others play on).
    // The operator's +0x124 is that player's port (set when START paused the game, text+0x257124:
    // fn_80110310 finds the controller that pressed START and the player it belongs to; -1 none),
    // and the pause screen reads only that controller. The quit sets the port's bit in SESSION's
    // quitPorts and resumes the game on the same frame; the next frame's tickPlayers takes the
    // fighter out as a dropped player's. Everything is the rolled-back state, driven by the
    // quitter's own input, so every machine does it on the same frame. Only one player holds the
    // pause, so two players can never quit on the same frame; quits after one another are each
    // their own. Dolphin ends the quitter's session once the frame is final and tells the others
    // it left (GameplaySession.cpp, the local quit); the game then ends its match (tickMatch,
    // LOCAL.quitLeft). A quit that leaves one player or team in ends the game by Brawl's own game
    // set: the quitter is in quitStays too and stays in the session until the game set ends it.
    // A paused game whose pauser has left the match (dropped or quit) resumes at once: nobody
    // else could unpause it (Slippi's PreventPauseStranding).
    static const int PAUSE_END_QUIT = 0x100;   // asm: the quit's flags and end, without its sound
    static const int PAUSE_RESUME = 2;
    static const u32 OP_PAUSER = 0x124;
    static const u32 OP_PAUSE_PAD = 0x120;   // the controller whose START paused (fn_80110310)
    // P+'s salty runback: L+R+Y held with the quit (the Code Menu header's 0x804E000A, 0x0860).
    // Online the Code Menu's own runback is off (OnlineMenu::runbackOff): it reads this machine's
    // pads. Here the buttons are the pauser's in the game's pad status, the session's inputs, so
    // every machine sees the same.
    static const u32 RUNBACK_BUTTONS = 0x0860;
    // P+ reads them when the match scene ends, well after the quit, so offline Y may come a few
    // frames after L+R+A+START; online it had to be down on the quit's own frame, and a Y one
    // frame late was a plain quit (bug report #181, "Sometimes holding LRAY Start doesn't perform
    // a salty reset"). So the runback is also taken in the frames after the quit while the
    // session runs: Dolphin ends it END_AFTER_GAME_SET (MAX_ROLLBACK_FRAMES + 12 = 19) frames
    // after the quit and reads SESSION then, when every frame up to the quit's + 11 is final on
    // every machine (GameplaySession.cpp). 10 stays inside those.
    static const u16 RUNBACK_LATE_FRAMES = 10;

    // The game's pause-screen quit per controller type (gfPadType: GameCube, Classic Controller,
    // Wii Remote, Nunchuk), its table at 0x80408C28 that the pause screen's quit check
    // (0x800F0A2C) compares the pauser's buttons (gfPadStatus +0x4) with: L+R+A+START on a
    // GameCube or Classic Controller (0x1160), B+1+2+PLUS on a Wii Remote alone (0x1340), and
    // 1+B+Z+PLUS with a Nunchuk (0x11210), in the game's button bits.
    static const u32 QUIT_MASKS = 0x80408C28;
    static const u32 BTN_PLUS = 0x1000;     // START, a Wii Remote's and a Classic's +
    static const u32 BTN_MINUS = 0x80000;   // a Wii Remote's -
    static u32 quitButtons(u32 type)
    {
        return ((const u32*)QUIT_MASKS)[type < 4 ? type : 0];
    }
    // The runback's: L+R+Y on a GameCube or Classic Controller; a Wii Remote has no Y, so its
    // quit's buttons (but PLUS) and MINUS.
    static u32 runbackButtons(u32 type)
    {
        if (type != 2 && type != 3) return RUNBACK_BUTTONS;
        return (quitButtons(type) & ~BTN_PLUS) | BTN_MINUS;
    }
    // A pad's controller type (gfPadStatus +0x3C) in gfPadSystem's first pad array.
    static u32 padType(u32 ps, int pad)
    {
        return *(volatile u32*)(ps + 0x40 + 0x40 * pad + 0x3C);
    }

    typedef void (*PlaySEArgsFn)(void*, int, int, int, int, int);

    static void playQuitSound(int result)
    {
        void* snd = *(void**)0x805A01D0;   // g_sndSystem, as the game's own call
        if (snd) ((PlaySEArgsFn)0x800742b0)(snd, result == 3 ? 0x2052 : 0x13, 0x10000, 0, 0, -1);
    }

    // The players of this match (SESSION, the same on every machine for the whole match).
    static int matchPlayers()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        int n = 0;
        for (int p = 0; p < PPOM::SESSION_PLAYERS; p++) n += se.players[p].present ? 1 : 0;
        return n;
    }

    // A room's set is being played (2v2: one player's quit is the whole game's, docs/design/
    // room-rules.md; SESSION's RoomPlay is the same on every machine during the match).
    static bool roomSetPlaying()
    {
        const PPOM::RoomPlay& rp = PPOM::g_block.session.play;
        return rp.valid && rp.setOn && !(rp.setFlags & PPOM::SET_FINISHED);
    }

    // The pauser's buttons: gfPadSystem's first pad array (+0x44, 0x40 a pad, +0 the buttons
    // down), where the session's inputs arrive (and P+'s Code Menu reads); found live, the same
    // on both machines at the quit (START+Y+A+L+R 0x1960). The sys pads (+0x244) are empty then.
    static u32 pauserHeld(u8* op)
    {
        u32 ps = *(u32*)0x805A0040;
        s32 pad = *(s32*)(op + OP_PAUSE_PAD);
        if (!isPtr(ps) || pad < 0 || pad >= 8) return 0;
        return *(volatile u32*)(ps + 0x44 + 0x40 * pad);
    }

    // The pauser held their controller's runback buttons.
    static bool pauserRunback(u8* op)
    {
        u32 ps = *(u32*)0x805A0040;
        s32 pad = *(s32*)(op + OP_PAUSE_PAD);
        if (!isPtr(ps) || pad < 0 || pad >= 8) return false;
        const u32 want = runbackButtons(padType(ps, pad));
        return (pauserHeld(op) & want) == want;
    }

    extern "C" int pponline_pauseResult(int result, u8* op)
    {
        if (!g_onlineCss || !g_onlineMatchGame) return result;
        PPOM::Debug& dbg = PPOM::g_block.debug;
        s32 pauser = *(s32*)(op + OP_PAUSER);
        if (s_quitOp != op && matchPlayers() >= 3 && !roomSetPlaying() && pauser >= 0 && pauser < 4) {
            PPOM::Session& se = PPOM::g_block.session;
            u8 bit = (u8)(1u << pauser);
            if (se.gone[pauser] || (se.quitPorts & bit)) {
                dbg.scratch[10] |= 0x800000;
                return PAUSE_RESUME;
            }
            if (result != 3 && result != 4) return result;
            // The salty runback (L+R+Y held) outside a set restarts the match for everyone (the
            // user's, 2026-10-13): it takes the quit below, which ends the match for all and is
            // marked as a runback. Only while every player is still in: with one gone, the same
            // match cannot start again, and the runback is this player's own quit.
            bool allIn = se.quitPorts == 0;
            for (int p = 0; p < PPOM::SESSION_PLAYERS; p++) allIn = allIn && !(se.players[p].present && se.gone[p]);
            // A match on the clock has no game set before its time is up, so a quit that leaves
            // one player or team in ends the match for everyone, as a quit of two players does
            // (bug report #599: everyone had quit and the game ran its 5 minutes).
            const bool lastSide = sidesLeftWithout(bit) <= 1;
            if ((!allIn || !pauserRunback(op)) && !(lastSide && clockMatch())) {
                if (lastSide) se.quitStays |= bit;
                se.quitPorts |= bit;
                s_matchQuitPorts = se.quitPorts;
                playQuitSound(result);
                dbg.scratch[10] |= 0x400000;
                return PAUSE_RESUME;
            }
        }
        if (s_quitOp != op) {
            if (result != 3 && result != 4) return result;
            s_quitOp = op;
            s_quitKind = (u8)result;
            s_quitFrames = 0;
            op[0x11B] |= result == 3 ? 0x30 : 0x20;
            PPOM::Session& se = PPOM::g_block.session;
            se.quitBy = pauser >= 0 && pauser < 4 ? (u8)(pauser + 1) : 0;
            se.quitRunback = pauserRunback(op) ? 1 : 0;
            s_matchQuitBy = se.quitBy;
            s_matchQuitRunback = se.quitRunback;
            if (se.quitRunback) dbg.scratch[10] |= 0x1000000;
            playQuitSound(result);
            dbg.scratch[10] |= 0x40000;
            return 0;   // stay paused
        }
        ++s_quitFrames;
        if (sessionRuns()) {
            PPOM::Session& se = PPOM::g_block.session;
            if (!se.quitRunback && s_quitFrames <= RUNBACK_LATE_FRAMES && pauserRunback(op)) {
                se.quitRunback = s_matchQuitRunback = 1;   // L+R+Y a little after the quit
                dbg.scratch[10] |= 0x1000000;
            }
            if (s_quitFrames < QUIT_MAX_FRAMES) return 0;
        }
        int kind = s_quitKind;
        s_quitOp = NULL;
        dbg.scratch[10] |= 0x80000;
        return PAUSE_END_QUIT | kind;
    }

    // text+0x256EF0 (0x80961904) `cmpwi r3,3`, right after the call that returned the pause
    // screen's result in r3 (nothing else volatile is live; the function saved LR). Quit kinds
    // go to their flag writes, past the sound: kind 3 text+0x256F80, kind 4 text+0x256FB0.
    __attribute__((naked)) void hookPauseResult()
    {
        asm volatile(
            "mr 4, 30\n\t"
            "lis 12, pponline_pauseResult@ha\n\t"
            "addi 12, 12, pponline_pauseResult@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "cmpwi 3, 0x103\n\t"
            "bne 1f\n\t"
            "lis 12, 0x8096\n\t"
            "ori 12, 12, 0x1994\n\t"
            "mtctr 12\n\t"
            "bctr\n\t"
            "1:\n\t"
            "cmpwi 3, 0x104\n\t"
            "bne 2f\n\t"
            "lis 12, 0x8096\n\t"
            "ori 12, 12, 0x19C4\n\t"
            "mtctr 12\n\t"
            "bctr\n\t"
            "2:\n\t"
            "cmpwi 3, 3\n\t"
            "lis 12, 0x8096\n\t"
            "ori 12, 12, 0x1908\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

#ifndef WII_NATIVE   // (Brawl Minus alone)
    // ---- Colour clash on a build without Brawl's shades ----
    // A fighter's start draws its shade (gmPlayerInitData +0x0A) as its colour blend module's sub
    // colour: 0x80834138 gets it, 0x80834144 skips it for -1, vtable +0x48 sets it from the table
    // at [[r1+0x8A0]+0x48]. "Smash 4 Style Team Battles" (Brawl Minus 5.1.5) makes that skip
    // unconditional (its team glow has the colours), so two players with one character and costume
    // looked the same online. At 0x80834174, where the skip lands, r3 is still the shade: ours of
    // a match that is not a team battle is set as Brawl would. Nothing on a build that sets it.
    static const u32 SHADE_SKIP = 0x80834144;
    extern "C" __attribute__((used)) void pponline_tintClash(int shade, u8* accesser, u8* sp)
    {
        if ((*(const u32*)SHADE_SKIP >> 26) != 18 || shade <= 0 || shade > 3) return;
        if (!g_onlineCss || !g_onlineMatchGame || TrainingRoom::active() || PPOM::g_block.session.teams) return;
        u32* const colours = *(u32**)(*(u8**)(sp + 0x8A0) + 0x48);
        void* const blend = *(void**)(*(u8**)(accesser + 0xD8) + 0xAC);
        typedef void (*SetSubColorFn)(void* module, u32* rgba, int on);
        ((SetSubColorFn)(*(u32**)blend)[0x48 / 4])(blend, colours + shade, 1);
    }

    // sora_melee text+0x129760 (0x80834174) `lwz r3,0xD8(r29)`: the volatile registers are loaded
    // anew after it, and the function saved LR.
    __attribute__((naked)) void hookFighterShade()
    {
        asm volatile(
            "extsb 3, 3\n\t"
            "mr 4, 29\n\t"
            "mr 5, 1\n\t"
            "lis 12, pponline_tintClash@ha\n\t"
            "addi 12, 12, pponline_tintClash@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "lwz 3, 0xD8(29)\n\t"
            "lis 12, 0x8083\n\t"
            "ori 12, 12, 0x4178\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }
#endif

    // ---- No snapshot online ----
    // Z on the pause screen takes Brawl's snapshot (bug report #53, 2026-10-18: CISS#598
    // "screenshot crashes the game"). IfPhoto's update (DOL 0x800F157C) plays its sound, logs
    // "SE Snapshot if_photo.cpp", starts the photo (0x800F0954) and goes to state 2, which reads
    // the NAND album (/title/00010000/52534245/data/collect.vff) and encodes the picture. The
    // album and the file system are outside the rollback set: the machine that rolled back across
    // that frame never reached another frame, and its peer dropped it ("peer timed out"). Online
    // the snapshot never starts: the update goes on as if Z were not pressed (no sound, the pause
    // stays as it is). Only SESSION's mode and the match decide it, the same on every machine and
    // in every resimulated frame. The rest of the pause (its camera, L+R+A+START) is unchanged.
    extern "C" int pponline_noSnapshot()
    {
        if (!g_onlineCss || !g_onlineMatchGame) return 0;
        PPOM::g_block.debug.scratch[10] |= 0x20000000;   // tests: a snapshot was refused
        return 1;
    }

    // 0x800F16DC `cmpwi r30,0`, once IfPhoto has decided to take the snapshot (P+'s Pause.asm
    // hooks 0x800F1680, before it). Only r29/r30 (non-volatile) are live and the function saved
    // LR. A refusal goes to 0x800F1728, the path of a frame without the press.
    __attribute__((naked)) void hookSnapshot()
    {
        asm volatile(
            "lis 12, pponline_noSnapshot@ha\n\t"
            "addi 12, 12, pponline_noSnapshot@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "cmpwi 3, 0\n\t"
            "lis 12, 0x800F\n\t"
            "beq 1f\n\t"
            "ori 12, 12, 0x1728\n\t"
            "mtctr 12\n\t"
            "bctr\n\t"
            "1:\n\t"
            "cmpwi 30, 0\n\t"
            "ori 12, 12, 0x16E0\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // ---- Unranked: Slippi's client pause, without a pause ----
    // Slippi's Unranked never pauses (InitPause.asm ClientPause returns -1, "so the game doesn't
    // actually pause"); the user's, 2026-10-14: neither does ours, and nothing about the game
    // changes for a pause (Brawl's pause moves the camera, and screen KOs depend on the camera).
    // Every frame of an Unranked match, from the session's inputs in gfPadSystem's first pad
    // array (port p's input in its pad, s_portPad: the port's GameCube or Wii Remote pad, as the
    // session writes the slots), so every machine and every resimulation does the same:
    //  - any player holding their controller's quit buttons (the game's own, quitButtons:
    //    L+R+A+START on a GameCube or Classic Controller, B+1+2+PLUS on a Wii Remote alone,
    //    1+B+Z+PLUS with a Nunchuk) quits, as Slippi's LRAS in its client pause (no pause first).
    //    The operator's quit bits (0x30) are set without its stop: Dolphin ends the session on
    //    them as on the pause screen's quit (IsQuitRequested), with SESSION's quitBy and
    //    quitRunback (runbackButtons held too: P+'s salty runback, as on the pause screen), and
    //    the game plays on until then (MAX_ROLLBACK_FRAMES + 12 frames); tickMatch then ends
    //    the match.
    //  - a START press switches that port's quit hint (s_hintPorts; MatchHud draws the local
    //    player's), Slippi's client pause screen, drawn only, nothing in the game changes;
    //    with Pause Behavior: Hold, START held PPLUS_PAUSE_HOLD_FRAMES shows it, as P+'s Hold
    //    START pauses a room's match, and a START press hides it (s_holdHintPorts);
    //  - START is taken out of every pad the game reads, so nothing pauses.
    static const u32 BTN_START = 0x1000;
    static const u32 PAD_SYSTEM = 0x805A0040;

    static void clientPause()
    {
        PPOM::Session& se = PPOM::g_block.session;
        u32 ps = *(u32*)PAD_SYSTEM;
        if (!isPtr(ps)) return;
        u8* oi = operatorInfo();
        // Only while the session runs: its inputs are the same on every machine (neutral in the
        // countdown before it starts); after it ended, this machine's own controllers.
        bool live = PPOM::g_block.local.state == PPOM::LS_IN_MATCH;
        for (int p = 0; p < se.numPlayers && p < 4; p++) {
            if (!se.players[p].present) continue;
            const int padNo = s_portPad[p];
            const u32* pad = (const u32*)(ps + 0x44 + 0x40 * padNo);
            u32 held = pad[0];
            const u32 type = padType(ps, padNo);
            const u32 quit = quitButtons(type);
            const u32 runback = runbackButtons(type);
            u8 bit = (u8)(1u << p);
            // the press from the held buttons (this array's pressed words were never seen set)
            const bool start = (held & BTN_START) != 0;
            if (start && !(s_startPorts & bit)) {
                s_hintPorts ^= bit;
                // Hold: a press hides a shown hint; else it may become the hold that shows it.
                if (s_holdHintPorts & bit) s_holdHintPorts &= (u8)~bit;
                else s_holdArmed |= bit;
                s_startFrames[p] = 0;
            }
            if (start) {
                if (s_startFrames[p] < 0xFF) s_startFrames[p]++;
                if ((s_holdArmed & bit) && s_startFrames[p] >= PPLUS_PAUSE_HOLD_FRAMES) {
                    s_holdHintPorts |= bit;
                    s_holdArmed &= (u8)~bit;
                }
            } else {
                s_holdArmed &= (u8)~bit;
                s_startFrames[p] = 0;
            }
            s_startPorts = (u8)(start ? s_startPorts | bit : s_startPorts & ~bit);
            // The quitter's runback buttons a little after the quit (RUNBACK_LATE_FRAMES).
            if (live && s_clientQuit && se.quitBy == p + 1 && !se.quitRunback &&
                s_clientQuitFrames <= RUNBACK_LATE_FRAMES && (held & runback) == runback) {
                se.quitRunback = s_matchQuitRunback = 1;
                PPOM::g_block.debug.scratch[10] |= 0x1000000;
            }
            if (!live || s_clientQuit || !oi || (oi[0x11B] & 0x70) || (held & quit) != quit) continue;
            // 2v2: the quit takes only this player out, as the pause screen's quit of a 3-4 player
            // match (pponline_pauseResult): the others play the game out (docs/design/2v2.md).
            if (se.mode == PPOM::MODE_TWOS) {
                if (se.gone[p] || (se.quitPorts & bit)) continue;
                if (sidesLeftWithout(bit) <= 1) se.quitStays |= bit;
                se.quitPorts |= bit;
                s_matchQuitPorts = se.quitPorts;
                playQuitSound(3);
                PPOM::g_block.debug.scratch[10] |= 0x400000;
                continue;
            }
            oi[0x11B] |= 0x30;
            s_clientQuit = 1;
            s_clientQuitFrames = 0;
            se.quitBy = (u8)(p + 1);
            se.quitRunback = (held & runback) == runback ? 1 : 0;
            s_matchQuitBy = se.quitBy;
            s_matchQuitRunback = se.quitRunback;
            if (se.quitRunback) PPOM::g_block.debug.scratch[10] |= 0x1000000;
            playQuitSound(3);
            PPOM::g_block.debug.scratch[10] |= 0x40000;
        }
        // START out of the game's pads: the first array (+0x44) and the sys pads (+0x244), six
        // words each (current, current2, held, pressed, released, pressed2).
        for (u32 off = 0x44; off < 0x944; off += 0x40) {
            u32* f = (u32*)(ps + off);
            for (int i = 0; i < 6; i++) f[i] &= ~BTN_START;
        }
    }

    // ---- A 2v2 party's pair room (docs/design/2v2.md, "The pair room") ----
    // No pause and no quit hint (2026-11-03: no pause menu for either player, no L+R+A+START
    // prompt): either player holding START for PAIR_HOLD_START_FRAMES (the waiting
    // room's half second, OnlineMenu's ROOM_HOLD_START_FRAMES) ends the room for both, back on the
    // CSS and out of the queue (Dolphin ends the search with it). From the session's inputs in
    // gfPadSystem's first pad array, as clientPause reads them, so every machine and every
    // resimulation sees the same hold on the same frame: the quit is the client pause's (the
    // operator's quit bits, which end the session; tickMatch then ends the match). START is
    // taken out of every pad the game reads.
    static const u8 PAIR_HOLD_START_FRAMES = 30;

    static void pairHoldStart()
    {
        PPOM::Session& se = PPOM::g_block.session;
        u32 ps = *(u32*)PAD_SYSTEM;
        if (!isPtr(ps)) return;
        u8* oi = operatorInfo();
        bool live = PPOM::g_block.local.state == PPOM::LS_IN_MATCH;
        for (int p = 0; p < se.numPlayers && p < 4; p++) {
            if (!se.players[p].present) continue;
            const u32* pad = (const u32*)(ps + 0x44 + 0x40 * s_portPad[p]);
            const bool held = live && (pad[0] & BTN_START) != 0;
            s_pairStartFrames[p] = held ? (u8)(s_pairStartFrames[p] < 0xFF ? s_pairStartFrames[p] + 1 : 0xFF) : 0;
            if (!live || s_clientQuit || !oi || (oi[0x11B] & 0x70) || s_pairStartFrames[p] < PAIR_HOLD_START_FRAMES)
                continue;
            oi[0x11B] |= 0x30;
            s_clientQuit = 1;
            s_clientQuitFrames = 0;
            se.quitBy = (u8)(p + 1);
            se.quitRunback = 0;
            s_matchQuitBy = se.quitBy;
            s_matchQuitRunback = 0;
            playSE(2);   // the menus' back sound, as the waiting room's hold START
            PPOM::g_block.debug.scratch[10] |= 0x40000;
        }
        for (u32 off = 0x44; off < 0x944; off += 0x40) {
            u32* f = (u32*)(ps + off);
            for (int i = 0; i < 6; i++) f[i] &= ~BTN_START;
        }
    }

    // ---- No countdown in the pair room (2026-11-03: the 3..2..1.. countdown, removed from
    // this training room alone) ----
    // stOperatorReadyGo (scMelee's m_operatorReadyGo, scMelee+0x48, the task "OperatorGo";
    // sora_melee): a state byte at +0x40, 1 the countdown to start (it waits for its HUD, +0x74),
    // 3 the 3-2-1 (IfMngr's count, the announcer), 4 GO!, 5 over: isEnd (text+0x246AAC) is
    // `state == 5`. Its process (text+0x2466C0, the task's vtable slot 3) runs every match frame
    // (seen live in a Versus match: 1 at game frame 31, 3 at 34, 4 at GO, 214). Besides the HUD
    // and the sounds it starts the match: it tells the stage each step (the stage's vtable slot
    // 0x200: 1 as the countdown starts, 5 and 6 during it, 7 at GO), and at GO it starts each
    // player's loader (StLoaderPlayer at +0x58, 7 of them, vtable slot 0x94) and the fighters
    // (text+0x109318 with g_ftManager), which only then take their controllers.
    // Its start (state 1) also starts the match's song: it waits for the song to be ready (the BGM
    // operator at +0x74, StOperatorBgm: its state at +0x40 3, text+0x2423E4) and calls its start
    // (text+0x242404: +0x5C = 1), and the song plays a few frames later (its state 4).
    // In the pair room it does that and no more: the song as soon as it is ready (2026-11-03:
    // the first build without the countdown had no music; the scene
    // calls this every frame, also once it is over, so a song that is late to load still starts),
    // and GO's start-up without its HUD, announcer and GO! at game frame PAIR_GO_FRAME, once every
    // fighter exists (the last at frame 92), then it is over; until then it waits, silent. Each
    // machine's song is ready in its own time; only the sound waits for it, nothing of the match.
    // The players move from the session's start (frame 120: until then
    // every machine runs the same held inputs), and the screen is black until about then
    // (TrainingRoom::fadeForPairRoom). The operator is the match's rolled-back state, the frame
    // counter too, and SESSION's mode is the same on every machine: every machine and every
    // resimulation does the same.
    static const u32 READY_GO_STATE = 0x40, READY_GO_FLAGS = 0x54, READY_GO_LOADERS = 0x58;
    static const u8 READY_GO_OVER = 5;
    static const u8 READY_GO_FLAGS_DONE = 0x80 | 0x20 | 0x10;   // as the countdown leaves them
    static const u32 PAIR_GO_FRAME = 100;
    static const u32 FT_START = 0x80813D2C;     // sora_melee text+0x109318, with g_ftManager
    static const u32 STAGE_PTR = 0x80B8A428;    // sora_melee .bss+0x5668: the match's stage
    static const u32 READY_GO_BGM = 0x74;       // the match's StOperatorBgm
    static const u32 BGM_STATE = 0x40, BGM_STARTED = 0x5C;
    static const u8 BGM_READY = 3;              // the song is ready and waits for its start
    static const u32 BGM_START = 0x8094CE18;    // sora_melee text+0x242404, StOperatorBgm's start
    typedef void (*ReadyGoProcessFn)(u8* op);
    typedef void (*ObjFn)(u32 self);
    typedef void (*ObjIntFn)(u32 self, int code);
    static ReadyGoProcessFn s_readyGoProcess = NULL;

    static void pairGo(u8* op)
    {
        for (int k = 0; k < 7; k++) {
            u32 loader = *(u32*)(op + READY_GO_LOADERS + 4 * k);
            u32 vt = isPtr(loader) ? *(u32*)(loader + 0x3C) : 0;
            if (isPtr(vt) && isPtr(*(u32*)(vt + 0x94))) ((ObjFn)*(u32*)(vt + 0x94))(loader);
        }
        if (isPtr(*(u32*)FT_MANAGER)) ((ObjFn)FT_START)(*(u32*)FT_MANAGER);
        u32 stage = *(u32*)STAGE_PTR;
        u32 vt = isPtr(stage) ? *(u32*)(stage + 0x3C) : 0;
        if (isPtr(vt) && isPtr(*(u32*)(vt + 0x200))) {
            static const int STEPS[] = {1, 5, 6, 7};
            for (u32 i = 0; i < sizeof(STEPS) / sizeof(STEPS[0]); i++) ((ObjIntFn)*(u32*)(vt + 0x200))(stage, STEPS[i]);
        }
        op[READY_GO_FLAGS] |= READY_GO_FLAGS_DONE;
        op[READY_GO_STATE] = READY_GO_OVER;
    }

    // By how the match was set up, not by SESSION's mode now: a session that ended before
    // PAIR_GO_FRAME (bug report #1302) gave the rest to Brawl's own countdown, whose first step waits
    // for a song not started yet. Ours had started it, so GO never came, and a match ends only after
    // GO: both players stood in the room for good, without the Sandbag.
    static void hkReadyGoProcess(u8* op)
    {
        if (!s_pairMatch || !g_onlineCss || !g_onlineMatchGame) {
            s_readyGoProcess(op);
            return;
        }
        const u8 state = op[READY_GO_STATE];
        if (state == 0) return;
        u8* bgm = (u8*)*(u32*)(op + READY_GO_BGM);
        if (isPtr((u32)bgm) && bgm[BGM_STATE] == BGM_READY && !bgm[BGM_STARTED]) {
            ((ObjFn)BGM_START)((u32)bgm);
            PPOM::g_block.debug.scratch[5] |= 0x800000;   // tests: the pair room's song started
        }
        if (state >= READY_GO_OVER || *(u32*)GAME_FRAME < PAIR_GO_FRAME) return;
        pairGo(op);
        PPOM::g_block.debug.scratch[10] |= 0x80000000u;   // tests: the pair room went without its countdown
    }

    // MatchHud's banner: "2V2 - Searching with bob... - Hold START to cancel", as the waiting
    // room's (OnlineMenu's twosSearchStatus).
    bool pairRoomLine(u16* out, int max)
    {
        if (!pairRoom() || s_clientQuit || OnlineMenu::nobodyPlaysHere() || max < 64) return false;
        const PPOM::Session& se = PPOM::g_block.session;
        const u8 me = PPOM::g_block.local.localPort;
        int n = 0;
        const char* head = "2V2 - Searching with ";
        for (const char* c = head; *c; c++) out[n++] = (u8)*c;
        for (int p = 0; p < PPOM::SESSION_PLAYERS; p++) {
            if (p == me || !se.players[p].present) continue;
            for (int i = 0; i < PPOM::NAME_LEN && se.players[p].name[i] && n < max - 28; i++) {
                const u16 c = se.players[p].name[i];
                out[n++] = c < 0x20 || c == '%' ? (u16)' ' : c;   // nothing the renderer reads as a command
            }
            break;
        }
        const char* tail = "... - Hold START to cancel";
        for (const char* c = tail; *c && n < max - 1; c++) out[n++] = (u8)*c;
        out[n] = 0;
        return true;
    }

    u32 quitHintPad()
    {
        u8 me = PPOM::g_block.local.localPort;
        u32 ps = *(u32*)PAD_SYSTEM;
        return me < 4 && isPtr(ps) ? padType(ps, s_portPad[me]) : 0;
    }

    const char* quitHintText()
    {
        switch (quitHintPad()) {
        case 1: return "L+R+A+PLUS to quit";    // Classic Controller
        case 2: return "B+1+2+PLUS to quit";    // Wii Remote alone
        case 3: return "1+B+Z+PLUS to quit";    // Wii Remote and Nunchuk
        default: return "L+R+A+START to quit";
        }
    }

    // Only for a player of the match: a replay (also a spectated game and a rendered clip) or a
    // watched room game replays the recorder's START presses, and the hint is for the player.
    bool quitHintShown()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        u8 me = PPOM::g_block.local.localPort;
        const u8 hint = (PPOM::g_block.local.codes & PPOM::CODE_HOLD_TO_PAUSE) ? s_holdHintPorts : s_hintPorts;
        return g_onlineCss && g_onlineMatchGame && (se.mode == PPOM::MODE_UNRANKED || se.mode == PPOM::MODE_TWOS) &&
               !s_clientQuit && !(se.quitPorts & (1u << (me & 3))) &&
               !OnlineMenu::nobodyPlaysHere() && me < 4 && ((hint >> me) & 1);
    }

    // ---- Each player's own controls (the design's port values) ----
    // At the start of a match the game gives every player's controller its layout:
    // fn_801104C4(gmGlobalModeMelee*) calls ipPadConfig's setter fn_8004A2C8(g_PadConfig, player,
    // pad, layout) for players 0-3 at 0x80110550, with the layout of the player's name tag
    // (gmPlayerInitData+0x18) or the default layout. The layout is copied into g_PadConfig
    // (0x805B7480: GameCube pads 12 bytes each at pad * 0xC, Wii Remotes 0x21 bytes at 0x30), which
    // every frame's input goes through. Online, the match has no name tags (both machines build
    // the same records, online_match setupMatch), so here each port gets its player's layout
    // from SESSION instead, the same on both machines. Outside online matches only P+'s stick
    // actions change (below).
    typedef void (*PadConfigSetFn)(void* cfg, int player, int pad, const u8* layout);

    // P+'s C-stick options (Project+ CStick.asm, "[Project+] Custom C-stick options", HOOK @
    // $80048BB0 in the game's stick reading) give a stick's actions 0x0A-0x0C, Brawl's up, side and
    // down taunts, other uses: 0x0B "Charge" (smash attacks that charge) and 0x0C "Tilt". Every
    // game played from the netplay Dolphin has the same Brawl save, so the same name tags: a tag
    // set to Charge in P+ came to vBrawl, which has no such hook, and its C-stick stopped working
    // until the tag's controls were reset (bug report #612). Cobalt and REX Raturdays have the
    // hook. A build whose 0x80048BB0 is still Brawl's `cmpwi r26,0` gets a stick's Charge as
    // Smash (0x05) and Tilt as Attack (0x00, Brawl's own tilt stick), offline and online alike
    // (every machine of a match has the same build). The tag in the save is left as it is.
    static const u32 BRAWL_STICK_CHECK = 0x2C1A0000;   // cmpwi r26,0
    static const int LAYOUT_GC_CSTICK = 0x08;          // the tag's +0x1C
    static const int LAYOUT_CLASSIC_CSTICK = 0x29;     // the tag's +0x3D

    static u8 brawlStickAction(u8 v)
    {
        return v == 0x0B ? 0x05 : v == 0x0C ? 0x00 : v;
    }

    extern "C" void pponline_setPadConfig(void* cfg, int player, int pad, const u8* layout)
    {
        if (g_onlineCss && g_onlineMatchGame && player >= 0 && player < 4 && s_portHasLayout[player]) {
            layout = s_portLayout[player];
            PPOM::g_block.debug.scratch[13] |= 1u << player;   // tests: a player's layout applied
        }
        u8 brawlSticks[PPOM::LAYOUT_SIZE];
        if (layout && *(const volatile u32*)0x80048BB0 == BRAWL_STICK_CHECK) {
            memcpy(brawlSticks, layout, PPOM::LAYOUT_SIZE);
            brawlSticks[LAYOUT_GC_CSTICK] = brawlStickAction(brawlSticks[LAYOUT_GC_CSTICK]);
            brawlSticks[LAYOUT_CLASSIC_CSTICK] = brawlStickAction(brawlSticks[LAYOUT_CLASSIC_CSTICK]);
            layout = brawlSticks;
        }
        ((PadConfigSetFn)0x8004A2C8)(cfg, player, pad, layout);
    }

    // 0x80110550 `bl fn_8004A2C8` (DOL; nothing of P+'s codeset is near it). The call's arguments
    // are in r3-r6; the function saved LR in its prologue, so bctrl may clobber it.
    __attribute__((naked)) void hookPadConfigSet()
    {
        asm volatile(
            "lis 12, pponline_setPadConfig@ha\n\t"
            "addi 12, 12, pponline_setPadConfig@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "lis 12, 0x8011\n\t"
            "ori 12, 12, 0x0554\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // ---- This player's own rumble setting ----
    // When a match is set up (sora_scene, the Versus setup's loop over the four players, then
    // fn_80110410), fn_80110368(gmPlayerInitData*) gives a player its rumble bit (+0x1B, 0x40): a
    // human with a controller (+0x3E bit 0x80, controller number +0x3D = pad + 1) gets its name
    // tag's Rumble (+0x18 the tag; fn_8004D9A8: the tag's +0x0C == 1) or, with no tag, the save's
    // Rumble option of that pad (*(GameGlobal+0x24) + 0x820 + pad); the others none. Then
    // fn_80110410(gmGlobalModeMelee*) masks the motors of every pad whose player has it off
    // (gfPadSystem::maskMotor). (fn_8011058C, other modes', does both in one; an online match
    // never calls it.) Online the match has no name tags, so a player's rumble was the save's
    // option of their in-game port, not the Rumble of the tag they picked, which the waiting
    // room's fighter has (training_room.cpp): a player whose tag rumbles, or who plays P2 with
    // only port 1's option on, felt it only in the waiting room (Sarah's board, 2026-10-25). Now,
    // after the game's own pass, this player's port gets their own setting, as offline: the
    // lock-in's tag's Rumble, or with no tag the save's option of the pad they locked in with
    // (lockPad), and the mask follows from the bits as before. Only this machine's motors follow
    // from it (online.cpp routes nobody else's port to a controller); the bit already came from
    // each machine's own save, and the setup key does not compare it.
    typedef void (*PlayerRumbleFn)(u8* player);
    static PlayerRumbleFn s_origPlayerRumble = NULL;
    static const u32 PI_FLAGS_1B = 0x1B;       // gmPlayerInitData: bit 0x40 rumble
    static const u32 PI_RUMBLE_PAD = 0x3D;     // gmPlayerInitData: the controller number rumble uses (pad + 1)
    static const u32 PI_HAS_PAD = 0x3E;        // gmPlayerInitData: bit 0x80 a controller plays it
    static const u8 PI_RUMBLE = 0x40;

    static bool ownRumble()
    {
        const PPOM::Local& me = PPOM::g_block.local;
        // As the game reads them: the tag's byte is on when 1, the save's option of pad p is
        // +0x820 + p for any pad 0-7 (a Wii Remote's past the four ports', as offline).
        if (me.own.flags & PPOM::PV_TAG) return me.own.rumble == 1;
        u8* save = gg(0x24);
        return save && me.lockPad < 8 && save[0x820 + me.lockPad] != 0;
    }

    static void hkPlayerRumble(u8* pl)
    {
        s_origPlayerRumble(pl);
        const u8 me = PPOM::g_block.local.localPort;
        if (!pl || !g_onlineCss || !g_onlineMatchGame || TrainingRoom::active() ||
            OnlineMenu::nobodyPlaysHere() || me >= 4) return;
        u8* mm = gg(0x08);
        if (!mm || pl != mm + MM_PLAYERS + me * PLAYER_SIZE) return;
        if (pl[0x01] != 0 || !(pl[PI_HAS_PAD] & 0x80) || pl[PI_RUMBLE_PAD] == 0) return;
        pl[PI_FLAGS_1B] = (u8)((pl[PI_FLAGS_1B] & ~PI_RUMBLE) | (ownRumble() ? PI_RUMBLE : 0));
        PPOM::g_block.debug.scratch[13] |= 0x100u << me;   // tests: this player's rumble applied
    }

    // ---- sora_scene hooks (module hooks: the module is loaded after the plugins) ----
    // Each runs at the first instruction of a state of the decide function, where only its
    // non-volatile registers are live (r15 = the sequence, r17 = "loop again", r19 = the scene
    // manager). If our C function returns 1 it has set the next state: loop (r17 = 1, to the
    // loop test at text+0x37794 = 0x806F2CE8); 2: it has set the next state and a scene to run,
    // so leave the function (r17 = 0, as the states' own code does); 0: run the original
    // instruction and go on.
#define PPON_STATE_HOOK(name, cfunc, origInstr, backHi, backLo)            \
    __attribute__((naked)) void name()                                      \
    {                                                                       \
        asm volatile(                                                       \
            "mr 3, 15\n\t"                                                  \
            "lis 12, " #cfunc "@ha\n\t"                                     \
            "addi 12, 12, " #cfunc "@l\n\t"                                 \
            "mtctr 12\n\t"                                                  \
            "bctrl\n\t"                                                     \
            "cmpwi 3, 0\n\t"                                                \
            "beq 1f\n\t"                                                    \
            "li 17, 1\n\t"                                                  \
            "cmpwi 3, 2\n\t"                                                \
            "bne 2f\n\t"                                                    \
            "li 17, 0\n\t"                                                  \
            "2:\n\t"                                                        \
            "lis 12, 0x806F\n\t"                                            \
            "ori 12, 12, 0x2CE8\n\t"                                        \
            "mtctr 12\n\t"                                                  \
            "bctr\n\t"                                                      \
            "1:\n\t" origInstr "\n\t"                                       \
            "lis 12, " #backHi "\n\t"                                       \
            "ori 12, 12, " #backLo "\n\t"                                   \
            "mtctr 12\n\t"                                                  \
            "bctr\n\t");                                                    \
    }
}

extern "C" {
    int pponline_seqState3(u8* seq) { return OnlineMatch::onSelStage(seq); }
    int pponline_seqState4(u8* seq) { return OnlineMatch::afterSelStage(seq); }
    int pponline_seqState5(u8* seq) { return OnlineMatch::onSetup(seq); }
    int pponline_seqState10(u8* seq) { return OnlineMatch::afterMatch(seq); }
    int pponline_seqState13(u8* seq) { return OnlineMatch::afterResults(seq); }
}

namespace OnlineMatch {
    // state 3 at text+0x36F64 (0x806F24B8) `mr r3,r19`
    PPON_STATE_HOOK(hookState3, pponline_seqState3, "mr 3, 19", 0x806F, 0x24BC)
    // state 4 at text+0x36F8C (0x806F24E0) `lwz r0,0x284(r19)`
    PPON_STATE_HOOK(hookState4, pponline_seqState4, "lwz 0, 0x284(19)", 0x806F, 0x24E4)
    // state 5 at text+0x36FDC (0x806F2530) `lwz r3,0xE0(r26)`
    PPON_STATE_HOOK(hookState5, pponline_seqState5, "lwz 3, 0xE0(26)", 0x806F, 0x2534)
    // state 10 at text+0x37580 (0x806F2AD4) `lwz r0,0x284(r19)`
    PPON_STATE_HOOK(hookState10, pponline_seqState10, "lwz 0, 0x284(19)", 0x806F, 0x2AD8)
    // state 13 at text+0x376A8 (0x806F2BFC) `lwz r0,0x284(r19)` (its first instruction is a call)
    PPON_STATE_HOOK(hookState13, pponline_seqState13, "lwz 0, 0x284(19)", 0x806F, 0x2C00)

#if defined(WII_STAGING) || defined(WII_PLAYER)
    // Immediately after the call at 0x80949c18 the volatile registers
    // are dead. Replay the displaced load and continue into the original
    // P+ branch at 0x80949c20. The caller saves LR in its prologue.
    __attribute__((naked)) void stageFileHook() {
        asm volatile(
            "lwz 3, 0x40(30)\n\t"
            "lis 12, pponline_pinFile@ha\n\t"
            "addi 12, 12, pponline_pinFile@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "lwz 3, 0x40(30)\n\t"
            "lis 12, 0x8094\n\t"
            "ori 12, 12, 0x9c20\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }
    static void* (*s_stageConstructor)(void*,const char*,unsigned);
    static void* constructStage(void* self,const char* name,unsigned kind)
    {
        u8* mm=gg(0x08);
        if(mm && g_onlineCss && g_onlineMatchGame) wii::stagingStage(mm+8);
#ifdef WII_PLAYER
        else wii::offline::stage();
#endif
        return s_stageConstructor(self,name,kind);
    }
#endif
#ifdef WII_NATIVE
    // P+ 3.2.1. Returning from stage select or Game Set can ask the
    // sora_scene query about an absent object. It reads self+0x1c.
    // The caller tests the result against zero. Limit the empty result
    // to this online path and preserve all arguments on ordinary calls.
    extern "C" { void* boSceneQueryOriginal = nullptr; }
    __attribute__((naked)) static void sceneQuery()
    {
        asm volatile(
            "cmpwi 3,0\n\t"
            "bne 1f\n\t"
            "lis 12,g_onlineCss@ha\n\t"
            "lbz 12,g_onlineCss@l(12)\n\t"
            "cmpwi 12,0\n\t"
            "bne 2f\n\t"
            "1: lis 12,boSceneQueryOriginal@ha\n\t"
            "lwz 12,boSceneQueryOriginal@l(12)\n\t"
            "mtctr 12\n\t"
            "bctr\n\t"
            "2: blr\n\t");
    }
#endif
    void install(CoreApi* api)
    {
#ifdef WII_NATIVE
        api->syReplaceFuncRel(0x3e50, reinterpret_cast<void*>(sceneQuery),
                              &boSceneQueryOriginal, 1 /* SORA_SCENE */);
#endif
#if defined(WII_STAGING) || defined(WII_PLAYER)
        api->sySimpleHookRel(0x0023f208,reinterpret_cast<void*>(stageFileHook),27);
        api->syReplaceFuncRel(0x00238bdc,reinterpret_cast<void*>(constructStage),
                             (void**)&s_stageConstructor,27);
#endif
        api->syReplaceFuncRel(0x002466C0, reinterpret_cast<void*>(hkReadyGoProcess),
                              (void**)&s_readyGoProcess, 27 /* SORA_MELEE */);
        api->syReplaceFuncRel(0x001444C4, reinterpret_cast<void*>(hkFighterFiles),
                              (void**)&s_origFighterFiles, 27 /* SORA_MELEE */);
        RedFlash::install(api);
        FinalSmash::install(api);
        MeterHud::install(api);
        AttackGuard::install(api);
        MatchHud::install(api);
        TrainingRoom::install(api);
        api->sySimpleHookRel(0x00036F64, reinterpret_cast<void*>(hookState3), 1 /* SORA_SCENE */);
        api->sySimpleHookRel(0x00036F8C, reinterpret_cast<void*>(hookState4), 1);
        api->sySimpleHookRel(0x00036FDC, reinterpret_cast<void*>(hookState5), 1);
        api->sySimpleHookRel(0x00037580, reinterpret_cast<void*>(hookState10), 1);
        api->sySimpleHookRel(0x000376A8, reinterpret_cast<void*>(hookState13), 1);
        api->sySimpleHook(0x80110550, reinterpret_cast<void*>(hookPadConfigSet));
        api->syReplaceFunc(0x80110368, reinterpret_cast<void*>(hkPlayerRumble), (void**)&s_origPlayerRumble);
        api->syReplaceFunc(0x8005033C, reinterpret_cast<void*>(hkMatchPlayers), (void**)&s_origMatchPlayers);
        api->sySimpleHook(0x800F16DC, reinterpret_cast<void*>(hookSnapshot));
        api->sySimpleHookRel(0x00256EF0, reinterpret_cast<void*>(hookPauseResult), 27 /* SORA_MELEE */);
#ifndef WII_NATIVE
        api->sySimpleHookRel(0x00129760, reinterpret_cast<void*>(hookFighterShade), 27 /* SORA_MELEE */);
#endif
    }
}
