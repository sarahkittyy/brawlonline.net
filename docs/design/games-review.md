# Every game, reviewed (card 1294, 2026-12-07)

A review of the code for Other Games, EmissaryRecomp for other games and the Brawl mods on the home page: quirks
and edge cases; stage selects in each game, in Ranked and with custom rulesets and stage striking (vanilla Brawl
too); rulesets and rule differences; whether server-side replay stores and the in-game rules page depend on the game;
whether replays work, also of older releases of mods that update often; and which features are left out on purpose
and how hard they would be.

What was read: main (99f106179), branch `every-game` (D:\code\eg-wt, 0457cb08f + card 1266's uncommitted Raturdays
entry), branch `emissary-mods` (D:\code\emods-wt). Code reading only: nothing was played for this review. File
references are to `every-game` unless they say main.

## 0. The two kinds of game (everything below follows from this)

| | Plugin games | Machine games |
|---|---|---|
| Which | Project+, Cobalt X 1.34, REX 0½ HF1, REX Raturdays TE 1.2.0 (uncommitted), P+ Ex 1.8, vBrawl V4 | Brawl Minus, PM 3.6 Reload, P+ All-Stars, Legacy TE, a plain Brawl disc, any Wii/GC game |
| Online | our plugin + P+'s online flow: Direct, Unranked, Ranked, 2v2, rooms | whole-machine rollback: lobbies, Play (client search) |
| Menus, rules, stages | ours, from mm's games table (`server/config/games.json`) | the game's own; nobody enforces anything |
| Replays, spectate | yes (mods: `every-game` only) | no |
| EmissaryRecomp | P+ on main; mods on `emissary-mods` | never (no Syringe, or not Brawl) |

The plugin can run only on a build with P+'s code base (Syringe, File Patch Code, one of P+'s two stage select
designs). PM Reload and the others are machine games because they lack it, not by choice. (Brawl Minus was one
until 2026-12-24: `brawl-minus.md`.)

## 1. Stage selects

**Which stage select each plugin game shows** (`game-code/PPOnline/source/build.cpp:214-240`):
- P+ v3.2's design: Project+, Cobalt, P+ Ex, vBrawl V4.
- P+'s older design (`variant/old_stage_select.cpp`): REX and Raturdays.
- There is no vanilla design. A build with neither has its online modes locked.

**Who decides the stages.** The stage lists are mm's, per build and per mode. Dolphin drops any listed stage the
build's select does not have (`core/src/Rollback/PeerData.cpp:287-303`).

| Build | Ranked | Direct / Unranked | 2v2 | Hazard stages |
|---|---|---|---|---|
| Project+ | 9 (5 starters) | 9 / 14 | 8 | Fountain (0x1F) |
| Cobalt | its own 15 (5 starters) | its own 15 | **P+'s** | none |
| REX, Raturdays | P+'s lists in REX's numbers | REX's | **P+'s** | REX's Fountain (0x07) |
| P+ Ex | **P+'s** | **P+'s** | **P+'s** | P+'s |
| vBrawl V4 | **P+'s** | **P+'s** | **P+'s** | P+'s 0x1F |

- **vBrawl plays P+'s stage numbers, and in vanilla Brawl those are other stages.** P+ put its own stages in vanilla
  slots: 0x09 is P+'s Temple of Time (P+ moved Pirate Ship to 0x51), 0x05 is Metal Cavern (vanilla Mushroomy
  Kingdom), 0x07 is Kongo Jungle (vanilla 75m), 0x0C is Frigate Husk (vanilla Frigate Orpheon).
  - So vBrawl Ranked's starter 0x09 is most likely vanilla Pirate Ship.
  - The hazards-on rule for 0x1F follows whatever vanilla stage sits there.
  - vBrawl's own commit (e98dcf838) said Ranked stays off until tested there. 0ec35f4a3 turned every mode on for
    every mod, vBrawl included, without that test.
- **No game has its own 2v2 list**, so mods' 2v2 gets P+'s `[1,2,4,12,33,45,46,68]`. On Cobalt and REX some of
  those are other stages, or not in the build's lists at all.
- **A wrong count falls back to P+'s starters.** If a build's starters don't come to exactly five usable stages,
  both machines use P+'s starters `0x01,0x02,0x21,0x2D,0x2E` (`core/src/Online/GameSetup.cpp:792-819`), which are
  other stages on a mod.
- **Alternate stages** work only where P+'s stage-variant hook exists, in Direct and room picks.
- **Secret stages** (holding L/R) read fixed P+ v3.2 addresses on every build (`source/stage_legal.cpp:254-299`).
  On REX and vBrawl they likely do nothing. Untested.
- **Sectonia's Gem** (Cobalt's 0x1F with L held) can't be named in a list. It can only be picked freely, in Direct
  or by a room's loser.
- **Cobalt's paired stages** (Battlefield/Zoness and the others) are separate numbers. Banning one doesn't ban its
  partner.
- **Machine games** show the mod's own stage select, which anyone's controller drives. There are no legal lists and
  no striking (`docs/design/brawl-mods.md` decisions 3 and 13).

Since this review (card 1297): vBrawl has vanilla lists of its own, every mod has its own 2v2 list, Raturdays'
numbers are its own (its 0x07 is Q*bert, not Fountain), REX leaves out P+'s Yoshi's Island and Dead Line (other
stages there), Ranked is off on vBrawl and P+ Ex, a mod never falls back to P+'s starters, mod rooms' default is
named after the mod, and mm checks a build's lists and a room's ruleset against its `stageSelect`.

## 2. Ranked, striking, sets

- **One code path for every build.** Dolphin runs the steps (`GameSetup.cpp`):
  - game 1: strike five starters 1-2-1
  - each later game: the winner bans two, the loser picks
  - the loser can't go back to a stage they won on (DSR)
- **The strike screen** is the build's own stage select:
  - **P+ v3.2's design** (P+, Cobalt, P+ Ex, vBrawl): one page with only the set's stages, counterpicks on top and
    starters under them.
  - **REX's older design**: no page table to rewrite (`stage_legal.cpp:388-392`). REX shows its own pages with every
    other stage struck, and either player can turn pages on any turn. It works, but it looks unlike P+'s.
  - Ranked's P+-only tests (strike page, portraits, ping check) are skipped on mods. Only `test_online_ranked` covers
    mods.
- **Each game has its own rating and ladder** (`ratings (uid, game)`, migration 0056).
- **Ranked per build on `every-game`:**
  - Cobalt and REX: tested.
  - P+ Ex and vBrawl: Ranked is on but was never played. P+ Ex has no card on this PC.
- **P+ Ex has no `onlineName`**, so the launcher shows no chip, switcher entry or leaderboard for it
  (`launcher/src/common/online_games.ts:40-52`). Its Ranked ladder exists on the server, and the launcher can't show
  it.

**Vanilla Brawl striking:**
- A plain disc is a machine game: no striking at all.
- vBrawl V4 runs the full striking flow mechanically, but over P+'s stage numbers (section 1). It needs vanilla
  lists.
- Recommended: a vanilla competitive list (starters such as Battlefield, Final Destination, Smashville, Yoshi's
  Island (Brawl), Pokémon Stadium 1; counterpicks such as Lylat Cruise, Castle Siege, Delfino Plaza, Halberd,
  Frigate Orpheon). Take the numbers from vBrawl's own stage select, not from memory.

## 3. Custom rulesets

- **A ruleset belongs to one game.** Its `game` field says whose stage numbers it holds; empty means P+
  (`server/crates/common/src/rules.rs:482`).
  - A room refuses another build's ruleset: "That ruleset is for another game." (`mm/src/rooms.rs:2343-2347`).
  - A remembered ruleset of another build is skipped without a word.
- **Nobody can make a ruleset for a mod today:**
  - The launcher's Rulesets page lists P+'s stages only (`launcher/src/common/stages.ts`).
  - Importing a file with a `game` key fails with "fields this launcher doesn't know (game)"
    (`launcher/src/common/rulesets.ts:449-475`).
  - In a mod room, the host can only change stages through the game's own stage switch and rules pages.
- **The server can't check stages against the build.** It checks 1-255 and no duplicates only. A ruleset marked
  Cobalt that holds P+'s numbers would publish and play. Dolphin's filter catches a stage the build lacks, but not
  a number that is another stage there.
- **Every mod room's default ruleset is named "P+ default"** (`rules.rs:491`; a test pins it for Cobalt), while the
  launcher's button says "Cobalt 1.34 default rules".
- **Striking in a custom ruleset** goes through the same set flow as Ranked, so it behaves as in section 2 on each
  build: one page on P+'s design, struck pages on REX's.

## 4. Rules: what differs between games

- **What mm sets is the same for every plugin game:** 4 stocks, 8 minutes, items off, hazards off, hold-START pause
  (normal pause in Direct). Only `hazardStages` differs, and Cobalt plays auto L-cancel on (set rule +0xB, which
  Cobalt's `L-Cancel.asm` reads as P+'s does; board card 2026-12-09), in every mode and in its rooms' default, and
  in its waiting room (2026-12-10: the room plays before any ticket, so mm sends it in the `hello-resp` layout).
- **Gameplay rules are each build's own:**
  - **The build's Code Menu.** Every line is pinned to the build's file default online (`online_menu.cpp:988-1015`).
    Ledge rules and the like are the build's own codes.
  - **Bytes the plugin writes for P+.** It writes the same rule bytes (auto L-cancel, input assist) on every build
    (`online_menu.cpp:1505-1546`). They only matter where P+'s codes read them. They do nothing on vBrawl and are
    unverified on REX.
  - **The red flash on a missed L-cancel** exists only in builds descended from P+ v3.2.
- **Machine games:** the rules are whatever the save says. That is why the catalog ships the makers' saves (d38280a7b,
  items off) and lobbies send the host's save. A host who turned items on plays items on for everyone, and
  that is by design.

**The in-game rules page** (room RULES menu, rules pages, Special Versus):
- **P+, Cobalt, P+ Ex:** P+'s.
- **REX:** rebuilt the vanilla way from REX's own menu archive (`variant/rebuild_rules.cpp`). Every page was checked
  on REX (`docs/game-code.md:882-893`).
- **vBrawl:** loads REX's rules code, so it probably takes the same path. **Never opened on vBrawl.** If its card has
  no menu archive, the menu says "The rules menu isn't on this game's card."

## 5. Replays

**Plugin games:**
- **P+:** works on main.
- **Mods:** recording and playback exist on `every-game` only (PR #59/#87).
  - The file's INFO records `gameBuild` (folder plus a hash of the boot file and the four codesets), plus the P+
    release and the disc.
  - It does **not** record the card root, the `pf/` files or the plugin version.

**What's wrong with mod replays:**
- **The Replays list** indexes `pplusRelease`, not `gameBuild` (`replay_format.rs`). So a mod replay shows P+'s
  character and stage names, may carry a "Project+ vX" label, and isn't filtered by the chips.
- **Stage names everywhere use P+'s table** (Discord, replays, highlights, spectate). For example, Cobalt's 0x07
  (Dive to the Heart) shows as "Kongo Jungle".
- **A mod replay without the mod installed** is "unplayable", and the dialog has OK only. It offers no download,
  even when the catalog has the mod.
- **Opening a `.brep` from Explorer** (the launcher's file-open handling) skips the release check and boots P+'s card.
- **Not tested end to end:** `mod_suite.py` doesn't include `test_replay.py`.

**Machine games have no replays.** `MachineSession` keeps only a 16,384-frame ring of inputs for joiners and desync
reports. No document decides against them; they just aren't built. What it would take:
- a start state: the boot plus the disc, card, save, NAND, codes and pinned settings, or a 30-50 MB machine image
- every frame's inputs, joins, leaves, and each image sent for a join or a desync repair
- a playback mode, with keyframes to seek (replaying from boot runs at about 600 frames/s)

**Difficulty: large** (weeks), and the same base as Other Games spectating (cards 477/1055).

## 6. Replays of older versions

- **Project+:** solved.
  - The server keeps every release's files as blobs (`/updates/pplus/`, never deleted).
  - The launcher keeps old blobs and per-release cards (`<netplay>/pplus-versions/`) and asks before downloading
    (`pplus-versions.md`).
  - Playable releases: v3.2.0 and v3.2.1.
- **Catalog mods: built 2026-12-07** (`mod-releases.md`): cards as their files (`card.files`), every release kept
  in the catalog's `releases` and got beside the game for its replays, retired entries and shared Ranked ladders in
  mm's table. What follows is the state before it.
- **Catalog mods (before): not solved.**
  - An update rewrites `sd.raw` in place and deletes the old launcher file (`dolphin_games/src/games.rs`).
  - The catalog has one entry per game, with no field for older releases, although the store already keeps every
    `<id>/<release>/` folder.
  - mm's games table names a release by its id (`cobalt-1.34`). A new release is a new id with an empty ladder.
  - An old replay plays only if its codes are still listed and a matching card is installed. Otherwise the dialog
    says "Install or add `Cobalt`", which can't help, because the current release is another build.

What I'd do (needs Sarah's call: disk on the server, and whether a new release keeps the ladder):
1. **Keep old releases in the catalog:** `releases: [{release, launcher, card, codes}]` under each game, newest
   first. The store already keeps the folders. Dedup chunks across releases on the server too (one chunk store per
   game), so an update that changes 200 MB costs 200 MB, not a whole card.
2. **Replays name their release:** INFO's `gameBuild` already identifies it. The launcher maps it to the catalog
   release that has those codes, then fetches that release's card as P+ does: diff against the installed card,
   keep it under `pplus-versions`-style `mod-versions/<id>/<release>/`, and ask first with its size.
3. **Keep a mod's old entries in `games.json`** (old codes, same `catalogId`), so mm and replays still know them.
   Give the ladder a `ladder` key shared across releases, so a new REX release doesn't start a new leaderboard.
4. Have the replay dialog offer "Download REX 0½ HF1 (1.2 GB)" instead of OK only.

Raturdays already ships BETA builds. Without this, its replays go stale with every update.

## 7. Server-side replay stores

**Nothing stores replays today.**
- Spectating keeps chunks in memory for 600 s (`mm/src/live.rs:11-13, 131`), and Ranked's record is in memory too.
- What the server does store is per game: `mm_matches.game` (0054), `ratings` and `rating_events` (0056), and
  `search_pairs` (0057). `game_reports`, `ranked_game_results`, `unranked_ratings` and `twos_ratings` have no game
  column. They reach it only through `match_id`.

**If we ever store replays: yes, they must be game-dependent.**
- A replay is meaningless without its exact build. Key it by `(game id, gameBuild, catalog release)` and serve it
  only to launchers that can play that build (section 6).
- The files themselves don't differ: same format and same recorder. So it's one store with a game key, not one
  store per game.
- The real cost is keeping old releases playable (section 6), not the store.

## 8. Spectating mods

- **On `every-game`:** mm lists a mod's game with its build, and the spectator plays it on that build's card.
  - If the spectator doesn't have the build, the error says "Add X in Games". It offers no download, and it has
    never run in the harness.
- **Danger for released launchers:** mm now lists mods' streams for everyone (`mm/src/live.rs:1037`).
  - Launchers 0.2.34 and older ignore `build` and would play a Cobalt stream on P+'s card. Nothing filters by
    launcher version.
  - A Cobalt Ranked game on Spectate shows the players' P+ rank (`accounts/src/live.rs:546` reads `game = ''`).
- **Gate before deploying:** list mod streams only to launchers that send a capability.

## 9. Other Games (machine games) quirks

**Fixed by this card (main):**
- **Play no longer lands a stranger on "Only join a friend you trust".**
  - Play's room filter now skips rooms whose game already runs (a host who pressed Start alone), and the in-queue
    count no longer counts them.
  - A Play join that would need the warning anyway now opens the player's own search room instead. That covers
    the host's own codes, and a room gone before the join; before, a game without an SD card got an empty-named
    warning instead of the player's own room.

**Open, Sarah's call:**
- **Play joins 4-slot lobbies.** Play's filter takes any public room with one player and a seat free, so a
  Create-room host waiting for friends gets a stranger. That stranger then waits for the host's Start; only search
  rooms start by themselves.
  - The tests pin this as intended from before lobbies existed.
  - Options: only join search rooms (2 seats), or auto-start any public lobby a Play joins.

**Quirks:**
- **"Delete locally" on an adopted copy** (your own mod folder that matched the catalog) deletes your own launcher
  file and sd.raw from that folder (`dolphin_games/src/games.rs`). That is by design, but nothing says so.
- **Play offline writes to the SD card.** A mod that saves settings or replays there changes the card's root.
  Everyone else's Play stops matching that player, and only Delete + download fixes it.
- **The catalog changing while the page is open splits the queue.** Players match the release the page read.
- **A failed or cancelled update leaves no playable game.** The game drops off the list until it finishes.
- **Room saves are capped:** 1 unused day and 256 MB in total on the server. When full, lobbies start blank and
  items come back, as in bug #461. That is worth a log alert.
- **Saves above 128 entries, 4 MB packed or 32 MB are not sent.** Pack v2 needs the server deploy (74f709d8c).
- **Likely: card-only Brawl mods get vanilla Brawl's 7 recommended codes on.** That includes Boot to CSS and the
  Global Netplay Settings (`mods_manager` `build_codes`). They could clash with the card's own codes. No card-only
  game is published yet.
- **Not built** (`play-anything.md` section 0):
  - boot-to-CSS check at publish
  - per-game Dolphin settings: REX's `MMU = True`. Note that `emissary-mods.md` says REX runs with MMU off; the
    two docs disagree.
  - RAR sources
  - back to the lobby after a game
  - a started/lobby mark in the room list

**Match Offline (Fixed 2) in machine games turns off the #455 fix.** Adaptive delay is skipped when the delay is
fixed (`MachineSession.cpp:3637`), so a player who picks Match Offline loses it there.

## 10. EmissaryRecomp for mods

- **Works on Windows:** Cobalt, REX and vBrawl V4 with the plugin. That covers Direct sets against Dolphin players
  (0 desyncs), Cobalt against recomp players, and Dolphin replays played in the recomp.
- **macOS and Linux:** only vBrawl replay playback was checked. Nothing was played live there.
- **Gate:** the launcher sends a mod to the recomp only when the recomp release reports `plusFamily`. Otherwise it
  says "This release can't play mods of Project+ online yet".
- **Machine games never run in the recomp.**
- **Traps:**
  - Bumping the recomp lock before `brawlonline/mods` is merged makes REX fault at the CSS (no ECID).
  - Music off didn't work on REX or vBrawl. Fixed 2026-12-11 for both engines: the core's `GameBridge::ApplyMusicOff` and the recomp's `ApplyMusicOff` (brawl-online-core.md, Music off).
  - The plugin's rumble replacement never runs in the recomp.
- **Nothing is pushed:** `emissary-mods` (6 commits over `every-game`), and the recomp's merge 34f002a.

## 11. The `every-game` launcher search (option A): bugs

Read-only review of 8d73e8e01 and its base. These need fixing before the branch is merged.

**2026-12-07, card 1296: fixed on main** (every-game had already been merged into local main), as every-game.md
§6 now says: 1-7 and the first three of 8, and §8's spectating danger and the P+ rank of a mod's Ranked game
(`GET /v1/live` and `/watch` give a mod's games only to launchers that send `builds=1`; ranks come from the game's
own ladder). Not fixed here: the last of 8, `plugin-every-build`'s migration numbers. That branch is superseded (its
work is in main as 0054-0056); a database that ran it must be made again, as nothing on main can match both.

1. **Held players can't be matched with anyone else for 180 s, whatever they search next, and cancelling doesn't
   release them.**
   - mm skips a reserved player from normal pairing whatever the mode or game (`mm/src/engine.rs:2947`), and
     nothing ends the hold on a cancel, a disconnect or a hand-off that never comes.
   - If the partner's game never reaches the CSS (busy, closed, needs a download), the other player can't be paired
     with anyone for 3 minutes.
2. **An mm restart holds old pairs again.** It reads `search_pairs` from id 0 and holds every pair of the last 10
   minutes for a fresh 180 s (`server.rs:475`, `db.rs:849`). Rows are never deleted.
3. **Launcher-search pairs skip Ranked's safety rules.** The reserved pair is made before region, ping limit,
   `ranked_avoid` (#226) and the rematch holds (#273) are checked (`engine.rs:2931-2944`). accounts checks only
   mode, game and band, and not `ranked_cooldown_until` either.
4. **The launcher and the server can disagree about a search.**
   - accounts drops a search the second its social stream blips, and the "search-ended" message is lost. The
     launcher keeps showing "Searching" forever: it has no timeout and never resends.
   - The other way round: "search-found" is acted on without checking that a search is still running
     (`social_root.tsx:81-92`). A cancel in the same second, or a failed cancel, still boots the game into a match.
5. **A failed hand-off still switches the game.** `onlineGame` changes even when the hand-off fails ("close
   Project+ first"). After that, every hand-off to the running P+ is refused (`handOffRefusedBy`) until the chips
   change.
6. **Starred games that aren't installed are part of a search.** A match then lands the player at a download
   prompt, while their partner sits in the hold.
7. **Mods' 2v2 moves the P+ 2v2 rating.** `ranked.rs:778` rates any game's 2v2 into `twos_ratings`, which has no
   game column, unlike Unranked's `row.game.is_empty()` gate a few lines up.
8. **Smaller ones:**
   - accounts hard-codes the search band (150/50/10 s) instead of reading mm's.
   - Two players whose games have different netcode wait out the hold for nothing.
   - An mm started with an older `MM_GAMES_FILE` that still has `plugin` keys won't start (`deny_unknown_fields`).
   - The local `plugin-every-build` branch numbers migrations 0054/0055 differently; any database that ran it fails
     sqlx's check.

## 12. Neglected on purpose? Difficult?

| Feature | State | Why | Difficulty |
|---|---|---|---|
| Ranked, 2v2, leaderboard on machine games | left out | decision 13 (brawl-mods.md): the machine knows nothing about the game | impossible as such: no game knowledge |
| Rulesets / legal stages on machine games | left out | the game's own menus; the build hash stands for the rules | impossible without per-mod code; the save carries rules instead |
| Replays on machine games | not built, never decided | | large (section 5); shares work with Other Games spectating |
| Spectating machine games | not built (cards 477, 1055 await an answer) | | large, same base as replays |
| Stage lists for vBrawl, P+ Ex, mods' 2v2 | missing, not decided | the lists were never written | small: JSON plus one harness run per build |
| Mod rulesets in the launcher | not built | Rulesets page and import are P+-only | medium: per-build stage tables (names, icons) in the launcher |
| Mod stage names and icons in the launcher | not built | every stage table is P+'s | medium: same per-build stage tables |
| Old mod releases for replays | not built | catalog has one entry per game | medium (section 6) |
| Replays list per game | not built | indexer has no `gameBuild` | small |
| Plugin on PM Reload (Brawl Minus: done 2026-12-24, `brawl-minus.md`) | can't | no Syringe / P+ framework | large: one more design in `Build` per base |
| EmissaryRecomp on macOS/Linux mods live | untested | | testing only |

## 13. Cards opened from this review (board, "For Later")

- 1296: every-game's launcher search, mods' 2v2 rating and the spectate gate, fixed before the branch merges
  (section 11, section 8).
- 1297: stage lists for vBrawl V4, P+ Ex and every mod's 2v2; Ranked off for the two until played; the fallback
  starters; "P+ default" (sections 1-3).
- 1298: per-build stage tables in the launcher: mod stage names and icons, the Replays list by game, mod rulesets,
  a download offer for a missing mod (sections 3, 5).
- 1299: replays of older mod releases: old catalog releases and shared ladders (section 6).
