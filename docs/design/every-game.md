# One launcher for every game (card 1266, 2026-12-05/06)

Branch `every-game` (worktree `D:\code\eg-wt`). Mockups: `run/design/game-chips/` (rounds 1-3, Sarah's
picks). Base: PR #87 (AlephZeroChill, contains #59) merged unchanged, card 1267's research
(`docs/design/plugin-every-build.md`), then this.

Sarah's words (2026-12-06): "go full steam ahead and impress me. do a full thorough implementation of all
these features. the user UX comes first. get the plugins working for all of these games-- remember all of
the features the plugin provides. replays, spectating, leaderboard, ranked, stage picking, stage layout,
etc. it either all needs to work, or those non-working parts need to be unavailable for those games, so you
don't get confused." And: "be sure to test on windows, linux, and mac".

## 1. The model: the game is a filter, not a place

- **A game** is one row of the library (today's Other Games list, `game_items.ts GameItem`): Project+, a
  catalog game (REX, Cobalt X, vBrawl, Mario Kart Wii, ...), or a game the player added.
- **Two kinds of game**, by what our plugin can do there:
  - **Plugin games**: a build listed in mm's games table (`server/config/games.json`): Project+ and the
    builds the plugin plays (Cobalt, Project+ Ex, REX, vBrawl V4). P+'s online flow: the game's own online
    menus, Unranked / Ranked / Direct / rooms, gameplay rollback, replays, leaderboards.
  - **Machine games**: everything else (whole-machine rollback, `docs/design/brawl-mods.md`): lobbies
    (rooms) and Play (the client-side search of `play-anything.md`).
- **What a game can do** (`capabilities`) comes from its kind and its games-table entry (`modes`), never
  from its name. A feature a game cannot do is not shown for it (Sarah: "those non-working parts need to be
  unavailable for those games").
- **Chips** are the player's starred games (the same stars as the library's). The **ticked** chips are the
  filter: Home's searches and rooms, the Leaderboard (one at a time), Match history, Spectate.
  - One ticked game: the launcher takes its look and name ("REX Online"), its Launch, its ladder, its rooms
    (what PR #87's switcher did, now chosen with a chip).
  - Several ticked: each Play row covers the ticked games that have that search (their pictures beside it);
    the rooms list shows every ticked game's rooms, each with its picture.
  - A player who only has Project+ sees today's Home: one game, no chips.
- **The "+" chip** sits at the row's left edge and opens into one panel: the search box where the + was,
  the library with stars (a star adds or removes a chip), and "Add mod folder" / "Add game" (Sarah, round 3).

## 2. One plugin for every build

`PPOnline.rel` is built once with every switch of `variant.h` on (card 1267 measured: P+ big costumes still
load online, Cobalt/REX/vBrawl V4 sets in sync). The games table's `plugin`, the launcher's and harness's
variant files and the "wrong plugin" lock are gone. A build that does not meet the plugin's contract (no
Syringe, no P+ codes) is a machine game.

## 3. Capabilities per game

| | Project+ | Cobalt X 1.34, REX 0½ HF1, REX Raturdays TE 1.2.0, P+ Ex 1.8, vBrawl V4 | machine games |
|---|---|---|---|
| Unranked | yes | yes | no: rooms only (Sarah, 2026-12-07: "i'd drop the play. just rooms only for other games") |
| Ranked + leaderboard | yes | yes (each game its own ladder); REX Raturdays off, see below | no |
| 2v2 queue | yes | yes | no |
| Direct (connect code) | yes | yes | no |
| Rooms | P+ rooms | its rooms | lobbies |
| Replays | yes | yes | no |
| Spectate | yes | yes (the viewer plays it on that game's card) | rooms' watch |
| Potato mode, Project Punch | yes | no | no |
| EmissaryRecomp | yes | card 1285 | no |

Every mode a mod plays is its games-table entry's `modes`, the switch Sarah asked for (2026-12-07: "i'd like them
to all have the capability to play those modes though! we could maybe have a switch to turn them on or off"); all
are on today. A small game's Play rows show one count, "X in game", its searches and matches together.

**REX Raturdays TE 1.2.0** (Sarah, 2026-12-07: "can we also get this to work for REX raturdays alongside regular
REX?"): its own entry (`rex-raturdays-1.2.0`, folder `rex_` as REX, its own keys: the catalog's "REX Rauncher (Brawl
Online).elf" and REX's offline launcher), so it is its own game, ladder and queue beside REX. Its stage select holds
20 stages (PPOM BUILD, read from the running game; names from its own `Source/Project+/StageTable.asm` and
`pf/stage/stageslot`, card 1297): Battlefield 0x01, No Destination 0x02 (its Final Destination), Q*bert 0x07, Lumine
Hall 0x0C, Brinstar 0x1F, Green Hill Zone 0x23, Yoshi's Story 0x2A, Dream Land 0x2D, Pokémon Stadium 2 0x2E, Metal
Cavern 0x79 and ten more (Malt Shop, Dive to the Heart, Hammer Express, REX, Rival Arena, Ratura, High Charity, Fancy
Ruins, Golden Temple, Kanto Tour). Its numbers are not REX's: REX's 0x07 Fountain of Dreams and 0x0C Frigate Husk are
Q*bert and Lumine Hall there (the first lists, from `documentation/StageList.txt`, took them for REX's). It has no
Luigi's Mansion, Temple, Smashville, Frigate or Fountain. Its lists are P+'s legal stages by name, as far as Raturdays
has them: Unranked BF, FD, Metal Cavern, Green Hill, Dream Land, PS2; Direct BF, Green Hill, Dream Land, PS2; 2v2 BF,
FD, Dream Land, PS2; no stage keeps its hazards. Ranked needs five starters (1-2-1 strikes), so it is off until
Raturdays' own list is known; rooms strike from a placeholder five (BF, FD, Green Hill, Dream Land, PS2; counterpick
Metal Cavern). Tested: build profile passes; a Direct set
plays in sync (7,298 and 518 confirmed frames, 0 mismatches); its Final Destination has no alternate stage, so the
set test's alternate check and the tests' own Smashville list do not apply to it.

**vBrawl V4's stages** (card 1297): vanilla Brawl's, in vanilla's slots (its `pf/stage/switch/SwitchFF.rss`: 41
stages on three pages; names from `pf/stage/stageslot/<kind>.asl`). P+ put its own stages in vanilla slots, so P+'s
lists are other stages there: 0x09 is Pirate Ship, 0x05 Mushroomy Kingdom, 0x07 75m, 0x1F Mario Bros., 0x2E Pokémon
Stadium 1 (0x14 is Stadium 2). Its lists are vanilla's competitive ones: Ranked starters Battlefield, Final
Destination, Smashville, Yoshi's Island, Pokémon Stadium; counterpicks Lylat Cruise, Castle Siege, Delfino Plaza,
Halberd, Frigate Orpheon; Direct and 2v2 those ten; Unranked those and Pokémon Stadium 2. vBrawl's card has no stage
modules of its own (only `lavaGameTweaks.rel`), so its stages are the disc's and P+'s hazard switch most likely does
nothing there: hazards play as in vanilla. Ranked is off on vBrawl and P+ Ex until it is played there.

**vBrawl's releases** (2026-12-07, from card 1294: "can we pull from a public link?"): vBrawl has its own repo,
github.com/djpvstv/vBrawl (no license file), and Brawlback's client takes its card from there. Its releases are
tagged `v0.0.N`; each has `vBrawl_V4.raw` (the card), `Launcher.7z` (the two launcher DOLs, "vBrawl Netplay
Launcher.dol" and "vBrawl Offline Launcher.dol") and `gameconfig.7z` (Brawlback's GameConfig: the card, codes.ini
and a NAND with vBrawl's save). Asset names have changed between tags, so the catalog names a tag's own address
(`releases/download/v0.0.7/vBrawl_V4.raw`), not `latest/download`. The card first published (Brawlback client
v1.0.0's) was 0.0.6; Brawlback 1.0.2's zips no longer carry the card.
- 0.0.7 (2026-12-02): "Camera speed was reduced to Brawl levels from P+ levels". On the card only the
  "Universal Stage Camera Speed: 2.0" code is gone (`Source/Netplay/Net-StageFiles.asm`,
  `Source/Project+/StageFiles.asm`; NETBOOST.GCT and BOOST.GCT); NETPLAY.GCT, the launchers and the stage select
  are 0.0.6's. New keys: netplay `674a794ad300efdf60d8ee38928479a0`, offline `296052b5635553021f3a666c5370d826`
  (0.0.6's `0e607171...` and `4e5d9791...` are gone from the table: no launcher ever shipped them, so no replay or
  ladder has them). The id stays `vbrawl-v4` (the card's line; its stage table in the launcher is by id).
- Staging store: `vbrawl` release "V4 (0.0.7)", the card from the GitHub asset (source kind `card`,
  play-anything.md section 0.3) with our store as the backup, the launcher file ours, vBrawl's own save from
  `gameconfig.7z` (`games.py save` reads a GameConfig's `nand/`).
- A new release: fetch the tag's assets, diff the card (`tools/sdcard/fat32.py`), take the keys with
  `tools/gamecode/game_key.py` and both DOLs, re-read `SwitchFF.rss` if the stage select changed, `games.py publish`
  + `source --official <the tag's raw>`, and swap the codes in games.json. The launcher reads the table at build
  time, so new codes need a launcher release as well as mm's.

## 4. Delay: "How do you want to play?"

Sarah's design and words (rounds 2-3): a popup once (first install, and everyone once after the update)
"How do you want to play?" with "Lowest input delay possible" (checked, "Recommended") and "Match offline
always", "You can change this later in Settings > Game", "Ok". Settings > Game > Input Delay gets the two
buttons "Lowest Input Delay Possible" / "Match Offline" over today's Automatic/Fixed slider; a button moves
the slider, a slider moved by hand lights neither.

## 5. Built on this branch (2026-12-06)

| Commit | What |
|---|---|
| merge of PR #87 (+#59) | unchanged; migrations renumbered 0054-0056 (main's 0053 is on prod) |
| card 1267's two commits | plugin_asks.py, test_plugin_pool.py, plugin-every-build.md |
| one plugin | PPOnline.rel with every switch; no `plugin` field anywhere |
| game chips | Home's chips, + panel, per-game Play rows, rooms by game with pictures, lobbies in the list, machine game panel, "Games" |
| chips round 2 | Leaderboard pick, plain sidebar logo, machine game Create room |
| delay choice | "How do you want to play?" once, Settings' two buttons over the slider |
| spectating mods | mm lists a mod's game with its build; playback on its card; Spectate names the game |
| vBrawl V4 | games.json `vbrawl-v4` (Direct, Unranked, rooms, 2v2; Ranked off until played: card 1297); vanilla stage lists from its own stage select; 3 stocks / 8 min (vanilla's competitive rules and vBrawl's own defaults); release 0.0.7 from vBrawl's own repo (below) |

Seen in the dev launcher against staging (profile Teal): Project+ alone, the + panel, Project+ + Cobalt X +
Brawl Minus, Cobalt X alone ("Cobalt Online"), Brawl Minus alone, vBrawl alone ("vBrawl Online": Play unranked
only, no rank card), the Leaderboard's pick, the question and Settings' buttons.

Tested (2026-12-06/07, this branch's DolphinNoGUI `run/bin/eg`, the one plugin):
- REX 0½ HF1: build profile + a 3-game Direct set pass (0 mismatches every game).
- vBrawl V4: build profile passes; game 1 and game 2 of a Direct set play in sync (0 mismatches); the set test
  stops on its own timing at game 2 (both players locked in before its START). Our CSS bar now shows
  (rule line "-man survival test!"; shots/vbrawl-css-after.png).
- Project+: waiting room 10 pass / 3 fail; replays 7 pass / 8 fail; Unranked, 2v2, spectate and big costumes did
  not get past start-up. Every failure seen was the harness's own connections to 127.0.0.1 timing out (database
  pool, harness port probe, urllib) or idle Dolphins under the PC's load, not a game check: the localhost stall
  of this PC (stale staging servers' connects to their stopped databases hang in SYN_SENT). Card 1267 had P+'s
  Direct set and biggest costumes passing with the same plugin. A clean P+ run is still owed.
- Cobalt 1.34: harness template made (C:/Users/sarah/eg-mods/cobalt, card from the store pack, keys match);
  not run yet.
- macOS (Mac test machine): launcher tsc + vitest 1893/1898 (the 3 this branch broke are fixed; 2 are macOS test
  portability, untouched). The packaged staging Mac build stops at main's new macOS 11 check (#497, 304c49630):
  the Mac's Qt 6.8.3 needs macOS 12 (every staging Mac build since that commit, not this branch's).
- Linux (WSL Arch): launcher tsc + vitest 1897/1898 (the one reads .github, not in the copy). The server's tests
  need a newer cargo there (1.78 lacks edition 2024).

## 6. Several games in one search (Sarah, 2026-12-07: option A)

"i like (a), where you just wait in the launcher and you're brought into the first game that succeeds. if you
queue just one game, or if you're just queuing from the in-game UI, nothing changes." And for Unranked: "maybe
you're sent into the game on the css and then you can lock in".

- **When**: Play unranked / Play ranked on Home with two or more ticked plugin games that have that search and are
  on this computer and current (and no machine game among them; a row with a machine game keeps the pick menu). A
  game still to download or update stays out of the search. 2v2 keeps the pick menu. One game ticked, and every
  search from the game's own menus, is the search as before.
- **Waiting**: the launcher asks accounts (`POST /v1/me/search {mode, games}`; `DELETE` cancels; Ranked is refused
  during a Ranked cooldown, as mm refuses it) and the player waits in the launcher: the sidebar's queue box shows the
  mode, "Searching · time", the games' pictures and a cancel (X). A search started in the game, or signing out, ends
  it. accounts keeps the searches in memory (`search.rs` `SearchBook`) and pairs every second: oldest first, the
  first game of the older search's list the other has, Ranked within mm's Ranked band (mm publishes it in its
  status, `ranked_band`). A search ends after 15 minutes or 30 s after its launcher's social stream went
  (`search-ended`); meanwhile it isn't paired. Every 10 s the launcher asks `GET /v1/me/search` (`searching`,
  `found` with the pair's `search-found` for a minute, or `none`), so a `search-found` or `search-ended` sent while
  its stream was down isn't lost; it gives up 16 minutes in if the server can't be asked.
- **Found**: the pair goes into `search_pairs` (migration 0057) and both launchers get `search-found {pair, mode,
  game, opponent}` (acted on once per `pair`). Each switches to that game (Settings `onlineGame`) and sends it to that
  mode's character select (the `queue` hand-off, started first if closed): the player picks a character there and
  searches, as Ranked's character select already does. mm reads the pairs of the last 180 s every second and holds
  the two for each other for what is left of the 180 s (`engine.rs` `reserved`): in that mode and game they are
  paired with each other first and with nobody else meanwhile; in another mode or game the hold keeps nobody from
  anyone. The pair plays by the queue's rules but the rating band: region and ping limit (with their widening), the
  rematch hold, and in Ranked the kept-apart pairs (#226). Two who can never play in the hold (netcode, kept apart,
  could not connect, a ping above the highest limit, a rematch hold longer than the hold has left) are let go.
- **Ending a pair early** (migration 0058 `search_pairs.ended_at`): `DELETE /v1/me/search` ends the player's pair
  that still holds; mm reads it within a second and both search with anyone. The launcher sends it when a
  `search-found` comes after its search ended (a cancel in the same second, or one that failed), and when the
  hand-off fails ("close Project+ first"); then it also switches the client back to its game, so later hand-offs to
  the running game aren't refused. A new launcher search ends the player's older pair too. accounts deletes
  `search_pairs` rows older than a day.
- **Tested**: mm `a_launcher_search_*` (held first and with nobody else; a hold for another mode; ended by a
  launcher; only what is left of the hold; kept apart in Ranked) and `search_pairs_are_told_once_and_their_ends_once`;
  accounts `search.rs` (pairing order, Ranked band, sweep, a stream blip, `GET`'s answer); launcher social client,
  queue box and `use_launcher_search` tests (`takeSearchFound`); e2e `launcher_search.rs` (two launchers meet in
  their shared game, a third player searching first is not paired with them; a cancel after the pair frees both on
  mm) on the Mac.
- **Not built**: a search of several games from the game's own menus; the opponent's name in the box before the
  game opens.

## 7. Open

- Spectating a plugin game other than P+: the spectator's Dolphin must run that build.
- What "Match offline" matches (our Dolphin offline, the official P+ Dolphin, console).
- Match Offline in machine games: plugin games (P+, Cobalt, REX, P+ Ex, vBrawl) play through the plugin's own
  frame pipeline, so Fixed 2 means there what it means in P+. Machine games are whole-machine rollback; since the
  relatch (`project-machine-relatch`, 34d9e6e08) a frame's pads reach the game in that frame, so a delay of N there is
  no longer N+1. Whether Fixed 2 matches offline in a machine game was not measured; the button sets Fixed 2 for
  every game until it is.
