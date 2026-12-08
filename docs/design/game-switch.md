# Game switch: training while a search of several games runs

_2026-12-08, prototype. A launcher search of several games (every-game.md §6) waits in the launcher, so the player
loses Online Training while it runs: the game a match is found in is not known until then, and a Dolphin running
another build refuses the hand-off ("Close Project+ first"). This prototype answers whether one Dolphin can become
another Brawl build fast enough (under half a second) to train in one game and play the match in another._

## 1. The idea

Every Brawl build we play online (Project+, Cobalt, REX, vBrawl...) is the same disc, RSBE01, with another SD card
and for some another launcher `.dol`. Once a build runs, its launcher, codes, plugin and loaded files are all in the
machine's memory. So a state saved at a build's character select, loaded into a Dolphin running Project+ with that
build's card put in the slot, *is* that build: no boot, no new window, no second process.

Flow this would give (not built, §4):

1. A search of several games starts. The player trains in a "home" game (the one open, else Project+) in its Online
   Training room, as with a search of one game.
2. In the background, a hidden Dolphin (no video, muted, no controller) boots each other game of the search to its
   character select and saves a state there ("snapshot"). A snapshot is kept until Dolphin, the build or the player's
   save or settings change.
3. Found in the home game: the hand-off as today. Found in another: the open Dolphin switches to it from its snapshot
   (with a fade) and goes to that mode's character select.

## 2. What was measured

All on Sarah's PC, harness DolphinNoGUI built from main with the prototype (`dolphin/build/gameswitch`), Project+
3.2 from the harness template, Cobalt X 1.34 (the staging shared copy's card and `Cobalt Launcher.dol`).

| What | Result |
|---|---|
| Boot, disc running to the character select (P+, offline codes, boot fast-forward) | 0.9-1.7 s |
| Plain savestate load at the CSS (52 MB state, Dolphin's `load_state`) | 85-150 ms |
| `switch_game` P+ -> Cobalt and back, state read from the file | 104-121 ms (read 40-51, undo 25-48, load 25-33) |
| `switch_game` with the state prepared in memory | 48-82 ms (one first switch 118-147) |
| Plugin found again and the new build's key named, after a switch | 21-32 ms |
| Snapshot maker: hidden Dolphin, Cobalt with our plugin, launch to state saved | 19.7 s at full speed, 5.9 s unthrottled (the online codes wait on the ONLINE page for ~12 s) |
| A state made with Null video and dual core, switched into a D3D11 Dolphin | loads, plays a match (121 ms) |

**It is the same machine.** The same input tape (two tokens placed, START, a stage, ~5 s of a match) run from the same
Cobalt state in a Dolphin that booted Cobalt and in a Project+ Dolphin that switched to Cobalt: compared per 4 KiB
chunk of MEM1 and MEM2 after each step, single core. Without the plugin the two differ only in one or two chunks
(0x804de000, 0x805b4000) that differ the same way between two runs on the same machine. With the plugin (online
codes), runs differ in ~90-150 chunks between any two runs (Dolphin's host-side writes), and the switched runs have
no chunk of their own (`harness/tools/game_switch.py`: PASS). Dual core is not usable for this comparison: two runs on
one machine already differ in ~120 chunks.

**Why a switch needs more than a state load.** Dolphin keeps what it knows of the running build outside the machine:
the build's key for mm (`GameBuild`: boot file, card folder, codeset hashes, resolved once per boot), GameBridge's
plugin block (P+ and Cobalt put it at the same address, 0x9371ad40, so the block never looks "gone"), and the card's
Special Versus assets (built once per process). After a plain `load_state` of Cobalt, Dolphin still named Project+'s
key, so mm would have been told the wrong game. `switch_game` forgets all three after the load, as a boot does; Rooms
already connects again when the key changes (Rooms.cpp, "the game is now ...").

## 3. What the prototype is

- `Online/GameSwitch.{h,cpp}` (Dolphin): `Prepare(state)` reads and decompresses a state into memory (checked as a
  load checks it: this game, this Dolphin's state version); `Switch(card, state, boot)` refuses during netplay, a
  whole-machine session or a gameplay session, puts the card in (the current-run config layer, over the launcher's
  `-C`; the SD slot opens it as the state loads), keeps the running machine in memory, loads the state, and forgets
  the old build (`GameBuild::OnBoot`, `GameBridge::OnGameSwitched`, `SpecialAssets::Reset`). A state that does not
  load puts the card and the machine back.
- `State::ReadFile` (the file read of `LoadAs`, exposed for Prepare).
- Harness: `game_switch_prepare`, `switch_game`; `game_bridge_status` names the `build`.
- `harness/tools/game_switch.py`: the check above, for any mod card + boot file.

Nothing calls it outside the harness: the launcher, the plugin and the Qt Dolphin are unchanged.

## 4. Design (decided 2026-12-08)

### 4.1 What the player sees

1. Several games are ticked; the game picked in Play's Launch menu is the training game (the menu's footnote says
   so). Play unranked / Play ranked opens Dolphin on the training game's Unranked or Ranked character select, or
   switches the open Dolphin to it first. On that character select the rating box reads WAITING / ROOM on two lines
   (each game has its own rating) and the header names the mode and the games.
2. START: the Online Training room, its banner naming the mode and the games. The launcher's queue box mirrors the
   game's search (mode, time, games); holding START cancels it in every game, as does the launcher's cancel.
3. Found in the training game: the match starts as today, with the character trained with (Ranked's game 1
   character step still lets the player change it).
4. Found in another game: a short fade to black, that game's name card fades in, the switch (~0.1 s), the card fades
   out onto that game's character select with the opponent named and the cursor on the same character if that game
   has it (else nothing picked). Never locked in for the player: Unranked locks in with START, Ranked has game 1's
   character step. A partner already in that game waits in their training room until then.
5. Afterwards the player stays in that game: Unranked, 2v2 and rooms at once, Ranked after its set.
6. No snapshot of that game (after an update, before the maker ran): a loading card while Dolphin boots that game;
   mm holds the opponent meanwhile.

### 4.2 Server: one search over several games (mm)

- The ticket names the other games (`search.games`, mm's keys); the running game is the first. Each is checked as
  the running one is (known, plays the mode); one that is not is left out, not refused.
- Two tickets pair when their games meet, by the queue's usual rules. The game played: the training game of both
  if they share it; else one player's training game that the other searches (the older ticket's first); else the
  first game of the older ticket's list the other searches. Ranked compares ratings on that game's ladder
  (`MmUser::ranked_standing`); Unranked's hidden rating as now.
- Both in that game: the match, as now. Otherwise the ticket of each player not in it ends with a new answer,
  `play-in` (game, mode, opponent), and the two are held for each other in that game (mm's `reserved`, as a
  launcher search pair: 180 s); a player already in it keeps waiting. The switched player's search there pairs them.
- The launcher-side search of several games (accounts' SearchBook, every-game.md §6) is replaced by this one.
- **Built in mm (2026-12-08):** `create-ticket` `search.games` (keys; at most 8; unknown, other-mode and own games
  left out), `get-ticket-resp` `playIn {game, name, opponentName, opponentCode}` (`game` = the key the ticket named).
  The hold is mm's `reserved` with its own negative pair ids (accounts' are `search_pairs.id`, from 1). A ticket
  that ends with `playIn` records no `queue_searches` row (the search goes on in that game). The held player's
  ticket in that game skips the per-account ticket limit (one every 2 s): it comes seconds after the one before.
  Tests: mm `a_search_of_several_games_*`, `a_ranked_search_of_several_games_pairs_by_the_ratings_of_the_game_it_plays`.

### 4.3 Dolphin

- The search carries its games: the launcher's `queue` hand-off names them, and the in-game search takes the
  session's list (4.6).
- `play-in`: the switch (Online/GameSwitch) from the launcher's snapshot of that game (a file of game key -> card,
  boot file, snapshot), with the fade and name card, then that game's character select as a paired search
  (QUEUE_PAIRED) with the character placed. Qt Dolphin and NoGUI; the window title and Discord activity follow.
- No snapshot: the loading card and a boot of that game in the open window.
- **Built (2026-12-08, Dolphin and the shared core; tested with two Dolphins and mm):**
  - Snapshots are made by the player's own Dolphin, not a separate maker (the release has no DolphinNoGUI): the
    first time a build sits idle at its menus for 2 s outside any session (GameBridge -> Engine::AtMenus ->
    Online/GameSwitch AtMenus), State::SaveAs into `<User>/Online/game-switch/<key>.sav`, with `<key>.json`:
    the fingerprint (Dolphin's revision, the key, the SD card's size and time, the Brawl save's newest time) and
    the launcher-Play counter of then (`directSeq`). A build never run in this Dolphin has none: the fallback.
  - `playIn` (Matchmaking): the list's entry for that key (its card and boot file) -> Engine::SwitchGame ->
    GameSwitch::SwitchToKept: the card fades in (150 ms), the switch, the counter put back before the new game's
    first frame (else the game in the snapshot took the last Play, unpaired, and built its CSS before the
    paired one came), then Rooms::QueueSelf: the paired Play of the mode, the character of the last lock-in
    (GameBridge::LastLockKind) in LOCAL.directNumber's high byte. The plugin places that character where this
    build's roster has it (by character kind, the slots differ between builds; none if it has not).
  - The card (OnScreenUI): black over the picture with the game's name, held until Rooms sees the online CSS (at
    most 4 s after the switch), faded out over 300 ms. Harness screenshots do not show Dolphin's on-screen layer.
  - No snapshot or no card/boot in the list: game-status.json `switchTo` {game, name, mode, at} for the launcher
    to start that build with the paired Play, and the search ends with "Opponent found in <game>." / "Starting
    it..." (new strings, for review).
  - game-status.json `search` {mode, games, startedAt} while an Unranked / Ranked search runs, for the launcher's
    queue box.
  - Test: harness/tests/test_search_games.py test_a_match_in_another_game_switches_to_it (PPHARNESS_SG_COBALT, a
    Cobalt card with this plugin; PPHARNESS_SG_COBALT_BOOT): A runs Cobalt once (snapshot kept), then Project+ with
    the list Project+ and Cobalt; B searches Cobalt alone; A's search is paired in Cobalt, A switches in 139-175 ms,
    lands on Cobalt's Unranked CSS paired with its Fox placed, START, the match runs on both (nothing lost).

### 4.4 Launcher

- Play with several games: Dolphin on the training game, the hand-off naming the mode and the games.
- The snapshot maker, while the launcher sits idle and no game runs: a hidden DolphinNoGUI (no video, muted,
  unthrottled, low priority) per game; each snapshot kept with a fingerprint (Dolphin version, game release, the
  save and the settings that go into a state) and made again when it changes.
- The queue box mirrors game-status's search.
- **Built (2026-12-08):**
  - Play unranked / ranked with several plugin games ticked (every-game.md §6's row) no longer starts the
    launcher-side search: DolphinManager.prepareSearchGames sets up each game's card with the plugin (a mod's
    first copy can take a while), writes search-games.json (key, name, card, boot), and the Launch menu's game (else
    the first of them) goes to that mode's character select (the `queue` hand-off). A Play of one game, and Launch,
    clear the list.
  - The queue box already shows the game's own search (mm's status through the social stream), so the search of
    several games shows there as any search does (no game pictures yet).
  - `switchTo` (no snapshot of that game yet): SocialRoot asks once a second (gameSwitchRequest, the key read back to
    mm's id); a new one closes the game as for a Brawlback match (closeNetplayForSwitch) and starts that game with
    the paired Play. That game's Dolphin then keeps its snapshot at its menus for next time.
  - Not done: the snapshots made ahead while the launcher is idle (§4.4's first plan: the release has no
    DolphinNoGUI), the hand-off switching an open Dolphin of another game to the Launch menu's game (it still says
    "Close <game> first"), the games' pictures in the queue box.

### 4.5 Plugin

- WAITING / ROOM in the rating box; the mode and games in the header and the training room's banner; the
  character placed after a switch; the games toggle (4.6).

### 4.6 Which games a search from the game's own menus covers (decided 2026-12-08)

- Dolphin keeps the session's list: Play with several games sets it to those, a Launch of one game to that game
  only. Every later search in that Dolphin (search again, out to the menus and back, after a Ranked set) uses it: it
  never resets without the player seeing it.
- The Unranked / Ranked character select always shows it (the header), and one button switches between "this game
  only" and the list. Ticking games in the launcher while Dolphin is open changes the list.
- **Built (2026-12-08, game and Dolphin; the launcher does not write the file yet):**
  - `<User>/Online/search-games.json` `{version 1, games: [{key, name}], onlyThis}`: the launcher's list (core
    `Online/SearchGames`), read again at most once a second; the running game is always searched (matched by the
    key's folder), the others go into Unranked / Ranked tickets' `search.games` unless `onlyThis`.
  - PPOM `CMD_SEARCH_GAMES` (0xD4): the plugin asks once a second on the Unranked / Ranked character select (not a
    room's, a replay's or a paired search's); the answer is the count, `onlyThis`, this game's name and all names.
    A Dolphin before it answers "unsupported": nothing shows.
  - With more than one game: WAITING / ROOM in the own window (where Ranked shows the rating), the games line
    ("Ranked: Project+, Cobalt X, REX"; "Ranked: Project+ only") under Brawl's READY TO FIGHT banner, and the games
    button where a room's PUBLIC is (rules_button.cpp, a copy of ITEM: "3 GAMES" / "1 GAME"). A press sends
    SG_THIS_ONLY / SG_LIST, which Dolphin writes into the file at once; greyed while a search runs. Not on a CSS
    without Brawl's online art (REX's word buttons): no games button there yet.
  - `get-ticket-resp` `playIn` ends the search with "Opponent found in <game>" until the switch is built.
  - `g_gamesLook` (online_menu.cpp): WAITING / ROOM's scale and nudge, the line's place and scale, so tests can try
    looks without a build. Test: harness/tests/test_search_games.py (screenshots in
    run/artifacts/game-bridge/search-games/).

### 4.7 EmissaryRecomp

The same flow in the recomp, with its own switch from a snapshot (a board card of its own).

## 5. Open questions and risks

- **Saves and settings in a snapshot:** a snapshot holds the save the build read at its boot (rules, names, unlocks).
  It must be made again when the NAND save or the player's settings change, or the switched game plays old ones.
- **Mods with a different NAND** (a build's own save store, Other Games): not this path; the online Dolphin's builds
  share the netplay User folder's NAND. The switch does not change the NAND root.
- **Builds with Dolphin-side codes** (SD-only mods' CardCodes) are not online plugin games today; they would need the
  code list switched too.
- **Settings that are part of a state** (MMU, CPU core) must be the same in the maker and the player's Dolphin.
- The undo path (a payload that fails mid-load) was not hit by the test; a file that is not a state is refused before
  anything changes.
- Not tried: the Qt Dolphin.exe, macOS and Linux, REX and vBrawl (own launchers), a switch from inside the Online
  Training room, two players switching and then playing each other online.
