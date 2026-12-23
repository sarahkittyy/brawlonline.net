# Each game's stages in the launcher (card 1298, 2026-12-07)

From the review on card 1294 (docs/design/games-review.md sections 3, 5 and 12): every stage table in the launcher was
P+'s (`launcher/src/common/stages.ts`), so a mod's replays, highlights, Discord status and spectated games named
P+'s stages (Cobalt's 0x07, Dive to the Heart, showed as "Kongo Jungle").

## The tables

`launcher/src/common/game_stages.ts` has each plugin game's stage select by mm's id (`server/config/games.json`): its
stage ids, names and icons, in the stage select's order. A stage id means nothing without its game.

| Game | Stages | Read from (its own card) |
|---|---|---|
| Project+ | 61 | `stages.ts` (P+ v3.2's `SwitchFF.rss`) |
| Cobalt 1.34 | 61 | `pf/stage/switch/SwitchFF.rss`: P+'s slots, ids and icons; names from its `MenSelmapFrontStname` images |
| Cobalt 1.35 | 60 | its own stage select, `pf/stage/switch/Switch00.rss` (two pages, 27 and 33; bug report #606): 1.34's stages but 0x41 Luigi Circuit (only on its other presets: names and icons only, `gameKnownStages`), two name images new: 0x29 "Entrance" (was Mementos) and 0x52 "Velvet Room" (a new stage in Venom's slot) |
| REX 0.5 | 111 | `Source/Project+/StageTable.asm` (TABLE_STAGES: id, icon) in TABLE_1..3's order; names from the images |
| REX Raturdays TE 1.2.0 | 20 | the same |
| vBrawl V4 | 41 | `SwitchFF.rss`; the icon from the slot's cosmetic as P+ maps it (35-49 are 80-94, 61-64 are 95-98) |
| Project+ Ex 1.8 | (P+'s) | not read: no card here |

The names are what each build's stage select shows (read off its name images, not the asm comments, which are
off for some of REX's). The stage sets match mm's `stageSelect` lists read from the running games (card 1297).

**A new plugin game:** add its table to `game_stages.ts`. Without one, the launcher shows no stage names or icons
for it (not P+'s). `game_stages.test.ts` checks that every stage of every list in mm's table has a name.

- **Icons** come from the player's own card of the game: `GameStageIcons` (`launcher/src/game_assets`) reads the
  build's `menu2/sc_selmap.pac` when a stage of that game is first shown (about 0.5 s), into
  `<asset cache>/theme/games/<game>/stages/<id>.png`, again when the card changes. Without a card of it, no icons.
- **Discord:** the stage art assets are P+'s, so another game's stage shows the logo with its own name.
- **Characters** (the tables 2026-12-09; portraits 2026-12-22, AlephZeroChill's PR #92), on Spectate, Replays and
  Highlights:
  - **From the mod's own card:** `GameCharacterIcons`
    (`launcher/src-tauri/crates/game_assets/src/game_character_icons.rs`; the reader is
    `brawl_assets/src/mod_characters.rs`) reads every character's portrait and name when one of that mod's characters is
    first shown (0.3 to 1.1 s, in the background; about 0.5 MB a mod), into
    `<asset cache>/theme/games/<game>/characters/<card>/<kind>.png`, with `characters.json` saying which card they came
    from. A changed card is read again, into a new `<card>` folder, since the page keeps pictures by their address. The
    page asks again when an icon is first shown 15 s or more after the last time, so a mod installed or updated while
    the launcher is open needs no restart. The games are the table's (`games_catalog::is_mod`), so a new release of a
    mod needs no launcher update.
  - **The reading**, as the core's `GameBuild::MakeCharacterNames`: `BrawlEx/CSSSlotConfig/CSSSlotXX.dat` (edit flags at
    0x0F, kind at 0x10, cosmetic slot at 0x13, costumes from 0x20) and `BrawlEx/CosmeticConfig/CosmeticXX.dat` (cosmetic
    id at 0x10, name at 0x20) give the kind's cosmetic id, and the portrait is
    `info/portrite/InfFace<id * 50 + costume + 1>.brres` (48x56). The mods' `StockFaceTex` has only P+'s characters. A
    card without BrawlEx (vBrawl) has none. Cobalt 1.35.2 has 118, REX 157, R+ 162, Combo Mode 78; Cobalt's 14 without a
    portrait are not on its character select.
  - **An older release's games** (a Cobalt 1.35 replay with 1.35.2 installed) use the card of the release with the same
    tables (`find_game_card`), for the stage icons too.
  - **The name** is the icon's tooltip (`CharacterNameTooltip`) and is in rendered clips' file names. Project+'s
    characters have theirs too; their icons are the stock icons, as before.
  - **Without a card of the mod:** `launcher/src/common/game_characters.ts` (`gameCharacterStock`) gives P+'s stock icon
    when P+ has that character, else none, and the game's picture shows in a circle in its place. A mod's kinds below
    0x40 are P+'s: each card's BrawlEx `SlotConfig/SlotXX.dat` puts the vanilla kinds on the vanilla fighters and
    0x32/0x33/0x35 on Roy, Mewtwo and Knuckles, as P+ does (REX, Raturdays and Cobalt alike); their other kinds there
    (0x34 Lyn, 0x36-0x3A Dr. Mario, Mega Man X, Ridley, Waluigi, Isaac in REX) P+ has not. From 0x40 the kind is also
    the id of its `CosmeticConfig/CosmeticXX.dat`, whose name (at 0x20) is the one the character select shows; prod's
    REX games confirm it (one player's 79/92/139/151 are Cloud, Squall, Sephiroth and Zack). The tables list the
    fighters from 0x40 whose name is a P+ character's or a form of one (Metal Mario, Mega Lucario, Giant D.K., Super
    Sonic, Suitless Samus). The fighter behind a cosmetic can be another (REX's Cloud runs on Ike's fighter, 0x22), so
    the name and not the fighter decides. Cobalt 1.34's cosmetics are 1.35's; vBrawl V4 has no BrawlEx fighters; P+ Ex
    is not read (none past 0x40). The cards were read with 7-Zip (`pf/BrawlEx/CosmeticConfig` and `SlotConfig` out of
    `sd.raw`).
  - **Elsewhere:** Discord's names are still P+'s, and a mod's own fighter has none there. In the game (the character
    step's "picked" line, a .brep's file name and INFO, the replay overlay) the core names a mod's own fighter from the
    card it runs (bug report #723, `GameBuild::CharacterName`): the same CosmeticConfig names, and below 0x40 the
    CosmeticXX that the kind's CSS slot names (`CSSSlotConfig/CSSSlotXX.dat`, kind at 0x10, cosmetic at 0x13: REX's 0x34
    Lyn, 0x36-0x3A Dr. Mario, Mega Man X, Ridley, Waluigi, Isaac), else its own number's (REX's L-load 0x3F Young Link).

## Replays by game

- The replay database has `game.game_build` (the INFO's `gameBuild`, `"<folder>:<hash>"`); `DATABASE_USER_VERSION`
  2 reads every file again.
- `gameOfBuild` turns a build into mm's id: Project+ for none or P+'s folder, a listed build's game, another
  release of a mod whose folder is its own (for names), else unknown (no names: REX and Raturdays share `rex_`).
- A mod's replay row shows the mod's name where an older P+ release's shows "Project+ vX".
- **Game filter on Replays and Highlights** (card 1298; icons since the board card of 2026-12-09): one icon per game
  the folder's replays (or the highlights' replays) were played on, right of the Replays | Highlights tabs on their
  line, as Spectate's filter: the games' pictures alone (Home's chips folded), filled with the game's colour when
  ticked, the name in a tooltip; all ticked at first; a click leaves that game's replays out or brings them back, one
  stays ticked. A game's releases are one icon (`replayFilterGames`, `sameGameIds`: Cobalt 1.34's and 1.35's replays
  under Cobalt's, which leaves out both). The open tab says its games (`usePublishReplayGames`). They are the page's
  own, not Home's ticks (shared by the two tabs, kept until the launcher closes). None with one game's replays. Kept
  as the games left out (a negated `game` filter), so a replay of a build no game names is always listed. The
  folder's builds come with each search's first page (`gameBuilds`).
- **A mod's characters** show their portraits from the player's card of the mod on a replay's row, its stats page and
  its highlights' rows, as on Spectate (`useRecordingCharacterIcon`, `replay_games.tsx`; Characters, above). Without
  that card: P+'s icon for a P+ character, and for the mod's own (REX's Cloud) the game's picture in a circle
  (`GameArt` `round`, as the hover card's game).
- **The Stats tab** of a mod's game shows the L-cancel row and the wavedash and waveland counts only when someone in
  the game did one (vBrawl has neither, and showed "0% (0 / 0)" and zeros); Project+'s always shows them.

## Rulesets of a mod

- A ruleset's `game` (mm's id; none for Project+) says whose stage ids it holds (`common::rules::Ruleset::game`).
  The launcher reads, writes, imports and exports it (a file with `game` was refused: "fields this launcher doesn't
  know (game)"); P+'s rulesets still write none, so their files and hashes stay the same.
- **New ruleset** makes one for the game the client plays (Home's one ticked plugin game, Settings `onlineGame`):
  for a mod, its stages start from mm's starters and counterpicks of it, with its hazard stages. The editor's title
  and a published row's summary say the game ("Cobalt 1.34 · Bo3 · ...").
- The stage grid is the ruleset's game's: mm's lists of it first, then the rest of its stage select under Other
  stages, with its own names and icons.

## A mod's replay or game without the mod

- **Replays:** the "This replay is from X" dialog (play and render) offers the catalog's download when the catalog
  has the mod ("Download and play" / "Download and render"), then plays or renders it on the new card. Offered
  once per request: a replay of another release of the mod stays unplayable on the catalog's.
- **Spectate** (the Spectate tab, a friend's WATCH): a mod game the player hasn't is downloaded from the catalog
  first, as Play and switching the client to the game already do (the sidebar shows the download), then watched.
  A mod the catalog hasn't still says "Add X in Games".
- **A `.brep` opened from Explorer** (or File > Open) plays on its own release or mod as the Replays tab plays it
  (`decideReplayRelease`); when that needs files or the mod first, the renderer plays it the tab's way, asking.
  It booted P+'s card whatever the replay was.

## A mod's random stage switch online (board card, 2026-12-09)

When the game boots for netplay (every online game, and the plugin's own offline play), P+'s design loads
`pf/stage/switch/SwitchFF.rss` as the random stage switch (`RSS_EXDATA`: per page 6 bytes, byte 1 the positions
31.., then a u32 of positions 0..30). The rules menu's RANDOM STAGE SWITCH shows it outside a room and P+'s random
draws from it; the game never writes it back. Cobalt X ships P+'s file byte for byte, so its switch had P+'s 15 legal
stages' places on, which are other stages on Cobalt's pages (Bowser's Castle, Wario Land, Sectonia's Gem; Midair
Stadium and Castle Siege off). vBrawl's had its first five stages on, REX's and Raturdays' nearly every stage.

Our copy of a mod's card now gets that file with the mod's **casual list** on (`netplayStageSwitchFix`,
`launcher/src-tauri/crates/dolphin_mods/src/netplay_stages.rs`): mm's games table's Unranked stages (`game_casual_stages`), the list
P+'s own SwitchFF.rss is for P+ and a room's random stages are drawn from, each at its place on the mod's pages
(`gameStagePages`: the page sizes of the tables above, which match Cobalt's and vBrawl's own page tables). The rest of
the file stays the card's: the pages' toggle bytes, the hazard switch after them (online, `applyRules` sets the
match's hazards anyway), P+'s design's page and slot tables. A card whose own page table is not the launcher's (another
release) or whose list has a stage off its pages keeps its file. Offline play loads the player's own switch and the
card's presets (`Switch00.rss`.., L/R in the menu), unchanged. A room's STAGE SWITCH still shows the room's lists
(`stage_switch.cpp`), and Project+'s card is untouched.

**A mod's own stage select** (bug report #606, 2026-12-11). Cobalt 1.35's stage select offline is its own default
preset, `Switch00.rss` (`Random.asm` `DEFAULT_RSS_INDEX` 0): two pages of 27 and 33 stages in Cobalt's order. Its
netplay boot loaded P+'s SwitchFF.rss (P+'s three pages, 21/21/19, in P+'s order), online and for the offline play
players do in the same Dolphin after leaving the online modes. Our copy now gets Switch00.rss as its SwitchFF.rss
(`OWN_SELECT`): its page table, hazard switch and toggle bytes, with the casual list on. The slot table is the same
in both files. Cobalt 1.35's Switch00 has Training Room (0x37) on page 1 where 1.35.1's has it last on page 2, so a
preset's own pages place the list, as long as they hold the stages the launcher knows (`gameStagePages`, 1.35.1's
order). Nothing online keys on a page layout: the plugin reads the pages live (`Build::stagePageCount`), a Ranked or
room set shows its own page built from the card's slots, and the desync checksum and setup key hold no switch, so
two players on 1.35 and 1.35.1 play together. Only the other players' cursors (`sss_cursors.cpp`) go by page
and place: with an older launcher's card (P+'s three pages) beside a new one they point at other stages, and the
shared page is not followed to a page this machine has no stages on (it turned the page round and round). A card without the preset, or whose preset holds other stages, keeps
its SwitchFF.rss. In the netplay boot L/R in the STAGE SWITCH still go FF (this file), then 01..06.

| Game | On (its Unranked list) |
|---|---|
| Cobalt 1.34 | page 1's 21 stages and Skyworld (22) |
| Cobalt 1.35 | the 29 its own Switch00.rss has on (bug report #583) |
| vBrawl V4 | page 1 but Rainbow Cruise, Luigi's Mansion, Big Blue, Pirate Ship (11) |
| REX 0.5 | P+'s 13-stage list in REX's slots |
| REX Raturdays TE 1.2.0 | page 1 (10) and Metal Cavern, Yoshi's Story, Dream Land, Q*bert, Golden Temple (15) |
