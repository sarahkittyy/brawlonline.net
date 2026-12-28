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
   switches the open Dolphin to it first. On that character select the rating box reads RANKED (or UNRANKED) at the
   rating's size (each game has its own rating; WAITING / ROOM, then RANKED / QUEUE, until board card 2026-12-09) and
   the header names the mode and the games.
2. START: the Online Training room, its banner naming the mode and the games. The launcher's queue box mirrors the
   game's search (mode, time, games); holding START cancels it in every game, as does the launcher's cancel.
3. Found in the training game: the match starts as today, with the character trained with (Ranked's game 1
   character step still lets the player change it).
4. Found in another game: that game's banner swipes in (§4.8), the switch as it stops, the picture on it slams
   with the game's confirm sound as the new game runs, and once its character select is up the banner swipes out onto that game's character select with the opponent named and the cursor on the same character if that game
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
  That ticket also keeps its search's start (`Reserved::since`, taken once), so the waits the pair had served are
  not served again: two who had just played each other were paired in another game after the 60 s rematch hold,
  then held a second 60 s from the switched ticket's arrival (staging, 2026-12-08: a Mac in Project+ searching
  Project+ and vBrawl, a PC in vBrawl; the window was closed while they waited).
  Tests: mm `a_search_of_several_games_*`, `a_ranked_search_of_several_games_pairs_by_the_ratings_of_the_game_it_plays`,
  `a_rematch_found_in_another_game_is_made_after_the_switch`.
- **A hold keeps a player from others only while the partner is on the way (2026-12-08).** The 180 s hold had kept
  the waiting player from everyone, whatever became of the partner: a game that crashed or closed during its
  switch, a player who cancelled, or one who never searched held the other up for the rest of the 180 s. mm now
  keeps a held player from others only while the partner is searching that game, or has a running game (its
  online connection's last `game-alive` within 5 s, `HOLD_ALIVE`) that has not searched since the pair, for at
  most 20 s (`HOLD_ARRIVAL`) after the pair or after that game came online, the later. So a partner's game that
  closes frees the player at once, one that stops running silently within 5 s, a cancelled search at once, and
  a live game that never searches after 20 s. Between games (the launcher restarting one) mm sees no partner, so
  nobody is held up then either. The hold stays a preference until its end: both searching, they pair with each
  other first. A switched player whose partner left searches as anyone does (its character select, no waiting
  room). The same rule covers the launcher search's pairs (accounts' `search_pairs`, every-game.md §6), whose
  partner's game starts after the pair. Tests: mm `a_held_player_*`,
  `a_launcher_search_pair_whose_partner_has_no_game_holds_nobody_up`, the `a_launcher_search_*` tests (their
  partner's game now runs).

### 4.3 Dolphin

- The search carries its games: the launcher's `queue` hand-off names them, and the in-game search takes the
  session's list (4.6).
- `play-in`: the switch (Online/GameSwitch) from the launcher's snapshot of that game (a file of game key -> card,
  boot file, snapshot), with the fade and name card, then that game's character select as a paired search
  (QUEUE_PAIRED) with the character placed. Qt Dolphin and NoGUI; the window title and Discord activity follow.
- No snapshot: the loading card and a boot of that game in the open window.
- **Built (2026-12-08, Dolphin and the shared core; tested with two Dolphins and mm):**
  - Snapshots are made by the player's own Dolphin, not a separate maker (the release has no DolphinNoGUI): the first
    time a build sits idle at its menus for 2 s outside any session (GameBridge -> Engine::AtMenus ->
    Online/GameSwitch AtMenus), State::SaveAs into `<User>/Online/game-switch/<engine>/<key>.sav`, with `<key>.json`:
    the fingerprint (the engine and its version, the key, the SD card's size and time, the Brawl save as a snapshot
    holds it: below) and the launcher-Play counter of then (`directSeq`). A build never run in this Dolphin has none:
    the fallback. Where they go, whether one is current, the counter and the card are the shared core's
    (Online/GameSwitchKept), so the recomp keeps its own the same way (4.7).
  - `playIn` (Matchmaking): the search ends first (the game leaves its training room for its CSS, which the
    recomp's switch needs), then the list's entry for that key (its card and boot file) -> Engine::SwitchGame ->
    GameSwitch::SwitchToKept: the card fades in (150 ms), the switch, the counter put back before the new game's
    first frame (else the game in the snapshot took the last Play, unpaired, and built its CSS before the
    paired one came), then Rooms::QueueSelf: the paired Play of the mode, the character of the last lock-in
    (GameBridge::LastLockKind) in LOCAL.directNumber's high byte. The plugin places that character where this
    build's roster has it (by character kind, the slots differ between builds; none if it has not).
  - The card (core/ui OSD::DrawGameSwitchCard, drawn by Dolphin's OnScreenUI and the recomp's overlay): the game's
    banner (§4.8), held until Rooms sees the online CSS and 350 ms more (at most 4 s after the switch). Harness screenshots do not show Dolphin's on-screen layer.
  - No snapshot or no card/boot in the list: game-status.json `switchTo` {game, name, mode, at} for the launcher
    to start that build with the paired Play, and the search ends with "Opponent found in <game>." / "Starting
    it..." (new strings, for review).
  - game-status.json `search` {mode, games, startedAt} while an Unranked / Ranked search runs, for the launcher's
    queue box.
  - Test: harness/tests/test_search_games.py test_a_match_in_another_game_switches_to_it (PPHARNESS_SG_COBALT, a
    Cobalt card with this plugin; PPHARNESS_SG_COBALT_BOOT): A runs Cobalt once (snapshot kept), then Project+ with
    the list Project+ and Cobalt; B searches Cobalt alone; A's search is paired in Cobalt, A switches in 139-175 ms,
    lands on Cobalt's Unranked CSS paired with its Fox placed, START, the match runs on both (nothing lost).
- **No snapshot yet: the reboot in place (built 2026-12-08).** The game never closes for a switch. With no current
  snapshot of the matched build, Matchmaking asks Engine::RebootGame before the launcher (whose restart is now only
  for an engine that cannot do either). Dolphin's (Online/GameSwitch RebootInto): the card fades in and stays
  (GameSwitchKept::Rebooting: held until the new boot's online CSS, at most 60 s), the game stops, and once it has
  the build's card goes into the slot (the stop clears the current-run config layer, so not before) and its boot
  file boots through the frontend's handler in the same window (NoGUI: BootCore with its window; Qt:
  MainWindow::StartGame, the render widget kept as it is, fullscreen or not, and no batch-mode exit). The paired
  Play queued meanwhile (Rooms::QueueSelf, kept across the boot) takes the new game to the mode's CSS with the
  character placed. The boot runs unthrottled under the card (LoadFastForward keeps on while GameSwitchKept
  RebootHolding): 3.2 s from the boot to Cobalt's paired CSS (14.1 s at normal speed). Between the old game's stop
  and the new game's first frame Qt shows the card itself (a native label in the OSD font over the render widget);
  one frame at the new swapchain's start is black without the name (the flip-model swapchain covers child windows).
  Not on macOS: the label, a child of a paint-on-screen window, has no paint engine there and QMacStyle's painting
  crashed Dolphin in its first paint; the window keeps the old game's last frame, the card faded in, until the new
  game draws.
  The new build keeps its snapshot at its menus as usual, so the next switch to it is instant. Tests:
  test_a_match_in_a_game_with_no_snapshot_reboots_in_place (NoGUI: same process, Cobalt's paired CSS, the match on
  both); the harness command `reboot_game` (card, boot, key, name) runs RebootInto alone (Qt Dolphin: Cobalt named
  2.4 s after it, the window captured every 0.3 s shows the card throughout).

### 4.4 Launcher

- Play with several games: Dolphin on the training game, the hand-off naming the mode and the games.
- The snapshot maker, while the launcher sits idle and no game runs: a hidden DolphinNoGUI (no video, muted,
  unthrottled, low priority) per game; each snapshot kept with a fingerprint (Dolphin version, game release, the
  save and the settings that go into a state) and made again when it changes.
- Since bug report #747 (2026-12-15) a maker made ahead runs on two logical processors (Windows, Linux; priority only
  on macOS) and reads no controller: SDL's joystick drivers are off by environment in both engines and the Dolphin
  maker's own Dolphin.ini has no port on the adapter. A player saw the launcher at 89% CPU and their GameCube
  adapter's light flicker each time a dozen makers ran in a row. The log says why each snapshot was made
  ("the first one", "made again: Brawl save changed", ...; made-from.json beside made.json keeps each part hashed).
- Since bug report #769 (2026-12-16) no Dolphin maker runs while no Brawl disc image is set in Settings (or the set
  one is gone): the hidden Dolphin boots the game from that disc (its Dolphin.ini's DefaultISO), so without it it
  waited for a disc for the maker's whole 2 minutes and kept nothing, each time the fingerprint changed. Nothing is
  set up for one either (no card job). The disc is in the fingerprint, so setting one starts the makers' look again.
- The queue box mirrors game-status's search.
- **Built (2026-12-08):**
  - Play unranked / ranked with several plugin games ticked (every-game.md §6's row) no longer starts the
    launcher-side search: DolphinManager.prepareSearchGames sets up each game's card with the plugin (a mod's
    first copy can take a while), writes search-games.json (key, name, card, boot; the name is the game's without its
    release, plus_family.rs plain_build_name: "Cobalt", "REX Raturdays", which the games line, the banner, "Opponent
    found in" and the switch's card all show), and the Launch menu's game (else
    the first of them) goes to that mode's character select (the `queue` hand-off). A Play of one game, and Launch,
    clear the list.
  - The queue box already shows the game's own search (mm's status through the social stream), so the search of
    several games shows there as any search does (no game pictures yet).
  - `switchTo` (no snapshot of that game yet): SocialRoot asks once a second (gameSwitchRequest, the key read back to
    mm's id); a new one closes the game as for a Brawlback match (closeNetplayForSwitch) and starts that game with
    the paired Play. That game's Dolphin then keeps its snapshot at its menus for next time.
  - Not done: the hand-off switching an open Dolphin of another game to the Launch menu's game (it still says
    "Close <game> first"), the games' pictures in the queue box.
- **Snapshots made ahead (built 2026-12-08, dolphin_base/src/snapshot_makers.rs).** Checked every 30 s; a maker starts once no
  game, replay, render or Brawlback match has run for 2 minutes (and 3 minutes after the launcher starts): Project+
  and each installed mod that plays online (their cards set up as Play does: the plugin added, a mod's online copy
  made the first time) get a snapshot each, one at a time, at below-normal priority. The maker is the netplay Dolphin
  itself, hidden: `-b --render` (no window at all), `-v Null`, unthrottled, no sound, no controllers, no Bluetooth, no
  Discord, card writes off, with a User folder of its own (`<netplay>/snapshot-maker/User`: the player's Dolphin.ini,
  GFX.ini, Logger.ini and GameSettings, a copy of the NAND without its big files) and no Online/user.json, so it never
  signs in as the player. BRAWL_ONLINE_SNAPSHOT_MAKER names the player's Brawl save: core GameSwitchKept puts it in
  the fingerprint (the maker plays a copy) and stops the game once the snapshot is kept; the launcher moves the .sav,
  then the .json, into the player's `Online/game-switch/dolphin/`. Any launch stops a maker first (the launch gate). A
  snapshot is made again when what went into it changes (launcher record `game-switch/made.json`: the engine's file,
  the card and boot file, the settings of Dolphin.ini and GFX.ini a state holds, the Brawl save as below; since bug
  report #629 not [Online] but its Music, nor the game list, the drawing settings or what the maker sets itself:
  snapshot_makers.rs `snapshot_settings`); one that failed waits an hour for the
  same inputs, and no snapshot is made more often than every 10 minutes, whatever changes. Each maker's start, end and
  failure is a warning in the launcher's log, which a bug report sends. **The save in the fingerprint (2026-12-09).**
  Core `GameSwitchKept` SaveStamp and the launcher's `saveStamp` reckon the save the same way: `autosv0/1.bin` by
  their bytes without those every session writes (the record's counters 0x2A0..0x320, play time 0x7F0..0x810, the
  Versus rules and items the online games set 0x81C..0x82C, and from 0xC660 the padding, zeros from Dolphin and 0xCC
  from EmissaryRecomp, and the checksum); the folder's other files by size and time. Until then the save folder's
  newest time counted. Brawl writes the save at every return to the main menu and as the game closes, so nearly every
  game made every snapshot stale: the made-ahead ones could not be used for the rest of that session, and the launcher
  made them all again once the game closed, one hidden Dolphin after the other (bug report #538 and a Discord report:
  Dolphin starting and quitting over and over, with no window). Measured on a player's save: two sessions of online
  games apart (vBrawl, Cobalt), only those bytes differed. What is left out may be older in a snapshot than on disk,
  and Brawl writes it back from the snapshot's memory: a switched game can set the boot count and play time back by
  the sessions since its snapshot was made. An EmissaryRecomp whose core is from before (no `saveContent` marker) is
  still reckoned by the save's newest time. Measured: Cobalt's from start to exit 5.2 s with the Qt Dolphin (2.6 s of
  game in NoGUI). Tests: the snapshot_makers tests (12); test_a_snapshot_made_ahead_switches (a signed-out Null-video
  maker's Cobalt snapshot, then A on Project+ switches to it in place and plays the match). EmissaryRecomp's makers:
  §4.7.

### 4.5 Plugin

- RANKED (UNRANKED) in the rating box; the mode and games in the header and the training room's
  banner; the character placed after a switch; the games toggle (4.6).
- **The name tag after a switch (bug report #678, 2026-12-13).** A game that comes up from a snapshot has
  the plugin's state of the boot that made it: a snapshot maker's is signed out, with its own User folder's last
  tag (none), and was never on a CSS. The plugin asks for the account and the last tag (GET_ONLINE_STATUS) only as
  the menus load, which a switch never does again: every switch put the player on the new game's CSS without the
  tag of their last lock-in, and with no tag that lock-in then cleared `last-tag.json` for every game. Now a paired
  Play taken on the menus asks again (`launcherDirect`, `s.tagChosen` reset): the answer comes a frame later,
  before the CSS is built, and `restoreTag` gives its panel that tag, found by name in this game's save. Tags are
  each build's save's (brawl-mods.md, saves per build): a game whose save has no tag of that name still starts
  without one. Test: `test_a_snapshot_made_ahead_switches` (A's `last-tag.json` NoTap; Cobalt's CSS after the
  switch has it). With the plugin before, the tag was -1 there.

### 4.6 Which games a search from the game's own menus covers (decided 2026-12-08)

- Dolphin keeps the session's list: Play with several games sets it to those, a Launch of one game to that game
  only. Every later search in that Dolphin (search again, out to the menus and back, after a Ranked set) uses it: it
  never resets without the player seeing it.
- The Unranked / Ranked character select always shows it (the header), and one button switches between "this game
  only" and the list. Ticking games in the launcher while Dolphin is open changes the list.
- **Built (2026-12-08, game and Dolphin; the launcher does not write the file yet):**
  - `<User>/Online/search-games.json` `{version 1, games: [{key, name}], onlyThis}`: the launcher's list (core
    `Online/SearchGames`), read again at most once a second; the running game is always searched (matched by its
    key, or by the key's folder when no game of the list has that key: REX 0.5 and REX Raturdays share `rex_`), the
    others go into Unranked / Ranked tickets' `search.games` unless `onlyThis`.
  - PPOM `CMD_SEARCH_GAMES` (0xD4): the plugin asks once a second on the Unranked / Ranked character select (not a
    room's, a replay's or a paired search's); the answer is the count, `onlyThis`, this game's name and all names.
    A Dolphin before it answers "unsupported": nothing shows.
  - With more than one game: RANKED or UNRANKED in the own window (where Ranked shows the rating),
    the games line ("Ranked: Project+, Cobalt X, REX"; none with this game only, as the waiting room's banner then names no game)
    under Brawl's READY TO FIGHT banner, centred over the other players' cards (P2-P4) and clear of P1's, smaller
    when the list is long (2026-12-08: five games ran behind P1's card); on a build whose room lines are a column
    (Cobalt, vBrawl: `layout.cssText`) the games are that column instead, "Unranked:" and one game a line, in the
    room text's colour (black on vBrawl). And the games
    button next to LEAVE, left of the own window (rules_button.cpp, a copy of ITEM: "3 GAMES" / this game's name,
    the launcher's in capitals: COBALT, REX, and shorter for Project+ (P+), vBrawl (BRAWL) and REX Raturdays
    (RATURDAY), since the label draws a longer word smaller; "1 GAME" for a
    name the label cannot hold, longer than 9 letters or with other letters; board card 2026-12-09). It was
    where a room's PUBLIC is, at the bar's right end, until board card 2026-12-09: the status line runs across the
    whole bar off a room, so any line longer than "Press START to search" (errors, the ping check's notice) ran
    under it. Nothing else is drawn next to LEAVE on that CSS; while the button shows, the own window starts right
    of it (`g_gamesLook[5]`, -530 window units) and a rating with its change ("1523 (-114)", only with this
    game only, after a set) is drawn smaller to fit there. A press sends
    SG_THIS_ONLY / SG_LIST, which Dolphin writes into the file at once; greyed while a search runs. Once the
    search has found its opponent (connecting or connected: Ranked's set steps, Unranked's game) the button, the
    games line and RANKED / UNRANKED are gone, since that character select is for a match in this game (board card,
    2026-12-09: the button covered Ranked game 1's "Opponent: <name> - Press START (29)"). Not on a CSS
    without Brawl's online art (REX's word buttons): no games button there yet. vBrawl's label art is IA4 (vanilla
    Brawl's), not P+'s CMPR: until board card 2026-12-09 no copy was made of it, so vBrawl had no games button (nor
    RULES or SIT OUT in its rooms); its word is now drawn into the IA4 copy (Labels::renderInBox).
  - `get-ticket-resp` `playIn` ends the search with "Opponent found in <game>" until the switch is built.
  - The waiting room's banner keeps the one-game line's letter width however many games it names (board card,
    2026-12-08: five games made it narrow). Brawl fits the line into its box, so a longer line gets a wider box
    and a wider model, its scroll slowed to Brawl's speed and still starting and ending off screen
    (training_room.cpp fitBanner).
  - `g_gamesLook` (online_menu.cpp): a two-line own text's scale and nudge, the line's place and scale, so tests can try
    looks without a build. Test: harness/tests/test_search_games.py (screenshots in
    run/artifacts/game-bridge/search-games/).

### 4.7 EmissaryRecomp

The same flow in the recomp, with its own switch from a snapshot (§6). **Built 2026-12-08** (recomp
`brawlonline/game-switch-hooks`, merged into `brawlonline/windows-build`):

- `RecompEngine::AtMenus`: when GameSwitchKept says the build has sat at its menus for 2 s and its kept snapshot is
  not current, a thread of its own asks the game switch for a snapshot (`SwitchSave`: made at the next loop top,
  which the game's thread, where AtMenus runs, must reach first) into `<User>/Online/game-switch/emissary/<key>.sav`,
  then notes it. The fingerprint's save folder is the recomp's NAND's (the bridge's new `BrawlSaveDir`; the launcher
  links it to the netplay Dolphin's), its card the one the recomp plays (a hard link of the launcher's: the same
  size and time).
- `RecompEngine::SwitchGame` (mm's thread): BeforeLoad, the card, then `SwitchLoad` with the list's card and boot
  file. A load the core asks may wait 600 loop-top passes (about 10 s, the harness's stays at 180) for the game's
  threads to be the snapshot's; the waiting room's usually are (it loads from there at once), and the search's end
  sends the game back to its CSS anyway. A load that waits logs each new reason and scene (`[game switch] load
  waits`). CoreGameSwitched then forgets the old build as Dolphin's switch does and puts the counter back
  (GameBridge::OnGameSwitched).
- The switch's check compared the fiber manager's current guest thread, which at the loop top is either none or the
  main thread (on the scheduler fiber) depending on how the last thread switch came back: a game fresh from its boot
  notes none, one that has been through a match (the waiting room is one) the main thread. So a snapshot made at the
  menus never loaded after the waiting room (3 runs of 4). The two now count as the same; the load puts the
  snapshot's note back with the rest of the fibers'.
- The card is drawn over the recomp's overlay (brawl_online_ui.cpp, after the messages).
- Launcher: the recomp scan (releaseFeatures) has `gameSwitch` (the marker: AtMenus's log line), shown as
  `installed.switchesGames`; Play with several games keeps the launcher-side search (every-game.md §6, f19dabee2)
  only for a recomp without it.
- Test: test_a_match_in_another_game_switches_to_it with PPHARNESS_RECOMP and PPHARNESS_RECOMP_NAMES=sg-sw-a (A
  the recomp, B a Dolphin), two ways: `from-css` (B searches first, A is paired from its CSS) and
  `from-waiting-room` (A searches first and trains in Project+'s waiting room until B's search pairs them): A's
  snapshot of Cobalt kept at its menus, A in Project+ paired in Cobalt, the switch in 244-276 ms (its load 87-91 ms,
  1-12 ms waited for the loop top), Cobalt's Unranked CSS with Fox placed, the match on both with nothing lost. The card in the recomp's window: run/artifacts/game-bridge/search-games/
  recomp-switch-card.png. The Dolphin run of the same test still passes on the shared core.
- Not done: the recomp's `brawl_online.lock` is still 68627b363; the release that bumps it to a core with this
  (and its main pushed first, the recomp's CI fetches it) is the one the launcher's feature finds.
- **No snapshot of the paired game (built 2026-12-08, recomp `brawlonline/game-reboot`).** The game never closes for
  a switch. A true reboot of the recomp in place would mean putting back every one of the runtime's statics (about
  470) as a fresh start has them, so the recomp gets its snapshot from a second copy of itself instead:
  `RecompEngine::RebootGame` puts the card up (the game muted under it) and asks the launcher for that build's
  snapshot (core `Rooms::AskLauncherSnapshot`: game-status `makeSnapshot` = game, name, card, boot, at). The
  launcher's watcher (DolphinManager._snapshotRequest, every 500 ms while the recomp runs) starts a hidden
  EmissaryRecomp maker; once the snapshot is in the player's folder and current, the open recomp loads it under the
  card as it loads any (SwitchLoad), and the card fades out on the new build's CSS. None in 50 s: the card goes, the
  sound comes back, and the launcher restarts the game as before (`switchTo`).
- **The recomp's maker** (manager._makeEmissarySnapshot): the installed release, hard-linked into
  `<emissary-recomp>/snapshot-maker/program` with a portable root of its own (EmissaryRecomp.prepareForSnapshotMaker,
  as replays have `playback/`), its window never shown (aurora's AURORA_HIDDEN_WINDOW=1: SDL's window stays hidden,
  and the game runs on where a hidden window would pause it), windowed, muted, no Wii Remotes, no texture packs, a
  copy of the player's Brawl save (never the link Play uses), and a core User folder of its own
  (`<netplay>/snapshot-maker/EmissaryCore`: the player's Dolphin.ini, GFX.ini and Logger.ini, no Online/user.json:
  signed out). BRAWL_ONLINE_SNAPSHOT_MAKER names the player's save, as for Dolphin's maker; the boot runs
  fast-forwarded to the snapshot (LoadFastForward stays on in a maker, its cap 120 s of game). The launcher moves the
  .sav, then the .json, into the player's `Online/game-switch/emissary/`.
- **Made ahead:** once Play plays with EmissaryRecomp and its release makes snapshots unseen (releaseFeatures
  `snapshotMaker`: the AURORA_HIDDEN_WINDOW marker), each game the Dolphin makers do (§4.4) gets an EmissaryRecomp
  snapshot too, one at a time, while no game runs; none before EmissaryRecomp is installed, and none from a release
  whose window could not be hidden.
- **Off Windows** (board card, 2026-12-11): a maker runs only when the release keeps snapshots on its platform
  (releaseFeatures `switchSnapshots`: BRAWL_ONLINE_SWITCH_SNAPSHOTS, compiled into game_switch.cpp only where
  ProgramIdentity names the program: Windows, desktop Linux since EmissaryRecomp PR #38, macOS since recomp 3424fc8,
  which names it by its LC_UUID). Before, on
  macOS each maker booted the game, was refused the snapshot at the menus and ran until the launcher ended it 2 minutes
  later, every hour (RETRY_AFTER_FAILURE_MS), with Emissary.app's icon in the Dock. The recomp itself (recomp 9809b99)
  now stops a maker at its menus when it can keep nothing, or after a failed save, and on macOS a hidden one is an
  accessory app (SDL_HINT_MAC_BACKGROUND_APP + NSApplicationActivationPolicyAccessory): no Dock icon, never the focus.
  That comes once SDL has made NSApp, ~60 ms after the bundle made it a regular app (lsappinfo: type "Foreground"),
  so the launcher also gives the maker's linked copy of Emissary.app its own Info.plist with LSUIElement
  (emissary.rs background_app, written anew, never through the link to the installed app's): then it is a background
  app from its start. The copy's ad-hoc seal no longer matches; macOS 27 still starts the program the launcher spawns.
- **No maker outlives its launcher** (board card, 2026-12-15): a Linux player's
  `snapshot-maker/UserData/Logs/<run>/console.log` was 56 GiB. Their v0.7.18 maker (no Linux snapshots yet, so it
  never stopped by itself) started at 05:34 UTC on 12-11, 3 minutes after their last game, with launcher 0.2.43; they
  found the file on 12-15 at 04:24 UTC (56 GiB is about 160 KB/s over those 4 days). The launcher ended a maker only
  with SIGTERM, from its own 2-minute timer or a launch, and took it as ended at once; EmissaryRecomp takes SIGTERM as
  its window's close, which the game's thread handles, and nothing at all ended a maker when the launcher quit. Now
  the launcher kills every maker still running when it quits (dolphin/src/maker_process.rs kill_makers_now, on app `quit`
  and process `exit`), and a maker still running 5 s after its SIGTERM gets SIGKILL. The recomp
  (brawlonline/windows-build, runtime main.cpp, recomp 1ebfbf2) ends a maker itself 150 s after its start (exit 0x4e, from a thread
  of its own), and every run's console.log goes on in a new file every 64 MiB: a run keeps console-start.log,
  console-prev.log and console.log at most. What the maker printed is not known (the file was not sent).
  Who can have one: Linux and macOS players who played with EmissaryRecomp on launcher 0.2.42 or 0.2.43 (2026-12-10
  09:22 to 12-11 10:20 UTC, the only releases that ran its makers there before the `switchSnapshots` check: 39
  players in speed_reports, 29 of them active since 12-13) and quit the launcher during a maker's 2 minutes; it runs
  until the PC restarts. Twelve Linux bug reports from 0.2.46-0.2.48 show today's makers keeping their snapshots in
  3-10 s and quitting, and those players' own EmissaryRecomp run logs are 0.2-2 MB a run. So once at its start, before its first
  maker, the launcher (dolphin/src/leftover_makers.rs, DolphinManager::clear_leftover_makers) SIGKILLs every process run from a
  makers' folder (`<netplay>/snapshot-maker`, `<emissary-recomp>/snapshot-maker`; /proc on Linux, `ps` on macOS;
  not Windows, where ending a maker always worked and every release stops itself) and then deletes each log file
  over 256 MiB in the makers' Logs folders and EmissaryRecomp's own and playback Logs folders (one level of run
  folders; in the player's own folders not a file written in the last minute). Killing first matters on Linux: a
  deleted file a process still holds keeps its space. Checked on Linux (WSL Arch) and the test Mac with a maker
  stand-in that ignores SIGTERM and holds a 300 MB console.log open, a Dolphin-like `-u <snapshot-maker>/User`
  process and an unrelated one: both makers killed, the other left, the log deleted.
- **macOS, checked** (Sarah's Mac, 2026-12-11, recomp 3424fc8 with the v0.7.18 lock's core): the hidden makers of
  Project+ and vBrawl kept their snapshots (90 MB) and quit 4 s in; a hidden Project+ switched to vBrawl, Project+
  and vBrawl again (harness `switch_game`), 240-280 ms a load, the build key following, the game running on and
  taking the pad (the online menu's cursor moved on each build's own menu). Not checked there yet: a switch from a
  real search (mm's playIn) and a match after it against another engine.

### 4.8 The switch's banner (board card 1403, 2026-12-09)

Sarah's design: the black card with the game's name became a banner with the game's art across the screen, which
swipes in from the left very fast and, once the new game is ready, swipes out to the right; no Smash Ball (EmissaryRecomp
shows its Meta Knight mask instead); the confirm chime of P+'s character select (START to the stage select) as the logo
hits, with a few ms of shake.

- **Look** (core/ui `OSD::DrawGameSwitchCard`, both engines): the screen goes dark in the game's colour; a banner
  rising to the right, its ends cut on the slant, with a bright stripe above it running ahead and one below
  trailing, swipes in from the left in 150 ms (CARD_IN_MS, ease-out). On it, the game's picture (the chip's: a
  catalog logo, a disc's box art turned a little and bigger than the banner) on a glow of its colour, and its name in
  Barlow Condensed Black Italic (EmissaryRecomp's menu font, OFL, now also in Dolphin's Sys/Resources) in the
  banner's lower right corner. A game with no picture shows its name large in the middle. While it waits a light runs
  along the banner every 1.6 s; EmissaryRecomp's mask breathes in the corner (UI hook `card_mark`; Dolphin has none).
  The switch happens as the banner stops (Dolphin reads the snapshot during the swipe, so only its load, ~60-80 ms,
  is left), and the new game is handed its paired Play at once (Rooms decides a switch's own Play every 10 ms tick,
  not every 500 ms file poll): its plugin plays the chime as it takes it, at its menus, over the start of its own
  music (the snapshot's), and the picture slams then (GameSwitchKept::Landed, Card `landed`): a 16% pop that settles
  in 12 drawn frames with a shake and a flash of the glow, counted in frames drawn because a load's first frames
  stall and Dolphin may skip presenting the late ones after it. The banner then waits for the new game's character
  select, which the game loads behind it, and 350 ms more (CARD_CSS_SETTLE: Brawl builds the screen over its first
  frames), and swipes out to the right in 260 ms (ease-in), the stripes the other way round, the dark going with it.
  (At first the slam waited for the character select, about a second after the swipe stopped.) Measured from the
  recordings: Dolphin's switch 103 ms (the read moved out of it), its Play handed 22 ms after, the slam ~150 ms after
  the banner stops; EmissaryRecomp reads its snapshot during the swipe too (SwitchPrepare): its switch 95 ms (was
  257), the slam ~200 ms after the banner stops.
- **The game's picture and colour:** Home's search of several games sends each game's chip picture and colour
  (`prepareSearchGames(ids, looks)`; play_buttons.tsx, `gameArtUrl`). The launcher keeps the picture as a PNG at most
  960x480 in `<User>/Online/search-games-art/<id>-<hash>.png` (search_game_art.rs; the app decodes, scales and writes it) and names
  it in search-games.json's entry with the colour (`art`, `color`). Project+'s logo is a file of the launcher's
  page (`app://launcher/...`), read as the page gets it (the app's host/art.rs); the Rust launcher asked a server for
  it until bug report #1118, so a switch to Project+ showed its name alone. The engine finds them by the card's name
  (SearchGames::FindByName) and loads the PNG through the UI hook `make_image` (Dolphin: Common::LoadPNG; the recomp:
  aurora_load_png_rgba, one texture per file for the process).
- **The chime** is the new game's own: its plugin plays SE 0x13 (SND_SE_SYSTEM_FIXED_L, the big confirm of START on
  the CSS) from its own card as it takes a paired Play (online_menu.cpp `pairedChime`, also for a launcher search's
  paired Play), within a frame or two of Landed. The old game could not
  play it: the switch replaces the machine, its sound with it. The old game no longer buzzes at "Opponent found in
  <game>" (it is an error to the plugin).
- **Drawn moving:** Dolphin presents repeated pictures while the card shows (Present.cpp, CardShown), else on a still
  character select or a loading screen the banner was drawn only when the game drew a new picture and popped in
  and out. The snapshot read no longer puts "Decompressing State..." on screen (State::ReadFile quiet).
- **Reboot (no snapshot):** Qt's card between the games paints the same banner (MainWindow SwitchCardPicture, held
  state). Two fixes found on the way: the switch's own Play (QueueSelf) was refused as busy when it was decided while
  the old game was still stopping ("Finish your current game first.", so the new game never went to the paired CSS):
  Rooms now holds it until the new boot (GameSwitchKept::RebootBeforeBoot); and the boot's fast-forward, which drops
  audio, now ends as the new game is at its menus (where it takes its Play) rather than when the card leaves, so its
  chime is heard (ended at the Play itself, the unthrottled game had already taken it and played the sound).
  A reboot cannot chime as the banner stops: the old game's sound ends with it and the new one is not running yet,
  so its slam comes when the new game is up at its menus, after the boot.
- **Tested** (harness, scratch test, real mm pairing, the window recorded with Windows Graphics Capture): Dolphin
  NoGUI from a snapshot, Qt Dolphin rebooting into Cobalt 1.35, and EmissaryRecomp from a snapshot. The plugin's
  playSE returned a sound handle on the switch and on the reboot.

## 5. Open questions and risks

- **Saves and settings in a snapshot:** a snapshot holds the save the build read at its boot (rules, names, unlocks).
  It must be made again when the NAND save or the player's settings change, or the switched game plays old ones.
  Not for what every session writes (4.4, the save in the fingerprint).
- **Mods with a different NAND** (a build's own save store, Other Games): not this path; the online Dolphin's builds
  share the netplay User folder's NAND. The switch does not change the NAND root.
- **Builds with Dolphin-side codes** (SD-only mods' CardCodes) are not online plugin games today; they would need the
  code list switched too.
- **Settings that are part of a state** (MMU, CPU core) must be the same in the maker and the player's Dolphin.
- The undo path (a payload that fails mid-load) was not hit by the test; a file that is not a state is refused before
  anything changes.
- Not tried: the Qt Dolphin.exe, macOS and Linux, REX and vBrawl (own launchers), a switch from inside the Online
  Training room, two players switching and then playing each other online.
- Since tried (2026-12-08): the Qt Dolphin on Linux (WSL Arch, Qt 6.10, OpenGL on llvmpipe, Xvfb, signed out,
  d1eacbe90), with Project+ and vBrawl V4 staging cards. The snapshot maker as the launcher runs it (hidden, Null video,
  BRAWL_ONLINE_SNAPSHOT_MAKER) exits 0 after 7.2 s with vBrawl's snapshot, under the same key as on Windows and macOS.
  switch_game from a Project+ game at its menus to that snapshot takes 408-564 ms (load ~290 ms) and lands on vBrawl's
  online menu. reboot_game from Project+ into vBrawl boots vBrawl in the same window with no crash. Captures every
  0.2 s for 10 s show the card in all of them but one, black, at 0.6 s, as on Windows. On macOS (staging's Qt 6.6.3
  Dolphin, Metal) the reboot crashed in the Qt card's paint until d1eacbe90 (§4.3); after it, reboot_game boots the
  other game with no crash (what the window shows in the gap was not captured). Still not tried there: a signed-in
  switch from a real match (mm's playIn) and the launcher's makers on Linux.

## 6. EmissaryRecomp (board card 1375, 2026-12-08)

Recomp `brawlonline/game-switch` (merged into `brawlonline/windows-build`), check tool
`harness/tools/emissary_game_switch.py`. Harness commands as Dolphin's: `save_state`, `load_state`,
`game_switch_prepare`, `switch_game`, plus `pause` / `resume` / `frame_advance` / `mem_chunk_hashes`
(docs/harness-protocol.md, "EmissaryRecomp").

### 6.1 What a recomp snapshot is

A Dolphin state cannot be had: the recomp's guest threads are host fibers running translated code, so where a thread
is lives on its host stack. Its own save states (save_states.cpp) copy those stacks and only load in the process that
made them. A game switch instead keeps **this process's fibers and stacks** and puts the other build's guest state into
them, at a place where every build's threads are in the same frames: the main loop's top
(`BrawlOnlineCore::RunLoop`, where rollback restores guest memory every frame too). Project+, Cobalt X 1.34, vBrawl V4
and REX 0½ at their character select have the same threads (9 with two controllers), at the same OSThread
addresses, stacks and resume points.

A snapshot file (`.emgs`, `runtime/game_switch/game_switch.cpp`, ~86 MiB: the non-zero 4 KiB pages, no compression
in the Windows build) holds:

- guest memory: MEM1, MEM2 (the module homes too), the locked cache;
- every guest thread's registers (the loop's for the main thread, the fiber's saved context for the others) and each
  copy of them its host stack keeps (a CpuContext with the game's r2/r13 and an r1 in the thread's stack: a
  `SwitchToThread` caller's, an interrupt's or alarm's kept context), by distance from the stack's top;
- the runtime's own state the guest sees: the timeline's instant (DetClock), VI (retrace count, the last retrace's
  tick, the framebuffers), the AI DMA block in flight, `/dev/sdio/slot0`'s registers (SDHC or not), the SD card's
  written sectors (volatile writes), sleep timers, outstanding parks, the interrupt mask, pending retraces;
- the code patch state that comes from the run's history: every patch word recorded (put back when a module is linked
  again) and the module redirects;
- the program's identity (PE time stamp, image size, file size), the card and boot file it was made with, the scene;
- per thread, its place: host stack depth, guest back chain, the queue it waits on.

A load (`switch_game`, or `load_state` for the same build) runs at the next loop top (at once while paused there). It
refuses, with nothing changed, a file of another program or version, or one whose threads are not where this game's
are (another count, another host stack depth, other guest frames, another queue, the register copies elsewhere). It
then puts the card in the slot (`SdCard::SwitchImage`; one that does not open leaves the game as it was), writes the
pages that differ, the threads' registers and copies, the runtime state above, compares every guarded code page with
the disc's again (`GuestCodePatch::SetSwitchState`: functions whose code differs run interpreted or as their variant)
and takes the recorded patches and redirects. The core then forgets the old build (`CoreGameSwitched`: GameBuild's
key from the new boot file, `GameBridge::OnGameSwitched`, `SpecialAssets::Reset`, the music patch worked out again).

Not carried over: the host side of sound (AX voices, AXFX, the output; rollback snapshots leave it out too), aurora's
GX state and caches (re-derived from memory), the pads' host state, the window. Functions the old build patched stay
interpreted (they run what memory holds, only slower). Not from inside a match: a match has threads the character
select does not (11 against 9), so a CSS snapshot is refused there.

**Ended threads (bug report #879, 2026-12-20).** Only the threads still running are compared. The recomp's fiber table
keeps a thread that ended until another thread starts at the same OSThread, and REX starts its match threads at new
addresses each match. After a REX match the table held 11 threads (the guest's own active list still had the same 8),
13 after a few more, 15 later, so every switch from REX back to Project+ was refused with "the snapshot has 9
threads, this game 13". The player saw "Opponent found in Project+", nothing switched, the core's fallback asked the
launcher to start P+ (which it didn't, see below), and they had to cancel. An ended thread has no stack, no register copies and is
out of the guest's queues, so a load leaves it out of the check and then makes the table's ended threads the snapshot's
(recomp df05e59, `GuestFiberManager::SetEndedFibers`: this run's extra ones are forgotten and their host contexts freed, the
snapshot's are added as ended). Snapshot files are unchanged (version 4).

The launcher's fallback (game-status `switchTo`, social_root.tsx) is only polled around a search the social stream has
shown. An in-game search that is paired in another game within a fraction of a second never shows as searching, so
the request sat unseen until the player's next search, 73 s later. Then the launcher closed the game in the middle of
that new search to start P+ for a pair mm no longer held.

### 6.2 Measured (Sarah's PC, the recomp of windows-build 9cc7233 + this, core 75e059783, plugin of b949ada14)

| What | Result |
|---|---|
| Boot to the CSS with the plugin (netplay codes), harness-driven | 4.6 s (REX) - 10.8 s (vBrawl) |
| Snapshot write at the CSS | 86 MiB, 290-330 ms |
| `switch_game` from the file, P+ -> mod | 193-270 ms (read 166-179, load 27-94) |
| `switch_game` prepared, back and forth | 24-53 ms (one first 87-97) |
| The new build's key named after the switch | 32-63 ms |
| A file that is not a snapshot | refused, the game goes on |

**Same machine?** The check runs game_switch.py's tape (two tokens, START, a stage, ~5 s of a match) from the mod's
snapshot in two native mod games and in two P+ games switched to the mod (the second after six prepared switches
back and forth), chunk hashes after each step:

- Cobalt X 1.34: PASS (4 runs). Switched and native differ in one chunk in every run: 0x9371b000, two counters of the
  core's mailbox (one higher after the core found the plugin's block again). In a run where native and switched
  games went the same way they are otherwise identical through the match.
- vBrawl V4: one more difference, 0x90de6000: sound thread 0x90de6de8's saved r16-r18 (0x805a7d00, 1, 1, P+'s; vBrawl's
  0). Translated code keeps some guest registers in host frames across calls; those frames are this process's, so a
  thread waiting at the switch resumes with the old build's values where the builds' waiting frames hold different
  ones. P+ and Cobalt hold the same values there; vBrawl's sound thread does not. In the 5 s of match only that
  thread's saved context showed it.
- REX 0½: the tape is P+'s layout and stays on REX's CSS; switched and native differ in the mailbox chunk (0x937fb000)
  and, in one of two runs, two sound chunks.
- The recomp's own run-to-run variation: two native games loading the same snapshot differ in 0-19 chunks at the CSS
  (sound threads and heaps; a run falls one of two ways from the first frame after the load), and once a run of each
  kind went on to differ in a match (Cobalt switched: 7 chunks; vBrawl native: 192). A switched game falls the same two
  ways and is byte-identical to the native game that fell its way. This is the snapshot load's (the host side of
  sound above), not the switch's, but it means the check cannot prove a switched game exact through a whole match.

### 6.3 Next

- ~~`RecompEngine::AtMenus` / `SwitchGame`, the card~~: built, §4.7 (the fetch of core/ takes the whole folder).
- The held guest registers (vBrawl): a translation that reloads every register from the context after the OS calls a
  thread waits in would leave nothing of the old build on the stacks; or a check that refuses builds whose waiting
  threads hold different registers.
- The host side of sound at a load, so two loads of one snapshot go the same way (then the check can be strict).
- A switched recomp in an online set against a Dolphin (checksums), on Linux and macOS (both keep snapshots now:
  PR #38, recomp 3424fc8). ~~A hidden window for a snapshot maker~~: built, §4.7 (AURORA_HIDDEN_WINDOW).
