// Online menu flow (design 5.4), built only from Brawl/P+ screens and the game's message system.
//
//   main menu PLAY ONLINE  -> the ONLINE page at once (Brawl's connect dialogs are skipped,
//                             netmenu.cpp skipConnectWindow)
//   ONLINE page            WITH FRIENDS = DIRECT -> CSS
//                          WITH ANYONE  -> BASIC VERSUS = UNRANKED, TEAM BATTLE = TEAMS -> CSS
//   CSS (sqNetAnyOkiraku)  P+'s competitive rules; status in the CSS's own rule-line window;
//                          START = search (Unranked) or connect-code entry (Direct, Teams);
//                          Z or B = cancel / clear error; hold B (Brawl's own) = back to the
//                          ONLINE page, which sends CLEANUP_CONNECTION when the menu loads
//                          (Slippi OnMenuLoad.asm): the only way to disconnect (no hold Z)
#include <mu/mu_msg.h>
#include <string.h>

#include "variant.h"
#include "online.h"
#include "all_star.h"
#include "build.h"
#include "button_art.h"
#include "online_menu.h"
#include "training_room.h"
#include "ppom.h"
#ifdef WII_NATIVE
#include "wii/menu.h"
#endif
#include "netmenu.h"
#include "room_play.h"
#include "special_box.h"
#include "rules_pages.h"
#include "stage_switch.h"
#include "room_rules.h"
#include "rules_button.h"
#include "room_bar.h"
#include "rules_rebuild.h"
#include "word_buttons.h"
#include "labels.h"
#include "layout.h"
#include "random_filter.h"
#include "stage_legal.h"
#include "skins.h"

extern "C" {
    extern u8 g_onlineCss;
    extern u8 g_onlineReturnPage;
    extern u8 g_anyoneReturn;
    extern u8 g_onlineFriendsCursor;
    extern u8 g_cssPicHold;   // room_css.cpp showTeamAt
    int sprintf(char* buf, const char* fmt, ...);
}

extern "C" {
    // 1 while the player is locked in on the online CSS (searching, connecting, connected or an
    // error not yet cleared): the CSS hooks below then ignore A/B on the character.
    u8 g_onlineCssLock = 0;
    const u8* g_drawArea = NULL;
    // A team room's CSS (tickRoom): A on the local panel picks the next team (cssPanelClick
    // notes it in g_cssPanelTeam, tickRoom sends it).
    u8 g_cssTeamRoom = 0;
    u8 g_cssPanelTeam = 0;
    // TEAMS in the teams' costumes (tickRoom): the costume buttons go through the shades of the
    // team's colour only (cssCostume notes a press in g_cssTeamStep: 1 next, 0xFF back).
    u8 g_cssTeamColours = 0;
    u8 g_cssTeamStep = 0;
    // SKINS panels (cssCostumeTaken): the CSS slots of the other panels that show a skin.
#ifndef WII_NATIVE
    const u8* g_cssSkinPanels = PPOM::g_block.skins.panels;
#endif
    // Tests (harness, through PPOnlineMain.map): Ranked's ping check popup (tickPingPopup).
    struct PingPopupDebug {
        u32 shown;      // frames it was up
        u32 answers;    // GP_COMPLETE_STEP answers sent
        u8 cursor;      // 0 PLAY, 1 CANCEL
        u8 choice;      // the answer sent (PPOM::PingAnswer)
        u8 requeues;    // searches started again after a set ended in its ping check
        u8 drawn;       // match_hud.cpp drew it (low 8 bits of its count)
    };
    PingPopupDebug g_pingPopup;
    extern u8 g_onlineMatchGame;
    extern u8 g_onlinePickStage;
}

namespace OnlineMenu {

    enum Phase { PH_IDLE = 0, PH_SEARCHING = 1, PH_CONNECTING = 2, PH_CONNECTED = 3, PH_ERROR = 4 };

    struct State {
        int mode;               // PPOM::Mode, or -1 when not in the online flow
        int phase;
        char code[PPOM::CODE_LEN + 1];      // Direct/Teams: the code searched for
        bool codePreset;                    // Direct: `code` is the launcher's invite (LOCAL
                                            // directJoin): the first START searches it, no keypad
        char peerName[PPOM::NAME_LEN * 3 + 1];
        char peerCode[PPOM::CODE_LEN + 1];
        char error[128];
        char ownCode[PPOM::CODE_LEN + 1];   // this player's connect code (GET_ONLINE_STATUS)
        char ownName[RoomCss::NAME_SIZE];   // and display name (UTF-8, u16Name)
        int appState;                       // GET_ONLINE_STATUS state (-1 = no answer yet)
        u32 statusFrames;                   // frames since the menus last asked for it
        bool ownShown;                      // the own-code window is attached on this CSS
        bool roomBtnsShown;                 // the room's settings windows are attached
        char roomBtnPrinted[3][64];         // what they show
        s8 roomBtnHover;                    // the one the hand is on (-1 none)
        char ownPrinted[24];                // what that window shows
        char rankText[24];                  // Ranked: the rating (GET_RANK), "" until known
        u32 rankFrames;                     // Ranked: frames until GET_RANK is asked again
        u8 rankBadge;                       // Ranked: the rank badge beside it (rank_badge_art.h), 0 none
        PPOM::GameStep step;                // Ranked: the game setup step (GP_FETCH_STEP)
        char stepText[128];
        bool stepPending;
        u32 stepFrames;
        u32 stepSeq;                        // Ranked: seq of the last GP_FETCH_STEP sent
        u32 stepAnswered;                   // seq the step in `step` answers
        u32 stepFloor;                      // stepSeq the last time the game was off the CSS
        char status[128];
        bool statusRed;
        bool statusDirty;
        u32 lineColour;            // the CSS's rule line's own colour (RGBA; lineColourOf)
        char quitNotice[PPOM::NAME_LEN * 3 + 8];   // "<name> quit": the last game ended by a quit
        u32 quitNoticeFrames;               // frames left to show it on the CSS
        u8 quitNoticePort;                  // whose quit it is
        bool quitHold;                      // Ranked / a room's set: on the CSS after a quit until
                                            // every player pressed START (quitHolding)
        u32 startGuard;         // frames START presses are dropped after the keypad (see codeEntered)
        bool cssSeen;           // the online CSS was up last frame (holdBGuard)
        bool sssStartHeld;      // START is down since before the stage select opened (sssStartGuard)
        bool startOnLanding;    // START pressed while the coin flew to its place (startWithCoinUp)
        bool startDropHeld;     // the START that put the coin down is still held
        u32 roomLeaveFrames;    // frames on the CSS since the search started for the room
        u32 roomHoldStart;      // the waiting room: frames START has been held (hold START cancels)
        bool roomStartUp;       // START was up once in the room (the CSS's search press is not a hold)
        bool roomCancelHeld;    // the START held to cancel in the room is still down (the CSS drops it)
        u32 searchSeq;          // seq of the current FIND_OPPONENT (0 = no search)
        bool pollPending;       // a GET_MATCH_STATE (or the FIND_OPPONENT) awaits its answer
        u32 pollFrames;         // frames it has been waiting
        char lastScene[24];
        // the CSS rule-line message window, captured from its MuMsg::printIndex call
        MuMsg* cssMsg;
        u32 cssWindow;
        // the window's own vertical extent and line spacing (restored for one-line texts)
        bool haveWindow;
        float windowY1, windowY2, windowLineSpace;
        // the player's own settings, put back when the online flow ends (saveRules)
        bool haveSavedRules;
        bool roomStepSss;   // a room's set: on the stage select for GameSetup's steps
        u8 savedRule[0x88];
        u8 savedItemFrequency;
        u8 savedItemSwitch[8];
        u8 savedHazard;
        // Connected (the gameplay session's lobby, SESSION/LOCAL): the game this player is
        // locked in for (0 = not locked in; game 1 is locked in by the search itself).
        int lockedGame;
        // The stage of that lock-in: 0xFFFF none, PPOM::STAGE_PENDING the loser's (the stage
        // select comes once every player is locked in), else the stage picked there.
        u16 lockStage;
        u8 lockedStocks;   // the stock count the lock-in carries (stock control), 0 none
        // The current set's fallback for a lock-in with the coin up (e.g. finishing a stage pick).
        // The choice restored on entry belongs to the physical pad in LOCAL.cssPicks.
        int lastCss;
        int lastCostume;
        int lastSkinSlot;   // the panel's own CSS slot behind lastCostume (an extra slot: Skins)
        // The name tag on the player's panel (save tag index, -1 none), kept from one online
        // CSS to the next (every mode, every room) and given to each new one (prepareCss). Until
        // the player has been on an online CSS this boot it is the tag of the last lock-in of an
        // earlier boot, which Dolphin keeps (OnlineStatus lastTag, found by its name).
        int lastTag;
        bool tagChosen;     // lastTag is from this boot's CSS, not Dolphin's
        // The controller (0-7) that owns the panel or last pressed START: the lock-in carries it,
        // and the match plays the local player from that controller.
        u8 startPad;
        // The restored coin's alt, overridden by Z/R on the CSS's START. It carries through the
        // keypad confirmation to the lock-in.
        u8 startAlt;
        // Rooms (RoomEntry; MODE_TEAMS): how the room CSS was entered, and what Dolphin says.
        int roomEntry;
        bool roomCreateSent;
        bool roomPollPending;
        u32 roomPollFrames;
        u8 roomPhase;                       // RoomStatus.phase of the last answer
        bool roomError;
        char roomText[128];                 // the status line Dolphin gave (UTF-8)
        u8 roomTaken;                       // SLOT_TAKEN bits seen (sounds)
        bool roomSeen;                      // roomTaken is from this room's view
        bool roomReload;                    // a launcher join on an online CSS: build it again
        int roomKickPort;                   // the host holds A on this occupied slot (-1 none)
        int roomKickHeld;                   // for this many frames
        bool roomRHeld;                     // the host's R is down: TEAMS on its release (tickRoom)
        // A replay (PPOM v8, the playback Dolphin): this CSS plays the replays Dolphin puts in
        // SESSION, each one's match once (playbackPending), and takes no input.
        bool playback;
        bool playbackPending;
        // 2v2 (docs/design/2v2.md): why the last group ended ("bob left"), shown for
        // twosNoticeFrames; and what comes next: search again (twosRequeue) or the party's CSS
        // (twosToParty), done once the game is where it can.
        char twosNotice[PPOM::ERROR_LEN];
        u32 twosNoticeFrames;
        bool twosRequeue;
        bool twosToParty;
        // A 2v2 party's pair room (docs/design/2v2.md, "The pair room") has ended back to the CSS:
        // the answer to the match state asked then (pairBackSeq, and later) says whether the
        // search goes on (its match found, or searching again: back to the waiting room once on
        // the CSS, pairBackRoom) or is over (Dolphin ended it with the room).
        bool pairBack;
        u32 pairBackSeq;
        bool pairBackRoom;
        // A 2v2 party searching together whose partner's game plays the pair room: no waiting room
        // alone, the party's CSS waits for the pair room (pairWait, the frames it has waited since
        // both search) and then leaves straight for it once the screen is black (pairLeave).
        bool pairWait;
        u32 pairWaitFrames;
        bool pairLeave;
        u32 pairLeaveFrames;
        // Ranked's ping check (bug report #226; tickPingPopup): its popup is up (since pingFrames
        // frames), the cursor (0 PLAY, 1 CANCEL), the answer sent (PPOM::PingAnswer, 0 none),
        // the stick's last side, and A / B still held from it once it is gone (taken out until let
        // go). After a set ended in it: the line, shown for pingNoticeFrames, and the search to
        // start again by itself (pingRequeue).
        bool pingUp;
        u32 pingFrames;
        u8 pingCursor;
        u8 pingChoice;
        s8 pingStick;
        u32 pingButtons;    // the controllers' buttons last frame (the popup's own presses)
        char pingNotice[PPOM::ERROR_LEN];
        u32 pingNoticeFrames;
        bool pingRequeue;
        // The launcher's paired Play (LOCAL.directNumber QUEUE_PAIRED): a launcher search found the
        // opponent and mm holds the two for each other, so the next search of this CSS waits on it
        // (no waiting room), and Ranked's starts by itself once a character is placed.
        bool paired;
        // A search of several games (docs/design/game-switch.md §4.6; SEARCH_GAMES, asked once a
        // second on the Unranked / Ranked CSS): the launcher's list (gamesCount games, this one
        // included; 0 none, or a Dolphin before it), the player's "this game only" (gamesOnly),
        // their names; the games line's window (3, the room's ruleset line's) is attached.
        u8 gamesCount;
        u8 gamesOnly;
        u32 gamesFrames;
        char gamesOwn[32];
        char gamesNames[200];
        bool gamesShown;
        char gamesPrinted[256];
    };
    static State s;
    bool roomCss();
    // 2v2 (docs/design/2v2.md), below
    static bool twosParty();
    static void twosSearchStatus(char* buf);
    static void twosConnectedStatus(char* buf, int size);
    static void twosEnded(u8 kind, const char* text);
    static bool roomStockControl();
    static u8 s_headerPress = 0;   // the game's press on ITEM (0x19) / STAGE (0x1A) on a room's CSS
    // A press that sat the player out or in (START, A) does nothing more until it is let go: the
    // pad's pressed field can still have it on the next frame, when the room may already say
    // otherwise (with Dolphin answering at once, START played again and then readied).
    static u32 s_sitPressHeld = 0;
    void u16Name(char* out, const u16* in);   // a name from SESSION / Dolphin: UTF-8, NAME_SIZE

    static const u32 BTN_START = 0x1000;
    static const u32 BTN_Z = 0x0010;
    static const u32 BTN_B = 0x0200;
    static const int KICK_HOLD_DELAY = 0x30;         // a room host's hold A to remove a player (48 frames)
    static const u32 START_GUARD_FRAMES = 45;        // START ignored after a room code (codeEntered)
    static const int SE_BACK = 2, SE_ERROR = 3;      // Brawl menu sounds (cancel, buzzer)
    static const int SE_DECIDE_CSS = 1;              // (decide)
    static const int SE_FIXED_L = 0x13;              // the big confirm (START on the CSS, to the stage select)
    static const int LOCAL_PORT = 0;                 // the online CSS has one local player area

    // P+ resident module bases (see netmenu.cpp).
    static const u32 SEL_CHAR_TEXT = 0x806828C4;
    static const u32 SEL_CHAR_TEXT_END = 0x806A07F0;

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < MEM2_END); }

    // gfPadSystem (g_gfPadSystem 0x805A0040, BrawlHeaders gf_pad_system.h): gfPadStatus arrays
    // of 8 pads at +0x244 (debug = "sys", what getSysPadStatus returns), +0x444 (game), +0x644
    // (menu), and the merged pads at +0x844/+0x884/+0x8C4/+0x904. Button fields are the first
    // six words (current, current2, held, pressed, released, pressed2), START = 0x1000 (a Wii
    // Remote's and a Classic Controller's +). Pads 0-3 are the GameCube ports, 4-7 the Wii Remotes
    // (alone, with a Nunchuk or a Classic Controller), each in the game's own button bits.
    static u8* padSystem()
    {
        u32 p = *(u32*)0x805A0040;
        return isPtr(p) ? (u8*)p : NULL;
    }

    static const int PADS = PPOM::CSS_PADS;
    static u8 s_coinAlt[4];      // alt on each placed coin, released when the player picks again

    // Buttons of every controller, read before maskStart() below: `field` 0x8 = held,
    // 0xC = pressed this frame (the pad system's own trigger, as the menus use it, so a short
    // press is not lost when a game frame spans several pad reads).
    static u32 padButtons(u32 field)
    {
        u8* ps = padSystem();
        if (!ps) return 0;
        u32 b = 0;
        for (int p = 0; p < PADS; p++) {
            b |= *(volatile u32*)(ps + 0x244 + 0x40 * p + field);
        }
        return b;
    }

    // The alternate-stage buttons as P+'s ASL Helper (LegacyTE/ASLHelper.asm, its hook at
    // 0x800B99FC) keeps them offline for the stage loader, from the same pad words (+0x0, the
    // current buttons): every GameCube port's as they are, and a Wii Remote's as the helper maps
    // them (ZL / ZR dropped; with none of its own buttons, a Classic Controller's as GameCube ones;
    // B with Left / Up / Right / Down: L / R / Z / X; C: X; A: R; Classic +: START; -: X, with +: Y).
    // Without A, the button that makes the pick (no stage file has an alternate on it), and in
    // PPOM::ASL_HIGH and the byte below 0x80 (ppom.h aslWord).
    static u16 aslHeld()
    {
        u8* ps = padSystem();
        if (!ps) return 0;
        u32 out = 0;
        for (int p = 0; p < PADS; p++) {
            u32 b = *(volatile u32*)(ps + 0x244 + 0x40 * p);
            if (p >= 4) {
                b &= 0xFFFF3FFFu;
                if (b & 0xFFFF0000u) {
                    u32 m = 0;
                    if ((b & 0x400000u) && (b & 0xFu)) {
                        if (b & 1) m |= 0x40;
                        if (b & 8) m |= 0x20;
                        if (b & 2) m |= 0x10;
                        if (b & 4) m |= 0x400;
                    }
                    if (b & 0x40000u) m |= 0x400;
                    if (b & 0x200000u) m |= 0x20;
                    if (b & 0x100000u) m |= 0x1000;
                    if (b & 0x80000u) m |= (b & 0x1000u) ? 0x800 : 0x400;
                    b = m;
                }
            }
            out |= b;
        }
        return (u16)(out & ((PPOM::ASL_HIGH << 8) | 0x7F) & ~0x100u);   // (A: 0x100)
    }

    // Buttons held from before: each controller's own, each until that controller lets it go. Never
    // "until no controller holds anything": a second controller plugged in with a trigger or button
    // that reads as held kept START dead on the online CSS until the adapter was unplugged (bug
    // report #1134).
    struct HeldBefore {
        u32 pads[PADS];

        void arm(u32 mask)
        {
            for (int p = 0; p < PADS; p++) pads[p] = mask;
        }
        void tick()
        {
            u8* ps = padSystem();
            if (!ps) return;
            for (int p = 0; p < PADS; p++) {
                const volatile u32* f = (const volatile u32*)(ps + 0x244 + 0x40 * p);
                pads[p] &= f[0] | f[2] | f[3];
            }
        }
    };
    static HeldBefore s_heldPress;   // no press of these counts for the plugin (heldPresses)
    static HeldBefore s_heldB;       // taken out of the pads (holdBGuard)
    static HeldBefore s_heldPing;    // A and B still down as the ping popup closed: taken out too

    // This frame's presses of every controller, without what each holds from before.
    static u32 heldPresses()
    {
        s_heldPress.tick();
        u8* ps = padSystem();
        if (!ps) return 0;
        u32 b = 0;
        for (int p = 0; p < PADS; p++) {
            b |= *(volatile u32*)(ps + 0x244 + 0x40 * p + 0xC) & ~s_heldPress.pads[p];
        }
        return b;
    }

    // The lowest pad whose pressed field (0xC) has `mask` this frame (GameCube ports first, then
    // the Wii Remotes), -1 none. A press heldPresses leaves out is none here either.
    static int pressedPort(u32 mask)
    {
        u8* ps = padSystem();
        if (!ps) return -1;
        for (int p = 0; p < PADS; p++) {
            if (*(volatile u32*)(ps + 0x244 + 0x40 * p + 0xC) & mask & ~s_heldPress.pads[p]) return p;
        }
        return -1;
    }

    // On the online CSS, START belongs to us (Slippi: lock in / search / enter code, and
    // Confirm in the code keypad). Brawl's own CSS would also act on it ("READY TO FIGHT" ->
    // leave for the stage select), so it is removed from every pad status the game reads this
    // frame. Called right after gfPadSystem::updateSystem, before any scene code runs.
    static void maskButtons(u32 mask)
    {
        u8* ps = padSystem();
        if (!ps) return;
        for (u32 off = 0x244; off < 0x944; off += 0x40) {
            u32* f = (u32*)(ps + off);
            for (int i = 0; i < 6; i++) f[i] &= ~mask;
        }
    }
    static void maskStart() { maskButtons(BTN_START); }

    // Takes what `held` still has out of the pad statuses of the controller that holds it, and out
    // of the merged pads (+0x844 on).
    static void maskHeld(HeldBefore& held)
    {
        u8* ps = padSystem();
        if (!ps) return;
        held.tick();
        u32 all = 0;
        for (int p = 0; p < PADS; p++) {
            const u32 mask = held.pads[p];
            if (!mask) continue;
            all |= mask;
            for (u32 off = 0x244; off < 0x844; off += 0x200) {
                u32* f = (u32*)(ps + off + 0x40 * p);
                for (int i = 0; i < 6; i++) f[i] &= ~mask;
            }
        }
        if (!all) return;
        for (u32 off = 0x844; off < 0x944; off += 0x40) {
            u32* f = (u32*)(ps + off);
            for (int i = 0; i < 6; i++) f[i] &= ~all;
        }
    }

    // Holding B on the CSS is Brawl's own way out (the hand's counter, see cssBPressed): back to
    // the ONLINE page, which leaves a set or a room. A B still held from the scene before must not
    // count: a ranked stage select takes B out (it never leaves before the steps are done), and
    // a player who held it there while the opponent picked was on the CSS with B held when the
    // stage select left by itself, and the counter took them out of the set (harness, 2026-10-12).
    // So a B down when the online CSS comes up is taken out of its controller's pads until it is
    // released; a new hold leaves as before.
    static void holdBGuard()
    {
        if (!s.cssSeen) {
            s.cssSeen = true;
            s_heldB.arm(BTN_B);
        }
        maskHeld(s_heldB);
    }

    // The same for START on the online stage select, where it is a random stage: the CSS takes it
    // out of the pads (maskStart), so the START that locked the last player in, still down when the
    // stage select opens, was a new press there, and picked. Brawl Minus's opens soon enough for a
    // tap of 8 frames. Until it is let go it is taken out of every pad: true meanwhile.
    static bool sssStartGuard()
    {
        if (!(padButtons(0x0) & BTN_START)) s.sssStartHeld = false;
        return s.sssStartHeld;
    }

    // Takes `mask` out of this frame's presses only (pressed, pressed2), so a press the plugin
    // has used does nothing else, while the held bits (Brawl's hold-B-to-leave counter) stay.
    static void maskPressed(u32 mask)
    {
        u8* ps = padSystem();
        if (!ps) return;
        for (u32 off = 0x244; off < 0x944; off += 0x40) {
            u32* f = (u32*)(ps + off);
            f[3] &= ~mask;
            f[5] &= ~mask;
        }
    }

    // Adds `mask` to this frame's presses (pressed, pressed2) of one controller (its pad 0-7), in
    // each of its pad statuses (sys, game, menu), as if it had been pressed there.
    static void addPressed(int port, u32 mask)
    {
        u8* ps = padSystem();
        if (!ps || port < 0 || port >= PADS) return;
        for (u32 off = 0x244; off < 0x844; off += 0x200) {
            u32* f = (u32*)(ps + off + 0x40 * port);
            f[3] |= mask;
            f[5] |= mask;
        }
    }

    // P+'s Code Menu opens with L + R + D-pad Down on the CSS, the stage select and in a match.
    // It holds settings that change the match (Special Modes, per-player codes incl. a character
    // switch to Giga Bowser / Wario-Man, Debug Mode...), none of which is the player's choice
    // online. Its control code (P+ "Control Code Menu", a hook at 0x80029574, the end of
    // gfPadSystem::updateLow on the pad thread) reads the pads itself and opens the menu in the
    // same pass: state word 0x804E0034 = 4, the menus' freeze flag 0x805B8A08 = 1 (its old value
    // kept at 0x804E006C), 0x805B6DF8 kept at 0x804E0074. Online its activation is OFF
    // (codeMenuOff), so it does not open. Should one open anyway, anywhere in the online flow
    // (CSS, stage select, match), it is closed again on the main loop's next tick, the way its B
    // closes it (found live: the freeze flag and 0x805B6DF8 put back, 0x804E0074 cleared,
    // state 0). (A Code Menu opened offline keeps its settings; docs/game-code.md §6.)
    static void blockCodeMenu()
    {
        volatile u32* state = (volatile u32*)0x804E0034;
        if (*state != 4) return;
        *(volatile u32*)0x805B8A08 = *(volatile u32*)0x804E006C;
        u32 kept = *(volatile u32*)0x804E0074;
        if (kept) *(volatile u32*)0x805B6DF8 = kept;
        *(volatile u32*)0x804E0074 = 0;
        *state = 0;
        PPOM::g_block.debug.scratch[15] += 0x1000000u;   // tests: Code Menu opens refused
    }

    static bool startsWith(const char* s, const char* prefix)
    {
        while (*prefix) {
            if (*s++ != *prefix++) return false;
        }
        return true;
    }
    static void playSE(int id)
    {
        typedef void (*PlaySEFn)(void*, int, int, int, int, int);
        void* snd = *(void**)0x805A01D0;   // g_sndSystem
        if (snd) ((PlaySEFn)0x800742b0)(snd, id, -1, 0, 0, -1);
    }
    // A paired Play (a game switch's, docs/design/game-switch.md §4.8; a launcher search's) plays the
    // big confirm sound as the game takes it, at its menus: the engine hands a switch's at once after
    // the switch, and its card's picture slams then. The game's own sound, from its own card, over
    // the start of its own music.
    static void pairedChime()
    {
        if (s.paired) playSE(SE_FIXED_L);
    }

    // ----------------------------------------------------------------------------------------
    // CSS objects

    static u8* cssTask()
    {
        u32 mgr = *(u32*)0x805A0060;
        if (!isPtr(mgr)) return NULL;
        u32 scene = *(u32*)(mgr + 4);
        if (!isPtr(scene)) return NULL;
        u32 task = *(u32*)(scene + 0x400);
        return isPtr(task) ? (u8*)task : NULL;
    }

    // muSelCharPlayerArea+0x1B8: the character on the player's coin, 0x28 = none; +0x1BC its
    // colour number. 0x29 is Random.
    static u8* playerArea()
    {
        u8* task = cssTask();
        if (!task) return NULL;
        u32 area = *(u32*)(task + 0x44 + 4 * LOCAL_PORT);
        return isPtr(area) ? (u8*)area : NULL;
    }

    // The character only once the coin is put down: with the coin in the hand (+0x1F8) or flying
    // to its place (+0x1F9), +0x1B8 is the portrait the hand is over, and START readied the player
    // with whatever the hand was passing (the user's, 2026-10-18).
    extern "C" const u8* g_drawArea;      // the local panel while it shows a random filter's draw (showDraw)
    static int s_drawCostume = 0;         // RANDOM's colour number, back on the panel after it
    static bool s_drawLocked = false;     // the lock-in is a random filter's draw (lockIn)
    static int placedChar(const u8* area)
    {
        if (!area) return -1;
        if (area[0x1F8] || area[0x1F9]) return -1;
        if (area == g_drawArea) return Build::CSS_RANDOM;
        int c = *(const int*)(area + 0x1B8);
        return (c >= 0 && c < Build::CSS_IDS && c != Build::CSS_NONE) ? c : -1;
    }

    // REX's and Raturdays' L-loads (Build::subSlotCss): L on the character select steps the panel
    // through its slot's sub-slots (Metal Mario on Mario, Dark Pit on Pit...), +0x1F0, and the game
    // plays that one. A placed coin's character is the sub-slot's own CSS id, unless that is a
    // banned form (Super Sonic, Giga Bowser...: Build::bannedForm), which is played as the slot's
    // own character, as P+'s hold-shield forms are (bug report #546: no L-load was ever played
    // online, the lock-in took the slot). On Brawl's own character select (vBrawl) Zelda's and
    // Pokémon Trainer's cards pick the form likewise: Sheik, or the Pokémon the Trainer starts
    // with (Build::cardForm; bug report #556: Sheik was played as Zelda).
    static int placedForm(const u8* area)
    {
        int css = placedChar(area);
        if (css < 0) return css;
        int form = Build::subSlotCss(css, *(const int*)(area + 0x1F0));
        if (form != css && Build::playableCharKind(Build::charKindOf(form))) return form;
        // Combo Mode's extra fighters on RANDOM (Olimar, Ven, Greninja: Build::randomExtraForm).
        form = Build::randomExtraForm(area, css);
        if (form != css) return form;
        return Build::cardForm(area, css);
    }

    static int selectedChar() { return placedForm(playerArea()); }

    // P+'s "Hold Z for AltZ Characters, R/C for AltR Characters" (LegacyTE/AltCostume.asm, hook
    // 0x8068478C) reads the buttons of the player's controller when its CSS is left: Z AltZ, else R
    // AltR; a Nunchuk Z / C; a Wii Remote alone none. The online CSS never leaves that way (P+'s
    // flags are written by the match setup from SESSION, online_match.cpp), so the buttons are read
    // here, on the START that locks in, from that controller (gfPadStatus +0x0, the fresh read P+
    // uses), with its controller type (P+ takes the player area's, +0x1E0, the same gfPadType;
    // the online CSS's area is the panel's, so the pad's own, +0x3C: 2 Wii Remote, 3 Nunchuk,
    // else GameCube / Classic).
    static u8 altHeld(int port)
    {
        u8* ps = padSystem();
        if (!ps || port < 0 || port >= PADS) return 0;
        u32 b = *(volatile u32*)(ps + 0x244 + 0x40 * port);
        int type = *(volatile int*)(ps + 0x244 + 0x40 * port + 0x3C);
        if (type == 2) return 0;
        if (b & 0x10) return PPOM::COSTUME_ALT_Z;
        if (b & (type == 3 ? 0x400u : 0x20u)) return PPOM::COSTUME_ALT_R;
        return 0;
    }

    static int selectedCostume()
    {
        u8* area = playerArea();
        if (!area) return 0;
        int c = *(int*)(area + 0x1BC);
        return (c >= 0 && c < 0x20) ? c : 0;
    }

    // The panel's costume as a lock-in carries it: an extra CSS slot of the skin library (SKINS'
    // map) as the stock slot it stands in for, its skin noted for Skins::takeOwn.
    static int lockCostume(u8 kind)
    {
        u8* area = playerArea();
        return Skins::lockCostume(kind, area ? *(int*)(area + 0x1BC) : -1);
    }

    static int panelPad(const u8* area);

    // The gmCharacterKind of a CSS id (the build's table, through the game's own conversion);
    // Random is drawn here, so that the lock-in Dolphin sends is a real character, as Slippi
    // resolves random before it sends its selections. The draw is from this controller's random
    // filter when set, else from what the build's own RANDOM draws from (Build::randomPool), not
    // from a list of P+'s: a mod's characters are in it.
    // Pokémon Trainer's slot with no Pokémon picked on its card (Brawl's own character select)
    // is the Pokémon the panel drew, as the game plays it (Build::trainerPokemon).
    static int resolveCss(int css)
    {
        if (css != Build::CSS_RANDOM) return Build::trainerPokemon(playerArea(), css);
        int pad = panelPad(playerArea());
        return RandomFilter::roll(pad >= 0 ? pad : (int)s.startPad);
    }
    static u8 charKindOf(int css)
    {
        return Build::charKindOf(css);
    }
    // The character a placed coin shows the others before the lock-in (a room's, a 2v2 lobby's).
    static u8 previewKind(int coin)
    {
        return charKindOf(coin == Build::CSS_RANDOM ? 0x00 : Build::trainerPokemon(playerArea(), coin));
    }

    // The hold-shield slots of Bowser and Wario (P+ 0x38 and 0x36; docs/brawl-memory-map.md):
    // Giga Bowser and Wario-Man are not played online in any mode; they lock in as Bowser and
    // Wario. By the slot's character, whatever slot a build gives them. P+'s 0x37 (solo Popo)
    // stays.
    static int plainCss(int css)
    {
        if (css < 0 || css >= Build::CSS_IDS || css == Build::CSS_NONE || css == Build::CSS_RANDOM) return css;
        int kind = charKindOf(css);
        int plain = kind == Build::KIND_WARIOMAN ? Build::cssOfKind(Build::KIND_WARIO) :
                    kind == Build::KIND_GIGA_BOWSER ? Build::cssOfKind(Build::KIND_BOWSER) : css;
        return plain >= 0 ? plain : css;
    }

    // SESSION's characters come from the other player's machine. Only what this build's character
    // select could lock in reaches the match setup (Build::playableCharKind: a slot of the build's
    // table has it, P+'s solo Popo and a mod's own characters included; never a Final Smash form).
    bool selectableCharKind(int kind)
    {
        return Build::playableCharKind(kind);
    }

    // The character to lock in: the one on the coin, else (connected, back from a match or
    // the stage select) the last one locked in. A room is never PH_CONNECTED: there it is the
    // room's lock-in the loser's stage pick completes (staging, 2026-10-10: back from the stage
    // select the CSS has no coin placed yet, the lock-in with the pick found no character, the
    // pick was dropped and the stage select opened again, over and over).
    static bool roomLockedForNext();
    static bool resumeStep();
    static int lockChar()
    {
        // A desynced game played again: the character of that game, whatever the CSS shows.
        if (resumeStep() && s.lastCss >= 0) return plainCss(s.lastCss);
        int c = selectedChar();
        if (c >= 0) return plainCss(c);
        return s.phase == PH_CONNECTED || (roomCss() && roomLockedForNext()) ? plainCss(s.lastCss) : -1;
    }

    // ----------------------------------------------------------------------------------------
    // Name tags and their controls (the design's port values, 5.1). The player picks a tag on the
    // CSS's own name button (muSelCharPlayerArea+0x1C8: the save's tag index, -1 none); its
    // controls go with the lock-in, and the match applies them to this player's port on both
    // machines (online_match.cpp).

    static const int TAG_SLOTS = 120;     // the save's tag records (0x78 = "no tag")
    static const u32 TAG_SIZE = 0x124;
    static const u32 TAG_NAME = 0xE0;     // the name in a record, after its play records

    static u8* tagRecord(int index)
    {
        if (index < 0 || index >= TAG_SLOTS) return NULL;
        u32 gg = *(u32*)0x805A00E0;    // g_GameGlobal
        if (!isPtr(gg)) return NULL;
        u32 rec = *(u32*)(gg + 0x28);  // the save's name records
        if (!isPtr(rec)) return NULL;
        u8* t = (u8*)(rec + TAG_NAME + index * TAG_SIZE);
        return *(u16*)t ? t : NULL;    // an empty name is an unused slot
    }

    static int selectedTag()
    {
        u8* area = playerArea();
        if (!area) return -1;
        int t = *(int*)(area + 0x1C8);
        return tagRecord(t) ? t : -1;
    }

    // The save's tag with this name (the first, as the tag list shows them), -1 none.
    static int findTag(const u16* name)
    {
        if (!name[0]) return -1;
        for (int i = 0; i < TAG_SLOTS; i++) {
            const u16* t = (const u16*)tagRecord(i);
            if (!t) continue;
            int k = 0;
            while (k < PPOM::TAG_CHARS && t[k] == name[k] && name[k]) k++;
            if (k == PPOM::TAG_CHARS || (!t[k] && !name[k])) return i;
        }
        return -1;
    }

    // The tag's name as the plate prints it (as u16Name), "" for none.
    static void tagName(int tag, char* out)
    {
        u16 name[PPOM::TAG_CHARS + 1];
        const u16* t = (const u16*)tagRecord(tag);
        for (int i = 0; i < PPOM::TAG_CHARS; i++) name[i] = t ? t[i] : 0;
        name[PPOM::TAG_CHARS] = 0;
        u16Name(out, name);
    }

    static void noteOwnSlotColour();   // P+'s slot colours (below, with the Code Menu)
    static u8 lockSlotColour();
    static void cssSlotColours();
    static void followLocalSlot(u32 pressed);
    static void rememberPanel(u8* area, int slot, int alt = -1);

    static void portValuesOf(int tag, PPOM::PortValues* pv)
    {
        memset(pv, 0, sizeof(*pv));
        u8* t = tagRecord(tag);
        if (!t) return;
        pv->flags = PPOM::PV_TAG;
        pv->rumble = t[0x0C];
        for (int i = 0; i < PPOM::TAG_CHARS; i++) pv->tag[i] = ((u16*)t)[i];
        memcpy(pv->layout, t + 0x14, PPOM::LAYOUT_SIZE);
    }

    // All-Star (the room's OTHER row 2): the player's roster as P+'s CSS keeps it for their panel
    // (AllStarVs.asm: 0x80588000 + 0xA0 * port, 3-byte entries up to an 0xCC; its CSS twin
    // 0x80588300 + 0x70 * port has the CSS ids), each placed coin one character. A RANDOM coin's
    // entry (0x3D) is drawn here, as the lock-in's own: P+ would draw it in the match setup with
    // the game's random numbers. None placed since All-Star came on: the locked-in character.
    // The room's rules play P+'s All-Star (OTHER 2), on a build with P+'s Special Versus: on one of
    // Brawl's own Special Brawl (vBrawl) OTHER 2 is the Angled camera, and nothing of All-Star runs.
    static bool allStarOn(const PPOM::Session& se)
    {
        return se.rules.valid && se.special.rows[PPOM::SR_OTHER] == 2 && Build::pplusSpecial();
    }

    static void allStarRoster(PPOM::Picks& p, int css, int costume)
    {
        const u8* a = (const u8*)(0x80588000 + LOCAL_PORT * 0xA0);
        const u8* b = (const u8*)(0x80588300 + LOCAL_PORT * 0x70);
        PPOM::PortExtra& ex = p.ex;
        int n = 0;
        for (; n < PPOM::ROSTER_MAX && a[3 * n] != 0xCC; n++) {
            PPOM::RosterEntry& e = p.entry(n);
            if (a[3 * n] == 0x3D) {
                int c = resolveCss(0x29);
                e.charKind = charKindOf(c);
                e.costume = 0;
                e.colour = OnlineMatch::costumeFile(e.charKind, 0);
                e.css = (u8)c;
            } else {
                e.charKind = a[3 * n];
                e.colour = a[3 * n + 1];
                e.costume = a[3 * n + 2];
                e.css = b[2 * n];
            }
            AllStar::stockEntry(e);
        }
        if (n == 0) {
            // (P+'s entry has the costume's file, which the match loads: the costume number is
            // another file for most characters' later costumes, bug #184, Falcon's 17 a file
            // that does not exist, and the match never started.)
            ex.roster[0].charKind = charKindOf(css);
            ex.roster[0].costume = (u8)costume;
            ex.roster[0].colour = OnlineMatch::costumeFile(ex.roster[0].charKind, (u8)costume);
            ex.roster[0].css = (u8)css;
            n = 1;
        }
        ex.rosterCount = (u8)n;
    }

    // P+'s All-Star tables as this CSS left them at the last lock-in with All-Star on. The match
    // setup writes every player's roster into them in session order (AllStar::writeTables), so
    // after a match the local panel's table (port 0) held P1's roster on every machine: the next
    // lock-in took it for the player's own, and both players started game 2 as P1's first
    // character (2026-10-29). The CSS gets them back on the way from the match
    // (restoreCss), as it gets the coin: the player's own roster, played again if no coin is placed.
    // The first coin placed after the match starts a new roster (allStarFreshStart): appended, the
    // new picks would come after the old ones, past the stocks of the match (2026-10-29: four new
    // characters picked start that game with those four).
    // The saved tables stay until the next lock-in saves others: every way back to the CSS puts
    // them back. Where anyone picks, a player whose pick was not played comes back from the stage
    // select (restoreCss) and does not lock in again; when that used up the save, nothing put
    // their tables back after the match and P2's next roster was P1's again (2026-10-30, a
    // room whose every game was anyone picks: game 2 gave one player the other's roster).
    static u8 s_allStarTable[4 * 0xA0];
    static u8 s_allStarTwin[4 * 0x70];
    static bool s_allStarSaved = false;
    static int s_allStarKept = 0;   // the entries restoreCss put back, while no coin was placed since
    static int s_allStarSavedKept = 0;
    static bool s_allStarMatched = false;   // a match wrote the tables since the CSS was left
    static int allStarCount();

    // The match setup wrote every player's roster into the tables (AllStar::writeTables).
    void allStarTablesWritten() { s_allStarMatched = true; }

    // A lock-in keeps the first coin's new roster to come: locked in with the kept roster and
    // taken back with B, the next coin still starts a new one (2026-10-30: Roy kept and
    // locked in, B, then Game & Watch placed gave a roster half Game & Watch, half Roy).
    static void saveAllStarTables(bool on)
    {
        s_allStarSaved = on;
        if (!on) {
            s_allStarKept = 0;
            return;
        }
        memcpy(s_allStarTable, (const void*)0x80588000, sizeof(s_allStarTable));
        memcpy(s_allStarTwin, (const void*)0x80588300, sizeof(s_allStarTwin));
        s_allStarSavedKept = s_allStarKept;
    }

    // After a match the first coin placed starts a new roster; back from the stage select the
    // CSS goes on as it was.
    static void restoreAllStarTables()
    {
        const bool matched = s_allStarMatched;
        s_allStarMatched = false;
        if (!s_allStarSaved) return;
        memcpy((void*)0x80588000, s_allStarTable, sizeof(s_allStarTable));
        memcpy((void*)0x80588300, s_allStarTwin, sizeof(s_allStarTwin));
        s_allStarKept = matched ? allStarCount() : s_allStarSavedKept;
    }

    // The characters on the local panel's All-Star roster (P+'s table up to its 0xCC).
    static int allStarCount()
    {
        const u8* a = (const u8*)(0x80588000 + LOCAL_PORT * 0xA0);
        int n = 0;
        while (n < 0x9C / 3 && a[3 * n] != 0xCC) n++;
        return n;
    }

    // The kept roster gives way to the first coin placed after the match (P+'s CSS hook appends it
    // after the kept entries): the new entries move to the front, in both tables.
    static void allStarFreshStart()
    {
        if (s_allStarKept <= 0) return;
        int n = allStarCount();
        if (n <= s_allStarKept) {
            if (n < s_allStarKept) s_allStarKept = 0;
            return;
        }
        u8* a = (u8*)(0x80588000 + LOCAL_PORT * 0xA0);
        u8* b = (u8*)(0x80588300 + LOCAL_PORT * 0x70);
        int k = s_allStarKept, m = n - k;
        u8 tmp[0x9C];   // (through a copy: the plugin has memcpy, not memmove, far_mem.cpp)
        memcpy(tmp, a + 3 * k, 3 * m);
        memcpy(a, tmp, 3 * m);
        memset(a + 3 * m, 0, 3 * k);
        if (3 * n < 0x99) a[3 * n] = 0;   // (the old end mark)
        a[3 * m] = 0xCC;
        a[0x9C] = (u8)(3 * m);
        memcpy(tmp, b + 2 * k, 2 * m);
        memcpy(b, tmp, 2 * m);
        memset(b + 2 * m, 0, 2 * k);
        b[0x68] = (u8)(2 * m);
        s_allStarKept = 0;
    }

    // Slippi's lock-in (MSRB_IS_LOCAL_PLAYER_READY + SET_MATCH_SELECTIONS) into LOCAL.
    static void lockIn(int game, u16 stagePick, u16 asl)
    {
        int picked = selectedChar();
        int coin = lockChar();
        // Brawl's own Samus played as ZSS: shield held on the START that locks in (vBrawl's
        // character select does it as it is left, which the online one never is; bug report #556).
        // Cobalt's L-loads likewise: L held on that START (its exit's table; bug report #631).
        if (picked >= 0 && coin == picked) coin = picked = Build::shieldForm(playerArea(), picked);
        // A banned L-load (Giga Bowser, Wario-Man) locks in as its slot (placedForm); its panel
        // goes back to the slot's own entry too (and the CSS's record of it), or the build's own
        // conversions on the way out of the CSS play the sub-slot: Combo Mode's waiting room
        // loaded Giga Bowser, and Wario-Man's slot, which has no fighter there (Build::subSlotBanned).
        if (u8* area = picked >= 0 ? playerArea() : NULL) {
            if (Build::subSlotBanned(picked, *(const int*)(area + 0x1F0))) {
                *(int*)(area + 0x1F0) = 0;
                Build::sendPanelChar(area);
            }
        }
        int css = resolveCss(coin);
        if (css < 0) return;
        // A costume number of the character's list (bug report #575): an opponent's Charizard came
        // with costume 16 of Charizard's 15, after two games of Game & Watch on 16. The CSS never
        // shows one past the list, but the lock-in took it, and the match played costume file 00
        // with an empty HUD portrait and "?" for each stock, the same look as the other player's
        // Charizard on 00. Done here, not in the match setup: the setup key holds each player's
        // costume file, so a replay from before plays as it was recorded.
        if (picked < 0) Skins::lockCostume(charKindOf(css), s.lastSkinSlot);
        int costume = OnlineMatch::listedCostume(charKindOf(css), (u8)(picked >= 0 ? lockCostume(charKindOf(css)) : s.lastCostume));
        int tag = picked >= 0 ? selectedTag() : s.lastTag;
        PPOM::PortValues pv;
        portValuesOf(tag, &pv);
        // Stock control: the count picked on the panel's STOCKS box (room_css.cpp), which the match
        // setup gives this player (online_match.cpp).
        pv.stocks = roomCss() && roomStockControl() ? RoomCss::myStocks() : 0;
        s.lockedStocks = pv.stocks;
        // P+'s slot colour, P1's line on this CSS (cssSlotColours), which the match gives this
        // player's port on every machine (online_match.cpp).
        noteOwnSlotColour();
        pv.slotColour = lockSlotColour();
        if (!roomCss()) pv.flags |= PPOM::PV_SHOWN_RED;
        // The coin's CSS id (RANDOM's when on it, which Dolphin shows the others instead of the
        // character drawn: COSTUME_RANDOM), the character drawn.
        // The special modes' picks (v9): the panel's stamina HP, the All-Star roster.
        PPOM::Picks ex;
        memset(&ex, 0, sizeof(ex));
        const PPOM::Session& se = PPOM::g_block.session;
        if (roomCss() && staminaOn()) {
            ex.ex.hp = RoomCss::myHp();
            s.lockedStocks = (u8)(ex.ex.hp / 10);   // the HP box's count
        }
        const bool allStar = roomCss() && allStarOn(se);
        if (allStar) allStarRoster(ex, css, costume);
        saveAllStarTables(allStar);
        Skins::takeOwn(true);
        // RANDOM with a random filter on (random_filter.cpp) locks in as the character drawn, for
        // every player and in every mode: a filter of one character would be a pick only its
        // player knows, while stages are struck or picked against it. showDraw puts it on the
        // player's own panel too. Without a filter the draw stays hidden, RANDOM to everyone. (An
        // All-Star roster draws each of its RANDOMs on its own: this draw is not in it.)
        const int pad = panelPad(playerArea());
        const bool revealFiltered = coin == Build::CSS_RANDOM && !allStar &&
                                    RandomFilter::hasPool(pad >= 0 ? pad : (int)s.startPad);
        const u8 lockCss = (u8)(revealFiltered ? css : coin);
        s_drawLocked = revealFiltered;
        PPOM::writeLockIn(true, lockCss, charKindOf(css), (u8)(costume | s.startAlt), stagePick, asl,
                          (u8)game, &pv, s.startPad, &ex);
        if (picked >= 0) rememberPanel(playerArea(), LOCAL_PORT, s.startAlt);
        s.lockedGame = game;
        s.lockStage = stagePick;
        s.lastCss = picked >= 0 ? picked : s.lastCss;
        s.lastCostume = costume;
        if (picked >= 0) {
            u8* area = playerArea();
            s.lastSkinSlot = area ? *(int*)(area + 0x1BC) : -1;
        }
        s.lastTag = tag;
    }
    static void unlock()
    {
        PPOM::writeLockIn(false, 0xFF, 0xFF, 0, 0xFFFF, 0, 0, NULL, s.startPad);
        s.lockedGame = 0;
        s.lockStage = 0xFFFF;
        OnlineMatch::clearPickedStage();
    }

    // The character a random filter drew, on the player's own panel while they are locked in with it
    // (lockIn's revealFiltered): its picture and name in place of RANDOM's. The panel holds that
    // character meanwhile (P+ loads a portrait a few frames later, for the character the panel has
    // by then), and placedChar goes on giving RANDOM for it: the coin is still on '?', the pick
    // kept for the next CSS and the next lock-in's draw are RANDOM's, and a lock-in taken back
    // shows RANDOM again.
    static void showDraw()
    {
        const PPOM::LockIn& l = PPOM::g_block.local.lockIn;
        u8* area = playerArea();
        if (!area) return;
        const bool onRandom = placedChar(area) == Build::CSS_RANDOM;
        // (Combo Mode's Ven also locks in as himself with the coin on '?': no draw, and his panel put
        // back to RANDOM afterwards lost him.)
        const bool want = l.ready && s_drawLocked && onRandom && l.cssChar != Build::CSS_RANDOM &&
                          l.cssChar != Build::CSS_NONE && l.cssChar != 0xFF;
        if (want && g_drawArea != area) {
            s_drawCostume = *(int*)(area + 0x1BC);
            g_drawArea = area;
            RoomCss::showMyDraw(l.cssChar, l.costume & PPOM::COSTUME_COLOUR);
        } else if (!want && g_drawArea) {
            const bool shown = g_drawArea == area && onRandom;   // (else the coin was taken up)
            g_drawArea = NULL;
            if (shown) RoomCss::showMyDraw(Build::CSS_RANDOM, s_drawCostume);
        }
    }

    // Back from the stage select with the pick (the loser's, Direct's and a room's): the lock-in
    // START made, with the stage. Not a new lock-in from the panel: no shield is held by then, so
    // vBrawl's Zero Suit Samus came back as Samus (bug report #789: in a room where the loser
    // picks, ZSS played as Samus whenever its player was the one to pick; Cobalt's L-loads the
    // same), and RANDOM drew again. A new lock-in only when that one is gone.
    static void lockInPick(int game, u16 pick, u16 asl)
    {
        const PPOM::LockIn& l = PPOM::g_block.local.lockIn;
        if (l.ready && l.game == (u8)game && s.lockedGame == game && l.stagePick == PPOM::STAGE_PENDING) {
            PPOM::setLockInStage(pick, asl);
            s.lockStage = pick;
            return;
        }
        lockIn(game, pick, asl);
    }

    // Keep the current set's lock-in fallback when leaving for a match or the stage select.
    static void rememberCss()
    {
        int c = selectedChar();
        if (c < 0) return;   // coin in the hand: keep the last lock-in's
        s.lastCss = c;
        u8* area = playerArea();
        s.lastSkinSlot = area ? *(int*)(area + 0x1BC) : -1;
        s.lastCostume = Skins::lockCostume(charKindOf(c), s.lastSkinSlot);
        s.lastTag = selectedTag();
    }

    // Every online CSS starts with the player's tag from gmSelCharData.
    static void restoreTag()
    {
        u32 gg = *(u32*)0x805A00E0;
        if (!isPtr(gg)) return;
        u32 selp = *(u32*)(gg + 0x10);   // gmSelCharData
        if (!isPtr(selp)) return;
        u8* rec = (u8*)selp + 0xB8 + LOCAL_PORT * 0x5C;
        rec[0x18] = tagRecord(s.lastTag) ? (u8)s.lastTag : 0x78;
    }

    // The tag of the last lock-in (the search's START), as a record's +0x18: 0x78 for none.
    u8 lockedTagRecord()
    {
        return tagRecord(s.lastTag) ? (u8)s.lastTag : 0x78;
    }

    // The other players' tags for P+'s Tag Based Costumes: P+'s fighter loader names the costume's
    // file after the save record's name (0x90172E20 + index * 0x124), and a costume on the card
    // for a tag's name (a mod's card ships some, Cobalt's) is everyone's to see. Another player's
    // tag is rarely in this save, and a replay's playback (bug report #398) boots a save of its own
    // (P+'s template, none of the player's tags). So each name's record in this save, else an empty
    // record given that name (only its name: the match reads no record, its names and controls are
    // SESSION's). A live match gives them back as soon as it ends (releaseBorrowedTags from
    // OnlineMatch::afterMatch), before any menu could write the save with them; a replay when the
    // CSS is left, or when a later game no longer has that name.
    static s16 s_borrowed[4] = {-1, -1, -1, -1};   // record indexes, -1 none

    static u8* tagSlot(int index)
    {
        u32 gg = *(u32*)0x805A00E0;    // g_GameGlobal
        if (index < 0 || index >= TAG_SLOTS || !isPtr(gg)) return NULL;
        u32 rec = *(u32*)(gg + 0x28);
        return isPtr(rec) ? (u8*)(rec + TAG_NAME + index * TAG_SIZE) : NULL;
    }

    const u16* tagName(u8 index) { return index < 0x78 ? (const u16*)tagSlot(index) : NULL; }

    static bool sameName(const u16* t, const u16* name)
    {
        int k = 0;
        while (k < PPOM::TAG_CHARS && t[k] == name[k] && name[k]) k++;
        return k == PPOM::TAG_CHARS || (!t[k] && !name[k]);
    }

    static void releaseBorrowed(int b)
    {
        u8* t = tagSlot(s_borrowed[b]);
        if (t) memset(t, 0, (PPOM::TAG_CHARS + 1) * 2);
        s_borrowed[b] = -1;
    }

    void releaseBorrowedTags()
    {
        for (int b = 0; b < 4; b++) releaseBorrowed(b);
    }

    // The save's tags without a gap. Brawl keeps them so: its name menu (Versus > Names) shows the
    // records 0 to the number of used ones, erasing moves the rest down, and a new tag goes to the
    // record of that number. A lent name still in the save (one way: the game closed on a match's
    // last screen, once its session was over, and Brawl writes the save as it shuts down) is a tag
    // at the table's end, and puts the player's next one past an empty record. The menu then has a
    // row for an empty record, whose name it prints from a buffer nothing wrote: the row above it
    // again, or bytes Brawl's text code never gets past, a frozen game (bug report #1002). So,
    // outside the online modes: a lent name goes (a skin's marker anywhere, or any name near the
    // table's end past an empty record), and the player's own tags move down, controls and all.
    static const int LENT_FROM = TAG_SLOTS - 16;   // lent from the last record down, four a match

    static void closeTagGaps()
    {
        int used = 0;
        for (int r = 0; r < TAG_SLOTS; r++) {
            u8* t = tagSlot(r);
            if (!t) return;
            const u16 first = *(u16*)t;
            if (!first) continue;
            if (first != PPOM::SKIN_MARK_LOCAL && (used == r || r < LENT_FROM)) {
                if (used != r) memcpy(tagSlot(used) - TAG_NAME, t - TAG_NAME, TAG_SIZE);
                if (used++ == r) continue;
            }
            memset(t, 0, (PPOM::TAG_CHARS + 1) * 2);
        }
    }

    void tagRecords(const u16* const* names, u8* out, u8* renamed)
    {
        *renamed = 0;
        // A borrowed record no slot wants any more is emptied; one still wanted is found below.
        for (int b = 0; b < 4; b++) {
            const u16* t = (const u16*)tagSlot(s_borrowed[b]);
            bool wanted = false;
            for (int i = 0; t && i < 4 && !wanted; i++) wanted = names[i] && names[i][0] && sameName(t, names[i]);
            if (!wanted) releaseBorrowed(b);
        }
        for (int i = 0; i < 4; i++) {
            out[i] = 0x78;
            const u16* name = names[i];
            if (!name || !name[0]) continue;
            int found = findTag(name);
            if (found >= 0) {
                out[i] = (u8)found;
                // (Two players with one name, the marker of the skin both play in: new to both.)
                for (int j = 0; j < i; j++) {
                    if (out[j] == out[i] && ((*renamed >> j) & 1)) *renamed |= (u8)(1u << i);
                }
                continue;
            }
            int b = 0;
            while (b < 4 && s_borrowed[b] >= 0) b++;
            for (int r = TAG_SLOTS - 1; b < 4 && r >= 0; r--) {
                u16* t = (u16*)tagSlot(r);
                if (!t || t[0]) continue;
                for (int k = 0; k < PPOM::TAG_CHARS; k++) t[k] = name[k];
                t[PPOM::TAG_CHARS] = 0;
                s_borrowed[b] = (s16)r;
                out[i] = (u8)r;
                *renamed |= (u8)(1u << i);
                break;
            }
        }
    }

    bool playsReplay() { return s.playback; }

    void prepareCss()
    {
        // 2v2: the party's CSS between searches, the plain one while its four play (a session).
        if (s.mode == PPOM::MODE_TWOS)
            s.roomEntry = PPOM::g_block.local.state >= PPOM::LS_CONNECTING ? ROOM_ENTRY_NONE : ROOM_ENTRY_TWOS;
        if (roomCss() || s.mode == PPOM::MODE_TWOS) RoomCss::prepareRecords();   // (2v2: its four)
        if (s.mode >= 0) restoreTag();
    }

    void restoreCss()
    {
        prepareCss();
        restoreAllStarTables();
        if (s.mode >= 0) cssSlotColours();   // the match's colours out of the lines
    }

    static void endCss(int code)
    {
        u32 mgr = *(u32*)0x805A0060;
        if (!isPtr(mgr)) return;
        *(int*)(mgr + 0x284) = code;
        *(int*)(mgr + 0x288) = 2;
    }

#ifdef WII_NATIVE
    // A console reads the CSS's files for about 0.6 s, and the CSS that a set's last strike comes back
    // to is left on its first frames. A scene that ends gives its file requests back
    // (gfFileIOHandle's release, 0x80021FAC), and one the file thread is reading for goes to the pool
    // at once: the next request is made in it, and the read that ends then writes its size, address and
    // "ready" there (board card 2758: the match's ft_fox.rel was sc_selcharacter.pac, and Ranked's game
    // 1 hung while it loaded). So the CSS is left once it is up and nothing is being read.
    static const int LEAVE_MAX_FRAMES = 600;
    static int s_leaveCode;           // the exit code that waits, 0 = none
    static int s_leaveFrames;
    static bool cssReads()
    {
        if (!cssTask()) return true;  // made once sc_selcharacter.pac and sc_selcharacter2.pac are read
        // gfFileIOManager+8: the queue of the requests still to be read, the one being read included;
        // its list at +0x18, the number at the list's +2.
        const u32 files = *(u32*)0x8059FFF4;
        const u32 queue = isPtr(files) ? *(u32*)(files + 8) : 0;
        const u32 list = isPtr(queue) ? *(u32*)(queue + 0x18) : 0;
        return isPtr(list) && *(volatile u16*)(list + 2);
    }

    // True while the CSS waits to be left: nothing else happens on it.
    static bool tickLeave()
    {
        if (!s_leaveCode) return false;
        if (cssReads() && ++s_leaveFrames < LEAVE_MAX_FRAMES) return true;
        const int code = s_leaveCode;
        s_leaveCode = s_leaveFrames = 0;
        endCss(code);
        return true;
    }
#endif

    // Leave the CSS scene with an exit code (the scene manager's own mechanism, as every scene
    // does): 1 = go on, which sqNetAnyOkiraku turns into the stage select (state 3), where
    // online_match.cpp takes over.
    static void leaveCss(int code)
    {
        rememberCss();
        // All-Star: the tables as this CSS leaves them, also without a lock-in (a player sitting
        // out watches the room's game, whose match setup writes the tables too).
        const PPOM::Session& se = PPOM::g_block.session;
        if (roomCss() && allStarOn(se)) saveAllStarTables(true);
#ifdef WII_NATIVE
        if (cssReads()) {
            s_leaveCode = code;   // tickLeave
            return;
        }
        s_leaveCode = 0;
#endif
        endCss(code);
    }

    static int sessionGame()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        return se.state != PPOM::SS_NONE ? se.game : 0;
    }

    // Direct (and the code-based rooms): the loser of the last game picks the stage, Slippi's
    // HandleInputsOnCSS ISWINNER_LOST. Dolphin decides who (SESSION picksStage): 1v1 the loser
    // (a draw: both), teams the losing team's lower port, a free-for-all the last place (a tie:
    // the lower port); docs/nplayer/setup.md. One player picks: of several (a 1v1 draw), the
    // lower port, since the stage select comes after every player has locked in. (Between games
    // SESSION's `present` is 0: Dolphin fills the players in with the next game's setup.)
    static bool anyonePicksHere();
    static int stagePicker()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        if ((s.mode != PPOM::MODE_DIRECT && s.mode != PPOM::MODE_TEAMS) || se.state == PPOM::SS_NONE)
            return -1;
        for (int i = 0; i < PPOM::SESSION_PLAYERS; i++) {
            if (se.players[i].picksStage) return i;
        }
        return -1;
    }

    static bool picksStage()
    {
        // (Direct where anyone picks: every player with the pick, not only the lowest)
        const u8 me = PPOM::g_block.local.localPort;
        if (anyonePicksHere() && me < PPOM::SESSION_PLAYERS) return PPOM::g_block.session.players[me].picksStage != 0;
        int p = stagePicker();
        return p >= 0 && p == PPOM::g_block.local.localPort;
    }

    // Another player picks the next game's stage and is on its stage select now (Direct and the
    // rooms): connected, this player locked in for the game, every other player too (the
    // picker's stage select opens on its LOCAL.remoteReady, which is the same "all locked in"),
    // and the setup not decided yet (the host waits for the pick). The picker's port, else -1;
    // the others' line reads "P<n> choosing stage...". Of several pickers (a 1v1 draw) the
    // lowest port picks, as stagePicker.
    static int otherPickerChoosing(bool room)
    {
        const PPOM::Session& se = PPOM::g_block.session;
        const PPOM::Local& lo = PPOM::g_block.local;
        if (!room && s.mode != PPOM::MODE_DIRECT && s.mode != PPOM::MODE_TEAMS) return -1;
        if (lo.state != PPOM::LS_CONNECTED || !lo.remoteReady || se.state != PPOM::SS_LOBBY ||
            !se.game || s.lockedGame != se.game)
            return -1;
        // (anyone picks: a player with the pick is on the stage select with the others)
        if (anyonePicksHere() && lo.localPort < PPOM::SESSION_PLAYERS && se.players[lo.localPort].picksStage)
            return -1;
        for (int i = 0; i < PPOM::SESSION_PLAYERS; i++) {
            if (se.players[i].picksStage) return i == lo.localPort ? -1 : i;
        }
        return -1;
    }

    static bool lockedForNext()
    {
        int g = sessionGame();
        return g && s.lockedGame == g;
    }

    // The CSS header models that only make sense for Brawl's Wi-Fi mode: the mode title
    // texture (MenSelchrTitleW, "HOME-RUN CONTEST" in P+'s files) and the rule numeral
    // (MenSelchrRnum1/2, the "2" of "2-minute"), whose rule text line carries our status.
    // Both are images with no text slot, so they are hidden (nwSMSetVisibility). So are the
    // ITEM and STAGE buttons at the right end of the bar (MenSelchrState0005 / 0006, found live
    // by hiding the CSS's models one at a time): they open P+'s item and stage switches, which
    // are locked online (cssSwitchButtons below), and the status line takes their place.
    // The READY TO FIGHT banner (MenSelchrReady) shows while START would ready the player
    // (startReadies) and is hidden otherwise; it stays inert either way (cssReadyBanner).
    // Each from Build::cssModel: P+ v3.2's task keeps them at +0x418, +0x158 / +0x15C,
    // +0x420 / +0x424 and +0x3C4; REX's (BrawlEx's task) at others, where those offsets held face
    // icons, so REX's numeral (its stock count, a "4" at the bar's start) stayed over the code.
    static bool roomIn();
    static bool startReadies();
    static const int RULE_MODEL = Build::CSS_RULE;
    static const int READY_MODEL = Build::CSS_READY;
    static void hideHeaderArt()
    {
        static const u8 OBJS[] = {Build::CSS_TITLE, Build::CSS_RNUM1, Build::CSS_RNUM2,
                                  Build::CSS_ITEM, Build::CSS_STAGE,
                                  Build::CSS_READY /* the READY TO FIGHT banner (cssReadyBanner) */};
        typedef void (*SetVisFn)(void* scnMdl, bool vis);
        u8* task = cssTask();
        if (!task) return;
        // ITEM / STAGE are the room's buttons while in the room, and shown again then: Create
        // Room's CSS is up before the room is ("Creating room"), and on a slow connection they
        // were hidden first and stayed hidden (a player's report, 2026-10-24).
        bool roomButtons = roomCss() && roomIn() && !twosParty();
        for (u32 i = 0; i < sizeof(OBJS) / sizeof(OBJS[0]); i++) {
            u32 obj = (u32)Build::cssModel(task, OBJS[i]);
            if (!isPtr(obj)) continue;
            u32 mdl = *(u32*)(obj + 0xC);   // MuObject::m_scnMdl
            if (!isPtr(mdl)) continue;
            bool header = i == 3 || i == 4;
            bool vis = OBJS[i] == READY_MODEL ? startReadies() : header && roomButtons;
            ((SetVisFn)0x80043D20)((void*)mdl, vis);   // nwSMSetVisibility
        }
    }

    // ----------------------------------------------------------------------------------------
    // Rules (Slippi: every online mode uses the same fixed ruleset, EXI_DeviceSlippi.cpp
    // 2114-2133: 4 stocks, 8 minutes, items off, real pause only in Direct). P+'s own
    // competitive defaults are its "Default Settings Modifier" code (RSBE01.txt/NETPLAY.txt):
    // set rule 0x9017F360 = 00 00 01 00 | 04 00 0A 00 | 08 01 01 00 | 00 00 00 00 (stock, 4 stocks,
    // damage 1.0, 8-minute stock time limit, team attack on, pause on); items off is item
    // frequency 0 in the menu record (getGlobalRecordMenuDatap()[0], what the ITEM screen edits).

    static u8* setRule()
    {
        u32 gg = *(u32*)0x805A00E0;    // g_GameGlobal
        if (!isPtr(gg)) return NULL;
        u32 r = *(u32*)(gg + 0x1C);
        return isPtr(r) ? (u8*)r : NULL;
    }

    static u8* menuRecord()
    {
        u32 gg = *(u32*)0x805A00E0;
        if (!isPtr(gg)) return NULL;
        u32 rec = *(u32*)(gg + 0x24);
        return isPtr(rec) ? (u8*)(rec + 0x810) : NULL;
    }

    // The stage select's data (GameGlobal+0x14): +0x25 is P+'s hazard switch for the picked stage
    // (0 = hazards on, P+'s stage select default; Z on a stage, or the hazard switch for a random
    // pick, sets 1 = off; P+ Net-StageFiles.asm muSelectStageTask::pointPointer and dispPreview).
    // sqVsMelee's match setup copies it into the match (gmGlobalModeMelee+0x29 bit 0x20, P+
    // Random.asm hook at 0x806DCEE8), outside the setup the session compares at its barrier.
    static u8* stageSelData()
    {
        u32 gg = *(u32*)0x805A00E0;
        if (!isPtr(gg)) return NULL;
        u32 st = *(u32*)(gg + 0x14);
        return isPtr(st) ? (u8*)st : NULL;
    }

    static const int HAZARD = 0x25;
    static const int ITEM_SWITCH = 8;   // menu record +0x818: the ITEM SWITCH screen's switches
    // P+ v3.2's item switch after a fresh boot (its save's default; frequency 0 = items off).
    static const u8 PPLUS_ITEM_SWITCH[8] = {0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00};

    // P+'s Code Menu (pf/menu3/dnet.cmnu, loaded at boot to 0x804E0000, 0x2520 bytes) keeps its
    // settings in its own lines, which P+'s codes read directly: the Special Modes (Random
    // Angle, War, Big Head, flight, the gameplay modifiers: hitstun, hitlag, SDI, shields,
    // staling, jumpsquat...), each player's codes (character select incl. transformations,
    // infinite shield, percent select, input buffer, automatic L-cancelling), Debug Mode and
    // its displays, Alternate Stages, Tag-Based Costumes, Endless Friendlies and more. None of
    // it is in the match setup the gameplay session compares, so a value set offline would
    // reach an online match on one machine only. Online every line holds its default (the
    // file's value, which is P+'s competitive setup): each value line keeps its value at +8 and
    // its default at +0x10 (fudgepop's Code Menu layout: +0 size u16, +2 type 0 selection /
    // 1 integer / 2 float, +6 the text's offset; a selection line has its options' base, a
    // pointer into the menu, at +0x18; integer and float lines have their text at +0x20). The
    // lines are found by that layout (all 85 value lines of P+ v3.2's menu, checked against a
    // dump; docs/game-code.md §6); their values are saved on the way in and put back when the
    // menus load, as the set rule.
    // A mod's menu is its own file, bigger than P+'s (P+ 0x2520 bytes and 85 value lines, Cobalt
    // 0x3D20 and 158, P+Ex 0x3B10 and 158: their own mechanics' switches, a longer character
    // list), so the lines are found by walking the menu and not within P+'s size: the header's
    // +4 is the main page, the pages follow one another, a page is 0x14 bytes (its +0 the
    // current line's offset, a u32 under 0x10000) and then its lines, each as long as its +0
    // says (types 0-2 the value lines, 3 a submenu, 4 a comment, 5 a print). The walk ends at
    // what is neither (P+Ex's menus end in pointer tables, P+'s in the file's end). On P+ it
    // finds the same 85 lines in the same order as a scan of the 0x2520 bytes did.
    static const u32 CODE_MENU = 0x804E0000, CODE_MENU_MAX = 0x10000;
    static const u32 CODE_MENU_MAIN_PAGE = CODE_MENU + 4, CODE_MENU_PAGE_HEADER = 0x14;
    // (Project+'s own plugin keeps room for P+'s 85 and a few more; lines past it are left as
    // they are, as past 256 in the others.)
    static const int CODE_MENU_LINES = PPON_BRAWLEX ? 256 : 96;
    static u32 s_codeMenuSaved[CODE_MENU_LINES];
    static int s_codeMenuSavedCount = -1;
    // The defaults as the menu file has them, read once at boot: a line's +0x10 is not always
    // fixed (the per-player Character Select lines keep the current character there during a
    // match, found live), so the online values come from this copy.
    static u32 s_codeMenuDefault[CODE_MENU_LINES];
    static int s_codeMenuDefaults = 0;

    // A line's text offset: a u16 at +5 (Cobalt's P1 Character Select has its text at 0x1A4).
    static u32 codeMenuText(u32 p) { return ((u32)((u8*)p)[5] << 8) | ((u8*)p)[6]; }

    static bool codeMenuLine(u32 p)
    {
        u8* l = (u8*)p;
        u32 size = *(u16*)l, type = l[2], text = codeMenuText(p);
        if ((size & 3) || size < 0x20 || size > 0x1000 || p + size > CODE_MENU + CODE_MENU_MAX) return false;
        if (type > 2 || text < 0x1C || text >= size) return false;
        u32 options = *(u32*)(l + 0x18);
        if (type == 0 ? (options < CODE_MENU || options >= CODE_MENU + CODE_MENU_MAX) : text != 0x20) return false;
        const char* t = (const char*)l + text;
        if (!((t[0] >= 'A' && t[0] <= 'Z') || (t[0] >= 'a' && t[0] <= 'z'))) return false;
        for (u32 i = 0; text + i < size && t[i]; i++) {
            if (t[i] == '%') return true;
            if ((u8)t[i] < 0x20 || (u8)t[i] >= 0x7F) return false;
        }
        return false;
    }

    // The value line after `p` (0: the first one); 0 when there is none.
    static u32 codeMenuNext(u32 p)
    {
        const u32 end = CODE_MENU + CODE_MENU_MAX - 0x20;
        u32 q;
        if (p) {
            q = p + *(u16*)p;
        } else {
            q = *(u32*)CODE_MENU_MAIN_PAGE;
            if (q < CODE_MENU + 0x40 || q >= end || (q & 3) || *(u16*)q != 0) return 0;
        }
        while (q < end) {
            bool page = *(u16*)q == 0;
            if (page) q += CODE_MENU_PAGE_HEADER;
            u32 size = *(u16*)q, type = ((u8*)q)[2];
            if (size < 8 || (size & 3) || type > 8 || q >= end) return 0;
            if (type <= 2 && codeMenuLine(q)) return q;
            q += size;
        }
        return 0;
    }

    // mode 0: save the values, 1: put the defaults in, 2: put the saved values back,
    // 3: read the defaults (at boot).
    static int codeMenuLines(int mode)
    {
        int n = 0;
        for (u32 p = codeMenuNext(0); p && n < CODE_MENU_LINES; p = codeMenuNext(p)) {
            u32* value = (u32*)(p + 8);
            if (mode == 0) s_codeMenuSaved[n] = *value;
            else if (mode == 1) *value = n < s_codeMenuDefaults ? s_codeMenuDefault[n] : *(u32*)(p + 0x10);
            else if (mode == 2) { if (n < s_codeMenuSavedCount) *value = s_codeMenuSaved[n]; }
            else s_codeMenuDefault[n] = *(u32*)(p + 0x10);
            n++;
        }
        return n;
    }

    // P+'s "Code Menu Activation" line (0 Default, 1 PM 3.6: not in a match, 2 OFF) is the only
    // thing that stops the Code Menu from opening. Its control code runs at the end of
    // gfPadSystem::updateLow (0x80029574), on Brawl's pad thread, and reads this machine's own
    // controller: when it opens it writes the menus' freeze flag (0x805B8A08), its state and
    // the held buttons at a time that is not tied to the game frame. blockCodeMenu closes it on
    // the next tick of the main loop, but a game frame or a savestate of the rollback session
    // that falls in between sees it on this machine only: spamming L + R + D-pad Down desynced
    // online matches under rollback (test_code_menu_combo_spam_keeps_the_match_in_sync). With
    // the line OFF its control code never opens it (Net-CodeMenu.asm, loc_0x145). Online the
    // line is OFF; the player's own value comes back with the other lines (restoreRules).
    //
    // P+'s "Autosave Replays" line (0 OFF, 1 ON; ON in the netplay menu dnet.cmnu, OFF in
    // data.cmnu) is off online too (bug reports #48 and #49, 2026-10-18). With it ON, P+'s
    // Control Code Menu sets 0x804E003C to 2 in a match, and its End Match code then writes the
    // game's replay to the SD card (/Project+/rp/rp_*.bin) before the match scene ends: ~7 s
    // after every full-length game, and on a full card the write fails and P+ tries it again
    // every 8-16 s for good, so the game never leaves the match. Online every game is in
    // Dolphin's own replay (.brep) already.
    static void codeMenuSelect(const char* name, u32 value)
    {
        u32 len = strlen(name);
        for (u32 p = codeMenuNext(0); p; p = codeMenuNext(p)) {
            if (((u8*)p)[2] != 0) continue;
            if (strncmp((const char*)p + codeMenuText(p), name, len) != 0) continue;
            *(u32*)(p + 8) = value;
            return;
        }
    }

    // P+'s slot colours (QuickLava's PlayerSlotColorChangers, Net-CodeMenu.asm): each port's
    // colour is a Code Menu value line, found through the pointer at 0x804E02F4 + port * 4 (its
    // value at +8, 0-12; its default at +0x10, the port's own: 0 red, 1 blue, 2 yellow, 3 green).
    // L / R on a CSS panel's player box steps that panel's line, Z resets it (the hook at
    // 0x8068B168, also on the online CSS, where the local panel is area 0: P1's line); the CSS
    // panels and the match HUD (name tags, stock icons, damage, magnifier) are drawn from them,
    // a team battle from the defaults. Online every Code Menu line goes to its default
    // (applyRules), and the match shows each port's line: everyone was red, blue, yellow, green.
    // Now the player's colour is P1's line on the online CSS (what they had as P1 offline when
    // they went online, then their L / R there); it travels with the lock-in's port values and
    // the match setup writes all four lines from SESSION on every machine (OnlineMatch). Purely
    // visual: only the materials' colour animation reads them.
    // A room's CSS shows the local panel (area 0) at the player's slot L and area L at slot 0
    // (RoomCss): each area is drawn in its own line (area 0 in P1's, the one P+'s L / R / Z step,
    // whose index is the area under the hand), and the lines hold the slots' colours: P1's the
    // player's, line L P1's red, the others their own. (Drawn in the slot's line, the local panel
    // at P3 was yellow until L / R stepped P1's line, which recoloured the P1 card and then, as
    // Brawl redraws the stepped panel in its own line, the local one too: Sarah's board,
    // 2026-10-26.)
    static const u32 SLOT_COLOUR_LINES = 0x804E02F4;
    static int s_ownSlotColour = -1;   // the player's colour (0-12), -1 none: their port's own
    static int s_colourSlot = 0;       // the slot the lines are set for (the local panel's)
    static int s_colourReset = 0;      // frames left in which P1's line at its default is Z's reset
    static u8 s_colourPresses = 0;     // L / R / Z on the player box (localColourKey)

    static u32* slotColourLine(int port)
    {
        u32 l = *(u32*)(SLOT_COLOUR_LINES + 4 * port);
        if (l < CODE_MENU || l + 0x14 > CODE_MENU + CODE_MENU_MAX || (l & 3)) return NULL;
        return (u32*)l;
    }

    static void setSlotColour(int port, int colour)
    {
        u32* l = slotColourLine(port);
        if (l) l[2] = colour >= 0 && colour < PPOM::SLOT_COLOURS ? (u32)colour : l[4];
    }

    // A port's own colour (its line's default).
    static int slotDefault(int port)
    {
        u32* l = slotColourLine(port);
        return l ? (int)l[4] : port;
    }

    // The online CSS's lines: P1's (the local panel's) is the player's colour, else the colour of
    // the slot it is shown at; line L (a room's area at slot 0) P1's red; the others their
    // defaults (a match may have left the players' colours in them).
    static void cssSlotColours()
    {
        int L = s_colourSlot;
        setSlotColour(0, s_ownSlotColour >= 0 ? s_ownSlotColour : slotDefault(L));
        for (int i = 1; i < 4; i++) setSlotColour(i, i == L ? slotDefault(0) : -1);
    }

    // The player's colour from P1's line: the colour of the slot it is shown at is none (red as
    // P1, yellow as P3), which gives the player their port's colour in the match.
    static void noteOwnSlotColour()
    {
        u32* l = slotColourLine(0);
        if (!l || l[2] >= (u32)PPOM::SLOT_COLOURS) return;
        s_ownSlotColour = (int)l[2] == slotDefault(s_colourSlot) ? -1 : (int)l[2];
    }

    // The lock-in's PortValues.slotColour: 0 for none (that player gets their port's colour),
    // else the colour + 1.
    static u8 lockSlotColour()
    {
        return s_ownSlotColour >= 0 ? (u8)(s_ownSlotColour + 1) : 0;
    }

    // Only a local human owns a controller. The room's other panels can show placed coins too.
    static int panelPad(const u8* area)
    {
        if (!isPtr((u32)area) || *(const int*)area != 0 || *(const int*)(area + 0x1B4) != 1) return -1;
        int pad = *(const int*)(area + 0x1DC);
        return pad >= 0 && pad < PADS ? pad : -1;
    }

    // P+'s "Reset Tag when Unplugged" (standardtoaster, HOOK @ $80695264) sets the panel's tag
    // (+0x1C8) to the pad's error, -1, every frame its controller is unplugged, and the plate goes
    // on printing the tag. Plugged in again, the panel showed the tag and the match had none: a
    // recomp's P1 goes to another controller a few seconds into its first CSS (its GameCube
    // controller after a pad found first), and that player's set started without the tag on the
    // plate (bug report #452). Online the tag stays: while the local panel's controller is away the
    // tag noted is kept, and once it is back (a few frames, until P+'s code has stopped) the panel
    // gets it again unless the player picked another. True while it does: not the player's choice.
    // Away is any error of the pad's (gfPadStatus+0x38), as P+'s hook has it, not only -1 (no
    // controller): a GameCube adapter's port whose controller is pulled out goes on answering with
    // the error bit set (GCAdapter.cpp PAD_ERR_STATUS), which PADRead gives as -3 (transfer) for as
    // long as it is away. The panel's tag (-3) was then noted as none, the player's choice (bug
    // report #1151).
    static const int TAG_REPLUG_FRAMES = 10;
    static int s_tagReplug = 0;
    static bool keepTagThroughUnplug()
    {
        u8* area = playerArea();
        const int pad = panelPad(area);
        u8* ps = padSystem();
        if (pad < 0 || !ps) return false;
        if (*(volatile s8*)(ps + 0x244 + 0x40 * pad + 0x38) != 0) {
            s_tagReplug = TAG_REPLUG_FRAMES;
            return true;
        }
        if (s_tagReplug <= 0) return false;
        s_tagReplug--;
        int* tag = (int*)(area + 0x1C8);
        if (*tag < 0 && tagRecord(s.lastTag)) *tag = s.lastTag;
        return true;
    }

    static void rememberPanel(u8* area, int slot, int alt)
    {
        int pad = panelPad(area);
        if (pad < 0 || nobodyPlaysHere()) return;
        const PPOM::CssPick& last = PPOM::g_block.local.cssPicks[pad];
        u8 slotColour = last.slotColour;
        u32* line = slotColourLine(slot);
        if (line && line[2] < PPOM::SLOT_COLOURS) {
            if (g_onlineCss) {
                noteOwnSlotColour();
                slotColour = lockSlotColour();
            } else {
                slotColour = line[2] == line[4] ? 0 : (u8)(line[2] + 1);
            }
        }

        int css = placedForm(area);
        if (css < 0) {
            // L/R and Z still change the player box with the coin in hand. Keep the
            // last placed fighter and costume, including any alternate load.
            if (last.present == 1 && slotColour != last.slotColour) {
                PPOM::CssPick pick = last;
                pick.slotColour = slotColour;
                PPOM::rememberCssPick(pad, pick);
            }
            s_coinAlt[slot] = 0;
            return;
        }
        int colour = *(int*)(area + 0x1BC);
        if (colour < 0 || colour > PPOM::COSTUME_COLOUR) return;
        if (alt >= 0) s_coinAlt[slot] = (u8)alt;
        else if (last.css != css || (last.costume & PPOM::COSTUME_COLOUR) != colour) s_coinAlt[slot] = 0;

        PPOM::CssPick pick = {1, (u8)css, (u8)(colour | s_coinAlt[slot]), slotColour};
        PPOM::rememberCssPick(pad, pick);
    }

    // Online CSS only: offline Versus keeps Brawl's own panels (a saved pick there joined every
    // plugged-in controller's panel at once, READY TO FIGHT before anyone pressed a button).
    static void rememberPanels(u8* task)
    {
        if (!task || !g_onlineCss || nobodyPlaysHere()) return;
        int count = *(int*)(task + 0x648);
        if (count < 1 || count > 4) return;
        rememberPanel(*(u8**)(task + 0x44 + LOCAL_PORT * 4), LOCAL_PORT, -1);
    }

    // What restorePanel changed for the online panel, put back when the menus load (undoRestore,
    // from leave()): Brawl's selection record (the coin, fighter, player kind and costume) and the
    // colour it put on P1's line. The offline CSSs read the same record and lines, and come up as
    // without it.
    static bool s_selKept;
    static int s_switchKind = -1;   // a game switch's character to place (launcherKind), -1 none
    // Tests (harness/tests/test_search_games.py): the CSS id + 1 a game switch placed, 0x100 none.
    extern "C" u32 g_switchPlaced = 0;
    static u8 s_selKeep[4];
    static int s_restoredColour = -2;

    // buildArea receives the physical controller from Brawl after it assigns pads to panels.
    // Seed the same records the native constructor uses for its portrait, token and ready state.
    static void restorePanel(u8* task, int slot, int pad)
    {
        s_coinAlt[slot] = 0;
        if (pad < 0 || pad >= PADS || !g_onlineCss || slot != LOCAL_PORT || nobodyPlaysHere()) return;
        u8* ps = padSystem();
        if (!ps || *(s8*)(ps + 0x244 + 0x40 * pad + 0x38) == -1) return;
        u32 gg = *(u32*)0x805A00E0;
        if (!isPtr(gg) || !isPtr(*(u32*)(gg + 0x10))) return;
        u8* sel = *(u8**)(gg + 0x10);
        u8* rec = sel + 0xB8 + slot * 0x5C;

        PPOM::CssPick pick = PPOM::g_block.local.cssPicks[pad];
        // After a game switch: the character the player locked in before it, where this game's
        // roster has it (by character, not slot: the slots differ between builds); none if it has
        // not. Its colour if the pad's own pick is that character, else the first. Once.
        if (s_switchKind >= 0) {
            int want = -1;
            for (int c = 0; c < Build::CSS_IDS && want < 0; c++) {
                if (c == Build::CSS_NONE || c == Build::CSS_RANDOM) continue;
                if (charKindOf(c) == (u8)s_switchKind && Build::rosterHas(task, plainCss(c))) want = c;
            }
            const bool same = pick.present == 1 && pick.css == want;
            pick.present = 1;
            pick.css = want >= 0 ? (u8)want : (u8)Build::CSS_NONE;
            if (!same) pick.costume = 0;
            s_switchKind = -1;
            g_switchPlaced = want >= 0 ? want + 1 : 0x100;   // tests: the character placed (css + 1), or none
        }
        u8& coin = sel[0x0A + slot * 4];
        if (!s_selKept) {
            s_selKeep[0] = coin;
            s_selKeep[1] = rec[0];
            s_selKeep[2] = rec[1];
            s_selKeep[3] = rec[5];
            s_selKept = true;
        }
        s.startPad = (u8)pad;
        s.startAlt = 0;
        if (pick.present != 1 || pick.css == 0x28) {
            coin = 0x28;
            return;
        }
        s_ownSlotColour = (int)pick.slotColour - 1;
        s_restoredColour = s_ownSlotColour;
        cssSlotColours();
        // A restricted roster can omit a previous choice. Shield forms share their base icon, and
        // so do L-loads (the panel's initCharKind, which REX's SlotEx hooks, puts a sub-slot's CSS
        // id back as its slot with that sub-slot, as the game's own way back from a match does).
        int icon = pick.css == 0x37 ? 0x10 : plainCss(pick.css);
        if (pick.css != Build::CSS_RANDOM && !Build::rosterHas(task, icon)) {
            const int subBase = Build::subSlotBase(icon, NULL);
            if (subBase >= 0) icon = subBase;
        }
        // Brawl's forms on one slot (Sheik, ZSS, the Trainer's Pokémon) are on their slot's icon;
        // the panel's initCharKind puts the form's coin back as that slot and its card.
        if (pick.css != Build::CSS_RANDOM && !Build::rosterHas(task, icon) && Build::formSlot(icon) >= 0) {
            icon = Build::formSlot(icon);
        }
        // Combo Mode's extra fighters are on RANDOM's icon: its initCharKind puts the coin back as
        // RANDOM with the fighter's index.
        if (pick.css != Build::CSS_RANDOM && !Build::rosterHas(task, icon) && Build::randomExtra(icon)) {
            icon = Build::CSS_RANDOM;
        }
        if (pick.css != Build::CSS_RANDOM && !Build::rosterHas(task, icon)) {
            coin = Build::CSS_NONE;
            return;
        }

        coin = pick.css;
        if (coin != 0x29) rec[0] = charKindOf(coin);
        rec[1] = 0;
        rec[5] = pick.costume & PPOM::COSTUME_COLOUR;
        s_coinAlt[slot] = pick.costume & PPOM::COSTUME_ALTS;
        s.startAlt = s_coinAlt[slot];
        PPOM::g_block.debug.scratch[12] = 0x10000 | ((u32)coin << 8) | rec[5];
    }

    static void undoRestore()
    {
        u32 gg = *(u32*)0x805A00E0;
        if (s_selKept && isPtr(gg) && isPtr(*(u32*)(gg + 0x10))) {
            u8* sel = *(u8**)(gg + 0x10);
            sel[0x0A + LOCAL_PORT * 4] = s_selKeep[0];
            sel[0xB8 + LOCAL_PORT * 0x5C] = s_selKeep[1];
            sel[0xB8 + LOCAL_PORT * 0x5C + 1] = s_selKeep[2];
            sel[0xB8 + LOCAL_PORT * 0x5C + 5] = s_selKeep[3];
        }
        s_selKept = false;
        // A restored colour the player kept: P1's line as the online CSS leaves it without one.
        if (s_restoredColour != -2 && s_ownSlotColour == s_restoredColour) {
            s_ownSlotColour = -1;
            setSlotColour(0, slotDefault(s_colourSlot));
        }
        s_restoredColour = -2;
    }

    static void (*s_buildArea)(u8*, int, void*, int);
    static void buildArea(u8* task, int slot, void* resources, int pad)
    {
        if (slot >= 0 && slot < 4) restorePanel(task, slot, pad);
        s_buildArea(task, slot, resources, pad);
    }

    // Every frame on the online CSS: the lines follow the local panel's slot (a free-for-all
    // room's; 0 on the other CSSs). P+'s Z on the player box sets P1's line to its default, red, which at another
    // slot would be a red pick: there it is none, the slot's own colour, as Z is offline.
    static void followLocalSlot(u32 pressed)
    {
        // (A team room's panels are drawn in the teams' colours, the lines' defaults: as at P1 there.)
        int L = roomCss() && !RoomCss::teamsShown() ? RoomCss::portOfArea(0) : 0;
        if (L != s_colourSlot) {
            noteOwnSlotColour();
            s_colourSlot = L;
            cssSlotColours();
        }
        const u32 BTN_L = 0x40, BTN_R = 0x20;
        bool onBox = (pressed & (BTN_L | BTN_R | BTN_Z)) && RoomCss::handOnMyPlayerBox();
        if (onBox) ++s_colourPresses;
        if (onBox && (pressed & BTN_Z)) s_colourReset = 4;
        if (s_colourReset > 0) {
            --s_colourReset;
            u32* l = slotColourLine(0);
            if (l && L != 0 && l[2] == l[4]) {
                s_ownSlotColour = -1;
                cssSlotColours();
                s_colourReset = 0;
            }
        }
    }

    int localColourKey()
    {
        u32* l = slotColourLine(0);
        return l ? (int)((l[2] & 0xFF) | ((u32)s_colourPresses << 8)) : -1;
    }

    void setSlotColours(const s8* colour)
    {
        for (int i = 0; i < 4; i++) setSlotColour(i, colour[i]);
    }

    // "Autoskip Results Screen" (0 OFF, 1 ON) is OFF online too (bug report #528, 2026-12-09).
    // With it ON the Code Menu's End Match code sends the Wi-Fi sequence to state 13 when the match
    // scene ends, past state 10 (OnlineMatch::afterMatch), which puts the player's own CSS records
    // back: the CSS came back with the match's two human panels, both driven by this machine's
    // controller, and nothing locked in for the next game. P+, Cobalt and REX have it OFF in their
    // netplay menus; vBrawl's dnet.cmnu has it ON. Dolphin's setup key holds the line's default
    // (PeerData::CodeMenuLineKeysDefault), so a build from before this still plays this one.
    static void codeMenuOff()
    {
        codeMenuSelect("Code Menu Activation", 2);
        codeMenuSelect("Autosave Replays", 0);
        codeMenuSelect("Autoskip Results Screen", 0);
    }

    // P+'s salty runback and results skip: its "End Match" control code (Net-CodeMenu.asm, hook at
    // 0x806D4850) reads this machine's own pads when the match scene ends and, with the header's
    // buttons held (u16 0x804E000A, L+R+Y: the pause screen's quit with Y; 0x804E000E, L+R+X),
    // sets the sequence's next state to 1 or 13 instead of 10. In sqNetAnyOkiraku that skips
    // OnlineMatch's state 10 (back to the online CSS) on that machine only. The header bytes
    // 0x804E0008 / 0x804E000C switch each one off (non-zero; nothing else writes them). Off
    // online, as Slippi has no runback online; the player's own values come back with the
    // other lines (restoreRules).
    static const u32 CM_RUNBACK_OFF = 0x804E0008, CM_SKIP_RESULTS_OFF = 0x804E000C;
    static u8 s_runbackSaved[2];
    static void runbackOff()
    {
        *(volatile u8*)CM_RUNBACK_OFF = 1;
        *(volatile u8*)CM_SKIP_RESULTS_OFF = 1;
    }

    // Every frame until the Code Menu is loaded (at boot, before any match): its defaults.
    static void readCodeMenuDefaults()
    {
        if (s_codeMenuDefaults <= 0) s_codeMenuDefaults = codeMenuLines(3);
    }

    // Offline play in this boot starts with the build's auto L-cancel (bug #606, 2026-12-11). The
    // netplay boot's codeset sets the rules' defaults at boot (P+'s "Default Settings Modifier",
    // the set rule's first 16 bytes): Cobalt's offline codeset (RSBE01.GCT) has auto L-cancel on
    // there (+0xB 1), its NETPLAY.GCT off, so Versus and Training after the online modes played it
    // off, where Cobalt's own offline boot and its matches online play it on. Once, when Dolphin
    // has written the build's LAYOUT autoLCancel (mm's, from the build's Unranked rules; only a
    // build that plays it on has it): into the set rule, or into the saved one that comes back
    // when the online modes are left (restoreRules), as the launcher boots straight into them.
    // After that the rules menu's value is the player's.
    static bool s_bootAutoLCancel = false;
    static void bootAutoLCancel()
    {
        if (s_bootAutoLCancel || !(PPOM::g_block.layout.set & PPOM::LAYOUT_AUTO_L_CANCEL)) return;
        u8* r = setRule();
        if (!r) return;
        s_bootAutoLCancel = true;
        if (!g_autoLCancelDefault) return;
        if (s.haveSavedRules) s.savedRule[0xB] = 1;
        else r[0xB] = 1;
    }

    static void saveRules()
    {
        u8* r = setRule();
        u8* m = menuRecord();
        u8* st = stageSelData();
        if (!r || !m || !st || s.haveSavedRules) return;
        memcpy(s.savedRule, r, sizeof(s.savedRule));
        s.savedItemFrequency = m[0];
        memcpy(s.savedItemSwitch, m + ITEM_SWITCH, sizeof(s.savedItemSwitch));
        s.savedHazard = st[HAZARD];
        s_codeMenuSavedCount = codeMenuLines(0);
        s_colourSlot = 0;
        noteOwnSlotColour();   // the player's P1 colour offline
        s_runbackSaved[0] = *(u8*)CM_RUNBACK_OFF;
        s_runbackSaved[1] = *(u8*)CM_SKIP_RESULTS_OFF;
        s.haveSavedRules = true;
    }

    static void restoreRules()
    {
        u8* r = setRule();
        u8* m = menuRecord();
        u8* st = stageSelData();
        if (!r || !m || !st || !s.haveSavedRules) return;
        memcpy(r, s.savedRule, sizeof(s.savedRule));
        m[0] = s.savedItemFrequency;
        memcpy(m + ITEM_SWITCH, s.savedItemSwitch, sizeof(s.savedItemSwitch));
        st[HAZARD] = s.savedHazard;
        codeMenuLines(2);
        *(u8*)CM_RUNBACK_OFF = s_runbackSaved[0];
        *(u8*)CM_SKIP_RESULTS_OFF = s_runbackSaved[1];
        s.haveSavedRules = false;
    }

    // The online ruleset, the same on every machine whatever was set offline. With the session's
    // rules (SESSION Rules, from the server through Dolphin; docs/design/room-rules.md section 3),
    // the set rule as P+'s rules menu keeps it (docs/game-code.md section 14, Room rules RE):
    // style (+2, low 3 bits), stocks (+4), damage ratio (+6), the time limit (+8, every style; the
    // time / coin target +3 stays infinite), team attack (+9), pause (+0xA, 1 normal / 0 hold),
    // auto L-cancel (+0xB), input assist (+0xC) and stock control (+5); the item frequency and
    // switches in the menu record, and the hazard switch. Without them (an older server), P+'s competitive set: the set rule's 16 bytes P+'s code writes, pause
    // only in Direct, item frequency 0 with P+'s default item switch, hazards off (the default
    // since 2026-10-12, the user's), auto L-cancel as the build's layout says (Cobalt on, the
    // waiting room's; 2026-12-10). Either way hazards
    // also hold for Direct's loser's pick (its hazard toggle is not part of the setup the other
    // machine gets), and every other Code Menu line is at its default but its activation and
    // Autosave Replays, which are OFF (codeMenuOff). Written when the Wi-Fi sequence starts (in
    // place of Brawl's Wi-Fi rules) and
    // again by every online match setup, right before sqVsMelee's setup reads them
    // (OnlineMatch::setupMatch), so a setting changed in between (or left over from offline play)
    // never reaches an online match. Dolphin compares the result on every machine before the match
    // (GameplaySession SetupKey).
    static const int SPECIAL_ROWS_AT = 0x18;   // gmSetRule: P+'s Special Versus rows (m_spMeleeSetting1..8)

    // The session's rules turn one of P+'s Special Versus rows on (v9; never in Ranked, Unranked or
    // Direct, whose rules have none). Any special byte left over from offline play is cleared by
    // applyRules either way: P+'s Wild, regen, Final Smash meter and All-Star codes read the set
    // rule during the match.
    bool specialOn()
    {
        const PPOM::Special& sp = PPOM::g_block.session.special;
        if (!PPOM::g_block.session.rules.valid) return false;
        for (int i = 0; i < PPOM::SPECIAL_ROWS; i++) {
            if (sp.rows[i] == 1 || sp.rows[i] == 2) return true;
        }
        return false;
    }

    // On the room CSS the set rule's special rows follow the room's rules as they change (the host's
    // edits, another ruleset), so P+'s CSS codes for them run there as on its own Special Versus
    // CSS: All-Star's roster (each coin placed adds a character, AllStarVs.asm) and the panels'
    // stamina HP. A match's setup writes them again (applyRules).
    static void cssSpecialRows()
    {
        u8* r = setRule();
        if (!r) return;
        const PPOM::Session& se = PPOM::g_block.session;
        for (int i = 0; i < PPOM::SPECIAL_ROWS; i++) {
            u8 v = se.rules.valid && se.special.rows[i] <= 2 ? se.special.rows[i] : 0;
            if (r[SPECIAL_ROWS_AT + i] != v) r[SPECIAL_ROWS_AT + i] = v;
        }
    }

    // The room's rules have this special row at `value`.
    static bool specialRowIs(int row, u8 value)
    {
        const PPOM::Session& se = PPOM::g_block.session;
        return se.rules.valid && se.special.rows[row] == value;
    }

    bool staminaOn()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        return se.rules.valid && se.special.rows[PPOM::SR_STAMINA] == 2;
    }

    bool stockControlOn()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        const PPOM::Rules& ru = se.rules;
        if (!ru.valid || !ru.stockControl || staminaOn() || Build::handicapIsBuffer()) return false;
        return ru.style == PPOM::STYLE_STOCK || (se.special.rows[PPOM::SR_ATTACK] == 2 && Build::pplusSpecial());
    }

    void applyRules(int stageKind)
    {
        static const u8 PPLUS_RULE[16] = {0x00, 0x00, 0x01, 0x00, 0x04, 0x00, 0x0A, 0x00,
                                          0x08, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00};
        u8* r = setRule();
        u8* m = menuRecord();
        if (!r || !m) return;
        u8 time = r[3], stocks = r[4], stockTime = r[8];
        const PPOM::Rules& ru = PPOM::g_block.session.rules;
        // (only the 16 bytes P+ writes: the set rule's size is not known, what follows may be other data)
        memcpy(r, PPLUS_RULE, sizeof(PPLUS_RULE));
        u8* st = stageSelData();
        if (ru.valid) {
            r[2] = (u8)((r[2] & ~7) | (ru.style & 7));     // m_rule
            r[4] = ru.stocks;
            r[6] = ru.damageRatio;
            r[8] = ru.timeMinutes;                         // time limit, every style (P+)
            r[9] = ru.teamAttack ? 1 : 0;
            r[0xA] = ru.pause ? 1 : 0;                     // 1 normal, 0 hold START
            const PPOM::Special& sp = PPOM::g_block.session.special;
            if (Build::lCancelRules()) {
                r[0xB] = ru.autoLCancel ? 1 : 0;
                r[0xC] = ru.inputAssist ? 1 : 0;
            } else {
                // Brawl's SCORE DISPLAY and DAMAGE GAUGE there (vBrawl, Combo Mode): the rules'
                r[0xB] = sp.scoreDisplay ? 1 : 0;
                r[0xC] = sp.hideDamage ? 0 : 1;
            }
            // P+'s STOCK CONTROL (+5, `m_handicap`: 2 on), stock matches only as its menu has it
            // (with regen its FRAME CONTROL, any style); each player's count is their match
            // player's +0x26 (OnlineMatch::setupMatch).
            r[5] = stockControlOn() ? 2 : 0;
            // P+'s Special Versus box (v9, docs/design/special-rules.md): the set rule's
            // +0x18..+0x1F, which Brawl's Special setup (OnlineMatch::setupMatch) and P+'s
            // special codes read; with stamina, P+'s STAMINA TYPE in the stage choice byte (+7).
            for (int i = 0; i < PPOM::SPECIAL_ROWS; i++) r[SPECIAL_ROWS_AT + i] = sp.rows[i] <= 2 ? sp.rows[i] : 0;
            if (sp.rows[PPOM::SR_STAMINA] == 2 && sp.staminaType >= 1 && sp.staminaType <= 5 && Build::pplusSpecial())
                r[7] = sp.staminaType - 1;
            m[0] = ru.itemFrequency;
            memcpy(m + ITEM_SWITCH, ru.itemSwitch, sizeof(ru.itemSwitch));
            // (the match's stage's own when the rules give it one: hazardStages)
            if (st) st[HAZARD] = PPOM::hazardsOn(ru, stageKind) ? 0 : 1;
        } else {
            for (int i = 0; i < PPOM::SPECIAL_ROWS; i++) r[SPECIAL_ROWS_AT + i] = 0;
            r[0xA] = (s.mode == PPOM::MODE_DIRECT) ? 1 : 0;   // m_allowPause
            // Auto L-cancel: the build's (layout.h; Cobalt's on), which its matches play too. This
            // is what the waiting room plays: it is set up from here, before any ticket's rules.
            r[0xB] = g_autoLCancelDefault && Build::lCancelRules() ? 1 : 0;
            // Where +0xC is Brawl's DAMAGE GAUGE (vBrawl, Combo Mode), PPLUS_RULE's 0 hid every
            // player's damage (bug report #528): ON, Brawl's default.
            if (!Build::lCancelRules()) r[0xC] = 1;
            m[0] = 0;                                          // item frequency: none
            memcpy(m + ITEM_SWITCH, PPLUS_ITEM_SWITCH, sizeof(PPLUS_ITEM_SWITCH));
            if (st) st[HAZARD] = 1;                            // hazards off
        }
        if (PPOM::g_block.debug.cfg & PPOM::CFG_TEST_RULES) {
            r[3] = time;            // tests: shorter games (harness ppom.test_rules)
            r[4] = stocks;
            r[8] = stockTime;
        }
        // (On the CSS, as when a room's rules menu opens, P1's line has the player's colour.)
        if (strcmp(Online::currentSceneName(), "scSelctCharacter") == 0) noteOwnSlotColour();
        int lines = codeMenuLines(1);                      // every Code Menu line at its default
        codeMenuOff();                                     // except activation and autosave: OFF
        runbackOff();                                      // and P+'s salty runback
        cssSlotColours();                                  // and the player's slot colour on P1
        PPOM::g_block.debug.scratch[3] = ((u32)lines << 16) | ((PPOM::g_block.debug.scratch[3] + 1) & 0xFFFF);
    }

    // ----------------------------------------------------------------------------------------
    // Status text: Slippi's CSS strings (LoadCSSText.asm:95-157) in the one text line the
    // Brawl CSS has (its rule line). Slippi shows three lines plus a hint; we show the line
    // that carries the state: "Select your character" -> "Press START to search/enter code"
    // -> "Searching for ..." -> "Connecting to ..." -> "Playing: <name>", errors in red.

    static const u32 QUIT_NOTICE_FRAMES = 300;   // 5 s

    static void setStatus(const char* text, bool red)
    {
        // Texts from Dolphin, the server and the opponent's name, UTF-8 (u16ToUtf8): no control
        // bytes (the message system reads them as commands), no character cut off at the end.
        char clean[sizeof(s.status)];
        int n = 0;
        for (; text[n] && n < (int)sizeof(clean) - 1; n++) {
            u8 c = (u8)text[n];
            clean[n] = (c < 0x20 || c == 0x7F) ? ' ' : (char)c;
        }
        if (text[n]) n = PPOM::utf8Fit(clean, n);
        clean[n] = 0;
        text = clean;
        if (strcmp(text, s.status) == 0 && red == s.statusRed) return;
        strncpy(s.status, text, sizeof(s.status) - 1);
        s.status[sizeof(s.status) - 1] = 0;
        s.statusRed = red;
        s.statusDirty = true;
    }

    static bool usesCode() { return s.mode == PPOM::MODE_DIRECT || s.mode == PPOM::MODE_TEAMS; }
    // Unranked and Ranked search from the waiting room (training_room.cpp); a replay never does.
    static bool usesWaitingRoom()
    {
        if (s.mode == PPOM::MODE_TWOS) return !s.playback;   // also from the party's CSS
        return (s.mode == PPOM::MODE_UNRANKED || s.mode == PPOM::MODE_RANKED) && !roomCss() && !s.playback;
    }

    static void updateRoomStatus();
    // Who quit the last game (noteQuit), shown over every line but an error for its first frames
    // back on the CSS, on every machine of the match.
    static bool quitNoticeShown()
    {
        if ((!s.quitNoticeFrames && !s.quitHold) || s.phase == PH_ERROR || s.roomError) return false;
        if (s.quitHold) {
            char buf[sizeof(s.quitNotice) + 32];
            const bool locked = roomCss() ? roomLockedForNext() : lockedForNext();
            sprintf(buf, "%s - %s", s.quitNotice, locked ? "Waiting on opponent" : "Press START");
            setStatus(buf, false);
        } else {
            setStatus(s.quitNotice, false);
        }
        // tests: the notice is on the status line (0x2000000) and whose (bits 26-27)
        PPOM::g_block.debug.scratch[10] = (PPOM::g_block.debug.scratch[10] & ~0xE000000u) | 0x2000000 |
                                          ((u32)s.quitNoticePort << 26);
        return true;
    }

    // Another player of the set is still on the results screen of the last game (LOCAL.resultsPorts):
    // the line says so, all the time once this player is locked in, else in turns with what they
    // are to do themselves. (A room's line is the server's, its panels say RESULTS.)
    static bool resultsStatus()
    {
        const u8 ports = PPOM::g_block.local.resultsPorts;
        if (!ports || s.phase != PH_CONNECTED) return false;
        if (!lockedForNext() && (PPOM::g_block.debug.frames / 150) % 2) return false;
        int who = -1, n = 0;
        for (int i = 0; i < PPOM::SESSION_PLAYERS; i++) {
            if (!((ports >> i) & 1)) continue;
            who = i;
            n++;
        }
        // (The one opponent as this player is to see them, "????" with Ranked Opponent: Blind;
        // SESSION has every real name.)
        char name[RoomCss::NAME_SIZE], buf[sizeof(s.peerName) + 32];
        name[0] = 0;
        if (s.mode == PPOM::MODE_TWOS) u16Name(name, PPOM::g_block.session.players[who].name);
        if (n > 1) sprintf(buf, "%d players are in results", n);
        else sprintf(buf, "%s is in results", name[0] ? name : s.peerName);
        setStatus(buf, false);
        return true;
    }

    static void updateStatus()
    {
        char buf[128];
        if (quitNoticeShown()) return;
        if (roomCss()) {
            updateRoomStatus();
            return;
        }
        switch (s.phase) {
        case PH_IDLE:
            if (s.mode == PPOM::MODE_TWOS && s.twosNoticeFrames && s.twosNotice[0]) {
                setStatus(s.twosNotice, false);   // the group's end, on the way to the party's CSS
                return;
            }
            if (s.mode == PPOM::MODE_RANKED && s.pingNoticeFrames && s.pingNotice[0]) {
                setStatus(s.pingNotice, false);   // the set's ping check ended it
                return;
            }
            if (s.codePreset && s.code[0]) {
                // The launcher's invite: the other player's code where Direct shows it.
                // (one line: "Select your character to play ABCD#123" wrapped and was cut off)
                sprintf(buf, selectedChar() < 0 ? "Select character vs %s" : "Press START to play %s", s.code);
                setStatus(buf, false);
            } else if (selectedChar() < 0) {
                setStatus("Select your character", false);
            } else if (s.paired) {
                // A search's match held here (a launcher search's, or one found in another game and
                // switched to): the search is on, START takes this character to it (board card,
                // 2026-12-08; docs/design/game-switch.md §4.3).
                setStatus("Searching... Press START", false);
            } else {
                setStatus(usesCode() ? "Press START to enter code" : "Press START to search", false);
            }
            return;
        case PH_SEARCHING:
            if (s.mode == PPOM::MODE_TWOS) twosSearchStatus(buf);
            else if (s.mode == PPOM::MODE_RANKED && s.pingNoticeFrames && s.pingNotice[0])
                sprintf(buf, "%s - Searching...", s.pingNotice);
            else sprintf(buf, "Searching for %s", usesCode() && s.code[0] ? s.code : "opponent");
            setStatus(buf, false);
            return;
        case PH_CONNECTING:
            if (s.mode == PPOM::MODE_TWOS) strcpy(buf, "Connecting...");
            else sprintf(buf, "Connecting to %s", usesCode() && s.code[0] ? s.code : "opponent");
            setStatus(buf, false);
            return;
        case PH_CONNECTED:
            if (resultsStatus()) return;
            if (s.mode == PPOM::MODE_TWOS) {
                twosConnectedStatus(buf, sizeof(buf));
                setStatus(buf, false);
                return;
            }
            // Ranked's game setup has its own line (whose turn it is, the opponent's character;
            // in a character step or after a desync, also once locked in: who is still choosing
            // or not ready yet, and the seconds left).
            if (rankedStep() && s.step.active && s.stepText[0] &&
                (!lockedForNext() || resumeStep() || s.step.type == PPOM::STEP_CHAR)) {
                setStatus(s.stepText, false);
                return;
            }
            // Slippi's lines when connected (LoadCSSText.asm): "Press START to lock in" /
            // "select stage", "Locked in" + "Waiting on opponent", and "Playing: <name>".
            // "Playing" once the match is set up: Direct's loser locks in first and then picks
            // the stage, so the others wait on the opponent until that pick.
            if (lockedForNext()) {
                const PPOM::Session& se = PPOM::g_block.session;
                int picker = otherPickerChoosing(false);
                if (se.state == PPOM::SS_MATCH_READY && se.game == s.lockedGame) {
                    sprintf(buf, "Playing: %s", s.peerName);
                    setStatus(buf, false);
                } else if (picker >= 0) {
                    sprintf(buf, "P%d choosing stage...", picker + 1);
                    setStatus(buf, false);
                } else {
                    setStatus("Waiting on opponent", false);
                }
            } else if (lockChar() < 0) {
                setStatus("Select your character", false);
            } else {
                setStatus("Press START to lock in", false);
            }
            return;
        case PH_ERROR:
        default:
            setStatus(s.error[0] ? s.error : "Error", true);
            return;
        }
    }

    // The status line: the rule line's own MuMsg window (MenSelchrRule's textN0), left-aligned,
    // whose font narrows to fit the window (MuMsg width mode 0). Long texts used to be squeezed
    // unreadably narrow (a 68-character server error at about a third of the font's width), so
    // the line is laid out here and never relies on the narrowing:
    //   - the window is widened over the whole bar: to the left over the hidden "2" rule numeral
    //     and mode title, to the right over the hidden ITEM / STAGE buttons (up to the screen's
    //     safe area). It then fits about 675 font units (about 38 average characters; 21 "W"s)
    //     at the font's normal size, against 352 for the rule line's own window;
    //   - a text that fits is printed as one line at the normal size;
    //   - a longer one is wrapped at a space onto two lines at 0.7 of the size (both lines inside
    //     the bar, the font's proportions kept), and if even that is too long, the second line
    //     is cut at a space and ends with "...".
    // The width is measured with the window's own font (ut::Font::GetGlyph through the Message,
    // the advance ms::CharWriter::Print uses; match_hud.cpp), in font units.
    //
    // MuMsg+0xC is its window settings (0x48 bytes each): +0x00 flags, +0x04..+0x10 the window
    // rect (x1, y1, x2, y2; y up), +0x2C line spacing (-1 = the font's), +0x30/+0x34 the font
    // scale x/y (MuMsg::beginPrint applies them with Message::setScale).
    struct WindowSetting {
        u32 flags;
        float x1, y1, x2, y2;
        u8 _14[0x2C - 0x14];
        float lineSpace;
        float scaleX, scaleY;
        u8 _38[0x48 - 0x38];
    };

    // Where the rule line's windows go: layout.h's g_cssPlaces, P+'s bar unless the build's
    // entry of mm's games table has its own (`layout.cssBar`: REX's art has a shorter bar further
    // left, its grid right under it). The windows hang from the bar's rule model
    // (MenSelchrRule, Build::cssModel), so a window unit is the same on each (about 0.62 px at
    // 828 wide). In window units (MuMsg+0xC), as the constants they were:
    //   [0] the status line's x1 (the rule window's own: -208 .. 144)
    //   [1] its x2 off a room, [2] in a room: up to the RULES button (rules_button.cpp, left of
    //       the ITEM / STAGE buttons; it was 222 / 530 before RULES)
    //   [3] the room's fit (font units): it decides where a line ends (the window does not cut
    //       it): a font unit is about 1.5 px at 2000 wide ("Waiting for players" 318 units), and
    //       the room's line has about 570 px from its start to RULES
    //   [4] [5] the own code's x1 x2, [6] its y offset from the status line
    //   [7] [8] the room host's x1 x2, [9] its y (below the bar's middle; y grows down)
    //   [10] [11] the room's play line's x1 x2, [12] its y
    //   [13] the size of the text in windows 1-7
    // Not const: tests move a place and see the windows follow (cssPlaceChanged).
}
namespace OnlineMenu {
    static const float* cssPlace() { return g_cssPlaces; }
    // The row's values as last laid out, and the room's lines' colour and column (g_cssText): a
    // change re-attaches and reprints the windows.
    static float s_placeSeen[14 + 5];
    static bool cssPlaceChanged()
    {
        const float* p = cssPlace();
        bool changed = false;
        for (int i = 0; i < 14 + 5; i++) {
            float v = i < 14 ? p[i] : g_cssText[i - 14];
            if (s_placeSeen[i] != v) changed = true;
            s_placeSeen[i] = v;
        }
        return changed;
    }
    static const float WRAP_SCALE = 0.7f;
    // A text too wide for one line at scale 1 is one line, smaller (down to this), rather than
    // two lines at WRAP_SCALE (staging feedback 2026-10-12: "Press START to select stage" on two
    // lines in a room). Down to the two lines' own size (2026-10-19: "sarahkitty3 quit
    // - Press START" broke onto two lines at 0.75; two lines are only for what one line at that
    // size can't hold).
    static const float ONE_LINE_MIN = WRAP_SCALE;
    static const float WRAP_LINE_SPACE = 22.0f; // two lines at 0.7 inside the bar
    static const float WRAP_Y = 27.0f;          // the rule window's own is +-18.4
    // Font units that fit in the widened window at scale 1: at scale 1 a font unit is a window
    // unit (measured live, docs/game-code.md §6); a few units of margin.
    static const int STATUS_FIT = 640;

    static WindowSetting* cssWindowSetting()
    {
        if (!s.cssMsg) return NULL;
        u32 ws = *(u32*)((u8*)s.cssMsg + 0xC);
        if (!isPtr(ws) || s.cssWindow >= *(u32*)((u8*)s.cssMsg + 0x10)) return NULL;
        return (WindowSetting*)(ws + 0x48 * s.cssWindow);
    }

    // Width of `text` in the status font's units, and the advance of each character into `adv`.
    // (UTF-8: a character's advance is on its first byte, its other bytes advance 0)
    static int statusWidths(const char* text, int len, int* adv)
    {
        void* message = s.cssMsg ? s.cssMsg->m_message : NULL;
        void* font = message ? *(void**)((u8*)message + 0x48) : NULL;
        if (!isPtr((u32)font) || !isPtr(*(u32*)font)) font = NULL;
        int w = 0;
        for (int i = 0; i < len;) {
            int at = i;
            u16 ch = PPOM::utf8Next(text, &i);
            if (i > len) i = len;
            int a = 30;   // no font yet: a typical glyph
            if (font) {
                typedef void (*GetGlyphFn)(void* font, void* out, u16 ch);
                GetGlyphFn getGlyph = (GetGlyphFn)(*(u32*)(*(u32*)font + 0x50));
                u8 glyph[0x40];
                memset(glyph, 0, sizeof(glyph));
                getGlyph(font, glyph, ch);
                a = (s8)glyph[6];
            }
            if (adv) {
                adv[at] = a;
                for (int k = at + 1; k < i; k++) adv[k] = 0;
            }
            w += a;
        }
        return w;
    }

    // Layouts of the status line (layoutStatus).
    enum { LAYOUT_ONE = 1, LAYOUT_TWO = 2, LAYOUT_ONE_SMALL = 3 };

    // A line break a server text asks for ('\n' in the mailbox's error text, which u16ToUtf8
    // would make a '?' and setStatus a space): kept in the status as U+2028 (LINE SEPARATOR,
    // UTF-8 E2 80 A8), where layoutStatus breaks the line (messages.rs NO_OPPONENT, "No opponent
    // in range" / "Try making a room", 2026-10-29).
    static const u16 STATUS_BREAK = 0x2028;
    static int findBreak(const char* text, int len)
    {
        for (int i = 0; i + 2 < len; i++)
            if ((u8)text[i] == 0xE2 && (u8)text[i + 1] == 0x80 && (u8)text[i + 2] == 0xA8) return i;
        return -1;
    }

    // Lay the status out into `out` (room for 164 bytes): one line at the normal size if it
    // fits; one line made smaller to fit if it fits at ONE_LINE_MIN; else two lines at WRAP_SCALE, split at the space that makes the longer line
    // shortest; a single word too long for the normal size: one small line; a text too long
    // even for two small lines: the first line as much as fits (cut at a space), the second
    // cut at a space and ended with "...".
    // A STATUS_BREAK: two small lines there when both fit, else it is a space.
    static int layoutStatus(const char* text, char* out, int fit)
    {
        static const int MAX = 159;
        int adv[MAX];
        int len = (int)strlen(text);
        if (len > MAX) len = PPOM::utf8Fit(text, MAX);
        char flat[MAX + 1];
        int br = findBreak(text, len);
        if (br >= 0) {
            memcpy(flat, text, br);
            flat[br] = ' ';
            memcpy(flat + br + 1, text + br + 3, len - br - 3);
            len -= 2;
            flat[len] = 0;
            text = flat;
            int wide = (int)(fit / WRAP_SCALE);
            if (statusWidths(text, br, NULL) <= wide && statusWidths(text + br + 1, len - br - 1, NULL) <= wide) {
                memcpy(out, text, len + 1);
                out[br] = '\n';
                return LAYOUT_TWO;
            }
        }
        int total = statusWidths(text, len, adv);
        memcpy(out, text, len);
        out[len] = 0;
        if (total <= fit) return LAYOUT_ONE;
        if (total * ONE_LINE_MIN <= fit) return LAYOUT_ONE_SMALL;
        int wide = (int)(fit / WRAP_SCALE);
        // Balanced split: line 1 = [0, i), line 2 = (i, len) for a space at i.
        int best = -1, bestMax = 0x7FFFFFFF, left = 0;
        for (int i = 0; i < len; i++) {
            if (text[i] == ' ') {
                int right = total - left - adv[i];
                int m = left > right ? left : right;
                if (left <= wide && right <= wide && m < bestMax) {
                    best = i;
                    bestMax = m;
                }
            }
            left += adv[i];
        }
        if (best >= 0) {
            out[best] = '\n';
            return LAYOUT_TWO;
        }
        if (total <= wide) return LAYOUT_ONE_SMALL;
        // Too long: fill line 1 (cut at a space), then line 2 with "...".
        int w = 0, a = 0, cut = -1;
        while (a < len && w + adv[a] <= wide) {
            if (text[a] == ' ') cut = a;
            w += adv[a++];
        }
        if (cut > 0 && a < len) a = cut;
        int o = a;
        out[o++] = '\n';
        int r = a;
        while (r < len && text[r] == ' ') r++;
        int room = wide - statusWidths("...", 3, NULL);
        int b = r;
        w = 0;
        cut = -1;
        while (b < len && w + adv[b] <= room) {
            if (text[b] == ' ') cut = b;
            w += adv[b++];
        }
        if (b < len && cut > r) b = cut;
        while (b > r && (text[b - 1] == ' ' || text[b - 1] == '.' || text[b - 1] == ',')) b--;
        memcpy(out + o, text + r, b - r);
        o += b - r;
        memcpy(out + o, "...", 4);
        return LAYOUT_TWO;
    }

    // The player's own connect code (Slippi's CSS shows it in Direct: LoadCSSText.asm "Set to 2
    // to display connect code (for direct only)"; ours in both code-based modes, Direct and
    // Teams), so that it can be told to a friend: at the top between LEAVE and the status line,
    // in the rule line's font. It is window 1 of the rule line's MuMsg (muSelCharTask+0x5C4,
    // 8 windows, only window 0 used), attached to the same node (MenSelchrRule textN0, with
    // MuMsg::attachScnMdlSimple as the CSS attaches window 0, at the same size) and placed left
    // of the bar, right-aligned against it. The code comes from GET_ONLINE_STATUS (Dolphin
    // reads it from user.json), which the menus ask for.
    // In Ranked the same window shows the player's rating instead (Slippi's CSS shows the rank
    // there): the Elo number and, after a set, its change, e.g. "1523 (+14)"; "????" while placing.
    static const u32 OWN_WINDOW = 1;
    static char s_roomTop[24];
    // The Unranked / Ranked CSS of a search (not a room's, a replay's or a paired search's, which
    // plays the one game mm holds the opponent in).
    static bool queueCss()
    {
        return (s.mode == PPOM::MODE_UNRANKED || s.mode == PPOM::MODE_RANKED) && !roomCss() && !s.playback &&
               !s.paired;
    }
    // Its search plays several games (the launcher's list, not cut to this game only).
    static bool severalGames() { return queueCss() && s.gamesCount > 1 && !s.gamesOnly; }
    // The search has found its opponent (a Ranked set's steps, an Unranked game being set up): the
    // character select is for the match in this game, so the games button, the games line and
    // RANKED / UNRANKED are gone (board card, 2026-12-09: the button covered Ranked game 1's
    // "Opponent: <name> - Press START (29)" in the bar).
    static bool searchMatched() { return s.phase == PH_CONNECTING || s.phase == PH_CONNECTED; }
    // The games button is up: a list of more than one game, no match found, no code being typed.
    static bool gamesButtonShown()
    {
        return queueCss() && s.gamesCount > 1 && !searchMatched() && !CodeEntry::active();
    }
    static int roomVisibility(const PPOM::Session& se);
    // In an invite-only room (rooms.md §1.5): the top window shows nothing.
    static bool inInviteOnlyRoom()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        return roomCss() && (se.roomFlags & PPOM::RF_IN) && PPOM::g_block.local.room == PPOM::RP_IN &&
               roomVisibility(se) == 3;
    }
    static const char* ownText()
    {
        if (roomCss()) {
            // The room's code where Direct shows the player's own: "KFQB Public" / "KFQB Private"
            // (rooms.md #5, #17). An invite-only room (rooms.md §1.5): nothing, its code lets nobody
            // in. Not in a room: the player's own connect code, as Direct.
            const PPOM::Session& se = PPOM::g_block.session;
            if (inInviteOnlyRoom()) return "";
            if ((se.roomFlags & PPOM::RF_IN) && PPOM::g_block.local.room == PPOM::RP_IN) {
                int n = 0;
                for (int i = 0; i < 4; i++) {
                    char ch = se.roomCode[i];
                    if (ch >= 'A' && ch <= 'Z') s_roomTop[n++] = ch;
                }
                if (n == 4) {
                    s_roomTop[n] = 0;   // Public / Private and the mode: roomButtons
                    return s_roomTop;
                }
            }
            return s.ownCode;
        }
        if (usesCode()) return s.ownCode;
        // A search of several games: no one rating (each game has its own), the mode instead
        // (docs/design/game-switch.md §4.1; WAITING / ROOM, then RANKED / QUEUE, until board
        // card 2026-12-09). One line, at the rating's size (ownLook fits it beside the games button).
        if (severalGames() && !searchMatched()) return s.mode == PPOM::MODE_RANKED ? "RANKED" : "UNRANKED";
        if (s.mode == PPOM::MODE_RANKED) return s.rankText;
        return "";
    }
    static void printCssStatus();
    // How a two-line text sits in the own window (its scale, from the window's own, and a nudge
    // down), and the games line (how far below the room's ruleset line, under Brawl's READY TO
    // FIGHT banner, which covers that one as soon as a character is placed; its scale). A table so
    // that tests can try other values without a build (harness/tests/test_search_games.py).
    // [4]: the line's place on REX's character select (a build whose layout places the room's
    // buttons as words, g_cssTextButtons), whose own READY TO FIGHT is smaller and the REX logo
    // close under it: the line between the two.
    // [5]: the own window's left edge (x1, window units) while the games button shows: the button
    // sits left of it, next to LEAVE (rules_button.cpp g_gamesButton), so a rating with its change
    // ("1523 (+14)") is drawn smaller to fit there instead of running under the button. Used when it is
    // right of the build's own x1 (cssPlace() [4]).
    extern "C" float g_gamesLook[6] = {0.5f, 3.0f, 70.0f, 0.6f, 56.0f, -530.0f};
    static float s_ownBaseScale = 0.0f;
    static float s_ownLook[4] = {0.0f, 0.0f, 0.0f, 0.0f};
    static int widestLine(const char* text);
    // The Ranked rating on a plate in the build's status bar's look, its rank badge over the plate's
    // left end (bug report #884; RoomBar::rankPlate draws them, the number too: the own window has
    // nothing meanwhile), the pair in the own window's span (LEAVE's right edge to the bar's, the free
    // space P+'s bar has there). g_rankLook: window units to the character select's hand units, which
    // the plate is drawn in: hand x = [0] + x / [1] (measured on P+'s bar; the windows hang from the
    // bar's rule model on every build).
    extern "C" float g_rankLook[2] = {16.69f, 16.16f};
    static bool badgeWanted(const char* text)
    {
#ifdef WII_NATIVE
        return false;
#endif
        return s.mode == PPOM::MODE_RANKED && s.rankBadge != 0 && text == s.rankText && !roomCss() &&
               !gamesButtonShown();
    }
    // The own window's scale and place for `text`: two lines smaller. While the
    // games button shows, the window starts right of it and a wider text is drawn smaller to fit
    // (the window itself does not narrow it: "1523 (-114)" ran on over the button and LEAVE).
    static bool ownLook(WindowSetting* ws, const char* text)
    {
        bool two = false;
        for (const char* q = text; *q; q++) if (*q == '\n') two = true;
        const float* place = cssPlace();
        float scale = s_ownBaseScale * (two ? g_gamesLook[0] : 1.0f);
        float dy = two ? g_gamesLook[1] : 0.0f;
        float x1 = place[4];
        if (gamesButtonShown() && g_gamesLook[5] > place[4]) {
            x1 = g_gamesLook[5];
            const int widest = widestLine(text);
            if (widest > 0 && widest * scale > place[5] - x1) scale = (place[5] - x1) / (float)widest;
        }
        const float x2 = place[5];
        if (scale == s_ownLook[0] && dy == s_ownLook[1] && x1 == s_ownLook[2] && x2 == s_ownLook[3]) return false;
        s_ownLook[0] = scale;
        s_ownLook[1] = dy;
        s_ownLook[2] = x1;
        s_ownLook[3] = x2;
        ws->x1 = x1;
        ws->x2 = x2;
        ws->scaleX = ws->scaleY = scale;
        ws->y1 = s.windowY1 + place[6] + dy;
        ws->y2 = s.windowY2 + place[6] + dy;
        return true;
    }
    static WindowSetting* ownWindow()
    {
        return (WindowSetting*)(*(u32*)((u8*)s.cssMsg + 0xC) + 0x48 * OWN_WINDOW);
    }
    static void showOwnText();
    // The own window's text, or a Ranked rating's plate (g_rankLook).
    static void showOwnCode()
    {
        showOwnText();
        const char* text = ownText();
        if (!s.cssMsg || !s.ownShown || !badgeWanted(text)) {
            RoomBar::rankPlate(0, NULL, 0.0f, 0.0f);
            return;
        }
        const float* place = cssPlace();
        RoomBar::rankPlate(s.rankBadge, text, g_rankLook[0] + place[4] / g_rankLook[1],
                           g_rankLook[0] + place[5] / g_rankLook[1]);
    }
    static void showOwnText()
    {
        // The build's places changed (tests move them): every window of the bar again.
        if (cssPlaceChanged() && s.haveWindow && s.cssMsg) {
            s.ownShown = false;
            s.roomBtnsShown = false;
            printCssStatus();
        }
        const char* ownTextNow = ownText();
        RoomBar::code(roomCss() ? ownTextNow : "");
        // (the room's bar shows the code: the window has nothing)
        // (a Ranked rating on its plate: rankPlate draws it)
        const char* text = (RoomBar::on() && ownTextNow[0]) || badgeWanted(ownTextNow) ? " " : ownTextNow;
        if (!s.cssMsg) return;
        if (!text[0]) {
            // The room became invite only: its code goes (other empty texts keep what is shown).
            if (s.ownShown && s.ownPrinted[0] && inInviteOnlyRoom()) {
                s.cssMsg->printf(OWN_WINDOW, "%s", " ");
                s.ownPrinted[0] = 0;
            }
            return;
        }
        if (s.ownShown) {
            if (ownLook(ownWindow(), text) || strcmp(text, s.ownPrinted) != 0) {
                s.cssMsg->printf(OWN_WINDOW, "%s", text);
                strncpy(s.ownPrinted, text, sizeof(s.ownPrinted) - 1);
            }
            return;
        }
        // Attached only once the CSS has printed its rule line (the status window is known):
        // attached earlier, while the CSS was still being built, the window once stayed a small
        // left-aligned overlay over LEAVE (found live on a first Direct CSS after boot; staging
        // feedback 2026-10-10: "KITY#371" over LEAVE).
        if (!s.haveWindow) return;
        MuMsg* m = s.cssMsg;
        u8* task = cssTask();
        u32 obj = (u32)Build::cssModel(task, RULE_MODEL);   // the rule line's model
        u32 mdl = isPtr(obj) ? *(u32*)(obj + 0x10) : 0;
        u8* message = (u8*)m->m_message;
        u32 bufs = isPtr((u32)message) ? *(u32*)(message + 0x1D8) : 0;
        if (!isPtr(mdl) || !isPtr(bufs) || *(u32*)((u8*)m + 0x10) <= OWN_WINDOW) return;
        float size = *(float*)(*(u32*)bufs + 0x28);   // window 0's (Message::attachMsgBuf)
        // (Again after the places changed: taken off the model first, bug report #812.)
        Online::attachMsgWindow(m, OWN_WINDOW, mdl, 0, size);   // MuMsg::attachScnMdlSimple
        WindowSetting* ws = (WindowSetting*)(*(u32*)((u8*)m + 0xC) + 0x48 * OWN_WINDOW);
        const float* place = cssPlace();
        ws->x1 = place[4];
        ws->x2 = place[5];   // a room's code lined up as the connect code
        ws->y1 = s.windowY1 + place[6];
        ws->y2 = s.windowY2 + place[6];
        if (place[13] != 1.0f) ws->scaleX = ws->scaleY = place[13];
        s_ownBaseScale = ws->scaleX;
        s_ownLook[0] = s_ownLook[1] = s_ownLook[2] = s_ownLook[3] = -1.0f;
        ownLook(ws, text);
        m->setAlignMode(OWN_WINDOW, MuMsg::Align_Right);
        m->setFontColor(OWN_WINDOW, 0xFF, 0xFF, 0xFF, 0xFF);
        m->printf(OWN_WINDOW, "%s", text);
        strncpy(s.ownPrinted, text, sizeof(s.ownPrinted) - 1);
        s.ownShown = true;
        PPOM::g_block.debug.scratch[12] |= 0x80000000u;   // tests: the own code is shown
    }

    // The colour a line of the CSS's messages starts with (its tags: 0x12 and 0x0D styles, 0x0C the
    // RGBA), black without one: P+'s rule line is black on its light bar, Brawl Minus's white on a
    // dark one.
    static u32 lineColourOf(const void* msbin, u32 line)
    {
        int len = 0;
        const u8* p = (const u8*)Online::msbinLine(msbin, (int)line, &len);
        for (int i = 0; p && i + 5 <= len;) {
            if (p[i] == 0x0C) return ((u32)p[i + 1] << 24) | ((u32)p[i + 2] << 16) | ((u32)p[i + 3] << 8) | p[i + 4];
            if (p[i] == 0x12) i += 2;
            else if (p[i] == 0x0D) i += 3;
            else break;
        }
        return 0x000000FF;
    }

    // MuMsg::printf does not apply the msbin's style tags, so set the colour (the original
    // line's, red for errors).
    static void printCssStatus()
    {
        if (s.statusRed) {
            s.cssMsg->setFontColor(s.cssWindow, 255, 0, 0, 255);   // Slippi's error red FF0000FF
        } else {
            const u32 c = s.lineColour;
            s.cssMsg->setFontColor(s.cssWindow, (u8)(c >> 24), (u8)(c >> 16), (u8)(c >> 8), (u8)c);
        }
        WindowSetting* ws = cssWindowSetting();
        char text[164];
        int layout = LAYOUT_ONE;
        if (ws) {
            if (!s.haveWindow) {
                s.haveWindow = true;
                s.windowY1 = ws->y1;
                s.windowY2 = ws->y2;
                s.windowLineSpace = ws->lineSpace;
            }
            const float* place = cssPlace();
            ws->x1 = place[0];
            ws->x2 = roomCss() && roomIn() ? place[2] : place[1];
            int fit = roomCss() && roomIn() ? (int)place[3] : STATUS_FIT;
            layout = layoutStatus(s.status, text, fit);
            bool two = layout == LAYOUT_TWO;
            // one small line: as large as fits (at least WRAP_SCALE: a single long word, or
            // ONE_LINE_MIN)
            int total = statusWidths(s.status, (int)strlen(s.status), NULL);
            float small = total > 0 ? (float)fit / (float)total : WRAP_SCALE;
            if (small > 1.0f) small = 1.0f;
            if (small < WRAP_SCALE) small = WRAP_SCALE;
            ws->scaleX = ws->scaleY = layout == LAYOUT_ONE ? 1.0f : layout == LAYOUT_ONE_SMALL ? small : WRAP_SCALE;
            ws->lineSpace = two ? WRAP_LINE_SPACE : s.windowLineSpace;
            ws->y1 = two ? WRAP_Y : s.windowY1;
            ws->y2 = two ? -WRAP_Y : s.windowY2;
        } else {
            strncpy(text, s.status, sizeof(text) - 1);
            text[sizeof(text) - 1] = 0;
        }
        // tests: the layout << 24 | the text's width in font units
        PPOM::g_block.debug.scratch[14] = ((u32)layout << 24) |
                                          ((u32)statusWidths(s.status, (int)strlen(s.status), NULL) & 0xFFFFFF);
        RoomBar::status(s.status, s.statusRed);
        s.cssMsg->printf(s.cssWindow, "%s", RoomBar::on() ? " " : text);   // (the room's bar shows it)
    }

    // ----------------------------------------------------------------------------------------

    // ----------------------------------------------------------------------------------------
    // Lock the character while locked in (Slippi PreventAPressCharUnselect.asm and
    // PreventBPressCharUnselect.asm: on the online CSS, while MSRB_IS_LOCAL_PLAYER_READY, i.e.
    // from the lock-in that starts a search until CLEANUP_CONNECTION clears it, A and B on the
    // character do nothing, nor does a costume change (PreventColorChange.asm); holding B to
    // leave still works). Brawl's CSS handles one player's
    // pad in sel_char+0x6FFC (pad = getSysPadStatus copy at sp+0x48):
    //   +0x726C  r29 = B pressed this frame; +0x74F4.. uses it to take the coin back to the hand
    //   +0x75B4  hand over the character grid: +0x8500 handles A (drop the held coin on a
    //            character, or pick up a placed coin)
    // Holding B to leave is the hand's own counter (sel_char+0x1B794, held B from the sys pad),
    // which is not touched, and A on LEAVE and the other buttons goes through +0x7A94/+0x883C.

    // +0x726C `rlwinm r29,r0,23,31,31`: B pressed, unless locked. Back to +0x7270.
    __attribute__((naked)) void cssBPressed()
    {
        asm volatile(
            "rlwinm 29, 0, 23, 31, 31\n\t"
            "lis 12, g_onlineCssLock@ha\n\t"
            "lbz 12, g_onlineCssLock@l(12)\n\t"
            "cmpwi 12, 0\n\t"
            "beq 1f\n\t"
            "li 29, 0\n\t"
            "1:\n\t"
            "lis 12, 0x8068\n\t"
            "ori 12, 12, 0x9B34\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // +0x7280 `cmpwi r27,0`: r27/r3 are the two costume buttons (X/Y on the GameCube pad,
    // sel_char+0x19508/+0x19604); +0x7290..+0x74F0 changes the costume. Slippi blocks that too
    // while locked in (PreventColorChange.asm): go straight to the B part at +0x74F4. In TEAMS
    // with the teams' costumes the press is noted for tickRoom, which picks the next or previous
    // shade of the team's colour (r27 the next, the button Brawl's team battle calls incTeamColor
    // for at +0x72F4, r3 the previous, decTeamColor's), and Brawl's costume change is skipped.
    // (r0 is dead here: loaded at +0x7264 for +0x726C, again at +0x729C and +0x74FC.)
    __attribute__((naked)) void cssCostume()
    {
        asm volatile(
            "lis 12, g_onlineCssLock@ha\n\t"
            "lbz 12, g_onlineCssLock@l(12)\n\t"
            "cmpwi 12, 0\n\t"
            "bne 1f\n\t"
            "lis 12, g_cssTeamColours@ha\n\t"
            "lbz 12, g_cssTeamColours@l(12)\n\t"
            "cmpwi 12, 0\n\t"
            "beq 3f\n\t"
            "li 0, 0\n\t"
            "cmpwi 3, 0\n\t"
            "beq 4f\n\t"
            "li 0, 0xFF\n\t"
            "4:\n\t"
            "cmpwi 27, 0\n\t"
            "beq 5f\n\t"
            "li 0, 1\n\t"
            "5:\n\t"
            "cmpwi 0, 0\n\t"
            "beq 1f\n\t"
            "lis 12, g_cssTeamStep@ha\n\t"
            "stb 0, g_cssTeamStep@l(12)\n\t"
            "b 1f\n\t"
            "3:\n\t"
            "cmpwi 27, 0\n\t"
            "lis 12, 0x8068\n\t"
            "ori 12, 12, 0x9B48\n\t"
            "mtctr 12\n\t"
            "bctr\n\t"
            "1:\n\t"
            "lis 12, 0x8068\n\t"
            "ori 12, 12, 0x9DB8\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // +0x75B4 `mr r3,r24`, the start of `coinAPress(task, port, pad)`'s call: skip the call
    // (to +0x75E8, the function's exit) when locked, else carry on at +0x75B8.
    __attribute__((naked)) void cssCoinAPress()
    {
        asm volatile(
            "lis 12, g_onlineCssLock@ha\n\t"
            "lbz 12, g_onlineCssLock@l(12)\n\t"
            "cmpwi 12, 0\n\t"
            "bne 1f\n\t"
            "mr 3, 24\n\t"
            "lis 12, 0x8068\n\t"
            "ori 12, 12, 0x9E7C\n\t"
            "mtctr 12\n\t"
            "bctr\n\t"
            "1:\n\t"
            "lis 12, 0x8068\n\t"
            "ori 12, 12, 0x9EAC\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // Any costume in a team battle (the user's, 2026-10-12: a room's team battle gave everyone
    // their team's costume, whatever they had picked). Brawl's team battle CSS (task+0x5C8) ties
    // the costume to the team: A on the player's own panel (hand target 0x1B) cycles team and
    // P+'s team set (area+0x1C0, +0x1C4) instead of the costume, and every portrait is drawn in
    // the team's costume (setCharPic's isTeam). Online the costume stays the player's own pick
    // and the team is the room's, so:
    // sel_char+0x88B4 `lbz r0,0x5C8(r27)`, the panel click's "team battle?" test (team: on at
    // +0x88C0, else the costume at +0x8A24, as in a free-for-all): online, the costume; in a
    // team room the next team, as P+'s own team battle with the players' costumes (task+0x5CB
    // 2, its VERSUS button's rainbow TEAM BATTLE, where X / Y change the costume; the user's,
    // 2026-10-15, after bug #22: a P+ player pressed X / Y for a colour and changed team), sent
    // by tickRoom (g_cssPanelTeam), the click itself doing nothing more (the exit). While
    // locked in, nothing (the function's exit, +0x95A0), as X / Y (cssCostume): the click
    // changed the costume shown but not the one locked in (harness, 2026-10-12; FFA too).
    __attribute__((naked)) void cssPanelClick()
    {
        asm volatile(
            "lis 12, g_onlineCssLock@ha\n\t"
            "lbz 12, g_onlineCssLock@l(12)\n\t"
            "cmpwi 12, 0\n\t"
            "bne 2f\n\t"
            "lis 12, g_onlineCss@ha\n\t"
            "lbz 12, g_onlineCss@l(12)\n\t"
            "cmpwi 12, 0\n\t"
            "bne 1f\n\t"
            "lbz 0, 0x5C8(27)\n\t"
            "lis 12, 0x8068\n\t"
            "ori 12, 12, 0xB17C\n\t"
            "mtctr 12\n\t"
            "bctr\n\t"
            "1:\n\t"
            "lis 12, g_cssTeamRoom@ha\n\t"
            "lbz 12, g_cssTeamRoom@l(12)\n\t"
            "cmpwi 12, 0\n\t"
            "beq 3f\n\t"
            "li 0, 1\n\t"
            "lis 12, g_cssPanelTeam@ha\n\t"
            "stb 0, g_cssPanelTeam@l(12)\n\t"
            "b 2f\n\t"
            "3:\n\t"
            "lis 12, 0x8068\n\t"
            "ori 12, 12, 0xB2E8\n\t"
            "mtctr 12\n\t"
            "bctr\n\t"
            "2:\n\t"
            "lis 12, 0x8068\n\t"
            "ori 12, 12, 0xBE64\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // Every frame the character select looks up the tile a placed coin is on (r31) and gives the
    // panel (r27) that character when it has another: sel_char+0x6D24 `lwz r0,0x1B8(r27)`, the
    // panel's. While the panel shows a random filter's draw (showDraw) the coin is on '?', and the
    // answer is RANDOM, so the game leaves the panel alone. Back at +0x6D28, the compare.
    __attribute__((naked)) void cssCoinTile()
    {
        asm volatile(
            "lis 12, g_drawArea@ha\n\t"
            "lwz 12, g_drawArea@l(12)\n\t"
            "lwz 0, 0x1B8(27)\n\t"
            "cmplw 12, 27\n\t"
            "bne 1f\n\t"
            "li 0, 0x29\n\t"
            "1:\n\t"
            "lis 12, 0x8068\n\t"
            "ori 12, 12, 0x95EC\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // Every frame too, placed coins are kept apart, each inside the tile of its panel's character
    // (r5): with a random filter's draw on the panel the coin went from '?' to that character's
    // tile, and stayed there with the lock-in taken back. sel_char+0xA2E0 `cmpwi r5,0x28`, the
    // instruction after the load of the character (P+ has a hook on the load); the coin is r23,
    // its panel +0x14. Back at +0xA2E4.
    __attribute__((naked)) void cssCoinHome()
    {
        asm volatile(
            "lis 12, g_drawArea@ha\n\t"
            "lwz 12, g_drawArea@l(12)\n\t"
            "lwz 11, 0x14(23)\n\t"
            "cmplw 12, 11\n\t"
            "bne 1f\n\t"
            "li 5, 0x29\n\t"
            "1:\n\t"
            "lis 12, 0x8069\n\t"
            "addi 12, 12, -0x3458\n\t"
            "mtctr 12\n\t"
            "cmpwi 5, 0x28\n\t"
            "bctr\n\t");
    }

#ifndef WII_NATIVE   // (skins: a console has none)
    // incCharColorNo / decCharColorNo (sel_char+0x17968 / +0x17A7C) step over a costume that another
    // panel shows of the same character. Not when that panel shows a skin (SKINS panels, 1 + the slot): the
    // slot is this machine's own for it, and this player picks the same skin there (the later of the two
    // gets the clash's shade in the match). `cmpwi r0,0` at +0x17A14 / +0x17B24: r0 1 taken, r26 the
    // costume tried; r11, r12 and ctr are free. P+'s hooks are at +0x17A1C / +0x17B2C, after it.
#define CSS_COSTUME_TAKEN(back)               \
    asm volatile(                             \
        "cmpwi 0, 0\n\t"                      \
        "beq 2f\n\t"                          \
        "lis 12, g_onlineCss@ha\n\t"          \
        "lbz 12, g_onlineCss@l(12)\n\t"       \
        "cmpwi 12, 0\n\t"                     \
        "beq 2f\n\t"                          \
        "lis 12, g_cssSkinPanels@ha\n\t"      \
        "lwz 12, g_cssSkinPanels@l(12)\n\t"   \
        "lwz 12, 0(12)\n\t"                   \
        "1:\n\t"                              \
        "cmpwi 12, 0\n\t"                     \
        "beq 2f\n\t"                          \
        "rlwinm 11, 12, 0, 24, 31\n\t"        \
        "addi 11, 11, -1\n\t"                 \
        "srwi 12, 12, 8\n\t"                  \
        "cmpw 11, 26\n\t"                     \
        "bne 1b\n\t"                          \
        "li 0, 0\n\t"                         \
        "2:\n\t"                              \
        "lis 12, 0x8069\n\t"                  \
        "ori 12, 12, " back "\n\t"            \
        "mtctr 12\n\t"                        \
        "cmpwi 0, 0\n\t"                      \
        "bctr\n\t")
    __attribute__((naked)) void cssNextCostumeTaken() { CSS_COSTUME_TAKEN("0xA2DC"); }
    __attribute__((naked)) void cssPrevCostumeTaken() { CSS_COSTUME_TAKEN("0xA3EC"); }

#endif
    // setCharPic(area, css, kind, costume, isTeam, team, teamSet), sel_char+0x14B68 (0x8069742C)
    // `stwu r1,-0x80(r1)`, its first instruction: online, isTeam (r7) 0, so the portrait is the
    // costume's (with isTeam it is findCharTeamColorNo's, the team's). Back at +0x14B6C.
    // While g_cssPicHold (a room panel's showTeam with another player number, RoomCss's
    // showTeamAt) it returns at once: no picture.
    __attribute__((naked)) void cssCharPic()
    {
        asm volatile(
            "lis 12, g_cssPicHold@ha\n\t"
            "lbz 12, g_cssPicHold@l(12)\n\t"
            "cmpwi 12, 0\n\t"
            "bnelr\n\t"
            "lis 12, g_onlineCss@ha\n\t"
            "lbz 12, g_onlineCss@l(12)\n\t"
            "cmpwi 12, 0\n\t"
            "beq 1f\n\t"
            "li 7, 0\n\t"
            "1:\n\t"
            "stwu 1, -0x80(1)\n\t"
            "lis 12, 0x8069\n\t"
            "ori 12, 12, 0x7430\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // The CSS's ITEM and STAGE buttons (hand buttons 0x19 and 0x1A) open P+'s item switch
    // (frequency and item switches) and its random stage switch with the hazard switch, all of
    // which change the match on the machine where they are set. Online nothing in the rules is
    // the player's choice (Slippi), so on the online CSS they are hidden (hideHeaderArt) and A
    // where they were does nothing.
    // muSelCharTask::buttonProcInAllArea, sel_char+0x7CCC `cmpwi r29,0x19` (r29 = the button):
    // 0x19 -> open the item switch (+0x105D8 with 1), 0x1A -> the stage switch (with 2), else on
    // at +0x7D10. Ours: the two buttons go to the function's exit (+0x8334) instead.
    extern "C" void pponline_cssLockedButton(u32 button)
    {
        if (roomCss()) s_headerPress = (u8)button;   // the room's buttons (tickRoom)
        PPOM::g_block.debug.scratch[15] = (PPOM::g_block.debug.scratch[15] & ~0xFFu) |
                                          ((PPOM::g_block.debug.scratch[15] + 1) & 0xFF);
    }
    __attribute__((naked)) void cssSwitchButtons()
    {
        asm volatile(
            "lis 12, g_onlineCss@ha\n\t"
            "lbz 12, g_onlineCss@l(12)\n\t"
            "cmpwi 12, 0\n\t"
            "beq 1f\n\t"
            "cmpwi 29, 0x19\n\t"
            "beq 2f\n\t"
            "cmpwi 29, 0x1a\n\t"
            "beq 2f\n\t"
            "1:\n\t"
            "cmpwi 29, 0x19\n\t"
            "lis 12, 0x8068\n\t"
            "ori 12, 12, 0xA594\n\t"
            "mtctr 12\n\t"
            "bctr\n\t"
            "2:\n\t"
            "mr 3, 29\n\t"
            "lis 12, pponline_cssLockedButton@ha\n\t"
            "addi 12, 12, pponline_cssLockedButton@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "lis 12, 0x8068\n\t"
            "ori 12, 12, 0xABF8\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // The READY TO FIGHT banner. Once every player on the CSS has a character, Brawl shows it
    // (muSelCharTask+0x510 bit 0x80, model MenSelchrReady at +0x3C4) and the hand over it is
    // hand target 5: A there (as START anywhere) starts the CSS's own countdown (state 1),
    // setToGlobal and the scene's exit, and sqNetAnyOkiraku then opens Brawl's network stage
    // vote, which hangs the game (the user's crash, 2026-10-08). Online START is ours (maskStart)
    // and the match starts from SESSION; the banner shows only while START would ready the
    // player (hideHeaderArt, startReadies) and is never hit:
    // the hand's hit test, sel_char+0xDDB0 `cmpwi r0,1` (the banner shown?), goes to its "not
    // over the banner" branch (+0xDE3C). OnlineMatch::onSelStage turns any other way out of the
    // CSS back to the CSS.
    __attribute__((naked)) void cssReadyBanner()
    {
        asm volatile(
            "lis 12, g_onlineCss@ha\n\t"
            "lbz 12, g_onlineCss@l(12)\n\t"
            "cmpwi 12, 0\n\t"
            "beq 1f\n\t"
            "lis 12, 0x8069\n\t"
            "ori 12, 12, 0x0700\n\t"
            "mtctr 12\n\t"
            "bctr\n\t"
            "1:\n\t"
            "cmpwi 0, 1\n\t"
            "lis 12, 0x8069\n\t"
            "ori 12, 12, 0x0678\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    static bool roomLocked();
    static bool lockedIn()
    {
        if (roomCss()) return roomLocked();
        // Connected: locked while locked in for the next game (between games the character can
        // change until START locks it in again, as on Slippi).
        if (s.phase == PH_CONNECTED) return lockedForNext() || g_onlineMatchGame != 0;
        return s.phase == PH_SEARCHING || s.phase == PH_CONNECTING || s.phase == PH_ERROR;
    }

    bool randomFilterBlocked()
    {
        if (!g_onlineCss || s.mode < 0) return false;
        return g_onlineCssLock != 0 || s.playback || s.pingUp || CodeEntry::active() || RoomRules::isOpen();
    }

    bool padHeldFromBefore(int pad)
    {
        return g_onlineCss && s.mode >= 0 && pad >= 0 && pad < PADS && s_heldPress.pads[pad] != 0;
    }

    void install(CoreApi* api)
    {
        CodeEntry::install(api);
        OnlineMatch::install(api);
        RoomRules::install(api);
        api->syReplaceFuncRel(0x2DC0, reinterpret_cast<void*>(buildArea), (void**)&s_buildArea, 10);
        api->sySimpleHookRel(0x726C, reinterpret_cast<void*>(cssBPressed), 10 /* sora_menu_sel_char */);
        api->sySimpleHookRel(0x7280, reinterpret_cast<void*>(cssCostume), 10);
        api->sySimpleHookRel(0x75B4, reinterpret_cast<void*>(cssCoinAPress), 10);
        api->sySimpleHookRel(0x7CCC, reinterpret_cast<void*>(cssSwitchButtons), 10);
        api->sySimpleHookRel(0x88B4, reinterpret_cast<void*>(cssPanelClick), 10);
        api->sySimpleHookRel(0x14B68, reinterpret_cast<void*>(cssCharPic), 10);
#ifndef WII_NATIVE
        api->sySimpleHookRel(0x17A14, reinterpret_cast<void*>(cssNextCostumeTaken), 10);
        api->sySimpleHookRel(0x17B24, reinterpret_cast<void*>(cssPrevCostumeTaken), 10);
#endif
        api->sySimpleHookRel(0x6D24, reinterpret_cast<void*>(cssCoinTile), 10);
        api->sySimpleHookRel(0xA2E0, reinterpret_cast<void*>(cssCoinHome), 10);
        api->sySimpleHookRel(0xDDB0, reinterpret_cast<void*>(cssReadyBanner), 10);
        RulesButton::install(api);
    }

    void enter(int mode)
    {
        saveRules();
        codeMenuOff();
        runbackOff();
        s.mode = mode;
        s.phase = PH_IDLE;
        s.pingUp = s.pingRequeue = false;
        s.paired = false;
        s.pingNotice[0] = 0;
        s.pingNoticeFrames = 0;
        s.rankText[0] = 0;
        s.rankBadge = 0;
        s.rankFrames = 0;   // Ranked: ask for the rating at once
        s.cssMsg = NULL;
        s.code[0] = 0;
        s.codePreset = false;
        s.startPad = 0;
        s.startAlt = 0;
        s_heldPress.arm(0xFFFFFFFF);   // ignore buttons held from the menu
        s.searchSeq = 0;
        s.pollPending = false;
        s.status[0] = 0;
        unlock();
        s.lastCss = -1;
        s.lastCostume = 0;
        s.lastSkinSlot = -1;
        g_onlineMatchGame = 0;
        g_onlinePickStage = 0;
        g_onlineCss = 1;
        s.roomEntry = ROOM_ENTRY_NONE;
        s.roomCreateSent = false;
        s.roomPollPending = false;
        s.roomPhase = PPOM::RP_NONE;
        s.roomError = false;
        s.roomText[0] = 0;
        s.roomSeen = false;
        s.roomReload = false;
        s.roomKickPort = -1;
        s.roomRHeld = false;
        s.playback = false;
        s.playbackPending = false;
        // Leaving the CSS goes back to the page the mode was picked on (netmenu.cpp
        // exitToOnlinePage): sqMenuMain entry 0x1C reopens muProcWifiAnybody, as WITH FRIENDS'
        // page after Direct and the rooms (from there B lands on WITH FRIENDS), as WITH ANYONE's
        // after Unranked, Ranked and 2v2 (2026-11-02), on the mode's button (B: WITH ANYONE).
        bool friends = mode == PPOM::MODE_DIRECT || mode == PPOM::MODE_TEAMS;
        g_onlineReturnPage = 0;
        s.quitHold = false;   // (nor the last visit's quit)
        s.quitNoticeFrames = 0;
        g_onlineFriendsCursor = friends ? 1 : 0;
        g_anyoneReturn = friends ? 0 : 1;
        if (!friends) NetMenu::setReturnButton(mode == PPOM::MODE_UNRANKED ? 0 : mode == PPOM::MODE_RANKED ? 1 : 2);
        PPOM::g_block.debug.menuState = (u32)(mode + 1);
    }

    static void postRoom(u8 op, u8 arg, u8 arg2, const char* code)
    {
        PPOM::RoomRequest req;
        memset(&req, 0, sizeof(req));
        req.op = op;
        req.arg = arg;
        req.arg2 = arg2;
        if (code) PPOM::asciiToU16(req.code, code, PPOM::CODE_LEN);
        PPOM::post(PPOM::CMD_ROOM, &req, sizeof(req));
    }

    // In a room (or joining one), as Dolphin reports it.
    static bool roomActive() { return PPOM::g_block.local.room != PPOM::RP_NONE || s.roomPhase != PPOM::RP_NONE; }

    static void leave()
    {
        // Leaving a room's CSS other than for its match: leave the room (Dolphin would after 5 s
        // on the menus anyway).
        if ((roomCss() || s.mode == PPOM::MODE_TWOS) && roomActive()) postRoom(PPOM::ROOM_LEAVE, 0, 0, NULL);
        undoRestore();   // the offline CSSs start as without the remembered pick (PR #79)
        RoomCss::releaseRecords();   // ... and without the room's four players
        s.roomEntry = ROOM_ENTRY_NONE;
        s.mode = -1;
        s.codePreset = false;
        s.playback = false;
        s.playbackPending = false;
        releaseBorrowedTags();   // the other players' tag costume names (tagRecords)
        s.phase = PH_IDLE;
        s.searchSeq = 0;
        s.pollPending = false;
        s.cssMsg = NULL;
        unlock();
        g_onlineMatchGame = 0;
        g_onlinePickStage = 0;
        g_onlineCss = 0;
        g_cssTeamRoom = 0;
        g_cssTeamColours = 0;
        restoreRules();
        PPOM::g_block.debug.menuState = 0;
    }

    static int twosPartner();
    // The party's partner plays the pair room too (docs/design/2v2.md, "The pair room").
    static bool pairRoomPartner()
    {
        if (s.mode != PPOM::MODE_TWOS || !twosParty()) return false;
        const int partner = twosPartner();
        return partner >= 0 && (PPOM::g_block.session.players[partner].roomSlot & PPOM::SLOT_PAIR_ROOM);
    }

    static void enterWaitingRoom()
    {
        TrainingRoom::enter();
        s.roomLeaveFrames = 0;
        s.roomHoldStart = 0;
        s.roomStartUp = false;
    }

    // The pair room's match is set up (SESSION MODE_PAIR, game 1): the session's, the same on both.
    static bool pairRoomReady()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        return se.mode == PPOM::MODE_PAIR && se.state == PPOM::SS_MATCH_READY && se.game == 1;
    }

    // On the party's CSS, a pair waiting for its pair room: straight into it once its match is set
    // up, the CSS fading out first; the waiting room alone if its partner no longer plays it, or
    // if it takes PAIR_WAIT_FRAMES once both search (the pair room still comes there, as from the
    // room). Anything but searching (the match found, an error, a cancel) is the CSS's own.
    static const u32 PAIR_WAIT_FRAMES = 60 * 12;
    static const u32 PAIR_LEAVE_MAX_FRAMES = 30;
    static void tickPairWait()
    {
        if (s.pairLeave) {
            if (TrainingRoom::screenBlack() || ++s.pairLeaveFrames >= PAIR_LEAVE_MAX_FRAMES) {
                s.pairLeave = false;
                leaveCss(1);   // state 3: OnlineMatch's setup of the armed match (no setup: the CSS)
            }
            return;
        }
        if (!s.pairWait) return;
        if (s.phase != PH_SEARCHING) {
            s.pairWait = false;
            return;
        }
        if (pairRoomReady()) {
            s.pairWait = false;
            s.pairLeave = true;
            s.pairLeaveFrames = 0;
            g_onlineMatchGame = 1;
            PPOM::g_block.debug.scratch[10] = 0x100;   // tests: the match started
            PPOM::g_block.debug.scratch[5] |= 0x400000;   // tests: the CSS left straight for the pair room
            TrainingRoom::fadeForPairRoom();
            return;
        }
        const int partner = twosPartner();
        const bool both = partner >= 0 && (PPOM::g_block.session.players[partner].roomSlot & PPOM::SLOT_READY);
        if (!pairRoomPartner() || (both && ++s.pairWaitFrames >= PAIR_WAIT_FRAMES)) {
            s.pairWait = false;
            if (usesWaitingRoom() && !TrainingRoom::active()) enterWaitingRoom();
        }
    }

    static void startSearch()
    {
        PPOM::FindOpponent req;
        memset(&req, 0, sizeof(req));
        req.mode = (u8)s.mode;
        int c = selectedChar();
        req.lockedChar = c < 0 ? 0xFF : (u8)plainCss(c);
        req.costume = (u8)selectedCostume();
        PPOM::asciiToU16(req.code, s.code, PPOM::CODE_LEN);
        // A launcher invite's code is searched once: cancelled, failed or played, START opens
        // the keypad afterwards as in a plain Direct (the code is in the recent codes then).
        s.codePreset = false;
        // The search locks the player in for game 1 (Slippi FN_LOCK_IN_AND_SEARCH); the session
        // gets the lock-in from LOCAL as soon as it exists. Ranked's lock-in is for no game (0):
        // its game 1 starts with a character step on the CSS once the opponent's name shows (the
        // user's, 2026-10-19; Dolphin GameSetup), and the CSS starts on this character. The
        // waiting room plays it either way (TrainingRoom::fillPlayer).
        // 2v2 (Sarah's board, 2026-11-03): as Ranked, game 1 is readied on the CSS, where the four
        // see each other and the teams first.
        lockIn(s.mode == PPOM::MODE_RANKED || s.mode == PPOM::MODE_TWOS ? 0 : 1, 0xFFFF, 0);
        s.searchSeq = PPOM::post(PPOM::CMD_FIND_OPPONENT, &req, sizeof(req));
        s.pollPending = true;   // Dolphin answers FIND_OPPONENT with the match state
        s.pollFrames = 0;
        // A stage select left after the last connection ended (Direct's pick) leaves its stage
        // behind; it is not this connection's.
        OnlineMatch::clearPickedStage();
        s.phase = PH_SEARCHING;
        // Unranked and Ranked wait in Brawl's own waiting room (training_room.cpp), as Brawl's
        // "With Anyone" and Brawlback's Quickplay do (the user's, 2026-10-15): the CSS leaves
        // for it at once.
        // The CSS fades to black first (TrainingRoom's fade) and leaves for the room once the
        // screen is black (tickRoomLeave): the frame frozen on the screen while the room loads
        // is black, not the CSS (the user's, 2026-10-16, after Brawlback's Quickplay).
        // A 2v2 pair whose partner's game plays the pair room: it waits for that on the party's
        // CSS (tickPairWait), not in the room alone (2026-11-03: the solo room is skipped
        // entirely).
        s.pairWait = pairRoomPartner();
        s.pairWaitFrames = 0;
        // A launcher search found the opponent (s.paired): the match comes at once, so it waits on
        // the CSS, as Direct does; the waiting room would only load to leave again (board card,
        // 2026-12-08). Once: a search after a cancel goes to the room as usual.
        const bool paired = s.paired;
        s.paired = false;
        if (usesWaitingRoom() && !TrainingRoom::active() && !s.pairWait && !paired) enterWaitingRoom();
    }

    int currentMode() { return s.mode; }

    // Slippi's HandleOnlineLockedOptions.asm: logged out (0) or with an update required (2),
    // Ranked, Unranked, Direct and Teams are locked. Not before Dolphin has answered.
    // And on a build that does not meet the plugin's contract (Build::conforms, build.h): its
    // matches could not be set up, so nothing is started.
    bool modesLocked() { return (s.appState >= 0 && s.appState != 1) || !Build::conforms(); }

    void codeEntered(const char* code)
    {
        if (roomCss() && CodeEntry::rulesetMode()) {
            // The room's Ruleset line's "Enter code" (room_play.cpp): a 6-letter ruleset code; a
            // bad one comes back as the room's error ("Ruleset not found.").
            postRoom(PPOM::ROOM_RULESET, 0, 0, code);
            s.roomError = false;
            s_heldPress.arm(0xFFFFFFFF);   // as a room code's START, below
            s.startGuard = START_GUARD_FRAMES;
            return;
        }
        if (roomCss()) {
            // Join Room: the code typed on the keypad's room-code mode (4 of the 20 letters).
            postRoom(PPOM::ROOM_JOIN, 0, 0, code);
            s.roomError = false;
            s.roomText[0] = 0;
            // The keypad's START is still down: it is no press until it is let go (or it
            // opens the keypad again before Dolphin's answer is in). The pad system can also
            // report the keypad's START press again a few frames after the keypad closed, with
            // START already up (seen in harness/tests/test_rooms_game.py: the joiner locked in
            // on arriving), so START presses are dropped for a short while as well.
            s_heldPress.arm(0xFFFFFFFF);
            s.startGuard = START_GUARD_FRAMES;
            return;
        }
        strncpy(s.code, code, PPOM::CODE_LEN);
        s.code[PPOM::CODE_LEN] = 0;
        if (usesCode() && s.phase == PH_IDLE && s.code[0]) startSearch();
    }

    static void cleanup()
    {
        s.pairWait = false;
        PPOM::post(PPOM::CMD_CLEANUP_CONNECTION, NULL, 0);
        unlock();
        s.phase = PH_IDLE;
        s.searchSeq = 0;
        s.pollPending = false;
    }

    static void onMatchState(const PPOM::MatchState& m)
    {
        int before = s.phase;
        PPOM::u16ToUtf8(s.peerName, sizeof(s.peerName), m.peerName, PPOM::NAME_LEN);
        PPOM::u16ToAscii(s.peerCode, m.peerCode, sizeof(s.peerCode));
        switch (m.mmState) {
        case PPOM::MM_IDLE:
            // The search or connection ended without an error (cleanup, peer gone): back to
            // the idle prompt, as Slippi's CSS does (design 5.6).
            s.phase = PH_IDLE;
            s.searchSeq = 0;
            unlock();
            // 2v2: its group ended; `percent` says what comes next, the error text why.
            if (s.mode == PPOM::MODE_TWOS && (m.percent == 1 || m.percent == 2)) {
                char text[PPOM::ERROR_LEN];
                PPOM::u16ToUtf8(text, sizeof(text), m.errorText, PPOM::ERROR_LEN);
                twosEnded(m.percent, text);
            }
            // Ranked: the set ended in its ping check (`percent` 1): the line, and the search
            // starts again by itself (tick).
            if (s.mode == PPOM::MODE_RANKED && m.percent == 1) {
                PPOM::u16ToUtf8(s.pingNotice, sizeof(s.pingNotice), m.errorText, PPOM::ERROR_LEN);
                s.pingNoticeFrames = s.pingNotice[0] ? 600 : 0;
                s.pingRequeue = true;
            }
            break;
        case PPOM::MM_INITIALIZING:
        case PPOM::MM_MATCHMAKING:
            s.phase = PH_SEARCHING;
            break;
        case PPOM::MM_OPPONENT_CONNECTING:
            s.phase = PH_CONNECTING;
            break;
        case PPOM::MM_CONNECTION_SUCCESS:
            s.phase = PH_CONNECTED;
            break;
        case PPOM::MM_ERROR:
        default: {
            s.phase = PH_ERROR;
            u16 text[PPOM::ERROR_LEN];
            for (int i = 0; i < PPOM::ERROR_LEN; i++)
                text[i] = m.errorText[i] == '\n' ? STATUS_BREAK : m.errorText[i];
            PPOM::u16ToUtf8(s.error, sizeof(s.error), text, PPOM::ERROR_LEN);
            // A 2v2 party's search failed: the player is no longer ready (the panel showed READY
            // with nothing searching; the user's, 2026-11-03), START searches again.
            if (s.mode == PPOM::MODE_TWOS && twosParty()) unlock();
            break;
        }
        }
        // Slippi's CSS sounds (HandleInputsOnCSS.asm:39-78): error on entering the error
        // state, back when a connection goes away. Not for "Opponent found in <game>": a search
        // of several games found the match in another game, and the game switch's card comes up
        // (docs/design/game-switch.md §4.8; the new game plays the confirm sound).
        if (s.phase == PH_ERROR && before != PH_ERROR && !startsWith(s.error, "Opponent found in"))
            playSE(SE_ERROR);
        if (before == PH_CONNECTED && s.phase != PH_CONNECTED && s.phase != PH_ERROR) playSE(SE_BACK);
    }

    // Ranked: the step in `s.step` was asked for on this CSS. One asked for before (on the stage
    // select, before a match) can be out of date: a pick just made, a game just played.
    static bool stepFresh()
    {
        return s.stepAnswered > s.stepFloor;
    }

    // After a pause-screen quit in Ranked or a room's set (the user's, 2026-10-12; docs/game-code.md
    // §11, the quit per mode): every player stays on the CSS ("<name> quit - Press START") until
    // each pressed START, a fresh ready with the character on the CSS, which may change first (B
    // takes it back). Then the steps go on as after any game: Ranked the winner's bans and the
    // loser's pick (the character step after them is already done: both are locked in for the
    // game), a set's quit game from its first step. Dolphin is asked no step meanwhile (pollStep),
    // so no step's timer runs. True while holding.
    static bool stepSession();

    // The hold is its own session's: gone with it, whoever ended it. quitHolding below runs only
    // while connected, so an opponent who quit and then left kept the hold on into the next set.
    // No step is asked for under it, and Dolphin measures Ranked's ping check on those: the new
    // opponent waited for the check, never got to ready up, and no set started until the game was
    // restarted; leaving them lost points (bug report #1213).
    static void dropQuitHold()
    {
        if (s.quitHold && !stepSession()) s.quitHold = false;
    }

    static bool quitHolding(u32 pressed, int game, bool locked)
    {
        if (!s.quitHold) return false;
        if (!stepSession() || !game) {
            s.quitHold = false;   // the session is over (Ranked: the set was decided)
            return false;
        }
        if (!locked) {
            if ((pressed & BTN_START) && lockChar() >= 0) lockIn(game, 0xFFFF, 0);
        } else if (PPOM::g_block.local.remoteReady) {
            s.quitHold = false;
            s.quitNoticeFrames = 0;
            s.stepFloor = s.stepSeq;   // the steps from a fresh answer
            return false;
        } else if (pressed & BTN_B) {
            maskPressed(BTN_B);
            unlock();
            playSE(SE_BACK);
        }
        return true;
    }

    // Connected on the CSS (Slippi HandleInputsOnCSS.asm HANDLE_CONNECTED): lock in with START
    // (Direct's loser first picks a stage on the stage select), and once SESSION has the setup
    // of the game this player is locked in for, leave the CSS for that match.
    static void tickConnected(u32 pressed)
    {
        if (s.phase != PH_CONNECTED || g_onlineMatchGame) return;
        int game = sessionGame();
        if (!game) return;
        const bool ranked = s.mode == PPOM::MODE_RANKED;
        if (ranked && quitHolding(pressed, game, lockedForNext())) return;
        if (ranked && !stepFresh()) return;
        if (ranked && s.step.active && s.step.toSss) {
            // Ranked: both players are on the stage select for the strikes / ban / pick, also
            // when they come back to the CSS before it is done.
            g_onlinePickStage = 1;
            leaveCss(1);
            return;
        }
        if (s.lockedGame == game) {
            const PPOM::Session& se = PPOM::g_block.session;
            if (se.state == PPOM::SS_MATCH_READY && se.game == game) {
                g_onlineMatchGame = (u8)game;
                PPOM::g_block.debug.scratch[10] = 0x100 * game;   // tests: the match started
                OnlineMatch::clearPickedStage();   // (anyone picks: not the next game's)
                leaveCss(1);
                return;
            }
            // Direct where anyone picks: game 1's lock-in is the search's, made before the session
            // said this player picks; the same lock-in with the pick to come (Dolphin's host waits
            // for it). Only its stage: a new lock-in would draw Random again and lose the alt
            // costume held on the search's START (test_online_big_costumes.py's Link AltR).
            if (s.lockStage == 0xFFFF && anyonePicksHere() && picksStage()) {
                PPOM::setLockInStage(PPOM::STAGE_PENDING, 0);
                s.lockStage = PPOM::STAGE_PENDING;
                return;
            }
            if (s.lockStage != PPOM::STAGE_PENDING) return;
            // Direct's loser, locked in with the character: the stage select once every other
            // player is locked in too, and the setup waits for the pick (Dolphin STAGE_PENDING).
            const u16 pick = OnlineMatch::pickedStage();
            if (pick == OnlineMatch::PICK_CANCELLED) {
                // Left the stage select without a pick (B): unlocked, so the character can change
                // again, and START locks in again.
                unlock();
            } else if (pick != 0xFFFF) {
                // Back from the stage select: locked in with the stage (ExitSSSUponStageSelect).
                // The pick is for this game only.
                lockInPick(game, pick, OnlineMatch::pickedAsl());
                OnlineMatch::clearPickedStage();
            } else if (PPOM::g_block.local.remoteReady) {
                g_onlinePickStage = 1;
                leaveCss(1);
            }
            return;
        }
        if (ranked && s.step.active && s.step.mayLock && s.step.timeUp && lockChar() >= 0) {
            // Ranked: the character step's time is up (Slippi takes the character selected), or
            // after a draw the characters stay.
            lockIn(game, 0xFFFF, 0);
            return;
        }
        if (!(pressed & BTN_START) || lockChar() < 0) return;
        if (ranked && !(s.step.active && s.step.mayLock)) return;
        lockIn(game, picksStage() ? PPOM::STAGE_PENDING : 0xFFFF, 0);
    }

    // Ranked: the rating, rounded ("1523"), and after a set its change ("1523 (+14)"); "????"
    // while placing (fewer than common::ranked::PLACEMENT_SETS rated sets), as the launcher shows it.
    // While a set's result is on its way (RANK_FETCHING), "1523 (...)": the server can take two
    // minutes to decide a set whose opponent's game went silent (common::ranked report_grace), and
    // the bare old rating read as a set that gave no points (bug report #890).
    static const u32 PLACEMENT_SETS = 5;
    static void onRank(const PPOM::RankInfo& r)
    {
        s.rankBadge = 0;
        if (r.state == PPOM::RANK_UNKNOWN || !(r.rating > -100000.0f && r.rating < 100000.0f)) {
            s.rankText[0] = 0;
            return;
        }
        if (r.setsPlayed < PLACEMENT_SETS) {
            strcpy(s.rankText, r.state == PPOM::RANK_FETCHING ? "???? (...)" : "????");
            return;
        }
        // (a badge only with a number: none while placing, as the launcher's ????)
        s.rankBadge = r.rank <= 19 ? r.rank : 0;
        int rating = (int)(r.rating + (r.rating < 0 ? -0.5f : 0.5f));
        if (r.state == PPOM::RANK_FETCHING) {
            sprintf(s.rankText, "%d (...)", rating);
        } else if (r.hasChange && r.change > -100000.0f && r.change < 100000.0f) {
            int change = (int)(r.change + (r.change < 0 ? -0.5f : 0.5f));
            sprintf(s.rankText, "%d (%c%d)", rating, change < 0 ? '-' : '+', change < 0 ? -change : change);
        } else {
            sprintf(s.rankText, "%d", rating);
        }
    }

    // GameSetup's steps run (Dolphin answers GP_FETCH_STEP with an active step): Ranked connected,
    // or a room's game session (a room's set, docs/design/room-rules.md section 5; a room game
    // without a set answers an inactive step).
    static bool stepSession()
    {
        if (s.mode == PPOM::MODE_RANKED) return s.phase == PH_CONNECTED;
        return roomCss() && PPOM::g_block.local.state >= PPOM::LS_CONNECTED;
    }

    // Ranked, connected (or a room's set): Slippi's GP_FETCH_STEP every frame (one at a time), on
    // the CSS and the stage select, so turns and strikes show at once.
    static void pollStep()
    {
        if (!stepSession()) {
            s.step.active = 0;
            s.stepPending = false;
            return;
        }
        if (s.stepPending && ++s.stepFrames < 60) return;
        if (s.quitHold) return;   // no step asked for, so none of its timers runs (quitHolding)
        s.stepSeq = PPOM::post(PPOM::CMD_GP_FETCH_STEP, NULL, 0);
        s.stepPending = true;
        s.stepFrames = 0;
    }

    // Ranked (or a room's set on the stage select for its steps): the last step (active or not:
    // an inactive step means the stage is decided, or the connection is gone, so the stage select
    // leaves). NULL in every other case (a room's loser's pick is the stage select's own).
    const PPOM::GameStep* rankedStep()
    {
        return s.mode == PPOM::MODE_RANKED || (roomCss() && s.roomStepSss) ? &s.step : NULL;
    }

#ifdef WII_NATIVE
    bool rankedMatchReady()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        return s.mode == PPOM::MODE_RANKED && s.phase == PH_CONNECTED && !s.quitHold && !g_onlineMatchGame &&
               se.state == PPOM::SS_MATCH_READY && se.game && s.lockedGame == se.game;
    }
#endif

    bool stepsDecideStage() { return s.mode == PPOM::MODE_RANKED || (roomCss() && s.roomStepSss); }

    bool nobodyPlaysHere()
    {
        return s.playback || (roomCss() && (PPOM::g_block.session.roomFlags & PPOM::RF_WATCH));
    }

    // On the stage select (Ranked, a room's set) the step's line, after the quit notice while it is
    // on: the steps can follow a quit at once, and the CSS is then only passed through.
    const char* rankedText()
    {
        static char line[sizeof(s.quitNotice) + sizeof(s.stepText) + 4];
        if (!s.quitNoticeFrames || !s.stepText[0]) return s.stepText;
        sprintf(line, "%s - %s", s.quitNotice, s.stepText);
        return line;
    }

    // ----------------------------------------------------------------------------------------
    // A search of several games (docs/design/game-switch.md §4.6): on the Unranked / Ranked CSS,
    // the games line under the grid ("Ranked: Project+, Cobalt X"; none for this game only) and
    // the games button next to LEAVE ("3 GAMES" / "P+"), which switches the search
    // between the launcher's list and this game only. Dolphin keeps the choice (SearchGames) for
    // every later search, and the launcher shows it. Only with a list of more than one game.
    static const u32 GAMES_WINDOW = 3;   // (the room's ruleset line's: no room on this CSS)
    static const float GAMES_HALF = 20.0f;
    // Where the line goes across: the room's play line's window (cssPlace() [10] .. [11], the
    // whole width under the grid) less P1's card on the left and the screen's edge on the right,
    // so it is centred over the other players' cards (P2-P4), clear of P1's (board card,
    // 2026-12-08: a list of five games ran behind it). Measured on P+ and REX, whose windows
    // are the same place on screen.
    static const float GAMES_LEFT = 335.0f, GAMES_RIGHT = 75.0f;
    // A build whose room lines are a column (Cobalt, vBrawl: the grid reaches the cards, and the
    // line squeezed into that column could not be read) lists the games there instead, one a
    // line under "Unranked:", from where the room's host stands (no room on this CSS).
    // A name is fitted short of the column's x2: vBrawl's ends where its grid's shadow starts.
    static const float GAMES_COLUMN_SCALE = 0.6f, GAMES_COLUMN_LINES = 25.0f, GAMES_COLUMN_HALF = 12.0f;
    static const float GAMES_COLUMN_MARGIN = 30.0f;
    static float s_gamesLineLook[2] = {0.0f, 0.0f};
    static bool roomPlayColumn();
    static u8 roomTextColour(int i);
    static float gamesLineDown() { return g_cssTextButtons[0][1] != 0.0f ? g_gamesLook[4] : g_gamesLook[2]; }

    // The widest of `text`'s lines in font units at scale 1 (a window unit each: STATUS_FIT).
    static int widestLine(const char* text)
    {
        int widest = 0;
        while (*text) {
            int n = 0;
            while (text[n] && text[n] != '\n') n++;
            int w = statusWidths(text, n, NULL);
            if (w > widest) widest = w;
            text += n;
            if (*text) text++;
        }
        return widest;
    }

    // The window's place, size and colour for `line` (`lines` lines). Smaller, not squeezed, when
    // the widest line is wider than the window (MuMsg narrows it to fit, which a list of five
    // games read badly at).
    static void placeGamesLine(MuMsg* m, const char* line, int lines)
    {
        const int widest = widestLine(line);
        WindowSetting* wp = (WindowSetting*)(*(u32*)((u8*)m + 0xC) + 0x48 * GAMES_WINDOW);
        const float* place = cssPlace();
        const float k = place[13];
        float mid = (s.windowY1 + s.windowY2) * 0.5f;
        if (roomPlayColumn()) {
            float scale = g_cssText[4] > 0.0f ? g_cssText[4] : GAMES_COLUMN_SCALE;
            mid += place[9];
            wp->x1 = place[10];
            wp->x2 = place[11];
            const float fit = wp->x2 - wp->x1 - GAMES_COLUMN_MARGIN;
            if (widest > 0 && widest * scale * k > fit) scale = fit / (widest * k);
            float space = GAMES_COLUMN_LINES * k * scale / GAMES_COLUMN_SCALE;
            wp->y1 = mid + GAMES_COLUMN_HALF * k + space * (float)(lines > 1 ? lines - 1 : 0);   // (y grows down)
            wp->y2 = mid - GAMES_COLUMN_HALF * k;
            wp->lineSpace = space;
            wp->scaleX = wp->scaleY = scale * k;
            m->setAlignMode(GAMES_WINDOW, MuMsg::Align_Left);
        } else {
            mid += place[12] + gamesLineDown();
            wp->x1 = place[10] + GAMES_LEFT;
            wp->x2 = place[11] - GAMES_RIGHT;
            wp->y1 = mid + GAMES_HALF * k;
            wp->y2 = mid - GAMES_HALF * k;
            float scale = g_gamesLook[3];
            if (widest > 0 && widest * scale * k > wp->x2 - wp->x1) scale = (wp->x2 - wp->x1) / (widest * k);
            wp->scaleX = wp->scaleY = scale * k;
            m->setAlignMode(GAMES_WINDOW, MuMsg::Align_Center);
        }
        m->setFontColor(GAMES_WINDOW, roomTextColour(0), roomTextColour(1), roomTextColour(2), 0xFF);
    }

    static void showGamesLine()
    {
        MuMsg* m = s.cssMsg;
        if (!m || !s.haveWindow) return;
        char line[sizeof(s.gamesNames) + 32];
        line[0] = 0;
        int lines = 1;
        // One game (this game only): no line, as the waiting room's banner names none.
        if (severalGames() && !searchMatched()) {
            const char* mode = s.mode == PPOM::MODE_RANKED ? "Ranked" : "Unranked";
            sprintf(line, "%s: %s", mode, s.gamesNames);
            if (roomPlayColumn()) {
                // "Unranked:\nProject+\nCobalt X": every ", " (and the mode's ": ") a line break.
                int n = 0;
                for (const char* q = line; *q; q++) {
                    if ((*q == ',' || (*q == ':' && n < 9)) && q[1] == ' ') {
                        if (*q == ':') line[n++] = ':';
                        line[n++] = '\n';
                        lines++;
                        q++;
                    } else {
                        line[n++] = *q;
                    }
                }
                line[n] = 0;
            }
        }
        if (!s.gamesShown) {
            if (!line[0]) return;
            u8* task = cssTask();
            u32 obj = (u32)Build::cssModel(task, RULE_MODEL);
            u32 mdl = isPtr(obj) ? *(u32*)(obj + 0x10) : 0;
            u8* message = (u8*)m->m_message;
            u32 bufs = isPtr((u32)message) ? *(u32*)(message + 0x1D8) : 0;
            if (!isPtr(mdl) || !isPtr(bufs) || *(u32*)((u8*)m + 0x10) <= GAMES_WINDOW) return;
            float size = *(float*)(*(u32*)bufs + 0x28);
            Online::attachMsgWindow(m, GAMES_WINDOW, mdl, 0, size);
            s_gamesLineLook[0] = s_gamesLineLook[1] = -1.0f;
            s.gamesPrinted[0] = 1;   // not printed yet
            s.gamesShown = true;
        }
        bool moved = false;
        const float down = gamesLineDown();
        if (down != s_gamesLineLook[0] || g_gamesLook[3] != s_gamesLineLook[1]) {
            s_gamesLineLook[0] = down;
            s_gamesLineLook[1] = g_gamesLook[3];
            moved = true;
        }
        if (!moved && strcmp(line, s.gamesPrinted) == 0) return;
        // (again with each text: a column grows down with its lines)
        placeGamesLine(m, line, lines);
        m->printf(GAMES_WINDOW, "%s", line);
        strncpy(s.gamesPrinted, line, sizeof(s.gamesPrinted) - 1);
        PPOM::g_block.debug.scratch[12] |= 0x40000000u;   // tests: the games line was printed
    }

    static void tickGames()
    {
        const bool queue = queueCss();
        if (queue) {
            if (s.gamesFrames > 0) {
                s.gamesFrames--;
            } else {
                u8 ask = PPOM::SG_ASK;
                PPOM::post(PPOM::CMD_SEARCH_GAMES, &ask, 1);
                s.gamesFrames = 60;
            }
        }
        const bool show = gamesButtonShown();
        // Not while a search runs: it plays the games it started with.
        GamesButton::tick(show, s.phase == PH_IDLE, s.gamesCount, s.gamesOnly != 0, s.gamesOwn);
        if (GamesButton::pressed() && show && s.phase == PH_IDLE) {
            s.gamesOnly = s.gamesOnly ? 0 : 1;   // (shown at once; Dolphin's answer follows)
            u8 action = s.gamesOnly ? PPOM::SG_THIS_ONLY : PPOM::SG_LIST;
            PPOM::post(PPOM::CMD_SEARCH_GAMES, &action, 1);
            s.gamesFrames = 30;
            playSE(SE_DECIDE_CSS);
        }
        showGamesLine();
    }

    // Ranked: GET_RANK once a second on the CSS, so the rating appears as soon as Dolphin has it
    // and the change shows up once the server has rated a finished set.
    static void pollRank()
    {
        if (s.mode != PPOM::MODE_RANKED) return;
        if (s.rankFrames > 0) {
            s.rankFrames--;
            return;
        }
        PPOM::post(PPOM::CMD_GET_RANK, NULL, 0);
        s.rankFrames = 60;
    }

    static void onRoomStatus(const PPOM::Response& r);
    static void pollMailbox()
    {
        const PPOM::Response* r = PPOM::pollResponse();
        if (!r) return;
        // Responses to different commands share the one slot: route them by command.
        if (r->cmd == PPOM::CMD_FETCH_CODE_SUGGESTION) {
            CodeEntry::onSuggestion(*r);
            return;
        }
        if (r->cmd == PPOM::CMD_SEARCH_GAMES) {
            const PPOM::SearchGamesInfo& g = *(const PPOM::SearchGamesInfo*)r->payload;
            if (r->status != 0) {
                s.gamesCount = 0;   // (a Dolphin before it: no list)
                return;
            }
            s.gamesCount = g.count;
            s.gamesOnly = g.only;
            memcpy(s.gamesOwn, g.own, sizeof(s.gamesOwn));
            s.gamesOwn[sizeof(s.gamesOwn) - 1] = 0;
            memcpy(s.gamesNames, g.names, sizeof(s.gamesNames));
            s.gamesNames[sizeof(s.gamesNames) - 1] = 0;
            return;
        }
        if (r->cmd == PPOM::CMD_GET_RANK) {
            onRank(*(const PPOM::RankInfo*)r->payload);
            return;
        }
        if (r->cmd == PPOM::CMD_GP_FETCH_STEP) {
            memcpy(&s.step, r->payload, sizeof(s.step));
            if (s.step.nKinds > sizeof(s.step.kinds)) s.step.nKinds = sizeof(s.step.kinds);
            PPOM::u16ToUtf8(s.stepText, sizeof(s.stepText), s.step.text, sizeof(s.step.text) / 2);
            s.stepPending = false;
            s.stepAnswered = r->seq;
            // Not connected (any more): no step, whatever the answer was.
            if (!stepSession()) s.step.active = 0;
            return;
        }
        if (r->cmd == PPOM::CMD_GET_ONLINE_STATUS) {
            // The account (Dolphin reads user.json): keep the connect code for the CSS header.
            const PPOM::OnlineStatus& st = *(const PPOM::OnlineStatus*)r->payload;
            char code[PPOM::CODE_LEN + 1];
            PPOM::u16ToAscii(code, st.code, sizeof(code));
            int n = 0;
            if (st.state == 1) {
                for (; code[n]; n++) {
                    char ch = code[n];
                    bool ok = (ch >= 'A' && ch <= 'Z') || (ch >= 'a' && ch <= 'z') || (ch >= '0' && ch <= '9') ||
                              ch == '#';
                    if (!ok) {
                        n = 0;   // not a connect code: show none
                        break;
                    }
                }
            }
            memcpy(s.ownCode, code, n);
            s.ownCode[n] = 0;
            if (st.state == 1) u16Name(s.ownName, st.name);
            else s.ownName[0] = 0;
            if (!s.tagChosen) {
                u16 tag[PPOM::TAG_CHARS + 1];
                memcpy(tag, st.lastTag, sizeof(st.lastTag));
                tag[PPOM::TAG_CHARS] = 0;
                s.lastTag = findTag(tag);
            }
            s.appState = st.state;
            u32& lockDebug = PPOM::g_block.debug.scratch[7];
            lockDebug = (lockDebug & ~0xFFu) | (u8)(st.state + 1);   // tests: the state seen
            return;
        }
        if (r->cmd == PPOM::CMD_ROOM) {
            onRoomStatus(*r);
            return;
        }
        if (r->cmd == PPOM::CMD_RULESETS) {
            RoomPlay::onRulesets(*r);
            return;
        }
        if (r->cmd == PPOM::CMD_SPECIAL_ASSETS) {
            SpecialBox::onAssets(*r);
            return;
        }
        if (r->cmd == PPOM::CMD_MENU_ARCHIVE) {
            RulesRebuild::onMenuArchive(*r);
            return;
        }
        if (r->cmd == PPOM::CMD_GET_MATCH_STATE) {
            // The answer to FIND_OPPONENT or to one of the polls that follow it.
            if (s.mode >= 0 && s.searchSeq && r->seq >= s.searchSeq) {
                s.pollPending = false;
                onMatchState(*(const PPOM::MatchState*)r->payload);
                // After a pair room: still searching (its match failed to connect and the search
                // started again) is the waiting room's again; anything else is the CSS's.
                if (s.pairBack && r->seq >= s.pairBackSeq) {
                    s.pairBack = false;
                    s.pairBackRoom = s.phase == PH_SEARCHING;
                }
            }
        }
    }

    // Slippi's CSS asks for the match state every frame while it searches or is connected
    // (GET_MATCH_STATE). One poll at a time: the next goes out once Dolphin has answered.
    static void pollMatchState()
    {
        if (s.mode < 0 || !s.searchSeq) return;
        if (s.phase != PH_SEARCHING && s.phase != PH_CONNECTING && s.phase != PH_CONNECTED) return;
        if (s.pollPending && ++s.pollFrames < 60) return;   // re-ask if an answer got lost
        PPOM::post(PPOM::CMD_GET_MATCH_STATE, NULL, 0);
        s.pollPending = true;
        s.pollFrames = 0;
    }


    // ----------------------------------------------------------------------------------------
    // Rooms (docs/design/rooms.md; the protocol with Dolphin: docs/rooms-game-interface.md).
    //
    // A room's CSS is the Wi-Fi CSS in MODE_TEAMS with a room entry: Create Room asks Dolphin to
    // create one as soon as the CSS is up; Join Room waits for START, which opens the keypad in
    // its room-code mode (code_entry.cpp), and its OK sends the code. In a room:
    //   START       lock in (ready) with Session.game, the room's next game; B takes it back
    //   hold B      Brawl's own: back to WITH FRIENDS, which leaves the room (leave())
    //   L           host, any time: public / private
    //   R           host, between games: Teams on / off
    //   A           host, between games, with the hand over another player's panel: open / close
    //               that slot (closing an occupied one removes the player)
    //   A           Teams on, between games, on the player's own panel or its flag: the next
    //               team colour (X / Y the costume, as in a free-for-all)
    // The others' panels (room_css.cpp) and the line come from Dolphin: SESSION's room view and
    // ROOM_POLL's answer, asked one at a time as the match state is.

    void enterTwos()
    {
        enter(PPOM::MODE_TWOS);
        s.roomEntry = ROOM_ENTRY_TWOS;   // its party is made by the CSS (tickRoom)
        s.twosNotice[0] = 0;
        s.twosNoticeFrames = 0;
        s.twosRequeue = s.twosToParty = false;
        PPOM::g_block.debug.menuState = 0x10 | ROOM_ENTRY_TWOS;
    }

    void enterRoom(int entry)
    {
        enter(PPOM::MODE_TEAMS);
        s.roomEntry = entry;
        // Leaving goes back to WITH FRIENDS' page (sqMenuMain 0x1C) with this room button
        // highlighted again (netmenu.cpp).
        g_onlineReturnPage = 0;
        g_onlineFriendsCursor = 1;
        PPOM::g_block.debug.menuState = 0x10 | (u32)entry;
    }

    bool roomCss()
    {
        return (s.mode == PPOM::MODE_TEAMS || s.mode == PPOM::MODE_TWOS) && s.roomEntry != ROOM_ENTRY_NONE;
    }

    // ----------------------------------------------------------------------------------------
    // 2v2 (docs/design/2v2.md). The 2V2 CSS is the room CSS of the player's own 2v2 party (a room
    // of kind twos, made when the CSS is entered): its panel and the partner's, which says "Open /
    // A: Enter Code" while nobody is in it (A opens the keypad in its room-code mode: the partner's
    // party code joins that party). START searches: alone at once, with a partner once both are
    // ready (the party then says RS_SEARCHING). The search waits in the waiting room as Unranked's;
    // the four's games are played from the plain online CSS in MODE_TWOS (no panels: the session's
    // four are not the party's two), and when the group ends (GET_MATCH_STATE: IDLE with `percent`
    // 1 / 2) the game searches again by itself or goes back to the party's CSS.
    static bool twosParty() { return s.mode == PPOM::MODE_TWOS && s.roomEntry != ROOM_ENTRY_NONE; }

    // The party's partner: their slot (0-3) while one is in it, else -1.
    static int twosPartner()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        const u8 me = PPOM::g_block.local.localPort;
        if (!(se.roomFlags & PPOM::RF_IN) || !(se.roomFlags & PPOM::RF_TWOS)) return -1;
        for (int i = 0; i < PPOM::SESSION_PLAYERS; i++) {
            if (i != me && (se.players[i].roomSlot & PPOM::SLOT_TAKEN)) return i;
        }
        return -1;
    }

    // A player's name from SESSION (UTF-8), "P<n>" without one.
    static void portName(char* out, int port)
    {
        u16Name(out, PPOM::g_block.session.players[port].name);
        if (!out[0]) sprintf(out, "P%d", port + 1);
    }

    // "ann & bob vs cat & dan", this player's team first: the next game's teams once it is set up.
    // At most `size` bytes (the nul included), cut at a whole character: four names of 15
    // characters outside ASCII (up to 45 bytes each) do not fit the status line's 128.
    static void twosVsLine(char* buf, int size)
    {
        const PPOM::Session& se = PPOM::g_block.session;
        const u8 me = PPOM::g_block.local.localPort;
        const u8 mine = me < PPOM::SESSION_PLAYERS ? se.players[me].team : 0;
        // Room for all four names on one side, should the teams not be two and two.
        char side[2][PPOM::SESSION_PLAYERS * (RoomCss::NAME_SIZE + 3)];
        side[0][0] = side[1][0] = 0;
        for (int i = 0; i < PPOM::SESSION_PLAYERS; i++) {
            if (!se.players[i].present) continue;
            char* out = side[se.players[i].team == mine ? 0 : 1];
            char name[RoomCss::NAME_SIZE];
            portName(name, i);
            char* end = out + strlen(out);
            sprintf(end, "%s%s", out[0] ? " & " : "", name);
        }
        char line[2 * sizeof(side[0]) + 8];
        int n = sprintf(line, "%s vs %s", side[0], side[1]);
        if (n > size - 1) n = PPOM::utf8Fit(line, size - 1);
        memcpy(buf, line, n);
        buf[n] = 0;
    }

    // The 2v2 session's line between games (and in the waiting room before game 1): ready up with
    // the seconds left, who is not ready yet, then the teams.
    static void twosConnectedStatus(char* buf, int size)
    {
        const PPOM::Session& se = PPOM::g_block.session;
        const PPOM::Local& lo = PPOM::g_block.local;
        if (!lockedForNext()) {
            if (lockChar() < 0) strcpy(buf, "Select your character");
            else if (lo.readySeconds) sprintf(buf, "Press START to ready (%d)", lo.readySeconds);
            else strcpy(buf, "Press START to ready");
            return;
        }
        if (se.state == PPOM::SS_MATCH_READY && se.game == s.lockedGame) {
            twosVsLine(buf, size);
            return;
        }
        int n = sprintf(buf, "Waiting on: ");
        bool any = false;
        for (int i = 0; i < PPOM::SESSION_PLAYERS; i++) {
            if (!se.players[i].name[0] || ((lo.readyPorts >> i) & 1)) continue;
            char name[RoomCss::NAME_SIZE];
            portName(name, i);
            if (n + (int)strlen(name) + 3 >= 100) break;
            n += sprintf(buf + n, "%s%s", any ? ", " : "", name);
            any = true;
        }
        if (!any) strcpy(buf, "Ready");
    }

    // The search's line in the waiting room (2v2): the group's end that started it again, the
    // partner it searches with, or the partner it waits for (searching, not ready yet).
    static void twosSearchStatus(char* buf)
    {
        const PPOM::Session& se = PPOM::g_block.session;
        int partner = twosPartner();
        char name[RoomCss::NAME_SIZE];
        if (partner >= 0) portName(name, partner);
        if (s.twosNoticeFrames && s.twosNotice[0]) sprintf(buf, "%s - Searching...", s.twosNotice);
        else if (s.pairWait && partner >= 0 && (se.players[partner].roomSlot & PPOM::SLOT_READY))
            sprintf(buf, "Connecting to %s...", name);
        else if (partner >= 0 && !(se.players[partner].roomSlot & PPOM::SLOT_READY)) sprintf(buf, "Waiting for %s", name);
        else if (partner >= 0) sprintf(buf, "Searching with %s...", name);
        else strcpy(buf, "Searching for players");
    }

    static void startSearch();

    // Search the 2v2 queue: with the party's code (its players search together) when in one.
    static void startTwosSearch()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        s.code[0] = 0;
        if ((se.roomFlags & PPOM::RF_IN) && (se.roomFlags & PPOM::RF_TWOS)) {
            memcpy(s.code, se.roomCode, 4);
            s.code[4] = 0;
        }
        s.twosRequeue = false;
        startSearch();
    }

    // The group ended (GET_MATCH_STATE: IDLE, `percent` 1 or 2): the line, and what comes next.
    static void twosEnded(u8 kind, const char* text)
    {
        strncpy(s.twosNotice, text, sizeof(s.twosNotice) - 1);
        s.twosNotice[sizeof(s.twosNotice) - 1] = 0;
        s.twosNoticeFrames = s.twosNotice[0] ? 600 : 0;
        s.twosRequeue = kind == 1;
        s.twosToParty = kind != 1;
    }

    static int roomGame() { return PPOM::g_block.session.game; }

    static bool roomIn()
    {
        return (PPOM::g_block.session.roomFlags & PPOM::RF_IN) && PPOM::g_block.local.room == PPOM::RP_IN;
    }

    static int roomMe()
    {
        int p = PPOM::g_block.local.localPort;
        return p >= 0 && p < PPOM::SESSION_PLAYERS ? p : -1;
    }

    static bool roomLockedForNext() { return roomGame() && s.lockedGame == roomGame(); }

    // A set's character step (Ranked's, a room's set; Slippi's order) that is not this player's
    // yet: the winner picks first, the loser after seeing it. The token stays where it is until
    // then (staging 2026-10-12: picked up during the winner's turn it could not be put down).
    static bool waitsForCharTurn()
    {
        return stepSession() && s.step.active && s.step.type == PPOM::STEP_CHAR && !s.step.myTurn;
    }

    // A desynced game starts again (Ranked, a room's set; GameSetup's Resume step): the characters
    // stay as they were (the token cannot be picked up), START readies up, and when the step's
    // time is up the game readies the player itself.
    static bool resumeStep()
    {
        return stepSession() && s.step.active && s.step.type == PPOM::STEP_RESUME;
    }

    static bool roomLocked()
    {
        // Ready, or the room is starting (the lock-in must not change then), or a game is armed.
        // In a set's session also when Dolphin has this player locked in for the next game (its
        // panel bit, from the session's lock-in), whatever this CSS thinks: a locked-in token is
        // never picked up (staging 2026-10-12: a ready player picked it up and could not put it
        // down).
        const PPOM::Session& se = PPOM::g_block.session;
        const int me = roomMe();
        const bool sessionReady = stepSession() && me >= 0 && me < PPOM::SESSION_PLAYERS &&
                                  (se.players[me].roomSlot & PPOM::SLOT_READY);
        return roomLockedForNext() || g_onlineMatchGame != 0 || sessionReady ||
               (roomIn() && se.roomStatus == 1);
    }

    // This player's own room game (not a set's) is on and its match has not started: its session
    // is connecting or connected, and the room says in game until the game is over, so it never
    // waits again before then. Back on the CSS unlocked here (the stage select left without a
    // pick), START locks in again for the session; before, START waited for a room that never
    // waited, and the session waited for that lock-in until someone left the room (prod
    // 2026-10-27, room RHKR, twice in an hour). No SIT OUT here: it took the lock-in back first,
    // and mm refuses it in the player's own game.
    static bool roomOwnGameBeforeMatch()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        const PPOM::Local& lo = PPOM::g_block.local;
        const PPOM::RoomPlay& play = se.play;
        const bool setOn = play.valid && play.setOn && !(play.setFlags & PPOM::SET_FINISHED);
        return roomIn() && se.roomStatus == 2 && !(se.roomFlags & PPOM::RF_WATCH) && !setOn &&
               !g_onlineMatchGame && (lo.state == PPOM::LS_CONNECTING || lo.state == PPOM::LS_CONNECTED);
    }

    // Every open slot has a player (the room can start once all are ready, rooms.md #7).
    // This player sits out the room's games (SIT OUT, or outside a set that is on).
    static bool roomSittingOut()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        int me = roomMe();
        return roomIn() && me >= 0 && (se.players[me].roomSlot & PPOM::SLOT_SITTING_OUT);
    }

    // Every player picks the stage at once: a room whose ruleset says so (CHOICE_ANYONE_PICKS, no
    // set), or Direct (its session's flag, the server's; Sarah's board, 2026-10-29).
    static bool anyonePicksHere()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        const PPOM::RoomPlay& p = se.play;
        if (roomCss()) return p.valid && p.bestOf == 0 && p.stageChoice == PPOM::CHOICE_ANYONE_PICKS;
        return s.mode == PPOM::MODE_DIRECT && se.state != PPOM::SS_NONE && p.anyonePicks == 1;
    }

    // This player picks the next room game's stage (the last game's loser; of several pickers,
    // a draw, the lowest port), as Direct's loser. Where anyone picks, every player with the pick
    // (the server's: every player of the game) picks, all on the stage select at once.
    static bool roomPicksStage()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        int me = roomMe();
        if (!roomIn() || me < 0) return false;
        if (anyonePicksHere()) return se.players[me].picksStage != 0;
        for (int i = 0; i < PPOM::SESSION_PLAYERS; i++) {
            if (se.players[i].picksStage) return i == me;
        }
        return false;
    }

    // Anyone picks, on the stage select (stage_legal.cpp): A on a stage (START: a random one) is
    // this player's pick, sent at once in the lock-in (its stage), and the stage select stays
    // until the game's host has taken the first pick it saw: then every machine's stage select
    // leaves with that stage (SESSION's), the pick that was first or not, and the match starts.
    int anyoneSss()
    {
        if (!g_onlinePickStage || !anyonePicksHere()) return ANY_NONE;
        if (PPOM::g_block.local.state != PPOM::LS_CONNECTED) return ANY_GONE;
        const PPOM::Session& se = PPOM::g_block.session;
        if (roomLockedForNext() && se.state == PPOM::SS_MATCH_READY && se.game == roomGame()) return ANY_DECIDED;
        return roomLockedForNext() && s.lockStage != PPOM::STAGE_PENDING ? ANY_PICKED : ANY_PICKING;
    }

    u16 anyoneStage() { return PPOM::g_block.session.stageKind; }

    bool anyonePick(u16 kind, u16 asl)
    {
        if (anyoneSss() != ANY_PICKING || s.lockStage != PPOM::STAGE_PENDING) return false;
        PPOM::setLockInStage(kind, asl);
        s.lockStage = kind;
        playSE(1);   // the menus' decide
        return true;
    }

    const char* anyoneText()
    {
        // (Sarah's board, 2026-10-29: the one line, the same as the MATCH SETUP row's help)
        return anyoneSss() != ANY_NONE ? "ANYONE: Everyone picks at once" : "";
    }

    void u16Name(char* out, const u16* in)
    {
        // (the game's font has Latin-1 and kana; kanji, hangul and the like print as its ■)
        int o = 0;
        for (int n = 0; n < RoomCss::NAME_CHARS && in[n]; n++) {
            u16 c = in[n];
            if (c >= 0xFF01 && c <= 0xFF5E) c = (u16)(c - 0xFEE0);
            PPOM::putUtf8(out, &o, RoomCss::NAME_SIZE, c);
        }
        out[o] = 0;
    }

    // The CSS id of a gmCharacterKind (the inverse of charKindOf over the build's slots).
    static int cssOfKind(int kind)
    {
        return Build::cssOfKind(kind);
    }

    // The other three areas' panels (areas 1-3): each shows the room slot it stands at
    // (RoomCss::portOfArea: panels are in slot order on every screen, the local player's own
    // panel, area 0, at the local slot).
    // A panel's stars (RoomCss::PanelView), as Brawl's Versus CSS counts them: the games the
    // slot's player won in the room since they joined it, set games too (Dolphin: room-state
    // `wins`). A set's score is on the room's line; the host is shown by "Host: <name>" (bug
    // report #196, Sarah's board 2026-11-30: until then a set's score, else the host's one star).
    static int roomStars(int slot)
    {
        if (slot < 0 || slot >= PPOM::SESSION_PLAYERS) return 0;
        int wins = PPOM::g_block.session.players[slot].roomWins;
        return wins < 100 ? wins : 99;
    }

    // The room's rules have P+'s STOCK CONTROL, in a stock match (P+ shows no STOCKS box in time
    // and coin: its hook at sel_char 0x80693138).
    static bool roomStaminaHp() { return roomIn() && staminaOn(); }

    static bool roomStockControl() { return roomIn() && stockControlOn(); }

    static void roomPanels(RoomCss::PanelView v[3], int* myTeam)
    {
        const PPOM::Session& se = PPOM::g_block.session;
        int me = roomMe();
        bool in = roomIn();
        u8 taken = 0;
        *myTeam = in && me >= 0 ? se.players[me].roomTeam : -1;
        if (in && me >= 0 && (se.players[me].roomSlot & PPOM::SLOT_TAKEN)) taken |= (u8)(1 << me);
        for (int k = 0; k < 3; k++) {
            int i = in ? RoomCss::portOfArea(k + 1) : -1;
            RoomCss::PanelView& p = v[k];
            memset(&p, 0, sizeof(p));
            p.css = 0x28;
            p.team = PPOM::TEAM_NONE;
            if (i < 0 || i >= PPOM::SESSION_PLAYERS || i == me) continue;   // PV_CLOSED
            const PPOM::SessionPlayer& pl = se.players[i];
            u8 bits = pl.roomSlot;
            p.team = pl.roomTeam < PPOM::TEAM_COUNT ? pl.roomTeam : PPOM::TEAM_NONE;
            if (!(bits & PPOM::SLOT_OPEN)) {
                p.kind = RoomCss::PV_CLOSED;
            } else if (!(bits & PPOM::SLOT_TAKEN)) {
                p.kind = RoomCss::PV_SEARCHING;
            } else {
                taken |= (u8)(1 << i);
                u16Name(p.name, pl.name);
                p.stars = (u8)roomStars(i);
                // Ready: the lock-in; not yet: the coin they have placed (the user's, 2026-10-18).
                int css = pl.roomChar != 0xFF ? cssOfKind(pl.roomChar) : -1;
                p.sittingOut = (bits & PPOM::SLOT_WATCHING) ? 2 : (bits & PPOM::SLOT_SITTING_OUT) ? 1 :
                               ((PPOM::g_block.local.resultsPorts >> i) & 1) ? 3 : 0;
                if (bits & PPOM::SLOT_IN_GAME) {
                    p.kind = RoomCss::PV_IN_GAME;
                } else if (css >= 0) {
                    p.kind = (bits & PPOM::SLOT_READY) ? RoomCss::PV_READY : RoomCss::PV_CHOOSING;
                    p.css = (u8)css;
                    p.costume = Skins::panelCostume(i, pl.roomCostume);   // (an alt shows its colour)
                    // Locked in on RANDOM: the panel shows RANDOM, as that player's own does (the
                    // drawn character is not seen before the match).
                    if (pl.roomCostume & PPOM::COSTUME_RANDOM) {
                        p.css = 0x29;
                        p.costume = 0;
                    }
                    p.stocks = pl.roomStocks <= PPOM::MAX_PICKED_STOCKS ? pl.roomStocks : 0;
                    // Stamina: the HP they picked (their box's count, HP / 10).
                    if (staminaOn()) {
                        u16 hp = se.special.roomHp[i];
                        p.stocks = hp >= 10 && hp <= PPOM::MAX_PICKED_HP ? (u8)(hp / 10) : 0;
                    }
                } else if (bits & PPOM::SLOT_READY) {
                    // Ready without a character shown: game 1 of a set is a blind pick (the
                    // server keeps the character from the others, room-rules.md §2).
                    p.kind = RoomCss::PV_READY;
                    p.css = 0x28;
                } else {
                    p.kind = RoomCss::PV_CHOOSING;
                }
            }
        }
        // Sounds (rooms.md #16): a player joining gets Brawl's own join sound (SE 0x2051, what
        // its Wi-Fi CSS plays when a member arrives, sel_char text+0x12DE8); one leaving the back
        // sound, as an opponent leaving Direct.
        if (in && s.roomSeen && taken != s.roomTaken) {
            if (taken & ~s.roomTaken) playSE(0x2051);
            else playSE(SE_BACK);
        }
        s.roomTaken = taken;
        s.roomSeen = in;
    }

    static void onRoomStatus(const PPOM::Response& r)
    {
        s.roomPollPending = false;
        if (r.status != 0) return;
        const PPOM::RoomStatus& st = *(const PPOM::RoomStatus*)r.payload;
        char text[sizeof(s.roomText)];
        PPOM::u16ToUtf8(text, sizeof(text), st.text, sizeof(st.text) / 2);
        bool error = st.error != 0;
        // The error sound when an error appears (Slippi's CSS; rooms-game-interface.md).
        if (error && (!s.roomError || strcmp(text, s.roomText) != 0)) playSE(SE_ERROR);
        s.roomPhase = st.phase <= PPOM::RP_IN ? st.phase : PPOM::RP_NONE;
        s.roomError = error;
        strncpy(s.roomText, text, sizeof(s.roomText) - 1);
        s.roomText[sizeof(s.roomText) - 1] = 0;
    }

    static void pollRoom()
    {
        if (s.roomPollPending && ++s.roomPollFrames < 60) return;
        postRoom(PPOM::ROOM_POLL, 0, 0, NULL);
        s.roomPollPending = true;
        s.roomPollFrames = 0;
    }

    static void updateRoomStatus()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        if (twosParty() && !s.roomError) {
            // The 2v2 party: the group's end, the keypad's hint, then the server's lines
            // ("Press START to search", "Waiting on: bob", "Searching for players").
            char buf[sizeof(s.twosNotice) + 24];
            if (s.phase == PH_ERROR && s.error[0]) {
                setStatus(s.error, true);   // the failed search's reason; START searches again
                return;
            }
            // Searching (the waiting room's banner) or connecting: the search's own lines.
            if (s.phase == PH_SEARCHING || s.phase == PH_CONNECTING) {
                char line[sizeof(s.twosNotice) + 64];
                if (s.phase == PH_SEARCHING) twosSearchStatus(line);
                else strcpy(line, "Connecting...");
                setStatus(line, false);
                return;
            }
            if (CodeEntry::active()) {
                setStatus("Enter your partner's 2v2 code", false);
                return;
            }
            if (s.twosNoticeFrames && s.twosNotice[0]) {
                sprintf(buf, "%s - Press START", s.twosNotice);
                setStatus(buf, false);
                return;
            }
            if (selectedChar() < 0 && !roomLockedForNext()) {
                setStatus("Select your character", false);
                return;
            }
            if (roomIn() && twosPartner() < 0) {
                setStatus("Press START to search", false);
                return;
            }
        }
        if (stepSession() && s.step.active && s.stepText[0] &&
            (!roomLockedForNext() || resumeStep() || s.step.type == PPOM::STEP_CHAR) && !s.roomError) {
            setStatus(s.stepText, false);   // the set's step: whose turn, the seconds left
            return;
        }
        bool rulesRed = false;
        const char* rulesText = s.roomError ? NULL : RoomRules::statusText(&rulesRed);
        if (rulesText && roomIn()) {
            setStatus(rulesText, rulesRed);
            return;
        }
        if (roomIn() && se.roomStatus == 0 && roomPicksStage() && !roomLockedForNext() && lockChar() >= 0 &&
            !s.roomError && !roomSittingOut()) {
            setStatus("Press START to select stage", false);   // Direct's (rooms.md §3)
            return;
        }
        // In the room's game session, before its match: the picker on the stage select (the
        // server's line says "In game" for the whole session).
        int picker = s.roomError ? -1 : otherPickerChoosing(true);
        if (picker >= 0) {
            char buf[32];
            sprintf(buf, "P%d choosing stage...", picker + 1);
            setStatus(buf, false);
            return;
        }
        // Unlocked in this player's own game before its match: START locks in again.
        if (roomOwnGameBeforeMatch() && !roomLockedForNext() && lockChar() >= 0 && !s.roomError) {
            setStatus(roomPicksStage() ? "Press START to select stage" : "Press START to lock in", false);
            return;
        }
        if (s.roomText[0] && (roomActive() || s.roomError)) {
            setStatus(s.roomText, s.roomError);
            return;
        }
        if (s.roomEntry == ROOM_ENTRY_CREATE && !roomIn()) {
            setStatus("Creating room", false);
            return;
        }
        if (selectedChar() < 0) {
            setStatus("Select your character", false);
        } else if (!roomIn()) {
            setStatus("Press START to enter code", false);
        } else if (roomLockedForNext()) {
            setStatus("Ready", false);
        } else {
            setStatus("Press START to lock in", false);
        }
    }

    // Connected for a room game: Direct's path (tickConnected), with Session.game as the room's
    // next game also between games.
    static void roomMatch()
    {
        int game = roomGame();
        if (!game || s.lockedGame != game || g_onlineMatchGame) return;
        const PPOM::Session& se = PPOM::g_block.session;
        if (se.state == PPOM::SS_MATCH_READY && se.game == game) {
            g_onlineMatchGame = (u8)game;
            PPOM::g_block.debug.scratch[10] = 0x100 * game;
            // (where anyone picks, a stage select left once another pick was taken leaves its
            // own here: it is not the next game's)
            OnlineMatch::clearPickedStage();
            leaveCss(1);
            return;
        }
        if (s.lockStage != PPOM::STAGE_PENDING) return;
        const u16 pick = OnlineMatch::pickedStage();
        if (pick == OnlineMatch::PICK_CANCELLED) {
            unlock();
        } else if (pick != 0xFFFF) {
            lockInPick(game, pick, OnlineMatch::pickedAsl());
            OnlineMatch::clearPickedStage();
            // Not locked in with the pick (no character): unlocked, START again, rather than the
            // stage select again at once.
            if (s.lockStage == PPOM::STAGE_PENDING) unlock();
        } else if (PPOM::g_block.local.remoteReady) {
            g_onlinePickStage = 1;
            leaveCss(1);
        }
    }


    // ----------------------------------------------------------------------------------------
    // The room's settings on screen (staging feedback 2026-10-10, two rounds): Public / Private
    // and FFA / Teams are the CSS's own ITEM and STAGE buttons at the right end of the bar,
    // relabelled (RoomCss::headerButtons) and pressed as the game presses them (the hand's
    // buttons 0x19 / 0x1A, cssSwitchButtons -> s_headerPress); L and R do the same. Under
    // LEAVE: the room's host, "Host: <name>", or for the host "A: open/close / Hold A: kick"
    // (window 2 of the rule line's MuMsg, attached as the own-code window). Window units are 1.3
    // screen pixels (2000 wide) from x = 1265 px (found live).
    static const u32 ROOM_HOST_WINDOW = 2;
    // (x1, x2 and y: cssPlace() [7..9])
    static const float ROOM_HOST_HALF = 40.0f, ROOM_HOST_SCALE = 0.72f;
    // The room's ruleset and set (room_play.cpp cssLine), centred on the gap between the character
    // grid and the panels: window 3 (unused by the CSS), attached as window 2.
    static const u32 ROOM_PLAY_WINDOW = 3;
    // (x1, x2 and y: cssPlace() [10..12])
    static const float ROOM_PLAY_HALF = 20.0f, ROOM_PLAY_SCALE = 0.6f;
    // Staging feedback 2026-10-12: a long ruleset name with the score did not fit and was cut. One
    // line while it fits (ROOM_PLAY_FIT: font units at scale 1, as statusWidths measures, about
    // 1.5 px each at 2000 wide, for the window's 1400 px), else the ruleset and the set on two
    // lines at ROOM_PLAY_SCALE2, smaller still if a line is wider than the window.
    static const int ROOM_PLAY_FIT = 900;
    static const float ROOM_PLAY_SCALE2 = 0.5f, ROOM_PLAY_LINES = 17.0f;
    static char s_playPrinted[200];
    // A build whose character grid reaches down to that line (Cobalt's, vBrawl's: board card,
    // 2026-12-08) has it as a column under the host's lines instead (g_cssText [3]): "Ruleset:",
    // the ruleset's name, "Bo3:" and the set's score, or the stage choice, each a line of its own,
    // left-aligned from cssPlace() [10] .. [11], its first line at [12]. A line wider than the
    // column is narrowed by the window to fit.
    static const float ROOM_COLUMN_SCALE = 0.6f, ROOM_COLUMN_LINES = 25.0f, ROOM_COLUMN_HALF = 12.0f;
    static bool roomPlayColumn() { return g_cssText[3] != 0.0f; }
    // The room's lines' colour (g_cssText [0..2]: P+'s white; a build with light art has a dark one).
    static u8 roomTextColour(int i)
    {
        float v = g_cssText[i];
        return v <= 0.0f ? 0 : v >= 255.0f ? 0xFF : (u8)v;
    }

    // The room's Teams setting as ROOM_TEAMS takes it: 0 off, 1 the rainbow team battle, 2 the
    // teams' costumes, 3 RANDOM (the rainbow one with teams mm deals), 4 RANDOM in the teams'
    // costumes (Sarah's board, 2026-12-01).
    // The shade of the team's colour the local player has in TEAMS with the teams' costumes (P+'s
    // "team set"): which of the character's costumes of the team's colour (tickRoom).
    static int s_teamShade = 0;

    // The room's PUBLIC / FRIENDS / INVITE / PRIVATE as ROOM_PUBLIC takes it: 1 public, 2 friends
    // only (listed to the friends of its players, docs/design/friends.md), 3 invite only (joinable
    // only through a launcher invite, rooms.md §1.5: RF_PUBLIC and RF_FRIENDS together), 0 private.
    static int roomVisibility(const PPOM::Session& se)
    {
        const bool pub = (se.roomFlags & PPOM::RF_PUBLIC) != 0, friends = (se.roomFlags & PPOM::RF_FRIENDS) != 0;
        if (pub && friends) return 3;
        if (pub) return 1;
        return friends ? 2 : 0;
    }

    static int roomTeamsKind(const PPOM::Session& se)
    {
        if (!(se.roomFlags & PPOM::RF_TEAMS)) return 0;
        const bool colours = (se.roomFlags & PPOM::RF_TEAM_COLORS) != 0;
        if (se.roomFlags & PPOM::RF_RANDOM_TEAMS) return colours ? 4 : 3;
        return colours ? 2 : 1;
    }

    // The ruleset's and the host's lines for the room's bar's tags (room_bar.h), as roomButtons has
    // them for its windows.
    static void roomBarText(bool in, bool host)
    {
        const PPOM::Session& se = PPOM::g_block.session;
        char play[192];
        play[0] = 0;
        char hostName[RoomCss::NAME_SIZE];
        hostName[0] = 0;
        if (in) {
            char side[2][RoomCss::NAME_SIZE];
            for (int i = 0; i < 2; i++) {
                u8 port = se.play.sides[i];
                side[i][0] = 0;
                if (port < PPOM::SESSION_PLAYERS) u16Name(side[i], se.players[port].name);
                if (!side[i][0]) strcpy(side[i], i ? "P2" : "P1");
            }
            RoomPlay::cssLine(play, sizeof(play), side[0], side[1]);
            if (se.roomHost < PPOM::SESSION_PLAYERS) u16Name(hostName, se.players[se.roomHost].name);
        }
        RoomBar::play(play);
        RoomBar::host(host, hostName);
    }

    static void roomButtons(bool in, bool host)
    {
        const PPOM::Session& se = PPOM::g_block.session;
        roomBarText(in, host);
        RoomCss::headerButtons(in ? roomVisibility(se) : 0, in ? roomTeamsKind(se) : 0);
        WordButtons::header(in, in ? roomVisibility(se) : 0, in ? roomTeamsKind(se) : 0);   // (a CSS without the art)
        ButtonArt::header(in);
        RoomBar::header(in, in ? roomVisibility(se) : 0, in ? roomTeamsKind(se) : 0, host);
        MuMsg* m = s.cssMsg;
        if (!m || !s.haveWindow) return;
        if (!s.roomBtnsShown) {
            u8* task = cssTask();
            u32 obj = (u32)Build::cssModel(task, RULE_MODEL);
            u32 mdl = isPtr(obj) ? *(u32*)(obj + 0x10) : 0;
            u8* message = (u8*)m->m_message;
            u32 bufs = isPtr((u32)message) ? *(u32*)(message + 0x1D8) : 0;
            if (!isPtr(mdl) || !isPtr(bufs) || *(u32*)((u8*)m + 0x10) <= ROOM_PLAY_WINDOW) return;
            float size = *(float*)(*(u32*)bufs + 0x28);
            Online::attachMsgWindow(m, ROOM_HOST_WINDOW, mdl, 0, size);
            WindowSetting* ws = (WindowSetting*)(*(u32*)((u8*)m + 0xC) + 0x48 * ROOM_HOST_WINDOW);
            const float* place = cssPlace();
            ws->x1 = place[7];
            ws->x2 = place[8];
            // the bar's own vertical place (the status window's), lower (window y grows down)
            float mid = (s.windowY1 + s.windowY2) * 0.5f;
            ws->y1 = mid + ROOM_HOST_HALF * place[13] + place[9];
            ws->y2 = mid - ROOM_HOST_HALF * place[13] + place[9];
            ws->scaleX = ws->scaleY = ROOM_HOST_SCALE * place[13];
            ws->lineSpace = 30.0f * place[13];
            m->setAlignMode(ROOM_HOST_WINDOW, MuMsg::Align_Left);
            m->setFontColor(ROOM_HOST_WINDOW, roomTextColour(0), roomTextColour(1), roomTextColour(2), 0xFF);
            s.roomBtnPrinted[0][0] = 1;   // not printed yet
            Online::attachMsgWindow(m, ROOM_PLAY_WINDOW, mdl, 0, size);
            WindowSetting* wp = (WindowSetting*)(*(u32*)((u8*)m + 0xC) + 0x48 * ROOM_PLAY_WINDOW);
            wp->x1 = place[10];
            wp->x2 = place[11];
            wp->y1 = mid + ROOM_PLAY_HALF * place[13] + place[12];
            wp->y2 = mid - ROOM_PLAY_HALF * place[13] + place[12];
            wp->scaleX = wp->scaleY = ROOM_PLAY_SCALE * place[13];
            m->setAlignMode(ROOM_PLAY_WINDOW, roomPlayColumn() ? MuMsg::Align_Left : MuMsg::Align_Center);
            m->setFontColor(ROOM_PLAY_WINDOW, roomTextColour(0), roomTextColour(1), roomTextColour(2), 0xFF);
            s_playPrinted[0] = 1;
            s.roomBtnsShown = true;
        }
        // The ruleset and the set: the sides' players by their in-game ports (the room's slots).
        char play[192];
        play[0] = 0;
        if (in && !RoomRules::isOpen()) {   // (under the rules menu it showed below the STAGE SWITCH)
            char side[2][RoomCss::NAME_SIZE];
            for (int i = 0; i < 2; i++) {
                u8 port = se.play.sides[i];
                side[i][0] = 0;
                if (port < PPOM::SESSION_PLAYERS) u16Name(side[i], se.players[port].name);
                if (!side[i][0]) strcpy(side[i], i ? "P2" : "P1");
            }
            RoomPlay::cssLine(play, sizeof(play), side[0], side[1]);
        }
        if (RoomBar::on()) play[0] = 0;   // (the room's bar's tags show it: roomBarText)
        // One line ("Ruleset: X   Bo3: a 1 - 0 b") when it fits, else two.
        char* nl = NULL;   // (the DOL has no strchr)
        for (char* q = play; *q && !nl; q++) if (*q == '\n') nl = q;
        char line[200];
        float scale = ROOM_PLAY_SCALE;
        bool two = false;
        int columnLines = 0;
        if (roomPlayColumn()) {
            // The column: a break after "Ruleset:" and after the set's "BoN:" (cssLine's two lines).
            int n = 0;
            columnLines = play[0] ? 1 : 0;
            for (const char* q = play; *q && n < (int)sizeof(line) - 2; q++) {
                line[n++] = *q;
                bool label = *q == ':' && q[1] == ' ' &&
                             ((q - play == 7 && play[0] == 'R') ||   // ("Ruleset: ", cssLine's start)
                              (nl && q > nl && q - nl <= 4 && nl[1] == 'B' && nl[2] == 'o'));
                if (label) {
                    line[n++] = '\n';
                    q++;   // (the space after it)
                    columnLines++;
                } else if (*q == '\n') {
                    columnLines++;
                }
            }
            line[n] = 0;
            scale = g_cssText[4] > 0.0f ? g_cssText[4] : ROOM_COLUMN_SCALE;
        } else if (nl) {
            int a = (int)(nl - play);
            memcpy(line, play, a);
            strcpy(line + a, "   ");
            strcpy(line + a + 3, nl + 1);
            int w = statusWidths(line, (int)strlen(line), NULL);
            if (w * ROOM_PLAY_SCALE > ROOM_PLAY_FIT) {
                two = true;
                strcpy(line, play);
                int w1 = statusWidths(play, a, NULL), w2 = statusWidths(nl + 1, (int)strlen(nl + 1), NULL);
                int wmax = w1 > w2 ? w1 : w2;
                scale = ROOM_PLAY_SCALE2;
                if (wmax * scale > ROOM_PLAY_FIT) scale = (float)ROOM_PLAY_FIT / (float)wmax;
            }
        } else {
            strcpy(line, play);
        }
        if (strcmp(line, s_playPrinted) != 0) {
            WindowSetting* wp = (WindowSetting*)(*(u32*)((u8*)m + 0xC) + 0x48 * ROOM_PLAY_WINDOW);
            const float k = cssPlace()[13];   // (the build's text size in these windows)
            float mid = (s.windowY1 + s.windowY2) * 0.5f + cssPlace()[12];
            float half = (two ? ROOM_PLAY_HALF * 2.0f : ROOM_PLAY_HALF) * k;
            if (columnLines) {
                // (the first line stays where it is as lines come and go: the window grows down)
                float space = ROOM_COLUMN_LINES * k * scale / ROOM_COLUMN_SCALE;
                wp->y1 = mid + ROOM_COLUMN_HALF * k + space * (float)(columnLines - 1);   // (y grows down)
                wp->y2 = mid - ROOM_COLUMN_HALF * k;
                wp->lineSpace = space;
            } else {
                wp->y1 = mid + half;
                wp->y2 = mid - half;
            }
            wp->scaleX = wp->scaleY = scale * k;
            if (two) wp->lineSpace = ROOM_PLAY_LINES * k;
            m->printf(ROOM_PLAY_WINDOW, "%s", line);
            strcpy(s_playPrinted, line);
        }
        char text[64];
        text[0] = 0;
        // (not under the rules menu, where it read as the menu's own help)
        if (in && !RoomRules::isOpen()) {
            char hostName[RoomCss::NAME_SIZE];
            hostName[0] = 0;
            if (se.roomHost < PPOM::SESSION_PLAYERS) u16Name(hostName, se.players[se.roomHost].name);
            if (host) strcpy(text, "A: open/close\nHold A: kick");
            else sprintf(text, "Host:\n%s", hostName);
            if (RoomBar::on()) text[0] = 0;   // (the room's bar's tags show it: roomBarText)
        }
        if (strcmp(text, s.roomBtnPrinted[0]) == 0) return;
        m->printf(ROOM_HOST_WINDOW, "%s", text);
        strncpy(s.roomBtnPrinted[0], text, sizeof(s.roomBtnPrinted[0]) - 1);
        s.roomBtnPrinted[0][sizeof(s.roomBtnPrinted[0]) - 1] = 0;
    }

    // Not ready: the coin placed on the CSS goes to the others before START (the user's,
    // 2026-10-18), as a lock-in without its ready (Dolphin sends it as room-ready {ready: false,
    // character}; the gameplay session takes only a ready lock-in). Its character is the coin's,
    // never drawn: RANDOM is sent as RANDOM (cssChar 0x29), which Dolphin shows the others as
    // RANDOM. The coin in the hand: no character. Only between games outside a session (a set's
    // session takes its lock-ins itself), and never while locked in.
    static void roomPreview(bool may)
    {
        if (!may || roomLocked() || stepSession() || CodeEntry::active()) return;
        int c = selectedChar();
        if (c < 0) {
            PPOM::writeLockIn(false, 0xFF, 0xFF, 0, 0xFFFF, 0, 0, NULL, s.startPad);
            return;
        }
        int coin = plainCss(c);
        u8 kind = previewKind(coin);
        const u8 costume = (u8)lockCostume(kind);
        Skins::takeOwn(true);   // (the skin on the coin, for the others' panels)
        PPOM::writeLockIn(false, (u8)coin, kind, costume, 0xFFFF, 0, (u8)roomGame(), NULL, s.startPad);
    }

    // A 2v2 session's CSS (2026-11-03: as in Ranked, the match goes back to the CSS, where everyone
    // sees the names and teams, picks a character and sees everyone else's): the four players'
    // panels as a room's, from SESSION's room fields (Dolphin's PutTwosLobby, RF_TWOS without
    // RF_IN): each player's name, the character they locked in or have placed, READY, and the team
    // colour of the next game. The teams are shown only: nothing here changes them (the CSS's
    // team click stays Brawl's plain one, g_cssTeamRoom 0). The local player's placed coin goes to
    // the others as a lock-in that is not ready.
    static void tickTwosLobby()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        if (!(se.roomFlags & PPOM::RF_TWOS) || (se.roomFlags & PPOM::RF_IN)) return;
        const int me = PPOM::g_block.local.localPort;
        if (me >= PPOM::SESSION_PLAYERS) return;
        const int game = sessionGame();
        if (game && !lockedForNext()) {
            int c = selectedChar();
            if (c < 0) {
                PPOM::writeLockIn(false, 0xFF, 0xFF, 0, 0xFFFF, 0, 0, NULL, s.startPad);
            } else {
                int coin = plainCss(c);
                u8 kind = previewKind(coin);
                const u8 costume = (u8)lockCostume(kind);
                Skins::takeOwn(true);
                PPOM::writeLockIn(false, (u8)coin, kind, costume, 0xFFFF, 0, (u8)game, NULL, s.startPad);
            }
        }
        RoomCss::setTwos(true);   // (a player gone: their panel is not shown)
        RoomCss::setLocalSlot(me, true);
        RoomCss::PanelView views[3];
        for (int k = 0; k < 3; k++) {
            int i = RoomCss::portOfArea(k + 1);
            RoomCss::PanelView& v = views[k];
            memset(&v, 0, sizeof(v));
            v.css = 0x28;
            v.team = PPOM::TEAM_NONE;
            if (i < 0 || i >= PPOM::SESSION_PLAYERS || i == me) continue;   // PV_CLOSED
            const PPOM::SessionPlayer& pl = se.players[i];
            if (!(pl.roomSlot & PPOM::SLOT_TAKEN)) continue;
            v.team = pl.roomTeam < PPOM::TEAM_COUNT ? pl.roomTeam : PPOM::TEAM_NONE;
            u16Name(v.name, pl.name);
            int css = pl.roomChar != 0xFF ? cssOfKind(pl.roomChar) : -1;
            if (css >= 0) {
                v.kind = (pl.roomSlot & PPOM::SLOT_READY) ? RoomCss::PV_READY : RoomCss::PV_CHOOSING;
                v.css = (u8)css;
                v.costume = Skins::panelCostume(i, pl.roomCostume);
                if (pl.roomCostume & PPOM::COSTUME_RANDOM) {
                    v.css = 0x29;   // RANDOM, as their own panel shows it
                    v.costume = 0;
                }
            } else {
                v.kind = (pl.roomSlot & PPOM::SLOT_READY) ? RoomCss::PV_READY : RoomCss::PV_CHOOSING;
            }
        }
        const int myTeam = se.players[me].roomTeam < PPOM::TEAM_COUNT ? se.players[me].roomTeam : -1;
        char myName[RoomCss::NAME_SIZE];
        tagName(selectedTag(), myName);
        if (!myName[0]) u16Name(myName, se.players[me].name);
        if (!myName[0]) strcpy(myName, s.ownName);
        RoomCss::tick(views, myTeam >= 0, myTeam, 0, myName, lockedForNext(), RoomCss::BOX_NONE, -1, false);
    }

    // The 2V2 CSS (twosParty, docs/design/2v2.md): the party's two panels. START searches at once
    // alone; with a partner it readies (B takes it back) and the search starts once the party
    // says every player is ready (RS_SEARCHING). A on the open partner panel opens the keypad in
    // its room-code mode: the partner's party code joins their party. None of a room's settings.
    static void cleanup();
    static void tickTwosParty(u32 pressed, u32 held, bool in)
    {
        const PPOM::Session& se = PPOM::g_block.session;
        const u32 BTN_A = 0x100;
        (void)held;
        WordButtons::bar(s.cssMsg, s.haveWindow, s.windowY1, s.windowY2);
        RulesButton::tick(false, false);
        SitOutButton::tick(false, false, false);
        const int me = roomMe();
        const int partner = twosPartner();
        // After a failed search (its line in red), START searches again at once, as on the CSS.
        if (s.phase == PH_ERROR && in && (pressed & BTN_START) && lockChar() >= 0) cleanup();
        if (s.phase != PH_IDLE) {
            // Searching (the screen fades out for the waiting room): Z or B cancels, as on the CSS.
            if ((s.phase == PH_SEARCHING || s.phase == PH_ERROR) && (pressed & (BTN_Z | BTN_B))) {
                if (pressed & BTN_B) maskPressed(BTN_B);
                TrainingRoom::abandon();
                cleanup();
                playSE(SE_BACK);
            }
        } else if (in) {
            if (se.roomStatus == PPOM::RS_SEARCHING && roomLockedForNext() && partner >= 0) {
                startTwosSearch();   // every player of the party is ready: search together
            } else if ((pressed & BTN_START) && lockChar() >= 0 && !roomLockedForNext()) {
                s.twosNoticeFrames = 0;
                if (partner < 0) startTwosSearch();
                else lockIn(roomGame(), 0xFFFF, 0);
            } else if ((pressed & BTN_B) && roomLockedForNext()) {
                maskPressed(BTN_B);   // the coin stays where it is
                unlock();
                playSE(SE_BACK);
            }
            if ((pressed & BTN_A) && partner < 0 && !roomLockedForNext() && RoomCss::panelUnderHand() >= 0) {
                maskPressed(BTN_A);
                CodeEntry::open(LOCAL_PORT, true);
            }
            roomPreview(me >= 0 && s.phase == PH_IDLE);
        }
        RoomCss::setLocalSlot(in && me >= 0 ? me : 0, in);
        RoomCss::PanelView views[3];
        int myTeam = -1;
        roomPanels(views, &myTeam);
        char myName[RoomCss::NAME_SIZE];
        tagName(selectedTag(), myName);
        if (!myName[0]) {
            if (in && me >= 0) u16Name(myName, se.players[me].name);
            else strcpy(myName, s.ownName);
        }
        RoomCss::tick(views, false, -1, 0, myName, roomLockedForNext(), RoomCss::BOX_NONE, -1, false);
    }

    static void tickRoom(u32 pressed, u32 held)
    {
        const PPOM::Session& se = PPOM::g_block.session;
        if (s.roomEntry == ROOM_ENTRY_CREATE && !s.roomCreateSent) {
            postRoom(PPOM::ROOM_CREATE, 1, 0, NULL);   // public by default (rooms.md #17)
            s.roomCreateSent = true;
        }
        // The 2V2 CSS: the player's own party, made once (a partner's code joins theirs instead).
        if (s.roomEntry == ROOM_ENTRY_TWOS && !s.roomCreateSent && !roomActive()) {
            postRoom(PPOM::ROOM_CREATE, 2, 0, NULL);
            s.roomCreateSent = true;
        }
        pollRoom();
        cssSpecialRows();
        bool in = roomIn();
        // A party joined from a room's CSS (the launcher's invite) is the 2V2 CSS, and a room
        // joined from the 2V2 CSS (the launcher's) a room's: the CSS follows what it is in.
        if (in && (se.roomFlags & PPOM::RF_TWOS) && s.mode == PPOM::MODE_TEAMS) {
            s.mode = PPOM::MODE_TWOS;
            s.roomEntry = ROOM_ENTRY_TWOS;
            s.roomCreateSent = true;
        } else if (in && !(se.roomFlags & PPOM::RF_TWOS) && s.mode == PPOM::MODE_TWOS) {
            s.mode = PPOM::MODE_TEAMS;
            s.roomEntry = ROOM_ENTRY_JOIN;
        }
        const bool party = twosParty();
        RoomCss::setTwos(party);
        if (party) {
            RoomBar::tick(false, false);   // (the 2V2 CSS: its own lines)
            tickTwosParty(pressed, held, in);
            return;
        }
        int me = roomMe();
        bool host = in && me >= 0 && se.roomHost == me;
        bool waiting = in && se.roomStatus == 0;
        const u32 BTN_A = 0x100, BTN_L = 0x40, BTN_R = 0x20;
        // P+'s rules menu over the CSS (room_rules.cpp): while it is open its pages take the
        // buttons; the room's own (L/R, START, B, the header buttons, the panels) wait.
        // On the CSS between a running set's games (the room in game, its session on, not in a
        // match): the host may open RULES for End set alone, while not locked in for the next game
        // (a lock-in could start the match under the menu).
        const PPOM::RoomPlay& play = se.play;
        bool setBetween = in && !waiting && host && play.valid && play.setOn && !(play.setFlags & PPOM::SET_FINISHED) &&
                          stepSession() && !g_onlineMatchGame && !roomLockedForNext();
        bool rulesOpen = RoomRules::tick(in, host, waiting, setBetween);
        // RULES next to PUBLIC / FFA (rules_button.cpp); greyed while the menu would not open
        // (a game starting, no room rules), and passed over by the hand under the open menu.
        WordButtons::bar(s.cssMsg, s.haveWindow, s.windowY1, s.windowY2);   // (where its words go, on a CSS without the art)
        RulesButton::tick(in, (waiting || setBetween) && se.rules.valid);
        // SIT OUT / PLAY under it (the user's, 2026-10-18): greyed in this player's own game and
        // while a set is on (its sides play it to the end; mm refuses it then).
        const bool sitting = roomSittingOut();
        const bool meInGame = in && me >= 0 && (se.players[me].roomSlot & PPOM::SLOT_IN_GAME);
        const bool setOn = play.valid && play.setOn && !(play.setFlags & PPOM::SET_FINISHED);
        const bool ownGame = roomOwnGameBeforeMatch();
        const bool maySitOut = in && me >= 0 && se.roomStatus != 1 && !meInGame && !g_onlineMatchGame && !setOn &&
                               !ownGame;
        SitOutButton::tick(in, maySitOut, sitting);
        // The room's own bar and tags (room_bar.h) instead of the build's bar's lines and buttons;
        // the windows those were printed in are printed again (blank, or back) when it comes or goes.
        RoomBar::tick(in, CodeEntry::active());
        static bool s_barOn = false;
        if (RoomBar::on() != s_barOn) {
            s_barOn = RoomBar::on();
            if (s.cssMsg && s.haveWindow) {
                s.ownShown = false;
                s.roomBtnsShown = false;
                printCssStatus();
            }
        }
        // The ruleset and the set on the RULES page's RULESET / SET lines (room_play.cpp).
        RoomPlay::tick(in, host);
        // rules.md #5: a change of the rules or of the ruleset (its set length) took back every ready
        if ((RoomRules::changedNow() || RoomPlay::changedNow()) && waiting && roomLockedForNext()) unlock();
        // So did a change of FFA / rainbow TEAMS / TEAMS (mm's room-teams): unlocked here too, or
        // Dolphin sends the lock-in's ready again at once. With the teams' costumes the costume then
        // goes back to the team's (below) before the player readies again (the user's, 2026-10-21).
        static int s_teamsKindSeen = -1;
        int teamsKind = in ? roomTeamsKind(se) : -1;
        if (teamsKind != s_teamsKindSeen && s_teamsKindSeen >= 0 && teamsKind >= 0 && waiting && roomLockedForNext())
            unlock();
        s_teamsKindSeen = teamsKind;
        // All-Star: the first coin placed after a match starts a new roster.
        if (in && allStarOn(se) && !roomLocked()) allStarFreshStart();
        if (rulesOpen) {
            s_headerPress = 0;
            s.roomKickPort = -1;
            s.roomRHeld = false;
            roomButtons(in, host);   // (the host's "A: open/close" hint goes while the menu is open)
            return;
        }
        // The RULESET line's "Enter code": the keypad's ruleset mode once the menu has closed.
        if (RoomPlay::takeKeypadRequest() && in && host && waiting) {
            CodeEntry::openRuleset(LOCAL_PORT);
            return;
        }
        // Watching the room's game (the user's, 2026-10-19; docs/rooms-game-interface.md): Dolphin
        // put a game this player is not in into SESSION (RF_WATCH). Its match starts from here as
        // the room's own game does, and the game comes back to this CSS after it. A ready from
        // before is taken back: the room does not wait for a watcher, so it would not hold.
        if (in && (se.roomFlags & PPOM::RF_WATCH) && se.state == PPOM::SS_MATCH_READY && se.game &&
            !g_onlineMatchGame && !CodeEntry::active()) {
            if (roomLockedForNext()) unlock();
            g_onlineMatchGame = se.game;
            PPOM::g_block.debug.scratch[9] += 0x10000;   // tests: (with launcher joins) the CSS left
            leaveCss(1);
            return;
        }
        // Back on the CSS: no stage select for the steps any more.
        s.roomStepSss = false;
        // A room's set (Dolphin's GameSetup, as Ranked): the stage steps on the stage select, the
        // characters on the CSS when the step allows (the winner first), START only then.
        const bool holding = in && quitHolding(pressed, roomGame(), roomLockedForNext());
        bool setStep = stepSession() && s.step.active && !holding;
        if (setStep && stepFresh() && !g_onlineMatchGame) {
            if (s.step.toSss) {
                s.roomStepSss = true;
                g_onlinePickStage = 1;
                leaveCss(1);
                return;
            }
            if (!roomLockedForNext() && s.step.mayLock && s.step.timeUp && lockChar() >= 0)
                lockIn(roomGame(), 0xFFFF, 0);
        }
        if (!in) {
            // Not in a room (Join Room, or no longer in one): START enters a room code.
            if ((pressed & BTN_START) && selectedChar() >= 0 && s.roomPhase != PPOM::RP_JOINING) {
                CodeEntry::open(LOCAL_PORT, true);
            }
            s.roomKickPort = -1;
        } else {
            // Sitting out (the host's, or a set that started without us) takes back a ready. So
            // does the stage pick moving to or from this player (someone sat out or plays again;
            // mm took the ready back): the lock-in said whether they pick (STAGE_PENDING).
            if (roomLockedForNext() && !setStep && !g_onlineMatchGame && waiting &&
                (sitting || (s.lockStage == PPOM::STAGE_PENDING) != roomPicksStage())) {
                unlock();
            }
            s_sitPressHeld &= held | pressed;
            pressed &= ~s_sitPressHeld;
            if (pressed & BTN_START) {
                if (setStep) {
                    if (!roomLockedForNext() && s.step.mayLock && lockChar() >= 0) lockIn(roomGame(), 0xFFFF, 0);
                } else if (sitting) {
                    // START while sitting out plays again; it does not ready (the user's, 2026-10-18).
                    if (maySitOut) {
                        postRoom(PPOM::ROOM_SIT_OUT, (u8)me, 0, NULL);
                        s_sitPressHeld |= BTN_START;
                        playSE(1);
                    } else {
                        playSE(SE_ERROR);
                    }
                } else if (!roomLockedForNext() && (waiting || ownGame) && lockChar() >= 0) {
                    lockIn(roomGame(), roomPicksStage() ? PPOM::STAGE_PENDING : 0xFFFF, 0);
                }
            }
            // SIT OUT / PLAY, and A on a card's name plate (Brawl's player / CPU switch offline):
            // the player's own, or the host's on anyone's. Only the plate with the name: the
            // pencil's backdrop beside and below it opens the name tags (RoomCss::plateUnderHand).
            // Sitting out takes a ready back first.
            int plate = (pressed & BTN_A) ? RoomCss::plateUnderHand() : -1;
            if (plate >= 0 && !(se.players[plate].roomSlot & PPOM::SLOT_TAKEN)) plate = -1;   // (an empty slot: the host's open / close below)
            int sitSlot = SitOutButton::pressed() && !(s_sitPressHeld & BTN_A) ? me : -1;
            if (plate >= 0) {
                maskPressed(BTN_A);
                if (plate == me || host) sitSlot = plate;
                else playSE(SE_ERROR);
            }
            if (sitSlot >= 0) {
                bool now = (se.players[sitSlot].roomSlot & PPOM::SLOT_SITTING_OUT) != 0;
                bool slotInGame = (se.players[sitSlot].roomSlot & PPOM::SLOT_IN_GAME) != 0;
                if (!in || se.roomStatus == 1 || slotInGame || setOn || (sitSlot == me && !maySitOut)) {
                    playSE(SE_ERROR);
                } else {
                    if (sitSlot == me && !now && roomLockedForNext()) unlock();
                    postRoom(PPOM::ROOM_SIT_OUT, (u8)sitSlot, now ? 0 : 1, NULL);
                    s_sitPressHeld |= BTN_A;
                    playSE(1);
                }
            }
            if ((pressed & BTN_B) && roomLockedForNext() && waiting && !g_onlineMatchGame) {
                maskPressed(BTN_B);   // the coin stays where it is (as Direct's B)
                unlock();
                playSE(SE_BACK);
            }
            // ITEM (Public / Private) and STAGE (FFA / Teams), pressed with A as the game does
            u8 hdr = s_headerPress;
            s_headerPress = 0;
            // R switches TEAMS when it is let go, unless START was pressed while it was down: that
            // is P+'s "hold R for AltR" lock-in (s.startAlt), which the room's switch must not eat.
            // Neither L nor R switches anything with the hand on the player box: there they step
            // the player's colour (P+'s slot colours, 2026-10-20), and a host changing colour went
            // through FFA / TEAMS and Public / Private with it (a player's report, 2026-10-21).
            // Nor does L on a build whose L steps the panel's character to its L-loads (REX,
            // Raturdays: placedForm) while the panel's character has some: a host stepping Mario
            // to Metal Mario would make the room private too. Nor where L held on START plays
            // the slot's L-load (Cobalt: Build::shieldForm), nor on RANDOM where L+X / L+Y step it
            // to its extra fighters (Combo Mode: Build::randomExtraForm). ITEM with A still switches it.
            bool teamsSwitch = false;
            // (nor in the hand's wait after a colour step, when it reads no button: bug report #1014)
            const bool colourBox = RoomCss::handStaysOnMyPlayerBox();
            u8* area = playerArea();
            const int areaCss = area ? *(const int*)(area + 0x1B8) : -1;
            const bool lLoad = area && (Build::hasSubSlots(areaCss) || Build::hasShieldForm(areaCss) ||
                                        (areaCss == Build::CSS_RANDOM && Build::hasRandomExtras()));
            bool publicSwitch = (pressed & BTN_L) && !colourBox && !lLoad;
            if ((pressed & BTN_R) && host && waiting && !colourBox) s.roomRHeld = true;
            if (s.roomRHeld && (pressed & BTN_START)) s.roomRHeld = false;
            if (s.roomRHeld && !(held & BTN_R) && !(pressed & BTN_R)) {
                s.roomRHeld = false;
                teamsSwitch = host && waiting;
            }
            if (hdr) {
                if (host && hdr == 0x1A && waiting) teamsSwitch = true;   // as R
                else if (host && hdr == 0x19) publicSwitch = true;        // as L
                else playSE(SE_ERROR);
            }
            if (RulesButton::pressed()) RoomRules::open(!waiting);   // host edits, others view; End set
            if (publicSwitch && host) {
                // PUBLIC, then FRIENDS, then INVITE, then PRIVATE, then PUBLIC again (Sarah's board,
                // 2026-11-14; INVITE 2026-12-17).
                static const u8 NEXT[4] = {1, 2, 3, 0};   // by roomVisibility: private, public, friends, invite
                postRoom(PPOM::ROOM_PUBLIC, NEXT[roomVisibility(se)], 0, NULL);
                playSE(1);
            }
            if (teamsSwitch) {
                // FFA, TEAMS in the teams' costumes, TEAMS in rainbow letters (P+'s rainbow team
                // battle), RANDOM (P+'s random teams, mm deals) in the teams' costumes, RANDOM in
                // rainbow letters, FFA again (Sarah's board, 2026-12-01; from 2026-10-21 rainbow
                // TEAMS came first, and RANDOM was the rainbow one only from 2026-11-30).
                static const u8 NEXT[5] = {2, 4, 1, 0, 3};   // by roomTeamsKind
                postRoom(PPOM::ROOM_TEAMS, NEXT[roomTeamsKind(se)], 0, NULL);
                playSE(1);
            }
            // A on a slot's panel: an empty slot opens or closes at once. An occupied one closes
            // (its player removed, free to join again once a slot is open) only while A is held
            // on it for KICK_HOLD_DELAY frames (rooms.md #10), so a press meant for something else
            // there (Brawl's team flag) removes nobody; let go early, the buzzer.
            int port = host && waiting ? RoomCss::panelUnderHand() : -1;   // panels in slot order
            if ((pressed & BTN_A) && port >= 0 && plate < 0) {
                maskPressed(BTN_A);
                u8 bits = se.players[port].roomSlot;
                if (bits & PPOM::SLOT_TAKEN) {
                    s.roomKickPort = port;
                    s.roomKickHeld = 0;
                } else {
                    postRoom(PPOM::ROOM_SLOT, (u8)port, (bits & PPOM::SLOT_OPEN) ? 0 : 1, NULL);
                    playSE(1);
                }
            }
            // The held field (+0x8) has A a frame after the press (harness, 2026-10-12: the hold
            // was let go on the frame it began and nobody could be removed), so the press counts.
            if (s.roomKickPort >= 0) {
                if (port != s.roomKickPort || !(se.players[port].roomSlot & PPOM::SLOT_TAKEN)) {
                    s.roomKickPort = -1;   // the hand moved off, the player left, or a game started
                } else if (!((held | pressed) & BTN_A)) {
                    s.roomKickPort = -1;
                    playSE(SE_ERROR);
                } else if (++s.roomKickHeld > KICK_HOLD_DELAY) {
                    postRoom(PPOM::ROOM_SLOT, (u8)port, 0, NULL);
                    s.roomKickPort = -1;
                    playSE(1);
                }
            }
            // Teams on: A on the local panel, its flag included, picks the next team colour; X / Y
            // change the costume, as in a free-for-all (Brawl's costume buttons). That is P+'s own
            // team battle with the players' costumes (its VERSUS button's rainbow TEAM BATTLE,
            // task+0x5CB 2, which RoomCss sets); until 2026-10-15 X / Y were the team and A the
            // costume, the other way round, and a P+ player pressing X / Y for a colour changed
            // team (bug #22; the user's). The panel's A is Brawl's own click (cssPanelClick,
            // g_cssPanelTeam: the plate and the hand's other targets stay theirs); the flag is no
            // target of Brawl's, so its A is taken here.
            bool teamsOn = (se.roomFlags & PPOM::RF_TEAMS) && se.roomMode == 2;
            g_cssTeamRoom = teamsOn ? 1 : 0;
            bool teamPress = g_cssPanelTeam != 0;
            g_cssPanelTeam = 0;
            if (teamsOn && (pressed & BTN_A) && RoomCss::handOverMyFlag()) {
                maskPressed(BTN_A);
                teamPress = true;
            }
            if (teamsOn && teamPress && me >= 0 && waiting && !roomLockedForNext()) {
                int cur = se.players[me].roomTeam < PPOM::TEAM_COUNT ? se.players[me].roomTeam : 0;
                postRoom(PPOM::ROOM_TEAM, (u8)((cur + 1) % PPOM::TEAM_COUNT), 0, NULL);
                playSE(1);
            }
            // TEAMS in the teams' costumes (the user's, 2026-10-21): every player plays in their
            // team's colour. A on the panel (above) is the only way to change team; X / Y go through
            // the shades of the team's colour the character has (P+'s "team set": a second green
            // and so on), wrapping, and stay on the team. (P+'s own TEAM BATTLE steps the team with
            // them, which the user did not want: a P+ player after another shade changed team, as
            // in bug #22.) In the rainbow team battle they stay Brawl's, every costume.
            const bool teamColours = teamsOn && (se.roomFlags & PPOM::RF_TEAM_COLORS);
            g_cssTeamColours = teamColours ? 1 : 0;
            u8 step = g_cssTeamStep;
            g_cssTeamStep = 0;
            // The costume on the panel is always one of the team's: a costume picked in the rainbow
            // team battle, or the old team's after a team change, goes to the team's colour in the
            // shade picked (one the player already has of the team's colour stays, and is the shade).
            // Not while locked in: the lock-in is taken back when the host switches (mm), and the
            // match gives every player their team's costume anyway (OnlineMatch::setupMatch).
            u8* myArea = teamColours && me >= 0 && !g_onlineCssLock ? playerArea() : NULL;
            if (myArea && se.players[me].roomTeam < PPOM::TEAM_COUNT) {
                int css = *(int*)(myArea + 0x1B8), cur = *(int*)(myArea + 0x1BC);
                if (css >= 0 && css < Build::CSS_IDS && css != Build::CSS_NONE && css != Build::CSS_RANDOM && cur >= 0 && cur < 0x20) {
                    u8 kind = charKindOf(css), team = se.players[me].roomTeam;
                    int shade = OnlineMatch::teamShadeOf(kind, team, (u8)cur);
                    if (shade >= 0) s_teamShade = shade;
                    if (step && waiting) s_teamShade += step == 1 ? 1 : -1;
                    u8 want = OnlineMatch::teamShadeCostume(kind, team, s_teamShade, (u8)cur);
                    if (want != cur) {
                        RoomCss::setMyCostume(want);
                        if (step) playSE(1);
                    }
                }
            }
            roomMatch();
            roomPreview(me >= 0 && !meInGame && se.roomStatus != 1 && !g_onlineMatchGame);
        }
        RoomCss::setLocalSlot(in && me >= 0 ? me : 0, in);
        RoomCss::PanelView views[3];
        int myTeam = -1;
        roomPanels(views, &myTeam);
        bool teams = in && (se.roomFlags & PPOM::RF_TEAMS) && se.roomMode == 2;
        // The local plate: the name tag picked on it (staging feedback 2026-10-11: with the
        // account name there the tag was not to be seen), else the name the room has for us,
        // else the account's (Join Room). The others see the account name.
        char myName[RoomCss::NAME_SIZE];
        tagName(selectedTag(), myName);
        if (!myName[0]) {
            if (in && me >= 0) u16Name(myName, se.players[me].name);
            else strcpy(myName, s.ownName);
        }
        // Stock control: Brawl's picker on the local STOCKS box opens while locked in too; the pick
        // stays the one the lock-in carries (as the character, cssCoinAPress).
        if (g_onlineCssLock && (pressed & BTN_A) && RoomCss::handOnMyStocks()) maskPressed(BTN_A);
        RoomCss::tick(views, teams, myTeam, in && me >= 0 ? roomStars(me) : 0, myName, roomLockedForNext(),
                      roomStaminaHp() ? RoomCss::BOX_HP : roomStockControl() ? RoomCss::BOX_STOCKS : RoomCss::BOX_NONE,
                      roomLockedForNext() ? s.lockedStocks : -1, sitting);
        roomButtons(in, host);
    }

    // LOCAL.screen (rooms-game-interface.md §2): where the game is, for the launcher's joins.
    static u32 s_jumpFrame = 0;     // the last frame a menu page we can jump from ran
    static u8* s_jumpPage = NULL;
    static void reportScreen(const char* scene)
    {
        u8 screen = PPOM::SCREEN_OTHER;
        if (strcmp(scene, "scMelee") == 0) {
            // The waiting room is a search, not a match (the launcher's "In game"); so is a 2v2
            // party's pair room, the waiting room played together (Sarah's, 2026-11-03: only in
            // the queue's numbers).
            screen = TrainingRoom::active() || OnlineMatch::pairRoom() ? PPOM::SCREEN_ONLINE_BUSY : PPOM::SCREEN_MATCH;
        } else if (strcmp(scene, "muMenuMain") == 0) {
            screen = PPOM::g_block.debug.frames - s_jumpFrame < 3 ? PPOM::SCREEN_MENUS : PPOM::SCREEN_OTHER;
        } else if (OnlineMatch::resultsShown() && strcmp(scene, "scSelctCharacter") != 0) {
            // The results screen is the match's: in a room it is not "away from the room's CSS".
            screen = PPOM::SCREEN_MATCH;
        } else if (g_onlineCss && s.mode >= 0 && strcmp(scene, "scSelctCharacter") == 0) {
            if (roomCss()) screen = PPOM::SCREEN_ROOM;
            else screen = s.phase == PH_IDLE ? PPOM::SCREEN_ONLINE_CSS : PPOM::SCREEN_ONLINE_BUSY;
        } else if (g_onlineCss && s.mode >= 0) {
            screen = PPOM::SCREEN_ONLINE_BUSY;   // the online stage select, the loading screens
        } else if (strncmp(scene, "sc", 2) == 0) {
            screen = PPOM::SCREEN_OFFLINE;
        }
        PPOM::g_block.local.screen = screen;
    }

    // A menu page the launcher's join can leave from (the top page, ONLINE, WITH FRIENDS, WITH
    // ANYONE): its update runs (netmenu.cpp / anyone_menu.cpp report it every frame).
    void menuPageRunning(u8* page)
    {
        s_jumpFrame = PPOM::g_block.debug.frames;
        s_jumpPage = page;
        NetMenu::ensureWifiTask();   // the boot to the ONLINE page opens no connect window
    }

    // The main menu's top page (GROUP, SOLO, PLAY ONLINE, ...; netmenu.cpp topUpdate) is one too:
    // a player who backed out of the ONLINE page after a set was told "Finish your current game
    // first." (prod, 2026-10-12). Its Wi-Fi task is made on the way out (decideOnlineCss), as the
    // connect window makes it on PLAY ONLINE, not while the player may still go offline.
    void topPageRunning(u8* page)
    {
        s_jumpFrame = PPOM::g_block.debug.frames;
        s_jumpPage = page;
    }

    // A menu page the launcher's requests can leave from is running (menuPageRunning).
    static bool onJumpPage(const char* scene)
    {
        return strcmp(scene, "muMenuMain") == 0 && PPOM::g_block.debug.frames - s_jumpFrame < 3 && s_jumpPage;
    }

    // The Wi-Fi CSS plays one controller: the pad the menus were last driven with (gmSetRule+0x24,
    // s32, set by a menu press). The Wi-Fi sequence's state 1 copies it + 1 into gmSelCharData+0
    // (sora_scene text 0x806F243C, through fn_80052DB0), and on that CSS only this pad reads as
    // plugged in (every other pad's sys status is NO_CONTROLLER) and the player's area takes it
    // (area+0x1DC). A launcher jump leaves the menus with no press: from a boot straight to the
    // CSS it was still 0, so a controller in any port but 1 did nothing there (bug report #210, a
    // GameCube adapter controller). Kept when a controller is in it; else the first pad with one
    // (the GameCube ports, then the Wii Remotes), read from the menus' sys pads (all eight).
    static void pickCssPad()
    {
        u8* rule = setRule();
        u8* ps = padSystem();
        if (!rule || !ps) return;
        // gfPadStatus+0x38: the error, -1 = no controller.
        s32* pad = (s32*)(rule + 0x24);
        if (*pad >= 0 && *pad < PADS && *(volatile s8*)(ps + 0x244 + 0x40 * *pad + 0x38) != -1) return;
        for (int p = 0; p < PADS; p++) {
            if (*(volatile s8*)(ps + 0x244 + 0x40 * p + 0x38) != -1) {
                *pad = p;
                return;
            }
        }
    }

    // Leave that page for the Wi-Fi CSS (sqNetAnyOkiraku): muProcMenu's decide (sora_menu_rule,
    // module 18, text+0x1AE0) with decision 0x1E, as the WITH FRIENDS buttons do. The caller says
    // which CSS it is (enter / enterRoom) right after.
    static bool decideOnlineCss()
    {
        u32 m = *(u32*)0x800030C8;
        u32 rule = 0;
        for (int n = 0; isPtr(m) && n < 64; n++) {
            if (*(u32*)m == 18) {
                u32 sec = *(u32*)(m + 0x10);
                rule = isPtr(sec) ? (*(u32*)(sec + 8) & ~1u) : 0;
                break;
            }
            m = *(u32*)(m + 4);
        }
        if (!rule) return false;
        NetMenu::ensureWifiTask();   // from the top page none has been made yet
        pickCssPad();
        typedef void (*DecideFn)(u8*, int, int);
        ((DecideFn)(rule + 0x1AE0))(s_jumpPage, 0x1E, 0);
        playSE(1);
        return true;
    }

    // The launcher's join (LOCAL.roomJoin bumped: Dolphin has already sent the join): go to the
    // room's CSS from a menu page (muProcMenu's decision 0x1E, as the WITH FRIENDS buttons) or an
    // idle online CSS (built again as a room's).
    static u8 s_roomJoinSeen = 0;
    static bool s_roomJoinInit = false;
    static void launcherJoin(const char* scene)
    {
        u8 j = PPOM::g_block.local.roomJoin;
        if (!s_roomJoinInit) {
            s_roomJoinSeen = j;   // only later bumps are joins (the value at boot is old)
            s_roomJoinInit = true;
            return;
        }
        if (j == s_roomJoinSeen) return;
        if (onJumpPage(scene)) {
            if (!decideOnlineCss()) return;
            enterRoom(ROOM_ENTRY_JOIN);
            NetMenu::setReturnButton(2);
            s_roomJoinSeen = j;
            s_jumpPage = NULL;
            PPOM::g_block.debug.scratch[9] += 0x10000;   // tests: launcher joins taken
            return;
        }
        if (g_onlineCss && s.mode >= 0 && strcmp(scene, "scSelctCharacter") == 0 && !CodeEntry::active()) {
            s_roomJoinSeen = j;
            if (roomCss()) return;   // already on a room's CSS: its panels follow
            if (s.phase != PH_IDLE) return;
            enterRoom(ROOM_ENTRY_JOIN);
            s.roomReload = true;   // the four panels need the CSS built again
            PPOM::g_block.debug.scratch[9] += 0x10000;
            leaveCss(1);           // OnlineMatch: no match armed -> back to the CSS (restoreCss)
        }
    }

    // The launcher's create (LOCAL.roomCreate bumped: Dolphin has left any room and sent the
    // create, public as Create Room's): the room CSS as WITH FRIENDS > Create Room left it, its
    // create already sent ("Creating room", a refusal in red, then the new room), from a menu page,
    // an idle online CSS (built again as a room's) or a room's CSS (its panels follow).
    static u8 s_createSeen = 0;
    static bool s_createInit = false;
    static void enterCreated()
    {
        s.roomEntry = ROOM_ENTRY_CREATE;
        s.roomCreateSent = true;   // Dolphin sent it
        s.roomText[0] = 0;
        s.roomError = false;
        s.roomSeen = false;        // the join sounds start over with the new room
        s.roomKickPort = -1;
        NetMenu::setReturnButton(0);   // back from the CSS: WITH FRIENDS, Create Room
        PPOM::g_block.debug.scratch[9] += 0x100;   // tests: launcher creates taken
    }
    static void launcherCreate(const char* scene)
    {
        u8 j = PPOM::g_block.local.roomCreate;
        if (!s_createInit) {
            s_createSeen = j;   // only later bumps are creates (the value at boot is old)
            s_createInit = true;
            return;
        }
        if (j == s_createSeen) return;
        if (onJumpPage(scene)) {
            if (!decideOnlineCss()) return;
            enterRoom(ROOM_ENTRY_CREATE);
            enterCreated();
            s_createSeen = j;
            s_jumpPage = NULL;
            return;
        }
        if (g_onlineCss && s.mode >= 0 && strcmp(scene, "scSelctCharacter") == 0 && !CodeEntry::active()) {
            s_createSeen = j;
            if (roomCss()) {
                unlock();   // a ready in the old room is not one in the new
                enterCreated();
                return;
            }
            if (s.phase != PH_IDLE) return;
            enterRoom(ROOM_ENTRY_CREATE);
            enterCreated();
            s.roomReload = true;   // the four panels need the CSS built again
            leaveCss(1);           // OnlineMatch: no match armed -> back to the CSS (restoreCss)
        }
    }

    // The launcher's Direct invite (LOCAL.directJoin bumped: Dolphin accepted it and has left any
    // room): the other player's code from LOCAL, checked again (2-4 letters, '#', 1-9999, at most
    // 8 characters, as the server's codes). False: no code (a plain Direct CSS).
    static bool inviteCode(char* out)
    {
        const PPOM::Local& l = PPOM::g_block.local;
        int n = 0;
        while (n < 4 && l.directPrefix[n]) {
            char c = l.directPrefix[n];
            if (c < 'A' || c > 'Z') return false;
            out[n++] = c;
        }
        for (int k = n; k < 4; k++) {
            if (l.directPrefix[k]) return false;   // NUL-padded
        }
        u32 num = l.directNumber;
        int digits = num >= 1000 ? 4 : num >= 100 ? 3 : num >= 10 ? 2 : 1;
        if (n < 2 || num < 1 || num > 9999 || n + 1 + digits > PPOM::CODE_LEN - 1) return false;
        sprintf(out + n, "#%u", num);
        return true;
    }

    static void presetCode()
    {
        char code[PPOM::CODE_LEN + 1];
        s.codePreset = inviteCode(code);
        if (s.codePreset) strcpy(s.code, code);
        else s.code[0] = 0;
        s.statusDirty = true;
    }

    // The launcher's Play unranked / Play ranked: LOCAL.directJoin bumped with a zero prefix and
    // directNumber 1 / 2 (docs/rooms-game-interface.md). That mode, else -1 (a Direct invite).
    static const int QUEUE_PLAYBACK = 100;   // launcherQueue: a replay (PPOM v8)
    static bool launcherInviteNoPrefix()
    {
        const PPOM::Local& l = PPOM::g_block.local;
        for (int k = 0; k < 4; k++) {
            if (l.directPrefix[k]) return false;
        }
        return true;
    }
    static int launcherQueue()
    {
        if (!launcherInviteNoPrefix()) return -1;
        const u16 n = PPOM::g_block.local.directNumber;
        if (n == PPOM::QUEUE_PLAYBACK) return QUEUE_PLAYBACK;
        // (the high byte: a game switch's character, launcherKind)
        const u16 q = n & 0xFF & ~(u16)PPOM::QUEUE_PAIRED;
        if ((n & PPOM::QUEUE_PAIRED) && q != PPOM::QUEUE_UNRANKED && q != PPOM::QUEUE_RANKED) return -1;
        return q == PPOM::QUEUE_UNRANKED ? PPOM::MODE_UNRANKED :
               q == PPOM::QUEUE_RANKED   ? PPOM::MODE_RANKED :
               q == PPOM::QUEUE_TWOS     ? PPOM::MODE_TWOS :
                                           -1;
    }
    // The launcher's Play was a launcher search's match (QUEUE_PAIRED): see s.paired.
    static bool launcherPaired()
    {
        return launcherInviteNoPrefix() && (PPOM::g_block.local.directNumber & PPOM::QUEUE_PAIRED);
    }
    // A game switch's paired Play (Dolphin's Rooms::QueueSelf, docs/design/game-switch.md §4.3):
    // the character the player last locked in, in the game before the switch (gmCharacterKind),
    // in directNumber's high byte + 1; -1 none.
    static int launcherKind()
    {
        if (!launcherPaired()) return -1;
        return (int)(PPOM::g_block.local.directNumber >> 8) - 1;
    }

    // A replay: the CSS of the mode it was played in (SESSION's), which then starts its match.
    static void enterPlayback(int mode)
    {
        enter(mode);
        s.playback = true;
        s.playbackPending = true;
    }

    // The CSS of `mode`: Direct with the invite's code (back from the CSS: WITH FRIENDS, Direct
    // 1v1); Unranked / Ranked as WITH ANYONE's (enter: back to the ONLINE page).
    static void enterLauncherMode(int mode)
    {
        if (mode == PPOM::MODE_TWOS) {
            enterTwos();   // the 2V2 CSS: its party (back from it: the ONLINE page)
            return;
        }
        enter(mode);
        if (mode != PPOM::MODE_DIRECT) return;
        presetCode();
        NetMenu::setReturnButton(1);
    }

    // Go to the Direct CSS with that code from a menu page (as a room join), an idle online CSS of
    // another mode or a room's CSS (built again as Direct's, the character kept), or stay on an
    // idle Direct CSS with the new code. START then searches it once the character is picked.
    // Play unranked / Play ranked go to that mode's CSS the same way (an idle one of it stays).
    static u8 s_directSeen = 0;
    static bool s_directInit = false;
    static void launcherDirect(const char* scene)
    {
        u8 j = PPOM::g_block.local.directJoin;
        if (!s_directInit) {
            s_directSeen = j;   // only later bumps are invites (the value at boot is old)
            s_directInit = true;
            return;
        }
        if (j == s_directSeen) return;
        int queue = launcherQueue();
        if (queue == QUEUE_PLAYBACK) {
            u8 sm = PPOM::g_block.session.mode;
            int mode = sm <= PPOM::MODE_TEAMS ? sm : PPOM::MODE_UNRANKED;
            if (onJumpPage(scene)) {
                if (!decideOnlineCss()) return;
                enterPlayback(mode);
                s_directSeen = j;
                s_jumpPage = NULL;
                return;
            }
            if (g_onlineCss && s.mode >= 0 && strcmp(scene, "scSelctCharacter") == 0 && !CodeEntry::active()) {
                s_directSeen = j;
                if (s.mode == mode && !roomCss() && s.phase == PH_IDLE) {
                    s.playback = true;
                    s.playbackPending = true;
                    return;
                }
                bool room = roomCss();
                enterPlayback(mode);
                if (room) RoomCss::releaseRecords();
                leaveCss(1);   // OnlineMatch: no match armed -> back to the CSS (restoreCss)
            }
            return;
        }
        int mode = queue >= 0 ? queue : PPOM::MODE_DIRECT;
        if (onJumpPage(scene)) {
            if (!decideOnlineCss()) return;
            enterLauncherMode(mode);
            s.paired = queue >= 0 && launcherPaired();
            pairedChime();
            s_switchKind = queue >= 0 ? launcherKind() : -1;
            // A paired Play on the menus is most often a game switch's, whose game came up from a
            // snapshot (bug report #678: the name tag was gone after every switch). This plugin's
            // state is then the snapshot maker's: signed out, its User folder's last tag (none),
            // never on a CSS. Ask again, so the CSS (prepareCss, frames from now) starts with the
            // tag of the last lock-in, the game before the switch's, where this save has it.
            if (s.paired) {
                s.tagChosen = false;
                PPOM::post(PPOM::CMD_GET_ONLINE_STATUS, NULL, 0);
            }
            s_directSeen = j;
            s_jumpPage = NULL;
            PPOM::g_block.debug.scratch[9] += 0x1000000;   // tests: launcher Direct invites / Plays taken
            return;
        }
        if (g_onlineCss && s.mode >= 0 && strcmp(scene, "scSelctCharacter") == 0 && !CodeEntry::active()) {
            s_directSeen = j;
            bool room = roomCss();
            if (!room && s.phase != PH_IDLE) return;   // searching or connected: not taken
            PPOM::g_block.debug.scratch[9] += 0x1000000;
            if (mode == PPOM::MODE_TWOS && twosParty()) return;   // already on the 2V2 CSS
            if (s.mode == mode && !room && mode != PPOM::MODE_TWOS) {
                if (mode == PPOM::MODE_DIRECT) presetCode();   // already on Direct's CSS: only the code changes
                s.paired = queue >= 0 && launcherPaired();
                pairedChime();
                s_switchKind = queue >= 0 ? launcherKind() : -1;
                return;
            }
            // A room's CSS: Dolphin has left the room; its panels go with the CSS built again.
            enterLauncherMode(mode);
            s.paired = queue >= 0 && launcherPaired();
            pairedChime();
            s_switchKind = queue >= 0 ? launcherKind() : -1;
            if (room && mode != PPOM::MODE_TWOS) RoomCss::releaseRecords();
            if (mode == PPOM::MODE_TWOS) s.roomReload = true;   // the party's panels
            leaveCss(1);   // OnlineMatch: no match armed -> back to the CSS (restoreCss)
        }
    }

    // START would ready the player: a character is selected, nothing is locked in and START
    // searches, opens the code keypad or locks in (the lines "Press START to ..."). Brawl's
    // READY TO FIGHT banner shows only then (hideHeaderArt), as Slippi's online CSS shows it
    // until START locks in.
    static bool startReadies()
    {
        if (CodeEntry::active() || s.playback) return false;
        if (roomCss()) {
            const PPOM::Session& se = PPOM::g_block.session;
            if (!roomIn()) {
                // Join Room, or no longer in one: START enters a room code ("Creating room":
                // the room is on its way, START is not the next step).
                if (s.roomEntry == ROOM_ENTRY_CREATE && !s.roomError) return false;
                return selectedChar() >= 0 && s.roomPhase != PPOM::RP_JOINING;
            }
            if (stepSession() && s.step.active)
                return s.step.mayLock && !roomLockedForNext() && lockChar() >= 0;
            // Sitting out, START plays again: it does not ready.
            return se.roomStatus == 0 && !roomLocked() && lockChar() >= 0 && !roomSittingOut();
        }
        if (s.phase == PH_IDLE) return selectedChar() >= 0;
        if (s.phase != PH_CONNECTED || !sessionGame() || lockedIn() || lockChar() < 0) return false;
        // Ranked: only in the steps that take a lock-in (not the strikes on the stage select).
        return s.mode != PPOM::MODE_RANKED || (s.step.active && s.step.mayLock && !s.step.toSss);
    }

    // The waiting room (training_room.cpp): Unranked and Ranked search from Brawl's online waiting
    // room. Not an online match (Dolphin's session never runs in it), so the mailbox works as on
    // the CSS: the search is polled, its line goes into the room's banner, and the room ends:
    //  - Unranked, once the first game is set up (SESSION): straight into the match;
    //  - Ranked, once connected: the CSS, where the game setup steps begin (Slippi's order);
    //  - START held for ROOM_HOLD_START_FRAMES: the search is cancelled (as B on the CSS), back
    //    to the CSS. A press does nothing (bug report #37, 2026-10-16: a player pressed START in
    //    the room, as Training's pause, just as a ranked match was made, and that set counted as
    //    his abandon). Holding B does not cancel (the user's, 2026-10-16; B is the fighter's);
    //  - the search ended by itself (an error, the opponent gone): back to the CSS, which says so.
    // START is taken out of the room (it would pause it). A START still held from the CSS's search
    // press counts only once it has been let go in the room.
    static const u32 ROOM_HOLD_START_FRAMES = 30;
    static void tickWaitingRoom()
    {
        pollMailbox();
        pollMatchState();
        TrainingRoom::tick();
        if (!TrainingRoom::running()) return;
        blockCodeMenu();
        const bool startHeld = (padButtons(0x0) & BTN_START) != 0;
        maskButtons(BTN_START);
        if (!startHeld) s.roomStartUp = true;
        s.roomHoldStart = (startHeld && s.roomStartUp) ? s.roomHoldStart + 1 : 0;
        if (s.pingNoticeFrames) --s.pingNoticeFrames;
        updateStatus();
        // The banner names the mode searched for (2026-11-02: "UNRANKED - Searching for opponent -
        // Hold START to cancel", the same with RANKED).
        {
            const char* mode = s.mode == PPOM::MODE_RANKED ? "RANKED" :
                               s.mode == PPOM::MODE_TWOS   ? "2V2" :
                                                             "UNRANKED";
            // A search of several games names them too (docs/design/game-switch.md §4.1):
            // "RANKED (Project+, Cobalt X) - Searching for opponent - Hold START to cancel".
            char modeGames[sizeof(s.gamesNames) + 16];
            if (severalGames()) {
                sprintf(modeGames, "%s (%s)", mode, s.gamesNames);
                mode = modeGames;
            }
            char banner[sizeof(s.status) + sizeof(modeGames) + 48];
            if (s.phase == PH_SEARCHING || s.phase == PH_CONNECTING)
                sprintf(banner, "%s - %s - Hold START to cancel", mode, s.status);
            else
                sprintf(banner, "%s - %s", mode, s.status);
            TrainingRoom::setBanner(banner, s.statusRed);
        }
        if (s.phase == PH_SEARCHING || s.phase == PH_CONNECTING) {
            if (s.roomHoldStart >= ROOM_HOLD_START_FRAMES) {
                s.roomHoldStart = 0;
                s.roomCancelHeld = true;
                cleanup();
                playSE(SE_BACK);
                TrainingRoom::end(TrainingRoom::END_CSS);
                return;
            }
            // A 2v2 party searching together (docs/design/2v2.md, "The pair room"): once Dolphin
            // has connected the two and set the pair room's match up (SESSION MODE_PAIR, its game
            // 1), this room ends into it, both players in the room together. Dolphin ends the pair
            // room at whatever step it is when the search finds its match; a setup gone by the
            // time the match is set up goes back to the CSS (OnlineMatch::onSelStage).
            const PPOM::Session& se = PPOM::g_block.session;
            if (s.mode == PPOM::MODE_TWOS && s.phase == PH_SEARCHING && se.mode == PPOM::MODE_PAIR &&
                se.state == PPOM::SS_MATCH_READY && se.game == 1) {
                g_onlineMatchGame = 1;
                PPOM::g_block.debug.scratch[10] = 0x100;   // tests: the match started
                TrainingRoom::end(TrainingRoom::END_MATCH);
            }
            return;
        }
        if (s.phase == PH_CONNECTED) {
            const int game = sessionGame();
            if (!game) return;
            if (s.mode == PPOM::MODE_RANKED || s.mode == PPOM::MODE_TWOS) {
                TrainingRoom::end(TrainingRoom::END_CSS);
                return;
            }
            const PPOM::Session& se = PPOM::g_block.session;
            if (s.lockedGame == game && se.state == PPOM::SS_MATCH_READY && se.game == game) {
                g_onlineMatchGame = (u8)game;
                PPOM::g_block.debug.scratch[10] = 0x100 * game;   // tests: the match started
                TrainingRoom::end(TrainingRoom::END_MATCH);
            }
            return;
        }
        // 2v2: its group ended before game 1 (a player could not connect): search again here.
        if (s.mode == PPOM::MODE_TWOS && s.phase == PH_IDLE && s.twosRequeue) {
            startTwosSearch();
            return;
        }
        TrainingRoom::end(TrainingRoom::END_CSS);   // idle (the search ended) or an error
    }

    // The search started for the waiting room: the CSS leaves once the screen is black (or after
    // ROOM_LEAVE_MAX_FRAMES, should the fade not be drawn), once.
    static const u32 ROOM_LEAVE_MAX_FRAMES = 30;
    static void tickRoomLeave()
    {
        if (!TrainingRoom::active() || s.roomLeaveFrames > ROOM_LEAVE_MAX_FRAMES) return;
        if (PPOM::g_block.debug.cfg & PPOM::CFG_TEST_HOLD_ROOM_LEAVE) return;
        if (TrainingRoom::screenBlack() || ++s.roomLeaveFrames >= ROOM_LEAVE_MAX_FRAMES) {
            s.roomLeaveFrames = ROOM_LEAVE_MAX_FRAMES + 1;
            leaveCss(1);
        }
    }

    void pairRoomEnded()
    {
        // Ask at once: the search goes on (its match found, or searching again) or is over.
        s.pairBack = true;
        s.pairBackRoom = false;
        s.pairBackSeq = PPOM::post(PPOM::CMD_GET_MATCH_STATE, NULL, 0);
        s.pollPending = true;
        s.pollFrames = 0;
        PPOM::g_block.debug.scratch[5] |= 0x100000;   // tests: a pair room's match ended
    }

    void waitingRoomEnded(int how)
    {
        // Ended by the game itself (not by tickWaitingRoom): no search may go on behind the CSS.
        if (how == TrainingRoom::END_NONE && (s.phase == PH_SEARCHING || s.phase == PH_CONNECTING)) cleanup();
    }

    // START with the coin not put down (the user's, 2026-10-19, bug reports #63-#65: since
    // 4a39b3be such a START locked in, connected, the last game's character, while the panel
    // showed the one under the hand). With the coin in the hand over the character grid, START is
    // A on that controller: the coin goes down on the character under the hand; it locks in
    // nothing, START again does. While the coin flies to its place (A just pressed), a START waits
    // for it to land. Not while the CSS is locked (A does nothing then), nor for a room's player
    // sitting out (START plays again). The START that put the coin down does nothing more until
    // it is let go (the pad's pressed field can have it again on the next frame, which readied).
    static const u32 HAND_TARGET = 0x80;            // muSelCharHand: what the hand is over
    static const int HAND_GRID_HOLDING = 7;         // the character grid, holding the coin
    static void startWithCoinUp(u32& pressed, u32 held)
    {
        if (s.startDropHeld) {
            if ((held | pressed) & BTN_START) pressed &= ~BTN_START;
            else s.startDropHeld = false;
        }
        u8* area = playerArea();
        if (!area || g_onlineCssLock || CodeEntry::active() || (roomCss() && roomSittingOut())) {
            s.startOnLanding = false;
            return;
        }
        if (area[0x1F9]) {
            if (pressed & BTN_START) s.startOnLanding = true;
            pressed &= ~BTN_START;
            return;
        }
        if (area[0x1F8]) {
            s.startOnLanding = false;
            if (!(pressed & BTN_START)) return;
            pressed &= ~BTN_START;
            u8* hand = *(u8**)(area + 0x1A8);
            if (isPtr((u32)hand) && *(int*)(hand + HAND_TARGET) == HAND_GRID_HOLDING) {
                addPressed(s.startPad, 0x100);
                s.startDropHeld = true;
            }
            return;
        }
        if (s.startOnLanding) {
            s.startOnLanding = false;
            if (selectedChar() >= 0) pressed |= BTN_START;
        }
    }

    // The menus' texture copies (the ONLINE page's pill, the room CSS's labels) are freed once the
    // game is in any other scene than the two that make them: every scene that loads fighters
    // (scMemoryChange before a match or the waiting room, the stage select's preload) has them
    // gone before the costumes' files are read. Brawl decompresses each costume in a block of
    // the Network heap, and FitSamus27.pac's did not fit beside them (bug #75, Labels::copyBlock).
    static void releaseMenuCopies(const char* scene)
    {
        if (!Labels::holdsCopies() || !scene[0]) return;
        if (strcmp(scene, "muMenuMain") == 0 || strcmp(scene, "scSelctCharacter") == 0) return;
        NetMenu::forgetCopies();
        RoomCss::forgetCopies();
        RulesButton::forgetCopies();
        RoomPlay::forgetCopies();
        StageSwitch::forgetCopies();
        Labels::releaseCopies();
    }

    // ---- Ranked's ping check (bug report #226; Dolphin's GameSetup.h) --------------------------
    // Before game 1 Dolphin measures the round trip. At one the match quality would abort a game
    // for (STEP_PING with pingMs) both players are asked in a popup over the CSS (match_hud.cpp
    // draws it): "High ping: N ms / Play anyway?", PLAY and CANCEL, left / right moves the cursor
    // (on CANCEL first), A chooses, B cancels. The CSS under it takes no input. It comes up while
    // the players pick characters with A and B, so its first PING_INPUT_GUARD frames take no
    // answer. Both PLAY: the set goes on (the character step). Either CANCEL (or no answer in
    // time): Dolphin ends the set (void) and the game searches again by itself (onMatchState,
    // `percent` 1), the line on the status line and the waiting room's banner.
    static const u32 PING_INPUT_GUARD = 30;
    static const u32 BTN_A = 0x100, BTN_DPAD_RIGHT = 0x1, BTN_DPAD_LEFT = 0x2;
    static const int SE_CURSOR = 0, SE_DECIDE = 1;
    static const s8 STICK_SIDE = 48;

    static bool pingPopupStep()
    {
        return s.mode == PPOM::MODE_RANKED && s.phase == PH_CONNECTED && s.step.active &&
               s.step.type == PPOM::STEP_PING && s.step.pingMs && stepFresh();
    }

    // The control stick's side on any controller: -1 left, 1 right, 0 neither.
    static int stickSide()
    {
        u8* ps = padSystem();
        if (!ps) return 0;
        for (int p = 0; p < PADS; p++) {
            s8 x = *(volatile s8*)(ps + 0x244 + 0x40 * p + 0x30);
            if (x <= -STICK_SIDE) return -1;
            if (x >= STICK_SIDE) return 1;
        }
        return 0;
    }

    // Nothing of any controller reaches the game this frame: every pad status's buttons and
    // sticks (gfPadStatus +0x30: stick x, y, C-stick x, y).
    static void freezePads()
    {
        u8* ps = padSystem();
        if (!ps) return;
        for (u32 off = 0x244; off < 0x944; off += 0x40) {
            u32* f = (u32*)(ps + off);
            for (int i = 0; i < 6; i++) f[i] = 0;
            *(u32*)(ps + off + 0x30) = 0;
        }
    }

    static void pingAnswer(u8 answer)
    {
        u8 k[2] = {answer == PPOM::PING_PLAY ? PPOM::PING_ACT_PLAY : PPOM::PING_ACT_CANCEL, 0};
        PPOM::post(PPOM::CMD_GP_COMPLETE_STEP, k, 2);
        s.pingChoice = answer;
        playSE(answer == PPOM::PING_PLAY ? SE_DECIDE : SE_BACK);
        g_pingPopup.answers++;
        g_pingPopup.choice = answer;
    }

    // The popup's frame on the CSS: true while it is up (the caller does nothing else with the CSS
    // this frame). Its presses are its own, from the controllers' current buttons against the last
    // frame's: the pad statuses it empties every frame (freezePads) make the game's own pressed
    // field repeat a held button (a D-pad press held 6 frames moved the cursor 6 times).
    static bool tickPingPopup()
    {
        if (!pingPopupStep()) {
            if (s.pingUp) {
                s.pingUp = false;
                s_heldPing.arm(BTN_A | BTN_B);
            }
            maskHeld(s_heldPing);
            return false;
        }
        const u32 buttons = padButtons(0x0);
        const int stick = stickSide();
        if (!s.pingUp) {
            s.pingUp = true;
            s.pingFrames = 0;
            s.pingCursor = 1;   // CANCEL
            s.pingChoice = PPOM::PING_NONE;
            s.pingStick = (s8)stick;    // (what is held as it comes up is no press)
            s.pingButtons = buttons;
        }
        s.pingFrames++;
        const u32 pressed = buttons & ~s.pingButtons;
        s.pingButtons = buttons;
        const bool asking = s.step.pingMine == PPOM::PING_NONE && s.step.pingPeer != PPOM::PING_CANCEL &&
                            s.pingChoice == PPOM::PING_NONE;
        if (asking && s.pingFrames > PING_INPUT_GUARD) {
            if ((pressed & (BTN_DPAD_LEFT | BTN_DPAD_RIGHT)) || (stick && stick != s.pingStick)) {
                s.pingCursor ^= 1;
                playSE(SE_CURSOR);
            }
            if (pressed & BTN_B) pingAnswer(PPOM::PING_CANCEL);
            else if (pressed & BTN_A) pingAnswer(s.pingCursor == 0 ? PPOM::PING_PLAY : PPOM::PING_CANCEL);
        }
        s.pingStick = (s8)stick;
        freezePads();
        g_pingPopup.shown++;
        g_pingPopup.cursor = s.pingCursor;
        return true;
    }

    void pingPopupDrawn() { g_pingPopup.drawn++; }

    // The CSS's hand follows the controller the player uses (bug report #462, SRLO#707 on
    // EmissaryRecomp: "cant swap characters in unranked after playing - analog stick doesnt move
    // the hand"). The Wi-Fi CSS plays one pad, the panel's (area+0x1DC, from gmSetRule+0x24: see
    // pickCssPad), while START, which locks in, is read from every controller. With an Xbox pad
    // in port 1 and a GameCube controller in port 2, a launcher Play kept port 1's pad, so START
    // on the GameCube controller searched and played (the lock-in's pad, the match's controller)
    // while its stick and A did nothing on the CSS: the character could never be changed. Brawl's
    // own menus follow the last controller pressed; here a press of a button, or a stick tilted
    // past STICK_SIDE (a fresh tilt: a stick that rests tilted takes nothing), on another
    // controller while the panel's is still makes that one the panel's, and the menus' (the next
    // CSS, after a match, is built for it). Only with the hand free (mode 0: not the tag list 7,
    // the stock picker 5 or the keypad 8).
    //
    // The panel has a second copy of its pad (bug report #665, VERA#19 on EmissaryRecomp: in a
    // room the tag list would not scroll until they unplugged their controller and plugged it in
    // again; their GameCube controller was P3, P1 an XInput pad). area+4 is the panel's key
    // repeat (fn_800B96E8 makes it with the pad, fn_800B9984 updates it each frame), and the tag
    // list takes its buttons from it (at sel_char text+0x782C, 0x8068A0F0, the list's frame,
    // text+0x18AC0, gets the sys pad of area+0x1DC with +4, +0xC and +0x14 replaced by the
    // repeat's area+0xC..+0x14: its moves and its A). Brawl's own pad change (text+0x148E8,
    // 0x806971AC) gives it the new pad with fn_800B9804(area+4, pad); writing area+0x1DC
    // alone left it on the CSS's first pad, so the hand followed the GameCube controller and the
    // tag list still read P1's. (Replugging made the GameCube controller P1.)
    static const u32 CSS_PAD_BUTTONS = 0x1F7F;   // D-pad, Z, R, L, A, B, X, Y, START
    static const u32 HAND_MODE = 0xA4;           // muSelCharHand::m_mode, 0 = the hand is free
    typedef void (*KeyRepeatPadFn)(u8* repeat, u8 pad);
    static const KeyRepeatPadFn keyRepeatPad = (KeyRepeatPadFn)0x800B9804;
    static u8 s_padTilted;                       // bit p: pad p's stick was tilted last frame
    static bool s_padTiltKnown;                  // s_padTilted is the last frame's (on this CSS)

    static bool padTilted(const u8* status)
    {
        const s8 x = *(volatile const s8*)(status + 0x30), y = *(volatile const s8*)(status + 0x31);
        return x <= -STICK_SIDE || x >= STICK_SIDE || y <= -STICK_SIDE || y >= STICK_SIDE;
    }

    static void followUsedPad()
    {
        u8* ps = padSystem();
        if (!ps) return;
        u8 tilted = 0;
        for (int p = 0; p < PADS; p++) {
            if (padTilted(ps + 0x244 + 0x40 * p)) tilted |= (u8)(1 << p);
        }
        const u8 fresh = s_padTiltKnown ? (u8)(tilted & ~s_padTilted) : 0;
        s_padTilted = tilted;
        s_padTiltKnown = true;
        u8* area = playerArea();
        const int pad = panelPad(area);
        if (pad < 0 || s.playback || CodeEntry::active() || pingPopupStep()) return;
        u8* hand = *(u8**)(area + 0x1A8);
        if (!isPtr((u32)hand) || *(int*)(hand + HAND_MODE) != 0) return;
        const u8* own = ps + 0x244 + 0x40 * pad;
        if ((*(volatile const u32*)(own + 0xC) & CSS_PAD_BUTTONS) || (tilted & (1 << pad))) return;
        for (int p = 0; p < PADS; p++) {
            const u8* st = ps + 0x244 + 0x40 * p;
            if (p == pad || *(volatile const s8*)(st + 0x38) == -1) continue;
            if (!(*(volatile const u32*)(st + 0xC) & CSS_PAD_BUTTONS) && !(fresh & (1 << p))) continue;
            *(int*)(area + 0x1DC) = p;
            keyRepeatPad(area + 4, (u8)p);
            u8* rule = setRule();
            if (rule) *(s32*)(rule + 0x24) = p;
            return;
        }
    }

#ifndef WII_NATIVE
    // The hand that does not obey, written to the log (bug report #966, SAPH#72: "cursor can
    // sometimes lock making you unable to change characters", in a room, back from a game: the
    // token went up and came down on the same character 3.3 s later, the hand over no other one in
    // between; never reproduced, and the log had nothing of the hand). Each once per visit to the
    // CSS, with all of it (reportHand):
    //  - "still": a stick held and the hand not moving, away from the CSS's edge there, 45 frames;
    //  - "busy": the hand waiting on its token or an animation (modes 1-3) for 120 frames;
    //  - "apart": the token in the hand and not under it for 45 frames.
    // It changes nothing. The hand and the token, in the CSS's units (game-code.md "Rooms").
    static const u32 HAND_X = 0x90, HAND_Y = 0x94;
    static const float HAND_MAX_X = 32.0f, HAND_MAX_Y = 21.5f;   // sel_char's own limits (.rodata +0x58)
    enum { HAND_STILL = 1, HAND_BUSY = 2, HAND_APART = 4 };
    static u8 s_handStill, s_handBusy, s_handApart;   // frames so far
    static u8 s_handTold;                             // HAND_*: written on this CSS
    static float s_handX, s_handY;                    // the last frame's

    static void reportHand(const char* what, const u8* area, const u8* hand, const u8* coin, const u8* at)
    {
        const u8* ps = padSystem();
        OSReport("css hand %s: mode %d target %d at %d,%d button %d hidden %d; token held %d state %d at %d,%d; "
                 "panel kind %d char %x up %d placing %d pad %d type %d; locked %d\n",
                 what, *(const int*)(hand + HAND_MODE), *(const int*)(hand + 0x80), (int)(*(const float*)(hand + HAND_X) * 10.0f),
                 (int)(*(const float*)(hand + HAND_Y) * 10.0f), *(const int*)(hand + 0xAC), hand[0xDC],
                 *(const u32*)(coin + 0x10) == (u32)hand, *(const int*)(coin + 0x18), at ? (int)(*(const float*)(at + 0x3C) * 10.0f) : 0,
                 at ? (int)(*(const float*)(at + 0x40) * 10.0f) : 0, *(const int*)area, *(const int*)(area + 0x1B8),
                 area[0x1F8], area[0x1F9], *(const int*)(area + 0x1DC), *(const int*)(area + 0x1E0), g_onlineCssLock);
        for (int p = 0; ps && p < PADS; p++) {
            const u8* st = ps + 0x244 + 0x40 * p;
            if (*(const s8*)(st + 0x38) == -1) continue;
            OSReport("css hand %s: pad %d error %d type %d buttons %x stick %d,%d\n", what, p, *(const s8*)(st + 0x38),
                     *(const int*)(st + 0x3C), *(const u32*)st, *(const s8*)(st + 0x30), *(const s8*)(st + 0x31));
        }
    }

    // A frame of one of them: true when it has lasted `frames` and is not written yet.
    static bool handLasts(bool now, u8& count, int frames, u8 bit)
    {
        if (!now) {
            count = 0;
            return false;
        }
        if (count < 255) count++;
        if (count < frames || (s_handTold & bit)) return false;
        s_handTold |= bit;
        return true;
    }

    static void watchHand()
    {
        const u8* area = playerArea();
        const u8* hand = area ? *(const u8* const*)(area + 0x1A8) : NULL;
        const u8* coin = area ? *(const u8* const*)(area + 0x1AC) : NULL;
        const u8* ps = padSystem();
        if (!isPtr((u32)hand) || !isPtr((u32)coin) || !ps) return;
        const float x = *(const float*)(hand + HAND_X), y = *(const float*)(hand + HAND_Y);
        const bool moved = x != s_handX || y != s_handY;
        s_handX = x;
        s_handY = y;
        const int mode = *(const int*)(hand + HAND_MODE);
        // The lists (modes 4-9), the keypad and a menu over the CSS hold the hand by design.
        if (mode > 3 || hand[0xDC] || CodeEntry::active()) {
            s_handStill = s_handBusy = s_handApart = 0;
            return;
        }
        bool pushed = false;
        for (int p = 0; p < PADS && !pushed; p++) {
            const u8* st = ps + 0x244 + 0x40 * p;
            const s8 sx = *(const s8*)(st + 0x30), sy = *(const s8*)(st + 0x31);
            pushed = (sx >= STICK_SIDE && x < HAND_MAX_X) || (sx <= -STICK_SIDE && x > -HAND_MAX_X) ||
                     (sy >= STICK_SIDE && y < HAND_MAX_Y) || (sy <= -STICK_SIDE && y > -HAND_MAX_Y);
        }
        const u8* at = *(const u8* const*)(coin + 4);
        if (!isPtr((u32)at)) at = NULL;
        bool apart = false;
        if (at && mode == 0 && area[0x1F8]) {
            const float dx = *(const float*)(at + 0x3C) - x, dy = *(const float*)(at + 0x40) - y;
            apart = dx > 10.0f || dx < -10.0f || dy > 10.0f || dy < -10.0f;
        }
        if (handLasts(pushed && !moved, s_handStill, 45, HAND_STILL)) reportHand("still", area, hand, coin, at);
        if (handLasts(mode != 0, s_handBusy, 120, HAND_BUSY)) reportHand("busy", area, hand, coin, at);
        if (handLasts(apart, s_handApart, 45, HAND_APART)) reportHand("apart", area, hand, coin, at);
    }

#endif

    bool pingPopup(PingPopup* out)
    {
        if (!s.pingUp || !pingPopupStep() || !g_onlineCss) return false;
        out->ms = s.step.pingMs;
        out->seconds = s.step.seconds;
        out->cursor = s.pingCursor;
        const bool over = s.step.pingMine == PPOM::PING_CANCEL || s.step.pingPeer == PPOM::PING_CANCEL ||
                          s.pingChoice == PPOM::PING_CANCEL;
        if (over) out->state = PINGUP_END;
        else if (s.step.pingMine == PPOM::PING_PLAY || s.pingChoice == PPOM::PING_PLAY) out->state = PINGUP_WAIT;
        else out->state = PINGUP_ASK;
        // Dolphin's line once it has the answer ("Waiting for bob (12)", "bob chose not to play at
        // 210 ms"); until then this player's own.
        const bool fresh = over ? (s.step.pingMine == PPOM::PING_CANCEL || s.step.pingPeer == PPOM::PING_CANCEL)
                                : s.step.pingMine == PPOM::PING_PLAY;
        if (out->state == PINGUP_ASK) out->line[0] = 0;
        else if (fresh) strncpy(out->line, s.stepText, sizeof(out->line) - 1);
        else strcpy(out->line, over ? "Cancelled" : "Waiting...");
        out->line[sizeof(out->line) - 1] = 0;
        return true;
    }

    void tick()
    {
        AnyoneMenu::tick();
        const char* scene = Online::currentSceneName();
        releaseMenuCopies(scene);
        reportScreen(scene);
        if (TrainingRoom::active() && strcmp(scene, "scSelctCharacter") != 0) {
            // The CSS has left for the room: the room's tick, also on its load screens. Anywhere
            // else the room is over without the sequence having said so (it never was so far):
            // forget it rather than keep the menus' own tick from running.
            if (strcmp(scene, "scMelee") != 0 && strcmp(scene, "scMemoryChange") != 0) TrainingRoom::abandon();
            if (TrainingRoom::active() && g_onlineCss && s.mode >= 0) {
                if (strcmp(scene, s.lastScene) != 0) {
                    // As below: the CSS's message windows were freed with it.
                    strncpy(s.lastScene, scene, sizeof(s.lastScene) - 1);
                    s.cssMsg = NULL;
                    s.haveWindow = false;
                    s.ownShown = false;
                    s.roomBtnsShown = false;
                }
                tickWaitingRoom();
                return;
            }
        }
        // In a match: nothing that differs between the machines may change the game while the
        // match runs under rollback, so no mailbox here (OnlineMatch::tickMatch only reacts to
        // a disconnect, which Dolphin reports after the rollback session has ended).
#ifdef WII_STAGING
        // Playback seats never enter Nintendo WFC. Use the ordinary Versus
        // selection data while the menu constructs the fighter panels.
        if (s.playback && strcmp(scene, "scSelctCharacter") == 0) {
            u32 gg = *(u32*)0x805A00E0;
            u32 sel = isPtr(gg) ? *(u32*)(gg+0x10) : 0;
            if (isPtr(sel)) *(u8*)(sel+4)=0;
        }
#endif
        if (strcmp(scene, "scMelee") == 0) {
            s.stepFloor = s.stepSeq;
            // The Code Menu's activation is OFF online (codeMenuOff), so it does not open; this
            // closes one that opened anyway (a menu file without the line).
            if (g_onlineCss && s.mode >= 0) blockCodeMenu();
            OnlineMatch::tickMatch();
            return;
        }
        OnlineMatch::offMatch();
        // Combo Mode's RANDOM steps to no extra fighter that does not play online (Olimar and
        // Greninja: mm's bannedCharacters), also after a match, where the CSS's initCharKind
        // looks its coin's fighter up in the same table.
        Build::filterRandomExtras(g_onlineCss && s.mode >= 0);
        readCodeMenuDefaults();
        bootAutoLCancel();
        bool sceneChanged = strcmp(scene, s.lastScene) != 0;
        if (sceneChanged) {
            strncpy(s.lastScene, scene, sizeof(s.lastScene) - 1);
            // Offline Versus results waited out the Wi-Fi countdown and two network timeouts.
            NetMenu::dropWifiTaskOffline();
            // The status line's window belongs to the CSS that just ended (its MuMsg is freed
            // with the scene): forget it until the next CSS prints its rule line (cssLine).
            // Using it later read the freed MuMsg's font and hung the game after a Direct set's
            // second game (found with test_direct_set_under_the_gameplay_session).
            if (strcmp(scene, "scSelctCharacter") != 0) {
                RoomCss::reset();
                RoomRules::reset();
                RoomPlay::reset();
                s.cssMsg = NULL;
                s.haveWindow = false;
                s.ownShown = false;
                s.roomBtnsShown = false;
                g_drawArea = NULL;
            }
            if (strcmp(scene, "muMenuMain") == 0) {
                // Slippi sends CLEANUP_CONNECTION whenever the menus load (OnMenuLoad.asm:73-92):
                // backing out of the CSS cancels a search or disconnects. The menu also asks
                // for the account (GET_ONLINE_STATUS, Slippi's lock state).
                if (s.mode >= 0) leave();
                PPOM::post(PPOM::CMD_CLEANUP_CONNECTION, NULL, 0);
                PPOM::post(PPOM::CMD_GET_ONLINE_STATUS, NULL, 0);
                s.statusFrames = 0;
            }
            if (s.mode < 0) closeTagGaps();
        }
        // Dolphin logs in by itself once the launcher writes user.json (Slippi's watcher), so
        // the menus ask again every second: the online modes unlock without leaving the page.
        if (strcmp(scene, "muMenuMain") == 0 && ++s.statusFrames >= 60) {
            PPOM::post(PPOM::CMD_GET_ONLINE_STATUS, NULL, 0);
            s.statusFrames = 0;
        }
        pollMailbox();
        pollMatchState();
        pollStep();
        launcherJoin(scene);
        launcherDirect(scene);
        launcherCreate(scene);

        const bool characterSelect = strcmp(scene, "scSelctCharacter") == 0;
        if (characterSelect) rememberPanels(cssTask());
        bool onCss = g_onlineCss && s.mode >= 0 && characterSelect;
        if (!onCss) s.stepFloor = s.stepSeq;   // only a step asked for on the CSS counts there
        g_onlineCssLock = (onCss && (lockedIn() || waitsForCharTurn() || resumeStep())) ? 1 : 0;
        const bool onSss = g_onlineCss && s.mode >= 0 && strcmp(scene, "scSelStage") == 0;
        if (!onSss) s.sssStartHeld = true;
        if (onSss) {
            if (sssStartGuard()) maskButtons(BTN_START);
            if (s.quitNoticeFrames) --s.quitNoticeFrames;   // shown with the step (rankedText)
            // Direct's loser picks the stage on P+'s stage select. The pick is the stage and its
            // alternate (L/R); P+'s hazard toggle (Z on a stage or on Random) is a rule, which the
            // match setup forces on both machines, so Z is taken out here; so is the Code Menu.
            // Ranked's stage select is Slippi's game setup screen, which nothing leaves before
            // the steps are done: START (P+'s random pick) and B (back to the CSS) are taken out
            // too. Taking them out of buttonProc's buttons (stage_legal.cpp) is not enough: the
            // stage select reads them elsewhere as well, and left for the CSS mid-strike.
            // A room's loser is on it after every player readied: the room has started and can
            // no longer be unreadied (mm: "The game is starting."), so B is taken out there too
            // (it went back to the CSS unlocked, where START waits for a room that never waits
            // again); START, P+'s random pick, is a pick.
            // The alternate stage: the buttons down on A/START (P+'s ASL Helper does not record
            // them in this sequence), Z included, before Z is taken out. The current buttons
            // (+0x0): the held field (+0x8) is built from the last frame's, from which Z was
            // taken out, so it never has Z. X, Y and START too (REX's, Raturdays' and Cobalt's
            // alternates; aslHeld).
            OnlineMatch::noteSssButtons(aslHeld(), padButtons(0xC));
            // P+'s secret stages (bug report #338): START with L / R held on a stage that has a
            // list opens it, wherever this player picks (not Ranked), as offline; on the list, B
            // goes back to the stage's page (P+'s), and A takes an entry (stage_legal.cpp).
            const bool secret = StageLegal::noteSecretStart(padButtons(0x0), padButtons(0xC));
            const bool onList = StageLegal::onSecretList();
            u32 mask = BTN_Z;
            if ((s.mode == PPOM::MODE_RANKED || s.roomStepSss) && g_onlinePickStage) mask |= BTN_START | BTN_B;
            if (roomCss() && g_onlinePickStage) mask |= BTN_B;
            // Anyone picks: START is a random stage of the room's (P+'s random would leave the
            // stage select with its own draw before the host took the first pick).
            if (anyoneSss() != ANY_NONE) {
                mask |= BTN_START | BTN_B;   // (Direct's loser may go back; not where anyone picks)
                if ((padButtons(0xC) & BTN_START) && !secret && !onList) StageLegal::anyoneRandom();
            }
            if (secret) mask &= ~BTN_START;
            if (onList) mask &= ~BTN_B;
            maskButtons(mask);
            blockCodeMenu();
        }
        if (onCss) blockCodeMenu();
        if (strcmp(scene, "scSelctCharacter") != 0 && !CodeEntry::active()) CodeEntry::forgetLabels();
        if (!onCss) {
            s.cssSeen = false;
            s.startOnLanding = false;
            s_tagReplug = 0;
            s_padTiltKnown = false;
#ifndef WII_NATIVE
            s_handStill = s_handBusy = s_handApart = s_handTold = 0;
#endif
            PPOM::g_block.debug.scratch[1] = 0;
#ifdef WII_NATIVE
            s_leaveCode = s_leaveFrames = 0;
#endif
            return;
        }
#ifdef WII_NATIVE
        if (tickLeave()) return;
#endif
        dropQuitHold();
        holdBGuard();
        tickRoomLeave();

        hideHeaderArt();
        // The panel's tag, for the next online CSS (and Dolphin's, with the lock-in). Once the
        // CSS has printed its rule line its panel has the tag restoreTag gave it.
        if (s.cssMsg && !keepTagThroughUnplug()) {
            s.lastTag = selectedTag();
            s.tagChosen = true;
        }
        u32 b = padButtons(0x8);
        u32 pressed = heldPresses();   // (without the buttons still held from the menu)
        if (s.startGuard) {
            s.startGuard--;
            pressed &= ~BTN_START;
        }
        // The START held in the waiting room to cancel the search is still down on the CSS it went
        // back to: it searches nothing until it is let go (bug report #404: a player who held it a
        // moment past the cancel was searching again at once, the CSS's START being the search).
        if (s.roomCancelHeld) {
            if (padButtons(0x0) & BTN_START) pressed &= ~BTN_START;
            else s.roomCancelHeld = false;
        }
        if (pressed & BTN_START) {
            int p = pressedPort(BTN_START);
            if (p >= 0) s.startPad = (u8)p;
            if (p >= 0 && !CodeEntry::active()) {
                u8 alt = altHeld(p);
                s.startAlt = alt ? alt : s_coinAlt[LOCAL_PORT];
            }
        }
        followUsedPad();
        maskStart();
        // Ranked's ping check: its popup takes the controllers while it is up.
        if (tickPingPopup()) {
            g_onlineCssLock = 1;
            updateStatus();
            if (s.statusDirty && s.cssMsg) {
                printCssStatus();
                s.statusDirty = false;
            }
            pollRank();
            showOwnCode();
            return;
        }
        if (s.playback) {
            // A replay: nothing the player presses here does anything (START would search, B and
            // Z would leave). Its match starts once SESSION has it, as a connected game's does.
            maskButtons(BTN_START | BTN_B | BTN_Z);
            const PPOM::Session& se = PPOM::g_block.session;
#ifdef WII_STAGING
            if (se.game == 2 && se.state == PPOM::SS_LOBBY) s.playbackPending = true;
#endif
            if (s.playbackPending && se.state == PPOM::SS_MATCH_READY && se.game) {
                s.playbackPending = false;
                g_onlineMatchGame = se.game;
                PPOM::g_block.debug.scratch[10] = 0x100 * se.game;   // tests: the match started
                leaveCss(1);
            }
            g_onlineCssLock = 1;
            setStatus(s.playbackPending ? "Loading replay" : "Replay", false);
            if (s.statusDirty && s.cssMsg) {
                printCssStatus();
                s.statusDirty = false;
            }
            return;
        }
#ifndef WII_NATIVE   // (notes for a bug report's log, which a Wii has not)
        watchHand();
#endif
#if defined(WII_STAGING) && defined(WII_TRAINING_TEST)
        // Private controller script. Drive the normal coin and search handlers
        // only on the idle or unlocked rematch grid for Direct and Unranked.
        static unsigned gridTicks;
        if ((s.mode == PPOM::MODE_UNRANKED || s.mode == PPOM::MODE_DIRECT) && (s.phase == PH_IDLE || (s.phase == PH_CONNECTED && sessionGame() && !lockedIn())) &&
            !CodeEntry::active() && !TrainingRoom::active() && playerArea()) {
            if (++gridTicks % 36 == 0) pressed |= BTN_START;
        } else gridTicks = 0;
#endif
        startWithCoinUp(pressed, b);
        // After a pair room whose search goes on (searching again): back to the waiting room, as
        // after the search's START.
        if (s.pairBackRoom) {
            s.pairBackRoom = false;
            if (s.mode == PPOM::MODE_TWOS && s.phase == PH_SEARCHING && usesWaitingRoom() && !TrainingRoom::active()) {
                s.pairWait = pairRoomPartner();
                s.pairWaitFrames = 0;
                if (!s.pairWait) enterWaitingRoom();
            }
        }
        tickPairWait();
        g_cssTeamRoom = 0;   // (tickRoom sets it again in a team room)
        if (s.twosNoticeFrames) --s.twosNoticeFrames;
        if (s.pingNoticeFrames) --s.pingNoticeFrames;
        // Ranked: the set ended in its ping check: search again by itself (with the character on
        // the CSS, the one searched with; none selected: START searches, the line says why).
        if (s.mode == PPOM::MODE_RANKED && s.pingRequeue && s.phase == PH_IDLE && !CodeEntry::active()) {
            s.pingRequeue = false;
            if (selectedChar() >= 0) {
                startSearch();
                g_pingPopup.requeues++;
            }
        }
        // A launcher search's match (s.paired): Ranked searches as soon as a character is placed,
        // with no START: its lock-in is for no game, and game 1's character step comes on this CSS
        // once the opponent shows, so the player picks once (board card, 2026-12-08).
        if (s.mode == PPOM::MODE_RANKED && s.paired && s.phase == PH_IDLE && !CodeEntry::active() &&
            selectedChar() >= 0) {
            startSearch();
        }
        // 2v2: the group ended on the plain CSS: search again (once SESSION has the party's code
        // back), or back to the party's CSS (built again, as for a launcher join).
        // When somebody leaves while the match loads or in-game, prepareCss can already have
        // rebuilt the party panels before the end notice is delivered: search again from either
        // layout (bug report #1237: the PC waited there for START). A return-only notice needs
        // a reload solely when the party panels are absent.
        const bool twosBack = !twosParty() || s.twosRequeue;
        if (s.mode == PPOM::MODE_TWOS && twosBack && s.phase == PH_IDLE && !CodeEntry::active()) {
            const bool partyBack = !roomActive() || (PPOM::g_block.session.roomFlags & PPOM::RF_IN);
            if (s.twosRequeue && partyBack) {
                startTwosSearch();
            } else if ((s.twosToParty || !s.twosRequeue) && partyBack) {
                s.twosToParty = false;
                s.roomEntry = ROOM_ENTRY_TWOS;
                s.roomReload = true;
                leaveCss(1);   // OnlineMatch: no match armed -> back to the CSS (restoreCss)
            }
        }
        // 2v2: its four connected while this CSS is the party's (a pair room ended into it as the
        // match was found, before the session was there): built again as the plain CSS with the
        // four panels (prepareCss decides by the session).
        if (s.mode == PPOM::MODE_TWOS && twosParty() && s.phase == PH_CONNECTED &&
            PPOM::g_block.local.state >= PPOM::LS_CONNECTING && !CodeEntry::active() && !TrainingRoom::active()) {
            s.roomReload = true;
            leaveCss(1);
            PPOM::g_block.debug.scratch[5] |= 0x200000;   // tests: the CSS built again for the four
        }
        tickGames();
        if (CodeEntry::active()) {
            CodeEntry::tick(pressed & BTN_START);
        } else if (roomCss()) {
            tickRoom(pressed, b);
        } else {
            // START: lock in and search (Unranked) or enter the code (Direct, Teams), once a
            // character is selected (Slippi shows the START prompt only then).
            if ((pressed & BTN_START) && s.phase == PH_IDLE && selectedChar() >= 0) {
                if (usesCode() && s.codePreset && s.code[0]) {
                    startSearch();   // the launcher's invite: the code is known, no keypad
                } else if (usesCode()) {
                    CodeEntry::open(LOCAL_PORT, false);
                } else {
                    startSearch();
                }
            }
            // Z (HandleInputsOnCSS.asm:172-205): press to cancel a search or clear an error. B
            // cancels and clears as well (Slippi's B does nothing while locked in); that press is
            // used up, so the coin stays where it is and the next B takes it back. Holding on
            // still leaves the CSS, which disconnects. Slippi's hold Z to disconnect is not here
            // (the user's, 2026-10-14: nobody knew it, and hold B does the same): P+'s "hold Z
            // for AltZ" holds Z on the CSS, and a still 48-frame hold before START disconnected.
            if (s.phase == PH_SEARCHING || s.phase == PH_CONNECTING || s.phase == PH_ERROR) {
                if (pressed & (BTN_Z | BTN_B)) {
                    if (pressed & BTN_B) maskPressed(BTN_B);
                    // Cancelled while the CSS fades out for the room: no room, the CSS fades in.
                    TrainingRoom::abandon();
                    cleanup();
                    playSE(SE_BACK);
                }
            } else if (s.phase == PH_CONNECTED) {
                tickConnected(pressed);
                if (s.mode == PPOM::MODE_TWOS) tickTwosLobby();
            }
        }
        showDraw();
        followLocalSlot(pressed);   // the slot colour lines for the local panel's slot
        g_onlineCssLock = (lockedIn() || waitsForCharTurn() || resumeStep()) ? 1 : 0;
        PPOM::g_block.debug.scratch[1] = (u32)g_onlineCssLock | ((u32)s.phase << 4);   // harness/tests
        if (s.quitNoticeFrames) --s.quitNoticeFrames;
        updateStatus();
        if (s.statusDirty && s.cssMsg) {
            printCssStatus();
            s.statusDirty = false;
        }
        pollRank();
        showOwnCode();
    }

    void noteQuit(int port)
    {
        if (port < 0 || port >= PPOM::SESSION_PLAYERS) return;
        char name[PPOM::NAME_LEN * 3 + 1];
        PPOM::u16ToUtf8(name, sizeof(name), PPOM::g_block.session.players[port].name, PPOM::NAME_LEN);
        if (!name[0]) sprintf(name, "P%d", port + 1);
        sprintf(s.quitNotice, "%s quit", name);
        s.quitNoticeFrames = QUIT_NOTICE_FRAMES;
        // Ranked, or a room's set that goes on: the steps wait for every player's START.
        const PPOM::RoomPlay& play = PPOM::g_block.session.play;
        s.quitHold = s.mode == PPOM::MODE_RANKED ||
                     (roomCss() && play.valid && play.setOn && !(play.setFlags & PPOM::SET_FINISHED));
        // The quit's own START may still be held when the CSS comes: no ready until it is let go.
        if (s.quitHold) s_heldPress.arm(0xFFFFFFFF);
        s.quitNoticePort = (u8)port;
    }

    // Called from the printIndex hook for every message line; returns a replacement or NULL.
    const char* cssLine(MuMsg* msg, u32 window, u32 line, const void* msbin, u32 caller)
    {
        if (s.mode < 0 || !g_onlineCss) return NULL;
        if (caller < SEL_CHAR_TEXT || caller >= SEL_CHAR_TEXT_END) return NULL;
        // The rule line: "-minute KO fest!" / "-stock Smash!" / ... / "-score KO fest!"; vanilla Brawl's
        // stock line (vBrawl's CSS) is "-man survival test!", which P+ changed (docs/design/every-game.md).
        // Brawl Minus: " STOCK BRAWL!", " MINUTE COIN FEST!", "BRAWL 'TIL YOUR LAST BREATH..."
        if (!(Online::msbinLineContains(msbin, (int)line, "BRAWL!") ||
              Online::msbinLineContains(msbin, (int)line, "COIN FEST!") ||
              Online::msbinLineContains(msbin, (int)line, "BRAWL 'TIL") ||
              Online::msbinLineContains(msbin, (int)line, "BEAT 'EM UP") ||
              Online::msbinLineContains(msbin, (int)line, "fest!") ||
              Online::msbinLineContains(msbin, (int)line, "survival test!") ||
              Online::msbinLineContains(msbin, (int)line, "Smash!") ||
              Online::msbinLineContains(msbin, (int)line, "'til you drop") ||
              Online::msbinLineContains(msbin, (int)line, "beat 'em up"))) {
            return NULL;
        }
        if (msg != s.cssMsg || window != s.cssWindow)
            s.haveWindow = s.ownShown = s.roomBtnsShown = s.gamesShown = false;   // a new CSS
        s.cssMsg = msg;
        s.cssWindow = window;
        s.lineColour = lineColourOf(msbin, line);
        s.statusDirty = true;   // re-printed by the next tick with our colour
        // (returning " " here froze the display on the CSS: presents stopped; keep real text.
        // The cause was Text::printStyled's style prefix, fixed for bug report #272.)
        updateStatus();
        return s.status[0] ? s.status : "Select your character";
    }

    struct Init {
        Init() { s.mode = -1; s.lastScene[0] = 0; s.appState = -1; s.lastTag = -1; }
    };
    static Init s_init;
}

namespace NetMenu {
    void onlineMenuEntered(int mode) { OnlineMenu::enter(mode); }
}

namespace Text {
    struct Relabel {
        const char* scene;   // only in this scene
        const char* match;   // substring of the original message line
        const char* text;    // replacement
    };

    // Slippi's own descriptions (SdMenu.usd patch, OnMenuPrep.asm:511-520): "Online Play"
    // 0x644, Ranked 0x645, Unranked 0x646, Direct 0x647, Teams 0x64B. Brawl groups the modes in
    // two pages: WITH FRIENDS = the code-based ones (Direct, Teams), WITH ANYONE = matchmaking
    // (Unranked, Ranked: anyone_menu.cpp, which prints those two pages' lines).
    static const Relabel RELABELS[] = {
        // main menu PLAY ONLINE = Slippi's 1P-menu "Online Play"
        {"muMenuMain", "Play different modes online", "Compete against online opponents."},
        // ONLINE page (button art stays WITH FRIENDS / WITH ANYONE)
        {"muMenuMain", "registered as Friends", "Play a specific person."},
        {"muMenuMain", "Play against random people", "Compete against online opponents."},
        // (Combo Mode's: "Play anonymously with people you don't know!")
        {"muMenuMain", "anonymously with people", "Compete against online opponents."},
        // WITH FRIENDS page (Brawl's WITH ANYONE page): Create Room (its SPECTATOR button),
        // Direct 1v1 (BASIC VERSUS), Join Room (TEAM BATTLE); labels drawn by netmenu.cpp.
        // Vanilla Brawl's lines (vBrawl): "Enjoy watching someone else fight!", "...quick brawl
        // with someone, somewhere", "Form a team with someone, somewhere ...".
        {"muMenuMain", "someone else fight", "Make a room for 2 to 4 players."},
        {"muMenuMain", "quick fight with someone", "Play a specific person."},
        {"muMenuMain", "quick brawl with someone", "Play a specific person."},
        {"muMenuMain", "Form a team with someone", "Join a room with its code."},
        // main menu PLAY ONLINE where the line is Brawl's own (Combo Mode: "Play different
        // modes while connected to Nintendo WFC.")
        {"muMenuMain", "Play different modes while connected", "Compete against online opponents."},
        // Brawl Minus's own texts for the same lines (its mu_menumain.pac)
        {"muMenuMain", "Online Practice Stage", "Compete against online opponents."},
        {"muMenuMain", "Pin Clock was here", "Play a specific person."},
        {"muMenuMain", "Sammi Husky is his teammate", "Join a room with its code."},
    };

    const char* overrideFor(MuMsg* msg, u32 window, u32 line, const void* msbin, u32 caller)
    {
        const char* css = OnlineMenu::cssLine(msg, window, line, msbin, caller);
        if (css) return css;
        const char* room = TrainingRoom::line(msg, window, line, msbin);   // the waiting room's banner
        if (room) return room;
        const char* pages = RulesPages::menuText(msg, msbin, line);   // MATCH SETUP / SPECIAL
        if (pages) return pages;
        const char* play = RoomPlay::menuText(msbin, line);   // the RULESET / SET descriptions
        if (play) return play;
        const char* sw = StageSwitch::menuText(msg, msbin, line);  // the room's STAGE SWITCH
        if (sw) return sw;
        const char* anyone = AnyoneMenu::line(msg, window, line, msbin);
        if (anyone) return anyone;
        const char* scene = Online::currentSceneName();
        for (u32 i = 0; i < sizeof(RELABELS) / sizeof(RELABELS[0]); i++) {
            const Relabel& r = RELABELS[i];
            if (strcmp(scene, r.scene) != 0) continue;
            if (!Online::msbinLineContains(msbin, (int)line, r.match)) continue;
            // The ONLINE page's two buttons on a build that cannot play (Build::conforms): why.
            if (((i >= 1 && i <= 3) || strcmp(r.match, "Online Practice Stage") == 0) && !Build::conforms()) return Build::NOT_ONLINE;
            return r.text;
        }
        return NULL;
    }
}
