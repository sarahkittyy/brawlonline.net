// Legal stages only on P+'s stage select, with the SSS's existing unavailable state (the design's
// plan for 5.4 row 5). Slippi parity: Direct's loser picks freely, so nothing turns this on yet;
// kept, behind a debug flag, for Ranked's strike / counterpick steps.
//
// The existing state is P+ v3.2's own Stage Striking (Source/Project+/Random.asm, "Stage Striking
// & Page Switch"): a per-page bit table STAGE_STRIKE_TABLE (0x8042C822, 5 pages x 6 bytes:
// u16 positions 31.., u32 positions 0..30, bit = page position). P+'s buttonProc hook
// (sel_stage+0x4EE8 = 0x806B586C) draws a struck icon with the icon's second texture set (frame
// +400: greyed with a white X), redraws the whole page when PAGE_INDEX (0x8042C821) differs from
// CURRENT_PAGE (0x80496000), and every frame without A it drops the selection (task+0x248 = -1,
// no highlight, blank preview) while the cursor is on a struck icon. P+'s random
// (selectSequential, CODE @ 0x806B7638) draws from "random switch AND NOT struck".
//
// A room's loser (no set; SESSION RoomPlay / RoomStages, v7) picks on it with the room's stages:
// from the list (CHOICE_LOSER_PICKS_LIST) they are the only ones offered, as below; any stage
// (CHOICE_LOSER_PICKS) only P+'s random (START) draws from them (the random switch alone is set).
//
// While the restriction is on (CFG_SSS_LEGAL, Ranked's steps, a room's list; see active()):
//  - H1 sel_stage+0x4EDC (`lwz r3,0x13C(r1)`, the pressed buttons, just before P+'s two hooks):
//    the strike table = NOT allowed on every page, the random switch (RSS_EXDATA pages) = allowed
//    (saved, put back once the stage select is gone), PAGE_INDEX = 0xFF when the table changed so
//    P+ redraws; B and X are taken out of r3 so P+'s hook neither clears the strikes (B) nor
//    strikes more (X, X on RANDOM).
//  - H2 sel_stage+0x525C (`lwz r26,0x248(r29)`, A/START on a stage): a stage that is not allowed
//    reads as "no selection" (-1). P+'s per-frame check alone misses the frame the cursor enters
//    a struck icon: setHover (+0x5C00, run before buttonProc) sets +0x248 and an A on that same
//    frame took the struck stage (verified live). With -1, A does nothing and START picks random.
//  - H3 sel_stage+0x54C0 (`lwz r3,0x24C(r29)`, A/START on the stage-builder / custom-list page,
//    where P+ draws no strikes): no selection, except an entry of P+'s secret stage lists (below,
//    secretPick), which is a pick of its stage as A on the stage is.
//  - H4 sel_stage+0x4CF4 (`lis r3,0x805A`, B leaves the stage select): P+ (StageFiles.asm
//    0x806B5684) does not leave while anything is struck; clear the table first so B still goes
//    back to the CSS.
// The tick puts the player's random switch back and clears the strike table once the scene is no
// longer scSelStage (P+'s screenless random also reads the table).
#include <sy_core.h>
#include <string.h>
#include <mu/mu_msg.h>

#include "build.h"
#include "layout.h"
#include "online.h"
#include "online_menu.h"
#include "ppom.h"
#include "sss_cursors.h"
#include "stage_legal.h"

extern "C" {
    extern u8 g_onlineCss;
    extern u8 g_onlinePickStage;
    // Tests (PPOnlineMain.map): page setups, set pages, the last setup's outcome (0 the set's
    // page, 1 no set step, 2 inactive, 3 no lists, 4 the custom page, 5 no stage on P+'s pages,
    // 7 more stages than one page lays out), P+'s pages put back.
    __attribute__((used)) u32 g_sssPage[4];
    // Tests: stage builder pages an online stage select turned past (StageLegal::builderPage).
    __attribute__((used)) u32 g_sssBuilderSkips;
    // Tests: pages whose strike art this file drew (StageLegal::drawStrikes).
    __attribute__((used)) u32 g_sssStrikeDraws;
}

namespace StageLegal {

    // The build's tables (Build::stage*, build.cpp: P+ v3.2's at 0x8042C4E8.., REX's older design
    // elsewhere). The random switch: page p at +6p {u16 positions 31.., u32 0..30}; the strike
    // table the same; the page index the page P+'s strike art was last drawn for; bit 0 of the
    // bonus byte lets P+'s random draw a custom (stage builder) stage. 0 for a build whose tables
    // are not where its design keeps them: nothing of them is written.
    const u32 CURRENT_PAGE = Build::STAGE_CURRENT_PAGE;
    static const int PAGES = Build::STAGE_PAGES;
    static const int PAGE_BYTES = PAGES * 6;

    // P+ v3.2's legal list (Switch00.rss "Default", docs/game-code.md section 11), srStageKind.
    static const u8 PPLUS_LEGAL[] = {0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x09, 0x0C,
                                     0x0D, 0x1C, 0x1F, 0x21, 0x23, 0x2D, 0x2E};
    static u8 s_kinds[64];
    static int s_count = -1;            // -1: P+'s legal list

    static u8 s_savedSwitch[PAGE_BYTES];
    static u8 s_savedBonus = 0;
    static bool s_switchSaved = false;

    void setList(const u8* kinds, int n)
    {
        if (!kinds || n <= 0) { s_count = -1; return; }
        if (n > (int)sizeof(s_kinds)) n = sizeof(s_kinds);
        memcpy(s_kinds, kinds, n);
        s_count = n;
    }

    // SESSION's stage comes from the host's machine (another player's): only a stage this stage
    // select offers reaches the match setup. P+'s page table lists the slots of each page, the
    // slot table their srStageKind.
    bool selectableKind(int kind)
    {
        if (kind <= 0 || kind > 0xFF) return false;
        for (int p = 0; p < PAGES; p++) {
            for (int i = 0; i < Build::stagePageCount(p); i++) {
                if (Build::stageKindOfSlot(Build::stageSlotAt(p, i)) == kind) return true;
            }
        }
        return false;
    }

    bool allowedKind(int kind)
    {
        const u8* k = s_count < 0 ? PPLUS_LEGAL : s_kinds;
        int n = s_count < 0 ? (int)sizeof(PPLUS_LEGAL) : s_count;
        for (int i = 0; i < n; i++) if (k[i] == kind) return true;
        return false;
    }

    // Not used by any online mode today. Slippi restricts no stage select: Direct's loser picks
    // any stage, Unranked (and Teams game 1) draw from the server's list without a stage select,
    // and only Ranked has its own strike screen (design 5.4 rows 5-6, coordinator's correction
    // 2026-10-07). This is the mechanism a Ranked strike / counterpick step can drive later
    // (setList with the server's list); for now only the debug flag turns it on.
    // Ranked's stage steps (OnlineMenu::rankedStep, Dolphin's GameSetup): the stage select shows
    // the stages still selectable and greys the rest with P+'s own strike art, only the player
    // whose turn it is strikes (X) or picks (A), and the rule line says whose turn it is.
    static const PPOM::GameStep* ranked()
    {
        return g_onlinePickStage ? OnlineMenu::rankedStep() : NULL;
    }

    bool roomPicksFromList()
    {
        const PPOM::Session& se = PPOM::g_block.session;
        return OnlineMenu::roomCss() && se.play.valid && se.play.bestOf == 0 &&
               se.play.stageChoice == PPOM::CHOICE_LOSER_PICKS_LIST;
    }

    // A room loser's stage select (a set's is run by its steps, as Ranked's): the room's stages as
    // the list (setList), and how they apply. An older mm sends no stages: P+'s own stage select.
    enum { ROOM_NONE, ROOM_RANDOM, ROOM_LIST };
    static int roomPick()
    {
        if (!g_onlinePickStage || OnlineMenu::stepsDecideStage() || !OnlineMenu::roomCss()) return ROOM_NONE;
        const PPOM::Session& se = PPOM::g_block.session;
        if (!se.play.valid) return ROOM_NONE;
        u8 kinds[sizeof(s_kinds)];
        int n = 0;
        for (int id = 1; id < 256 && n < (int)sizeof(kinds); id++) {
            if (PPOM::stageBit(se.stages.starters, id) || PPOM::stageBit(se.stages.counterpicks, id)) kinds[n++] = (u8)id;
        }
        if (n == 0) return ROOM_NONE;
        setList(kinds, n);
        return roomPicksFromList() ? ROOM_LIST : ROOM_RANDOM;
    }

    bool active()
    {
        return (PPOM::g_block.debug.cfg & PPOM::CFG_SSS_LEGAL) != 0 || ranked() != NULL || roomPick() == ROOM_LIST;
    }

    // X strikes a stage: a set's strike step (Ranked's, a room set's; X out of turn is refused, as
    // the step's line says), or, where this file restricts nothing, P+'s own striking, which runs
    // while gfSceneManager +0x284 is 1 (Versus; an online stage select opens with 0). On a room
    // loser's list the stages off it are struck and X does nothing.
    bool xStrikes()
    {
        if (active()) {
            const PPOM::GameStep* st = ranked();
            return st && st->active && st->type == PPOM::STEP_STRIKE;
        }
        u32 mgr = *(u32*)0x805A0060;
        return mgr >= 0x80000000 && mgr < 0x81800000 && *(int*)(mgr + 0x284) == 1;
    }

    // The stage select's message object: created by sel_stage+0xC38 (43 windows); window 0 is its
    // rule line ("4 VERSUS"), printed by sel_stage+0x635C.
    static MuMsg* s_sssMsg = NULL;
    static bool s_sssDirty = false;
    static char s_sssText[64];

    void onMsgCreate(MuMsg* m, u32 caller)
    {
        if (caller == 0x806B15BC) s_sssMsg = m;
    }

    void onSssPrint(u32 caller)
    {
        if (caller == 0x806B6CE0) s_sssDirty = true;
    }

    // Every frame of a ranked stage select: whose turn it is, in the header strip on the
    // "STAGE SELECT" line (window 0 of the stage select's message object, moved there: it is
    // otherwise a line left of the stage icons that P+'s layout hides behind them).
    static void showTurn(const char* text)
    {
        if (!s_sssMsg || !text[0]) return;
        // Where it goes on this build (layout.h g_sssLine: P+'s header strip, on the "STAGE
        // SELECT" line, or the build's own from its entry of mm's games table). The window is
        // laid out when it is printed, so a place that changed prints the line again.
        static float s_place[5];
        const float* place = g_sssLine;
        bool moved = false;
        for (int i = 0; i < 5; i++) {
            if (s_place[i] != place[i]) moved = true;
            s_place[i] = place[i];
        }
        if (!s_sssDirty && !moved && strcmp(text, s_sssText) == 0) return;
        strncpy(s_sssText, text, sizeof(s_sssText) - 1);
        s_sssDirty = false;
        float* ws = (float*)*(u32*)((u8*)s_sssMsg + 0xC);   // WindowSetting 0: x1 y1 x2 y2 at +4
        ws[1] = place[0];
        ws[2] = place[1];
        ws[3] = place[2];
        ws[4] = place[3];
        ws[12] = ws[13] = place[4];                         // scaleX, scaleY (+0x30)
        // Its colour: the build's text colour (layout.h g_cssText [0..2]). P+'s white keeps the
        // window's own; a build with light art (vBrawl) has a dark one (board card, 2026-12-08:
        // vBrawl's "Strike 1 stage" was white on its white stage select).
        u8 rgb[3];
        for (int i = 0; i < 3; i++) {
            float v = g_cssText[i];
            rgb[i] = v <= 0.0f ? 0 : v >= 255.0f ? 0xFF : (u8)v;
        }
        if ((rgb[0] & rgb[1] & rgb[2]) != 0xFF) s_sssMsg->setFontColor(0, rgb[0], rgb[1], rgb[2], 0xFF);
        s_sssMsg->printf(0, "%s", text);
    }

    // The last online game's stage (srStageKind, 0 none yet): a random pick on the stage select
    // never draws it while another stage is left, as P+'s random never draws the stage it drew
    // last (bug report #610: the same stage came up at random twice in a row). P+'s own random
    // (START where the loser picks) gets it as its last draw; the draws here leave it out. For
    // the whole time the game runs, as P+ keeps its own from the boot on.
    static u8 s_lastKind = 0;

    void notePlayed(int kind)
    {
        if (kind <= 0 || kind > 0xFF) return;
        s_lastKind = (u8)kind;
        const u32 last = Build::stageRandomLast();
        if (!last) return;
        for (int p = 0; p < PAGES; p++) {
            for (int i = 0; i < Build::stagePageCount(p); i++) {
                const int slot = Build::stageSlotAt(p, i);
                if (Build::stageKindOfSlot(slot) == kind) { *(u8*)last = (u8)slot; return; }
            }
        }
    }

    // `kinds` without the last game's stage, unless it is the only one.
    static int withoutLast(u8* kinds, int n)
    {
        int m = 0;
        for (int i = 0; i < n; i++) {
            if (kinds[i] != s_lastKind) kinds[m++] = kinds[i];
        }
        return m > 0 ? m : n;
    }

    // Anyone picks: START (or A on RANDOM) picks a random stage of the room's (its starters and
    // counterpicks on P+'s pages; none: P+'s legal list), as P+'s random keeps to them where the
    // loser picks any stage. This machine's own draw (the menus' random numbers are not the
    // match's), sent as the player's pick.
    void anyoneRandom()
    {
        if (OnlineMenu::anyoneSss() != OnlineMenu::ANY_PICKING) return;
        const PPOM::Session& se = PPOM::g_block.session;
        u8 kinds[64];
        int n = 0;
        for (int id = 1; id < 256 && n < (int)sizeof(kinds); id++) {
            if ((PPOM::stageBit(se.stages.starters, id) || PPOM::stageBit(se.stages.counterpicks, id)) && selectableKind(id))
                kinds[n++] = (u8)id;
        }
        for (u32 i = 0; n == 0 && i < sizeof(PPLUS_LEGAL); i++) {
            if (selectableKind(PPLUS_LEGAL[i])) kinds[n++] = PPLUS_LEGAL[i];
        }
        if (n == 0) return;
        n = withoutLast(kinds, n);
        static u32 seed = 0;
        seed = seed * 1664525u + 1013904223u + PPOM::g_block.debug.frames * 2654435761u;
        OnlineMenu::anyonePick(kinds[(seed >> 16) % (u32)n], OnlineMatch::sssAsl());
    }

    // A set's pick (GP_COMPLETE_STEP): {kind, the asl byte, aslHigh} (PPOM::aslWord). A Dolphin
    // from before aslHigh reads the first two.
    static void postPick(u8 kind, u16 asl)
    {
        u8 k[3] = {kind, (u8)asl, (u8)(asl >> 8)};
        PPOM::post(PPOM::CMD_GP_COMPLETE_STEP, k, 3);
    }

    // A random stage of a set's pick step (A on RANDOM): this machine's own draw among the step's
    // selectable stages this stage select has, sent as the player's pick.
    static void stepRandom(const PPOM::GameStep* st)
    {
        u8 kinds[40];
        int n = 0;
        const int count = st->nKinds > 40 ? 40 : st->nKinds;
        for (int i = 0; i < count; i++) {
            if (selectableKind(st->kinds[i])) kinds[n++] = st->kinds[i];
        }
        if (n == 0) return;
        n = withoutLast(kinds, n);
        static u32 seed = 0;
        seed = seed * 1664525u + 1013904223u + PPOM::g_block.debug.frames * 2654435761u;
        postPick(kinds[(seed >> 16) % (u32)n], OnlineMatch::sssAsl());
    }

    int kindAt(int page, int pos)
    {
        if (page < 0 || page >= PAGES || pos < 0) return -1;
        return Build::stageKindOfSlot(Build::stageSlotAt(page, pos));
    }

    // P+'s secret stages (bug report #338, P+ v3.2 Net-StageFiles.asm "SSS Stage Lists and Alt
    // Stage Display"): holding L or R on a stage loads that stage's list (pointPointer:
    // g_muSelectStageFileTask lists `stagelist/<kind>_L/` or `_R/` on the card, STAGELIST_KIND /
    // STAGELIST_TYPE say which, the file task's +0x58 bit 0x40 once listed, +0x60 its entries), and
    // START with L / R on that stage opens it on the custom page (buttonProc hook at 0x806B5C60,
    // task+0x605A the page it came from, 0xFF on no list). An entry taken there plays the stage
    // with ASL 0x8000 + its index (an L list) or 0x4000 + index (R): scSelStage::process (hook at
    // 0x806C8F9C) writes that to ASL_BUTTON, and the stage loader takes the .asl entry with exactly
    // that value (Final Destination's L list: _ML_00, _ML_01; Smashville's R list nine). Online,
    // START is a random pick (anyone picks) or taken out (a set's steps), and the custom page's
    // picks were refused, so every list showed but none could be played (55 stages in P+ v3.2.1).
    static const u32 FILE_TASK = 0x806BB388;       // g_muSelectStageFileTask (0 outside the SSS)
    static const u32 STAGELIST_KIND = 0x8042C841;  // the srStageKind of the list loaded
    static const u32 STAGELIST_TYPE = 0x8042C842;  // its type: 'L', 'R', 0 the stage builder's
    static const u8 LIST_L = 0x4C, LIST_R = 0x52;
    static bool s_secretStart = false;   // this frame's START opens a list (H1, for H2)

    static bool isPtr(u32 p) { return (p >= 0x80000000 && p < 0x81800000) || (p >= 0x90000000 && p < 0x94000000); }

    static u8* sssTask()   // the stage select's muSelectStageTask (scSelStage+0x3AC)
    {
        u32 mgr = *(u32*)0x805A0060;
        if (!isPtr(mgr)) return NULL;
        u32 scene = *(u32*)(mgr + 4);
        if (!isPtr(scene)) return NULL;
        u32 task = *(u32*)(scene + 0x3AC);
        return isPtr(task) ? (u8*)task : NULL;
    }

    bool onSecretList()
    {
        u8* task = Online::inScene("scSelStage") ? sssTask() : NULL;
        if (!task || *(u8*)(task + 0x605A) == 0xFF) return false;
        const u8 type = *(u8*)STAGELIST_TYPE;
        return type == LIST_L || type == LIST_R;
    }

    // The list held L / R opens on the hovered stage now: P+'s own test (the list loaded is this
    // stage's, of this type, with entries), and this player may pick (never Ranked, which plays no
    // alternate; in a set only their own pick; where anyone picks, before the host took one).
    static bool secretListHere(u8* task, u32 held)
    {
        if (!task || OnlineMenu::currentMode() == PPOM::MODE_RANKED) return false;
        const PPOM::GameStep* st = ranked();
        if (st && !(st->active && st->myTurn && st->type == PPOM::STEP_PICK)) return false;
        const int any = OnlineMenu::anyoneSss();
        if (any != OnlineMenu::ANY_NONE && any != OnlineMenu::ANY_PICKING) return false;
        const u32 hovered = *(u32*)(task + 0x244);
        if (hovered < 2 || hovered >= 0x35 || *(u32*)(task + 0x228) == 2) return false;
        const u8 type = (held & 0x40u) ? LIST_L : (held & 0x20u) ? LIST_R : 0;   // P+ takes L first
        const u32 ft = *(u32*)FILE_TASK;
        if (!type || !isPtr(ft)) return false;
        if (!(*(u8*)(ft + 0x58) & 0x40) || *(u32*)(ft + 0x60) == 0) return false;
        const int kind = kindAt(Build::stageCurrentPage(), *(int*)(task + 0x248));
        return kind > 0 && *(u8*)STAGELIST_KIND == kind && *(u8*)STAGELIST_TYPE == type;
    }

    bool noteSecretStart(u32 held, u32 pressed)
    {
        s_secretStart = (pressed & 0x1000u) && Online::inScene("scSelStage") && secretListHere(sssTask(), held);
        return s_secretStart;
    }

    // The lock-in's asl byte for a list entry (PPOM::ASL_SECRET): 0 for an index it cannot carry.
    static u8 secretAsl(u8 type, int index)
    {
        if (index < 0 || index > PPOM::ASL_SECRET_INDEX) return 0;
        return (u8)(PPOM::ASL_SECRET | (type == LIST_L ? PPOM::ASL_SECRET_L : 0) | index);
    }

    // A / START on entry `sel` of the secret list shown: this player's pick of the list's stage
    // with that entry, as A on a stage is on the stage's page (H2). True: the stage select takes
    // it (and leaves); false: it stays.
    static bool secretPick(int sel, u8 type)
    {
        const int kind = *(u8*)STAGELIST_KIND;
        const u8 asl = secretAsl(type, sel);
        if (kind <= 0 || !asl) return false;
        if (OnlineMenu::anyoneSss() != OnlineMenu::ANY_NONE) {
            OnlineMenu::anyonePick((u16)kind, asl);   // sent in the lock-in; the stage select stays
            return false;
        }
        const PPOM::GameStep* st = ranked();
        if (st) {
            if (!(st->active && st->myTurn && st->type == PPOM::STEP_PICK) || !allowedKind(kind) ||
                OnlineMenu::currentMode() == PPOM::MODE_RANKED)
                return false;
            postPick((u8)kind, asl);
            return true;
        }
        if (active() && !allowedKind(kind)) return false;   // a room's loser picking from its list
        OnlineMatch::setSssAsl(asl);   // the loser's pick (OnlineMatch::afterSelStage)
        return true;
    }

    // A set's stage select (Ranked's and a room's) shows only the set's stages, not P+'s pages
    // with the rest struck (the user's, 2026-10-16 for Ranked; Sarah's board 2026-11-22 for rooms:
    // in a set the page could not be turned, so a ruleset's page 2 / 3 stages could be neither
    // struck nor picked): the same page in every game, the stages not selectable now struck as
    // before (game 1 the counterpicks). Its page is the set's stages in the ruleset's order
    // (GameStep page: the counterpicks, then the starters). P+ places a page's icons with
    // MenSelmapPos_TopN__0 (sc_selmap.pac) at frame count + 1, icon n on bone pos<n+1>, the first
    // icons on the top row: nine stages are a row of four over a row of five, so Ranked's list
    // (its four counterpicks, then its five starters) puts the counterpicks on top and the
    // starters below. The model lays out every count from 1 to 37 (P+ v3.2.x's, read from its
    // CHR0): 1-4 one row, 5-14 two, 15-33 the three rows of P+'s own 19- and 21-stage pages, 34-37
    // a fourth row above them that no P+ page uses. A set of more than SET_PAGE_MAX keeps P+'s
    // pages with the rest struck (on every page) and its page button (pponline_sssButtons). The
    // page is written as the stage select sets its pages up (hookPageSetup, before the first page
    // is drawn) and P+'s pages come back once the stage select is gone (tick).
    static const int PAGE_SIZE = 0x28;
    static const int PAGE_MAX = 39;
    static const int SET_PAGE_MAX = 33;
    static u8 s_savedPages[PAGES * PAGE_SIZE];
    static bool s_pagesSaved = false;
    static bool s_pagesSeen = false;
    static bool s_page = false;   // this stage select shows the set's page

    // A slot of P+'s own pages (as loaded, not ours) that shows `kind`, or -1.
    static int slotOf(int kind)
    {
        for (int p = 0; p < PAGES; p++) {
            const u8* page = s_savedPages + PAGE_SIZE * p;
            int count = page[0] > PAGE_MAX ? PAGE_MAX : page[0];
            for (int i = 0; i < count; i++) {
                const u8 slot = page[1 + i];
                if (slot < 0x80 && Build::stageKindOfSlot(slot) == kind) return slot;
            }
        }
        return -1;
    }

    static void setPage()
    {
        g_sssPage[0]++;
        const PPOM::GameStep* st = ranked();
        g_sssPage[2] = !st ? 1 : !st->active ? 2 : !st->nPage ? 3 : 0;
        if (g_sssPage[2]) return;
        int page = Build::stageCurrentPage();
        if (page >= PAGES) {
            g_sssPage[2] = 4;
            return;
        }
        // Only P+ v3.2's page table is rewritten (another design: its own page, the rest struck).
        const u32 table = Build::stagePageTable();
        if (!table) {
            g_sssPage[2] = 5;
            return;
        }
        if (!s_pagesSaved) {
            memcpy(s_savedPages, (const void*)table, sizeof(s_savedPages));
            s_pagesSaved = true;
        }
        u8 slots[PAGE_MAX];
        int n = 0;
        int count = st->nPage > PAGE_MAX ? PAGE_MAX : st->nPage;
        // A room's format lists its starters among its counterpicks (games 2+ pick from both), so
        // its page comes starters first: the room's starters (SESSION RoomStages) go after the
        // rest, as Ranked's list has them (the counterpicks on top, the starters below). Ranked's
        // page is already in that order (and has no room stages: one pass).
        const u8* starters = PPOM::g_block.session.stages.starters;
        for (int pass = 0; pass < 2; pass++) {
            for (int i = 0; i < count; i++) {
                if (PPOM::stageBit(starters, st->page[i]) != (pass == 1)) continue;
                int slot = slotOf(st->page[i]);
                if (slot >= 0) slots[n++] = (u8)slot;
            }
        }
        if (!n) {
            g_sssPage[2] = 5;   // none on P+'s pages: its own page, the rest struck
            return;
        }
        if (n > SET_PAGE_MAX) {
            g_sssPage[2] = 7;   // P+'s pages, the rest struck, its page button on
            return;
        }
        u8* p = (u8*)(table + PAGE_SIZE * page);
        p[0] = (u8)n;
        memcpy(p + 1, slots, n);
        s_page = true;
        g_sssPage[1]++;
    }

    // The allowed bits of one page: {u16 positions 31.., u32 positions 0..30}.
    static void pageMask(int page, u16* ext, u32* main)
    {
        *ext = 0;
        *main = 0;
        int count = Build::stagePageCount(page);
        for (int pos = 0; pos < count; pos++) {
            if (!allowedKind(kindAt(page, pos))) continue;
            if (pos < 31) *main |= 1u << pos;
            else *ext |= (u16)(1u << (pos - 31));
        }
    }

    static bool put16(u32 addr, u16 v)
    {
        if (*(u16*)addr == v) return false;
        *(u16*)addr = v;
        return true;
    }

    // The strike art of the page shown, drawn here instead of by P+ (Random.asm's buttonProc hook),
    // the same way: icon n (task+0x8C + 4n) shows its stage's icon frame (0x806B8F50 the slot of
    // page position n, 0x800AF6A0 its icon frame), + 400.0 (the set with the X) when its strike bit
    // is set. P+'s redraw (PAGE_INDEX != CURRENT_PAGE) only ever adds the X: a stage that is no
    // longer struck kept it until the cursor went over it. Our strikes do come off: the step's list
    // grows when the stage select opens on the step before (game 2's ban: every stage showed the X;
    // REX and P+ Ranked), and a 2v2 press the host dropped. REX's copy of the hook also looks the
    // slots up on the page in r3, which there is the pressed buttons, not the page: with a button
    // down the struck icons showed another stage's frame, a blank X tile.
    typedef int (*SlotAtFn)(int page, int pos);
    typedef float (*IconFrameFn)(int slot);
    typedef void (*SetFrameFn)(void* obj, float frame);
    static const SlotAtFn SSS_SLOT_AT = (SlotAtFn)0x806B8F50;
    static const IconFrameFn ICON_FRAME = (IconFrameFn)0x800AF6A0;
    static const SetFrameFn SET_FRAME = (SetFrameFn)0x800B7900;

    static void drawStrikes(u8* task, int page, u32 strikeTable)
    {
        if (page < 0 || page >= PAGES || Build::stagePageCount(page) == 0) return;
        const u8* t = (const u8*)(strikeTable + page * 6);
        const u32 ext = (u32)(t[0] << 8 | t[1]);
        const u32 main = (u32)(t[2] << 24 | t[3] << 16 | t[4] << 8 | t[5]);
        int n = *(u8*)(task + 0x230);
        if (n > PAGE_MAX) n = PAGE_MAX;
        for (int pos = 0; pos < n; pos++) {
            void* icon = *(void**)(task + 0x8C + 4 * pos);
            if (!isPtr((u32)icon)) continue;
            const bool struck = pos < 31 ? (main >> pos) & 1 : (ext >> (pos - 31)) & 1;
            float frame = ICON_FRAME(SSS_SLOT_AT(page, pos));
            if (struck) frame += 400.0f;
            SET_FRAME(icon, frame);
        }
        g_sssStrikeDraws++;
    }

    // Every frame of a restricted stage select (from H1), or with `strike` false of a room's any-stage
    // pick (only the random switch: P+'s random draws from the list). Idempotent.
    static void apply(bool strike = true, u8* task = NULL)
    {
        const u32 RSS_EXDATA = Build::stageRandomSwitch(), STRIKE_TABLE = Build::stageStrikeTable();
        const u32 PAGE_INDEX = Build::stageStrikePageIndex(), RSS_EXDATA_BONUS = Build::stageRandomBonus();
        if (!RSS_EXDATA) return;
        if (!s_switchSaved) {
            memcpy(s_savedSwitch, (const void*)RSS_EXDATA, PAGE_BYTES);
            s_savedBonus = *(u8*)RSS_EXDATA_BONUS;
            s_switchSaved = true;
        }
        *(u8*)RSS_EXDATA_BONUS &= ~1;   // no stage builder stage from P+'s random
        bool changed = false;
        for (int page = 0; page < PAGES; page++) {
            u16 ext;
            u32 main;
            pageMask(page, &ext, &main);
            // Halfword stores: the tables are only 2-aligned.
            u32 sw = RSS_EXDATA + page * 6, st = STRIKE_TABLE + page * 6;
            put16(sw, ext);
            put16(sw + 2, (u16)(main >> 16));
            put16(sw + 4, (u16)main);
            if (!strike) continue;
            changed |= put16(st, (u16)~ext);
            changed |= put16(st + 2, (u16)(~main >> 16));
            changed |= put16(st + 4, (u16)~main);
        }
        // The page's strike art: drawn here when the table changed or the page turned, and P+'s
        // page index says it is drawn, so P+ does not draw it again (drawStrikes). Without the
        // task, P+ redraws it.
        const int page = Build::stageCurrentPage();
        if (task && (changed || *(u8*)PAGE_INDEX != page)) {
            drawStrikes(task, page, STRIKE_TABLE);
            *(u8*)PAGE_INDEX = (u8)page;
        } else if (changed) {
            *(u8*)PAGE_INDEX = 0xFF;
        }
        PPOM::g_block.debug.scratch[12]++;
    }

    // The stage builder page. Brawl's stage select ends in a page of the player's custom stages;
    // P+ shows it only when there are some, P+Ex always (its three sample stages: page 4 of
    // P+Ex 1.8, after the three of the page table, whose count for it is 0). Those stages are
    // the player's own (their save, their card), no other machine has them, and they are not a
    // stage kind a lock-in can carry. So an online stage select has no such page: it turns on to
    // the next one as soon as it shows (pponline_sssButtons, P+'s own page button), takes none of
    // its stages (pponline_sssCustomPos), and P+'s random draws none (noBuilderRandom; the
    // player's own switch is put back by tick).
    static bool s_bonusOff = false;
    static u8 s_bonusWas = 0;
    bool builderPage(int page)
    {
        return page >= PAGES || Build::stagePageCount(page) == 0;
    }
    void noBuilderRandom()
    {
        const u32 RSS_EXDATA_BONUS = Build::stageRandomBonus();
        if (!RSS_EXDATA_BONUS) return;
        if (!s_bonusOff) {
            s_bonusWas = *(u8*)RSS_EXDATA_BONUS & 1;
            s_bonusOff = true;
        }
        *(u8*)RSS_EXDATA_BONUS &= ~1;
    }

    void tick()
    {
        const u32 RSS_EXDATA = Build::stageRandomSwitch(), STRIKE_TABLE = Build::stageStrikeTable();
        const u32 RSS_EXDATA_BONUS = Build::stageRandomBonus();
        if (!RSS_EXDATA) {   // (set only where these are)
            s_switchSaved = s_bonusOff = false;
        }
        if (!Online::inScene("scSelStage")) {
            s_sssMsg = NULL;
            s_sssText[0] = 0;
        }
        // The random switch is the player's own preset: put it back once the stage select (and
        // its random roulette) is gone.
        if (s_switchSaved && !Online::inScene("scSelStage")) {
            memcpy((void*)RSS_EXDATA, s_savedSwitch, PAGE_BYTES);
            *(u8*)RSS_EXDATA_BONUS = (u8)((*(u8*)RSS_EXDATA_BONUS & ~1) | (s_savedBonus & 1));
            memset((void*)STRIKE_TABLE, 0, PAGE_BYTES);   // P+'s random without a screen reads it too
            s_switchSaved = false;
        }
        if (s_bonusOff && !Online::inScene("scSelStage")) {
            *(u8*)RSS_EXDATA_BONUS = (u8)((*(u8*)RSS_EXDATA_BONUS & ~1) | s_bonusWas);
            s_bonusOff = false;
        }
        // P+'s pages back once the stage select that showed the set's page is gone (seen as the
        // scene first: the page is written while the stage select is being made).
        if (s_pagesSaved && Online::inScene("scSelStage")) s_pagesSeen = true;
        if (s_pagesSaved && s_pagesSeen && !Online::inScene("scSelStage")) {
            if (Build::stagePageTable()) memcpy((void*)Build::stagePageTable(), s_savedPages, sizeof(s_savedPages));
            g_sssPage[3]++;
            s_pagesSaved = false;
            s_pagesSeen = false;
            s_page = false;
        }
    }
}

extern "C" {
    // Ranked: leave the stage select at once (A on any stage: the steps decide the stage).
    static bool s_autoLeave = false;

    // Anyone picks: leave at once with SESSION's stage (the host took the first pick).
    static bool s_anyLeave = false;

    // The A that leaves by itself (Ranked, anyone picks) is pressed by the controller that locked
    // in. No pad pressed it, and with any controller in charge (task+0x278 = 0xF0) the decide
    // (sel_stage+0x4EF0) scans the eight pads for the one that did, finds none (-1), and reads
    // gfPadSystem::getSysPadStatus(-1): the word before pad 0 (0x805BA480) as the controller
    // type, which indexes the type table (sel_stage .rodata+0x1B0) far outside MEM1 (0x8348B5C8;
    // EmissaryRecomp crashed there, Dolphin reads whatever is at 0x8148B5C8). With the pad: its
    // own type's row (X/Y or L/R held: the stage select data's sub stage kind, +0x24, which only
    // vanilla Mushroomy Kingdom reads and P+'s STEX replaces), and the decide's rumble on it
    // (10 frames, with the player's rumble on, as their own A on a stage). The task leaves on
    // this A. After kalomaze's a3393d88c (his fork); a pad that is not one (never written: the
    // lock-in always has 0-7) is port 0, the CSS's own default.
    static u32 leaveWithA(u8* task, u32 buttons)
    {
        const u8 pad = PPOM::g_block.local.lockPad;
        *(u32*)(task + 0x278) = pad < 8 ? pad : 0;
        return buttons | 0x100u;
    }

    // H1: returns the pressed buttons the rest of buttonProc (P+'s hooks) sees in r3.
    __attribute__((used)) u32 pponline_sssButtons(u8* task, u32 pressed)
    {
        if (g_onlineCss && g_onlinePickStage) {
            // No stage builder page online: on to the next page, with P+'s own page button (an A
            // on it; one turn an A, as where the page follows another player's), and no A, START,
            // B, X or Z of the player's own while it shows.
            StageLegal::noBuilderRandom();
            if (StageLegal::builderPage(Build::stageCurrentPage())) {
                static u32 s_skipAt = 0;
                const u32 now = PPOM::g_block.debug.frames;
                u32 out = pressed & ~(0x100u | 0x1000u | 0x200u | 0x400u | 0x80000u | 0x10u);
                if (now - s_skipAt >= 8) {
                    s_skipAt = now;
                    *(u32*)(task + 0x244) = 0x35;
                    out |= 0x100u;
                    g_sssBuilderSkips++;
                }
                return out;
            }
        }
        const int any = OnlineMenu::anyoneSss();
        if (any != OnlineMenu::ANY_NONE) {
            // Anyone picks (online_menu.cpp anyoneSss): A on a stage is a pick (H2 sends it and keeps
            // the stage select), A on RANDOM a random one; no B, X (P+'s strikes are this screen's
            // only), START (online_menu.cpp: random) or Z. Once the host took the first pick, or
            // the session is gone, the stage select leaves as Ranked's does (an A, nothing
            // hovered: H2 gives the stage).
            // (START with L / R on a stage with a secret list: P+ opens the list, stage_legal's
            // noteSecretStart)
            u32 out = pressed & ~(0x200u | 0x400u | 0x80000u | 0x10u | (StageLegal::s_secretStart ? 0 : 0x1000u));
            u32* hovered = (u32*)(task + 0x244);
            StageLegal::showTurn(OnlineMenu::anyoneText());
            s_anyLeave = any == OnlineMenu::ANY_DECIDED || any == OnlineMenu::ANY_GONE;
            if (s_anyLeave) {
                if (*hovered - 0x30u <= 7u) *hovered = 0;
                return leaveWithA(task, out);
            }
            // One page for everyone (Sarah's board, 2026-10-29): another player turned the page,
            // so this stage select turns too, with P+'s own page button (an A on it, as when the
            // cursor is there: P+ turns one page an A), until it shows theirs (sss_cursors.cpp).
            // (Not from a secret list: its page button and B go back to the page it came from.)
            const int follow = SssCursors::pageToFollow();
            if (follow >= 0 && follow != Build::stageCurrentPage() && !StageLegal::onSecretList()) {
                static u32 s_turnAt = 0;
                const u32 now = PPOM::g_block.debug.frames;
                if (now - s_turnAt >= 8) {
                    s_turnAt = now;
                    *hovered = 0x35;
                    return out | 0x100u;
                }
            }
            if ((out & 0x100u) && (*hovered == 0x36 || *hovered == 0x37)) {
                out &= ~0x100u;
                if (*hovered == 0x36) StageLegal::anyoneRandom();
            }
            return out;
        }
        s_anyLeave = false;
        if (StageLegal::roomPick() == StageLegal::ROOM_RANDOM) {
            StageLegal::apply(false);   // any stage: only P+'s random keeps to the room's stages
            return pressed;
        }
        if (!StageLegal::active()) return pressed;
        const PPOM::GameStep* st = StageLegal::ranked();
        if (st) StageLegal::setList(st->kinds, st->nKinds ? st->nKinds : -1);
        StageLegal::apply(true, task);
        u32 out = pressed & ~(0x200u | 0x400u | 0x80000u);   // B, X (GameCube), X (Classic)
        // P+'s striking (Random.asm, the buttonProc hook: the struck art, and no highlight on a
        // struck stage) runs only while gfSceneManager+0x284 is 1, as after the Versus CSS; the
        // online sequence opens the stage select with 0. (A room's list drew nothing struck
        // without it, though its picks were refused.)
        u32 mgr = *(u32*)0x805A0060;
        bool online = st || StageLegal::roomPicksFromList();
        // (only for P+'s strike art, so only where the build has P+'s strike table: with 1
        // Brawl's own stage select is the Versus one, which loads the stage itself as it leaves)
        if (online && Build::stageStrikeTable() && mgr >= 0x80000000 && mgr < 0x81800000) *(int*)(mgr + 0x284) = 1;
        if (!st) return out;
        // START (random; with L / R the pick's secret list, noteSecretStart), Z (hazards: the
        // online rules set them)
        out &= ~((StageLegal::s_secretStart ? 0 : 0x1000u) | 0x10u);
        // The set's page is the only one: A on P+'s page button would show its next page. On
        // P+'s pages (a set of more stages than one page holds) it turns the page in every step,
        // whoever's turn it is: the strikes are on every page (apply).
        const bool onPageButton = *(u32*)(task + 0x244) == 0x35;
        if (StageLegal::s_page && onPageButton) out &= ~0x100u;
        StageLegal::showTurn(OnlineMenu::rankedText());
        s_autoLeave = !st->active || (st->type != PPOM::STEP_STRIKE && st->type != PPOM::STEP_PICK);
        if (s_autoLeave) {
            // A goes to what the cursor is on (sel_stage+0x4F3C reads the hovered item, +0x244,
            // after this hook): 0x30-0x37 are the buttons, and on P+'s page button (0x35) the A
            // turned the page every frame and the stage select never left (staging 2026-10-12:
            // the winner's cursor on PAGE 2 when the loser picked). Read as nothing hovered, A
            // takes the stage pponline_sssFilterPos gives; setHover sets +0x244 again next frame.
            u32* hovered = (u32*)(task + 0x244);
            if (*hovered - 0x30u <= 7u) *hovered = 0;
            return leaveWithA(task, out);
        }
        if (!(st->myTurn && st->type == PPOM::STEP_PICK) && !(onPageButton && !StageLegal::s_page))
            out &= ~0x100u;   // A only to pick, or to turn P+'s page
        // A on RANDOM in this player's pick: a random stage of the selectable ones, sent as the
        // pick (the stage select then leaves by itself, as with any pick). P+'s own random left
        // the stage select without a pick (sel_stage's button table, not the stage path H2
        // filters): back to the stage select, and only the pick's timer decided the stage.
        if ((out & 0x100u) && *(u32*)(task + 0x244) == 0x36) {
            out &= ~0x100u;
            StageLegal::stepRandom(st);
        }
        if (st->myTurn && st->type == PPOM::STEP_STRIKE && (pressed & (0x400u | 0x80000u))) {
            int kind = StageLegal::kindAt(Build::stageCurrentPage(), *(int*)(task + 0x248));
            if (StageLegal::allowedKind(kind)) {
                u8 k = (u8)kind;
                PPOM::post(PPOM::CMD_GP_COMPLETE_STEP, &k, 1);
            }
        }
        return out;
    }

    // H2: the selection A/START would take on a normal page, or -1.
    __attribute__((used)) int pponline_sssFilterPos(u8* task, int pos)
    {
        const int any = OnlineMenu::anyoneSss();
        if (any != OnlineMenu::ANY_NONE) {
            int page = Build::stageCurrentPage();
            if (s_anyLeave) {
                // The stage the host took where this page has it (its icon is the one picked on
                // every screen), else any stage: the match plays SESSION's whatever this says.
                int kind = OnlineMenu::anyoneStage();
                for (int p = 0; p < 39; p++) {
                    if (StageLegal::kindAt(page, p) == kind) return p;
                }
                for (int p = 0; p < 39; p++) {
                    if (StageLegal::kindAt(page, p) > 0) return p;
                }
                return pos;
            }
            // START with L / R: P+ opens the stage's secret list (a pick from it is H3's).
            if (StageLegal::s_secretStart) return pos;
            // A pick: sent in the lock-in; the stage select stays until the host took one.
            int kind = StageLegal::kindAt(page, pos);
            if (pos >= 0 && kind > 0) OnlineMenu::anyonePick((u16)kind, OnlineMatch::sssAsl());
            return -1;
        }
        if (StageLegal::s_secretStart) return pos;   // P+ opens the secret list (only on a pick)
        if (!StageLegal::active()) return pos;
        int page = Build::stageCurrentPage();
        if (StageLegal::ranked() && s_autoLeave) {
            // Any stage P+ still lets A take (not struck); the steps decided the real one.
            for (int p = 0; p < 39; p++) {
                if (StageLegal::allowedKind(StageLegal::kindAt(page, p))) return p;
            }
            for (int p = 0; p < 39; p++) {
                if (StageLegal::kindAt(page, p) > 0) return p;
            }
            return pos;
        }
        if (pos < 0) return pos;
        const PPOM::GameStep* st = StageLegal::ranked();
        if (st && !(st->myTurn && st->type == PPOM::STEP_PICK)) {
            // Ranked: A takes a stage only for this player's pick. H1 takes A out of buttonProc's
            // buttons, but the stage select also reads START outside them (it left mid-strike), so
            // nothing but a pick may leave here either.
            PPOM::g_block.debug.scratch[13]++;
            return -1;
        }
        int kind = StageLegal::kindAt(page, pos);
        if (StageLegal::allowedKind(kind)) {
            if (st) {
                // The loser's pick, with the alternate-stage buttons held on this A/START (the
                // tick noted them before the stage select read the pads); Dolphin plays them only
                // where the room's ruleset has alternate stages.
                StageLegal::postPick((u8)kind, OnlineMatch::sssAsl());
            }
            return pos;
        }
        PPOM::g_block.debug.scratch[13]++;   // refused picks (tests)
        return -1;
    }
}

namespace StageLegal {

    // sel_stage+0x4EDC (0x806B5860): `lwz r3,0x13C(r1)`. Volatile registers are dead here (the
    // instruction before is a `bl`, and the branches that land here reload what they use); LR
    // is saved in buttonProc's frame. Back to +0x4EE0 (P+ MusicSelect's hook on the A test).
    __attribute__((naked)) void hookButtons()
    {
        asm volatile(
            "mr 3, 29\n\t"
            "lwz 4, 0x13C(1)\n\t"
            "lis 12, pponline_sssButtons@ha\n\t"
            "addi 12, 12, pponline_sssButtons@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "lis 12, 0x806B\n\t"
            "ori 12, 12, 0x5864\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // sel_stage+0x525C (0x806B5BE0): `lwz r26,0x248(r29)`; r3 (the page, 0x228) is live after.
    // Back to +0x5260 `cmpwi r26,0`.
    __attribute__((naked)) void hookPickPos()
    {
        asm volatile(
            "stwu 1, -0x20(1)\n\t"
            "stw 3, 0x8(1)\n\t"
            "mr 3, 29\n\t"
            "lwz 4, 0x248(29)\n\t"
            "lis 12, pponline_sssFilterPos@ha\n\t"
            "addi 12, 12, pponline_sssFilterPos@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "mr 26, 3\n\t"
            "lwz 3, 0x8(1)\n\t"
            "addi 1, 1, 0x20\n\t"
            "lis 12, 0x806B\n\t"
            "ori 12, 12, 0x5BE4\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // sel_stage+0x54C0 (0x806B5E44): `lwz r3,0x24C(r29)` (stage-builder / custom-list page: the
    // entry A / START takes, -1 none). Volatile registers are dead here, as before the first
    // version of this hook (it called out the same way). Back to +0x54C4 `cmpwi r3,0`.
    __attribute__((naked)) void hookCustomPos()
    {
        asm volatile(
            "lwz 3, 0x24C(29)\n\t"
            "mr 4, 29\n\t"
            "lis 12, pponline_sssCustomPos@ha\n\t"
            "addi 12, 12, pponline_sssCustomPos@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "lis 12, 0x806B\n\t"
            "ori 12, 12, 0x5E48\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // sel_stage+0x4CF4 (0x806B5678): `lis r3,0x805A`, B pressed on the stage select (task+0x6150
    // set): Brawl backs out to the CSS. P+'s hook two instructions later (StageFiles.asm
    // 0x806B5684) cancels that while any stage is struck (B then clears the strikes instead), so
    // with our strikes B could never leave. Restricted: clear the table first; B leaves as it
    // does without strikes (and on P+'s custom-list page it still goes back a page; H1 then
    // strikes again). Volatile registers are dead here (r3 is set next, r4-r8 before the playSE).
    __attribute__((naked)) void hookBack()
    {
        asm volatile(
            "lis 12, pponline_sssBack@ha\n\t"
            "addi 12, 12, pponline_sssBack@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "lis 3, 0x805A\n\t"
            "lis 12, 0x806B\n\t"
            "ori 12, 12, 0x567C\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    // sel_stage+0x1490 (0x806B1E14): `mr r27,r24` in the stage select's page setup (text+0x1468,
    // run as the stage select is made, before its first page is drawn). Volatile registers are
    // dead here (r3 was copied to r28; r0, r3 and r4 are set again before they are read) and LR
    // is saved in the frame. Back to +0x1494.
    __attribute__((naked)) void hookPageSetup()
    {
        asm volatile(
            "lis 12, pponline_sssPageSetup@ha\n\t"
            "addi 12, 12, pponline_sssPageSetup@l\n\t"
            "mtctr 12\n\t"
            "bctrl\n\t"
            "mr 27, 24\n\t"
            "lis 12, 0x806B\n\t"
            "ori 12, 12, 0x1E18\n\t"
            "mtctr 12\n\t"
            "bctr\n\t");
    }

    void install(CoreApi* api)
    {
        api->sySimpleHookRel(0x1490, reinterpret_cast<void*>(hookPageSetup), 11 /* sora_menu_sel_stage */);
        api->sySimpleHookRel(0x4CF4, reinterpret_cast<void*>(hookBack), 11 /* sora_menu_sel_stage */);
        api->sySimpleHookRel(0x4EDC, reinterpret_cast<void*>(hookButtons), 11 /* sora_menu_sel_stage */);
        api->sySimpleHookRel(0x525C, reinterpret_cast<void*>(hookPickPos), 11);
        api->sySimpleHookRel(0x54C0, reinterpret_cast<void*>(hookCustomPos), 11);
    }
}

extern "C" {
    // The stage select sets its pages up (hookPageSetup): the set's page for Ranked's steps.
    __attribute__((used)) void pponline_sssPageSetup()
    {
        StageLegal::setPage();
    }

    // B on a restricted stage select: let Brawl's back-out happen (see hookBack).
    __attribute__((used)) void pponline_sssBack()
    {
        if (StageLegal::active() && Build::stageStrikeTable()) memset((void*)Build::stageStrikeTable(), 0, 30);
    }

    // H3: the entry A / START takes on the custom page (`sel`, -1 none), or -1.
    __attribute__((used)) int pponline_sssCustomPos(int sel, u8* task)
    {
        const int any = OnlineMenu::anyoneSss();
        const u8 type = *(u8*)StageLegal::STAGELIST_TYPE;
        const bool secret = (type == StageLegal::LIST_L || type == StageLegal::LIST_R) &&
                            *(u8*)(task + 0x605A) != 0xFF;
        // Once it leaves (anyone picks: the host took a pick, or the session is gone), any entry it
        // takes does, the first one where the cursor is on none: the match plays SESSION's.
        if (any == OnlineMenu::ANY_DECIDED || any == OnlineMenu::ANY_GONE) return sel < 0 && secret ? 0 : sel;
        // P+'s secret list of a stage: the stage with that entry is the pick.
        if (secret) return sel >= 0 && StageLegal::secretPick(sel, type) ? sel : -1;
        // (a stage builder stage is not a stage kind the lock-in can carry; offline the stage
        // builder page is the player's as ever, online none of its stages is taken:
        // StageLegal::builderPage)
        if (!(g_onlineCss && g_onlinePickStage) && !StageLegal::active() && any == OnlineMenu::ANY_NONE) return sel;
        PPOM::g_block.debug.scratch[13]++;
        return -1;
    }
}
