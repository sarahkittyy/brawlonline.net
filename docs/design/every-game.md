# One launcher for every game (card 1266, 2026-12-05/06)

Branch `every-game` (worktree `D:\code\eg-wt`). Mockups: `run/design/game-chips/` (rounds 1-3, Sarah's
picks). Base: PR #87 (AlephZeroChill, contains #59) merged unchanged, card 1267's research
(`docs/design/plugin-every-build.md`), then this.

The goal: every feature the plugin provides (replays, spectating, leaderboard, Ranked, stage picking, stage
layout) works in every game, or is unavailable for a game where it does not; the player's UX first; tested on
Windows, Linux and macOS.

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
  from its name. A feature a game cannot do is not shown for it.
- **Chips** are the same games for every player: the catalog's `home` list (§1.1), Project+, Brawl (vBrawl), REX,
  Cobalt X, Combo Mode and R+ now (`use_library.ts` `chipItems`; 2026-12-08 it replaced the player's stars; the list
  came out of the launcher into the catalog on 2026-12-13), whatever they starred or added; one the catalog does not
  have yet shows once it does. Every other game (Brawl's own disc, Brawl Minus, games the
  player added, ...) is on the Games page only. The library's stars only order the Games page. That order is the
  row's until the player drags the chips into their own (board card 1408, 2026-12-09; `HOME_GAMES_ORDER` on this
  computer, Project+ kept as `pplus` whichever item stands for it; a game new to the row goes last); ticking or
  unticking a chip never moves it (276d2e264 put the ticked ones first, removed). The **ticked** chips are the
  filter: Home's searches, the rooms list's order (below), the Leaderboard (one at a time), Match history, Spectate.
  A chip's person count (and the Launch menu's, below) is its game's players in Unranked, Ranked and 2v2, searching
  and in a match (`chipPlayers`: mm's `byGame`, the numbers its Play rows show; a search of several games is in each
  one's, bug report #1177: it was only in the game it ran), and the players of its public
  rooms (mm's rooms of its build); whole-machine lobbies do not count (board card, 2026-12-09: it had counted the
  lobbies alone, so a game with players in its Play rows showed none on its chip). Project+'s chip has no count
  (board card, 2026-12-10). A game not on this computer shows its count too (bug report #1197: its download mark
  stood in the count's place): the mark is then small, on the picture's corner; with nobody in the game it is at the
  chip's end. Customize and the Launch menu show the count before the download mark.
  - One ticked game: the launcher takes its look and name ("REX Online"), its ladder, its rooms
    (what PR #87's switcher did, now chosen with a chip).
  - The Play page's top button is Launch with a game's picture and name, and an arrow part (one frame, a thin line
    between) whose menu lists the chips' games (players, and a download mark for one not here). Picking only picks, and
    is kept on this computer (`HOME_LAUNCH_GAME`); a game not here starts downloading and Launch waits for it. The
    button's own part switches the client to that game and starts it. Project+ until another is picked; the ticks
    never change it (2026-12-08: it had followed the client's game, so it said "Launch Cobalt 1.34" with Project+
    ticked). The menu ends under a separator with a footnote that this game is the one of the training room the
    player waits in before matchmaking (`PlayPageMessages.launchGameTraining`).
  - Create room with more than one chip: its picture and an arrow are one part of the button (the label is the
    other) and open every chip's game, ticked or not (board card, 2026-12-09: it listed only the ticked ones), one
    per line with the rules its room starts with (`roomRulesName`). The pick is
    kept (`HOME_ROOM_GAME`) until the ticks change (a tick clears it, so the room follows the ticks again); without
    one, the ticked plugin game the client plays, the first one, else a machine game (a lobby). The ruleset chip
    beside it shows the picked game's rules (it was hidden with several ticked); none for a machine game.
  - Several ticked: each Play row covers the ticked games that have that search (their pictures beside it);
    the rooms list shows every ticked game's rooms.
  - The rooms list hides no game (board card, 2026-12-09: the ticks used to filter it). The ticked games' rooms come
    first; under a line, the rooms of every other chip's game. A machine game no chip has (Brawl Minus, Brawl's own
    disc, a game the player added) has its lobbies on the Games page only, never on Home (board card, 2026-12-09).
    Every room has its game's picture, the player's own too, with one game ticked as with several (board card,
    2026-12-09). No line when the ticked games have no rooms. The player's own room is first wherever it is. Each
    part keeps `room_order.ts`'s order.
  - Create room on the Games page asks first when the game is a plugin game with a chip (`onMainPage`; the player's own
    copy of one too), since the main page's rooms of it are faster (`main_page_dialog.tsx`, board card, 2026-12-29). Yes
    creates the lobby; "Don't show this again" is kept on this computer (`OTHER_GAMES_MAIN_PAGE_DIALOG_HIDDEN`). Never
    for a machine game, nor for the lobby Home's own Create room asks for.
- **The "+" chip** is gone (2026-12-13). It sat at the row's left edge and opened the Games page (2026-12-08; before
  that, round 3, a panel of the library with stars that added or removed chips). The Games page is now Customize's
  "Games" button (§1.1), and the sidebar's.

## 1.1 One line, "+N more" and Customize (board card, 2026-12-12/13)

The row wrapped once there were more games than five (mockups run/design/chip-scaling: `wrap.png`; rounds A/B/C,
then her round 2, d1-d9). Her calls: some games are always featured by default, with their names (pictures alone say
too little); "+N more" stays; the "+" goes; "+N more" opens Customize, with the order and the boxes; she sets the
featured list, and it changes without a launcher release; Combo Mode and Brawl Minus before R+; while the games
fit, nothing changes.

- **The catalog sets the list** (`catalog.json` `home`: `{ "featured": [ids], "more": [ids] }`, `parseCatalogHome`;
  `games.py home --store <dir> --featured pplus,vbrawl,... --more ...`). `featured` are on every player's line by
  default, in that order; `more` have a chip but start in "+N more". Ids are catalog game ids, and `pplus` for
  Project+ (first when not named). A catalog without `home` (an older one, or none read yet): the launcher's own
  `HOME_DEFAULT`, every chip game featured in `CHIP_GAMES`' order. Home reads the catalog again every 5 minutes while
  it is open (`HOME_CATALOG_REFRESH_MS`; the file is served `no-cache`), so a change reaches running launchers.
  Published to the staging store 2026-12-13: featured Project+, Brawl, REX, Cobalt X, Combo Mode, R+; more none.
- **The line** (`lineChips`) is the featured chips, plus the ones the player put on it, less the ones they took off
  (`HOME_GAMES_ON` / `HOME_GAMES_OFF`, against the catalog's default, so a change of the catalog still reaches a
  player who never touched that game), plus every ticked chip they did not take off. In the player's dragged order
  (`HOME_GAMES_ORDER`), else the catalog's.
- **One line, never wrapped** (`game_chips_view.tsx`). The chips are measured at full size, hidden, with each look of
  "+N more"; what does not fit goes into "+N more", unticked chips first, from the end, then ticked ones. At the default window (1264 px, both side columns open) five named chips fit beside "+1 more", so R+, last,
  is in it; at 1400 px all six fit.
- **"+N more"** is at the line's end: the hidden games' pictures stacked (three at most) and "+{0} more" (the codes
  list's words). N counts the chips that did not fit and the games off the line. With nothing hidden it is
  Customize's icon alone (tooltip "Customize"). It is tinted with the accent while a game in it is ticked (those
  pictures first), and filled as a ticked chip while every one is. A dot on it while a game in it is new: not yet shown in Customize on
  this computer (`HOME_GAMES_SEEN`; a computer that never opened it starts with the chips it has, so only games the
  catalog adds later are new).
- **Project+'s chip has two parts** (2026-12-29): the chip, a thin line, and a frame meter icon (tooltip "Frame data") that opens the P+
  Dojo page (`pages/dojo`, `/main/dojo`, no sidebar entry): pplus-dojo.pages.dev, a player's own frame data site, in
  a frame. The pill is one chip to the line (dragged and measured whole). The frame is sandboxed to scripts, forms, its
  own storage and links; links open in the player's browser, http(s) and mail addresses only (`Host::open_link`). It
  has none of the launcher's bridge: Tauri refuses its calls by address, and `ppo-sync` answers only addresses with a
  key that the launcher's own page is given (`protocols.rs` `sync_key`). The site may forbid being framed at any time
  (`frame-ancestors`); then the page is empty and "Open in your browser" still works.
- **Customize** (`customize_panel.tsx`, a popover under "+N more"): title "Customize"; a search past 10 games; "All";
  the line's games, in its order, dragged into another (the whole row; `useChipDrag` with axis "y");
  a line; the other games by who plays them now. A row's box is its chip's tick (since 2026-12-29, board card 2724:
  the box put the game on the line, so a game with no room there could not be ticked, nor every game at once): a click
  or Space ticks or unticks the game, and the one ticked game's box is locked (Home always has one ticked). "All" ticks
  every game whose files are here (it never downloads one), or, when they all are ticked, leaves the first alone. The
  eye at a row's end (tooltip "Hide" / "Show") puts the game on the line or takes it off, its tick kept. A game not
  here has a download button (it downloads at once and ticks its chip; the row's click asks "Download?" first), then its percent or the wait's hourglass; a new one "New" (the Leaderboard's word). The foot: Reset to default (clears
  on/off and the order) and Games (the Games page).
  While it is open it stays where it opened and its rows keep their places: a box or an eye clicked changes only
  itself (the line behind it changes at once), and the next opening puts each row in its group. Dragging moves the
  line's rows among themselves; a row taken off the line since opening keeps its place.
- **Gone:** the "+" and the fold arrow (`HOME_GAMES_FOLDED`, pictures only on one line, 2026-12-08), which only
  existed because the row wrapped.
- **Words:** all existing ("Customize", "Search", "Reset to default", "Games", "+{0} more", "New", "All", "Hide", "Show", "Download?"); none new.

## 2. One plugin for every build

`PPOnline.rel` is built once with every switch of `variant.h` on (card 1267 measured: P+ big costumes still
load online, Cobalt/REX/vBrawl V4 sets in sync). The games table's `plugin`, the launcher's and harness's
variant files and the "wrong plugin" lock are gone. A build that does not meet the plugin's contract (no
Syringe, no P+ codes) is a machine game.

## 3. Capabilities per game

| | Project+ | Cobalt X 1.34, REX 0½ HF1, REX Raturdays TE 1.2.0, P+ Ex 1.8, vBrawl V4 | machine games |
|---|---|---|---|
| Unranked | yes | yes | no: rooms only |
| Ranked + leaderboard | yes | yes (each game its own ladder); REX Raturdays off, see below | no |
| 2v2 queue | yes | yes | no |
| Direct (connect code) | yes | yes | no |
| Rooms | P+ rooms | its rooms | lobbies |
| Replays | yes | yes | no |
| Spectate | yes | yes (the viewer plays it on that game's card) | rooms' watch |
| Potato mode, Project Punch | yes | no | no |
| EmissaryRecomp | yes | card 1285 | no |

Every mode a mod plays is its games-table entry's `modes`, a switch per mode, so every mod can play every mode;
all are on today. Home's Play rows with games ticked (board card, 2026-12-08; mockups run/design/player-count):
Unranked and Ranked show Project+'s ETA whenever P+ is ticked (a launcher search of several games plays the first
that finds someone, which is nearly always P+), and none without it; after it, each ticked game's picture, every game
but P+ with a badge of its players in that mode (searching and in a match, mm's `byGame`; none at 0). Pictures only
in a row of two or more games: P+ alone has its ETA, as before the chips, and another game alone has the number its
badge says (searching and in a match) in place of the ETA, "X in game" (board cards, 2026-12-09). 2v2 always has its
count: "X in queue · Y in game", P+'s (its own, `byGame.pplus`) while it is ticked or a lone game's, else every
ticked game's players together, "X in game". The ETA is P+'s searches alone
(`queue_searches.game`, migration 0060); `pp-admin stats --game` shows another game's.

**REX Raturdays TE 1.2.0**: its own entry (`rex-raturdays-1.2.0`, folder `rex_` as REX, its own keys: the catalog's "REX Rauncher (Brawl
Online).elf" and REX's offline launcher), so it is its own game, ladder and queue beside REX. Its stage select holds
20 stages (PPOM BUILD, read from the running game; names from its own `Source/Project+/StageTable.asm` and
`pf/stage/stageslot`, card 1297): Battlefield 0x01, No Destination 0x02 (its Final Destination), Q*bert 0x07, Lumine
Hall 0x0C, Brinstar 0x1F, Green Hill Zone 0x23, Yoshi's Story 0x2A, Dream Land 0x2D, Pokémon Stadium 2 0x2E, Metal
Cavern 0x79 and ten more (Malt Shop, Dive to the Heart, Hammer Express, REX, Rival Arena, Ratura, High Charity, Fancy
Ruins, Golden Temple, Kanto Tour). Its numbers are not REX's: REX's 0x07 Fountain of Dreams and 0x0C Frigate Husk are
Q*bert and Lumine Hall there (the first lists, from `documentation/StageList.txt`, took them for REX's). It has no
Luigi's Mansion, Temple, Smashville, Frigate or Fountain. Its lists (Sarah's Ranked list, 2026-12-07; until then P+'s
legal stages by name with Ranked off): starters Battlefield 0x01, REX 0x5E, Malt Shop 0x4D, Lumine Hall 0x0C, Pokémon
Stadium 2 0x2E; counterpicks Green Hill Zone 0x23, Dive to the Heart 0x4F, High Charity 0x75, Fancy Ruins 0x76.
Ranked, 2v2 and a room's default's lists are those nine. The casual list (Unranked, Direct and a room's default's
single games' random stages, as P+'s Unranked plays more than its Ranked) adds Ratura 0x72, Q*bert 0x07, Dream Land 0x2D, Yoshi's
Story 0x2A, Golden Temple 0x77 and Metal Cavern 0x79. REX's own stage select has no hazard switch, and REX plays every
stage with hazards on (`Source/Netplay/Net-StageFiles.asm`, `muSelectStageTask::dispPreview`: "Hazard Switch removed,
default = hazards on"); its stages do not read the hazard bit either (REX's Fountain of Dreams' platforms move with it
set, 2026-12-08), so REX and Raturdays have no hazard switch online either (games.json `layout.hazards` 1, pplus-mods.md
section 3): hazards on everywhere, in every mode. Tested before the lists changed: build profile passes; a Direct set
plays in sync (7,298 and 518 confirmed frames, 0 mismatches); its Final Destination has no alternate stage, so the
set test's alternate check and the tests' own Smashville list do not apply to it. Its card has no Training Room
stage files (only the params), so the online card's copy plays the waiting room on Hammer Express (pplus-mods.md, "The
waiting room's stage").

**vBrawl V4's stages** (card 1297): vanilla Brawl's, in vanilla's slots (its `pf/stage/switch/SwitchFF.rss`: 41
stages on three pages; names from `pf/stage/stageslot/<kind>.asl`). P+ put its own stages in vanilla slots, so P+'s
lists are other stages there: 0x09 is Pirate Ship, 0x05 Mushroomy Kingdom, 0x07 75m, 0x1F Mario Bros., 0x2E Pokémon
Stadium 1 (0x14 is Stadium 2). Its lists are vanilla's competitive ones: Ranked starters Battlefield, Final
Destination, Smashville, Yoshi's Island, Lylat Cruise; counterpicks Delfino Plaza, Frigate Orpheon, Pokémon Stadium 1;
2v2 and a room's default lists those eight (2027-01-01); Unranked those, Halberd and Castle Siege, the casual
list, which Direct and a room's default's single games draw their random stages from too. Pokémon Stadium 2 is in none.
vBrawl's card has no stage
modules of its own (only `lavaGameTweaks.rel`), so its stages are the disc's and P+'s hazard bit does nothing there
(Lylat Cruise tilts with it set, 2026-12-08): hazards play as in vanilla, with no switch online (games.json
`layout.hazards` 1). Ranked is off on P+ Ex until it is played there; vBrawl's is on since
2026-12-08 (board card: its Ranked set played in the harness with 8a1f30f77's stage select cards).

**vBrawl's releases** (2026-12-07, from card 1294): vBrawl has its own repo,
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

The design (rounds 2-3): a popup once (first install, and everyone once after the update)
"How do you want to play?" with "Lowest input delay possible" (checked, "Recommended") and "Match offline
always", "You can change this later in Settings > Game", "Ok". Settings > Game > Input Delay gets the two
buttons "Lowest Input Delay Possible" / "Match Offline" over today's Automatic/Fixed slider; a button moves
the slider, a slider moved by hand lights neither. Since the Settings review (2026-12-11) both say "Lowest
recommended delay" / "Lowest Recommended Delay": the slider's Aggressive is lower than it.

**Match Offline is its own setting** (2026-12-10): stored as -4 (`INPUT_DELAY_MATCH_OFFLINE`), never sent to a game;
the launcher gives the game its frames (`inputDelayForGame`). 2 frames, but 1 in EmissaryRecomp when its Config.toml
interpolates (`[video] frame_interpolation_fps` above 0 and `frame_interpolation_mode = "interpolate"`): Interpolate
shows each frame a frame late, so Match Offline there already has a frame of it. Dolphin.ini gets Dolphin's frames at
every start; `_launchEmissary` writes the recomp's once the recomp is the one starting, and a change in Settings while
a game runs takes the running one's (`inputDelayForRunningGame`). The Config.toml is read then, so Interpolate
switched on in the game's own menu counts from the next start or the next change. The tile, the value, the slider and
the offline frames always show Match Offline as 2 frames, the delay it feels like, also where the recomp gets 1
(2026-12-10); letting the slider go at 2 keeps Match Offline, other frames are Fixed. The offline delay follows the same frames (no extra frame offline either: Interpolate delays offline too). A 2
stored before this became Match Offline once (`matchOfflineSplit`), since Settings showed a 2 as Match Offline.

**The offline input delay** (card 1295): practice offline feels like the player's online games. A choice, on by
default, shown where every player sees it. Offline play (the menus, Training, Subspace, Versus, Project Punch, Other
Games' Play offline) gets a delay on this PC's controllers that makes it feel like the player's online games; never
while anything online runs (docs/rooms-protocol.md §5, `offlineDelay`).

- Settings > Game > Input Delay: under the slider, a row "Offline" with a "Match Online" switch (the mirror of the
  Match Offline button; on by default) and, while on, the frames offline plays like, on the slider's own scale.
  "How do you want to play?" gets a "Same delay offline" box under its two answers, checked (the same setting).
- The frames (common/input_delay.ts): a Fixed delay's own; on Automatic, the delay the last online game played
  (game-status.json `inputDelay.current`, kept as `lastOnlineInputDelay`), else the profile's usual at a low ping
  (Aggressive and Normal 1, Smooth 2). Dolphin adds a frame less than that (`OFFLINE_FEELS_LIKE_FRAMES`): offline,
  Brawl's pad thread reads the controller a field before the frame uses it (17.5 ms), as an online game at 1 frame
  does with the host decode (17.6-17.9 ms). So Match Offline (Fixed 2) plays offline 1 frame slower than before,
  and a player on Automatic at a low ping plays offline as before.
- Tested: Dolphin gtests (InputDelayLine.*, HostPadReadTest.TheOfflineDelayIsOffWhileANetworkSessionRuns), and
  harness/tests/test_offline_input_delay.py on an offline P+ boot: the game sees a stick push exactly 3 frames later
  with `offlineDelay` 3 and as before with 0. Not tested: Wii Remotes, Other Games, Project Punch's card, the
  recomp (its GameCube reads go through the same `ReadHostPad`, so a recomp with this core should have it).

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
| vBrawl V4 | games.json `vbrawl-v4` (Ranked since 2026-12-08, Direct, Unranked, rooms, 2v2); vanilla stage lists from its own stage select; 3 stocks / 8 min (vanilla's competitive rules and vBrawl's own defaults); release 0.0.7 from vBrawl's own repo (below) |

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

The player waits in the launcher and is brought into the first game whose search succeeds; one game queued,
or a search from the in-game UI, works as before. Unranked lands on that game's CSS, to lock in there.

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
  mode's character select (the `queue` hand-off with `paired: true`, started first if closed): the player picks a
  character there and searches, as Ranked's character select already does; Ranked's search starts by itself once a
  character is placed. That search waits on the character select, not in the waiting room (board card, 2026-12-08:
  on Cobalt the player picked, went to training, and was sent straight back to the character select to pick again).
  mm reads the pairs of the last 180 s every second and holds
  the two for each other for what is left of the 180 s (`engine.rs` `reserved`): in that mode and game they are
  paired with each other first and with nobody else meanwhile; in another mode or game the hold keeps nobody from
  anyone. The pair plays by the queue's rules but the rating band: region and ping limit (with their widening), the
  rematch hold, and in Ranked the kept-apart pairs (#226). Two who can never play in the hold (netcode, kept apart,
  could not connect, a ping above the highest limit, a rematch hold longer than the hold has left) are let go.
- **A player already in the queue** (board card, 2026-12-08): a launcher search also meets a player waiting in mm's
  Unranked or Ranked queue in one of its games (a search of one game, or one from the game's menus). mm's status lists
  each waiting ticket's `game` and whether mm `held` it for a launcher search already; every second, after pairing the
  launcher searches with each other, accounts pairs each one left (oldest first) with such a player of its mode: in
  Ranked the closest rating within mm's band (widened by the longer of the two waits), else the one waiting longest;
  never a 2v2 party or a held player, nor one paired in the last 5 s (`LENT_FOR`, before mm's status shows the hold).
  The pair goes into `search_pairs` the same way, so mm holds the waiting player for the launcher's; only the launcher's
  player gets `search-found` (the other is in that game's queue already; a `search-found` to a launcher not searching
  would end the pair). Until then the two queues never met: two staging launchers, one searching Cobalt alone in the
  game and one searching Project+ and Cobalt from the launcher, waited side by side. Tested: accounts
  `a_launcher_search_meets_a_player_waiting_in_mms_queue`, `a_waiting_player_is_met_within_the_band_after_the_longer_wait`;
  mm `a_waiting_player_held_for_a_launcher_search_is_listed_and_met`; e2e
  `a_launcher_search_meets_a_player_waiting_in_the_queue`.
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
- **Training while it runs**: lost, as the player waits in the launcher. A prototype of one Dolphin switching to the
  matched build from a state in ~50-120 ms, so the player could train in one game meanwhile: `game-switch.md`.

## 6.1 Chips that download their game (board card, 2026-12-08)

Sarah's review of the chips on staging found games that looked stuck, names that did not fit, and colours that
changed under her. What the chips do now:

- **A game not on this computer** (a catalog game not installed, gone, or an older release) is grey with a download
  mark, in the chip row and in the "+" panel (there with its download size). Its first click shows "Download?" (her
  wording) in its place; the second downloads it, stars it and ticks it. In the panel the star stays a click of its
  own, so a game can be starred without downloading it. A download that is cancelled or fails unticks the chip it
  ticked, and a click on a ticked chip whose game is not here unticks it while another is ticked (bug report #1142).
- **While it downloads**, its chip fills from the left in its colour (ticked: the colour over a 40% tint; unticked: a
  tint over the chip's grey) with the percent; one waiting for another game's download pulses with an hourglass. Main
  runs one download at a time and now says which wait (`GamesState.queued`).
- **No queue for a game that is not here:** a Play row whose ticked games are all still to download is disabled
  (rows with another game that is here play that one), and Launch is disabled while the one ticked game is.
- **Ticked chips are always filled:** with the game's colour, else the accent (Brawl, a REX the player added). The
  replay and Leaderboard chips share the rule.
- **Fold arrow** at the row's right end, there only when the chips take more than one line: folded, the row is one
  line of the chips' pictures (names in tooltips); a row that fits one line is unchanged. Kept on this computer
  (`HOME_GAMES_FOLDED`).
- **The launcher's colour no longer follows the game.** `themeColor` is the chips' colour only; the launcher is PM's
  blue unless the player picks a colour in Settings.
- **Names:** REX Raturdays' `onlineName` is "Raturdays Online". The sidebar's download button names any game's
  download by the catalog's short name, on one line with an ellipsis.
- **The sidebar logo always says "Brawl Online"** (board card, 2026-12-08). It showed the switched-to game's
  `onlineName` ("Cobalt Online", "Raturdays Online"), set smaller or on two lines to fit (`logo_fit.ts`, removed);
  the per-game label was dropped, so the logo is the product name again, as before the switcher.

Fixed with it:
- **Joining another game's room started Project+:** `usePlay` read the game from its last render, and a room join
  switches the game and plays at once. It reads `useOnlineGameStore` when called.
- **"Stuck" downloads:** a download queued behind another showed nothing (the sidebar only showed the switched-to
  game's job); now the sidebar shows the running one and the chip shows the wait. A download's last progress step
  could be dropped by the 200 ms throttle and "done" was sent only after the new card was hashed, so the page sat at
  99%: the last step of a phase is always sent, and done is sent before the hashing.
- **Staging served Raturdays 1.1.1** while games.json plays 1.2.0 BETA, so Raturdays could not start online on staging:
  the staging store (`E:\brawl-online-testing\play-anything\store`) now has 1.2.0 BETA (hard links of the
  official-links store's copy; the old catalog is `catalog.before-raturdays-120.json` beside it).
- EmissaryRecomp's version under Launch was covered by the chips' negative top margin.

## 7. Open

- Spectating a plugin game other than P+: the spectator's Dolphin must run that build.
- What "Match offline" matches (our Dolphin offline, the official P+ Dolphin, console).
- The offline delay's frame less (`OFFLINE_FEELS_LIKE_FRAMES`) is P+'s in our Dolphin. In a machine game a delay of
  N online may feel like offline + N (see below), so offline there may play a frame faster than online; not measured.
- Match Offline in machine games: plugin games (P+, Cobalt, REX, P+ Ex, vBrawl) play through the plugin's own
  frame pipeline, so Fixed 2 means there what it means in P+. Machine games are whole-machine rollback; since the
  relatch (`project-machine-relatch`, 34d9e6e08) a frame's pads reach the game in that frame, so a delay of N there is
  no longer N+1. Whether Fixed 2 matches offline in a machine game was not measured; the button sets Fixed 2 for
  every game until it is.
