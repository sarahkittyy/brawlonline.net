#pragma once
#include <types.h>
#include "variant.h"

// What the build of the game this plugin runs in offers (build.cpp): P+ itself or a build of its
// lineage (Cobalt and Project+ Ex, P+ v3.2 with BrawlEx; REX, an older P+). Read from the game's
// own code and tables, never from a list of P+'s and never by the build's name, so that a build
// with more characters needs no change here.
//
// The contract (docs/design/pplus-mods.md section 0). The plugin is built on P+'s codes, so a
// build plays online when it has them where one of the known designs keeps them: the character
// select's slot table behind Brawl's own lookup, one of the three stage select designs, and the
// File Patch Code's folder (which names the build to mm). profile() says what was found, in one
// word, for Dolphin's log and the tests; a build that does not meet the contract has its online
// modes locked on the ONLINE page (OnlineMenu::modesLocked) instead of failing in the middle of
// a match setup. (Kept small: the plugin's memory is the Network heap's, which the biggest
// costumes need too, and it is within a KB or two of what they leave.) A table that is not found is not there: it reads as
// empty and nothing is written, never P+'s address used anyway.
namespace Build {
    enum { STAGES_NONE, STAGES_PPLUS_OLD, STAGES_PPLUS, STAGES_PROJECT_M };   // the stage select's design
    enum { ALTS_NONE, ALTS_PPLUS, ALTS_HIDDEN_SETS };              // "hold Z / R on START"
    // The build as it is now, in one word (its tables are set up while it boots: read again on
    // every call, a few words each), as PPOM's BUILD carries it to Dolphin and the tests: the
    // stage select's design in bits 0-1, the alt costumes in 2-3, 0x10 P+'s Code Menu is loaded,
    // 0x20 P+'s alternate stages (the ASL Helper's hook), 0x40 the File Patch Code's folder is
    // set, 0x80 the slot table is found; and what the contract asks for and the build has not in
    // bits 8-15: 0x100 the slot table, 0x200 a stage select design, 0x400 the folder, 0x800
    // this plugin: the build is of a kind another of the plugin's variants is built for (BrawlEx
    // under Project+'s own plugin, P+'s older stage select under a v3.2 one; variant.h). Bits
    // 16-17: this plugin's variant (0 pplus, 1 pex, 2 rex).
    u32 profile();
    // The build meets the contract (none of the bits 8-15).
    bool conforms();
    // The ONLINE page's description line on a build that does not (Dolphin's log says what it
    // misses).
    extern const char NOT_ONLINE[];

    // The character select's ids (MuSelchkind), a byte: a build's slot table has up to 0x100
    // entries (REX's; Cobalt's BrawlEx 0x80, Brawl's and P+'s fewer). 0x28 is "none" and 0x29
    // RANDOM in every build.
    const int CSS_IDS = 0x100;
    const int CSS_NONE = 0x28;
    const int CSS_RANDOM = 0x29;
    // Giga Bowser and Wario-Man: Final Smash forms in every build (P+ and P+Ex give them a
    // character select slot, held shield on Bowser and Wario). Never locked in online
    // (bannedForm).
    const int KIND_GIGA_BOWSER = 0x2C;
    const int KIND_WARIOMAN = 0x2D;
    const int KIND_BOWSER = 0x0C;
    const int KIND_WARIO = 0x17;

    // The build's character select slot table: 16 bytes a slot (+0 the slot's gmCharacterKind, +1
    // its second one or 0xFF, +8 its costume list), as the game's own lookup names it. 0 when the
    // game's code is not the lookup this expects.
    u32 slotTable();
    // How many slots that lookup searches (Brawl and P+ 0x38, Cobalt 0x80, REX 0x100).
    int slotCount();
    // The gmCharacterKind a slot selects (the game's conversion, which P+ and BrawlEx hook).
    u8 charKindOf(int css);
    // A slot whose own character is `kind` (the slot numbered `kind` if it is one, as BrawlEx
    // numbers a fighter's own slot), else the slot that has it as its second one; -1 none.
    int cssOfKind(int kind);
    // A gmCharacterKind this build's character select can lock in: one of its slots has it, and
    // it is not a banned form (bannedForm). What another machine sends is checked with this.
    bool playableCharKind(int kind);
    // The forms that are not played online in any mode: the Final Smash forms (Giga Bowser,
    // Wario-Man) in every build, and the BrawlEx fighters that are such a form of a character,
    // by P+Ex's kinds (REX's and Raturdays' L-loads; Cobalt has the same at the same kinds): Giga
    // Dry Bowser, Super Sonic, Super Shadow, Brawl Meta Knight, Giant D.K., Mega Lucario, Mega
    // Charizard X, Mega Mewtwo Y and Giant Jigglypuff (bug report #546's list, 2026-12-09); and
    // what mm's games table bans on this build alone (BUILD's bannedKinds, which Dolphin writes:
    // REX's Metal Mario; Raturdays plays its own, rebalanced one).
    bool bannedForm(int kind);
    // BrawlEx's sub-slots (P+Ex's "SlotsEX Rewrite", REX's and Raturdays' "L-Load variant"): a
    // slot's table entry is four CSS ids, the slot itself and what L on the character select steps
    // its panel to (muSelCharPlayerArea+0x1F0, Brawl's Pokémon Trainer field: 0-3). The CSS id the
    // panel's sub-slot `sub` of slot `css` plays; `css` itself without one (or on a build without
    // the code). The table is found on a character select only (it is read from the module's
    // code); found once, it is kept (it is the codeset's own data).
    int subSlotCss(int css, int sub);
    // The panel's character (with its sub-slot) copied into the CSS's player record, as the
    // CSS does when it changes (sel_char's sendSystemCharKind); nothing off a character select.
    void sendPanelChar(u8* area);
    // Whether the panel's sub-slot `sub` of slot `css` is a banned form (Giga Bowser, Wario-Man:
    // subSlotCss plays the slot itself there).
    bool subSlotBanned(int css, int sub);
    // Whether slot `css` has a sub-slot other than itself (a banned one too: L steps to it).
    bool hasSubSlots(int css);
    // The slot whose sub-slot `css` is, and its index there (1-3); -1 when `css` is no slot's
    // sub-slot (or is its own slot).
    int subSlotBase(int css, int* sub);
    // Brawl's own forms on one slot, as vBrawl's (Brawl's) character select has them (bug report
    // #556): the CSS id a panel on `css` plays by its card, Sheik on Zelda's slot turned to Sheik,
    // the Pokémon picked on Pokémon Trainer's (Charizard, Squirtle, Ivysaur); `css` itself
    // otherwise, or on a build whose character select does not have Brawl's own code for it.
    int cardForm(const u8* area, int css);
    // Combo Mode's extra fighters on the RANDOM slot (L+X / L+Y there step its +0x1E8 through
    // its codeset's table): the CSS id a panel on RANDOM plays, `css` itself on RANDOM's own entry,
    // another slot, or a build without that code.
    int randomExtraForm(const u8* area, int css);
    // Whether `css` is one of those extra fighters (the panel's initCharKind puts its coin back as
    // RANDOM and its index).
    bool randomExtra(int css);
    // Whether this character select has such fighters (L there steps RANDOM to them).
    bool hasRandomExtras();
    // Online (the online CSS and what follows it, `online`), the codeset's table of them keeps
    // only those that play online: a banned kind (mm's games table, Combo 1.2.1's Olimar and
    // Greninja, which crash) is not stepped to at all. Put back as it was once not online.
    void filterRandomExtras(bool online);
    // Pokémon Trainer's slot with no Pokémon picked: the one the panel drew, as the game plays it.
    int trainerPokemon(const u8* area, int css);
    // The form the character select's exit plays while the panel's controller holds shield: on
    // Brawl's own exit (vBrawl) Samus's slot as Zero Suit Samus; on a build with BrawlEx's "Hold
    // Shield Rewrite" table (Cobalt's L-loads: L held as its CSS is left) the table's CSS id for the
    // slot, unless that is a banned form. `css` otherwise (P+'s own hold-shield code: Giga Bowser,
    // Wario-Man, solo Popo, never played online).
    int shieldForm(const u8* area, int css);
    // Whether shieldForm has a form for slot `css` (the room's L must not switch Public there).
    bool hasShieldForm(int css);
    // The slot such a form sits on (Sheik Zelda's, ZSS Samus's, the Pokémon Trainer's); -1 none.
    int formSlot(int css);
    // The CSS ids this build's own RANDOM draws from (BrawlEx's random list; else the roster the
    // character select shows), written into `out` (room for CSS_IDS) in the build's order.
    int randomPool(u8* out);
    // A character for a coin on RANDOM: one of those the build's own RANDOM draws from (BrawlEx's
    // random list; else the roster the character select shows), the game's RNG.
    int randomCss();
    // Whether the character select's roster currently offers `icon` (BrawlEx's roster file, else
    // Brawl / P+'s icon list in muSelCharTask).
    bool rosterHas(u8* task, int icon);
    // The playable kinds into PPOM's BUILD, for Dolphin (GameBridge): it lets through only what
    // this build can produce. Called while the plugin ticks; writes when something changed.
    void publish();
    // The build's "hold Z / R for an alt costume", written for the four slots (alt[i]: 0 none, 1
    // AltZ, 2 AltR). P+'s code (LegacyTE/AltCostume.asm) keeps a word per slot and applies it every
    // frame; P+Ex's (Hidden Alt Costume Sets, in Cobalt and P+Ex) keeps a request byte per slot
    // that its fighter loader takes once. A build with neither has no alts: nothing is written.
    void setAltCostumes(const u8* alt);
    // The alternate of the stage the next match loads (P+'s alternate stages: the buttons held
    // on the stage select, L 0x40, R 0x20, Z 0x10). False, and nothing written, on a build
    // without P+'s code for them: the word it keeps them in is the game's own code there.
    bool setStageAlternate(u16 buttons);
    // P+'s Special Versus (P+, its mods, REX: its codes in Brawl's Special setup, "Reflect is
    // Bunny" at 0x806DF23C among them): Turbo for Curry, Regen and Element for the flower and
    // Bunny, Meter / War and All-Star for the camera, STAMINA TYPE, FRAME CONTROL with Regen.
    // False on a build that plays Brawl's own Special Brawl (vBrawl): its rows are Brawl's (HEAD
    // Flower / Bunny, STATUS Curry / Reflect, SPEED Slow / Fast, CAMERA Fixed / Angled), with no
    // All-Star, stamina type or frame control.
    bool pplusSpecial();
    // P+'s team battle kinds (Project+/Teams.asm: its hook in sqVsMelee::setupMelee at 0x806DCEF8
    // takes gmSelCharData+0x33 != 0 as the team battle): 2 there is its rainbow team battle, the
    // fighters' team glow. False on a build without that code (vBrawl), whose setup copies the
    // byte as it is (`lbz r0,0x33(r30)`, `stb r0,0x13(r31)`): 2 there showed a team battle on
    // the HUD, but a player out of stocks could not take one from a teammate (A+B), with the
    // match's byte put back to 1 at GO too, so the match reads it as 0/1 before that (2026-12-22).
    bool teamKinds();
    // The set rule's +0xC is Brawl's DAMAGE GAUGE (0 hides every player's damage in the match), which
    // P+ turns into its INPUT ASSIST (the 3-frame buffer) with "Ignore Damage Gauge Setting", the
    // damage always shown. True on a build with that code (P+ and its mods); false where +0xC is
    // still Brawl's damage gauge (vBrawl: bug report #528, no damage shown online).
    bool damageAlwaysShown();
    // Whether MORE RULES' fourth and fifth lines are P+'s AUTO L-CANCEL (set rule +0xB) and INPUT
    // ASSIST (+0xC): P+'s L-Cancel.asm, the file of that same "Ignore Damage Gauge Setting"
    // (damageAlwaysShown). False on vBrawl and Combo Mode, which have no auto L-cancel: there they
    // are Brawl's SCORE DISPLAY and DAMAGE GAUGE, rules of their own (the rules' scoreDisplay and
    // damageGauge, SESSION's Special.scoreDisplay / hideDamage).
    bool lCancelRules();
    // Brawl Minus's handicap is each player's input buffer (its CSS box says "Buffer"): a code at
    // 0x8085B784 takes gmSelCharData's player record +0x26 / 10 as the frames, all through the
    // match. True on a build with that code: the match's records then need Brawl's own 100 (10
    // frames, what offline play starts with), and there is no stock control, whose counts P+ keeps
    // in the handicap.
    bool handicapIsBuffer();
    // A build with P+'s solo Pokémon whose codes leave the three on Brawl's shared ft_poke.rel
    // (Combo Mode 1.2.1) gets P+'s module of each one's own (bug report #679: two of them in a
    // match, then one player's next fighter did not fit in the overlay heap). Every tick.
    void soloPokemonModules();
    // Brawl Minus's "Buffered Dashes" code reads one halfword too many: repaired, on a build with
    // it (build.cpp). Every tick.
    void repairBufferedDashes();

    // The build's stage select tables (build.cpp, "Stage select"). Two designs of P+'s
    // Random.asm / StageTable.asm are known: P+ v3.2's (and its mods'), five pages of {u8 count,
    // u8 slot[39]} at 0x8042C524 with the slot table after them, and P+'s older one (REX 0.5),
    // pointers to the slot table and each page's slots at 0x80495D00 with the page counts in the
    // stage select's own page records. Both have the same random switch, strike table and page
    // index, at the design's addresses. The third is Project M's striking (SSSbuttons.asm) on the
    // older design's pages, as Brawl Minus 5.1.5 has it: the random switch is Brawl's own, and both
    // tables have a bit per slot instead of one per page and position. Five pages; CURRENT_PAGE
    // (0x80496000) is all designs'.
    const int STAGE_PAGES = 5;
    const int STAGE_PAGE_MAX = 39;
    const u32 STAGE_CURRENT_PAGE = 0x80496000;
    int stageDesign();                         // STAGES_*
    // The page the stage select shows (P+'s codes keep it there in both designs).
    inline int stageCurrentPage() { return *(const u8*)STAGE_CURRENT_PAGE; }
    int stagePageCount(int page);              // 0..39; 0 for a page with none (or no tables)
    int stageSlotAt(int page, int pos);        // the page's slot at a position, -1 none
    int stageKindOfSlot(int slot);             // the slot's srStageKind, -1 none
    // The pages as they are, `out` STAGE_PAGES x {count, slot[STAGE_PAGE_MAX]}, for a page to be
    // rewritten (a set's page, StageLegal::setPage). False: this design's pages can't be (P+'s
    // older one's: REX keeps its own pages, the rest struck).
    bool saveStagePages(u8* out);
    // The most stages that fit on `page` of the saved pages.
    int stagePageRoom(const u8* saved, int page);
    void writeStagePage(int page, const u8* slots, int n);
    void restoreStagePages(const u8* saved);
    // The random switch (what the build's random may draw) and the strike table (what it shows
    // struck, and refuses), written from the stages that are on, a mask per page; whatever is on
    // no page is off and struck. False where this build keeps none: nothing is written then.
    struct StageMask {
        u16 ext;    // positions 31..38, bit 0 = 31
        u32 main;   // positions 0..30
    };
    bool stageTables();
    void setStageSwitch(const StageMask* on);
    bool setStageStrikes(const StageMask* on);   // whether it changed anything
    void clearStageStrikes();
    // The player's own switch, as its bytes (the builder stages' part of it is apart, below).
    const int STAGE_SWITCH_BYTES = STAGE_PAGES * 6;
    void saveStageSwitch(u8* out);
    void restoreStageSwitch(const u8* in);
    // Whether the build's random may draw a stage builder stage.
    bool builderRandom();
    void setBuilderRandom(bool on);
    // The byte with the page the strike art was last drawn for (0 without tables).
    u32 stageStrikePageIndex();
    // P+'s secret stage lists (Net-StageFiles.asm), whose places are the game's own on a build of
    // Project M's design.
    bool secretStageLists();
    // The rules menu's stage switch page is Brawl's own (Project M's design): its 31 Brawl and 10
    // Melee stages in Brawl's order, a tile for each bit of the switch and no more pages, where
    // P+'s shows its stage select's pages. ownSwitchKind: the stage on a tile of it, or -1.
    bool ownSwitchPage();
    int ownSwitchKind(int tile);
    // P+ v3.2's RANDOM_LAST_STAGEKIND (Random.asm): the slot its random drew last, which its
    // random never draws next (-1 at boot: none). 0 for a build of another design.
    u32 stageRandomLast();
    // The character select's models the plugin uses: muSelCharTask's MuObjects (+8 the MDL0,
    // +0xC / +0x10 its scene model). P+ v3.2's task keeps them at fixed places (the rule line at
    // +0x150, READY at +0x3C4, ITEM / STAGE at +0x420 / +0x424, its face icons between), which is
    // where the pplus and pex plugins read them; REX's task (BrawlEx's) keeps them at +0x74..,
    // +0xA4 and +0x100 / +0x104 with its 242 face icons after them (P+'s offsets were face icons
    // there), so the rex plugin finds each among the task's pointers by its MDL0's name
    // (PPON_MODELS_BY_NAME). NULL if the task has none.
    enum {
        CSS_RULE,        // MenSelchrRule_TopN: the rule line
        CSS_RULE_BASE,   // MenSelchrRulebase_TopN: the rules menu's background
        CSS_TITLE,       // MenSelchrTitleW_TopN
        CSS_RNUM1,       // MenSelchrRnum1_TopN, Rnum2: the rule line's numerals
        CSS_RNUM2,
        CSS_ITEM,        // MenSelchrState0005_TopN: the ITEM button (a room's PUBLIC)
        CSS_STAGE,       // MenSelchrState0006_TopN: the STAGE button (a room's FFA)
        CSS_READY,       // MenSelchrReady_TopN: the READY TO FIGHT banner
        CSS_MODELS
    };
    // (ITEM and STAGE on a character select without Brawl's online art: the plugin's own, made
    // from the disc's, once there: button_art.h)
    u8* cssModel(u8* task, int which);
    // The task's own model, never the plugin's.
    u8* cssModelOwn(u8* task, int which);
}
