// The room CSS's panels: the other players of a room on Brawl's own Wi-Fi character select
// (docs/design/rooms.md #6, #11, #15; docs/game-code.md "Rooms: the 4-panel CSS").
//
// Brawl's Wi-Fi CSS (sel_char, sqNetAnyOkiraku) builds four player areas
// (muSelCharPlayerArea, 0x448 bytes, muSelCharTask+0x44 + 4 * i). In Wi-Fi mode it builds areas
// 1-3 as network panels that are only filled in when its WFC code reports a member, so their
// models are never placed (their world matrices stay zero). But it builds every area whose player
// record (gmSelCharData+0xB8 + 0x5C * i, +0x01 state) says human at that moment as a full local
// panel (sel_char text+0x2DC0, 0x80685A34: rec+1 == 0). So before a room's CSS is built the
// plugin marks records 1-3 human (prepareRecords): four full panels, PLAYER 1-4, and only area
// 0 has a controller (area+0x1DC = -1 for the others: no hand, no coin).
//
// Then each of areas 1-3 is set to area+0 = 2. area+0 is the area's kind of player: 0 local
// (sel_char text+0x6C84 moves the character with its coin every frame, text+0x12210 runs the
// local panel), 1 remote (text+0x12210 runs Brawl's network panel from its WFC member data);
// with 2 neither runs and the panel is the plugin's, drawn with the area's own functions:
//   0x80696F60 setChar(area, css id)         the character (0x28 none), as the coin does
//   0x8069742C setCharPic(area, css, kind, costume, isTeam, team, teamSet)
//   0x8069A4DC decide(area)                  the portrait's "picked" look (coin put down)
//   0x80698A1C showTeam(area)                team colour from area+0x1C0 when task+0x5C8 is set
//   0x806977FC showStars(area, count, kind)  Brawl's win stars above the name plate (kind 1,
//                                            1-5 stars, more as a star and "x N"): the games the
//                                            player won in the room (bug report #196; until
//                                            2026-11-30 the host's one star). One star display
//                                            per panel: each call takes the area's star models
//                                            out of the group (area+0xAC) and puts back those it
//                                            shows (one star model, visibility frame = count, or
//                                            a star and up to 3 digit models); 0 shows none.
//   area+0x40C MuMsg, window 0              the name plate ("PLAYER 2" -> the player's name)
//   area+0x41C panel state object (DOL 0x800FD630..): states 0 none, 1 "Seeking..",
//            2 "Selecting Character...", 3 "Selecting Stage...", 4 "Practice Stage...",
//            5 "Bye" (then 1), 6 "Brawling..."; set with 0x800FD96C(obj, state), animated by
//            0x800FD8E0(obj) every frame (which text+0x12210 no longer does for these areas).
// The "Seeking" texture (MenSelchrWifi03, in the state model MenSelchrState0000) is drawn again
// as "Searching" with the game's font (the model's own dots follow it), and "Selecting
// Character..." (WifiInfWait05_0, CMPR) as "Choosing...".
//
// Stock control (P+'s STOCK CONTROL, the rules' stockControl; docs/game-code.md §14 "Stock
// control on the room CSS"): every panel's STOCKS box (area+0xD4, P+'s look of Brawl's handicap
// box) is shown or taken away with
//   0x80697720 showStockBox(area, on)       takes the box's model out of the area's scene group
//                                            (area+0x404) and puts it back when on
// as the CSS does itself when P+'s rules menu closes with another handicap mode (sel_char
// text+0x10874: task+0x5CC the mode it shows, 2 = stock control). The local hand's A on its box
// (hand button 0x1E) opens Brawl's picker (0%, 10%, ... which P+ reads in tenths: 10% = 1
// stock), which leaves the pick in area+0x1D0 and the box showing it; the others' boxes show
// their picks the way the picker's close does (sel_char text+0x184D4): the box's frames set to
// the count (MuObject 0x800B7900, 0x800B7798, 0x800B7A18) and area+0x1D0.
// Stamina (the room's STAMINA row 2, docs/design/special-rules.md): the box is Brawl's HP box, as
// on its Special Brawl CSS, which sets task+0x5D0 when it starts with stamina (text+0x2AC); with
// it A opens Brawl's HP list (list kind 3, P+'s 100 entries), whose pick in area+0x1D0 is the
// HP / 10 (the CSS reads a record's +0x24 / 10 into it, text+0x1C44). The HP box's model is made
// here (hpBox): the area makes its box when it is made, before the room's stamina is known.
#include <OS/OSCache.h>
#include <OS/OSError.h>
#include <gf/gf_heap_manager.h>
#include <memory.h>
#include <mu/mu_msg.h>
#include <string.h>
#include "build.h"
#include "button_art.h"
#include "labels.h"
#include "layout.h"
#include "online_menu.h"
#include "ppom.h"
#include "rules_button.h"
#include "word_buttons.h"

extern "C" {
    // Set while showTeamAt has another player number in an area: OnlineMenu's cssCharPic then
    // skips the picture that showTeam draws.
    u8 g_cssPicHold = 0;
}

namespace RoomCss {

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < MEM2_END); }

    typedef void (*StateSetFn)(u8* obj, int state);
    typedef void (*StateUpdateFn)(u8* obj);
    typedef void (*SetVisFn)(void* scnMdl, bool vis);
    typedef void (*StateColorFn)(u8* obj, int color);
    static const StateSetFn STATE_SET = (StateSetFn)0x800FD96C;
    static const StateUpdateFn STATE_UPDATE = (StateUpdateFn)0x800FD8E0;
    // The state model's colour (its CLR0 frame: 0 red, 1 blue, 2 yellow, 3 green), as the state
    // object is made with its panel's (so+4) and as showTeam sets it from area+0x1B0.
    static const StateColorFn STATE_COLOR = (StateColorFn)0x800FD878;
    static const SetVisFn SET_VIS = (SetVisFn)0x80043D20;   // nwSMSetVisibility

    // sel_char's functions at 0x8069<lo>, called with r14-r31 and the condition register put back
    // after them: a build's codes in them use saved registers as scratch, and the callers here keep
    // their own values in those.
    // - P+'s All-Star code in setChar (0x806970EC -> 0x80555CD0, the end mark 0xAC of the CSS twin
    //   table at 0x80588300 + 0x70 * player + 0x69) leaves 0xAC in r15. apply kept its panel view
    //   there, so with All-Star on it read the view at 0xAC ("Invalid read from 0x000000ac"), the
    //   panel looked changed again on every frame, and every frame's setChar / setCharPic made P+'s
    //   AsyncRSP copy the 0.9 MB portrait byte by byte: the room CSS at 45 fps after one game in
    //   All-Star (2026-10-29).
    // - Brawl Minus's name tag codes (0x8069B860-0x8069B87C, reached from showTeam, which prints the
    //   plate) leave their own values in r15 and r17-r19, where apply kept "sitting out" and the state
    //   box's colour: a player's card was a CPU's grey and their box the wrong team's (2026-12-24).
#define SEL_CHAR_FN(name, params, lo)            \
    __attribute__((naked)) static void name params \
    {                                            \
        asm volatile(                            \
            "stwu 1, -0x60(1)\n\t"               \
            "mflr 0\n\t"                         \
            "stw 0, 0x64(1)\n\t"                 \
            "mfcr 0\n\t"                         \
            "stw 0, 0xC(1)\n\t"                  \
            "stmw 14, 0x10(1)\n\t"               \
            "lis 12, 0x8069\n\t"                 \
            "ori 12, 12, " lo "\n\t"             \
            "mtctr 12\n\t"                       \
            "bctrl\n\t"                          \
            "lmw 14, 0x10(1)\n\t"                \
            "lwz 0, 0xC(1)\n\t"                  \
            "mtcrf 0xFF, 0\n\t"                  \
            "lwz 0, 0x64(1)\n\t"                 \
            "mtlr 0\n\t"                         \
            "addi 1, 1, 0x60\n\t"                \
            "blr\n\t");                          \
    }
    SEL_CHAR_FN(setChar, (u8* area, int css), "0x6F60")
    SEL_CHAR_FN(SET_CHAR_PIC, (u8* area, int css, int kind, int costume, int isTeam, int team, int teamSet), "0x742C")
    SEL_CHAR_FN(SHOW_STOCK_BOX, (u8* area, int on), "0x7720")
    SEL_CHAR_FN(SHOW_STARS, (u8* area, int count, int kind), "0x77FC")
    SEL_CHAR_FN(SHOW_TEAM, (u8* area), "0x8A1C")
    SEL_CHAR_FN(DECIDE, (u8* area), "0xA4DC")
    SEL_CHAR_FN(PICKER_CLOSE, (u8* area), "0xAED0")   // area+0x1FC: the list (picker) closed
    SEL_CHAR_FN(HAND_CLOSE, (u8* hand, int a, int b), "0xCC0C")
#undef SEL_CHAR_FN

    typedef void (*ObjFrameFn)(u8* obj, float frame);
    typedef u8* (*HandOfFn)(u8* task, int i);
    static const ObjFrameFn BOX_FRAME[3] = {(ObjFrameFn)0x800B7900, (ObjFrameFn)0x800B7798, (ObjFrameFn)0x800B7A18};
    static const HandOfFn HAND_OF = (HandOfFn)0x806862A0;        // the CSS's hand i (task+0x648 hands)
    static const u32 TASK_HANDICAP_MODE = 0x5CC, TASK_HANDS = 0x648;
    static const u32 AREA_STOCK_BOX = 0xD4, AREA_STOCKS = 0x1D0;
    static const u32 HAND_MODE = 0xA4, HAND_AREA = 0xA8, HAND_BUTTON = 0xAC;
    static const int HAND_MODE_PICKER = 5, BUTTON_STOCK_BOX = 0x1E;
    static const u8 HANDICAP_STOCK_CONTROL = 2;   // set rule +5 (P+'s STOCK CONTROL on)
    // The box lower and further left than P+ has it (setPos units, as SLOT_POS): at P+'s place it
    // sits under the panel's state box ("Choosing...", "Ready"), which the CSS has only online, and
    // lower at P+'s x under the win stars. There it is over the character
    // picture, above the name plate (screenshots, 2026-10-15); the hand's button follows the model.
    static const float STOCK_BOX_DX = -3.6f, STOCK_BOX_DY = -3.3f;
    // Stamina's box is Brawl's own HP box, MenSelchrChp4 (its count's animation has frames 0-100,
    // the STOCKS box's MenSelchrChandicap4 0-30: at 31-99, up to 990 HP, it showed 30). The area
    // makes one or the other once, when it is made (sel_char text+0x142A4: Chp4 with task+0x5D0
    // set, as on the Special Brawl CSS started in stamina); the room's CSS gets stamina later,
    // so each area's box is made again as the area makes it (text+0x14414: MuObject::create from
    // the CSS's archive, its draw priority, no texture file, the menu heap; changeAnimN(name +
    // "__0"), update rate 0) and stands in at area+0xD4 while stamina is on. The area's own is
    // kept out of its scene group meanwhile and comes back when stamina goes; the stand-in then
    // goes (it is out of the group too). Brawl's own deletes the one at area+0xD4 with the CSS,
    // as in its stamina CSS; ours deletes the one kept (taskGone, from muSelCharTask's destructor).
    typedef u8* (*CreateFn)(void* modelRes, const char* name, int priority, void* texRes, int heap);
    typedef void (*NameFn)(u8* obj, const char* name);
    typedef void (*RateFn)(void* anim, float rate);
    static const CreateFn MU_CREATE = (CreateFn)0x800B2394;     // MuObject::create(ResFile*, name, ...)
    static const NameFn CHANGE_ANIM = (NameFn)0x800B534C;       // MuObject::changeAnimN
    static const RateFn SET_UPDATE_RATE = (RateFn)0x80028650;   // gfModelAnimation::setUpdateRate
    static const ObjFrameFn SET_FRAME_VISIBLE = (ObjFrameFn)0x800B784C;   // MuObject::setFrameVisible
    static const int MENU_HEAP = 0x2A;
    static const char* const HP_BOX = "MenSelchrChp4_TopN";
    static const char* const HP_BOX_ANIM = "MenSelchrChp4_TopN__0";
    static u8* s_hpBoxTask = NULL;                          // the CSS whose areas have HP boxes
    static u8* s_ownBox[4] = {NULL, NULL, NULL, NULL};      // each area's own box while ours stands in

    static const int CSS_NONE = 0x28;
    enum PanelState { ST_NONE = 0, ST_SEEKING = 1, ST_SELECTING = 2, ST_CLOSED = 3, ST_READY = 4, ST_BRAWLING = 6 };
    // Team battle: the state models in the team's colour (red, blue, green).
    static const int TEAM_STATE_COLOR[PPOM::TEAM_COUNT] = {0, 1, 3};
    // The state model's draw priority (its ScnObj +0xD0 opaque, +0xD1 translucent): the game's
    // 0x0E puts it behind the panel's character picture; a ready player's "Ready" box is drawn in
    // front of it (the picture shows through the box's translucent card, as Brawl's stage-select
    // states). Every state is drawn there: at 0x0E the box and a team battle's flag (top left of
    // the panel, over the box's "P<n>") took turns in front of each other, frame to frame, as the
    // flag moved (staging feedback 2026-10-11); "Ready" was always in front of it.
    static const u8 STATE_PRIORITY_FRONT = 0x17;
    // The win stars (showStars' models, area +0xDC/+0xE0/+0xE4: the star and its count's digits,
    // sel_char .data table 11/12/13) one above it: at their own priority the state box's
    // translucent card covered them, faded in the panel's colour on the others' panels and under
    // the local "Ready" (Sarah's board, 2026-11-30, bug report #196).
    static const u8 STARS_PRIORITY_FRONT = STATE_PRIORITY_FRONT + 1;
    static const u16 STAR_MODELS[] = {0xDC, 0xE0, 0xE4};

    static void showStars(u8* a, int count)
    {
        SHOW_STARS(a, count, 1);
        for (unsigned k = 0; k < sizeof(STAR_MODELS) / sizeof(STAR_MODELS[0]); k++) {
            u8* mo = *(u8**)(a + STAR_MODELS[k]);
            u8* scn = isPtr((u32)mo) ? *(u8**)(mo + 0xC) : NULL;
            if (isPtr((u32)scn)) scn[0xD0] = scn[0xD1] = STARS_PRIORITY_FRONT;
        }
    }

    struct Shown {
        u8 kind;          // PanelView kind shown (0xFF: not set up yet)
        u8 css, costume, team, stars, inRoom, sittingOut;
        char name[NAME_SIZE];
    };

    // SIT OUT (2026-10-18: the sitting-out player's name plate grey, as a CPU's): the card in a
    // CPU's grey, which Brawl's own showTeam (0x80698A1C) draws for an area whose player kind
    // (area+0x1B4, m_playerKind) is 2, CPU: the
    // backplate, the franchise icon and the name plate (a CPU's plate is more than a colour frame:
    // set by hand, colour, texture pattern and visibility frames left the plate in the port's
    // colour, probes 2026-10-18). showTeamAt gives showTeam that kind for a card that sits out.
    static const u32 AREA_PLAYER_KIND = 0x1B4;
    static const int KIND_CPU = 2;
    static bool s_grey[4];
    static const char* const SIT_OUT_PLATE = "SIT OUT";
    // Watching the room's game from the room CSS (2026-10-19): the same grey card.
    static const char* const WATCHING_PLATE = "WATCHING";
    static Shown s_shown[4];
    static int s_myStarsShown = -1;
    static u8* s_task = NULL;      // the CSS these panels belong to
    static bool s_teams = false;
    static bool s_seekingLabelled = false;
    static int s_myTeamShown = -1;
    static u32 s_shownMask[4];   // per area: models that were visible when it was hidden
    static bool s_hidden[4];
    // The local plate: the tag or the account name, printed again a few frames after Brawl may have
    // printed its own (the name tag or "PLAYER 1": a tag picked, the tag list closed).
    static char s_myPlate[NAME_SIZE];
    static int s_myTagShown = -2;
    static int s_myHandMode = -1;
    static int s_myPlateDelay = 0;
    static int s_myColourShown = -2;  // OnlineMenu::localColourKey when the plate was printed
    static int s_meReadyShown = -1;   // myReady's last state (ready | teams | team)
    static int s_meSitShown = -1;     // the local card's SIT OUT as last shown (1 / 0)
    static int s_localSlot = 0;       // the slot the local player's panel (area 0) is shown at
    static bool s_inRoom = false;
    static int s_colorShown[4] = {-1, -1, -1, -1};   // the slot colour each area was given
    static int s_boxShown[4] = {-1, -1, -1, -1};     // each area's STOCKS box: 1 shown, 0 not, -1 not set
    static int s_boxCount[4] = {-1, -1, -1, -1};     // the count shown on another player's box
    static bool s_stockControl = false;  // a box is shown on the local panel (STOCKS or HP)
    static int s_boxKind = BOX_NONE;     // the boxes' kind as last shown
    // The local player's pick, kept across the room's games (the CSS is built again after each
    // one, its picks at 0), as Slippi keeps the character.
    static u8 s_myStocks = 0;
    static u16 s_myHp = 0;
    static const u32 TASK_STAMINA = 0x5D0;   // muSelCharTask: Brawl's stamina flag (byte)
    static const int HP_DEFAULT_PICK = 15;   // the box's start in a stamina room: 150 HP
    // The box's label (P+'s "STOCKS", I4 80x16 in its model MenSelchrChandicap4) and a copy drawn
    // "HP" for stamina's boxes.
    static const char* const BOX_LABEL = "MenSelchrCardHandicap";
    static u8* s_boxLabel = NULL;
    static u8* s_hpLabel = NULL;

    static u8* cssTask()
    {
        u32 mgr = *(u32*)0x805A0060;
        if (!isPtr(mgr)) return NULL;
        u32 scene = *(u32*)(mgr + 4);
        if (!isPtr(scene)) return NULL;
        u32 task = *(u32*)(scene + 0x400);
        return isPtr(task) ? (u8*)task : NULL;
    }

    static u8* area(u8* task, int i)
    {
        u32 a = *(u32*)(task + 0x44 + 4 * i);
        return isPtr(a) ? (u8*)a : NULL;
    }

    // Records 1-3 as the Wi-Fi CSS had them before the first prepareRecords (releaseRecords puts
    // them back).
    static bool s_recordsSaved = false;
    static u8 s_savedState[4], s_savedCss[4];

    static u8* selCharData()
    {
        u32 gg = *(u32*)0x805A00E0;
        if (!isPtr(gg)) return NULL;
        u32 sel = *(u32*)(gg + 0x10);
        return isPtr(sel) ? (u8*)sel : NULL;
    }

    void prepareRecords()
    {
        u8* sel = selCharData();
        if (!sel) return;
        for (int i = 1; i < 4; i++) {
            u8* rec = sel + 0xB8 + 0x5C * i;
            if (!s_recordsSaved) {
                s_savedState[i] = rec[0x01];
                s_savedCss[i] = sel[0x0A + 4 * i];
            }
            rec[0x01] = 0;                     // human: the CSS builds a full panel
            sel[0x0A + 4 * i] = CSS_NONE;
        }
        s_recordsSaved = true;
    }

    // Records 1-3 back to what they were before the room: when its CSS is about to be built again as
    // another online CSS (the launcher's Direct invite on a room's CSS), which then builds its own
    // panels, and when online play is left (OnlineMenu's leave), or offline Versus opens with every
    // port on, PLAYER 1-4. The next room saves them anew.
    void releaseRecords()
    {
        u8* sel = selCharData();
        if (!sel || !s_recordsSaved) return;
        for (int i = 1; i < 4; i++) {
            u8* rec = sel + 0xB8 + 0x5C * i;
            rec[0x01] = s_savedState[i];
            sel[0x0A + 4 * i] = s_savedCss[i];
        }
        s_recordsSaved = false;
        reset();
    }

    static void forgetPlaces();   // (the cards' places, placeAreas)

    void reset()
    {
        s_task = NULL;
        s_seekingLabelled = false;
        s_myTeamShown = -1;
        s_myStarsShown = -1;
        s_myPlate[0] = 0;
        s_myTagShown = -2;
        s_myHandMode = -1;
        s_myPlateDelay = 0;
        s_myColourShown = -2;
        s_meReadyShown = -1;
        s_localSlot = 0;
        for (int i = 0; i < 4; i++) s_colorShown[i] = s_boxShown[i] = s_boxCount[i] = -1;
        forgetPlaces();
        s_stockControl = false;
        s_boxKind = BOX_NONE;
        s_boxLabel = NULL;   // (the CSS's archive goes with it)
        s_meSitShown = -1;
        for (int i = 0; i < 4; i++) {
            s_shown[i].kind = 0xFF;
            s_hidden[i] = false;
            s_grey[i] = false;
        }
    }

    static void showTeamAt(u8* ar, int a);
    // Area `ai`'s card grey (sitting out) or in its port's colours again. (showTeam prints the
    // plate too: the caller prints it again.)
    static void setGrey(u8* a, int ai, bool on)
    {
        if (on == s_grey[ai]) return;
        s_grey[ai] = on;
        showTeamAt(a, ai);
    }

    // A closed slot: the area's models hidden. nwSMSetVisibility (0x80043D20) is ScnObj's
    // SetScnObjOption(0x10001 "not gathered", 1 / 0) (vtable +0x20); GetScnObjOption (+0x24)
    // reads it back, so the models that were shown are noted and shown again when the slot opens
    // (the game's own update, which sets them, does not run for these areas).
    static const u16 MODEL_OBJS[] = {0xB0, 0xB4, 0xB8, 0xBC, 0xC0, 0xC4, 0xC8, 0xCC, 0xD0, 0xD4,
                                     0xD8, 0xDC, 0xE0, 0xE4, 0xE8, 0x13C, 0x144, 0x148, 0x14C};
    static const int N_MODELS = sizeof(MODEL_OBJS) / sizeof(MODEL_OBJS[0]);

    static void* areaModel(u8* a, int i)
    {
        u32 obj = *(u32*)(a + MODEL_OBJS[i]);
        if (!isPtr(obj)) return NULL;
        u32 mdl = *(u32*)(obj + 0xC);
        return isPtr(mdl) ? (void*)mdl : NULL;
    }

    static bool modelHidden(void* mdl)
    {
        typedef bool (*GetOptFn)(void*, u32, u32*);
        u32 v = 0;
        ((GetOptFn)(*(u32*)(*(u32*)mdl + 0x24)))(mdl, 0x10001, &v);
        return v != 0;
    }

    static void hideArea(int idx, u8* a)
    {
        if (!s_hidden[idx]) {
            u32 mask = 0;
            for (int i = 0; i < N_MODELS; i++) {
                void* m = areaModel(a, i);
                if (m && !modelHidden(m)) mask |= 1u << i;
            }
            s_shownMask[idx] = mask;
            s_hidden[idx] = true;
        }
        for (int i = 0; i < N_MODELS; i++) {
            void* m = areaModel(a, i);
            if (m) SET_VIS(m, false);
        }
    }

    static void showArea(int idx, u8* a)
    {
        if (!s_hidden[idx]) return;
        for (int i = 0; i < N_MODELS; i++) {
            void* m = areaModel(a, i);
            if (m && (s_shownMask[idx] & (1u << i))) SET_VIS(m, true);
        }
        s_hidden[idx] = false;
    }

    static int areaSlot(int a);
    static void showTeamAt(u8* ar, int a);
    static u8* stateObj(u8* a)
    {
        u32 o = *(u32*)(a + 0x41C);
        return isPtr(o) ? (u8*)o : NULL;
    }

    // A 2v2 party's CSS (setTwos): its closed slots are not shown; the open one asks for a code.
    static bool s_twos = false;
    // (for "(A) Enter Code": the plates' font has no brackets of any kind, ASCII or fullwidth,
    // they print as its ■; it has : - ! + ' and /)
    static const char TWOS_OPEN_PLATE[] = "A: Enter Code";
    void setTwos(bool on) { s_twos = on; }

    static void plate(u8* a, const char* name)
    {
        MuMsg* m = *(MuMsg**)(a + 0x40C);
        if (!isPtr((u32)m)) return;
        // (never print a lone " ": docs/game-code.md §6)
        m->printf(0, "%s", name[0] ? name : "");
    }

    // "Seeking" -> "Searching", in the state model's own texture (once per CSS).
    // The states' labels, drawn as large as their textures allow, white letters with a
    // two-texel outline (the panel's colour shows through it), as Brawl's own:
    //   Seeking (I4)                  -> "Open"     an open slot nobody has taken
    //   Selecting Character... (CMPR) -> "Choosing..."
    //   Selecting Stage... (CMPR)     -> "Closed"   a slot the host has closed
    //   Practice Stage... (CMPR)      -> "Ready"    a player locked in for the next game
    //   Brawling... (CMPR)            -> "Brawling..." again, in the same style
    // (staging feedback 2026-10-10: the open and closed slots must say so; the state text was
    // hard to read). They are drawn into copies of the textures (in the Network heap, made
    // once, kept for every CSS), and the state models are pointed at the copies, not into the
    // game's own textures: back from a match the CSS's archive is loaded again at the same
    // address, and Dolphin's texture cache (which samples a texture to tell it changed) kept
    // showing the reloaded original, partly overdrawn (found live).
    struct StateLabel {
        const char* tex;
        const char* text;
        s16 box[4];
        s16 rim;
    };
    static const StateLabel STATE_LABELS[5] = {
        {"MenSelchrWifi03", "Open", {1, 1, 87, 19}, 0},
        {"WifiInfWait05_0", "Choosing...", {1, 4, 119, 37}, 2},
        {"WifiInfWait05_1", "Closed", {2, 4, 102, 37}, 2},
        {"WifiInfWait05_2", "Ready", {2, 4, 94, 37}, 2},
        {"WifiInfWait07_0", "Brawling...", {1, 1, 111, 23}, 2},
    };
    static u8* s_labelCopy[5];        // our TEX0s (header + image), 32-byte aligned
    static u32 s_labelFrom[5], s_labelTo[5];   // image words (physical >> 5): the game's, ours

    static u32 texBytes(const u8* tex)
    {
        int w = *(u16*)(tex + 0x1C), h = *(u16*)(tex + 0x1E);
        u32 fmt = *(u32*)(tex + 0x20);
        // I4 and CMPR: 8x8 blocks of 32 bytes; IA4: 8x4 (vBrawl's states, vanilla Brawl's, are
        // IA4 where P+'s and Cobalt's are CMPR: without it vBrawl's empty seats said "Selecting
        // Stage...").
        if (fmt == 2) return (u32)(((w + 7) / 8) * ((h + 3) / 4) * 32);
        if (fmt != 0 && fmt != 14) return 0;
        return (u32)(((w + 7) / 8) * ((h + 7) / 8) * 32);
    }

    static void retarget(u8* p, u32 size, u32 from, u32 to)
    {
        // GXTexObj image words (MDL0 texture infos) and the display lists' texture image
        // registers (BP 0x61, 0x94-0x97 / 0xB4-0xB7, 24-bit address >> 5).
        for (u32 off = 0; off + 4 <= size; off += 4) {
            if (*(u32*)(p + off) == from) *(u32*)(p + off) = to;
        }
        for (u32 off = 0; off + 5 <= size; off++) {
            u8* q = p + off;
            if (q[0] != 0x61 || !((q[1] >= 0x94 && q[1] <= 0x97) || (q[1] >= 0xB4 && q[1] <= 0xB7))) continue;
            if ((((u32)q[2] << 16) | ((u32)q[3] << 8) | q[4]) != (from & 0xFFFFFF)) continue;
            q[2] = (u8)(to >> 16);
            q[3] = (u8)(to >> 8);
            q[4] = (u8)to;
        }
    }

    static void labelModel(u8* mdl)
    {
        for (int k = 0; k < 5; k++) {
            const StateLabel& L = STATE_LABELS[k];
            u8* tex = Labels::boundTexture(mdl, L.tex);
            if (!tex || tex == s_labelCopy[k]) continue;   // not there, or already ours
            u32 bytes = texBytes(tex);
            if (!bytes || *(u32*)(tex + 0x10) != 0x40) continue;
            if (!s_labelCopy[k]) {
                s_labelCopy[k] = Labels::copyBlock(0x40 + bytes);
                if (!s_labelCopy[k]) continue;
                memcpy(s_labelCopy[k], tex, 0x40 + bytes);
                Labels::render(s_labelCopy[k], L.text, L.box[0], L.box[1], L.box[2], L.box[3], L.rim);
            }
            s_labelFrom[k] = ((u32)(tex + 0x40) & 0x1FFFFFFF) >> 5;
            s_labelTo[k] = ((u32)(s_labelCopy[k] + 0x40) & 0x1FFFFFFF) >> 5;
            Labels::rebindTexture(mdl, L.tex, s_labelCopy[k]);
            u32 size = *(u32*)(mdl + 4);   // the MDL0's own size
            if (size > 0x40 && size < 0x100000) retarget(mdl, size, s_labelFrom[k], s_labelTo[k]);
            DCFlushRange(mdl, size);
        }
    }

    // A state model's ScnMdl keeps its own copies of the materials' texture objects (GX words
    // 0x94.. << 24 | image >> 5, as the WITH FRIENDS pill, netmenu.cpp), here in the material
    // buffer at ScnMdl+0x14C (found live, e.g. "Ready" at +0xE48): they are pointed at our copies
    // every frame (only the game's five images are matched).
    static void labelWords(u8* p, u32 size)
    {
        if (!isPtr((u32)p)) return;
        for (u32 off = 0; off < size; off += 4) {
            u32 w = *(u32*)(p + off);
            u32 r = w >> 24;
            if (!((r >= 0x94 && r <= 0x97) || (r >= 0xB4 && r <= 0xB7))) continue;
            for (int k = 0; k < 5; k++) {
                if (s_labelFrom[k] && (w & 0xFFFFFF) == s_labelFrom[k]) {
                    *(u32*)(p + off) = (w & 0xFF000000u) | s_labelTo[k];
                    break;
                }
            }
        }
    }

    static void pointWords(u8* p, u32 size, u32 from, u32 to)
    {
        for (u32 off = 0; off < size; off += 4) {
            u32 w = *(u32*)(p + off);
            u32 r = w >> 24;
            if (((r >= 0x94 && r <= 0x97) || (r >= 0xB4 && r <= 0xB7)) && (w & 0xFFFFFF) == from)
                *(u32*)(p + off) = (w & 0xFF000000u) | to;
        }
    }

    static void labelScnMdl(u8* obj)
    {
        u8* scn = *(u8**)(obj + 0xC);
        if (!isPtr((u32)scn)) return;
        labelWords(*(u8**)(scn + 0x14C), 0x1000);
        labelWords(*(u8**)(scn + 0x140), 0x1000);
    }

    // "Results...": a player on the last game's results screen. Brawl's model has no state to spare,
    // so it is the "Choosing..." box with another label, on that area alone: the areas share the
    // model, each has its own ScnMdl, whose words are pointed at this copy and back.
    static u8* s_resultsCopy = NULL;
    static u8 s_resultsOn = 0;       // areas whose words point at it (bits)

    static void resultsLabel(u8* mdl, u8* obj, int ai, bool on)
    {
        const StateLabel& L = STATE_LABELS[1];
        const u8 bit = (u8)(1 << ai);
        if (!on && !(s_resultsOn & bit)) return;
        u8* tex = Labels::boundTexture(mdl, L.tex);
        if (!tex) return;
        if (!s_resultsCopy) {
            u32 bytes = texBytes(tex);
            if (!bytes || *(u32*)(tex + 0x10) != 0x40) return;
            s_resultsCopy = Labels::copyBlock(0x40 + bytes);
            if (!s_resultsCopy) return;
            memcpy(s_resultsCopy, tex, 0x40 + bytes);
            Labels::render(s_resultsCopy, "Results...", L.box[0], L.box[1], L.box[2], L.box[3], L.rim);
        }
        const u32 theirs = ((u32)(tex + 0x40) & 0x1FFFFFFF) >> 5;
        const u32 ours = ((u32)(s_resultsCopy + 0x40) & 0x1FFFFFFF) >> 5;
        u8* scn = *(u8**)(obj + 0xC);
        if (!isPtr((u32)scn)) return;
        static const u16 BUFS[2] = {0x14C, 0x140};
        for (int i = 0; i < 2; i++) {
            u8* p = *(u8**)(scn + BUFS[i]);
            if (isPtr((u32)p)) pointWords(p, 0x1000, on ? theirs : ours, on ? ours : theirs);
        }
        if (on) s_resultsOn |= bit;
        else s_resultsOn &= (u8)~bit;
    }


    // ------------------------------------------------------------------------------------------
    // "Open"'s dots: the state model's own three dots (bones dot, dot1, dot2) follow the label
    // where "Seeking" ended; "Open" is shorter, so they are moved left by about a character
    // (staging feedback 2026-10-10). Their places are constant translations in the model's CHR0
    // (node entry +8: x; P+'s values 3.3, 4.2, 5.1, 0.9 apart), shared by the four areas and
    // loaded again with the CSS: an entry still at P+'s value is moved (other values are left
    // alone: moved already, or another file).
    static const float DOT_SHIFT = 1.0f;
    static const float DOT_X[3] = {3.3f, 4.2f, 5.1f};

    static void moveDots(u8* obj)
    {
        u8* anim = *(u8**)(obj + 0x14);
        u8* chr = isPtr((u32)anim) ? *(u8**)(anim + 0xC) : NULL;
        u8* res = isPtr((u32)chr) ? *(u8**)(chr + 0x2C) : NULL;
        if (!isPtr((u32)res) || *(u32*)res != 0x43485230 /* CHR0 */ || *(u32*)(res + 8) != 4) return;
        u8* dic = res + *(s32*)(res + 0x10);
        u32 n = *(u32*)(dic + 4);
        static const char* const NAMES[3] = {"dot", "dot1", "dot2"};
        for (u32 i = 1; i <= n && i < 128; i++) {
            u8* e = dic + 8 + 16 * i;
            const char* name = (const char*)(dic + *(s32*)(e + 8));
            for (int k = 0; k < 3; k++) {
                if (strcmp(name, NAMES[k]) != 0) continue;
                u8* node = dic + *(s32*)(e + 12);
                if (*(u32*)(node + 4) != 0x013FE039) break;   // constant translation (as found)
                float* x = (float*)(node + 8);
                float d = *x - DOT_X[k];
                if (d > -0.05f && d < 0.05f) *x = DOT_X[k] - DOT_SHIFT;
            }
        }
    }

    // ------------------------------------------------------------------------------------------
    // The room's two settings on the CSS's own ITEM and STAGE buttons (right end of the bar,
    // MenSelchrState0005 / 0006, P+ v3.2's muSelCharTask +0x420 / +0x424; hidden on the other online
    // CSSs, online_menu.cpp hideHeaderArt): ITEM shows "PUBLIC" / "FRIENDS" / "INVITE" / "PRIVATE"
    // (friends only, docs/design/friends.md: Sarah's board, 2026-11-14; invite only, rooms.md §1.5:
    // 2026-12-17), STAGE "FFA" /
    // "TEAMS" in rainbow letters (P+'s rainbow team battle: any costume, a team glow) / "TEAMS"
    // (the teams' costumes; the user's, 2026-10-21) / "RANDOM" in rainbow letters (P+'s random
    // teams in its rainbow team battle, mm deals: Sarah's board, 2026-11-30) / "RANDOM" (random
    // teams in the teams' costumes: Sarah's board, 2026-12-01), and the game's own
    // press on them (hand
    // buttons 0x19 / 0x1A, online_menu.cpp
    // cssSwitchButtons) switches them. Their label textures (MenSelchrWifi00Button11 / 12, CMPR
    // 48x24: a dark rounded border, white letters with a black outline, clear inside; the
    // button's colour is its material) are copied, once per label, with the new word drawn in
    // the border (texels 4..44 x 4..20, the border kept), and the button is pointed at the copy
    // for its state, as the state labels are (labelModel / labelWords).
    static const int HEADER_STATES = 5;
    struct HeaderLabel {
        int obj;          // the model (Build::cssModel)
        const char* tex;
        const char* text[HEADER_STATES];   // NULL: no such state
        u8 rainbow;            // the states whose letters are rainbow (bits)
        u8 pixel;              // the states in pixel letters (bits; Labels::renderInBox)
    };
    static const HeaderLabel HEADER[2] = {
        {Build::CSS_ITEM, "MenSelchrWifi00Button11", {"PRIVATE", "PUBLIC", "FRIENDS", "INVITE", NULL}, 0, 0},
        // RANDOM in the font ran its O and M together in the 40 texels (2026-11-30: it read
        // "RAMDON").
        {Build::CSS_STAGE, "MenSelchrWifi00Button12", {"FFA", "TEAMS", "TEAMS", "RANDOM", "RANDOM"}, 1 << 1 | 1 << 3,
         1 << 3 | 1 << 4},
    };
    static u8* s_hdrCopy[2][HEADER_STATES];
    static u32 s_hdrOrig[2];      // the game's image word of each

    static u32 imageWord(const u8* tex) { return ((u32)(tex + 0x40) & 0x1FFFFFFF) >> 5; }

    static void showHeaderLabel(u8* task, int b, int which)
    {
        const HeaderLabel& H = HEADER[b];
        u8* obj = Build::cssModel(task, H.obj);
        if (!isPtr((u32)obj)) return;
        u8* mdl = *(u8**)(obj + 8);
        if (!isPtr((u32)mdl) || *(u32*)mdl != 0x4D444C30) return;
        u8* cur = Labels::boundTexture(mdl, H.tex);
        if (!cur) return;
        bool ours = false;
        for (int k = 0; k < HEADER_STATES; k++)
            if (s_hdrCopy[b][k] && cur == s_hdrCopy[b][k]) ours = true;
        if (!ours) {
            u32 bytes = texBytes(cur);
            if (!bytes || *(u32*)(cur + 0x10) != 0x40) return;
            s_hdrOrig[b] = imageWord(cur);
            for (int k = 0; k < HEADER_STATES; k++) {
                if (s_hdrCopy[b][k] || !H.text[k]) continue;
                s_hdrCopy[b][k] = Labels::copyBlock(0x40 + bytes);
                if (!s_hdrCopy[b][k]) return;
                memcpy(s_hdrCopy[b][k], cur, 0x40 + bytes);
                if (!(H.pixel & (1 << k)) || !Labels::renderInBox(s_hdrCopy[b][k], H.text[k], 4, 4, 44, 20, 1, true))
                    Labels::renderInBox(s_hdrCopy[b][k], H.text[k], 4, 4, 44, 20, 1);
                if (H.rainbow & (1 << k)) Labels::rainbowInBox(s_hdrCopy[b][k], 4, 4, 44, 20);
            }
        }
        u8* want = s_hdrCopy[b][which];
        if (!want) return;
        if (cur != want) {
            Labels::rebindTexture(mdl, H.tex, want);
            u32 size = *(u32*)(mdl + 4);
            if (size > 0x40 && size < 0x100000) {
                retarget(mdl, size, imageWord(cur), imageWord(want));
                DCFlushRange(mdl, size);
            }
        }
        // the ScnMdl's own copies of the texture objects (every frame, as labelScnMdl)
        u8* scn = *(u8**)(obj + 0xC);
        if (!isPtr((u32)scn)) return;
        u32 to = imageWord(want);
        u32 from[1 + HEADER_STATES] = {s_hdrOrig[b]};
        for (int k = 0; k < HEADER_STATES; k++)
            from[1 + k] = s_hdrCopy[b][k] ? imageWord(s_hdrCopy[b][k]) : 0;
        u8* bufs[3] = {scn, *(u8**)(scn + 0x14C), *(u8**)(scn + 0x140)};
        for (int i = 0; i < 3; i++) {
            u8* p = bufs[i];
            if (!isPtr((u32)p)) continue;
            u32 len = i == 0 ? 0x2000 : 0x1000;
            for (u32 off = 0; off < len; off += 4) {
                u32 w = *(u32*)(p + off);
                u32 r = w >> 24;
                if (!((r >= 0x94 && r <= 0x97) || (r >= 0xB4 && r <= 0xB7))) continue;
                u32 a = w & 0xFFFFFF;
                if (a == to || !a) continue;
                for (int k = 0; k < 1 + HEADER_STATES; k++) {
                    if (a == from[k]) {
                        *(u32*)(p + off) = (w & 0xFF000000u) | to;
                        break;
                    }
                }
            }
        }
    }

    void forgetCopies()
    {
        s_hpLabel = NULL;
        s_resultsCopy = NULL;
        s_resultsOn = 0;
        for (int k = 0; k < 5; k++) {
            s_labelCopy[k] = NULL;
            s_labelFrom[k] = s_labelTo[k] = 0;
        }
        for (int b = 0; b < 2; b++) {
            for (int k = 0; k < HEADER_STATES; k++) s_hdrCopy[b][k] = NULL;
            s_hdrOrig[b] = 0;
        }
    }

    void headerButtons(int visibility, int teams)
    {
        u8* task = cssTask();
        if (!task) return;
        showHeaderLabel(task, 0, visibility >= 0 && visibility <= 3 ? visibility : 0);
        showHeaderLabel(task, 1, teams >= 0 && teams < HEADER_STATES ? teams : 0);
    }

    // ---- The state boxes on a character select without Brawl's online art ---------------------
    // REX's and REX Raturdays' sc_selcharacter.pac have the state model (MenSelchrState0000) with
    // none of its textures, as their ITEM and STAGE (button_art.h), so a room's panels showed no
    // box: no "Choosing...", "Ready" or "Brawling...", and the empty slots' plates said "Open" /
    // "Closed" instead. The disc's entry that ButtonArt reads for the buttons has the model with
    // its textures (WifiInfWait05_0/1/2, 07_0, MenSelchrWifi03; IA4, as vanilla Brawl's), so once
    // this character select's copy of it is there each area's state object is given its model
    // again from that copy, made as Brawl makes it (sel_char text+0x143F0):
    //   0x800FD728 make(obj, ResFile*, priority)   MuObject::create(res, "MenSelchrState0000_TopN"
    //                                               ..., obj+0x18 heap) into obj+0xC, its colour
    //                                               (obj+4) and animation; it zeroes obj+8..+0x14
    // The old one is taken out of the area's scene group first (state 0's enter removes the model,
    // obj+0xC +0x10, from obj+0x14's group; every state's enter takes it out and puts it back) and
    // deleted as the object's destructor deletes it (0x800FD698: vtable +0x5C, entry +8, 1). The
    // group (area+0xAC, as sel_char sets it with 0x800FD648) is put back after make. Brawl deletes
    // ours with the area, before Labels::releaseCopies frees the copy (that is off the CSS).
    typedef void (*StateMakeFn)(u8* obj, void* resFile, int priority);
    static const StateMakeFn STATE_MAKE = (StateMakeFn)0x800FD728;
    static const int STATE_MAKE_PRIORITY = 0x0A;   // (the box's own priority is set as it is shown)
    static bool s_stateArt[4];   // area i's state model is ours (the disc's), this character select
    static u8* s_stateFailed[4];   // what a make that gave no model of ours left (not made again)

    static bool ourStateModel(u8* task, u8* so)
    {
        u8* mo = *(u8**)(so + 0xC);
        u8* mdl = isPtr((u32)mo) ? *(u8**)(mo + 8) : NULL;
        return isPtr((u32)mdl) && ButtonArt::inCopy(task, mdl);
    }

    static void stateArt(u8* task)
    {
        u32* res = ButtonArt::resFile(task);
        for (int i = 0; i < 4; i++) {
            u8* a = area(task, i);
            u8* so = a ? stateObj(a) : NULL;
            if (!so || !res) {
                s_stateArt[i] = false;
                continue;
            }
            s_stateArt[i] = ourStateModel(task, so);
            if (s_stateArt[i] || *(u8**)(so + 0xC) == s_stateFailed[i]) continue;
            u32 group = *(u32*)(so + 0x14);
            u8* old = *(u8**)(so + 0xC);
            if (isPtr((u32)old)) {
                if (*(int*)(so + 8) != ST_NONE && isPtr(*(u32*)(old + 0x10))) STATE_SET(so, ST_NONE);
                typedef void (*DelFn)(u8*, int);
                ((DelFn)(*(u32*)(*(u32*)(old + 0x5C) + 8)))(old, 1);
                *(u8**)(so + 0xC) = NULL;
            }
            STATE_MAKE(so, res, STATE_MAKE_PRIORITY);
            *(u32*)(so + 0x14) = group;
            s_stateArt[i] = ourStateModel(task, so);
            s_stateFailed[i] = s_stateArt[i] ? NULL : *(u8**)(so + 0xC);
            // shown again: the panel's state, or the local "Ready"
            if (i == 0) s_meReadyShown = -1;
            else s_shown[i].kind = 0xFF;
        }
    }

    static void labelSeeking(u8* a, int ai, bool results)
    {
        u8* so = stateObj(a);
        u8* obj = so ? *(u8**)(so + 0xC) : NULL;
        if (!isPtr((u32)obj)) return;
        u8* mdl = *(u8**)(obj + 8);
        if (!isPtr((u32)mdl) || *(u32*)mdl != 0x4D444C30) return;
        labelModel(mdl);
        labelScnMdl(obj);
        resultsLabel(mdl, obj, ai, results);
        moveDots(obj);
        s_seekingLabelled = true;
    }

    static int stateOf(u8 kind)
    {
        switch (kind) {
        case PV_CLOSED: return ST_CLOSED;
        case PV_SEARCHING: return ST_SEEKING;
        case PV_CHOOSING: return ST_SELECTING;
        case PV_RESULTS: return ST_SELECTING;   // (with its own label, resultsLabel)
        case PV_READY: return ST_READY;
        case PV_IN_GAME: return ST_BRAWLING;
        default: return ST_NONE;
        }
    }

    static void apply(u8* task, int i, const PanelView& v, bool teams)
    {
        u8* a = area(task, i);
        if (!a) return;
        Shown& sh = s_shown[i];
        if (sh.kind == 0xFF) {
            *(u32*)a = 2;   // the plugin's panel (see above)
        }
        u8* so = stateObj(a);
        bool sitting = v.sittingOut && (v.kind == PV_CHOOSING || v.kind == PV_READY);
        u8 sitShown = sitting ? v.sittingOut : 0;   // 1 SIT OUT, 2 WATCHING
        const u8 inRoomShown = (u8)((s_inRoom ? 1 : 0) | (s_twos ? 2 : 0));
        bool changed = sh.kind != v.kind || sh.inRoom != inRoomShown || sh.css != v.css || sh.costume != v.costume ||
                       sh.team != v.team || sh.stars != v.stars || strcmp(sh.name, v.name) != 0 ||
                       sh.sittingOut != sitShown;
        if (changed) {
            // Sitting out: no state box ("Choosing..." is not what they do), the card grey.
            int st = (v.kind == PV_CLOSED && (!s_inRoom || s_twos)) || sitting ? ST_NONE : stateOf(v.kind);
            if (so && (sh.kind == 0xFF || *(int*)(so + 8) != st)) STATE_SET(so, st);   // (so+8: the state shown)
            *(u32*)(a + 0x1C0) = v.team < PPOM::TEAM_COUNT ? v.team : 0;
            // The character: a ready player's lock-in, or the coin a choosing one has placed (the
            // user's, 2026-10-18: seen before they ready).
            if ((v.kind == PV_READY || v.kind == PV_CHOOSING || v.kind == PV_RESULTS) && v.css != CSS_NONE) {
#ifdef WII_NATIVE
                // Panel metadata is invalidated on a slot or team change. The
                // area still owns its portrait and may still be loading it.
                const bool fresh = *(u32*)(a + 0x1B8) != (u32)v.css;
                if (fresh || *(u32*)(a + 0x1BC) != (u32)v.costume) {
                    // AsyncRSP treats another setChar for the pending character
                    // as a cache hit. Only change character on a real transition.
                    if (fresh) {
                        g_cssPicHold = 1;
                        setChar(a, v.css);
                        g_cssPicHold = 0;
                    }
                    *(u32*)(a + 0x1BC) = v.costume;
                    SET_CHAR_PIC(a, v.css, 1, v.costume, 0, *(u32*)(a + 0x1C0), 0);
                    if (fresh) DECIDE(a);
                }
#else
                bool fresh = sh.kind == 0xFF || sh.css != v.css;
                setChar(a, v.css);
                *(u32*)(a + 0x1BC) = v.costume;
                // The player's own costume in a team battle too (not the team's: OnlineMenu's
                // cssCharPic makes every portrait on the online CSS the costume's).
                SET_CHAR_PIC(a, v.css, 1, v.costume, 0, *(u32*)(a + 0x1C0), 0);
                if (fresh) DECIDE(a);
#endif
            } else if (*(u32*)(a + 0x1B8) != (u32)CSS_NONE) {
                setChar(a, CSS_NONE);
            }
            if (sh.team != v.team || sh.kind == 0xFF) showTeamAt(a, i);
            if (so) {
                // Colour: the team's in a team battle, else the panel's own; after showTeam,
                // which sets the panel's.
                int color = teams && v.team < PPOM::TEAM_COUNT ? TEAM_STATE_COLOR[v.team] : so[4] & 3;
                STATE_COLOR(so, color);
                // The box in front of the character picture and the team flag.
                u8* mo = *(u8**)(so + 0xC);
                u8* scn = isPtr((u32)mo) ? *(u8**)(mo + 0xC) : NULL;
                if (isPtr((u32)scn)) scn[0xD0] = scn[0xD1] = STATE_PRIORITY_FRONT;
            }
            setGrey(a, i, sitting);
            // A CSS without Brawl's online art has no state box to say it (WordButtons::artless,
            // REX) until the disc's is there (stateArt): an empty slot's plate says whether it is
            // open or closed.
            const bool art = !WordButtons::artless() || s_stateArt[i];
            plate(a, v.kind == PV_SEARCHING && s_twos               ? TWOS_OPEN_PLATE :
                     v.kind == PV_CLOSED                           ? (art || !s_inRoom ? "" : "Closed") :
                     v.kind == PV_SEARCHING                        ? (art || !s_inRoom ? "" : "Open") :
                     sitShown == 2                                ? WATCHING_PLATE :
                     sitting                                      ? SIT_OUT_PLATE :
                                                                    v.name);
            showStars(a, v.kind != PV_CLOSED && v.kind != PV_SEARCHING ? v.stars : 0);
            sh.sittingOut = sitShown;
            sh.stars = v.stars;
            sh.inRoom = inRoomShown;
            sh.kind = v.kind;
            sh.css = v.css;
            sh.costume = v.costume;
            sh.team = v.team;
            strncpy(sh.name, v.name, NAME_SIZE - 1);
            sh.name[NAME_SIZE - 1] = 0;
        }
        if (so) STATE_UPDATE(so);
        // In a room a closed slot stays on screen with "Closed" on it, so that the host sees
        // where to open one; not in a room (Join Room before the code) the others are hidden.
        if (v.kind == PV_CLOSED && (!s_inRoom || s_twos)) hideArea(i, a);
        else showArea(i, a);
    }


    // ------------------------------------------------------------------------------------------
    // Panels in slot order (staging feedback 2026-10-10: a joiner saw the players in other
    // panels than the host did): the panel at slot p shows the room's slot p (P1-P4) on every
    // screen, the local player's own too. Only area 0 has the controller (its hand, coin, name
    // tag), so area 0 stays the local player's and is shown at the local slot L, and area L
    // (which would be there) is shown at slot 0; the other areas stay. Each area's models are
    // MuObjects placed by their own animations; MuObject::setPos (0x800B6838) adds an offset,
    // scaled by the CSS's own scale (0.99 world units a unit, measured on every model kind),
    // and a slot is 16 world units (measured on all four areas), so a model moves d slots with
    // the offset d * 16 / 0.99. Brawl's own hit tests (the panel under the hand, the name
    // tag's pencil) go by the models, so they follow.
    // The panel's colour (area+0x1B0, applied by showTeam: the panel, its hand and coin) and the
    // "P<n>" of its state box (state object +4) are the slot's. With P+'s slot colours, out of a
    // team battle, each area is drawn in its own line and the lines hold the slots' colours
    // (OnlineMenu's cssSlotColours): P+'s L / R / Z step the line of the area under the hand, area
    // 0's for the local panel. (A team battle's panels are drawn in the teams' colours, P+'s lines'
    // defaults, with L / R / Z off, as offline: tick sets P+'s team battle byte.)
    // A build whose cards are not in P+'s row (Combo Mode 1.2.1, board card 2026-12-12: two
    // cards left of its grid and two right of it, P1 / P2 above P3 / P4, at 0.861 of the size)
    // has them moved to where the slot's card is, across and down: each area's card is where its
    // panel model's world matrix (its ScnMdl +0x3C, translation at [3] and [7], scale at [0])
    // says, less the offset given (setPos's offset is in the model's own units, so it moves the
    // model by offset * its scale: 16 / 0.99 a slot on P+). Learned per character select, once
    // the place has held for a few frames with the area shown (a model that was not drawn has
    // no matrix yet; a hidden one keeps an old one). With P+'s row (every build before) nothing
    // changes: the slots are SLOT_POS apart in x, as before.
    static const float SLOT_POS = 16.0f / 0.99f;
    static const u32 SCN_MDL_WORLD = 0x3C;
    static float s_placeX[4], s_placeY[4], s_placeScale[4];   // each area's own card, world units
    static float s_seenX[4], s_seenY[4];
    static int s_seenFrames[4];
    static int s_placeKnown = 0;     // bit a: area a's place is learned
    static bool s_ownPlaces = false; // all four learned and not P+'s row
    // The cards are not in one row (Combo Mode's, two each side of the grid): hit-tested by the
    // build's cardRects, and the parked coins hidden. A row at one height, evenly spaced, is
    // P+'s for those even when its places are not P+'s (Cobalt's are Brawl's own, 15 apart at
    // scale 1 where P+'s are 16 at 0.99): its cards are under the grid, where the hand's target
    // tells the grid from a card, and its plates are the build's cardPlates (bug report #667).
    static bool s_offRow = false;
    static const int PLACE_FRAMES = 3;

    static float absf(float v) { return v < 0.0f ? -v : v; }

    static void forgetPlaces()
    {
        s_placeKnown = 0;
        s_ownPlaces = false;
        s_offRow = false;
        for (int a = 0; a < 4; a++) s_seenFrames[a] = 0;
    }
    // Every model of an area (MuObjects at +0xB0..+0x14C: the panel, picture, plate, flag,
    // stars, ...; +0x204..+0x230: the name tag list and its rows; the keypad's at
    // +0x3B4..+0x3D0), but those that hang from one of them (slotChild).
    static const int SLOT_OBJ_COUNT = (0x150 - 0xB0) / 4 + (0x234 - 0x204) / 4 + (0x3D4 - 0x3B4) / 4;
    // Models that hang from another and move with it (found live: moving only the parent moved
    // them by the same amount): the character pictures and the name plate (+0xB4..+0xCC) and the
    // STOCKS box (+0xD4, 2026-10-15: given the slot's offset too it was drawn a slot further
    // away) from the panel (+0xB0), the name tag list's rows (+0x208..+0x230) from the list (+0x204).
    static bool slotChild(int off)
    {
        return (off >= 0xB4 && off <= 0xCC) || off == 0xD4 || (off >= 0x208 && off <= 0x230);
    }

    static int slotObjOffset(int i)
    {
        if (i < (0x150 - 0xB0) / 4) return 0xB0 + 4 * i;
        i -= (0x150 - 0xB0) / 4;
        if (i < (0x234 - 0x204) / 4) return 0x204 + 4 * i;
        i -= (0x234 - 0x204) / 4;
        return 0x3B4 + 4 * i;
    }

    static int areaSlot(int a)
    {
        int L = s_localSlot;
        if (L <= 0 || L > 3) return a;
        if (a == 0) return L;
        if (a == L) return 0;
        return a;
    }

    // An offset of `x` (and of `y` with `setY`; else the model keeps its own, which the STOCKS box
    // has its place in), in setPos units.
    static void placeObj(u8* obj, float x, float y = 0.0f, bool setY = false)
    {
        if (!isPtr((u32)obj)) return;
        float* pos = (float*)(obj + 0x3C);
        float wantY = setY ? y : pos[1];
        if (pos[0] == x && pos[1] == wantY) return;
        float p[3] = {x, wantY, pos[2]};
        typedef void (*SetPosFn)(u8*, float*);
        ((SetPosFn)0x800B6838)(obj, p);
    }

    static bool isScnMdlObj(u8* o)
    {
        return isPtr((u32)o) && isPtr(*(u32*)(o + 0xC)) && **(u32**)(o + 0xC) == 0x804663C8;
    }

    // Each area's card's own place (above), from its panel model, while the area is shown.
    static void learnPlaces(u8* task)
    {
        if (s_placeKnown == 0xF) return;
        for (int a = 0; a < 4; a++) {
            if (s_placeKnown & (1 << a)) continue;
            u8* ar = area(task, a);
            u8* o = ar ? *(u8**)(ar + 0xB0) : NULL;
            if (!ar || s_hidden[a] || !isScnMdlObj(o)) {
                s_seenFrames[a] = 0;
                continue;
            }
            const float* m = (const float*)(*(u8**)(o + 0xC) + SCN_MDL_WORLD);
            const float* off = (const float*)(o + 0x3C);
            float s = m[0];
            if (!(s > 0.05f && s < 20.0f) || (m[3] == 0.0f && m[7] == 0.0f)) {
                s_seenFrames[a] = 0;
                continue;
            }
            float x = m[3] - s * off[0], y = m[7] - s * off[1];
            if (s_seenFrames[a] > 0 && absf(x - s_seenX[a]) < 0.01f && absf(y - s_seenY[a]) < 0.01f) {
                if (++s_seenFrames[a] >= PLACE_FRAMES) {
                    s_placeX[a] = x;
                    s_placeY[a] = y;
                    s_placeScale[a] = s;
                    s_placeKnown |= 1 << a;
                }
            } else {
                s_seenX[a] = x;
                s_seenY[a] = y;
                s_seenFrames[a] = 1;
            }
        }
        if (s_placeKnown != 0xF) return;
        // P+'s row: one height, 16 apart (as every build before Combo Mode has them). The hit
        // tests keep P+'s numbers there, and on any other row too (s_offRow false: Cobalt's,
        // 15 apart), where only the cards go to their own places.
        const float step = s_placeX[1] - s_placeX[0];
        for (int a = 1; a < 4; a++) {
            if (absf(s_placeY[a] - s_placeY[0]) > 0.5f || absf(s_placeX[a] - s_placeX[0] - 16.0f * a) > 0.5f)
                s_ownPlaces = true;
            if (absf(s_placeY[a] - s_placeY[0]) > 0.5f || absf(s_placeX[a] - s_placeX[0] - step * a) > 0.5f)
                s_offRow = true;
        }
        if (step < 14.0f || step > 17.0f) s_offRow = true;
        if (!s_ownPlaces) s_offRow = false;
    }

    // area+0x1B0 is the area's player number: the panel's colour when showTeam runs, but also
    // the buffer its character picture is loaded into (setCharPic), which its picture model
    // reads (found live: with the numbers of two areas swapped, neither showed its character).
    // So it stays the area's own, and is the slot's only while showTeam colours the panel.
    // showTeam also draws the area's picture (setCharPic, at its end), and P+'s AsyncRSP loads
    // pictures per player number (+0x1B0): drawn with the slot's number, the load went to that
    // player's picture and, when it was done, AsyncRSP drew it on the area with that number
    // (bug #22, 2026-10-15: a joiner at P3 saw P1's Mario on their own panel, and their own
    // costume changes did not show after that). So that picture is skipped (cssCharPic); the
    // area's picture is the same before and after, as no character or costume changes here.
    static void showTeamAt(u8* ar, int a)
    {
        u32 own = *(u32*)(ar + 0x1B0);
        u32 colour = !s_teams && OnlineMenu::localColourKey() >= 0 ? own : (u32)areaSlot(a);
        *(u32*)(ar + 0x1B0) = colour;
#ifdef WII_NATIVE
        // SHOW_TEAM is colour-only. Even when the slot matches, reloading
        // here can race the portrait just submitted by apply().
        g_cssPicHold = 1;
#else
        g_cssPicHold = own != colour ? 1 : 0;
#endif
        // Sitting out: showTeam draws a CPU's grey card (its kind for the call only).
        int kind = *(int*)(ar + AREA_PLAYER_KIND);
        if (s_grey[a]) *(int*)(ar + AREA_PLAYER_KIND) = KIND_CPU;
        SHOW_TEAM(ar);
        *(int*)(ar + AREA_PLAYER_KIND) = kind;
        g_cssPicHold = 0;
        *(u32*)(ar + 0x1B0) = own;
        // The player number on the card (its model Cplynm4, area+0xB4, on the texture of the port:
        // frame port + 1), which showTeam leaves at the area's own: Brawl Minus shows it behind the
        // portrait, and a joiner's card at P4 said P1 (2026-12-24).
        u8* number = *(u8**)(ar + 0xB4);
        if (isPtr((u32)number)) ((ObjFrameFn)0x800B7900)(number, (float)(areaSlot(a) + 1));
        if (a == 0) s_myTagShown = -2;   // showTeam printed the plate: the name again (myPlate)
    }

    // Where the cards are not in a row (s_offRow): the hand at x, y (the CSS's units, which are
    // the world's) in rect `r` of the card shown at `slot` (layout.h g_cardRects: 0 the card,
    // 1 its name plate, 2 its team flag).
    enum { CARD_RECT_CARD = 0, CARD_RECT_PLATE = 1, CARD_RECT_FLAG = 2 };
    static bool inCardRect(int slot, int r, float x, float y)
    {
        if (slot < 0 || slot > 3) return false;
        const float* rect = g_cardRects[r];
        float s = s_placeScale[slot];
        float cx = (x - s_placeX[slot]) / s, cy = (y - s_placeY[slot]) / s;
        return cx >= rect[0] && cx <= rect[1] && cy >= rect[2] && cy <= rect[3];
    }

    // Each area's coin (area+0x1AC, the object sel_char 0x8068628C returns; its model the MuObject
    // at +0x4, placed by its setPos offset, found live) waits on the area's own card while no
    // controller holds it (areas 1-3: area+0x1DC = -1), labelled with the area's number. It is
    // nobody's in a room (the local player's coin is area 0's, in the hand; the others' are on
    // their machines), and it stays at the area's own place, where another slot's card may be
    // shown. On Combo Mode's cards (s_offRow) it is drawn over the card's name plate: a joiner
    // at P2 saw area 1's "P2" coin over their own name, and the coin in their hand said P1 (board
    // card, 2026-12-13); on the host's screen every other card's name was under its coin. So
    // there those coins are put out of sight (an offset far above the screen: nothing moves a
    // coin that waits). P+'s row has them at the card's corner, under no name: as before.
    static const float COIN_AWAY_Y = 500.0f;
    static void hideParkedCoin(u8* ar)
    {
        if (*(int*)(ar + 0x1DC) != -1) return;
        u8* coin = *(u8**)(ar + 0x1AC);
        u8* model = isPtr((u32)coin) ? *(u8**)(coin + 0x4) : NULL;
        if (isScnMdlObj(model)) placeObj(model, 0.0f, COIN_AWAY_Y, true);
    }

    static void placeAreas(u8* task)
    {
        learnPlaces(task);
        for (int a = 0; a < 4; a++) {
            u8* ar = area(task, a);
            if (!ar) continue;
            int slot = areaSlot(a);
            int pa = a;   // its own place
            // The offset that puts its models at the slot's place (setPos units).
            float dx = (float)(slot - pa) * SLOT_POS, dy = 0.0f;
            if (s_ownPlaces) {
                dx = (s_placeX[slot] - s_placeX[pa]) / s_placeScale[pa];
                dy = (s_placeY[slot] - s_placeY[pa]) / s_placeScale[pa];
            }
            for (int i = 0; i < SLOT_OBJ_COUNT; i++) {
                int off = slotObjOffset(i);
                u8* o = *(u8**)(ar + off);
                // a MuObject: its +0xC is a g3d ScnMdl (vtable 0x804663C8)
                if (!isPtr((u32)o) || !isPtr(*(u32*)(o + 0xC)) || **(u32**)(o + 0xC) != 0x804663C8) continue;
                // A child moves with its parent, so its own offset stays 0 (the STOCKS box keeps
                // its own height). The name tag list's rows are given the list's offset by the
                // game when the list opens: put back, across and down (left down, P3's and P4's
                // rows were drawn a card's height under their list on Combo Mode's cards).
                if (off == (int)AREA_STOCK_BOX) placeObj(o, STOCK_BOX_DX);
                else if (slotChild(off)) placeObj(o, 0.0f, 0.0f, s_ownPlaces);
                else placeObj(o, dx, dy, s_ownPlaces);
            }
            u8* so = stateObj(ar);
            if (so) placeObj(*(u8**)(so + 0xC), dx, dy, s_ownPlaces);
            // the slot's colour (showTeam with the slot as the panel's colour, showTeamAt)
            if (s_colorShown[a] != slot) {
                s_colorShown[a] = slot;
                showTeamAt(ar, a);
                if (a > 0) s_shown[a].kind = 0xFF;
            }
            if (so && so[4] != slot) {
                so[4] = (u8)slot;
                if (a > 0) s_shown[a].kind = 0xFF;   // the state again, with its "P<n>"
                else s_meReadyShown = -1;
            }
            if (a > 0 && s_offRow) hideParkedCoin(ar);
        }
    }

    void setLocalSlot(int slot, bool inRoom)
    {
        s_localSlot = slot >= 0 && slot < 4 ? slot : 0;
        s_inRoom = inRoom;
    }
    int portOfArea(int a) { return areaSlot(a); }
    bool teamsShown() { return s_teams; }

    // The local panel's plate: `myName` is the name tag picked on it, else the account name
    // (Slippi shows the player's name; others see the account name on their panels). The tag's
    // controls go with the lock-in from area+0x1C8 (online_menu.cpp portValuesOf), and the tag
    // list (the plate's pencil) opens and picks as offline. Brawl prints the tag (or "PLAYER 1")
    // when a tag is picked or the list closes: ours goes back a few frames later.
    static void myPlate(u8* a0, const char* myName)
    {
        if (!myName || !myName[0]) return;
        u8* hand = *(u8**)(a0 + 0x1A8);
        int mode = isPtr((u32)hand) ? *(int*)(hand + 0xA4) : -1;
        // (showTeam prints the plate again too: the team is part of the key)
        int tag = (*(int*)(a0 + 0x1C8) & 0xFFFF) | ((*(int*)(a0 + 0x1C0) & 0xFF) << 16) | (s_teams ? 1 << 24 : 0) |
                  ((*(int*)(a0 + 0x1B0) & 0xF) << 25);
        // (P+'s L / R / Z on the player box print "PLAYER 1" too: after the colour, P+ presses the
        // panel's player kind button for it, which prints the plate)
        int colour = OnlineMenu::localColourKey();
        if (mode != s_myHandMode || tag != s_myTagShown || colour != s_myColourShown || strcmp(s_myPlate, myName) != 0) {
            s_myHandMode = mode;
            s_myTagShown = tag;
            s_myColourShown = colour;
            strncpy(s_myPlate, myName, NAME_SIZE - 1);
            s_myPlate[NAME_SIZE - 1] = 0;
            s_myPlateDelay = 3;
        }
        if (s_myPlateDelay > 0 && --s_myPlateDelay == 0) plate(a0, s_myPlate);
    }

    // The local player's own panel: "Ready" while locked in (the others see the same on theirs),
    // with the state object Brawl gives every area (area 0's is otherwise unused online).
    static void myReady(u8* a0, bool ready, bool teams, int myTeam)
    {
        u8* so = stateObj(a0);
        if (!so) return;
        int key = (ready ? 1 : 0) | (teams ? 2 : 0) | ((myTeam & 0xF) << 4) | (so[4] << 8);
        if (key != s_meReadyShown) {
            STATE_SET(so, ready ? ST_READY : ST_NONE);
            STATE_COLOR(so, teams && myTeam >= 0 && myTeam < PPOM::TEAM_COUNT ? TEAM_STATE_COLOR[myTeam] : so[4] & 3);
            u8* mo = *(u8**)(so + 0xC);
            u8* scn = isPtr((u32)mo) ? *(u8**)(mo + 0xC) : NULL;
            if (isPtr((u32)scn)) scn[0xD0] = scn[0xD1] = STATE_PRIORITY_FRONT;
            s_meReadyShown = key;
        }
        STATE_UPDATE(so);
    }

    // ---- Stock control ----------------------------------------------------------------------

    static u8* setRule()
    {
        u32 gg = *(u32*)0x805A00E0;
        if (!isPtr(gg)) return NULL;
        u32 r = *(u32*)(gg + 0x1C);
        return isPtr(r) ? (u8*)r : NULL;
    }

    // A box's count as the picker's close leaves it (sel_char text+0x184D4): its frames and area+0x1D0.
    static void showCount(u8* a, int n)
    {
        u8* box = *(u8**)(a + AREA_STOCK_BOX);
        if (!isPtr((u32)box)) return;
        for (int k = 0; k < 3; k++) BOX_FRAME[k](box, (float)n);
        *(int*)(a + AREA_STOCKS) = n;
    }

    static void deleteObj(u8* obj)
    {
        typedef void (*DelFn)(u8*, int);   // MuObject's virtual destructor (vtable +0x5C, entry +8)
        ((DelFn)(*(u32*)(*(u32*)(obj + 0x5C) + 8)))(obj, 1);
    }

    // Area i's box as the kind needs it: Brawl's HP box (made now) or the area's own (the HP box
    // deleted). Taken out of the area's scene group first (stockBoxes shows it again). Returns
    // whether the HP box is there.
    static bool hpBox(u8* task, int i, bool hp)
    {
        if (s_hpBoxTask != task) {   // (another CSS's: gone with it)
            for (int k = 0; k < 4; k++) s_ownBox[k] = NULL;
            s_hpBoxTask = task;
        }
        u8* a = area(task, i);
        u8* cur = a ? *(u8**)(a + AREA_STOCK_BOX) : NULL;
        if (!isPtr((u32)cur)) return false;
        if (hp == (s_ownBox[i] != NULL)) return hp;
        SHOW_STOCK_BOX(a, 0);
        if (!hp) {
            *(u8**)(a + AREA_STOCK_BOX) = s_ownBox[i];
            s_ownBox[i] = NULL;
            deleteObj(cur);
            return false;
        }
        u8* scn = *(u8**)(cur + 0x10);
        u8* obj = MU_CREATE(cur + 4, HP_BOX, isPtr((u32)scn) ? scn[0xD0] : 0x10, NULL, MENU_HEAP);
        if (!isPtr((u32)obj)) return false;
        CHANGE_ANIM(obj, HP_BOX_ANIM);
        void* anim = *(void**)(obj + 0x14);
        if (isPtr((u32)anim)) SET_UPDATE_RATE(anim, 0.0f);
        // As the area's set-up does (text+0x11CA0): its parts' visibility at frame 1 (0 hides them).
        SET_FRAME_VISIBLE(obj, 1.0f);
        // The area's calc-world callback the CSS gave its box (one of area+0x154's, text+0x14570;
        // ScnObj +0xD4, its timing and options +0xD8).
        u8* ours = *(u8**)(obj + 0x10);
        if (isPtr((u32)scn) && isPtr((u32)ours)) {
            *(u32*)(ours + 0xD4) = *(u32*)(scn + 0xD4);
            *(u32*)(ours + 0xD8) = *(u32*)(scn + 0xD8);
        }
        s_ownBox[i] = cur;
        *(u8**)(a + AREA_STOCK_BOX) = obj;
        return true;
    }

    void taskGone(u8* task)
    {
        if (task != s_hpBoxTask) return;
        for (int i = 0; i < 4; i++) {
            if (s_ownBox[i]) deleteObj(s_ownBox[i]);
            s_ownBox[i] = NULL;
        }
        s_hpBoxTask = NULL;
    }

    // A box's label: P+'s STOCKS, or "HP x10" for stamina's (a copy of it drawn with the game's
    // font) when Brawl's HP box could not be made (hpBox), the STOCKS box showing HP / 10.
    static void boxLabel(u8* a, bool hp)
    {
        u8* box = *(u8**)(a + AREA_STOCK_BOX);
        u8* mdl = isPtr((u32)box) ? *(u8**)(box + 8) : NULL;
        if (!isPtr((u32)mdl) || (!hp && !s_hpLabel)) return;
        if (!s_boxLabel) s_boxLabel = Labels::boundTexture(mdl, BOX_LABEL);
        if (!s_boxLabel) return;
        if (hp && !s_hpLabel) {
            s_hpLabel = Labels::copyTexture(s_boxLabel);
            if (s_hpLabel) {
                Labels::render(s_hpLabel, "HP x10", 2, 1, 78, 15, 0);   // (the box shows HP / 10)
                DCFlushRange(s_hpLabel, Labels::textureSize(s_hpLabel));
            }
        }
        if (hp && !s_hpLabel) return;
        u32 from[2] = {Labels::imageWord(s_boxLabel), s_hpLabel ? Labels::imageWord(s_hpLabel) : 0};
        Labels::bindTexture(box, BOX_LABEL, hp ? s_hpLabel : s_boxLabel, from, s_hpLabel ? 2 : 1);
    }

    // The local hand's picker closed, as the CSS closes it when the handicap mode goes off
    // (sel_char text+0x10874's loop).
    static void closePickers(u8* task)
    {
        int hands = *(int*)(task + TASK_HANDS);
        for (int i = 0; i < hands && i < 4; i++) {
            u8* h = HAND_OF(task, i);
            if (!isPtr((u32)h) || *(int*)(h + HAND_MODE) != HAND_MODE_PICKER) continue;
            int ai = *(int*)(h + HAND_AREA);
            HAND_CLOSE(h, 0, 0);
            u8* a = ai >= 0 && ai < 4 ? area(task, ai) : NULL;
            if (a) PICKER_CLOSE(a);
        }
    }

    // The boxes: the local panel's (the player picks there) and every taken slot's (the count that
    // player picked, once ready), with the room's stock control; the set rule's handicap mode and the
    // CSS's own (task+0x5CC) follow it, as P+'s rules menu leaves them.
    static void stockBoxes(u8* task, const PanelView views[3], int kind, int lockedStocks)
    {
        const bool on = kind != BOX_NONE;
        const bool hp = kind == BOX_HP;
        u8* rule = setRule();
        u8 mode = kind == BOX_STOCKS ? HANDICAP_STOCK_CONTROL : 0;
        if (rule && rule[5] != mode) rule[5] = mode;
        // The box's kind changed (stamina on or off): Brawl's stamina flag, the boxes shown again
        // and the local pick of the new kind back on its box.
        const bool kindChanged = kind != s_boxKind;
        if (kindChanged) {
            closePickers(task);
            task[TASK_STAMINA] = hp ? 1 : 0;
            for (int i = 0; i < 4; i++) {
                if (s_boxShown[i] == 1) {
                    u8* a = area(task, i);
                    if (a) SHOW_STOCK_BOX(a, 0);
                }
                hpBox(task, i, hp);
                s_boxShown[i] = -1;
            }
            s_boxKind = kind;
        }
        // (The CSS shows or takes away every box itself when P+'s rules menu closes with another
        // mode than task+0x5CC, e.g. the host's style change to time: then all of them again.)
        if (*(int*)(task + TASK_HANDICAP_MODE) != mode) {
            if (!on) closePickers(task);
            *(int*)(task + TASK_HANDICAP_MODE) = mode;
            for (int i = 0; i < 4; i++) s_boxShown[i] = -1;
        }
        s_stockControl = on;
        for (int i = 0; i < 4; i++) {
            u8* a = area(task, i);
            if (!a) continue;
            const PanelView* v = i > 0 ? &views[i - 1] : NULL;
            bool taken = v && (v->kind == PV_CHOOSING || v->kind == PV_READY || v->kind == PV_IN_GAME ||
                               v->kind == PV_RESULTS);
            int want = on && (i == 0 || taken) ? 1 : 0;
            if (s_boxShown[i] != want) {
                SHOW_STOCK_BOX(a, want);
                u8* box = *(u8**)(a + AREA_STOCK_BOX);
                if (want && isPtr((u32)box)) {
                    float* pos = (float*)(box + 0x3C);   // its offset (placeAreas keeps y)
                    if (pos[1] != STOCK_BOX_DY) {
                        float p[3] = {pos[0], STOCK_BOX_DY, pos[2]};
                        typedef void (*SetPosFn)(u8*, float*);
                        ((SetPosFn)0x800B6838)(box, p);
                    }
                }
                s_boxShown[i] = want;
                s_boxCount[i] = -1;
                // A new CSS (after a game) starts with no pick: the player's own comes back (an HP
                // box with none yet: 150, the match's own).
                int mine = hp ? (s_myHp ? s_myHp / 10 : HP_DEFAULT_PICK) : s_myStocks;
                if (want && i == 0 && mine && (kindChanged || *(int*)(a + AREA_STOCKS) == 0)) showCount(a, mine);
            }
            if (!want) continue;
            if (s_hpBoxTask != task || !s_ownBox[i]) boxLabel(a, hp);
            if (i == 0) {
                int n = *(int*)(a + AREA_STOCKS);
                // Locked in: the pick the lock-in carries (Brawl's picker still opened while ready).
                if (lockedStocks >= 0 && n != lockedStocks) showCount(a, n = lockedStocks);
                if (hp) {
                    if (n >= 1 && n * 10 <= PPOM::MAX_PICKED_HP) s_myHp = (u16)(n * 10);
                } else if (n >= 0 && n <= PPOM::MAX_PICKED_STOCKS) {
                    s_myStocks = (u8)n;
                }
            } else if (s_boxCount[i] != v->stocks) {
                showCount(a, v->stocks);
                // The HP box at 0 shows a "1" (its hundreds for 1000): hidden until they pick.
                if (s_hpBoxTask == task && s_ownBox[i])
                    SET_FRAME_VISIBLE(*(u8**)(a + AREA_STOCK_BOX), v->stocks ? 1.0f : 0.0f);
                s_boxCount[i] = v->stocks;
            }
        }
    }

    // Also off the CSS: the stage picker locks in again on the stage select with the pick (bug
    // #35, 2026-10-16), where reset() has turned s_stockControl off; with it here that lock-in
    // carried 0, the rules' stocks. The caller checks the rules (roomStockControl).
    u8 myStocks() { return s_myStocks; }
    u16 myHp() { return s_myHp; }

    bool handOnMyStocks()
    {
        u8* task = cssTask();
        u8* a0 = task ? area(task, 0) : NULL;
        u8* hand = a0 ? *(u8**)(a0 + 0x1A8) : NULL;
        return s_stockControl && isPtr((u32)hand) && *(int*)(hand + HAND_BUTTON) == BUTTON_STOCK_BOX;
    }

    void tick(const PanelView views[3], bool teams, int myTeam, int myStars, const char* myName, bool meReady,
              int boxKind, int lockedStocks, bool meSittingOut)
    {
        u8* task = cssTask();
        if (!task) return;
        if (task != s_task) {
            reset();
            s_task = task;
        }
        u8* a0 = area(task, 0);
        if (WordButtons::artlessCss(task)) stateArt(task);
        else
            for (int i = 0; i < 4; i++) s_stateArt[i] = false;
        // Each area's state model (they share one MDL0; each has its own ScnMdl).
        for (int i = 0; i < 4; i++) {
            u8* ai = area(task, i);
            if (ai) labelSeeking(ai, i, i > 0 && views[i - 1].kind == PV_RESULTS);
        }
        // P+'s team battle with the players' own costumes (task+0x5CB = 2; 0 is Brawl's, every
        // player in the team's): P+'s setCharPic (0x80571350) and AsyncRSP (the picture it draws
        // when a load is done) give a team battle's pictures the team's costume unless it is 2.
        // Without it a team room's panels showed the team's costumes, and the local player's
        // costume changes (X / Y) not at all (bug #22, 2026-10-15).
        if (teams) task[0x5CB] = 2;
        placeAreas(task);
        // The team battle look: Brawl's own (task+0x5C8), with the flag on each panel; the local
        // player changes team with A on their own panel or its flag (OnlineMenu's tickRoom and
        // cssPanelClick), the costume with X / Y, as in P+'s rainbow TEAM BATTLE.
        bool wasTeams = task[0x5C8] != 0;
        // P+'s slot colours keep the CSS's team battle switch in a byte of their own (0x804E0304:
        // 8 off, 0x10 on, the line offset their colour code reads, value or default), set where
        // Brawl's CSS switches it (0x8068EDA8), which this one bypasses. With it off in a team
        // room, every card of a team was drawn in its team port's line at its value, P1's for the
        // red team, which the local player's L / R / Z step: a red player's colour change
        // recoloured their partner's card too (Sarah's board, 2026-10-31). On, as offline: L / R
        // / Z leave the colour and the cards are in the teams' colours, as the match draws them.
        if (OnlineMenu::localColourKey() >= 0) *(u8*)0x804E0304 = teams ? 0x10 : 0x08;
        if (wasTeams != teams || s_teams != teams) {
            task[0x5C8] = teams ? 1 : 0;
            s_teams = teams;
            for (int i = 0; i < 4; i++) {
                u8* a = area(task, i);
                if (a) showTeamAt(a, i);
                if (i > 0) s_shown[i].kind = 0xFF;   // redraw the others' pictures for it
            }
            s_myTeamShown = -1;
        }
        if (teams && a0 && myTeam >= 0 && myTeam < PPOM::TEAM_COUNT && myTeam != s_myTeamShown) {
            *(u32*)(a0 + 0x1C0) = (u32)myTeam;
            showTeamAt(a0, 0);
            s_myTeamShown = myTeam;
        }
        if (a0 && myStars != s_myStarsShown) {
            showStars(a0, myStars);
            s_myStarsShown = myStars;
        }
        // Sitting out: the local card grey with "SIT OUT" on its plate, as the others see it.
        if (a0 && (int)meSittingOut != s_meSitShown) {
            setGrey(a0, 0, meSittingOut);
            s_meSitShown = meSittingOut ? 1 : 0;
        }
        if (a0) myPlate(a0, meSittingOut ? SIT_OUT_PLATE : myName);
        if (a0) myReady(a0, meReady && !meSittingOut, teams, myTeam);
        for (int i = 0; i < 3; i++) apply(task, i + 1, views[i], teams);
        stockBoxes(task, views, boxKind, lockedStocks);
    }

    u8 resultsBadges() { return s_resultsOn; }

    void opponentResults(bool on)
    {
        static u8* s_shownTask = NULL;   // the CSS whose first box says it
        u8* task = cssTask();
        if (!task || (!on && s_shownTask != task)) return;
        u8* a = area(task, 1);
        u8* so = a ? stateObj(a) : NULL;
        u8* obj = so ? *(u8**)(so + 0xC) : NULL;
        u8* mdl = isPtr((u32)obj) ? *(u8**)(obj + 8) : NULL;
        if (!isPtr((u32)mdl) || *(u32*)mdl != 0x4D444C30 || !Labels::boundTexture(mdl, STATE_LABELS[1].tex)) return;
        if (s_shownTask != task) s_resultsOn = 0;
        const int want = on ? ST_SELECTING : ST_SEEKING;
        if (*(int*)(so + 8) != want) STATE_SET(so, want);
        resultsLabel(mdl, obj, 1, on);
        s_shownTask = on ? task : NULL;
    }

    // Which of the other players' panels (1-3) the local hand points at, -1 none. The hand's
    // position is muSelCharHand +0x90 (x) / +0x94 (y), in the CSS's own units (found live:
    // about 31 pixels a unit in a 2484-wide screenshot; x 0 is the screen's middle, y up); the four
    // panels are centred at about x -22, -7, 8, 23, from y -1.5 (their top) to -20 (the plates).
    static const u32 HAND_X = 0x90, HAND_Y = 0x94;
    // muSelCharHand +0x80: what the hand is over (2 a character of the grid, 3 the player's own
    // placed coin, 6 the coin going up into the hand, 7 a character with the coin in the hand,
    // 8 the coin going down).
    static const u32 HAND_TARGET = 0x80;
    static const int HAND_ON_GRID = 2, HAND_ON_COIN = 3, HAND_TAKING_COIN = 6, HAND_ON_GRID_HOLDING = 7,
                     HAND_PLACING_COIN = 8;
    static const float PANEL_X0 = -22.0f, PANEL_STEP = 15.0f, PANEL_HALF = 7.0f;
    static const float PANEL_TOP = -1.5f, PANEL_BOTTOM = -20.0f;

    void setMyCostume(int css, int costume)
    {
        u8* task = cssTask();
        u8* a = task ? area(task, 0) : NULL;
        if (!a) return;
        if (css < 0 || css >= Build::CSS_IDS || css == CSS_NONE || css == 0x29) return;
        *(u32*)(a + 0x1BC) = (u32)costume;
        SET_CHAR_PIC(a, css, 1, costume, 0, *(u32*)(a + 0x1C0), 0);
    }

    void showMyDraw(int css, int costume)
    {
        u8* task = cssTask();
        u8* a = task ? area(task, 0) : NULL;
        if (!a) return;
        setChar(a, css);
        *(u32*)(a + 0x1BC) = (u32)costume;
        SET_CHAR_PIC(a, css, 1, costume, 0, *(u32*)(a + 0x1C0), 0);
    }

    // The local player's own team flag (Brawl's, top left of the panel, drawn in a team battle):
    // A on it picks the next team. The flag is no hand target of Brawl's (the panel below it,
    // target 0x1B from y -6 down, picks the next team too: OnlineMenu's cssPanelClick), so
    // the plugin hit-tests the flag's upper part: found live, x -29.5..-23, y -6..-2.5.
    bool handOverMyFlag()
    {
        u8* task = cssTask();
        if (!task || !s_teams) return false;
        u8* a0 = area(task, 0);
        u8* hand = a0 ? *(u8**)(a0 + 0x1A8) : NULL;
        if (!isPtr((u32)hand)) return false;
        if (s_offRow) return inCardRect(s_localSlot, CARD_RECT_FLAG, *(float*)(hand + HAND_X), *(float*)(hand + HAND_Y));
        float x = *(float*)(hand + HAND_X) - PANEL_STEP * s_localSlot, y = *(float*)(hand + HAND_Y);
        return x >= PANEL_X0 - 7.5f && x <= PANEL_X0 - 1.0f && y > -6.0f && y <= -2.5f;
    }

    // A card's name plate under the hand. Offline the plate is Brawl's hand button 0x1D (a slot to
    // player / CPU / none) and the pencil's backdrop around it, left of it and below it, is 0x1C
    // (the name tags); on the Wi-Fi CSS the local card's plate and backdrop are both 0x1C and the
    // others' cards have no button there. So the plate is hit-tested here, where offline has 0x1D
    // (found live, harness probes 2026-10-23, a quarter unit apart: x -27.5..-15.5 on P1's card, a
    // slot 16 further on each, y -17.75..-21; the backdrop x -34..-27.75 beside it and from
    // y -21.25 down to the hand's lowest, -21.5, under it to x -16). The backdrop keeps opening
    // the name tags (the user's, 2026-10-23: the plate reached into the strip below, and they sat
    // out going to change their tag), and the hand on anything else of Brawl's (the tag list's
    // rows) is not on a plate.
    //
    // Where the plates are is the build's card art, which nothing in the game says: layout.h's
    // g_cardPlates (P1's plate's middle, the step to the next card's, half its width), P+'s card
    // (the pencil in a strip left of the plate: above) unless the build's entry of mm's games
    // table has its own (`layout.cardPlates`; docs/design/pplus-mods.md section 3). Cobalt has
    // Brawl's own card: the pencil stands at the plate's right end, inside the game's one button
    // (0x1C from x -27 to -16 on P1's card, and nothing left of it), so there the plate is the
    // name alone, x -26.9..-18.3, and the pencil right of it opens the name tags (with P+'s
    // numbers an A on Cobalt's pencil sat the player out).
    static const int BUTTON_TAGS = 0x1C;
    static const float PLATE_TOP = -17.75f, PLATE_BOTTOM = -21.1f;
}


namespace RoomCss {
    int plateUnderHand()
    {
        u8* task = cssTask();
        if (!task) return -1;
        u8* a0 = area(task, 0);
        u8* hand = a0 ? *(u8**)(a0 + 0x1A8) : NULL;
        if (!isPtr((u32)hand)) return -1;
        // Not with the STOCKS box's picker open (hand mode 5): the hand's button then reads 0
        // wherever it is, and the A that takes the pick, with the hand on the box's lower edge
        // (y -17.78, found by the stock control test on Cobalt), was an A on the plate below: it
        // sat the player out.
        if (*(int*)(hand + HAND_MODE) == HAND_MODE_PICKER) return -1;
        int button = *(int*)(hand + HAND_BUTTON);
        if (button != 0 && button != BUTTON_TAGS) return -1;
        float x = *(float*)(hand + HAND_X), y = *(float*)(hand + HAND_Y);
        if (s_offRow) {
            for (int i = 0; i < 4; i++) {
                if (inCardRect(i, CARD_RECT_PLATE, x, y)) return i;
            }
            return -1;
        }
        if (y > PLATE_TOP || y < PLATE_BOTTOM) return -1;
        const float* plates = g_cardPlates;
        for (int i = 0; i < 4; i++) {
            float dx = x - (plates[0] + plates[1] * i);
            if (dx >= -plates[2] && dx <= plates[2]) return i;
        }
        return -1;
    }

    // The hand on the local card's player box (pencil and plate, Brawl's button 0x1C), where P+'s
    // slot colour hook (0x8068B168) steps the player's colour with L / R and resets it with Z.
    bool handOnMyPlayerBox()
    {
        u8* task = cssTask();
        u8* a0 = task ? area(task, 0) : NULL;
        u8* hand = a0 ? *(u8**)(a0 + 0x1A8) : NULL;
        return isPtr((u32)hand) && *(int*)(hand + HAND_BUTTON) == BUTTON_TAGS;
    }

    // The same for the room's own L / R, asked every frame: the hand is still on the box while it
    // waits after a colour step. P+'s hook makes the step a press of the box, and after a press
    // Brawl's hand reads no button and no target for about 14 frames wherever it is, so the next L
    // or R within them was off the box and switched the room (bug report #1014). Over a character
    // or another button it is off the box at once.
    static const u32 BOX_WAIT = 20;
    static u32 s_boxFrame = 0;   // the last frame the hand read the box, 0 none
    bool handStaysOnMyPlayerBox()
    {
        const u32 now = PPOM::g_block.debug.frames;
        if (handOnMyPlayerBox()) {
            s_boxFrame = now;
            return true;
        }
        u8* task = cssTask();
        u8* a0 = task ? area(task, 0) : NULL;
        u8* hand = a0 ? *(u8**)(a0 + 0x1A8) : NULL;
        if (!isPtr((u32)hand) || *(int*)(hand + HAND_BUTTON) != 0 || *(int*)(hand + HAND_TARGET) != 0) s_boxFrame = 0;
        return s_boxFrame != 0 && now - s_boxFrame <= BOX_WAIT;
    }

    int panelUnderHand()
    {
        u8* task = cssTask();
        if (!task) return -1;
        u8* a0 = area(task, 0);
        u8* hand = a0 ? *(u8**)(a0 + 0x1A8) : NULL;
        if (!isPtr((u32)hand)) return -1;
        float x = *(float*)(hand + HAND_X), y = *(float*)(hand + HAND_Y);
        // On the player's own coin, or with the coin on its way up or down, the hand is not on a
        // card: A takes the coin up. The coin put down on a grid's lowest row can lie over a card
        // (Cobalt's, about 4 units square), and the host's A on it opened or closed that card's
        // slot instead (bug report #667, Cobalt X).
        const int target = *(int*)(hand + HAND_TARGET);
        if (target == HAND_ON_COIN || target == HAND_TAKING_COIN || target == HAND_PLACING_COIN) return -1;
        // Cards out of a row stand clear of the grid (Combo Mode's beside it, where the hand's
        // target reads as the grid's over the cards too): the card's rect alone.
        if (s_offRow) {
            for (int i = 0; i < 4; i++) {
                if (i != s_localSlot && inCardRect(i, CARD_RECT_CARD, x, y)) return i;
            }
            return -1;
        }
        if (y > PANEL_TOP || y < PANEL_BOTTOM) return -1;
        // On a character of the grid the hand is not on a panel: a mod's grid has more rows than
        // P+'s (Cobalt's seven reach y -2.6, under the panels' top, and its grid is the hand's
        // target down to y -5), and an A on its last row was taken as an A on the panel there, so
        // those characters could not be picked in a room (2026-11-15, and again from 2026-12-12 to
        // bug report #667, while Cobalt's row was hit-tested as Combo Mode's cards).
        if (target == HAND_ON_GRID || target == HAND_ON_GRID_HOLDING) return -1;
        for (int i = 0; i < 4; i++) {
            if (i == s_localSlot) continue;   // the player's own
            float cx = PANEL_X0 + PANEL_STEP * i;
            if (x > cx - PANEL_HALF && x < cx + PANEL_HALF) return i;
        }
        return -1;
    }
}
