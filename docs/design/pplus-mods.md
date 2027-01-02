# Mods of Project+ in the P+ online flow (2026-11-15, REX 2026-11-16)

Cobalt and Project+ Ex are Project+ v3.2 with BrawlEx: more characters and stages on the same
engine. REX 0½ Hotfix 1 is an older P+ code base with BrawlEx and launchers of its own. They play online the way P+ does: the game's own online menus, matchmaking, rooms, the
waiting room and gameplay rollback, with our plugin on the mod's SD card. This is not a Brawl Mods
room (`brawl-mods.md`: the whole machine rolled back, the launcher holding the room), which stays
the way to play every other build.

Scope (the user's, 2026-11-14 and 15): Cobalt 1.34 and Project+ Ex 1.8; 1v1 matchmaking (Unranked,
Direct) and rooms. The 2v2 queue and potato mode are P+'s alone; Ranked came to Cobalt and REX on
2026-12-04 with a rating and leaderboard of their own (section 8). REX 0½ Hotfix 1 joined on
2026-11-16 (P+'s legal stage list, at full parity), with the Network heap
in memory IOS keeps (Dolphin only) and the MMU off for it; what it needed is `docs/game-code.md`
section 11, "REX 0½ Hotfix 1 on the plugin".

What is not built: the launcher's screens. Everything below them is.

## 0. The model (2026-11-16, after three mods)

A build is what a player boots: a disc, the file Dolphin boots, and the folder of an SD card the
game loads its files and codes from. Everything that differs between builds is one of five kinds,
and each kind has one home:

| Kind of fact | Examples | Home | A new build needs |
|---|---|---|---|
| **Identity** | which build is this | the key `<folder>:<hash>` (section 2) | nothing |
| **The game's own tables** | the roster, the stage select's pages, alt costumes, the Code Menu | read from the running game by the plugin's `Build` (`build.cpp`), by the code or data that is there, never by the build's name | nothing, or one more variant in `Build` when its lineage is new |
| **Placement** | where a line of ours has room on its screens | numbers in its entry of mm's games table (`layout`, section 3) | the numbers, when its menu art is not P+'s |
| **Policy** | modes, stage lists, pairing | its entry of mm's games table (section 3) | its entry |
| **Delivery** | which file boots it, Dolphin settings it needs, which of the plugin's files it takes | its entry (`ownLauncher`, `plugin`), read by the launcher (section 4) and the harness; the harness's template says of itself which build it is (`build.json`, section 5) | `ownLauncher` if it boots its own launcher, `plugin` if it is not of P+'s own kind |

So a build is one entry of one table (`server/config/games.json`), which mm, the launcher and the
harness read, and the plugin has nothing per build: no list, no row of a table, no name.

**One plugin for every build (2026-12-06, card 1266).** Since PR #87's loader puts the plugin in a pool of its own, the reason for the per-kind files below is gone, and `PPOnline.rel` is built once with every switch on (`docs/design/plugin-every-build.md`). The entries' `plugin` field, the launcher's and the harness's variant files and the "wrong plugin" lock are gone; the paragraph below is how it was from 2026-11-16.

**One source, a plugin per kind of build (2026-11-16).** The plugin was one file for every build
until REX: what REX alone needs (its buttons as words, PLAY ONLINE brought back, the rules menu
made the vanilla way) came to 13.7 KB of code that Project+ carried too, in the Network heap its
biggest costumes also need, and a fix for one build could break another. Every build is tested on
its own anyway. So `game-code/build.sh` builds the one source three times
(`game-code/PPOnline/include/variant.h`):

| File | For | Has beyond P+'s own | In memory |
|---|---|---|---|
| `PPOnline.rel` | Project+ | nothing | 211,192 bytes |
| `PPOnline-pex.rel` | P+ v3.2 with BrawlEx (Project+ Ex, Cobalt) | BrawlEx's roster file, hidden alt costume sets, a Code Menu of up to 256 lines | 212,980 |
| `PPOnline-rex.rel` | REX | the above; P+'s older stage select; the roster file moved; models found by name; word buttons; PLAY ONLINE restored; the rules menu rebuilt; other fonts; the game's own boot path | 225,416 |

The switches are by what a build has (`PPON_BRAWLEX`, `PPON_OLD_STAGE_SELECT`,
`PPON_WORD_BUTTONS`, ...), never by its name, and the code under one still finds its thing in the
running game as before; a variant is a set of them. What a switch turns on is a file of its own
(`PPOnline/source/variant`: `word_buttons.cpp`, `rebuild_rules.cpp`, `restore_online.cpp`,
`other_fonts.cpp`, `brawlex.cpp`, `old_stage_select.cpp`, `models_by_name.cpp`), empty in the
plugins built without it, behind a header whose functions do nothing there; the files every
plugin has call those and carry no `#if` on a switch, so a change to one build's own code cannot
change another build's plugin (2026-11-17; with it Project+'s plugin came out 24 bytes smaller
and REX's, whose parts are now separate functions, 1.9 KB larger in its own 1.3 MB pool). A
build's entry names its file (`plugin`:
`pex`, `rex`; none is P+'s own), the launcher and the harness put that file on its card (as
`PPOnline.rel` there, the name the loader reads itself by), and the plugin's profile carries its
variant (bits 16-17; Dolphin's log: "plugin pex"). The wrong file does not half-work: a build of
a kind the plugin on its card was not built for (BrawlEx under P+'s own, P+'s older stage select
under a v3.2 one) does not meet the contract (`0x800`), so its online modes are locked and
Dolphin's log names the three files (`test_build_profile.py`, on each mod with P+'s own plugin).
`build.sh` also fails when a plugin is over its memory budget (222,000 bytes for the two that
live in P+'s Network heap; REX's is linked into a pool of its own), and prints what each has left.

**The contract.** The plugin is built on P+'s codes, so a build plays online when it has them
where a known design keeps them: the character select's slot table behind Brawl's own lookup, one
of P+'s two stage select designs, and the File Patch Code's folder (which names the build to mm).
`Build::profile()` (`build.h`) says what was found, in one word; it goes to Dolphin in PPOM's
BUILD (`profile`, `+0x48`), which logs it ("GameBridge: the game's build: stage
select P+ v3.2's, alt costumes hidden alt sets, Code Menu yes, alternate stages yes; it meets the
plugin's contract"), and `tools/gamecode/ppom.py read_build` reads it for the tests. A build that
does not meet the contract has its online modes locked on the ONLINE page, the buzzer on A and
"This game can't play online here." in the description line (`OnlineMenu::modesLocked`, as for a
player who is not logged in), and Dolphin's log says what is missing, instead of a match setup
that fails halfway. Checked on
the plain Brawl disc, which has none of P+'s codes: "online modes locked, missing: a stage select
of P+'s".

**A table that is not found is not there.** It reads as empty and nothing is written, never P+'s
address used anyway: that address is something else on another build (on Brawl's disc P+'s
alternate-stage word is an instruction of the game's code, and P+'s stage pages are other data).
Three older fallbacks to P+'s lists remain, each only where a build gives nothing to read: the
roster when the slot table's lookup is not the one `Build` knows, the legal stages when mm sends
no list (the tests' mm), and Dolphin's character list before the game published its own.

## 1. The game

The plugin and Dolphin read what differs between builds from the running game instead of P+'s
tables (`docs/game-code.md` section 11, "The build's own tables: P+ mods"): the character select's
slot table and roster, the alt costume code, the Code Menu's lines, the card folder, the stage
builder page, the waiting room's fighter, a room's cards under a taller grid; for REX also its
stage select's older tables, its stage kinds, a Network heap where the game destroyed its own, the
room's rules menu made from the build's main-menu archive, the room's buttons as words on a
character select without Brawl's online art, the character select's models found by name, the
connect code's '#' in the keypad font's own glyph, and the main menu's PLAY ONLINE button brought
back where REX had moved it off the screen. Nothing is keyed to a build's name; what only one
kind of build needs is compiled into that kind's plugin alone (section 0).

## 2. Which build a game is

P+ and these mods boot from the same launcher files and differ in their folder on the SD card. So
a build is named by what decides its code (`core/include/BrawlOnline/Online/GameBuild.h`, in the
online core Dolphin and EmissaryRecomp share):

    <folder>:<32 hex digits>

- `folder`: the folder the running game loads its files from, read from the File Patch Code's path
  in the game's memory (`0x80406920`: `/Project+/`, `/Cobalt/./`, `/P+Ex/././`, `/rex_/`).
- the digits: the first 32 of the SHA-256 of `boot=<sha256>\n` (the file Dolphin booted: P+'s
  launcher for P+ and its v3.2 mods, REX's own `REX Netplay Launcher.elf` or Offline one for REX) and
  `<NAME>=<sha256>\n` for each of `NETPLAY.GCT`, `NETBOOST.GCT`, `RSBE01.GCT`, `BOOST.GCT` in that
  folder (`-` for a file that is not there).
- **The codesets' folder (2026-12-12, Combo Mode).** The codesets are read from the first of the
  folder and the folders above it that has any (`GameBuild CodeFolders`). Every build before kept
  them in its file folder; Combo Mode 1.2.1 loads its files from `/ComboMode+/rsbe/` and keeps its
  codesets (and `Source/`, its Code Menu add-ons) in `/ComboMode+/`. Its key is
  `ComboMode+/rsbe:<hash of /ComboMode+/'s codesets>`. The launcher (`plus_family.rs code_folders`,
  EmissaryRecomp's `readNetplayCodeset`, the netplay Code Menu fix), `game_key.py`,
  `mod_template.py` and the harness's recomp instances follow the same rule.

`tools/gamecode/game_key.py CARD FOLDER BOOT_FILE` computes it from a card image; the launcher has
the same function (`dolphin_mods/src/plus_family.rs game_key`); the three agree on a test vector.

Dolphin resolves the key once per boot, when GameBridge first finds the plugin's block (the game
is up; a few seconds after boot), before it services anything the game asks. The online connection
waits for it: `hello` is sent only once the key is known (or 45 s after a boot without the plugin,
or at once for a whole-machine session, which has none). A create or join the launcher handed over
during the boot waits for the build itself, up to 180 s (`REQUEST_WAIT_SECONDS`), and does not time
out meanwhile: the request is for the game's own menus, and a mod whose card boots slowly must not
be taken for P+ (an empty `game`), which would put it in a P+ room. If the build still becomes
known after a `hello` that named none or another (the plugin came up late, another game was
booted), the connection is closed and made again when no room would go with it; a request still
pending goes again on the new one. Never under a whole-machine session. `hello` and every
`create-ticket` carry the key as `game`; a Dolphin that knows none sends none.

**EmissaryRecomp** runs the same core, so it resolves and sends the key the same way. It boots no
launcher file: it installs the codeset itself (the launcher gives it the folder's `NETPLAY.GCT` and
`gc.txt`, the codes P+'s Netplay Launcher loads for that folder), so the boot in its key is the file
the netplay Dolphin would boot for the same game, which the launcher passes in
`BRAWL_ONLINE_BOOT_FILE` (read at start-up, `BrawlOnline::InitCompat`). A recomp and a Dolphin on
one build then have one key, and mm pairs them as any two players of that build. A recomp started
without it has `-` there, which no listed mod has: P+ plays as before (any key in P+'s folder is
P+), a mod is refused. A recomp built from a core before this sends no `game` at all, so the
launcher never starts a mod in one (section 4).

## 3. The server

`server/config/games.json` (`MM_GAMES_FILE` replaces it; `mm::games`) lists the builds:

```json
{"games": [
  {"id": "pplus", "name": "Project+", "folder": "Project+"},
  {"id": "pex-1.8", "name": "Project+ Ex 1.8", "folder": "P+Ex", "codes": ["812d…", "1107…"]},
  {"id": "cobalt-1.34", "name": "Cobalt 1.34", "folder": "Cobalt", "codes": ["fe22…", "ee8a…"],
   "layout": {"sssLine": [276, -359, 596, -399, 0.8], "cardPlates": [-22.6, 14.5, 4.3]},
   "stageSelect": [1, 2, 3, …], "starters": [25, 33, 1, 46, 4], "counterpicks": [9, 35, 12, 2, 30],
   "rulesets": {"direct": {…}, "unranked": {…}}},
  {"id": "rex-0.5", "name": "REX 0.5", "folder": "rex_", "codes": ["747b…", "2ca7…"],
   "ownLauncher": true, "layout": {"sssLine": […], "cssBar": […], "cssButtons": [[…], …]},
   "starters": [1, 4, 41, 33, 46], "counterpicks": [12, 7, 35, 45],
   "rulesets": {"direct": {…}, "unranked": {…}}}
]}
```

- The first entry is the default, P+. No `game` (every build before the field) is P+, and so is
  any codeset in P+'s folder: the server does not look at which. The launcher does (since
  2026-12-23): Play refuses a P+ card whose `NETPLAY.GCT` or `NETBOOST.GCT` is not the pinned
  release's ("This is not the correct P+ build", `dolphin_install/src/pplus_builds.rs`), so a
  community build of P+ in P+'s folder no longer meets P+ players. Files under `pf/` are not checked.
- A mod must be listed with the exact hash of its release (`codes`: one per boot file, the Netplay
  and the Offline Launcher's). Anything else is refused at `hello` and at a ticket: "This version
  of Cobalt can't play online here yet." A new release of a mod plays once its entry is added, as
  another `id`, never against the old one. That is the version pin, of the same kind as P+'s own
  (the launcher knows a P+ release by its `NETPLAY.GCT`): the codesets, not the files under `pf/`
  (section 7).
- **Pairing.** A ticket keeps its game's id. Unranked pairs only equal ids; Direct between two
  builds tells both ("BB#22 is playing Project+."); a room keeps its creator's id, refuses a join
  from another ("That room plays another game."), and refuses a game ticket from another.
- **Modes.** A mod plays Direct, Unranked and rooms unless its entry lists `modes` (Cobalt and
  REX list `ranked` too, section 8). A mode it does not play answers "Ranked isn't on Project+ Ex
  1.8 yet."; the 2v2 queue is P+'s alone.
- **Stages.** A mod's `rulesets` entries replace `config/rulesets.json`'s per mode; a mode without
  one plays the shared entry. `starters` and `counterpicks` are the stages of a room's default
  ruleset. P+ Ex's stage select is P+'s, so it has neither. `stageSelect` (card 1297, 2026-12-07)
  lists every stage the build's stage select offers, read off the build's own tables (its stage
  switch's pages and slot table, or its `StageTable.asm`; the names from `pf/stage/stageslot`). A
  stage id names another stage on another build (P+'s 0x09 Temple of Time is vanilla Pirate Ship),
  so with it mm refuses at start an entry whose lists hold a stage not on it, or that plays a mode
  without its own list (the shared lists are P+'s numbers), and a room refuses a ruleset of the
  build with a stage not on it ("That ruleset is for another game."). REX, Raturdays and vBrawl
  have one; P+, P+ Ex and Cobalt (its lists are the user's, by its own slots) have none, and
  nothing is checked for them. Dolphin's set setup never falls back to P+'s starters on a mod
  (`GameSetup.cpp` `OwnFallback`): a list it cannot play (a stage the build lacks) becomes the
  build's own starters topped up to five from its counterpicks, and with fewer than five stages
  there is no set.
- **Rulesets.** A stage id names another stage on another build, so a published ruleset says
  which build its stage ids are of: `game` in its JSON, mm's id of the mod, left out for P+ (so
  every P+ ruleset keeps its JSON and hash; `docs/rulesets-protocol.md`). A room plays its own
  build's rulesets only: `room-create {ruleset}` and `room-ruleset {code}` with another build's
  answer "That ruleset is for another game." The account's remembered ruleset is one ruleset: a
  room takes it when it is of the room's build (the game's Create Room always asks for it), a
  ruleset of the room's build becomes it, and `room-ruleset` without a code forgets it only when
  it is of the room's build. Nothing publishes a mod's rulesets yet but the tests (the launcher's
  Rulesets page makes P+'s); a mod's room otherwise plays its build's default and the host's own
  edits of it (the stage switch, the rules pages).
- **Spectating.** A mod's match is streamed between its players' games as any other (the
  digests are compared) and never listed: a spectator's Dolphin plays a stream on P+'s card,
  where a mod's characters and stages are not. Also for a match read back after mm restarted
  (`mm_matches.game`).
- **Placement** (`layout`; the user's, 2026-11-15: a per-build placement; as numbers since
  2026-11-16). A few of the plugin's own things sit where the build's menu art leaves room, which
  nothing in the game says. The plugin places them by the numbers in its LAYOUT (a section of the
  PPOM block named by two header words that were reserved: no version change; `layout.h` says
  each number), which hold P+'s places from the moment it is loaded (`layout.cpp`). A build whose
  art differs has its own in its entry: mm sends the entry's `layout` in the `hello-resp` that
  answers that build's `hello`, and Dolphin keeps it (`GameBuild::Layout`) and writes it over
  P+'s in LAYOUT while the game is on its menus; a group the entry has not stays P+'s. So a build with
  other art is an entry's numbers, not a change of the plugin. (Until 2026-11-16 the entry had two
  row numbers, `sssLine` and `cardPlate`, of tables inside the plugin, in a byte of LOCAL: each new
  layout was a plugin change and a table change, and one number chose three tables.) The groups:
  - `sssLine` (x1, y1, x2, y2, scale): the stage select's turn line ("ANYONE: Everyone picks at
    once", a set's strikes and picks). P+'s is the header strip, on the "STAGE SELECT" line.
    Cobalt's is in its header strip too, moved right of P+'s (x 276..596, y -359..-399), between
    "STAGE SELECT" and "1 VERSUS", so a line as long as "ANYONE: Everyone picks at once" clears
    both. Cobalt X's stage select has a big preview in the middle (the Cobalt logo with no stage
    under the cursor, else the stage's picture with its name banner below it): from 2026-12-04 the
    line was under the logo, which put it over the bottom of the stage's picture (board card,
    2026-12-09), and before that it was under the button legend right of the preview, where
    Ranked's second card stands. REX's is the strip along the top
    between BACK and "STAGE SELECT". vBrawl's stage select has no header strip: at P+'s place the
    line was white on its white art, under the "(X) STRIKE" the plugin draws above the stage
    icons (board card, 2026-12-08). Its line is in the white band along the top, above that
    "(X) STRIKE", at scale 0.7 (x 240..700, y -408..-448), in `cssText`'s colour (black); from
    2026-12-08 it was in the left third, over the top of Brawl's stage picture there (2026-12-09).
    REX Raturdays had REX's numbers, which there put the line against the top edge of the
    screen. Its header strip and the gap between its preview and its icon rows are no use: the
    game draws its header art and the icons over this window, so the line does not show there.
    It is in the left column, under P1-P4 and above the card Ranked shows beside the icon rows,
    at scale 0.6 (x -887..-461, y 40..0; 2026-12-09); from 2026-12-09 it was over the bottom of
    the stage's name banner. In this window y grows down the screen, about 2.25 pixels a unit at
    2484x1440 at scale 0.8.
  - `cardPlates` (P1's plate's middle, the step to the next card's, half its width): on a room's
    character select, A on a card's name plate sits that player out, and the pencil beside it
    opens the name tags. P+'s card has the pencil in a strip left of the plate; Brawl's own card,
    which Cobalt has, has it at the plate's right end, inside the game's one button for both, so
    with P+'s numbers an A on Cobalt's pencil sat the player out.
  - `cssBar` (14 numbers: the status line, the own code, the room's lines, the text size) and
    `cssButtons` (per button the window and the hand's rect): the character select's bar, and
    where the room's buttons go where the character select has no online art: Brawl's own
    buttons read from the player's disc (`button_art.cpp`, 2026-12-07), words where those cannot
    be had. REX has both.
  - `sssCards` (left x, y, right x, y, scale; 2026-12-07): Ranked's stage select cards, this
    player's on the left. P+'s stand left and right of its stage preview (-29.4 / 30, scale 0.92).
    REX's stage page runs the width of the screen, so there each card covered the grid's outer
    columns; its cards are in the strips beside the grid at scale 0.52. REX Raturdays' stage
    select is its own, nearer P+'s: two rows of five icons low in the middle under a wide stage
    preview. Its cards are P+'s size and x (-29.4 / 30, scale 0.92), lowered to the icons'
    middle (y -10), each beside its end of the rows (2026-12-09; REX's numbers put them small
    at the screen's edges there). vBrawl's strike
    page reaches the right card's place (its Battlefield tile was under the card) and leaves
    the left third of the screen empty: both cards stand there side by side at full size
    (-31.6 and -16.4, scale 0.92), this player's on the left, about 60 px clear of the first
    stage tile.
    LAYOUT grew by this group from 0xD0 to 0xE4 bytes; Dolphin writes a group only into a
    LAYOUT that holds it, so an older plugin keeps P+'s place.
  - `cssText` (r, g, b, column, column text size; 2026-12-08): the room's own lines on the
    character select, the host's ("Host: name", for the host "A: open/close / Hold A: kick") and
    the ruleset with the set or the stage choice. P+'s are white, the ruleset line one line
    across the gap between the grid and the cards (`cssBar` [10..12]). Cobalt's grid has a 7th
    row there, which covered the line; vBrawl's (Brawl's) grid reaches the cards too, and its art
    is white, so the white host lines could not be read. The colour is the stage select's turn
    line's too (`sssLine`) where it is not white (P+'s white keeps that window's own).
    With column 1 the ruleset line is a
    column of short lines ("Ruleset:", its name, "Bo3:", the score, or the stage choice),
    left-aligned in `cssBar` [10]..[11] from [12], here under the host's lines in the empty strip
    left of the grid; a line wider than the column is narrowed to fit. Cobalt: white, the column
    at the host's x (-905..-690), y 170, text size 0.6. vBrawl: black (0, 0, 0), the column to
    -720 (short of the grid's shadow), size 0.5. LAYOUT grew from 0xE4 to 0xF8 bytes, as with
    `sssCards`: an older Dolphin (or the recomp's core until its bump) leaves the plugin's white
    one-line default.
  - `hazards` (one number; 2026-12-08): 0 P+'s per-stage hazard switch, 1 none. P+ copies its stage
    select's hazard bit (stage select data `+0x25`) into the match (`gmGlobalModeMelee +0x29`, `0x20`,
    `Random.asm` setupMelee hooks), and P+'s own stage modules read it (its `_ht` / `_static` /
    `_notransform` ones). REX and Raturdays (whose stage select had its hazard switch taken out:
    "Hazard Switch removed" in their `Random.asm` and `StageFiles.asm`) and vBrawl (the disc's stage
    modules) copy the bit too but no stage reads it: in room games with hazards off, REX's Fountain of
    Dreams' side platforms still rise and sink and vBrawl's Lylat Cruise still tilts, where P+'s
    Fountain's platforms stay put (harness screenshots, 2026-12-08). So those three are `[1]`: their
    rules in this table have hazards on and no stage of their own, mm plays every room's and mode's
    rules so (`common::rooms::hazards_for`), the launcher's ruleset editor has no hazard switch or
    per-stage hazard buttons for them (`game_stages.ts gameHazards`), and the room's STAGE SWITCH
    no hazards (Z does nothing, the legend leaves them out; `stage_switch.cpp`). LAYOUT grew from
    0xF8 to 0xFC bytes.
  - `sssHint` (middle x, y, the button's height, in the stage select's units; 2026-12-09): where
    the plugin draws P+'s "(X) STRIKE" while X strikes (`sss_strike_hint.cpp`). Without it, P+'s
    rule: over the icons on a P+ v3.2 stage select without P+'s own legend (vBrawl), none on any
    other. REX Raturdays' stage select (REX's older design) has no legend and its title block
    sits where vBrawl's hint goes, so its entry puts the hint under that title in the top right,
    where P+'s legend is: [27.6, 11.2, 3.2], in the build's text colour (`cssText`, white there).
    LAYOUT grew from 0xFC to 0x108 bytes; an older Dolphin (or the recomp's core until its
    bump) writes none, so the hint is not drawn there.
  - `autoLCancel` ([1] on; 2026-12-10): not in this table. mm adds it to a build's `hello-resp`
    layout when the build's Unranked rules have auto L-cancel on (Cobalt's; engine.rs
    `hello_layout`). The waiting room's practice match is set up before any ticket, with no
    rules from the server, so the plugin plays its built-in set there (`applyRules` without
    SESSION rules), whose auto L-cancel was P+'s, off: Cobalt's matches had it on and its waiting
    room off. That set now takes the build's (`g_autoLCancelDefault`). LAYOUT grew from 0x108 to
    0x10C bytes; with an older Dolphin (or the recomp's core until its bump) the room stays off.
  - `cardRects` (3 x [x0, x1, y0, y1]; 2026-12-12, Combo Mode): the hand's rects on a room's card
    where the build's cards are not in P+'s row: the card (the host's A on another's opens,
    closes or, held, kicks), its name plate (A sits out) and its team flag (A picks the next
    team), each from the card's own place in the card's own units (hand units over its scale).
    The plugin finds where each card is: its panel model's world matrix, less the offset the
    plugin gave it (`room_css.cpp` `learnPlaces`), and moves the four areas to their slots across
    and down from those places. Only where the places are not P+'s row (one height, 16 apart: every
    build before Combo Mode) do the hit tests use these rects; P+'s card's are the plugin's
    default. Combo Mode's two cards each side of its grid, at 0.861 of P+'s size, with its own
    card art: [[-7.9, 6.4, -9.4, 8.6], [-5.1, 7.0, -9.35, -6.05], [-8.1, -4.3, 4.5, 8.0]] (the
    harness's hand over its local card: Brawl's buttons there, and the card's art in screenshots).
    LAYOUT grew from 0x10C to 0x13C bytes; with an older Dolphin the rects stay P+'s, scaled.
  - `mkClause` ([1] on; 2026-12-13, vBrawl): the rules menu's DAMAGE GAUGE line (MORE RULES, set
    rule +0xC) is the MK stage clause instead (`stage_switch.cpp` relabels the row "MK STAGE
    CLAUSE", `rules_pages.cpp` its footer, `room_rules.cpp` edits and sends it as
    `RoomRulesRequest.mkClause` +0x2F; SESSION `Special.mkClause` +0x28). The match itself plays
    the gauge from `damageGauge` as before: the menu's line holds the clause only while the menu
    is open, and its closing puts the gauge back. See "The MK stage clause" in
    `docs/design/room-rules.md` §5. LAYOUT grew from 0x13C to 0x140 bytes; with an older Dolphin
    the line stays DAMAGE GAUGE.
  - `finalSmashGuard` ([1] on; 2026-12-17, Combo Mode): a fighter without a Final Smash (the
    game's Final work flag 0x12000006 off) is kept from going from a taunt (status 0x10C / 0x10D)
    to 0x116, its Final Smash status (`final_smash.cpp`, which wraps changeStatusRequest). Combo
    Mode 1.2.1's Marth's up taunt goes to 0x116 on B. Only on that entry: other movesets use 0x116
    as an action of their own (bug report #784: Cobalt's Sora lands from his air down special
    through it; Cloud's air down special and Kazuya's side special go to it as well). LAYOUT grew
    from 0x140 to 0x144 bytes; with an older Dolphin, or a Dolphin that has not heard from mm, the
    guard is off.
- **Records.** `mm_matches.game` (`migrations/0054`; `0055` lets mm's own database role read it
  back with its recent matches after a restart) is the id, empty for P+. The match history
  carries it (`game`), the room list carries a mod room's id and name (`game`, `gameName`), and
  Unranked's hidden rating is moved by P+ games only.

### REX 0.5's stages (P+'s legal list, the user's, 2026-11-16)

REX plays P+'s lists: the same stages by name, in REX's own slots (its `StageTable.asm`). Temple of
Time is REX's `0x29` (P+ `0x09`), Fountain of Dreams `0x07` (P+ `0x1F`), Metal Cavern `0x79` (P+
`0x05`), Bowser's Castle `0x6B` (P+ `0x06`); the rest have P+'s kinds. So REX's entry is P+'s
Ranked, Direct and Unranked lists mapped, Fountain of Dreams with its hazards as on P+
(`hazardStages: [7]`); `mm::games`' test holds it to P+'s lists. Since 2026-12-08 its Direct is its
casual list, Unranked's thirteen, which a room's default (`starters`, `counterpicks`: Ranked's nine)
draws its single games' random stages from too, as every game's do
(`mm::games` `every_game_draws_its_casual_stages_from_one_list`, `rooms::RoomBook::random_stages`). Its `layout` has the turn line's
place (the strip along the top between BACK and "STAGE SELECT"), its bar's windows and its
buttons as words; its cards are P+'s.

### Cobalt's banned characters (2026-12-16)

Cobalt 1.35's entry bans 15 characters online (`bannedCharacters`), as Giga Bowser and Wario-Man
are banned on every build: a lock-in with L held on their slot plays the slot's own character.
They are all off Cobalt's roster (`CSSRoster.dat`); each is a hold-L load or a hidden fighter. On
Cobalt a BrawlEx kind is its CSS id and fighter id (`pf/BrawlEx/FighterXX.dat`, folder name):
`0x47` royspecial, `0x49` hector, `0x4A` metalsonic, `0x4B` godzilla, `0x4C` falcospecial, `0x54`
marisa, `0x5A` shulk, `0x5E` daisy, `0x60` knucklesc (its FighterConfig is on the card but its
fighter folder is not, so it crashes), `0x61` ikeu, `0x6A` swordganon, `0x71` palutena, `0x7A`
wolfspecial, `0x7B` terry, `0x7C` drmario. An old Dolphin or recomp core that does not pass the
list on to the game plays them as before.

Cobalt 1.35.2 (2026-12-17) bans one more, `0x5C` fierce: its card dropped `pf/fighter/fierce/` but
kept its FighterConfig, and two slots (CSS ids `0x3F` and `0x7D`) still load it with L held
(`Source/ProjectM/CSS.asm`'s Shield Rewrite Data), so it would crash as knucklesc does.

Bug report #785 (2026-12-17) bans Kirby's L-load as well, `0x5F` kjoe (Knuckle Joe), in both
Cobalt entries; it had been left playable. With it every L-load in Cobalt's table is banned online
but Ice Climbers' solo Popo (`0x37`, online on no build): Wario's (`0x35`) is Wario-Man.
`test_cobalt_l_loads_lock_in_with_l_held` checks that no other L-load is locked in and that
Kirby, Bowser and Mario with L held play themselves.

### Cobalt's stages (the user's Ranked list, 2026-12-10)

Stage kinds as Cobalt's stage slots number them (launcher `common/game_stages.ts`):

| | | |
|---|---|---|
| Starters | Castle Siege `0x19` | Smashville `0x21` |
| | Battlefield `0x01` | Pokémon Stadium 2 `0x2E` |
| | Radical Highway `0x4A` | |
| Counterpicks | Green Hill Zone `0x23` | Frigate Husk `0x0C` |
| | Final Destination `0x02` | Skyworld `0x1E` |

- Ranked strikes game 1 among the five starters (1-2-1); games 2+ pick from all nine.
- The first list (2026-12-07) had Castle Siege / Temple of Time `0x09` as two that count as one
  (Temple of Time with the counterpicks) and Luigi's Mansion `0x04` where Radical Highway is. Both
  left the list on 2026-12-10 (board card).
- 2v2 plays the same nine, and a room's default has them as its lists (since 2026-12-08, as P+ default
  has P+'s Ranked nine; until then the casual list). The casual list (Unranked, Direct, and a room's
  default's single games' random stages, and the netplay random switch our card copy writes) is
  Cobalt's own default random stage switch, stage for stage (bug report #583, 2026-12-10, launcher
  0.2.42): the stages Cobalt 1.35's `pf/stage/switch/Switch00.rss` has on. That file is the preset 0
  Cobalt loads offline (`Random.asm` `DEFAULT_RSS_INDEX` 0; the netplay build's is `0xFF`, P+'s copy),
  with its own page table (27 and 33 stages, not the 21/21/19 of P+'s SwitchFF; since bug report #606,
  2026-12-11, our card copy writes it as the netplay boot's SwitchFF.rss, so the online stage select
  and offline play in the netplay boot show Cobalt's pages too), and the reporter curated it. 29 kinds: Midair Stadium, Castle Siege, Last Corridor,
  Phendrana, Zoness, Kalos Pokémon League, Arena Ferox, Xenoblade Chronicles, Dive to the Heart,
  Infinite Glacier, Velvet Room `0x52`, Green Hill Zone, Final Destination, Frigate Husk, Skyworld,
  High Entia Tomb, Entrance `0x29`, Central Highway, Temple of Time, Smashville, Battlefield, Pokémon
  Stadium 2, Radical Highway, Sectonia's Gem `0x1F`, Twilight Castle, Death Race, Shadow Moses Island,
  Old School Building, Remix. Luigi's Mansion, a Ranked starter, is not on it. Until then the list
  was the Ranked ten and the rest of P+'s first page's places (22 kinds), which on Cobalt put Bowser's
  Castle, Sky Sanctuary Zone, Distant Planet, Yoshi's Island, Wario Land, Metal Cavern, Dream Land and
  Delfino's Secret (all on Cobalt's own second page) in Unranked. The retired 1.34 entry keeps that list.
- `stageSelect` is Cobalt's 61 kinds, so mm refuses a list or a room ruleset with a stage Cobalt's
  stage select lacks.
- "Any PS2 variant" needs nothing: an alternate is the same kind with a button held.
- The list before (2026-11-15) paired each starter and counterpick with another stage: Battlefield /
  Zoness, Pokémon Stadium 2 / Midair Stadium, Castle Siege / Dive to the Heart, Radical Highway /
  Luigi's Mansion, Final Destination / High Entia Tomb, Green Hill Zone / Dead Line, and Frigate
  Husk / Sectonia's Gem (Fountain of Dreams' slot `0x1F` with L held, which a list of kinds can't
  name).

### Combo Mode 1.2.1 (board card, 2026-12-12)

A combo mod of vanilla Brawl by djpvstv (vBrawl's maker) and OurBoyFoxy, built on P+ v3.2's code
framework (P+Ex's SlotEx and BrawlEx, Code Menu add-ons, AsyncRSP, P+'s stage select): mm's
`combo-1.2.1`, catalog `combo-mode`. Its files are in `ComboMode+/rsbe`, its codesets in
`ComboMode+` (section 2), and it boots its own launchers ("Combo Mode Netplay Launcher.elf",
"Combo Mode Offline Launcher.elf": `ownLauncher`; the netplay one loads `NETPLAY.GCT`, its D-pad
choices at boot other folders' codesets). Its releases are on GitHub
(ComboModeDevelopment/Combo-Mode-Releases), the files on MediaFire, which a launcher cannot fetch
(Cloudflare): the store's copy is its source.

- **Stages.** P+ v3.2's stage select with its own `SwitchFF.rss` (and `Switch00`-`02`, the same
  pages): 49 kinds on three pages of 14/14/21, its default random switch the first page. Names are
  from its stage name images (`game_stages.ts COMBO`). Its legal stages are its first page (rows of
  4, 4, 4 and 2) but The Pit `0x45`, a smaller Final Destination, which no list has (the user's
  list, 2026-12-13). The Pit is not played online at all (board card, 2026-12-13): our copy of the
  card takes it off the first page of `SwitchFF.rss` and of its presets `Switch00`-`02` (the game
  loads a preset's page table with its switch; `game_stages.ts HIDDEN`, `netplay_stages.rs
  without_stages`: the page table without its slot, the stages after it one place on with their
  random switch bits), so the netplay boot's stage select (online, and offline play there) shows 13
  on page 1, which Combo's own `MenSelmapPos_TopN` lays out as rows of 3, 4, 4 and 2. mm's
  `stageSelect` leaves it out (no ruleset of Combo may name it) and the Rulesets page does not offer
  it; its name and icon stay for a recording. A host whose launcher is older still has it, and a
  machine whose stage select lacks it refuses a session on it (`StageLegal::selectableKind`). Unranked and Direct (and a room's default's random draws, the netplay random
  switch) play those 13. Ranked, 2v2 and a room's default play the first ten, leaving out Metal
  Cavern `0x44` and the bottom row's Edo Town `0x46` and Bugaria Outskirts `0x47` (players asked for
  that), five each, Final Destination a counterpick and the rest as P+'s are: starters
  Battlefield `0x01`, Pokémon Stadium 3 `0x14` (P+'s Pokémon Stadium 2), Smashville `0x21`, Yoshi's
  Island `0x0D` and Wario Land `0x41` (a walled stage, as P+'s Luigi's Mansion and Temple of Time);
  counterpicks Final Destination (Melee) `0x02`, Snowman's Land `0x40` (Dream Land's layout, which
  is its R alternate; a P+ counterpick), Green Hill Zone (P+) `0x43`, Delfino Plaza `0x03`, Frigate
  Husk `0x42`. A room's default plays the casual 13 in its single games' random draws and the
  Ranked ten in its sets (strikes, counterpicks) and when the loser picks from the list. Every mode
  is 4 stocks, 8 minutes, as Project M (the user's, 2026-12-13).
- **No auto L-cancel.** Its rules menu's MORE RULES has Brawl's SCORE DISPLAY and DAMAGE GAUGE where
  P+'s has AUTO L-CANCEL and INPUT ASSIST (it has no P+ L-Cancel.asm), as vBrawl's
  (`Build::lCancelRules`). Those two are rules of their own (the user's, 2026-12-13): `MatchRules`
  `scoreDisplay` (default off) and `damageGauge` (default on), each written only when not Brawl's
  default. A room's host switches them on the menu's lines; SESSION carries them in Special's
  +0x26 / +0x27 (`hideDamage`: 1 hides the gauge; 0 from a core without them), ROOM_RULES' request
  at its +0x2D, and `applyRules` puts them into set rule +0xB / +0xC. No auto L-cancel or input
  assist is played or sent there. The launcher's ruleset editor and details show Score display
  and Damage gauge instead of Auto L-cancel and Input assist for Combo and vBrawl
  (`game_special.ts lCancelRules`; the website's ruleset page the same). An older Dolphin or
  EmissaryRecomp core refuses rules that use either ("Update to play with these rules.").
- **The LEGAL button** at the bottom right of its stage select is P+'s page button with Combo's
  art: "LEGAL" with a tick on the first page, "NOT LEGAL" with a cross on the others. Anyone picks
  shares the page as on P+ (`sss_cursors.cpp`: a turn turns the other players' pages, two turns at
  once end on one; `test_room_anyone_picks.py::test_room_anyone_picks` passes on Combo).
- **The Code Menu offline** (bug report #705, 2026-12-14). Its `dnet.cmnu` (as vBrawl's) has Code
  Menu Activation OFF (value and default 2 of Default / PM 3.6 / OFF; its `data.cmnu` has Default),
  and every game of ours boots the Netplay Launcher, offline too (the store has no other), so L + R +
  D-pad Down never opened it: no Debug Mode, hitbox display or Special Modes in Training or Versus,
  in Dolphin or EmissaryRecomp. Our copy of the card gets `data.cmnu`'s activation into `dnet.cmnu`
  (`netplay_menu.rs activation_as_offline`, with the other card fixes), and Other Games' Play offline
  writes that one file too (a room keeps the card's own). Online the plugin has it OFF whatever the
  file says (`codeMenuOff`), as on P+, whose menu has Default. Checked in the harness on Combo's
  card: L + R + D-pad Down on the offline Versus CSS opens it, and Debug Mode ON sets `0x80583FFF`.
- **No Final Smash from Marth's up taunt** (board card, 2026-12-14). Its `FitMarth.pac` starts
  both up taunt subactions (AppealHi `0x1BC`/`0x1BD`) with "change action to `0x116` on a B
  press", so B during an up taunt played his Final Smash with no Smash Ball. The plugin refuses a
  fighter's request for status `0x116` (every fighter's Final Smash) while neither it nor its
  entry's active fighter has the game's Final work flag (`0x12000006`, on from setFinal to the
  end of the Final Smash): `final_smash.cpp`, a wrap of soStatusModuleImpl::changeStatusRequest
  (sora_melee .text+0x74B94), in every build and match the plugin runs in, offline too.
  `test_final_smash_needs_one.py` on Combo's template: without a Final Smash the taunt plays out
  (with the plugin before, 0x116 13 frames into the taunt); with one given at the countdown
  (`PPR_GPRB_FORCE_FINAL`) the same taunt and B start it, under a distance-2 sync test with no
  mismatch. Not checked: a real Smash Ball, P+'s Final Smash meter, Ice Climbers, other builds,
  EmissaryRecomp.
- **Hazards.** P+'s per-stage switch (no `layout.hazards`). Yoshi's Island, Green Hill Zone (P+) and
  Dream Land (Snowman's Land's R alternate) load P+'s own hazard-switch modules
  (`st_crayon_noshyguy_ht`, `st_greenhill_ht`, `st_dreamland64_ht`, the same files as P+'s); its
  other stages are the disc's modules (or its own `st_stadium`, `st_starfox`, ...) and keep their
  hazards whatever the switch says, as vBrawl's do.
- **Its stage select** has its own "(X) STRIKE (Y) MUSIC ALT" legend (CornerInfo), so the plugin
  draws no strike hint (a Ranked set played on it, 0 mismatches). Its icons take P+'s turn line's
  place (the first row of its 14-stage pages covers it) and P+'s right card's (the right card
  stood over the fourth icon of the middle row): the line is right of its title, above the icons
  and left of its legend (`sssLine` [470, -418, 900, -458, 0.7]), and both cards are in the empty
  left third, side by side at full size, as on vBrawl (`sssCards` [-31.6, 0, -16.4, 0, 0.92]).
- **Its character select** has a tall grid in the middle and the four cards two each side of it
  (P1 / P2 above P3 / P4), smaller than P+'s: a room moved every card along P+'s row, so a
  joiner at P4 saw their own card over P2's and P1's player's over P3's, each state box with its
  card. The plugin now finds the cards' places and moves them across and down; the host's A on a
  card, A on a plate and the team flag are hit-tested by Combo's `cardRects` (section 3). A
  choosing player's coin rests on their name plate there (Combo's own card art), so most of a
  choosing player's name is under it until they are ready.
- **Its main menu took PLAY ONLINE off** (shrunk to a speck under the frame's corner, no cursor
  link to it), so once a player backed out of the ONLINE page there was no way back in but a new
  boot. The plugin puts it back at the bottom right, right of DATA, with Brawl's own art and the
  cursor's links to it (`docs/game-code.md`, "The main menu's PLAY ONLINE on Combo Mode").
- **Special Versus** is Brawl's own (`game_special.ts BRAWL_SPECIAL`, as vBrawl).
- **Characters.** Its grid has 54 slots (Daisy, Geno, King K. Rool, Dark Samus, Kumatora, Mewtwo,
  Incineroar, Lucina, Roy, Isabelle, Little Mac, PAC-MAN, Sub-Zero, Cloud, Sephiroth, Knuckles,
  Shadow past P+'s). L held with X or Y steps a slot through its L-loads (SlotEx's table, its
  `DLC.asm`): Dr. Mario, Fox (Melee), Ganon, Mage Ganondorf, King Dedede (Ultimate), Lucario
  (Brawl) and (P+), Wolf (Ultimate), Snake (P+), Roy (Melee), Sheik and ZSS; Bowser's and Wario's
  are Giga Bowser and Wario-Man, which play their slot online (banned as on every build, though its
  web documentation lists Giga Bowser as a character of the mod). RANDOM with L+X / L+Y is Olimar,
  Ven or Greninja, on no slot of the grid; Olimar (kind `0x1A`) and Greninja (`0x44`) are
  unfinished and crash, so its entry bans them (`bannedCharacters` [26, 68]) and online RANDOM
  steps to Ven alone (`docs/game-code.md`, "Combo Mode's characters"). A later Combo release whose
  Olimar and Greninja work drops them from its own entry's list.
- **Its solo Pokémon shared one module** (bug report #679, 2026-12-13). Combo has P+'s "Solo
  Pokemon Trainer Pokemon" and P+'s three Pokémon modules on its card, but not P+'s module names
  (its `PokeTrainer.asm` lacks them) and no BrawlEx FighterConfig for kinds `0x1D`-`0x1F` (REX
  and Cobalt name the files there), so Charizard, Squirtle and Ivysaur all loaded `ft_poke.rel`.
  Two of them in a match shared it in the overlay heap of the slot that loaded first; when that
  player picked another fighter while the other Pokémon stayed loaded, the new module did not fit
  ("gfModule::create Error : Can't Alloc Heap Buffer", PPCHalt: EmissaryRecomp closed, Dolphin
  froze; offline and online alike). The plugin gives each Pokémon P+'s name for its own module
  in the table the fighter loader reads (`Build::soloPokemonModules`, `docs/game-code.md`,
  "Combo Mode's solo Pokémon modules"); `test_solo_pokemon_modules.py` on P+ and Combo.
- **The waiting room** is the disc's Online Training (its stage slot `0x37` names
  `Training_Room.param`, `st_otrain.rel`), as vBrawl's: the room makes no second Sandbag.
- **The Code Menu**: its `dnet.cmnu` has every line where `data.cmnu` has it, so its add-ons
  (MECH_HUB and the rest) need no fix.

## 4. The launcher

`dolphin_mods/src/plus_family.rs`: the supported builds (`plus_family_builds`) are mm's games table itself,
bundled with the launcher (`server/config/games.json` without its first entry, Project+: id,
name, folder, the keys of its boots, and `ownLauncher` for a build that boots its own launcher,
REX), so a build is listed once; the client workflow builds on a change of that file too.
`identifyPlusFamilyCard` (reads a Brawl Mods game's SD card: which supported build
it is and the file to boot, P+'s Netplay Launcher or the game's own `launcherPath`, or none),
where the plugin goes (`/<folder>/pf/plugins/PPOnline.rel`), which of the plugin's files that is
(the entry's `plugin`: `defaultPluginLocation(env, build.plugin)`, `<resources>/plugins/PPOnline-pex.rel`
with its own manifest). For a build with its own launcher the netplay Dolphin also gets
`GameSettings/ID-<boot file>.ini` with `MMU = False` (`plusFamilyGameSettings`: REX ships with the
MMU on, and its online CSS makes null accesses that P+ makes too and that are fatal with it).

`DolphinManager.launchPlusFamilyDolphin(build)`: the plugin and the game's online files (the
fixes below) are written into the game's one card, and the netplay Dolphin boots P+'s Netplay
Launcher on it and the game's disc. From there the game is in P+'s online menus and names its build
to mm itself. One start at a time, as Play: a second call for the same game while it starts gets
that start's result, and Play or a playback waits for it.

**One SD card per game** (board card, 2026-12-11). Until then each game had two cards: the
downloaded one, never written, and a copy with the plugin (`<netplay>/pponline-sd-<id>`, and
`pponline-sd` for P+): 32 GB for Cobalt X and REX, and a copy per release that was never deleted.
Now online play only uses cards the launcher downloaded (`<netplay>/games/<id>/sd.raw`, and a
release kept for replays under `releases/`; never a card the player added, nor a game that was the
player's own copy) and P+'s `User/Wii/sd.raw`, and writes into them
(`dolphin_install/src/sd_card_in_place.rs`):

- `prepareCardInPlace` writes the files of ours (the plugin, the fixes) that the card lacks, after
  keeping the card's own file at each path beside it (`<card>.online/originals/`, or that it had
  none). Each start reads them back; what is right is not written again. With no files it puts the
  card back as it came: Other Games' Play offline does (`launchModsDolphin`), since Cobalt X's
  Code Menu fix rewrites its add-on index (`MECH_HUB/idx.dat`), which its own offline boot reads
  too. A file is only put back where the card still has what we wrote there. Other Games keeps one
  kind of our files in a lobby and in Play offline alike: the fixed fighter movesets
  (`fighter_relocs.rs`, taken from the kept online files, `plain_downloaded_card`). The moveset as
  it came relocates Master Chief's up-tilt hitbox numbers, so his up-tilt KOd at once in an Other
  Games room of REX or R+ (bug report #772). A room's players all play the host's card, so the
  card's content is in no build hash.
  Taking an entry off a moveset's table moves the names after it, also the part of the last name that
  runs past the moveset's stated size (Combo Mode's Roy Ex, stated 4 bytes short): with
  `statusAnimCmd_Catch` cut to `statusAnimCmd_Ca`, he froze whenever he grabbed (bug report #1199).
- The fixes read the card's own files, so they are made once per launcher from the card as it came
  (`cardOnlineFiles`: ours come off first) and kept in `<card>.online/files/`.
- An update makes the next release's card beside the card (`sd.raw.next`) and renames it into its
  place: the one time two cards are on the disk. The games manager then forgets what was kept
  (`forgetCardInPlace`). Its pieces are checked by hash, so the files we wrote are downloaded again.
- At the first start of this launcher (`start_card_migration`, dolphin_mods/src/one_card.rs), each copy made from
  a downloaded game's card as it is now is renamed into the card's place (no byte copied; the card
  keeps what the game wrote to it online), the card's own files kept first from the card itself; a
  game that was the player's own copy gets the copy as the launcher's card and their files are left
  alone. Every other copy is deleted, with EmissaryRecomp's links to it, and so is a recomp link
  that is the last name of a card. A game that was the player's own copy with no copy is marked not
  whole: its next download copies their card's pieces, nothing downloaded.
- Online play writes the card (Dolphin's file dates), so Other Games takes such a card's root (an
  8 GB read) only for a room of that game: not for Play offline, nor to match another game's room
  (`hashBuild` `cardRoot: false`).

**The netplay Code Menu's add-ons** (`dolphin_mods/src/netplay_menu.rs`, board card 2026-12-09). Booted for
netplay (P+'s Netplay Launcher, `NETPLAY.GCT`), as every online game and the plugin's own offline
play are, the game loads `pf/menu3/dnet.cmnu` to `0x804E0000` instead of `data.cmnu`. Code Menu
Builder add-ons find their lines through addresses fixed when the menu is built: the add-on's index
(`Source/CM_Addons/<addon>/idx.dat`, one line address each), which Cobalt's `lavaGameTweaks.rel`
reads for its Mechanics Hub (each player's Hitfalling, Parries, wavedash and walljump rules...: a
value at a line's `+8` that is not 0 turns the mechanic on), and the table of add-on line addresses
at the menu's end, whose slots the codesets read (`AddonAliases.asm`). Cobalt X (1.34, 1.35) builds
both from `data.cmnu`, and its `dnet.cmnu` is another build of the menu with its lines elsewhere
(Volume Ratio and Raycast Display swapped, the gameplay modifiers `0x58` bytes earlier, the add-on
lines `0x68` earlier, the table `0x64` earlier, the file `0x70` bytes shorter), while
`NETPLAY.GCT`'s own Code Menu codes are built for `dnet.cmnu`. Online, the hub read other lines'
bytes: in the waiting room (harness, Netplay Launcher) Hitfalling, Parries, Magic Series, Focus
Attacks, Wavedash out of Jumpsquat, Full-Horizontal Wavedashes, Actionable Airdodges, Button
Walljumps, Walljump from Special Fall, the same-direction walljump rule, Non-Shrinking Shields and
Reduced Shieldbreak Stun were on for all four players (Hitfalling read Tilt Cancels' option count,
1; the others text or pointers), where every one is off by default and offline. The codesets' add-on
slots (`0x804E3D70..0x804E3D80`: Melee Finish Freeze, Raycast Display, Parry Taunts, Universal
Walljumps, Volume Ratio) were past `dnet.cmnu`'s end. Cobalt's own netplay boots the same files.
`netplayMenuFix` reads the source card and, when an add-on index's addresses are lines of
`data.cmnu` that `dnet.cmnu` has elsewhere, gives the copy that index pointing at `dnet.cmnu`'s same
lines (the k-th line of a text in one is the k-th line of that text in the other) and a `dnet.cmnu`
with `data.cmnu`'s add-on table at `data.cmnu`'s place holding `dnet.cmnu`'s lines (the file `0x64`
bytes longer; its lines and values unchanged, so the setup key is too). They are
`installPluginOnSdCard`'s `files`: written after the plugin, read back, listed in the copy's
manifest, and the card's own given back once no longer listed. With them the hub reads 0 for every
player online, as offline. Checked on every card on hand: only Cobalt matches. P+ has no add-ons and
its `dnet.cmnu` is its own netplay build; vBrawl, REX, REX Raturdays, PM Reload and Project+
All-Stars keep `data.cmnu`'s lines in place in `dnet.cmnu` (vBrawl's and PM Reload's indexes fit
both); Brawl Minus and Legacy TE have no Code Menu. A Cobalt player on an older launcher still has
the mechanics on, and nothing in the setup tells the two apart: a match between them desyncs once
one of them is used. A Cobalt replay recorded before this plays back with them off.

**A build on its normal codes** (`"offlineBoot": true` in games.json, 2027-01-01). A P+ card has its codes twice:
`RSBE01.GCT`, `BOOST.GCT` and `data.cmnu`, which P+'s Offline Launcher boots, and netplay copies of them
(`NETPLAY.GCT`, `NETBOOST.GCT`, `dnet.cmnu`, `SwitchFF.rss`), which its Netplay Launcher boots and Play uses. Cobalt's
makers keep up only the first set (their usual build script does not make the other) and play netplay themselves on
the Offline Launcher. Four of our Cobalt fixes were for its netplay copies alone: the Code Menu add-ons above, the
stage select, Robin's costumes and the auto L-cancel default; and 1.35.2's fix of Zero's hold-L entry is in
`BOOST.GCT`, not in `NETBOOST.GCT`.
With the flag the launcher boots `Project+ Offline Launcher.dol` for the build everywhere (Play, replays, spectating,
snapshots), EmissaryRecomp installs `RSBE01.GCT` (`emissary/src/launch.rs boot_codeset`), and the card gets neither the
netplay Code Menu's files nor the netplay stage switch: the add-ons' index would point at the other menu's lines. Every
other fix of the card stays. The entry's `codes` are that boot's key alone, so a player on the netplay codes is another
build to mm and never paired with one on these. Set it on a new release's entry, never on one that is out: a replay
plays on the codes it was recorded on, and one card cannot hold both sets of files (`idx.dat`). No entry has it yet.
What only the netplay codes have (`Source/Extras/Netplay.asm`): the v-sync wait moved after the picture's copy, which
should change nothing since pictures are shown at the frame's end (`frame-end-present.md`; not measured), and the strap screen skipped.

**The waiting room's stage** (`dolphin_mods/src/room_stage.rs`, board card 2026-12-09). Unranked's and Ranked's
waiting room is Brawl's own one-player match on stage kind `0x37` (Online Training), which P+'s
stage files load as the card has it: `pf/stage/stageslot/37.asl` names a param for each held button
(`Training`, `Training_L`, ...), each `stageinfo/<name>.param` (STEX) the stage file
(`pf/stage/melee/STG<name>[_<substage>].pac`), module and tracklist. P+, REX 0.5 and Cobalt have
the Training Room's files. REX Raturdays TE 1.2.0 took the stage out of its stage select and its
files off the card but kept the ASL and the params (`TRAININGROOM`, `st_mansion.rel`): the room
loaded no stage and was a black void. `roomStageFix` reads the source card and, when the room's
`Training.param` names a stage file the card does not have (and it is not Brawl's own
`ONLINETRAINING`, on the disc), gives the copy Hammer Express's param in place of each param the
ASL names (Raturdays: six), as `installPluginOnSdCard`'s `files` beside the add-ons'. The room
stays stage kind `0x37`, which Dolphin, EmissaryRecomp and the plugin know it by
(`GameplayRollback.cpp` `IsWaitingRoom`), so nothing else changes; on such a card nothing else
plays kind `0x37`, as its stage select has no Training Room. Nothing for a card without the ASL
(vBrawl: the disc's Online Training) or without Hammer Express. R+ (2026-12-10) ships an Online Training of its own
(`stageinfo/Online_Training.param`: Brawl's stage name `ONLINETRAINING` and module `st_otrain.rel`, its own
`melee/STGONLINETRAINING.pac`): a card with that param and its file gets it in place of Hammer Express.

**A random stage variant without its file** (`dolphin_mods/src/stage_substages.rs`, bug report #559). A param
whose operation type (+0x16) is random picks its substage with `randi(range)` (+0x17) from the
suffixes at +0x2C each time the stage loads (`StageFiles.asm`). Cobalt X 1.35's
`Shadow_Moses_R.param` lists six (`05_Mesa_Rex` last) and the card has five, so one load in six
read no stage file: on Dolphin a match with no stage (everyone falls), on EmissaryRecomp a crash
in the match's loading (guest function 0x800134C4). `substageFix` gives the copy the nearest
variant before the missing one (else after it) under the missing one's name: the pick is the
game's as before, so two fixed copies load the same file. Only for a stage with some of its
variants on the card (REX Raturdays keeps params of stages it took off), never for Brawl's own
stems with variants on the disc. Of the catalog's cards only Cobalt X's Shadow Moses needs it.

**An alt costume without its Etc file** (`dolphin_mods/src/alt_etc.rs`, bug report #887). P+Ex's Hidden Alt
Costume Sets plays a slot locked in with Z or R held in costume 62 (AltZ) or 61 (AltR) when the fighter's
folder has `Fit<Name>AltZ.pac` / `AltR.pac`. A fighter that loads an Etc file per costume (`Fit<Name>Etc04.pac`
for costume 4) then reads `Fit<Name>EtcAltZ.pac` / `EtcAltR.pac`, and without that file the match's loading
waits for good: Cobalt X 1.35.2's Zero has `FitZeroAltZ.pac` and Etc files 00-16 but no `FitZeroEtcAltZ.pac`, so
a Ranked game froze before GO on both machines once Zero's player held Z on the lock-in. `altEtcFix` gives the copy
the fighter's first Etc file under the missing name. Nothing for a fighter with one `Fit<Name>Etc.pac` for every
costume, or without the alt costume. Of Cobalt X 1.35.2's fighters only Zero needs it.

**An alt costume too large for the game's memory** (`skins/src/alt_memory.rs`, bug report #1295). The costume, unpacked,
and its built model share the fighter's resource heap (0x553400 bytes) with the animations (skins-library.md §11.1). When
the model no longer fits, the game crashes as the fighter appears (first bad write at `0x807135B4`), offline and without
our plugin too. Online the waiting room crashes first, since the costume is picked on the START that searches. Of Cobalt X
1.35.2's 186 alts two do: Lyn's AltZ (1,395,632 bytes of 1,376,032) and Zeraora's (1,902,384 of 1,887,616).
`alt_memory_fix` gives the copy the same costume with as few textures at half size as make it fit, one for each of the two.
The model and its bones stay as they are. The room is worked out from the size of `Fit<Name>MotionEtc.pac`, and some
fighters have more than that (Bayonetta's costumes are over it and play), so an alt is left alone when a numbered costume
of the fighter takes as much. A player whose copy has the large file still crashes in a match with the alt in it.

**A listed costume without its file** (`dolphin_mods/src/costume_files.rs`, bug report #1113). BrawlEx lists each
CSS slot's costumes in `BrawlEx/CSSSlotConfig/CSSSlot<id>.dat` (pairs of team colour and file number from +0x20, to
colour 0x0C), and a match whose `Fit<Name><number>.pac` is neither on the card nor on the disc never finishes loading,
on every machine. Cobalt X 1.35.2 has one on its roster: Lucario's 24th, the white one (`FitLucario40.pac`).
`costume_file_fix` gives the copy the character's nearest costume of the same team colour (else the nearest) under the
missing name; the costume keeps its number, so the setup the machines compare is the same as on a copy without the fix.
A CSS id under 0x3F plays the kind at +0x10 of its
config; from 0x3F on it is the kind itself, unless +0x0C is not 0. Only the ids on `CSSRoster.dat`. The match takes a
costume from the first slot that plays the kind, not from the one picked: Bayonetta (0x6B) and Mythra (0x6D) list files
the card has not, but load by slots 0x39 and 0x3B, whose files are there. REX, Raturdays and Combo Mode need nothing
(REX has no `CSSRoster.dat`; checked by hand).

**Break the Targets without a list per fighter** (`dolphin_mods/src/target_stages.rs`, bug reports #672, #937 and
#938). `StageFiles.asm` reads a stage's list from `stageslot/<kind>.asl`, but for Break the Targets (kind 0x38) from
`stageslot/tBreak/<Fighter>.asl`, and never checks the read. vBrawl runs that code and has only `38.asl`: the last
stage's param is read as the list, with a count of 0, so a loop runs 2^32 times (a freeze of 10 s and more on Dolphin,
a crash on EmissaryRecomp), then the last stage loads again without targets. `target_stage_fix` gives the copy
`38.asl` under the name of each fighter without a list: Brawl's, and the card's own (`fighter/<name>/Fit<Name>.pac`).
Only for a card whose codes read those lists: vBrawl (all of them) and Cobalt X (its newcomers). P+ has them all;
REX's codes do not read them. Other Games' offline boot keeps these files too.

With Settings > Game > "Play Project+ with: EmissaryRecomp", Cobalt, Project+ Ex and REX play in
the recomp instead, as Play does (`_launchEmissary`): the same card copy as its `sd.raw`, the
folder's `NETPLAY.GCT` and `gc.txt` as its codes (`emissary/src/launch.rs`), and
`BRAWL_ONLINE_BOOT_FILE` the file Dolphin would have booted (section 2). Only a release whose core
reads that variable plays a mod (`EmissaryFeatures.plusFamily`, found in its program as the other
switches are): an older one would say nothing of the build and mm would take it for P+, so Dolphin
plays the mod then (fallback `noMods`), as it does when the recomp can't play at all.

A replay of a mod's match (`build.gameBuild` in its INFO) plays and renders whenever that mod's card
is configured in Other Games (`decideReplayRelease` / `decideRenderReleases` key it as
`mod:<buildId>`, so single playback, queues, highlights and mixed P+/mod combo renders each boot
with the mod's own plugin-patched card copy, disc, boot file, custom textures and game settings).
Cobalt, Project+ Ex and REX replays also play in EmissaryRecomp when enabled (on a release with
`plusFamily` support); rendering uses Dolphin (with `MMU = False` for REX). When the mod is not
configured on this PC (or is an unlisted release), Play and the render queue answer `unplayable`
with the mod's name and `mod: true`, without offering to play it on Project+'s card. In core,
`GameBridge::SyncPlayback` waits for `TakeBuild` so the build's character and stage lists are
loaded before filtering the replay's session, and `ReplayPlayback` refuses a replay whose build
folder differs from the running game's.

IPC for the screens to come: `mods_onlineBuildOf {id}` (is this game a supported mod?) and
`mods_playOnline {id}` (start it); `ModsService.onlineBuildOf` / `playOnline`. Catalog-downloaded
games (`ModBuild.catalogId`, `docs/design/play-anything.md`) live in `mods.builds()` alongside
player-added games, so both work for online play and replay playback; `DolphinManager.runningCatalogId`
blocks updating or deleting a catalog game while it is running online, `build.missing` entries are
skipped, and Brawlback's P+ dual-queue (`brawlback/src/setup.rs`) ignores Unranked searches while a mod
is running.

## 5. Tests

- Dolphin: `GameBuildTest` (the key), `RoomMessagesTest` (`hello`'s `game`, `hello-resp`'s `layout`), `SpecialAssetsTest`
  (the card folder, the rules menu's archive), `PeerDataTest` (the build's characters and stages).
- Server: `mm::games` (the table, bad files, REX's lists as P+'s by name), `mm::engine` (pairing by build, unknown builds,
  modes, Direct between builds, a room's build, its stages and record),
  `crates/e2e/tests/games.rs` (the same against Postgres and both services: the queue, the record,
  the history, no rating, the room list).
- Launcher: the `plus_family` tests (the list from mm's table, REX's own launcher and game
  settings).
- The contract: `harness/tests/test_build_profile.py` (on every build: the profile the plugin
  publishes, the plugin on the card being the one its entry names, Dolphin's log line, the ONLINE
  page open; on a mod, also P+'s own plugin on its card: online modes locked, the log naming
  the files).
- The game: P+'s harness tests run on a mod's card (`harness/README.md`, "Mods of P+"). A build's
  template says which build it is (`build.json`: its folder, and its own launchers when it has
  them; `harness/tools/mod_template.py` writes it), so `PPHARNESS_TEMPLATE` alone names the build
  to the harness, its tools and `mod_suite.py`; results per build are in `docs/game-code.md`
  section 11. Tests of files a build may not have (alt costumes) are marked
  `needs_files` and skip on a card without them. Tests of the 2v2 queue are marked `pplus_only`
  and skipped on a mod; Ranked's (`test_online_ranked.py`) run on a mod that lists Ranked, with its
  own starters and rating, and on another one test checks that the search is refused by name;
  the others read what differs between builds from the running game, so the same tests pass on
  P+ and on a mod.

## 6. Adding a build

The full checklist, with what went wrong on the builds before, is `adding-a-mod.md`; the steps in short:

1. `harness/tools/mod_template.py` on its card, then `harness/tools/mod_suite.py --template` on
   the template. The plugin's log line says at once whether the build meets the contract and
   which of P+'s codes it has. Fix what the suite finds in the plugin or Dolphin for every build,
   never by the build's name: a table read through `Build`, and when the build is of a lineage
   `Build` does not know, one more design there. What only this kind of build needs goes into
   a file of its own in `PPOnline/source/variant`, under a switch of `variant.h` that the
   build's variant has (a new variant, a set of switches, when no set fits), behind a header
   whose functions do nothing in the other plugins: they do not grow, and their code is not
   touched; `build.sh` prints each plugin's room.
2. `mod_template.py` prints its two codes (its key with P+'s Netplay and Offline Launcher, or
   with the build's own two: then `ownLauncher`).
3. One entry in `server/config/games.json`: its codes, its stage lists from someone who plays it,
   `ownLauncher` if it boots its own launcher, `plugin` if it is not of P+'s own kind (the
   smallest variant it meets the contract with: Dolphin's log says), and, where its menu art is not P+'s, the places of
   the plugin's own things as `layout` numbers (measured on its screens; the tests of the turn
   line and the cards' plates read them back). mm, the launcher and the harness read that entry;
   nothing else lists the build.

## 7. Known issues

- **Sectonia's Gem is in no Cobalt stage list.** It is Fountain of Dreams' slot (`0x1F`) with L
  held, and a stage list is a list of stage kinds, which cannot name one alternate of a slot
  (section 3). It can be picked where the pick is free (Direct, a room's loser); Unranked never
  draws it and a room's list never offers it. Left as it is for now (the user, 2026-11-15); to
  list it, a list entry needs the alternate's buttons beside the kind (mm's rulesets, SESSION's
  stage masks and the plugin's legal check).
- **Items under rollback.** With items on, some two-player matches drift from a replay without
  rollbacks or hang; stock P+ does the same in the same runs (`docs/game-code.md` section 11,
  Checks). The engine's, not a mod's: deferred, it does not hold the mods back (the user,
  2026-11-15). Matchmaking plays without items; a room's host can turn them on.
- **Final Smashes.** One Project+ Ex sync test with Final Smashes forced hung (Waluigi, Jukain,
  Dark Samus, Ridley). Final Smashes are known to be broken on these builds without rollback
  too (the user, 2026-11-15): deferred.
- **Unranked on Cobalt draws from all fifteen listed stages**, so a stage and its partner
  (Battlefield / Zoness) each have a turn: wanted (the user, 2026-11-15).
- **The stage builder page is turned past online on every build**, P+ with custom stages on the
  card included: wanted (the user, 2026-11-15).
- **The version pin is the codesets.** A build's key is its folder, the booted file and the four
  codesets, as P+'s own pin is its `NETPLAY.GCT`. A release of a mod that changed only files under
  `pf/` (fighters, modules), or a card a player edited there, has the same key and is paired with
  the listed release; the match then ends as a desync, as it does on P+ with edited files. A file
  check would have to tell a new moveset from a costume or a stage skin, which players add: not
  built.
- **A mod's replays and spectating.** A replay of a mod's match plays and renders whenever the
  mod's card is configured in Other Games (section 4), though the Replays tab does not yet index
  `gameBuild` or carry mod-specific character/stage names and icons. A mod's matches are still not
  listed for spectators: a spectator's Dolphin runs on P+'s card.
- **REX on Dolphin and EmissaryRecomp.** Its Network heap and `PPOnlineMain` pool live in IOS's
  MEM2 below the 56 MiB BAT end (`0x93800000`), and Dolphin runs it with `MMU = False`.
  EmissaryRecomp also runs REX online and for replay playback (with Dolphin's ECID SPRs 924–926
  returned by the interpreter so REX's `NETPLAY.GCT` skips Wii-only USB Gecko EXI writes). Cobalt,
  Project+ Ex and REX play in either engine and cross-play between Dolphin and EmissaryRecomp.
- **REX's characters to Dolphin.** Dolphin takes any of the 249 characters REX's slot table defines,
  while 131 are on its roster: a modified game could name one REX has no files for. The fighter
  configs would be the exact list.
- **REX's gameplay codes are not in its key.** REX loads gameplay codes from `pf/injects/*.gct`,
  which the key does not cover (it covers the folder's four codesets): an edited inject plays as
  REX and desyncs, as an edited file under `pf/` does on every build.
- **Not checked:** Windows and macOS, two PCs over a real network. The launcher has no screens
  for this yet.

## 8. Ranked per game and the game switcher (2026-12-04)

The request: the Brawl Online logo at the top left opens a menu of games (instead of updating
when clicked), so the launcher can be Cobalt Online or REX Online, each with Ranked and a Ranked
leaderboard of its own. The picks: a follow-up to the PR of sections 0-7, a separate rating per game, Ranked for Cobalt
and REX (not Project+ Ex), and Project+, Cobalt and REX in the menu.

**Ranked per game (server).** A mod's Ranked is P+'s Ranked with a game: `ratings` and
`rating_events` have a `game` column (migrations/0056; `''` is P+, so P+'s rows are what they were)
and `ratings`' key is (player, game). A set is rated in its match's game (mm_matches.game); ranks
and RDs are replayed per game (`ranked::replay_games`), so a mod's sets never move a P+ rank, and a
void re-rates only its own game's later sets (pp-admin). Unranked's and 2v2's hidden ratings start
from the P+ rating as before. mm reads each mod's rating with the account (`MmUser::mod_ratings`),
and a Ranked ticket is paired and ranked by the rating of its game (`ranked_standing`); the Ranked
queue already paired only one build. Cooldowns (faults, desyncs, pp-admin) stay the account's, in
every game. Each mod's entry lists `modes` with `ranked` and its own `rulesets.ranked` (five
starters among its stages, counterpicks first as P+'s Ranked page has them): Cobalt's 15 stages of
Direct, REX's nine with Fountain of Dreams' hazards on (REX's 0x07, as P+'s 0x1F).

**Reading it.** `GET /v1/ranked/leaderboard`, `/v1/me/friends/leaderboard`, `/v1/profiles/{id}`
and `/user/{uid}` take `?game=<mm's id>` (none: P+; checked for its form only, so an unknown game
reads as nobody's). The game asks for its player's rank in its own game: mm names the build in
`hello-resp` (`game`, its id; absent for P+) and the core fetches `/user/{uid}?game=` again when it
changes (`User::SetRankedGame`). The match history keeps every game's sets together (each with its
`game`), and a match's ranks are of its own game.

**The switcher (launcher).** The logo is the menu (`sidebar.tsx LogoButton`): Brawl Online
(Project+) and each game of mm's table with an `onlineName` ("Cobalt Online", "REX Online";
`common/online_games.ts`), then "Check for updates", what a click on the logo did before. The pick
is Settings `onlineGame` (mm's id; `pplus`). (The logo no longer shows the game's name: it always says Brawl
Online, docs/design/every-game.md 6.1.) In a mod: Play and the
queues and room clicks that start the game start the player's game of it in Other Games
(`mods_playOnlineGame`: the first whose card is a supported release, in EmissaryRecomp when Project+
plays there; "Add Cobalt 1.34 in Other Games to play it online." without one), and a click is handed
to a running game only when it is the game the client is switched to (`handOffRefusedBy`); the
leaderboard (named after the game) and the Ranked card on Play are that game's. A profile's rank (the
profile, the hover card on a name) does not follow the client's game: it is the game the player picked for their
profile, Project+ until they pick, and the profile has every game's (docs/design/profiles.md §11); the website's page
and the sidebar's badge are Project+'s.

Each mod has a colour of its own in mm's table (`themeColor`, which mm does not use): the launcher
takes it while switched to that game in place of the default (PM's blue), and a colour the player
chose in Settings > Appearance still wins (`useDefaultThemeColor`). Cobalt's is `#058eaf` and
REX's `#7b55bc`, the hues of their menus' backgrounds (OKLCH 222 and 298) at the default's
lightness. Play has no 2v2 for a game without mm's `twos` mode (Cobalt and REX: too few players for
a doubles queue; mm already refused it) and no crossplay button beside Unranked in a mod (that
crossplay is Project+'s only). Play's own words name the mod, not Project+: "Launch Cobalt 1.34", and
"Cobalt 1.34 default rules" by Create room (mm starts a mod's room with its own rules); Project
Punch's button, Project+'s own, is not there.

**A mod's files.** Switched to a mod, the launcher gets that mod, not Project+. The netplay set-up
takes only what a mod needs of P+'s release: its two launcher DOLs (Cobalt, a P+Ex build, boots
from P+'s Netplay Launcher) and the Brawl save template, read out of the pinned release zip by
Range requests (about 17 MB of its 1.85 GB; `dolphin_install/src/pplus_boot_files.rs`, each file checked
against a SHA-256 pinned there, since the zip's own can't be checked without all of it). Then the
mod comes from Other Games' catalog (mm's table names its entry, `catalogId`: `cobalt-x`, `rex`),
on a click of the player's: its chip on Home, the Games page, or Play, which waits for it, unless one
of the player's games already is a supported release of it (`mods_hasOnlineGame`); the sidebar shows
"Downloading Cobalt 1.34". The switch itself, and a start of the launcher in the mod, only update a
mod that is here in an older release. Until 2026-12-30 they downloaded one that was not here too, so
a mod the player had deleted came back at every start (bug report #1171). Switching back to Project+
gets P+'s card, and anything of Project+'s own (its Play, its replays) still gets the whole release.
mm's table names the release that plays, so a newer one is published there first.

**Not yet.** The room list, the online count and the queue counts are every game's together (mm
counts a connection's game but the lists do not say it), and the Ranked card's rating line and the
match history are not split by game. REX's Ranked was checked on Dolphin only (it plays nowhere
else, section 7).
