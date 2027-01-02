#pragma once
// Game <-> Dolphin channel (docs/backend-design.md section 5.2).
//
// One static block inside the plugin's data. Dolphin (Source/Core/Core/Online/GameBridge.cpp)
// finds it through the game's own OSModuleInfo list (0x800030C8): the module with our REL id
// (20560, Makefile RELID; do not change it), then the "PPOM" + version header in that module's
// data sections. Once per boot; afterwards it checks the magic word each frame.
// All multi-byte fields are big-endian (the game's native order). Text is UTF-16BE.
//
// Servicing (Dolphin, at the frame-end boundary, never during a netplay session):
//   - requests are consumed in order (reqRead); CLEANUP_CONNECTION has no answer;
//   - at most one response per frame, and only once the game has taken the previous one
//     (respSeen == respCount), so a response is never overwritten unread;
//   - FIND_OPPONENT is answered with a GET_MATCH_STATE payload; the game then polls
//     GET_MATCH_STATE (one outstanding poll at a time) while it searches or is connected.
//
//   MAILBOX  game writes requests, Dolphin writes responses. Only used outside matches.
//            Excluded from rollback state and desync hashes.
//   LOCAL    per machine, right after the mailbox and excluded from rollback with it: Dolphin's
//            view of this player's session (local port, opponent ready, disconnected) and the
//            game's lock-in on the online CSS (LockIn), which Dolphin sends to the opponent.
//   SESSION  the same on every machine of a session: the lobby and the setup of the next game
//            (players, stage), written by Dolphin only outside matches, so it is constant
//            (and equal on both machines) while a match runs under rollback.
//   DEBUG    plugin diagnostics (MuMsg::printIndex call log, counters). Never read by Dolphin
//            in production; the harness uses it to find message ids.
//
// The layout below is the contract; tools/gamecode/ppom.py mirrors it.

#include <types.h>

namespace PPOM {

#if defined(WII_LOCAL) || defined(WII_BENCH)
    const u32 MAGIC = 0x50504F57; // "PPOW": the test's "Wii" is our Dolphin, whose GameBridge must not answer it
#else
    const u32 MAGIC = 0x50504F4D; // "PPOM"
#endif
    // 4: 3-4 player matches (docs/nplayer/setup.md): each player's team, the stage pickers, the
    // elimination order, the per-port "gone" flags and the teams switch in SESSION (0x220), the
    // lock-in's team in LOCAL.
    // 5: rooms (docs/rooms-game-interface.md): CMD_ROOM, LOCAL screen/roomJoin/room, the room view
    // in SESSION's spare bytes. No size or offset of v4 changed.
    // 6: the match's rules (docs/design/room-rules.md section 3): SESSION grows to 0x280 with Rules
    // at +0x220 and the room's ruleset and set (RoomPlay) at +0x240. No other size or offset changed.
    // 7: the room's stages (docs/design/room-rules.md section 2, the stage switch): SESSION grows to
    // 0x2C0 with RoomStages at +0x280, and RoomPlay's stageChoice CHOICE_LOSER_PICKS_LIST.
    // 8: replays (docs/design/replays.md section 6): LOCAL.directJoin with a zero prefix and
    // directNumber 3 asks the game to play the replay whose SESSION Dolphin wrote (QUEUE_PLAYBACK).
    // No size or offset changed.
    // 9: P+'s special modes (docs/design/special-rules.md): SESSION grows to 0x420 with Special at
    // +0x2C0 and PortExtra per player at +0x300; LOCAL grows to 0xC8 with the player's own
    // PortExtra at +0x80; ROOM_RULES carries the special rows, ROOM_FORMAT the MATCH SETUP page.
    // 10: the stage select's cursors (Sarah's board, 2026-10-29): LOCAL grows to 0xF0 with this
    // player's cursor (+0xC8, game) and the other players' (+0xD0, Dolphin); RoomPlay's stageChoice
    // CHOICE_ANYONE_PICKS.
    // 11: potato mode (docs/game-code.md, Potato mode): LOCAL grows to 0xF4 with Dolphin's potato switch
    // at +0xF0 (the launcher's setting).
    // 12: any screen shape (docs/game-code.md, Any screen shape): LOCAL grows to 0xF8 with the shape
    // this machine shows the picture at (width / height) at +0xF4.
    // 13: All-Star rosters of up to 50, P+'s own limit (bug #351): LOCAL grows to 0x180 with the
    // player's roster entries 16-49 (RosterMore) at +0xF8, SESSION to 0x640 with every player's at
    // +0x420.
    // 14: the last placed character and appearance for each physical controller in LOCAL.
    // 15: the alternate stage's buttons above the low byte (A, B, X, Y, START; see ASL_HIGH): LOCAL
    // grows to 0x1A4 with the lock-in's lockAslHigh at +0x1A0. SESSION's (Special.aslHigh) was a
    // reserved byte, 0 from a core without it.
    const u16 VERSION = 15;
    // The oldest version an EmissaryRecomp release's core still takes at most (v0.7.0 and v0.7.1:
    // 12). The launcher puts this plugin on every player's card the moment it updates, while the
    // recomp release built on the same core comes out later (its CI takes half an hour, and can
    // fail), and a core finds only a block whose version it knows (bug reports #355/#356: launcher
    // 0.2.11's v13 block and recomp v0.7.1, every invite and room "accepted" and nothing after). So
    // the block carries one header per version from VERSION down to this one (Block.compat), each
    // a view of the same mailbox, LOCAL and SESSION at that version's sizes: every version so far
    // only grew them at their ends. A core takes the first header it knows, newest first.
    const u16 OLDEST_CORE_VERSION = 12;

    // Slippi command bytes (EXI_DeviceSlippi.h), kept for familiarity (design 5.3).
    enum Cmd {
        CMD_NONE = 0x00,
        CMD_GET_MATCH_STATE = 0xB3,
        CMD_FIND_OPPONENT = 0xB4,
        CMD_OPEN_LOGIN = 0xB6,
        CMD_UPDATE = 0xB8,
        CMD_GET_ONLINE_STATUS = 0xB9,
        CMD_CLEANUP_CONNECTION = 0xBA,
        CMD_FETCH_CODE_SUGGESTION = 0xBE,
        CMD_GET_RANK = 0xE3,
        CMD_GP_COMPLETE_STEP = 0xC0,
        CMD_GP_FETCH_STEP = 0xC1,
        CMD_ROOM = 0xD0,          // rooms: RoomRequest, answered with RoomStatus
        CMD_RULESETS = 0xD1,      // v6: the Ruleset line's list, answered with RulesetList
        CMD_SPECIAL_ASSETS = 0xD2,  // v9: the Special Versus box's models, SpecialAssetsRequest
        CMD_MENU_ARCHIVE = 0xD3,    // the rules menu's archive (room_rules.cpp), SpecialAssetsRequest
        CMD_SEARCH_GAMES = 0xD4,    // the games of an Unranked / Ranked search, SearchGamesInfo
    };

    // CMD_SEARCH_GAMES (docs/design/game-switch.md §4.6; Dolphin's Online/SearchGames.h): the games
    // an Unranked or Ranked search plays, the launcher's list, which the player can cut to this game
    // only with the character select's games button. Request {u8 action}: SG_ASK, or the button's
    // SG_THIS_ONLY / SG_LIST. A Dolphin before it answers status 0xFF: no list.
    enum SearchGamesAction { SG_ASK = 0, SG_THIS_ONLY = 1, SG_LIST = 2 };
    struct SearchGamesInfo {
        u8 count;         // the list's games, this one included (1: none other)
        u8 only;          // 1: this game only
        u8 _pad[2];
        char own[32];     // this game's name (UTF-8, NUL ended)
        char names[200];  // every game of the list, this one first, ", " between
    };

    // CMD_SPECIAL_ASSETS (v9, docs/design/special-rules.md §5): the game's buffer for the box's
    // models (32-byte aligned, its first 8 bytes "SPBX" and the nonce, which Dolphin checks before
    // it writes). Answered with {state, written, pad[2], size u32}: state 1 loading, 2 ready (and
    // `written` once the bundle is in the buffer), 3 unavailable.
    struct SpecialAssetsRequest {
        u32 addr;
        u32 capacity;
        u32 nonce;
    };
    enum SpecialAssetsState { SA_NONE = 0, SA_LOADING = 1, SA_READY = 2, SA_UNAVAILABLE = 3 };

    // Online modes, Slippi order (Online.s: Ranked, Unranked, Direct, Teams), then ours: the 2v2
    // queue (docs/design/2v2.md; 4 is Slippi's Party, never used). MODE_PAIR is SESSION's mode
    // only: a 2v2 party's pair room (docs/design/2v2.md, "The pair room"), its two players in the
    // waiting room together while their 2v2 search runs; the CSS's mode stays MODE_TWOS.
    // LOCAL.codes: the launcher's Gecko Codes (Settings > Game), one bit each.
    enum Code {
        CODE_NO_SCREEN_SHAKE = 1 << 0,      // [Online] DisableScreenShake, screen_shake.cpp
        CODE_RED_FLASH_L_CANCEL = 1 << 1,   // [Online] RedFlashLCancel, red_flash.cpp
        CODE_HOLD_TO_PAUSE = 1 << 2,        // [Online] HoldToPause: this player pauses (Unranked: shows the quit hint) on START held 50 frames
        CODE_RESULTS_SCREEN = 1 << 3,       // [Online] ResultsScreen: Brawl's results screen after this player's online matches (online_match.cpp showResults)
    };

    enum Mode { MODE_RANKED = 0, MODE_UNRANKED = 1, MODE_DIRECT = 2, MODE_TEAMS = 3, MODE_TWOS = 5, MODE_PAIR = 6,
                // A replay of an offline match: the match is set up from SESSION and then plays as offline, with
                // nothing of an online match in it (online_match.cpp setupMatch).
                MODE_OFFLINE = 7 };

    // mmState values = Slippi's ProcessState (SlippiMatchmaking.h).
    enum MmState {
        MM_IDLE = 0,
        MM_INITIALIZING = 1,
        MM_MATCHMAKING = 2,
        MM_OPPONENT_CONNECTING = 3,
        MM_CONNECTION_SUCCESS = 4,
        MM_ERROR = 5,
    };

    const int CODE_LEN = 9;   // "ABCD#123" + NUL, UTF-16
    // LOCAL.directNumber with a zero prefix: the launcher's Play unranked / Play ranked, and v8's
    // replay playback.
    // QUEUE_TWOS (still v11): the launcher's Play 2v2, the 2V2 character select (a plugin without
    // it reads it as a plain Direct CSS).
    // QUEUE_PAIRED with QUEUE_UNRANKED / QUEUE_RANKED (still v14; a launcher search of several
    // games found the opponent, docs/design/every-game.md §6): that CSS, and its search waits on it,
    // not in the waiting room. Only a launcher with this plugin asks for it.
    enum DirectQueue { QUEUE_UNRANKED = 1, QUEUE_RANKED = 2, QUEUE_PLAYBACK = 3, QUEUE_TWOS = 4, QUEUE_PAIRED = 0x80 };
    const int NAME_LEN = 16;
    const int ERROR_LEN = 120;
    const int TAG_CHARS = 5;  // a name tag's characters (the save's tag records, PortValues)

    // 0xB4 FIND_OPPONENT request payload.
    struct FindOpponent {
        u8 mode;          // Mode
        u8 lockedChar;    // CSS id of the locked-in character (0xFF = none yet)
        u8 costume;
        u8 team;
        u16 code[CODE_LEN];   // opponent's connect code (Direct/Teams), else empty
    };

    // 0xB3 GET_MATCH_STATE response payload (also the answer to FIND_OPPONENT).
    struct MatchState {
        u8 mmState;       // MmState
        u8 role;          // 0 none, 1 host, 2 guest
        u8 sessionPhase;  // 0 none, 1 connecting, 2 transferring, 3 plugged
        // Transfer progress; a 2v2 session that ended (mmState MM_IDLE, docs/design/2v2.md): 1 the
        // game searches again by itself, 2 back to the party's CSS, with errorText the line to show
        // ("bob left"), 0 otherwise.
        u8 percent;
        u16 peerName[NAME_LEN];
        u16 peerCode[CODE_LEN];
        u16 _pad;
        u16 errorText[ERROR_LEN];
    };

    // Slippi's scroll constants for FETCH_CODE_SUGGESTION (TextEntryScreen/AutoComplete.s).
    enum Scroll { SCROLL_NONE = 0, SCROLL_OLDER = 1, SCROLL_NEWER = 2, SCROLL_RESET = 3 };

    // 0xBE FETCH_CODE_SUGGESTION request payload (Slippi handleNameEntryLoad): the recent code
    // (direct-codes.json / teams-codes.json of the logged-in account) that starts with what was
    // typed. One in flight at a time.
    struct CodeSuggestionRequest {
        u8 mode;          // MODE_DIRECT or MODE_TEAMS: which history
        u8 scroll;        // Scroll: 1 older (L), 2 newer (R), 3 reset (opened, typed, deleted)
        u8 inputLen;      // committed characters
        u8 _pad;
        u32 index;        // index of the current suggestion (from the last answer; 0 before any)
        u16 input[CODE_LEN];   // the committed characters, NUL after inputLen
    };                    // 0x1C

    // 0xBE response payload (cmd 0xBE, status 0).
    struct CodeSuggestion {
        u8 found;         // 1: `code` is a recent code starting with the input (case-insensitive)
        u8 len;           // characters in `code`
        u8 _pad[2];
        u32 index;        // the suggestion's index in the history (newest = 0); else the request's
        u16 code[CODE_LEN];    // found: the whole code, upper-case ASCII; else the input echoed
    };                    // 0x1C

    // 0xE3 GET_RANK response payload (Slippi's RankInfo, ExiSlippi.h:159-167): this player's
    // rating, an Elo number, the change of the last ranked set, and the rank badge.
    enum RankState { RANK_UNKNOWN = 0, RANK_FETCHING = 1, RANK_READY = 2 };
    struct RankInfo {
        u8 state;         // RankState: unknown (logged out, not read), a set's result on its way, ready
        u8 hasChange;     // 1: `change` is the last ranked set's
        u8 rank;          // the rank badge (rank_badge_art.h): 1 Bronze 3 .. 19 Legendary; 0 none
                          // (placing, or a Dolphin before it: that byte was padding, always 0)
        u8 _pad;
        float rating;
        u32 setsPlayed;
        float change;
    };                    // 0x10

    // Ranked's game setup (Dolphin Online/GameSetup.h; Slippi's GP_FETCH_STEP / GP_COMPLETE_STEP):
    // stage strikes 1-2-1 for game 1, then the winner's two bans, the loser's pick and the characters
    // (winner first). 0xC0 GP_COMPLETE_STEP request payload: {u8 stage kind} (a strike or pick).
    // STEP_RESUME: a desynced game starts again (Ranked, a room's set): the characters stay, START
    // readies up (timeUp: readied for the player), no stage select.
    // STEP_PING: Ranked, before game 1 (bug report #226): the round trip is being checked (pingMs
    // 0), or it is one the match quality would abort a game for (pingMs) and both players are
    // asked "Play anyway?" (online_menu.cpp's popup; the answer: GP_COMPLETE_STEP PING_ACT_PLAY /
    // PING_ACT_CANCEL). No lock-in meanwhile.
    enum StepType { STEP_NONE = 0, STEP_STRIKE = 1, STEP_PICK = 2, STEP_CHAR = 3, STEP_DONE = 4, STEP_RESUME = 5,
                    STEP_PING = 6 };
    enum PingAnswer { PING_NONE = 0, PING_PLAY = 1, PING_CANCEL = 2 };
    const u8 PING_ACT_PLAY = 0xF1, PING_ACT_CANCEL = 0xF2;
    struct GameStep {     // 0xC1 GP_FETCH_STEP response payload
        u8 active;        // a ranked game setup runs (else the CSS works as in Unranked)
        u8 type;          // StepType
        u8 myTurn;        // this player strikes / picks / chooses now
        u8 count;         // selections left in the step
        u8 toSss;         // a stage step: be on the stage select
        u8 mayLock;       // CSS: START may lock in
        u8 nKinds;        // entries in kinds
        u8 seconds;       // seconds left in the step
        u8 kinds[40];     // the stages still selectable (srStageKind)
        u16 text[64];     // the line to show ("" = the game's own)
        u8 timeUp;        // CSS: lock in now with the character on the CSS (no START needed)
        // Ranked's stage select badges (card 2177), by pv entry: rank_badge_art.h's 1 Bronze 3 ..
        // 19 Legendary, 0 none (placing, the player's Ranked Opponent not Full, or an older Dolphin:
        // these were padding). hiddenNames: bit n set, in-game port n's name under its damage is
        // "[Hidden]" (Ranked Opponent Blind; match_hud.cpp).
        u8 pvBadge[2];
        u8 hiddenNames;
        // A 1v1 set's stage select players (sss_portraits.cpp: Ranked's, a room's), in port
        // order: each player's last lock-in (game 1: the characters locked in before the search;
        // later games the last game's until the character step) and name. A Dolphin without it
        // sends zeros (pvCount 0). The other player's entry is that machine's bytes: checked
        // before use.
        u8 pvCount;       // entries filled (the highest present + 1), 0 none
        u8 pvPort[2];     // each entry's in-game port + 1; 0: the entry's index (an older Dolphin)
        u8 _pvPad;
        struct PreviewPlayer {
            u8 present;
            u8 charKind;  // gmCharacterKind (random resolved)
            u8 costume;   // colour number, | COSTUME_ALT_Z / COSTUME_ALT_R, | COSTUME_RANDOM
            u8 local;     // 1: this player
            u16 name[NAME_LEN];
        } pv[2];          // 0xB8, 0x24 each
        int pvPortOf(int k) const { return pvPort[k] ? pvPort[k] - 1 : k; }
        // The stage select's page in a stage step (stage_legal.cpp): every stage of the set in the
        // ruleset's order (srStageKind), the same in every game. nPage 0: none (an older Dolphin):
        // P+'s own page, the rest struck.
        u8 nPage;         // at most 39
        u8 _pagePad[3];
        u8 page[39];
        u8 _pageEnd;
        // STEP_PING: the set's round trip (ms, 0 while it is measured) and the two answers
        // (PingAnswer). A Dolphin without it sends zeros.
        u16 pingMs;       // 0x12C
        u8 pingMine;
        u8 pingPeer;
    };                    // 0x130

    // 0xB9 GET_ONLINE_STATUS response payload.
    struct OnlineStatus {
        u8 state;         // 0 logged out, 1 ok, 2 update required
        u8 _pad;
        u16 name[NAME_LEN];
        u16 code[CODE_LEN];
        // The name tag of the player's last lock-in (Dolphin keeps it across boots in
        // Online/last-tag.json), empty for none; still v5 (a Dolphin without it sends zeros).
        u16 lastTag[TAG_CHARS];
    };

    // ---- Rooms (docs/rooms-game-interface.md) ----

    enum RoomOp {
        ROOM_POLL = 0,      // nothing; answers the status line
        ROOM_CREATE = 1,    // arg: 1 public, 0 private; 2 the 2V2 CSS's own 2v2 party (2026-11-02)
        ROOM_JOIN = 2,      // code: the room code as typed
        ROOM_LEAVE = 3,
        ROOM_SLOT = 4,      // host: arg = in-game port 0-3, arg2 = 1 open / 0 close (an occupied one: kick)
        ROOM_TEAMS = 5,     // host: arg = 0 off, 1 Teams on (P+'s rainbow team battle), 2 Teams on
                            // in the teams' costumes (2026-10-21; Dolphin before it: any arg on),
                            // 3 RANDOM (2026-11-30: the rainbow one, mm deals the teams), 4 RANDOM
                            // in the teams' costumes (2026-12-01)
        ROOM_PUBLIC = 6,    // host: arg = 1 public / 0 private / 2 friends only (2026-11-14) /
                            // 3 invite only (2026-12-17, docs/design/rooms.md §1.5)
        ROOM_TEAM = 7,      // arg = this player's colour (TEAM_RED..TEAM_GREEN)
        ROOM_RULES = 8,     // v6, host: RoomRulesRequest (the room's rules as the host edited them)
        ROOM_SET = 9,       // v6, host: arg = 1 resume / 0 restart the room's paused set
        ROOM_RULESET = 10,  // v6, host: code = a ruleset code (6 letters), empty: P+'s default
        ROOM_BEST_OF = 11,  // v6, host: arg = the set's length, 0 (no set) / 3 / 5 / 7 (the room's
                            // rules become Custom); not while a set is on
        ROOM_STAGES = 12,   // v7, host: RoomStagesRequest (the STAGE SWITCH); not while a set is on
        ROOM_SIT_OUT = 13,  // v8, SIT OUT: arg = in-game port 0-3, arg2 = 1 sits out / 0 plays (the
                            // player themselves; the host anyone)
        ROOM_FORMAT = 14,   // v9, host: RoomFormatRequest (the rules menu's MATCH SETUP page); not
                            // while a set is on
    };

    // CMD_ROOM request payload.
    struct RoomRequest {
        u8 op;            // RoomOp
        u8 arg;
        u8 arg2;
        u8 _pad;
        u16 code[CODE_LEN];   // ROOM_JOIN: ASCII or full-width UTF-16, NUL-terminated
        u16 _pad2;
    };                    // 0x18

    enum RoomPhase { RP_NONE = 0, RP_JOINING = 1, RP_IN = 2 };

    // CMD_ROOM response payload (cmd CMD_ROOM, status 0), for every op.
    struct RoomStatus {
        u8 phase;         // RoomPhase
        u8 error;         // 1: `text` is an error (red)
        u8 localPort;     // as Local.localPort
        u8 _pad;
        u32 serial;       // changes whenever text, error or the room changes
        u16 text[64];     // the status line, NUL-terminated ("" = the game's own)
    };                    // 0x88

    // Local.screen (game -> Dolphin): where the game is; busy (4-7) refuses a launcher join.
    enum Screen {
        SCREEN_UNKNOWN = 0,
        SCREEN_MENUS = 1,         // menus the room CSS can be reached from
        SCREEN_ONLINE_CSS = 2,    // an online CSS, not searching
        SCREEN_ROOM = 3,          // the room CSS
        SCREEN_ONLINE_BUSY = 4,   // an online CSS searching, connecting or connected (a set)
        SCREEN_MATCH = 5,         // any match
        SCREEN_OFFLINE = 6,       // single-player, offline Versus
        SCREEN_OTHER = 7,
    };

    // SessionPlayer.roomSlot bits and Session.roomFlags.
    // SLOT_SITTING_OUT: the room's games start without this player (the panel's SIT OUT, or outside
    // a set that is on). A taken slot that is not SLOT_READY may still have a roomChar: the coin
    // placed on that player's CSS, shown before they ready.
    // SLOT_WATCHING (2026-10-19): the player watches the room's game from the room CSS; the next
    // game does not wait for them.
    // SLOT_PAIR_ROOM (2026-11-03): a 2v2 party's player whose game plays the pair room
    // (docs/design/2v2.md, "The pair room"): the partner waits for it on the CSS, not in the room.
    enum RoomSlotBits { SLOT_OPEN = 1, SLOT_TAKEN = 2, SLOT_READY = 4, SLOT_HOST = 8, SLOT_IN_GAME = 0x10,
                        SLOT_SITTING_OUT = 0x20, SLOT_WATCHING = 0x40, SLOT_PAIR_ROOM = 0x80 };
    // RF_WATCH (2026-10-19): SESSION holds the room's game this player is not in, to watch (Dolphin
    // plays it as a live replay): the room CSS leaves for its match once SS_MATCH_READY, as for
    // the room's own game, and comes back after it.
    // RF_TEAM_COLORS (2026-10-21): with RF_TEAMS, every player in their team's costume (P+'s plain
    // team battle); without it P+'s rainbow team battle (any costume, a team glow in the match).
    // RF_TWOS (2026-11-02, docs/design/2v2.md): the room is the player's 2v2 party (two slots, no
    // settings); RS_SEARCHING: everyone in it is ready and it searches the 2v2 queue.
    // RF_FRIENDS (2026-11-14, docs/design/friends.md): without RF_PUBLIC, friends only (listed in
    // the launcher to the friends of the room's players). With RF_PUBLIC (2026-12-17, rooms.md
    // §1.5): invite only, never listed, joinable only through a launcher invite (no code shown).
    // RF_RANDOM_TEAMS (2026-11-30): with RF_TEAMS, RANDOM: P+'s random teams, the teams dealt by mm
    // (when the host picks it and after each game); as its rainbow team battle, or with
    // RF_TEAM_COLORS (2026-12-01) in the teams' costumes.
    enum RoomFlags {
        RF_IN = 1, RF_PUBLIC = 2, RF_TEAMS = 4, RF_WATCH = 8, RF_TEAM_COLORS = 0x10, RF_TWOS = 0x20, RF_FRIENDS = 0x40,
        RF_RANDOM_TEAMS = 0x80
    };
    enum RoomStatusKind { RS_WAITING = 0, RS_STARTING = 1, RS_IN_GAME = 2, RS_SEARCHING = 3 };
    // Session.teams: 0 a free-for-all; a team battle: TEAMS_LEGACY recorded before 2026-10-21 (the
    // players' own costumes, no glow), TEAMS_RAINBOW P+'s rainbow team battle (the players' own
    // costumes, gmSelCharData+0x33 = 2: P+'s Teams.asm gives each fighter its team's glow),
    // TEAMS_COLORS its plain one (every player in their team's costume, no glow).
    enum TeamsKind { TEAMS_NONE = 0, TEAMS_LEGACY = 1, TEAMS_RAINBOW = 2, TEAMS_COLORS = 3 };
    enum RoomMode { RM_1V1 = 0, RM_FFA = 1, RM_TEAMS = 2 };

    const int REQ_SLOTS = 4;
    const int REQ_PAYLOAD = 0x78;
    const int RESP_PAYLOAD = 0x1F8;

    struct Request {
        u32 seq;          // 1, 2, 3... (0 = empty slot)
        u8 cmd;
        u8 _pad[3];
        u8 payload[REQ_PAYLOAD];
    };                    // 0x80

    struct Response {
        u32 seq;          // seq of the request this answers (0 = none yet)
        u8 cmd;           // payload type (e.g. GET_MATCH_STATE for a FIND_OPPONENT answer)
        u8 status;        // 0 ok, else error
        u8 _pad[2];
        u8 payload[RESP_PAYLOAD];
    };                    // 0x200

    struct Mailbox {
        u32 reqWrite;     // game: number of requests posted (slot = (n-1) % REQ_SLOTS)
        u32 reqRead;      // Dolphin: number of requests consumed
        u32 respCount;    // Dolphin: incremented after each response is fully written
        u32 respSeen;     // game: last respCount it acted on
        Request req[REQ_SLOTS];
        Response resp;
    };

    // ---- Port values (design 5.1, "port values"; Orca's NameTags.h) ----

    // A player's name tag and its controls, as P+ keeps them in the save's tag records
    // (g_GameGlobal+0x28 -> records, tag i at +0xE0 + i * 0x124: name u16[5] at +0x00, rumble at
    // +0x0C, the controls layout at +0x14..+0x40: GameCube 12 bytes (L, R, Z, D-pad up, side, down,
    // A, B, C-stick, Y, X, then flags: tap jump 0x80), Wii Remote 8, with Nunchuk 12, Classic 13).
    // Each player's own values travel with their lock-in; the match applies each port's layout on
    // both machines (online_match.cpp, the ipPadConfig hook), so everyone keeps their own buttons.
    const int LAYOUT_SIZE = 0x2D;
    enum PortValueFlags {
        PV_TAG = 1,       // the values are a tag's (else: the game's defaults)
        // Locked in on a CSS that shows a player without a slot colour pick in red (any but a
        // room's, whose panels show each slot's own colour). When every player has it, those
        // without a pick get red first in the match too (online_match.cpp slotColours). Still v15:
        // an older Dolphin clears it, and the match is then coloured as before on every machine.
        PV_SHOWN_RED = 2
    };

    // The most stocks a pick on the STOCKS box can say (stock control; Dolphin's PeerData
    // MAX_PICKED_STOCKS, the server's rules.rs).
    const u8 MAX_PICKED_STOCKS = 99;

    struct PortValues {
        u8 flags;         // PortValueFlags
        u8 rumble;        // the tag's rumble byte (local only: this machine's own player, hkPlayerRumble)
        u16 tag[TAG_CHARS];          // the tag's name (UTF-16, as the save keeps it)
        u8 layout[LAYOUT_SIZE];      // the tag's controls layout
        // The stock count picked on the panel's STOCKS box under the rules' stock control (P+'s
        // handicap list: 1 = 10%), 0 none (the rules' stocks); still v8, this was padding.
        u8 stocks;        // 0x39
        // P+'s slot colour (its Code Menu's PlayerSlotColorChangers, online_menu.cpp) + 1: the
        // colour the player picked with L / R on the CSS's player box (0-12); 0 none (the port's
        // own). The match gives the player's port that colour on every machine. Still v8, this
        // was padding.
        u8 slotColour;    // 0x3A
        // PV_WII when the player locked in with a Wii Remote (alone, with a Nunchuk or with a
        // Classic Controller), set by Dolphin from lockPad: every machine's match gives their
        // port that controller (controller number port + 5, the Wii Remote pads), so the game
        // reads their input from it with their tag's Wii layouts. Still v8, this was padding.
        u8 controller;    // 0x3B
    };                    // 0x3C
    const u8 PV_WII = 0x01;
    const u8 SLOT_COLOURS = 13;   // P+'s slot colours 0-12 (PortValues.slotColour 1-13)

    // v9 (docs/design/special-rules.md): a player's picks for P+'s special modes, written with the
    // lock-in (LOCAL.ownExtra) and carried into every machine's SESSION (Session.extra) as the port
    // values are. All zero for any other game. Dolphin checks a peer's (PeerData::SanitizePortExtra).
    // ROSTER_MAX: P+'s own, its CSS appends to its table until the next entry would reach +0x99
    // (AllStarVs.asm), 50 characters. PortExtra has the first ROSTER_BASE (v9), RosterMore the
    // rest (v13; bug #351: until then 16 went online, and a 42-stock All-Star of the whole cast
    // came back to the first character after the 16th).
    const int ROSTER_MAX = 50;
    const int ROSTER_BASE = 16;
    const u16 MAX_PICKED_HP = 999;
    // A roster entry: P+'s All-Star table's 3 bytes as its CSS writes them (AllStarVs.asm, each
    // placed coin; X / Y rewrite the last), which its match setup puts into the player's +0x00,
    // +0x05 and +0x06, and the CSS id its CSS twin keeps.
    struct RosterEntry {
        u8 charKind;      // gmCharacterKind
        u8 colour;        // P+'s colour number for the costume (0-0x1F), or 0x3D AltZ / 0x3E AltR
        u8 costume;       // the CSS's costume (its player area +0x1BC, 0-0x1F)
        u8 css;           // the CSS id
    };
    struct PortExtra {
        u16 hp;           // a stamina match: the HP picked on the panel's STAMINA box, 0 none (150)
        u8 rosterCount;   // All-Star: the characters picked, in order (each placed coin adds one)
        u8 _pad[5];
        RosterEntry roster[ROSTER_BASE];
    };                    // 0x48
    // v13: a roster's entries ROSTER_BASE to ROSTER_MAX - 1, beside its PortExtra (rosterCount
    // counts them too).
    struct RosterMore {
        RosterEntry roster[ROSTER_MAX - ROSTER_BASE];
    };                    // 0x88
    // A player's picks whole: what the CSS makes and the lock-in writes.
    struct Picks {
        PortExtra ex;
        RosterMore more;
        RosterEntry& entry(int k) { return k < ROSTER_BASE ? ex.roster[k] : more.roster[k - ROSTER_BASE]; }
    };

    // ---- LOCAL ----

    // v10: a player's cursor on an online stage select (Ranked's strikes, a room's set steps, a room
    // where anyone picks). x, y: the cursor's position (sel_stage's cursor MuObject +0x3C / +0x40)
    // in 1/64 units; page: P+'s page shown (0x80496000). Peers' come from their machines: checked
    // by Dolphin (page < SSS_PAGES, inside SSS_CURSOR_RANGE) and again by the game. turns: the
    // page turns this player's stage select made (wrapping): where anyone picks, every stage
    // select shows the page of the player with the most (sss_cursors.cpp pageToFollow).
    enum SssCursorState { CURSOR_NONE = 0, CURSOR_ON = 1 };
    struct SssCursor {
        u8 state;         // SssCursorState
        u8 page;
        u8 turns;
        u8 _pad;
        s16 x;
        s16 y;
    };                    // 0x08
    const int SSS_PAGES = 8;
    const s16 SSS_CURSOR_RANGE = 64 * 64;   // |x|, |y| at most (64 units)
    const int SESSION_PLAYERS_LOCAL = 4;

    // LockIn.stagePick of the player who picks the next stage (Direct's loser): locked in with
    // the character, the stage select comes once every player is locked in, and the setup waits
    // for its pick (Dolphin's GameplaySession STAGE_PENDING).
    const u16 STAGE_PENDING = 0xFFFE;

    // The player's lock-in on the online CSS (game -> Dolphin). Slippi's
    // MSRB_IS_LOCAL_PLAYER_READY plus its SET_MATCH_SELECTIONS payload.
    struct LockIn {
        u32 seq;          // game: bumped on every change (0 = never written)
        u8 ready;         // 1 = locked in for `game`
        u8 cssChar;       // the coin's CSS id (0x29: RANDOM, charKind drawn from it)
        u8 charKind;      // gmCharacterKind (random resolved)
        u8 costume;       // colour number (0-0x1F), | COSTUME_ALT_Z / COSTUME_ALT_R
        u16 stagePick;    // stage kind picked on the stage select (Direct loser), 0xFFFF none,
                          // STAGE_PENDING: the loser locked in, its stage select still to come
        u8 asl;           // P+ alternate-stage buttons held for that pick (or ASL_SECRET); the
                          // buttons above them in Local.lockAslHigh
        u8 game;          // game number (1-based) this lock-in is for
    };                    // 0x0C

    // The asl byte (lock-in, SESSION, a set's pick, replays) is the GameCube buttons held on the
    // pick (L 0x40, R 0x20, Z 0x10, the D-pad below), which never have 0x80. With ASL_SECRET it is
    // an entry of P+'s secret stage lists instead (stage_legal.cpp, bug report #338): ASL_SECRET_L
    // for the stage's L list, else its R list, and the entry's index below. P+'s stage loader takes
    // them as 0x8000 + index (L) and 0x4000 + index (R) at 0x800B9EA2 (aslButtons). Dolphin carries
    // the byte as it is.
    // v15: the buttons above the byte go with it as a second byte, aslHigh (A 0x01, B 0x02, X 0x04,
    // Y 0x08, START 0x10: the buttons' bits 8-12; 0 with ASL_SECRET). REX's, REX Raturdays' and
    // Cobalt's stage files have alternates on X and Y (Battlefield_X, Smashville_XL, Kongo_Jungle_Y)
    // and REX's on START; P+'s have none, and its loader (Net-StageFiles.asm) takes the entry that
    // shares the most bits with the buttons, so a bit no entry has changes nothing there.
    // In the code the two travel as one u16, the asl byte low, aslHigh above (aslWord).
    const u8 ASL_SECRET = 0x80, ASL_SECRET_L = 0x40, ASL_SECRET_INDEX = 0x3F;
    const u8 ASL_HIGH = 0x1F;
    inline u16 aslWord(u8 asl, u8 high)
    {
        return (asl & ASL_SECRET) ? asl : (u16)(((high & ASL_HIGH) << 8) | asl);
    }
    inline u16 aslButtons(u16 asl)
    {
        if (!(asl & ASL_SECRET)) return (u16)(asl & ((ASL_HIGH << 8) | 0x7F));
        return (u16)(((asl & ASL_SECRET_L) ? 0x8000 : 0x4000) + (asl & ASL_SECRET_INDEX));
    }

    enum LocalState { LS_NONE = 0, LS_CONNECTING = 1, LS_CONNECTED = 2, LS_IN_MATCH = 3 };

    const int CSS_PADS = 8;   // four GameCube ports, then four Wii Remotes
    struct CssPick {
        u8 present;           // 1 for a placed coin, including Mario (CSS id 0)
        u8 css;
        u8 costume;           // the CSS colour number and COSTUME_ALT_Z / _R
        u8 slotColour;        // as PortValues: 0 for the slot's default, otherwise colour + 1
    };

    struct Local {
        u32 seq;          // Dolphin: bumped after each update
        u8 state;         // LocalState
        u8 localPort;     // in-game port of this player (0 = P1), 0xFF none
        u8 remoteReady;   // the opponent is locked in for the next game
        u8 disconnected;  // the opponent left or went silent (Slippi ONLINE_INPUTS result 3)
        u16 peerName[NAME_LEN];
        LockIn lockIn;    // written by the game
        u8 lockTeam;      // written by the game with the lock-in: the player's team colour
                          // (TEAM_RED..TEAM_GREEN) for a team battle, TEAM_NONE none
        u8 lockPad;       // game: the controller whose START locked in, with the lock-in (its
                          // seq covers it): its pad, GameCube ports 0-3, Wii Remotes 4-7; the
                          // match reads that controller
        u8 screen;        // game: Screen, every frame (rooms: launcher joins, game-status.json)
        u8 roomJoin;      // Dolphin: bumped when it accepted a launcher join and sent it: go to
                          // the room CSS
        u8 room;          // Dolphin: RoomPhase
        // The launcher's Direct invite (docs/rooms-game-interface.md, still v5: these were
        // reserved): Dolphin bumps directJoin when it accepted one (and left any room); the game
        // then goes to the Direct CSS with the other player's code, directPrefix (2-4 ASCII
        // letters, upper case, NUL-padded) + '#' + directNumber (1-9999), and searches it on
        // START without the keypad. A zero prefix: a plain Direct CSS, or with directNumber 1 / 2
        // the launcher's Play unranked / Play ranked: the Unranked / Ranked CSS.
        // v8: directNumber 3 with a zero prefix: play the replay in SESSION (the playback Dolphin,
        // docs/design/replays.md section 6): its mode's CSS, then its match at once.
        u8 directJoin;
        char directPrefix[4];
        u16 directNumber;
        PortValues own;   // written by the game with the lock-in (its seq covers both)
        u8 hudDisconnected;  // game: 1 once it draws DISCONNECTED in the match (Dolphin's OSD
                             // stands in only when the game does not); 0 at each match setup
        u8 desynced;      // Dolphin: the session ended the match because the two machines'
                          // game states differ, until the match scene is left; 2: and that
                          // cancelled the set (Ranked's third desync: "Game cancelled")
        u8 roomCreate;    // Dolphin: bumped when it accepted a launcher create (still v5, was
                          // reserved) and sent room-create itself (after leaving any room): go to
                          // the room CSS as WITH FRIENDS > Create Room, without a ROOM_CREATE
        u8 quitLeft;      // Dolphin: 1 = this player left a 3-4 player match with the pause
                          // screen's quit (Session.quitPorts) and the session ended for this
                          // machine only; the game ends its match (no DISCONNECTED). Until the
                          // next match starts
        PortExtra ownExtra;   // v9, game: the player's special-mode picks, written with the
                              // lock-in (its seq covers them)
        // v10 (docs/game-code.md §11, the stage select's cursors): in LOCAL, out of the rolled-back
        // state, since each machine has the others' and not its own.
        SssCursor ownCursor;  // game, every frame: this player's cursor on an online stage select
        SssCursor cursors[SESSION_PLAYERS_LOCAL];   // Dolphin: the other players' (by in-game
                                                    // port; this player's own and absent ones 0)
        // v11: Dolphin, every frame: 1 = potato mode (the launcher's setting, [Online] PotatoMode):
        // matches draw less (potato.cpp). Per machine, so in LOCAL: it changes only what this
        // machine draws, never the game state the machines compare.
        u8 potato;
        // Dolphin (still v11, this was padding): a 2v2 session between games (docs/design/2v2.md),
        // the seconds left to ready up for the next game (0: none running) and the ports (bits) locked
        // in for it, this player's included; 0 outside one.
        u8 readySeconds;
        u8 readyPorts;
        // Dolphin (still v13, this was padding), every frame: the launcher's Gecko Codes that are
        // on (CODE_* bits; docs/game-code.md, Gecko Codes). Each changes only what this machine
        // draws, never the game state the machines compare.
        u8 codes;
        // v12: Dolphin, every frame: the shape this machine shows the picture at, width / height
        // (2.333 a 21:9 window, 1.333 a 4:3 one; 0: as the game draws it). The game draws for
        // that shape (local_aspect.cpp): only what this machine draws changes, the cameras the
        // match is played with stay the 16:9 ones on every machine.
        f32 aspect;
        RosterMore ownMore;   // v13, game: the rest of ownExtra's roster, written with the lock-in
        CssPick cssPicks[CSS_PADS];   // v14: seeded by the core on boot, updated by local human panels
        // v15, game, with the lock-in (its seq covers it): the alternate stage's buttons above
        // lockIn.asl (ASL_HIGH; aslWord).
        u8 lockAslHigh;
        // Dolphin (still v15, this was padding), every frame: 1 = `aspect` is Options > Screen >
        // Standard's picture. A match is then drawn as Brawl's own 4:3 looks (local_aspect.cpp).
        u8 standard;
        // Both still v15 (they were padding), the results screen after an online match (docs/game-code.md,
        // Results screen). Game: 1 from the match's end until the CSS is back, while this player is on it
        // (CODE_RESULTS_SCREEN); Dolphin tells the others. Dolphin, every frame: the other players
        // (bits: in-game ports, a room's slots) who are on theirs; the CSS says so.
        u8 results;
        u8 resultsPorts;
    };                    // 0x1A4


    // ---- SESSION ----

    const int SESSION_PLAYERS = 4;   // by in-game port; 2 to 4 present, gaps allowed (P1, P3)

    // Team colours (Brawl's team battle: gmPlayerInitData+0x0B; Slippi's order).
    enum Team { TEAM_RED = 0, TEAM_BLUE = 1, TEAM_GREEN = 2, TEAM_COUNT = 3, TEAM_NONE = 0xFF };

    // P+'s "Hold Z for AltZ / R (C on a Nunchuk) for AltR" (LegacyTE/AltCostume.asm), carried in a
    // costume byte (LockIn, SessionPlayer costume and roomCostume) above the colour number, which
    // the CSS keeps under 0x20: the buttons held on the START that locked in. The match setup
    // turns them into P+'s per-slot alt word (online_match.cpp setupMatch). Not both.
    const u8 COSTUME_ALT_Z = 0x40;
    const u8 COSTUME_ALT_R = 0x80;
    const u8 COSTUME_ALTS = COSTUME_ALT_Z | COSTUME_ALT_R;
    const u8 COSTUME_COLOUR = 0x1F;
    // Dolphin, in what the game shows of a player (GameStep pv, SessionPlayer roomCostume; never
    // in a lock-in): locked in on RANDOM. Its character is drawn at lock-in (OnlineMenu's
    // resolveCss) and that player sees only RANDOM until the match, so everyone is shown RANDOM.
    const u8 COSTUME_RANDOM = 0x20;

    struct SessionPlayer {
        u8 present;
        u8 charKind;      // gmCharacterKind
        u8 costume;       // colour number, | COSTUME_ALT_Z / COSTUME_ALT_R
        u8 team;          // Team in a team battle (Session.teams), TEAM_NONE in a free-for-all
        u16 name[NAME_LEN];
        u16 code[CODE_LEN];
        u8 picksStage;    // Dolphin: 1 = this player picks the next game's stage on the stage
                          // select (the last game's loser; both after a 1v1 draw)
        u8 out;           // game, every frame of a match: the order in which this port was
                          // eliminated (1 = first out; ports out on the same frame share it),
                          // 0 = still in. Dolphin reads it at the game's end for the placings.
        // Rooms (Dolphin, while in a room and no match runs): the room's view of this slot.
        // Direct, until the next game is set up: only SLOT_READY, roomChar and roomCostume of the
        // players locked in for it (the stage select's player strip, OnlineMatch::sssRecords).
        u8 roomSlot;      // RoomSlotBits
        u8 roomTeam;      // the player's colour (TEAM_*), TEAM_NONE empty
        u8 roomChar;      // gmCharacterKind of the player's lock-in while SLOT_READY, else 0xFF
        u8 roomCostume;   // its costume, | COSTUME_RANDOM
        // Dolphin, with Session.restore (a desynced game played again; still v8, these were
        // padding): the player's stocks (0 = out of the game) and damage at the last frame every
        // machine agreed on.
        u8 restoreStocks; // 0x3C
        // Rooms (Dolphin, as roomChar): the stock count the player picked on their panel (stock
        // control), shown once they are ready; 0 none (still v8, this was padding).
        u8 roomStocks;    // 0x3D
        // Rooms (Dolphin): the games the player won in the room since they joined it, set games
        // too, up to 255: their win stars (bug report #196; still v14, this was padding).
        u8 roomWins;      // 0x3E
        u8 _pad2;
        PortValues pv;    // the player's name tag and controls (from their lock-in)
        float restoreDamage;   // 0x7C
    };                    // 0x80

    enum SessionState { SS_NONE = 0, SS_LOBBY = 1, SS_MATCH_READY = 2 };

    // The match's rules (Dolphin, with the rest of SESSION: the server's get-ticket-resp `rules`,
    // checked by Dolphin's Online/MatchRules). OnlineMenu::applyRules puts them into the match;
    // without them (valid 0: an older server) it plays P+'s competitive set.
    enum RuleStyle { STYLE_TIME = 0, STYLE_STOCK = 1, STYLE_COIN = 2 };   // gmSetRule::m_rule
    struct Rules {
        u8 valid;         // 1: the session's rules
        u8 style;         // RuleStyle
        u8 stocks;        // 1-99
        u8 timeMinutes;   // MORE RULES' time limit, every style (stock: 0 none)
        u8 damageRatio;   // times 10 (5-20)
        u8 teamAttack;
        u8 pause;         // 1 NORMAL, 0 HOLD (P+: START held 50 frames)
        u8 itemFrequency; // 0 none .. 3 high
        u8 itemSwitch[8]; // the ITEM SWITCH screen's switches (the menu record's +0x818)
        u8 hazards;       // 1 on: every stage but hazardStages'
        u8 autoLCancel;   // MORE RULES' AUTO L-CANCEL (set rule +0xB)
        u8 inputAssist;   // MORE RULES' INPUT ASSIST (set rule +0xC, P+'s 3-frame buffer)
        // RULES' STOCK CONTROL (set rule +5 = 2): each player's own stock count (their port
        // values' `stocks`), in stock matches; still v8, this was reserved.
        u8 stockControl;  // +0x13
        // Dolphin, with Session.restore: the restarted game's time limit in frames (0: the rules'
        // own; the match timer left at the agreed frame, at least 1).
        u32 restoreFrames;     // +0x14
        // The stages (srStageKind) whose hazards are the other way from `hazards`, 0 after the
        // last (2026-10-26, still v8: these were reserved, 0 from an older Dolphin).
        u8 hazardStages[8];    // +0x18
    };                    // 0x20

    static const int MAX_HAZARD_STAGES = 8;
    // Whether stage `kind` plays with its hazards.
    inline bool hazardsOn(const Rules& ru, int kind)
    {
        bool listed = false;
        for (int i = 0; i < MAX_HAZARD_STAGES && ru.hazardStages[i]; i++) {
            if (ru.hazardStages[i] == kind) listed = true;
        }
        return (ru.hazards != 0) != listed;
    }

    // CMD_RULESETS response payload (v6): the player's recent and own published rulesets, for the
    // room's Ruleset line (Dolphin asks mm again when its list is older than 5 s).
    enum ListState { LIST_NONE = 0, LIST_LOADING = 1, LIST_READY = 2, LIST_FAILED = 3 };
    struct RulesetListEntry {
        char code[8];     // 6 letters, NUL padded
        char name[24];    // UTF-8 (printable ASCII and kana), NUL ended
    };
    struct RulesetList {
        u8 state;         // ListState
        u8 count;
        u16 serial;       // changes with every new list
        RulesetListEntry entries[15];
    };                    // 0x1E4

    // CMD_ROOM payload for ROOM_RULES (v6): the room's rules as the host left P+'s rules menu,
    // in SESSION's layout (`valid` 1). Dolphin checks every value and sends room-rules.
    // On the room CSS (Dolphin, from room-state; docs/design/room-rules.md): what the room plays and
    // its set, for the room CSS to show (the ruleset's name, the score) and the host's set controls.
    // CHOICE_LOSER_PICKS: any stage, alternate layouts too (the room's stages only feed random
    // stages); CHOICE_LOSER_PICKS_LIST (v7): only the room's stages, on their normal layout.
    // CHOICE_ANYONE_PICKS (v10): every player picks at once on the stage select, game 1 too; the
    // first pick the game's host sees plays (Dolphin's MaybeDecideSetup).
    enum StageChoice { CHOICE_LOSER_PICKS = 0, CHOICE_STRIKE = 1, CHOICE_RANDOM = 2, CHOICE_LOSER_PICKS_LIST = 3,
                       CHOICE_ANYONE_PICKS = 4 };
    enum SetFlags { SET_PAUSED = 1, SET_CAN_RESUME = 2, SET_FINISHED = 4 };
    struct RoomPlay {
        u8 valid;         // 1: in a room
        u8 bestOf;        // the ruleset's: 0 no set, 3 / 5 / 7
        u8 stageChoice;   // StageChoice (no set)
        u8 custom;        // 1: custom rules (edited by the host)
        char code[8];     // the published ruleset's code (6 letters), NUL padded; "" none
        char name[32];    // its name ("P+ default", "Custom", ...), UTF-8, NUL ended
        u8 setOn;         // 1: the room has a set (on, paused or finished)
        u8 setGame;       // the set's game being played or next
        u8 score[2];      // wins by side (side 0: the lower slot)
        u8 sides[2];      // each side's in-game port
        u8 setFlags;      // SetFlags
        u8 sideSlots[2];  // each side's room slots (bit s = slot s), 0 without a set
        u8 winner;        // the winning side (0 / 1) once the set is finished, else 0xFF
        // v10, Dolphin, outside a room too: 1 = every player picks every game's stage at once, the
        // first pick played (Direct; a room says it with stageChoice CHOICE_ANYONE_PICKS). With
        // it, RoomStages' starters are the match's stages (START's random draws from them).
        u8 anyonePicks;   // +0x36
        // Game, every frame of a match (rolled back with it, cleared at its setup; still v11, this
        // was reserved): ports (bits) taken out of the match while they still had stocks (a
        // dropped player's or a quit's removal, tickPlayers). A 2v2 leaver who was out of stocks
        // already gets their team's result (docs/design/2v2.md); Dolphin reads it at the game's end.
        u8 leftWithStocks;   // +0x37
        u8 _reserved[8];
    };                    // 0x40

    // v7, in a room (Dolphin, from room-state; all zero outside one or from an older mm): the
    // ruleset's stages as bit masks over stage ids 0-255, id k at byte k / 8, mask 1 << k % 8.
    struct RoomStages {
        u8 starters[32];
        u8 counterpicks[32];
    };                    // 0x40

    inline bool stageBit(const u8* mask, int id) { return id >= 0 && id < 256 && (mask[id >> 3] >> (id & 7)) & 1; }

    // CMD_ROOM payload for ROOM_STAGES (v7): the room's stages as the host left the STAGE SWITCH
    // (RoomStages' masks; a stage on both lists is a starter) and the loser's choice
    // (CHOICE_LOSER_PICKS / CHOICE_LOSER_PICKS_LIST, 0xFF as it is).
    struct RoomStagesRequest {
        u8 op;            // ROOM_STAGES
        u8 choice;
        u8 _pad[2];
        RoomStages stages;
    };                    // 0x44

    struct RoomRulesRequest {
        u8 op;            // ROOM_RULES
        u8 _pad[3];
        Rules rules;
        // v9: the Special Versus rows (the set rule's +0x18..+0x1F, each 0-2) and the stamina type
        // (1-5), SpecialRules' first bytes.
        u8 special[8];
        u8 staminaType;
        // Brawl's score display and damage gauge (Special.scoreDisplay, hideDamage; 0 from a
        // plugin without them, as post zeroes the rest of the request).
        u8 scoreDisplay;  // +0x2D
        u8 hideDamage;
        // The MK stage clause (Special.mkClause; 0 from a plugin without it).
        u8 mkClause;      // +0x2F
    };                    // 0x30

    // CMD_ROOM payload for ROOM_FORMAT (v9): the MATCH SETUP page (the room's ruleset's stage
    // choice, bans, DSR, alternate stages and strike pattern).
    const int MAX_STRIKE_TURNS = 16;
    struct RoomFormatRequest {
        u8 op;            // ROOM_FORMAT
        u8 choice;        // StageChoice
        u8 bans;          // 0-3 (a set)
        u8 dsr;
        u8 alternates;    // alternate stages
        u8 strikeCount;   // turns, 0-MAX_STRIKE_TURNS
        u8 _pad[2];
        u8 strikes[MAX_STRIKE_TURNS];   // stages struck each turn, 1-255
    };                    // 0x18

    // Why the next game cannot be set up (Session.setupError; the CSS shows the text).
    enum SetupError {
        SE_NONE = 0,
        SE_SAME_TEAM = 1,   // "Pick different teams": a team battle with everyone on one colour
        SE_NO_TEAM = 2,     // "Pick a team": a team battle and a player without a colour
    };

    // v9 (docs/design/special-rules.md): P+'s Special Versus box as the session's rules have it,
    // and on the room CSS what the rules menu's MATCH SETUP page and the panels show.
    enum SpecialRow { SR_STAMINA = 0, SR_SIZE, SR_ATTACK, SR_BODY, SR_STATUS, SR_GRAVITY, SR_SPEED, SR_OTHER };
    const u8 SPECIAL_ROWS = 8;
    struct Special {
        u8 rows[8];       // the set rule's +0x18..+0x1F: 0 off, 1 the box's left value, 2 its right
        u8 staminaType;   // P+'s STAMINA TYPE 1-5 (with rows[SR_STAMINA] 2), 0 / 1 otherwise
        // Rooms: the room's ruleset (MATCH SETUP).
        u8 bans;
        u8 dsr;
        u8 strikeCount;   // 0: none (or a pattern longer than MAX_STRIKE_TURNS)
        u8 strikes[MAX_STRIKE_TURNS];
        u16 roomHp[SESSION_PLAYERS];   // rooms: a ready member's picked HP (a stamina match), 0 none
        u8 alternates;    // rooms: the ruleset plays alternate stages
        // Session.asl's buttons above its byte (ASL_HIGH; aslWord), v15 (this was reserved; a core
        // without it leaves 0). Here, not by the byte: SESSION had no room left there.
        u8 aslHigh;
        // Brawl's MORE RULES SCORE DISPLAY (1 on) and DAMAGE GAUGE (1 OFF) from the rules, where
        // the build has them in place of P+'s auto L-cancel and input assist (vBrawl, Combo Mode;
        // Build::lCancelRules). Still v15: these were reserved, 0 from a core without them.
        u8 scoreDisplay;  // +0x26
        u8 hideDamage;    // +0x27
        // The rules' MK stage clause (1 on; vBrawl's, in its DAMAGE GAUGE line: layout mkClause).
        // Still v15: reserved before, 0 from a core without it.
        u8 mkClause;      // +0x28
        // The rules' ledge grab limit (0 off; Dolphin's gameplay session reads it at a time-out).
        // Still v15: reserved before, 0 from a core without it.
        u8 ledgeGrabLimit;   // +0x29
        // 1: Lucario's 999% taunt is off in this match (Brawl Minus; final_smash.cpp). Still v15:
        // reserved before, 0 from a core without it, from a server that leaves it on, and when a player
        // of the match has an older build.
        u8 noMaxAura;     // +0x2A
        u8 standardCamera;   // +0x2B, MODE_OFFLINE: the match was framed for a 4:3 screen
        u8 _reserved[0x14];
    };                    // 0x40

    struct Session {
        u32 seq;          // Dolphin: bumped after each update
        u8 state;         // SessionState
        u8 mode;          // Mode of the search that made the session
        u8 game;          // the next game (1-based); its setup once state == SS_MATCH_READY
        u8 lastWinner;    // in-game port of the last game's winner; 0xFE draw, 0xFF none
        u16 stageKind;    // stage of the next game (srStageKind)
        u8 asl;           // P+ alternate-stage buttons for it (those above: special.aslHigh)
        u8 numPlayers;    // the highest present port + 1 (ports below it may be empty)
        SessionPlayer players[SESSION_PLAYERS];   // by in-game port (P1 = the host/decider)
        // A player who dropped out of a running match: Dolphin's session writes gone[port] = 1
        // at the start of every frame from the agreed frame on (also in resimulated frames,
        // like an input; never cleared during the match). This block is part of the rolled-back
        // state, so a rollback to before that frame takes the flag back with it. At the start
        // of each frame the game removes that port's fighter (OnlineMatch::tickMatch).
        u8 gone[SESSION_PLAYERS];
        u8 teams;         // non-zero: the next game is a team battle (each player's `team`): Teams
                          // below (TEAMS_LEGACY a replay from before 2026-10-21)
        u8 setupError;    // SetupError: the setup of the next game is refused
        u8 outCount;      // game, during a match: the highest `out` given so far
        // Rooms (Dolphin, while in a room and no match runs; docs/rooms-game-interface.md).
        // `game` is then the room's next game number (lock in with it), also with state SS_NONE,
        // and players[i].name/code are the room members'.
        u8 roomFlags;     // RoomFlags
        char roomCode[4]; // ASCII, no NUL
        u8 roomHost;      // the host's in-game port, 0xFF none
        u8 roomStatus;    // RoomStatusKind
        u8 roomMode;      // RoomMode
        // A 3-4 player match (game, every frame; rolled back with the match, cleared at its
        // setup): the pause screen's quit (L+R+A+START) takes only the player who paused out of
        // the match. Bit p: port p quit. Its fighter leaves as a dropped player's does, and its
        // Dolphin leaves the session once the quit's frame is final (LOCAL.quitLeft). A quit that
        // leaves one player or team in ends the game by itself (Brawl's game set); that player
        // stays in the session until it ends: bit p of quitStays too.
        u8 quitPorts;     // 0x21B
        u8 quitStays;     // 0x21C
        // A quit that ends the match for everyone (a 1v1, or a 2v2 set; game, in the frame of the
        // quit, rolled back with the match, cleared at its setup; still v6, these were reserved):
        // quitBy = the quitter's in-game port + 1 (0 none), quitRunback = 1 when L+R+Y were held
        // with it or up to 10 frames after (P+'s salty runback, L+R+A+Y+START). Dolphin decides
        // what the quit means: Ranked a lost game, a room's set a game that did not happen (a
        // runback: played again on the same stage), Unranked, Direct and a room's game without a
        // set (3-4 players too) a runback restarts the same match.
        u8 quitBy;        // 0x21D
        u8 quitRunback;   // 0x21E
        // Dolphin: 1 = the next game plays a desynced one again (Ranked, a room's set; still v8,
        // this was reserved): a fresh game (spawn points, the countdown) with every player's
        // players[i].restoreStocks / restoreDamage and the time limit rules.restoreFrames.
        u8 restore;       // 0x21F
        Rules rules;      // 0x220 (v6)
        RoomPlay play;    // 0x240 (v6)
        RoomStages stages;// 0x280 (v7)
        Special special;  // 0x2C0 (v9)
        PortExtra extra[SESSION_PLAYERS];   // 0x300 (v9): by in-game port, each player's picks
        RosterMore more[SESSION_PLAYERS];   // 0x420 (v13): the rest of each extra's roster
    };                    // 0x640

    // The last MuMsg::printIndex calls (a ring). 16, not 32: the plugin's Syringe heap block has
    // no room for more (docs/game-code.md, heap budget).
    const int DEBUG_LOG = 16;
    struct PrintLog {
        u32 lr;           // caller of MuMsg::printIndex
        u32 msg;          // MuMsg*
        u16 window;
        s16 line;
        u32 data;         // msbin pointer
    };

    struct Debug {
        u32 frames;       // per-frame tick count (gfSceneManager::process)
        u32 printCount;   // number of MuMsg::printIndex calls seen
        u32 overrides;    // number of texts replaced
        u32 lastError;
        u32 cfg;          // feature flags, see Cfg (harness may write for experiments)
        u32 menuState;    // plugin's online-menu state machine (OnlineMenu::State)
        u32 scratch[16];
        PrintLog log[DEBUG_LOG];
        // Tests (CFG_TEST_GONE): from game frame testGoneFrame on (g_GameFrame's frame counter,
        // rolled back with the match), the ports in the bit mask testGonePorts & 0xF are set gone,
        // as Dolphin's session does for a dropped player, and (testGonePorts >> 16) frames later
        // the ports in (testGonePorts >> 8) & 0xF. With TEST_GONE_KO_ONLY they lose their last
        // stock instead (not gone), only while they have 2 or more. Written before the match only
        // (this block is rolled back with it).
        u32 testGoneFrame;
        u32 testGonePorts;
    };

    static const u32 TEST_GONE_KO_ONLY = 1 << 12;   // Debug.testGonePorts

    enum Cfg {
        CFG_TEXT = 1 << 0,        // relabel texts
        CFG_WIFI_HOOKS = 1 << 1,  // fake Nintendo WFC/Wiimmfi login (Brawlback Gen 1 NetMenu hooks)
        CFG_LOG = 1 << 2,         // log MuMsg::printIndex calls
        CFG_CSS_AUTOWIDTH = 1 << 3, // shrink the CSS status line to fit (experiment)
        CFG_SSS_LEGAL = 1 << 4,   // every stage select offers only the legal stages (debug; for Ranked strikes later)
        CFG_TEST_DISCONNECT = 1 << 5, // tests: act as if disconnected in the next scMelee frame (cleared when seen)
        CFG_TEST_RULES = 1 << 6,  // tests: the online ruleset keeps the set rule's stocks and times
                                  // (short games; both machines must have written the same)
        CFG_TEST_OPEN_RULES = 1 << 8,  // tests: open the room's rules menu on the room CSS, as
                                       // the RULES button does (cleared when seen)
        CFG_TEST_GONE = 1 << 7,   // tests: Debug.testGone* set SESSION's gone flags, and the
                                  // in-match removal and elimination order also run in a local
                                  // Versus match (a sync test)
        CFG_TEST_HOLD_ROOM_LEAVE = 1 << 9,  // tests: a search's CSS does not leave for the
                                            // waiting room by itself, so its match is set up
                                            // while the room waits for the CSS (bug report #628)
    };

    // ---- BUILD ----
    // What this build of the game can produce (build.cpp), game-written: P+, a mod of it with
    // more characters, Brawl. Dolphin lets through only these when another machine or a file names
    // a character (GameBridge / PeerData ValidCharKind); without it (seq 0, or a plugin from before
    // 2026-11-14, whose header has zeroes where buildOff is) Dolphin takes P+ v3.2's own list.
    // Named by the header's buildOff / buildSize, which were reserved: no version change, and no
    // size or offset of the other sections changed. stageKinds came later (2026-11-16, REX's
    // stage kinds reach 0x8A): Dolphin reads it only from a BUILD of 0x48 bytes or more, and
    // checks stages by its own range without it. bannedKinds (2026-12-09) is Dolphin's, at the end:
    // an older core writes none, and a core writes it only into a BUILD that has it.
    struct Build {
        u32 seq;              // bumped after each write, never 0 once written
        u8 charKinds[32];     // bit (kind & 7) of byte (kind >> 3): a gmCharacterKind the character
                              // select can lock in
        u16 slots;            // the character select's slots (MuSelchkind ids below this; up
                              // to 0x100)
        u8 _pad[2];
        u8 stageKinds[32];    // +0x28, same bits: a srStageKind on a page of the stage select
                              // (Build::stagePageCount..); all 0 when no page has one
        u32 profile;          // +0x48, Build::profile (build.h): what the build has of P+'s
                              // codes and what the contract misses (bits 8-15; 0: it plays
                              // online). Dolphin reads it from a BUILD of 0x4C bytes or more.
        u8 bannedKinds[32];   // +0x4C, Dolphin-written, same bits: what this build does not play
                              // online past Build::bannedForm's own (mm's games table,
                              // `bannedCharacters`: REX's Metal Mario); all 0 until Dolphin writes
    };                        // 0x6C

    // LAYOUT (2026-11-16): where the plugin's own things go on this build's screens (layout.h).
    // The plugin puts P+'s places there when it is loaded; for a build whose menu art is not
    // P+'s, Dolphin writes the build's own over them, on the menus, from the `layout` of mm's
    // hello-resp (the build's entry of mm's games table): only the groups the entry has (`set`
    // says which; the others stay P+'s), then `seq` (0 while Dolphin has written none). Named by the header's layoutOff /
    // layoutSize, which were reserved, and the block's last section: no version change, and no
    // size or offset of the other sections changed.
    // sssCards (2026-12-07) is at the end: a core writes it only into a LAYOUT as big as its end
    // (layoutSize), and an older core, which knows 0xD0 bytes, writes the first four groups.
    // cssText (2026-12-08) after it, likewise: a core from before it leaves P+'s there; hazards
    // (2026-12-08) after that, sssHint (2026-12-09) after those, autoLCancel (2026-12-10),
    // cardRects (2026-12-12), mkClause (2026-12-13), then finalSmashGuard (2026-12-17) last.
    enum { LAYOUT_SSS_LINE = 1, LAYOUT_CARD_PLATES = 2, LAYOUT_CSS_BAR = 4, LAYOUT_CSS_BUTTONS = 8,
           LAYOUT_SSS_CARDS = 16, LAYOUT_CSS_TEXT = 32, LAYOUT_HAZARDS = 64, LAYOUT_SSS_HINT = 128,
           LAYOUT_AUTO_L_CANCEL = 256, LAYOUT_CARD_RECTS = 512, LAYOUT_MK_CLAUSE = 1024,
           LAYOUT_FINAL_SMASH_GUARD = 2048 };
    struct Layout {
        u32 seq;
        u32 set;                  // LAYOUT_* bits
        f32 sssLine[5];           // +0x08
        f32 cardPlates[3];        // +0x1C
        f32 cssBar[14];           // +0x28
        f32 cssButtons[4][7];     // +0x60
        f32 sssCards[5];          // +0xD0
        f32 cssText[5];           // +0xE4
        f32 hazards[1];           // +0xF8
        f32 sssHint[3];           // +0xFC
        f32 autoLCancel[1];       // +0x108
        f32 cardRects[3][4];      // +0x10C
        f32 mkClause[1];          // +0x13C
        f32 finalSmashGuard[1];   // +0x140
    };                            // 0x144

    // SKINS (docs/design/skins-library.md §8): the player's own skins in the match, on their machine
    // only. Named by the header's skinsOff / skinsSize, which were reserved, and the block's last
    // section: no version change, and no size or offset of the other sections changed. A skin reaches
    // the game through P+'s Tag Based Costumes: the match setup lends the player's port a tag record
    // whose name is a marker, and P+'s loader opens Fit<Name>$<the name in hex>.pac, a file the
    // launcher put on the card (a virtual file of its overlay), or keeps the plain costume when the
    // card has none.
    //   - map (Dolphin, from the launcher's Online/skins.json): this machine's extra CSS slots, each
    //     standing in for a slot of the stock list (baseSlot). The lock-in carries baseSlot as its
    //     costume, never the extra slot. Also the slots of costumes that a skin has the place of here and
    //     that the others see as another one (baseSlot): `marker` names the skin's file then.
    //   - ownSlot (game, with the lock-in, its seq covers it): the marker's slot of the skin locked in with
    //     (an extra slot's is its own), 0 none.
    //   - offlineSlot (game, with ownSlot): the extra slot picked whose skin may not show online, 0 none. Only for
    //     Dolphin's log: the port plays baseSlot.
    //   - panels, ports (Dolphin, §8.1): another player's skin that this machine has on too. No file goes
    //     from one machine to another: a lock-in carries what its skin is known by, and Dolphin says
    //     which of this machine's skins it is. For drawing alone, as ownSlot.
    const int SKIN_MAP = 64;
    const u16 SKIN_MARK_LOCAL = 0xE001;     // name: E001, E000|slot
    // A skin that passed the launcher's online checks (the stock skeleton): shown on this player's own
    // port online. Without it the port shows the stock slot here too.
    const u8 SKIN_SHOWN_ONLINE = 1;
    const u32 SKIN_PICS_OWN = 0x80000000;   // picsWant: this | kind << 8 | the skin's CSS slot
    const u8 ROOM_CPU_RANDOM = 0xFF;   // Skins.roomCpuKind: drawn anew for each room
    const u8 ROOM_CPU_SAME = 0xFE;     // the player's own character
    struct SkinSlot {
        u8 kind;          // gmCharacterKind
        u8 slot;          // this machine's CSS slot of it (the costume number the CSS shows)
        u8 baseSlot;      // the slot of the stock list it stands in for
        u8 flags;         // SKIN_SHOWN_ONLINE
        u8 marker;        // the slot in the name of its file's marker, 0 `slot` (a Dolphin from before too)
        u8 _reserved[3];
    };                    // 8
    struct Skins {
        u32 seq;              // Dolphin: bumped after each write of the map
        u8 panels[SESSION_PLAYERS];   // +0x04 per in-game port, the pick shown on the CSS and the stage
                                      // select: 1 + this machine's CSS slot with that skin's portrait, 0 none
        u8 ports[SESSION_PLAYERS];    // +0x08 per in-game port, the match: the slot of the marker of
                                      // that skin's file, 0 none (this player's own port: ownSlot)
        u8 looks[SESSION_PLAYERS];    // +0x0C per in-game port, the match: the skin of this machine's that
                                      // the port shows here, 0 none: two ports with the same one look the
                                      // same, whatever their costumes (online_match.cpp, colour clash)
        u32 songWanted;       // +0x10 Dolphin: the song a replay's game played (songPicked, as recorded),
                              // 0 none (training_room.cpp hkPickBgm)
        u8 offlineSlot;       // +0x14
        u8 ownSlot;           // +0x15
        u8 count;             // +0x16, entries of map
        u8 _pad;
        u32 songPicked;       // +0x18 game: the song last drawn from a tracklist, by what it is in any
                              // list: a card song's file name, hashed (bit 31), else its id; 0 none
        // (These were reserved: 0, the Sandbag, from a Dolphin before them.) +0x1C Dolphin, on the menus:
        // who is in this player's waiting room (Settings > Game > Waiting Room; training_room.cpp): 0
        // the Sandbag, else 1 + a CPU's level, 0 (it stands still) to 9; and its gmCharacterKind, or
        // ROOM_CPU_*.
        u8 roomCpu;
        u8 roomCpuKind;       // +0x1D
        u8 _reserved2[2];
        SkinSlot map[SKIN_MAP];   // +0x20
        // Pictures (skins.cpp):
        u32 picsBase;         // +0x220 game: its four 64 KB picture buffers (port p's at + p * 64 KB), 0 none
        u32 picsWant[SESSION_PLAYERS];   // +0x224 game, at the match's setup: each port's skin
                                         // (SKIN_PICS_OWN | kind << 8 | its slot), 0 none
        u32 picsHave[SESSION_PLAYERS];   // +0x234 Dolphin: the key whose pictures file is in that
                                         // port's buffer, 0 none
        // The stage's clock (stage_clock.cpp). A plugin with these plays offline matches' replays.
        u32 stageTimeWanted[2];   // +0x244 Dolphin: the time (OSGetTime, 64 bits) an offline replay's stage
                                  // is told, 0 none
        u32 stageTime[2];         // +0x24C game: the time an offline match's stage was told, 0 never asked
    };                        // 0x254

    // Offsets are from the header's own address.
    struct Header {
        u32 magic;
        u16 version;
        u16 size;             // from this header to the block's end
        u16 mailboxOff, mailboxSize;
        u16 sessionOff, sessionSize;
        u16 localOff, localSize;
        u16 debugOff, debugSize;
        u16 buildOff, buildSize;   // BUILD (0 in a plugin without it); these were reserved
        u16 layoutOff, layoutSize; // LAYOUT (0 in a plugin without it); these were reserved
        u16 skinsOff, skinsSize;   // SKINS (0 in a plugin without it); these were reserved
    };                        // 0x24

    struct Block {
        Header header;        // VERSION's
        // VERSION - 1 down to OLDEST_CORE_VERSION, for the cores of EmissaryRecomp releases from
        // before this plugin (see OLDEST_CORE_VERSION).
        Header compat[VERSION - OLDEST_CORE_VERSION];
        Mailbox mailbox;
        Local local;          // must follow the mailbox (one range excluded from rollback)
        Session session;
        Debug debug;
        Build build;
        Layout layout;
        Skins skins;          // (a console's own: no Dolphin there, and its headers don't name it)
    };

    // The lock-in (LOCAL): write it and bump its sequence.
    // `ex`: the special-mode picks (LOCAL.ownExtra, v9, and ownMore, v13), NULL none.
    // `asl`: aslWord's (the byte low, aslHigh above).
    void writeLockIn(bool ready, u8 cssChar, u8 charKind, u8 costume, u16 stagePick, u16 asl, u8 game,
                     const PortValues* pv, u8 pad, const Picks* ex = NULL);
    // The lock-in as it is with another stage pick (anyone picks: the pick from the stage select).
    void setLockInStage(u16 stagePick, u16 asl);

    extern Block g_block;

    // Game side API.
    u32 post(u8 cmd, const void* payload, u32 size);    // returns seq
    void rememberCssPick(int pad, const CssPick& pick);
    const Response* pollResponse();                     // new response since last poll, or NULL
    const Response* lastResponse();

    // UTF-16 helpers.
    void asciiToU16(u16* dst, const char* src, int max);
    void u16ToAscii(char* dst, const u16* src, int max);
    // UTF-16 text (at most `units`, NUL-terminated) as UTF-8 in `size` bytes, for MuMsg::printf.
    void u16ToUtf8(char* dst, int size, const u16* src, int units);
    // A BMP character as UTF-8 at dst[*o], if it and a NUL fit in `size` (else false).
    bool putUtf8(char* dst, int* o, int size, u16 c);
    // The length of s[0..n) without a character cut off at its end.
    int utf8Fit(const char* s, int n);
    // The character at s[*i] (UTF-8, BMP), *i moved past it.
    u16 utf8Next(const char* s, int* i);
}
