# Training Mode (P+TMM) behind the lab button

Status: built 2026-12-18 on branch `pptmm`, merged into main 2026-12-19 (96fc2748b). It replaces Project Punch.

[Project+ Training Mode Mod](https://github.com/skierrz/pplus-training-mode) (P+TMM, GPL-3.0, by skierrz, who
gave his permission) is a Syriinge plugin for Project+ (`/Project+/pf/plugins/TrainingMode.rel`, one packed file
of a stub and eight modules). It has a boot menu of drills and scenarios, the Training Lab, and a Replay Vault that
plays Brawl Online's `.brep` replays with **takeover**: A takes a player over, D-Left retries from the same moment,
Start opens its menu, D-Pad Left/Right load and save a state during takeover. It is offline only: it turns itself
off when the netplay codeset is in use.

## Decisions

| Question | Decision |
| --- | --- |
| Project Punch | Removed. The lab button, its popup and Settings > Add-ons are Training Mode now. A card an older launcher made for Project Punch stays where it is (`<netplay>/project-punch/sd.raw`) and becomes Training Mode's at its update: Project Punch's files are deleted from it (the old manifest lists them), Training Mode's written. |
| One button | Yes: the same lab button, popup and Add-ons card; only the pack behind them changed. |
| Version | Pinned. The games catalog's `training` names the build (below); without one, the launcher's own pin (P+TMM v1.0.1-pre4's SD card files from its GitHub release). A new build is a catalog change, no launcher release. |
| Takeover | P+TMM's, the only one. No takeover of our own in the playback Dolphin. |
| Practice in Training | A button on each Project+ replay (Matches & Replays rows, the Replays list) that boots Training Mode straight into that replay. |
| Online | None. Training Mode is an offline tool. |
| EmissaryRecomp | Plays it as it played Project Punch (`launchProjectPunch`). Takeover needed a recomp fix (below). |
| Music toggle | Respected: P+TMM never touches the music volume (0x90E60F34 stays 0 with Music off, in the menu and in a replay). |
| Our branch | `brawlonline` on skierrz/pplus-training-mode itself (collaborator access; checkout `D:\code\pplus-training-mode`). His `main` and `dev` are never touched; Sarah opens PRs upstream herself. |

## The card

As Project Punch's (`crates/project_punch`, the crate kept its name): a copy of P+'s plain card with the zip's
`Project+/` files written on it, booted with P+'s Offline Launcher, in `<netplay>/project-punch/`.

- **Boot.** P+TMM turns P+'s boot into Training itself (`stub/boot_target.cpp`, at `sqBoot::setNext`), and only
  where BootToCSS picks Versus; a held X or Y (Minus on a Wii Remote) keeps Versus. The BootToCSS patch Project
  Punch's cards had (default case = `sqTraining`) stopped that, so `patch_codesets` puts the Versus default back
  (`restore_boot_to_versus`).
- **Controllers.** The Gecko codes of bugs #613, #727 and #749 (`MENU_PAD_CODES`) stay: Training to the first port
  with a controller, any port pressing a button takes Training's character select, Wii pads 4-7 too. Since bug
  #933 the take-over also gives that port the select's key repeat (area 0 `+0x8`, the repeat's pad mask, `1 << port`),
  which the name tag list reads: before, a GameCube controller behind a Steam Deck's own controls moved the hand
  but the tag list took only the Deck's buttons (online's CSS had the same gap, bug #665).
- **Skins.** The player's skins, stages and music are on it as in Play, through an overlay, and what the game saves goes
  on the card when it closes ([skins-library.md](skins-library.md) §7.1, bug report #1019). EmissaryRecomp needs the
  release that has `BRAWL_SD_KEEP_WRITES`. A replay in P+TMM's own list shows the stock costumes: it doesn't read who
  played in which skin.
- **Manifest.** `pack: "tmm"`. A manifest without it is Project Punch's: never up to date, so a play updates it
  first (below).
- **Update before a play.** `projectPunch_play` (the popup's Play, Practice in Training) runs `update_for_play`
  first: a card that is not up to date (behind the pin, Project Punch's, or from another P+ release) is updated as
  Update would, its popup showing how far (Practice opens it while it runs; Cancel there plays nothing, the answer
  is `{ cancelled: true }`). Should the update fail and the card there still plays (no network), that one plays.
  Before this, only the popup's Update installed a newer pin and Practice skipped the popup, so a staging test
  played the card's v1.0.1-bo1 when the catalog pinned bo2. The popup's Play names the build it will play.

## The pinned build (catalog `training`)

```json
"training": { "version": "v1.0.1-bo1", "file": "training/TrainingMode-SD-card-files.zip", "size": 1011087, "sha256": "…" }
```

`file` (beside the catalog) or `url` (http or https, as the games' files; staging's store is http). Read with the catalog (`dolphin_games/src/catalog.rs`
`parse_catalog_training`, `Games::training`), also from the copy kept for when the site can't be reached. The
download must match `size` and `sha256`; a zip of at most 16 MiB. Set it with
`tools/games/games.py training --store <dir> --version <v> --zip <file>` (or `--url --size --sha256`, `--clear`).
Publishing the catalog is a production change.

Until our fork's build is hosted, the launcher's own pin is upstream's v1.0.1-pre4, which has no auto-play:
Practice in Training then writes the replay and boots Training Mode, and the replay is in its SD Replays list
(Replays, then Y), and Replays is Brawl's Vault there.

## Shipping a build

`tools/games/training_release.py` (also the board's Builds > Training Mode: Push, and Publish per side):

- `build [REF]`: compiles REF (default: the local `brawlonline`) in a throwaway worktree of the checkout, runs
  `make check-host`, and zips `Project+/pf/plugins/TrainingMode.rel` and LICENSE into `run/training/` (about 25 s
  here; CodeWarrior 4.2 and elf2rel are Windows programs, msys make drives them). The build is byte-identical for the
  same commit (the bo5 and bo6 plugins of c95c3cde, built in different folders, are the same bytes), so a commit is
  built once (`run/training/builds.json`) and named the next `-boN` of the upstream release it is on (v1.0.1-bo6).
- `staging [REF]`: the build pinned in staging's games store (the catalog entry also names the `commit`; launchers
  read only version, file, size and sha256).
- `push [REF]`: the branch's commits to origin/brawlonline, which `prod` asks for. Never forced; refused when origin
  has commits the branch lacks.
- `prod [REF] --yes`: only a commit on origin/brawlonline (its source is public) that staging pins (it was tested):
  the zip into the site's `training/` (sudo install), the live catalog backed up to /var/backups/pp-games/, its
  `training` set, both read back over HTTPS. Without `--yes` it says what it would do.
- `status [--json]`: the branch's tip, staging's pin, production's.

Nothing builds on the server: its tools are Windows-only, and building there would run whatever a push to the repo
puts in its Makefile on production. No CI is needed either; the pin's sha256 is what launchers trust.

## Practice in Training

`projectPunch_play { replay }`: `card_for_play(Some(path))` writes the `.brep` into `/Project+/replays/` (its own
file name, cleaned: `practice_name`) and its SD path into `/Project+/replays/autoplay.txt`, then the game boots. The
lab button empties the request, so one a game never took does not play later.

Auto-play (fork commit 0708104b, `src/menu/autoplay.h`): with a request, the boot menu opens Replays as soon as the
character select runs; the Vault waits until Brawl's own Vault has been idle for 45 frames (earlier, its exit
fields are reset as it opens and the launch does nothing), opens the replay list, finds the replay and plays it with
Takeover as the player set it. The Vault empties the file as it takes the request.

## Play from here

The replay viewer's seek bar has **Play from here**, left of Clip, for Project+ replays. Under the mouse it opens into
one part per player, their character ("Fox P1" when two play the same one; only "P1" when the window is too narrow). A click pauses the viewer and
starts Training Mode, which plays that replay, skims to the frame shown and stops there, paused, with that player
armed: A plays on as them, D-Left comes back to the same moment. The controls can be changed there as always (Start,
Takeover Controls).

- **Viewer and launcher** (`core/ui/src/ReplayOverlayUI.cpp`, `ReplayPlayback.h`, `use_playback_overlay.ts`). The
  viewer's status names the replay playing and its build (`armedReplay`); the launcher answers with `training` in the
  overlay file when Training Mode plays it (the same rule as Practice in Training). No `training`, no button: never
  live, in clip videos or in room watch. A click is `trainingRequest` `{seq, path, frame, port}` in the status, and the
  launcher does what Practice in Training does, with `start: { frame, port }`. Until the game is up the viewer says
  "Training Mode  Starting...". With nothing to play yet (not downloaded, an update, an error) the launcher comes to
  the front with its popup or message; the viewer allows that with AllowSetForegroundWindow, as the click was its own.
- **One game open, not two**: 3 seconds after Training Mode was started, as its window comes up, the launcher closes the
  viewer (`setup.rs` `VIEWER_KEPT`). Two would share the PC, and a controller that is no GameCube adapter's reaches
  both. It stays when nothing was started, or when the game closed again within those seconds. The viewer's process
  isn't used for Training Mode itself: that is another SD card and another boot.
- **On the card**: `/Project+/replays/autoplay-at.txt` beside `autoplay.txt`, "<frame> <port>" (the frame counted from
  the replay's first, as the bar's "Frame N"; the port 1-4), empty for Practice in Training. A pack that doesn't know
  the file plays the replay from its start.
- **In the pack** (fork `replay_takeover.cpp` `stepStartAt`): the burst its seeks use, up to 20 frames short of the
  takeover's pre-roll, then normal play to the frame, then its pause. Never in a replay's last second.
- **The skim runs unthrottled**: meanwhile the pack keeps 0x544D534B ("TMSK") at 0x80003EC0, and the emulator runs as
  fast as the PC can until it is gone (180 emulated seconds at most): LoadFastForward.cpp in Dolphin,
  `brawl_online_core_side.cpp` in EmissaryRecomp.
- **Ports**: a takeover saves its moment (D-Left) in the memory of the ports nobody plays on. Until then that was
  always port 4's, so a replay with a player on port 4, and one with three players, said "Save failed: out of memory"
  and had no moment to come back to (fork `bank_plan_core.h` `bankSparePort`).
- **The opponent after a takeover** ("Original Inputs", the default): they play the replay's inputs for 5 seconds at
  most. A hit or a blocked one ends that earlier, as their inputs no longer fit; then the game's own CPU (Match AI)
  plays them, and D-Left brings their inputs back. It was Training CPU, which stands still until its options are set.
  The replay's own hits don't count: the one they were in when taken over, and one in the first 20 frames, from a move
  already out (fork `replay_takeover_core.h` `kReplayOppAfterSlice`, `replayHitEndsInputs`). Without a limit they
  would stand still wherever the replay had them KO'd, or walk off the stage.

## The replay list

Training Mode's Replays opened Brawl's own Vault, whose replays are the Wii save's, shared by every game on it
(vBrawl's, Cobalt's...: a mod's replay with a mod fighter hangs P+), dated by the clock of the emulator that saved
them (EmissaryRecomp's starts at 2000-01-01), with an "SD Replays" list (Y) of card folders a player can't find.

With the launcher's card, that is one list instead:

- **Which replays.** Every play (lab button or Practice), `card_for_play` puts the newest 40 Project+ replays of
  the card's P+ release from the replay folders (Settings' folder and the extra ones, with their `YYYY-MM` month
  folders) in `/Project+/replays/` (`recent_replays`, `replay_pplus_release`: the INFO chunk's `build.gameBuild`
  starts `Project+:`, `build.pplus` is the release). The practiced replay is always among them. It keeps 32 MiB
  of the card free (a quarter of what is free, when less); only the practiced replay is refused for room ("Training
  Mode's SD card is full."). What it wrote is in `<folder>/replays.json`: it deletes only those files.
- **Pauses are left out of the card's copy** (2027-01-01, `without_pauses.rs`). The pack finds a replay's frame by the
  game's own frame counter, which stands still in a pause while the replay's frames go on: a replay with a pause in it
  (one of an offline game, Direct or a room) stopped there. The copy lacks those frames and START, its sizes are in
  `<folder>/replay-sizes.json`, and Play from here's frame is counted without them. The player's own file stays whole.
- **Offline games** (bug report #1278) are in the list as P1 to P4 and CPU; the pack puts the recorded match setup over
  its own (`brep_core.h` `applyOfflineSetup`), CPUs and their levels included, and they can be taken over like any other.
- **List mode.** `/Project+/replays/brawlonline.txt` on the card (`LIST_MARKER_PATH`) turns it on (fork
  `autoplay.h` `listMode`). Replays goes straight to a list of `/Project+/replays` only, without Brawl's Vault strip:
  each row is the players' Brawl Online names (`players[].displayName`), the length and the date the game started
  (`startTime` plus `utcOffsetMin`, the player's time zone when it was recorded), the detail line the characters and
  stage. B goes back to Training's character select with its menu open (`kPendingSeqTraining`).
- **Text.** Title "Replays", "N replays" (or "1 replay"), "No replays found.".

A card without the marker (a player's own SD card) keeps upstream's Vault and SD Replays.

The menu module's budget went from 140 to 148 KiB (auto-play, then the list), then 152 KiB (takeover controls). The replay module's
went from 80 to 82 KiB (Play from here).

## The replay menu's memory (bug report #1240)

The menu a replay's Start opens (and the characters' names on its HUD) needs its texts unpacked: 12.5 KB, and 51 KB of
descriptions once it is open. They go in StockResource, beside the stock icons, or in Network. Many added skins fill
StockResource (the report's icon file was 455,808 of its 475,136 bytes; Project+'s is 346,240), and a `.brep` replay
leaves Network under 6 KiB over the 0x110000 it keeps for costumes: Start did nothing, watching or playing ("replay
menu: open blocked (not installed)" in the log). Since fork commit 18ecda89 they go in FighterTechqniq then, whose only
other user is the recordings (909,064 of 1,153,632 bytes), and which savestates leave out.

A replay now starts on the player who recorded it (INFO `recorder.port`), not on the lowest port, often the opponent.
D-Pad Up and Down change the player, as does the menu's Take Over row.

## The Input Viewer in a launcher replay

Reported by @dandoesfx on Discord: no C-stick, X or R in replays. Fixed in fork commit e8c7e3c7.

- While a replay was watched, the pack's Input Viewer took no pad and drew one from the fighter's actions: a C-stick
  attack was the stick and A, every jump Y, every shield L. The .brep has the real pads, old ones too.
- It now reads the pads the replay player's last step played (`brepPlayerShownPads`, backend op 28), for every player
  who isn't a CPU in the match setup, and the Input History does too. `display::cpuPlayer` can't be asked in a replay:
  there it is everyone but the picked player.
- The DI Display reads the recorded pads too (fork commit 5d78df7a): while a replay was paused it read the
  controllers of whoever was watching, and drew a hit's path as if its player held nothing.
- It came with upstream's 608cb784 (2026-12-14), which took the pad away in every watched replay, for the Vault's.
- Brawl's own Vault replays keep no pads and are still drawn from the actions.

## Alternate stages in a replay

Until fork commit 5a931e30 every replay on one of Project+'s alternate stages (held L, R or Z on the stage select) was
played on the plain stage and said "Replay Desynced" at frame 96, the first one the pack compares.

- Project+'s stage lookup (`StageFiles.asm`, 0x8053E000) sets the alternate's buttons (0x800B9EA2) to 0 once it has
  picked. `launchBrepReplay` runs it twice: inside Brawl's match setup, and again itself, forced, after the setup
  block is patched. The buttons are written before each now.
- In a log: two `stageinfo/<name>.param` reads before "launched SD .brep", which must name the same file.
- A replay whose `asl` is 0x1000 had only START held: that matches no alternate, so it tests nothing here.
- To tell the pack's fault from the file's, play the replay in Brawl Online's own viewer and compare the frames'
  random numbers and fighters.
## Launch, speed and Start in a launcher replay (bug report #1279)

RAIN#835, launcher 0.2.84, pack bo11: Practice in Training reached the replay half the time, slowed down after a few
seconds, and Start flickered without opening the menu. Fixed in fork commit 0c99adac.

- **The launch waits for the Vault.** While it loads its files the Vault looks as it does when it is ready
  (work +0x1BF4 is 0). Then it sets that word to 2 for its fade-in, which overwrites an exit asked for before: the
  replay was launched and Brawl's own Replays screen stayed. Auto-play counted 45 idle frames, fewer than the load
  takes when each disc read needs 250 ms. `followVaultStart` waits for the end of the fade-in (8 seconds at most).
- **The savestate bank has room for two states with two players**, 12.2 MB instead of 7.0: it also takes what the
  replay's modules leave of their port's FighterResource (`bankSharesModuleHeap`). A state is 2.7 to 3.9 MB. With
  one that didn't fit twice, every frame made a copy (57 ms) that was refused: 17 frames a second, and no Retry or
  Return to Watch near the takeover. A refused one now waits for the next keyframe's time, 3 seconds later.
- **Start while paused.** Project+'s Debug Start Input writes 4 to the task scheduler's stop bits (+0xA) at every pad
  read with Start held, when they aren't 0. In a replay paused with Z that looked like someone else's pause
  (`pausedByOthers`).

## Takeover controls

A takeover used to play with the replayed player's controls (their tag's layout, recorded in the replay's port
values), so taking over a friend meant their controls, and Sarah took over her own G&W with tap jump on (the
replay's layout had the 0x80 flag byte her own "No Tap" tags don't). Sarah's choice (board card): her own name tag,
synced with the CSS's, picked once and used for every takeover.

- **Where.** The list's footer has `Y Controls: <tag>` (X too; C on a Nunchuk, the B trigger on a sideways Wii
  Remote, whose A is Takeover). It opens "Controls" in the same panel: CREATE NEW, "Replay's" (each player's
  recorded controls, as before), then the save's name tags, the one in use in gold. A selects, B goes back.
- **The tags** are Brawl's own, the list the CSS's name button shows (fork `shared/game/name_tags.h`:
  g_GameGlobal+0x28, 120 records of 0x124 from +0xE0, name at +0, 45-byte layout at +0x14, the same records our
  online plugin reads). Brawl keeps them as fullwidth characters ("ＮｏＴａｐ"); the list draws them as ASCII.
- **CREATE NEW** goes to Training's character select (the list's Back), where the name button makes a tag and sets
  its controls. Lifting the CSS's own name panel into the list was ruled out: it is part of the CSS's player area
  (its module and models are loaded only on the CSS, driven by its hand cursor), and the replay heap has ~170 KB
  to spare.
- **Kept** by the tag's name (not its slot) in `<MOD_PATCH_DIR>tm/takeover-controls.bin` (10 bytes, UTF-16BE);
  a tag no longer in the save is "Replay's".
- **Applied.** At launch the vault puts the tag's layout (checked as a replay's: `sanitizePortLayout`) in the SD
  .brep handoff (`hasTakeoverLayout`, `takeoverLayout`). At a takeover (`applyWiiTakeover`, every takeover and
  retry) `applyTakeoverControls` saves the controllers' layouts (g_PadConfig +0..+0xB4) and gives the controller
  that takes over the tag's (`ipPadConfig::setPlayer`, then the takeover's port maps again). Only that controller
  changes: the replayed players' inputs are converted with their own recorded layouts. Return to Watch and the
  replay's end put the layouts back (`restorePadConfigIfSaved`). Checked in Dolphin: controller 1's layout went
  from the replay's `...0202 80` to NTap2's `...0202 70` on takeover.
- **New text** (for review): "Controls", "Controls: %s", "CREATE NEW", "Replay's". "Select" and "Back" were there.

## Replays on Pokemon Stadium

Brawl's sqReplay puts the replay's extra modules in PokemonResource unless Pokemon are on and assist trophies off.
Pokemon Stadium (1) preloads its Pokemon into that heap, so P+TMM's replay of a game there ran out of it and hung
(`PkmKireihanaBrres`). The fork's `load_policy.cpp` puts them in AssistFigureResource whenever assist trophies are
off (as in every Brawl Online game).

## EmissaryRecomp: hooks in the pad thread's loop

P+TMM keeps the player's own controllers during a replay with a hook at 0x8002BA84, right after the pad thread's
call of `updateLow`. That loop (0x8002B9C4) never returns, so its translation runs for good, and a patched function
only goes to the interpreter at its next entry: the hook never ran, A never reached the takeover. Recomp
`brawlonline/pptmm-padloop` 78de925: after that call, when the word at 0x8002BA84 is not the disc's, the loop goes on
in the interpreter from there (every register is in ctx after a call). Checked: auto-play, then a held A takes P1,
as in Dolphin. It needs an EmissaryRecomp release before this ships.

## Checked

- Dolphin and EmissaryRecomp (harness): a card with the request boots `scBoot -> scReplay -> scMelee` (sqReplay)
  with no input; A held takes P1 (`takeover active (P1 <- port 1)`).
- A whole replay at uncapped speed in Dolphin: no desync, the match ends normally.
- `ppo-project-punch` tests (24): fresh card, update, Project Punch card converted, Practice (write, request,
  refusals), the newest replays of the release from the folders (mods' left out), offline play, the launcher's own pin.
- The list in Dolphin: the card's replays with names and dates, B back to Training, auto-play from it, a replay on
  Pokemon Stadium past its load.

## Not done

- Production's `training` pin (`training_release.py prod`, after pushing `brawlonline`), before the launcher with
  this is pushed: without it, the launcher's own pin (upstream v1.0.1-pre4) has neither auto-play nor the list.
- An EmissaryRecomp release with 78de925 (merged into `brawlonline/windows-build` as 3670b2a).
- The launcher was not run end to end; the store, endpoint and page pieces are tested apart.
- Seeking in a replay is P+TMM's: keyframes every 3 s, back to the last one only, forward by fast-forward.
