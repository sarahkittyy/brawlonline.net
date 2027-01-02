#pragma once
#include <sy_core.h>
#include <types.h>
#include "ppom.h"

class MuMsg;

namespace OnlineMenu {
    void install(CoreApi* api);
    void tick();
    void enter(int mode);               // PPOM::Mode, picked on the ONLINE page
    // sqNetAnyOkiraku start: online rules into the set rule; `stageKind` the match's stage (its
    // hazards: the rules' per-stage ones), 0 none yet
    void applyRules(int stageKind = 0);
    // The session's rules turn on one of P+'s special modes (docs/design/special-rules.md).
    bool specialOn();
    // P+'s STOCK CONTROL (set rule +5 = 2, each player's handicap box): the rules' stockControl in a
    // stock match, or with regen (ATTACK row 2) P+'s FRAME CONTROL in any style; never in stamina,
    // where the box is each player's HP (staminaOn).
    bool stockControlOn();
    bool staminaOn();                    // the STAMINA row is 2: each player picks their HP
    void codeEntered(const char* code);  // from CodeEntry: set the code and start the search
    int currentMode();                  // PPOM::Mode of the online CSS, -1 outside it
    bool modesLocked();                 // logged out or update required: no online mode
    void restoreCss();                  // prepare the room panels, tag and All-Star roster on return
    void allStarTablesWritten();        // All-Star: a match setup wrote the roster tables
    // P+'s four slot colour lines (0-12; -1: the port's own), the match's from SESSION
    void setSlotColours(const s8* colour);
    // The local panel's colour as drawn (P1's line) and the L / R / Z presses on its player box,
    // which change when P+ steps or resets the colour; -1 without P+'s Code Menu.
    int localColourKey();
    bool selectableCharKind(int kind);  // a gmCharacterKind this build's CSS can lock in (build.h)
    const char* cssLine(MuMsg* msg, u32 window, u32 line, const void* msbin, u32 caller);
    // Ranked's game setup step in Ranked (NULL otherwise; inactive while not connected), and
    // its line.
    const PPOM::GameStep* rankedStep();
    const char* rankedText();
    // Ranked's ping check (bug report #226): the popup over the CSS while the players are asked
    // "Play anyway?" at a high round trip, for match_hud.cpp to draw. False when none is up.
    enum PingPopupState { PINGUP_ASK = 0, PINGUP_WAIT = 1, PINGUP_END = 2 };
    struct PingPopup {
        u16 ms;          // the set's round trip
        u8 seconds;      // left to answer
        u8 cursor;       // PINGUP_ASK: 0 PLAY, 1 CANCEL
        u8 state;        // PingPopupState: asking, this player chose PLAY, over (`line` says how)
        char line[128];  // UTF-8: PINGUP_WAIT's and PINGUP_END's line (Dolphin's)
    };
    bool pingPopup(PingPopup* out);
    void pingPopupDrawn();               // match_hud.cpp drew it (tests)

    // Rooms (docs/design/rooms.md, docs/rooms-game-interface.md). A room's CSS is the Wi-Fi CSS
    // in MODE_TEAMS (Slippi's mode 3, which the room's game ticket uses) with a room entry.
    // ROOM_ENTRY_TWOS (2026-11-02, docs/design/2v2.md): the 2V2 character select, the room CSS of
    // the player's 2v2 party (MODE_TWOS): two panels, the partner's "Open / A: Enter Code".
    enum RoomEntry { ROOM_ENTRY_NONE = 0, ROOM_ENTRY_CREATE = 1, ROOM_ENTRY_JOIN = 2, ROOM_ENTRY_TWOS = 3 };
    void enterRoom(int entry);           // WITH FRIENDS > Create Room / Join Room
    void enterTwos();                    // WITH ANYONE > 2V2, the launcher's Play 2v2
    bool roomCss();                      // the online CSS is a room's
#ifdef WII_NATIVE
    bool rankedMatchReady();             // Ranked's stage is decided and the match set up, as tickConnected asks before it leaves the CSS
#endif
    bool stepsDecideStage();             // Ranked or a room's set: GameSetup's steps pick the stage
    // A room where anyone picks the stage, on its stage select (online_menu.cpp anyoneSss): picking,
    // this player's pick sent, the host took the first (leave with anyoneStage()), the session gone.
    enum AnyoneSss { ANY_NONE = 0, ANY_PICKING = 1, ANY_PICKED = 2, ANY_DECIDED = 3, ANY_GONE = 4 };
    int anyoneSss();
    u16 anyoneStage();                   // the stage the host took (SESSION's)
    bool anyonePick(u16 kind, u16 asl);  // this player's pick (false: not now); asl: PPOM::aslWord's
    const char* anyoneText();            // the stage select's header line
    bool nobodyPlaysHere();              // the online match is a replay or a watched room game
    void prepareCss();                   // the CSS is about to be built (sqNetAnyOkiraku)
    void menuPageRunning(u8* page);      // a menu page the launcher's join can leave from ran
    void topPageRunning(u8* page);       // the main menu's top page ran (the same, no Wi-Fi task)
    void noteQuit(int port);             // the last game ended by this port's quit: the CSS says so
    void waitingRoomEnded(int how);      // the waiting room has ended (TrainingRoom::End)
    void pairRoomEnded();                // a 2v2 party's pair room's match has ended (OnlineMatch)
    u8 lockedTagRecord();                // the last lock-in's name tag (record +0x18, 0x78 none)
    // The tag costumes' records for the four slots: for each name (NULL or empty none) the save's
    // record with that name, else an empty one named so (`renamed`, a bit per slot: its name was
    // just written); 0x78 none or no empty record left. Given back by releaseBorrowedTags.
    void tagRecords(const u16* const* names, u8* out, u8* renamed);
    void releaseBorrowedTags();          // empties the records tagRecords named
    const u16* tagName(u8 index);        // a save tag record's name (5 UTF-16 characters), NULL for none (0x78)
    bool playsReplay();                  // the online match is a replay (also a spectated game)
    bool padHeldFromBefore(int pad);     // online CSS: this controller still holds a button from the menu before
    bool randomFilterBlocked();          // online CSS is locked, in a popup, keypad, or replay
}

namespace RoomCss {
    // The other players' panels on a room's CSS (room_css.cpp).
    enum PanelKind { PV_CLOSED = 0, PV_SEARCHING = 1, PV_CHOOSING = 2, PV_READY = 3, PV_IN_GAME = 4,
                     PV_RESULTS = 5 };   // on the last game's results screen: "Results..."
    const int NAME_CHARS = 15;
    const int NAME_SIZE = NAME_CHARS * 3 + 1;   // a name as UTF-8 (BMP: at most 3 bytes a character)
    struct PanelView {
        u8 kind;          // PanelKind
        u8 css;           // CSS id of the character (PV_READY; PV_CHOOSING: the coin placed), else 0x28
        u8 costume;
        u8 team;          // PPOM::Team
        u8 stars;         // Brawl's win stars by the name plate: the player's room wins (bug
                          // report #196, Session player roomWins)
        u8 stocks;        // the box's count the player picked (shown once ready), 0 none: stock control's
                          // stocks, or in stamina the HP / 10
        u8 sittingOut;    // SIT OUT: a CPU's grey card, "SIT OUT" on the plate; 2: "WATCHING"
                          // (watching the room's game), the same card
        char name[NAME_SIZE];
    };
    void prepareRecords();               // before the CSS is built: four full panels
    void releaseRecords();               // a room's CSS built again as another, or left: records as before
    void reset();                        // the CSS is gone
    void taskGone(u8* task);             // muSelCharTask's destructor: our HP boxes' leftovers deleted
    void forgetCopies();                 // its label copies are about to be freed (Labels::releaseCopies)
    // boxKind: the panels' boxes: BOX_STOCKS with the room's P+ STOCK CONTROL (a stock match, or
    // any with regen's FRAME CONTROL), BOX_HP in stamina (each player's HP), else BOX_NONE;
    // lockedStocks: while locked in, the box's count the lock-in carries (the local box is kept at
    // it), -1.
    // meSittingOut: the local player sits out (their own card grey, "SIT OUT" on its plate).
    void tick(const PanelView views[3], bool teams, int myTeam, int myStars, const char* myName, bool meReady,
              int boxKind, int lockedStocks, bool meSittingOut);
    // Direct, Unranked and Ranked (no panels of the others): the first "Seeking.." box says "Results..."
    // while the opponent is on the results screen. Every frame of that CSS.
    void opponentResults(bool on);
    u8 resultsBadges();                  // the areas whose badge says it (bits)
    enum BoxKind { BOX_NONE = 0, BOX_STOCKS = 1, BOX_HP = 2 };
    u8 myStocks();                       // the count picked on the local panel's STOCKS box, 0 none
    u16 myHp();                          // stamina: the HP picked on the local panel's box, 0 none (150)
    bool handOnMyStocks();               // the local hand is on its panel's STOCKS box
    int panelUnderHand();                // 1-3: the local hand is over that panel, else -1
    // The slot (0-3) whose name plate the local hand is on (Brawl's hand button 0x1D, the plate a
    // CPU / player toggle is offline), else -1.
    int plateUnderHand();
    bool handOverMyFlag();               // the local hand is over the local panel's team flag
    bool handOnMyPlayerBox();            // on the local card's player box (P+'s L / R colour)
    bool handStaysOnMyPlayerBox();       // the same, also while the hand waits after a colour step (every frame)
    bool teamsShown();                   // the panels are in the team battle look
    // The local panel's costume set by the plugin, its picture drawn again: the room's TEAMS in the
    // teams' costumes gives the player their team's (OnlineMenu's tickRoom). Nothing without a
    // character on the panel (none, Random). `css`: the character drawn, its form's where the panel
    // is on one (an L-load).
    void setMyCostume(int css, int costume);
    // The local panel's character set by the plugin, its picture and name with it; the coin stays
    // where it is (OnlineMenu's showDraw).
    void showMyDraw(int css, int costume);
    // A 2v2 party's CSS (docs/design/2v2.md): the closed slots are not shown, and the open one says
    // "A: Enter Code" under "Open".
    void setTwos(bool on);
    void headerButtons(int visibility, int teams);   // visibility: 0 private, 1 public, 2 friends;   // ITEM / STAGE as the room's two settings (teams:
                                                    // 0 FFA, 1 rainbow TEAMS, 2 TEAMS)
    void setLocalSlot(int slot, bool inRoom);   // the room slot the local player's panel is shown at
    int portOfArea(int area);            // the room slot an area (1-3) shows
    // (panelUnderHand: the slot (0-3, not the player's own) of the panel under the hand)
}

namespace OnlineMatch {
    // Online matches from the online CSS (online_match.cpp): sqNetAnyOkiraku hooks, the match
    // setup from SESSION, the in-match disconnect.
    void install(CoreApi* api);
    void tickMatch();                 // every frame in scMelee
    void offMatch();                  // every frame outside scMelee
    void tickResults();               // every frame: the results screen after an online match
    bool resultsShown();              // it is on (or loading)
    void onFrameDrawn();              // every drawn frame (MatchHud's hook)
    bool disconnectShown();
    bool quitHintShown();             // Unranked: this player's START shows the quit hint
    const char* quitHintText();       // its text: this player's controller's quit buttons
    u32 quitHintPad();                // that controller: 0 GameCube, 1 Classic, 2 Wii Remote, 3 + Nunchuk
    bool pairRoom();                  // the match is a 2v2 party's pair room (SESSION MODE_PAIR)
    // The pair room's line at the top of the screen (UTF-16 into `out`, `max` >= 64 units): false
    // when none is shown.
    bool pairRoomLine(u16* out, int max);
    u16 pickedStage();                // the loser's stage pick (0xFFFF none, PICK_CANCELLED)
    const u16 PICK_CANCELLED = 0xFFFD; // the stage select was left without a pick (B)
    u16 pickedAsl();                  // PPOM::aslWord's
    // P+'s four alt costume words (one per slot, PPOM::COSTUME_ALT_Z / _R / 0 in alt[i])
    void setAltCostumes(const u8* alt);
    // P+'s Tag Based Costumes: each slot's save tag (`tags[4]`, 0x78 none; `renamed`, a bit per
    // slot: the tag's record has a new name, so the slot's files load again). `kept`: the slots
    // (bit per slot) whose fighter is already loaded and stays the same fighter, the only ones P+
    // is told to load again; the others load from scratch anyway.
    void setTagCostumes(const u8* tags, u8 renamed, u8 kept);
    // A player's costume in a team battle in the teams' costumes: their own if it has the team's
    // colour, else the character's first costume of it (as P+'s CSS gives it); `costume` if the
    // character has none.
    u8 teamCostume(u8 charKind, u8 team, u8 costume);
    // The costume file (FitX<NN>.pac) a costume number loads, from P+'s costume list; `costume`
    // if the list has none for it. P+'s All-Star roster holds the file, not the number.
    u8 costumeFile(u8 charKind, u8 costume);
    // `costume` if the character's costume list has it, else its first (0); `costume` if the
    // character has no list.
    u8 listedCostume(u8 charKind, u8 costume);
    // Which of the character's costumes of the team's colour `costume` is (P+'s "team set", 0 the
    // first), -1 if it is not of that colour; and the costume of a shade (wrapping round the
    // character's costumes of the colour; `costume` if it has none).
    int teamShadeOf(u8 charKind, u8 team, u8 costume);
    u8 teamShadeCostume(u8 charKind, u8 team, int shade, u8 costume);
    void clearPickedStage();
    void noteSssButtons(u16 held, u32 pressed);   // each frame of the online stage select
    u16 sssAsl();                     // the buttons held at the last A/START there (PPOM::aslWord's)
    void setSssAsl(u8 asl);           // a secret stage list's entry taken there (PPOM::ASL_SECRET)
}

namespace MatchHud {
    // "DISCONNECTED" or "DESYNC DETECTED" in the match HUD (match_hud.cpp): drawn while on and
    // the scene is scMelee. `cancelled` (with `desync`): Ranked's last desync allowed cancelled
    // the set (LOCAL desynced 2): "Game cancelled" instead.
    void install(CoreApi* api);
    void show(bool on, bool desync, bool cancelled = false);
    bool shown();
    // CharWriter's 2D GX state (fog off, the TEV swap tables, ...): the base a quad drawn from a
    // model's draw callback sets its own state over (sss_portraits.cpp's rank badges).
    void charWriterGX();
}

namespace NetMenu {
    void onlineMenuEntered(int mode);
    void setReturnButton(int b);         // WITH FRIENDS' button to highlight when it opens again
    void ensureWifiTask();               // muWifiInterfaceTask, which the Wi-Fi CSS needs
    void dropWifiTask();              // ... and its end, as Brawl's disconnect ends it
    void dropWifiTaskOffline();          // and gone again outside the Wi-Fi sequence and the menus
}

namespace CodeEntry {
    // Open the connect-code entry (Direct, Teams). See code_entry.cpp.
    void install(CoreApi* api);
    void open(int port, bool room);   // room: Join Room's room-code mode
    void openRuleset(int port);       // the room's Ruleset line: a 6-letter ruleset code
    bool rulesetMode();               // the keypad open now (or last) is the ruleset mode
    void tick(bool startPressed);
    bool active();
    void onSuggestion(const PPOM::Response& r);   // a FETCH_CODE_SUGGESTION answer
    void forgetLabels();                          // off the CSS: its '#' label window is gone
}

namespace BootMenu {
    // The boot lands on the ONLINE page instead of P+'s Versus CSS (boot_menu.cpp).
    void install(CoreApi* api);
}

namespace AnyoneMenu {
    // WITH ANYONE -> Unranked / Ranked / 2V2 on Brawl's WITH ANYONE page (anyone_menu.cpp).
    void install(CoreApi* api);
    void tick();
    const char* line(MuMsg* msg, u32 window, u32 line, const void* msbin);
}
