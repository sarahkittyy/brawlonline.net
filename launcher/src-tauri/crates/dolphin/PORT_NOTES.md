# ppo-dolphin: port notes

Work package 19 ("dolphin core"): `launcher/src/dolphin/manager.ts`, `instance.ts`, `setup.ts`,
`ipc.ts` and their tests. Done by three agents in turn (part A: the crate, `instance.ts`, the
manager's state and its first areas; part B: launching; part C: snapshot makers, the card migration,
setup/ipc and the traits other crates wait for). Kept current with every commit.

## Status

| TypeScript | Rust | Tests ported / total | Golden cases |
| --- | --- | --- | --- |
| `instance.ts` | `src/instance.rs` | 2 / 2 (`instance.test.ts`; 4 of the port's own, 1 unit) | none |
| `manager.ts` part A (see the table below) | `src/manager/` | 6 / 6 (`move_main_folder.test.ts`) | 41 steps (`manager.golden.ts`) |
| `manager.ts` part B (see the table below) | `src/manager/` | 5 / 5 (`plus_family_sd_card_jobs.test.ts` 3, `remove_project_plus.test.ts` 2) | 19 steps (`manager.golden.ts`) |
| `manager.ts` part C (card migration, snapshot makers: 1946-2497 but prepareSearchGames) | `src/manager/card_migration.rs`, `src/manager/snapshots.rs` | 5 / 5 (`one_card_migration.test.ts`) | 14 steps (`manager.golden.ts`) |
| `setup.ts`, `ipc.ts` | `src/setup.rs` (`setup`, `DolphinIpcHost`), `src/ipc.rs` (the 34 channel names, `DOLPHIN_EVENT`) | none in TypeScript | 50 steps (`endpoints.golden.ts`) |
| the other modules' traits of the manager | `src/for_others.rs` | none in TypeScript; 5 of the port's own (`tests/for_others.rs`) | |
| `snapshot_makers.ts` | dolphin_base `src/snapshot_makers.rs` (done there, with its 19 tests and golden) | | |

The stand-in program for Dolphin is the crate's bin `ppo-dolphin-stand-in` (`stand_in/main.rs`):
tests and golden scripts start it, never the real Dolphin. Its own arguments come before `--`:
`--out <file>` (writes `{argv, env, cwd}`), `--stderr <text>`, `--version <text>` (printed, exit 0,
when `--version` is in its arguments), `--online <dir>` with `--answer closing|in-game|none` (answers
quit_if_idle's request; a forced one is `closing`; exits after closing), `--linger <file>`,
`--sleep <ms>`, `--exit <code>`, `--edit <file>` with `--from <text> --to <text>` pairs (replaced in
the file as it starts, as Dolphin saves its settings). A copy the manager starts as its Dolphin
reads its own arguments from the lines of `stand-in.args` next to it.

## Design

- **One manager, a handle.** `DolphinManager(Arc<Inner>)`: clones are the same manager. Its methods
  are in files by area: `mod.rs` (state, events, hooks, the queries of lines 315-670), `closing.rs`,
  `to_game.rs`, `paths.rs`, `bundled.rs`, `configure.rs`, `moving.rs`, `pplus_files.rs`,
  `progress.rs`; part B's `playback.rs` (replays, renders, spectating), `netplay.rs` (Play),
  `emissary_launch.rs` (EmissaryRecomp as the game or the playback program), `other_games.rs`
  (mods, Project Punch, mods of Project+, the search's games), `cards.rs` (SD cards, the Brawl
  save, the plugin), `releases.rs` (Project+'s card and its older releases). Part C adds its own
  (snapshot makers, the card migration).
- **The single thread.** Every field of the class is in `State`, behind one `std::sync::Mutex`
  (`DolphinManager::state()`). It is taken for one run of synchronous code between two waits of the
  original and let go before any `.await`, any listener (`emit`), any callback (hooks, the Brawlback
  check, the launch gate, the replay path rebaser, the host) and any call into another crate that
  may call back. A read-then-write that the original does without a wait in between is done under
  one taking of the lock (e.g. `start_moving`, `install_bundled_dolphin`'s check-and-set).
  The listeners have their own lock (`Inner.listeners`), copied out before they are called, so a
  listener may subscribe, unsubscribe or call the manager. The progress throttle has its own lock,
  let go before its event is sent.
- **Promises in fields.** `bundledInstall`, `projectPlusInstall`, `modBootInstall`,
  `installFolderRescue`, the version probes and `cardMigration` are `Promise<T>` =
  `Shared<BoxFuture<'static, T>>` of a task that runs by itself (`deferred()` makes it, it is stored
  in the field under the lock, then `start()` runs it to its first wait, as an async function runs,
  and the rest on the runtime: `instance::start_now`). The task clears its own field when done, as
  the original's `.finally(() => this.x = null)` does. A failed install is `Err` inside the promise
  (shared, so `InstallError: Clone`).
- **The original's Mutexes.** `sdCardStarts` (a `Mutex` of async-mutex) is `Inner.sd_card_starts`,
  a `tokio::sync::Mutex<()>` held across the start's awaits (that is its job); nothing that takes it
  takes `state` across a wait. `netplayStarts` and `plusFamilyStarts` (repeat_play.ts `SharedStart`)
  are dolphin_base's `SharedStart`, in `Inner`, not in `State`, as they hold running starts.
- **Async recursion.** `installDolphin` may move the game files out of the install folder, and a
  move starts `installDolphin` again: `finish_game_files_move` calls it through a boxed future
  (`install_dolphin_boxed`).
- **Errors.** The manager's error is dolphin_install's `InstallError` (`ManagerResult<T>`): it has
  the original's classes (`GameFilesMoveError`, `DiskSpaceError`, `MainFolderError`, ...) as kinds,
  Node's `code`/`path`, and `name()`. A log line of `String(err)` is `error_text` (`<name>: <message>`).
- **`vi.spyOn(manager, ...)`** of the tests is `TestHooks` (`set_test_hooks`, doc-hidden):
  `bundled_dolphin_ready` and `install_dolphin`, used by every caller, the manager's own included.
- **Electron** is `AppInfo` (app's values: paths, isPackaged, version, platform) and the
  `DolphinHost` trait the app implements (`process.env`, `dialog.showMessageBox`).

## manager.ts methods

State: P = ported, T = proved by ported tests, G = proved by golden runs.

| Line | Method | Part | Rust | State |
| --- | --- | --- | --- | --- |
| 315 | constructor (all fields) | A | `DolphinManager::new`, `State` | P |
| 325 | followRoomWatchClips | A | `follow_room_watch_clips` | P |
| 355 | clipResolution | A | `clip_resolution` | P |
| 360 | get renders | A | `renders` | P |
| 372 | setLaunchGate (+ launchGate) | A | `set_launch_gate`, `launch_gate` | P |
| 384 | setBrawlbackMatch | A | `set_brawlback_match` | P |
| 389 | _assertNoBrawlbackMatch | A | `assert_no_brawlback_match` | P |
| 403 | closeNetplayForBrawlback | A | `close_netplay_for_brawlback` | P, G |
| 412 | closeNetplayForSwitch | A | `close_netplay_for_switch` | P, G |
| 416 | _closeNetplayOnPurpose | A | `close_netplay_on_purpose` | P, G |
| 453 | setEmissary | A | `set_emissary` | P |
| 458-508 | isNetplayRunning, runningOtherGame, runningPlusFamily, handOffRefusedBy, runningCatalogId, isBusy | A | same names | P, G |
| 530 | closeNetplayIfIdle | A | `close_netplay_if_idle` | P, G |
| 550 | closeNetplayForQuit | A | `close_netplay_for_quit` | P, G |
| 574 | isEmissaryRunning | A | `is_emissary_running` | P |
| 583 | netplayOpenMessage | A | `netplay_open_message` | P, G |
| 595 | closeNetplayForOtherGame | A | `close_netplay_for_other_game` | P, G |
| 618 | closeEmissaryForUpdate | A | `close_emissary_for_update` | P |
| 639 | _closeEmissary | A | `close_emissary_instance` | P |
| 649 | _inputDelayForGame | A | `input_delay_for_game` | P |
| 661 | inputDelayForRunningGame | A | `input_delay_for_running_game` | P |
| 671-753 | sendInputDelayToGame, sendInputDisplayToGame, writeQuickChat, sendRankDisplayToGame, sendClipHotkeyToGame, sendChatSettingsToGame | A | same names | P, G |
| 763-800 | netplayUserFolder, netplayOnlineDir, netplayFolder, _pathEnv, getDolphinExecutablePath, dolphinToolPath, getInstallation | A | same names (`with_path_env`) | P, T, G |
| 817 | installDolphin | A | `install_dolphin` | P, G (switched to a mod with its files in place; playback; a bundle without its manifest) |
| 899-968 | isPlaybackOpen, playbackStatus, writePlaybackChat, writePlaybackSpectators, setPlaybackOverlay, addReplayMarks, closePlaybackDolphin, spectateDir | B | `playback.rs`, same names | P, G (isPlaybackOpen, closePlaybackDolphin with nothing open) |
| 970-1013 | launchPlaybackDolphin, launchRenderDolphin, _renderInstallation, _renderUserFolder | B | `playback.rs` (`RenderHandle` is the render queue's `RenderDolphin`) | P, G (no disc) |
| 1013-1253 | _launchPlaybackDolphin (and the instance it starts: `start_playback_instance`) | B | `playback.rs` | P, G (no disc) |
| 1254-1270 | launchNetplayDolphin, replaceProjectPlusCard | B | `netplay.rs` | P |
| 1289 | _launchNetplayDolphin | B | `netplay.rs` | P |
| 1440-1630 | _writeCoreConfig, _emissaryPlayback, _launchEmissary | B | `emissary_launch.rs` | P |
| 1638 | launchModsDolphin | B | `other_games.rs` | P, G (offline in the stand-in, refused while open, closed with its callback) |
| 1721-1733 | pplusReleaseVersion, netplayLauncherDol, plainSdCardImage | B | `other_games.rs` | P, G |
| 1743 | launchProjectPunch | B | `other_games.rs` | P, G (no disc) |
| 1844 | launchPlusFamilyDolphin, _launchPlusFamilyDolphin (2542) | B | `other_games.rs` | P, G (files missing, not a supported card) |
| 1871 | gameSwitchRequest | B | `game_switch_request` | P, G (nothing open; open without a status) |
| 1895 | _onlineGameSetup | B | `online_game_setup` (pub: the snapshot makers use it) | P, G (nothing set up) |
| 1946-2052 | startCardMigration, _oneCardPerGame, _onePPlusCard | C | `card_migration.rs` (`start_card_migration` answers the promise) | P, T, G (copies without a FAT read: unfinished, card gone, card changed, a file, P+'s without a manifest, of another variant, of a changed card, of a card that is no FAT image, a manifest path that is no text; own games released; the recomp's last-name link) |
| 1946, 2118-2496 | startSnapshotMakers, _snapshotRequest, _cardFolder, _snapshotTargets, _lastSearchKeys, _snapshotInputs, _makeDolphinSnapshot, _makeEmissarySnapshot | C | `snapshots.rs` (the makers are dolphin_base's `SnapshotMakers`) | P, G (a request with nothing open, last search keys with odd files, targets with nothing set up, inputs with and without a Dolphin); the makers' runs are not proved (they boot a game) |
| 2498 | prepareSearchGames | B | `prepare_search_games` | P, G (no games; games not set up, a colour) |
| 2677 | configureDolphin | A | `configure_dolphin` | P, G |
| 2738 | reinstallDolphin | A | `reinstall_dolphin` | P, G (refused while open) |
| 2773-2905 | moveGameFiles, _moveGameFiles, _assertCanMoveGameFiles, _relocateGameFiles, _finishGameFilesMove, _rebasePaths, setReplayPathRebaser, moveMainFolder, _moveMainFolder | A | `moving.rs` | P, T (moveMainFolder), G |
| 3031-3087 | _launcherInstallFolder, _gameFilesInInstallFolder, _moveGameFilesOutOfInstallFolder, _assertNotMoving | A | `paths.rs`, `moving.rs` | P |
| 3097-3139 | ensureNetplayUserFolder, _withProgress, cachedDolphinVersion, _cachedVersion, _assertBrawlOnlineDolphin | A | `paths.rs` | P |
| 3182 | _otherReleaseBundledDolphin | A | `other_release_bundled_dolphin` | P |
| 3219-3288 | _installBundledDolphin, bundledDolphinReady, _repairBundledDolphin | A | `bundled.rs` | P, G (but _repairBundledDolphin) |
| 3305 | _ensureProjectPlusFiles | B (reached by A) | `pplus_files.rs` | P |
| 3353 | projectPlusRemoved | B (reached by A) | `project_plus_removed` | P, T, G |
| 3364 | removeProjectPlus | B | `releases.rs` | P, T, G (refused while open; removed) |
| 3410-3442 | getProjectPlus, removeCardWithEmissaryLinks, _emissaryCardLinks | B | `releases.rs` | P, T (_emissaryCardLinks) |
| 3445-3493 | _switchedToMod, _ensureModBootFiles, _pplusRelease, _keepCrashLog | B (reached by A) | `pplus_files.rs` | P, G (_keepCrashLog) |
| 3517-3576 | _ensureBrawlSave, _checkBrawlSave, _loadOnlinePlugin | B | `cards.rs` | P |
| 3577 | pplusVersions | B (reached by A) | `pplus_versions` | P |
| 3594-3625 | _stopPlayback, _releaseCard | B | `playback.rs`, `cards.rs` | P |
| 3632-3734 | pplusVersionStates, _takeFilesFromAsideCard, preparePPlusRelease | B | `releases.rs` | P, T (pplusVersionStates) |
| 3740-3983 | _findPlusFamilyCard, _cardJob, gamesFolder, isDownloadedCard, _gamesShared, _waitCardMigration, _preparePlusFamilySdCard, _copyPlusFamilySdCard, _plainDownloadedCard | B | `cards.rs` | P, T (_preparePlusFamilySdCard, _cardJob, isDownloadedCard) |
| 3991-4170 | _resolveReplayTarget, decideReplayRelease, decideRenderReleases, removePPlusRelease | B | `releases.rs` | P, G (replays without a header) |
| 4178 | _installOnlinePlugin | B | `cards.rs` | P, G (no card, not required) |
| 4228-4333 | _getIsoPath, importConfig, _updateDolphinSettings, _updateLauncherSettings, _updateLauncherSetting | A | `configure.rs` | P, G |
| 4335-4357 | _onStart, _onProgress, _onComplete | A | `progress.rs` | P, G |
| 4366-4425 | GameFilesMoveResult, MainFolderMoveResult, isInside, fileId, defaultGameFilesTarget, confirmAdoptGameFiles | A | `moving.rs` | P, G, T (fileId: the EmissaryRecomp links) |

Every method of manager.ts is ported.

## setup.ts

`setup(registry, events, manager, host)` registers the 34 handlers of setup.ts in its order, sends
every manager event as `dolphin_dolphinEvent`, and gives the manager back (setup.ts answers
`{ dolphinManager }`). `DolphinIpcHost` is what it took from Electron: `open_path`
(`shell.openPath`) and `install_rosetta` (dolphin_base's `install_rosetta_elevated` by default).
The handlers print what setup.ts prints with `console.log` ("configuring dolphin...") to stdout.
`getPPlusVersions` and `removePPlusRelease` run on a blocking thread of the runtime (see Needs from
others: dolphin_install's `PPlusVersions::states` future is not `Send`).

## Golden

`tests/golden/manager.golden.ts` runs the real `DolphinManager` with the real TypeScript
`SettingsManager` (electron-settings in memory, Electron stood in for with AppInfo::for_tests's
folders) and the stand-in as Dolphin; `tests/golden_manager.rs` replays the 60 steps on the Rust
manager with the real Rust `SettingsManager` and compares, per step: the answer or the error (name
and message), the events in order, the log lines, the message boxes, the stand-ins called
(installDolphin, bundledDolphinReady, the replay path rebaser), 13 settings, and every file under
the scratch folder with its text. The script gives the same file twice in a row.

- Moves (20 steps): the Brawl Online folder moved, already there, moved again; a folder with other
  things; the player's replay folder kept; a Replays folder that has things; inside the replay
  folder; game files there not taken and taken (dialog answers 1 and 0); nothing to move and again;
  the game files moved (an executable setting inside them cleared), already there, inside them,
  back to the default, the default again, a folder with other things, a copy in the default not
  taken and taken; the install folder of a packaged launcher refused for both.
- Closing and the running game (11 steps): every closing with nothing open and the sends then; the
  netplay Dolphin started by Configure (User folder seeded, Dolphin.ini written); input delay,
  input display, rank display, clip hotkey, chat settings and quick chat written to the running
  game; close if idle when it closes; close if idle and for another game when it is in its game;
  quit (forced) when in its game; a switch when it does not answer (ended: exit code null); a
  Brawlback match; Reset while open (refused) and a second Configure while open; a crash (exit 3,
  its log kept, the settings it saved in Dolphin.ini taken back into the launcher's); Configure's
  playback Dolphin.
- The bundled Dolphin (6 steps, packaged): installed with its progress, done already, its executable
  gone (installed again), a newer bundle over an older install, a bundle without its manifest, and
  that again.
- The set-up (3 steps): installDolphin with a bundle without its manifest (logged, DOWNLOAD_COMPLETE
  without a version, the error thrown); switched to a mod whose share of Project+'s files is in place
  (the bundle installed, the User folder seeded, the save template copied, the version probe's
  second DOWNLOAD_COMPLETE); the playback Dolphin (its version from the cache).
- Launching (19 steps): replays without a header (play, render, render on the current release);
  the search's list with no games and with games not set up (search-games.json, the log); the game
  switch request with nothing open; the release Play is on and its files; a mod of Project+ whose
  files are missing and one whose card is not a supported release (User folder seeded, settings
  written); Project Punch without a disc; importConfig of another Dolphin; an Other Games game
  offline in the stand-in (its command line with the NAND folder, the template saves cleared), a
  second start refused, both moves refused ("Close Dolphin first."), Remove on Project+ refused,
  the game switch request without a status, its close (CLOSED, the log, its close callback); a
  replay without a disc; closing a playback Dolphin that is not open; Remove on Project+ (removed.json).

- The card migration (6 steps) and the snapshot makers' queries (8 steps): see the method table.

`tests/golden/endpoints.golden.ts` runs setup.ts itself (`setupDolphinIpc`) with the real manager and
SettingsManager, ipcMain and the windows stood in for, `fetch` offline and Node's sockets throwing;
`tests/golden_endpoints.rs` invokes the same 50 payloads through the Rust `Registry` and compares the
answer as the bridge sends it (or the rejection's `String(err)`), the events sent to the windows (the
settings' too), the folders opened, the log lines and every file, per step. installDolphin and
bundledDolphinReady are stand-ins (a move calls them; the real ones get Project+'s files). Steps: the
paths of both types; settings folders opened (the User folder seeded); the play key stored, checked
(same, keys in another order, another key, not an object), removed twice; the Brawl Online folder
moved, already there, onto a file; highlights played with `updateOnly`; renders of nothing and of a
replay that is not one; the playback overlay set and cleared; render jobs and a cancel of none;
missing DLLs; the Project+ versions offline, an older release removed, Project+ removed; close if
idle; the search's games (none, not set up); the switch request; a room joined in-game (not a code,
nothing running), room launches (a ruleset that is not one, not a code, cancels of another's and
none, a launch and its cancel); the chat key (read, set, refused keys); Rosetta; Configure until it
closes. One answer differs and the test expects the Rust text (see Deviations: the move onto a
file).

Not invoked by the endpoints golden: downloadDolphin, softResetDolphin, hardResetDolphin,
preparePPlusRelease, getProjectPlus, launchNetplayDolphin, replaceProjectPlusCard, viewSlpReplay,
and playHighlights/renderHighlights that play or queue: each gets Project+'s files (a download).

Not covered by a golden run: everything that gets Project+'s files (it downloads its release from
GitHub; the scripts never do): Play booting the game, a replay or render with a disc, Project
Punch with a disc, a supported mod of Project+ (it also needs a real FAT card), preparePPlusRelease,
pplusVersionStates (it reads the hosted versions index); EmissaryRecomp (play, playback, closing);
the move refusals while a Project+ download or a render runs; a replays move that fails half-way;
old files that cannot be deleted; `_repairBundledDolphin` with a broken install.

## What is left

Every method, setup.ts, ipc.ts and the traits are ported. Left: golden steps of the launch paths
that need Project+'s files, which no golden run has yet (the "Not covered" list above). The next
step, exactly:

1. In `manager.golden.ts` (and the same in `golden_manager.rs`), a section `installed()` on a
   fresh folder with the stand-in as Dolphin (`PPO_DOLPHIN_PATH`, `PPO_DOLPHIN_USER_TEMPLATE` as
   `closing()` sets them) and a made-up installed Project+ v3.2.1, so that
   `missingProjectPlusFiles` (install/pplus_release.ts) answers nothing and nothing is downloaded:
   `<userData>/netplay/User/Wii/sd.raw` a FAT image with a `/Project+` folder (the script makes it
   with the TypeScript FAT writer one_card_migration.test.ts uses, the Rust test with
   ppo-brawl-assets' `fat32_writer`; both write the same bytes only if the writer is the same:
   compare the tree's card as "<card>" and not its bytes), the two DOLs
   `User/Launcher/Project+ Netplay Launcher.dol` and `... Offline Launcher.dol`,
   `<userData>/netplay/pplus/pplus.json` `{"version":"v3.2.1"}` and
   `<userData>/netplay/pplus/NetplaySave/` with one file. `TestHooks.load_plugin` (and the script's
   `vi.mock` stand-in, as `plus_family_sd_card_jobs.test.ts` does) gives the plugin; `fetch` offline.
2. Steps: Play (`launchNetplayDolphin`) without a disc set (the error), then with a made-up disc
   file as `isoPath` (the stand-in's command line and environment, the card's plugin files, the
   CLOSED event); a replay with that disc (`launchPlaybackDolphin`: the comm file, the command
   line); a render (`launchRenderDolphin` through the render queue: the render User folder, its
   command line); the move refusals while a render runs ("Wait for the videos being rendered to
   finish first.") and while `projectPlusInstall` is set (set it through a download that a
   stand-in `fetch` holds open: the refusal text, then let it fail); `_repairBundledDolphin`
   with a packaged bundle whose executable is gone (as `bundled()` makes it).
3. EmissaryRecomp launch and close need an EmissaryRecomp stand-in (`set_emissary` with
   `EmissaryOptions` pointing at a copy of the stand-in as its program): Play with
   `playProjectPlusWith: "emissary"`, its CLOSED event, `closeEmissaryForUpdate` while it runs.
4. Then the endpoints golden can take downloadDolphin, softResetDolphin, hardResetDolphin,
   launchNetplayDolphin, viewSlpReplay and playing/queuing highlights on the same made-up install.

## Needs from others

- **The app (`DolphinHost`)**: `show_message_box(MessageBoxOptions) -> u32` as
  `dialog.showMessageBox` on the focused launcher window, else the first, else none
  (`confirmAdoptGameFiles`, the replay's play-anyway question with its `title`); its
  `on_window` says whether manager.ts passes a window as the box's parent (`confirmAdoptGameFiles`:
  true, the focused launcher window else the first, free-floating only when there is none; the
  play-anyway question: false, `showMessageBox(options)` with no window): the app parents the box
  by this field, not by whether it has a title; and `env(name)`
  (`process.env`; the default reads the process's). Also `search_game_art_host()`: Electron's
  `net.fetch` and `nativeImage` for a search game's picture (dolphin_base `SearchGameArtHost`); the
  default answers None, and then no picture is kept.
- **dolphin_install**: `fsx::mkdir_p` (used by `move_game_files`) is `create_dir_all`, whose error
  names the folder it could not make with EEXIST where Node's `mkdir(..., { recursive: true })`
  names the file in the way with ENOTDIR (the Brawl Online folder moved onto a file: "ENOTDIR: not
  a directory, mkdir '<file>'"). spectate's `js::mkdir_recursive_sync` makes folders as Node does.
- **dolphin_install**: `PPlusVersions::states()`'s future is not `Send` (it holds an iterator of
  closures across an await); collecting `listed` into a `Vec` first would let setup.rs await it on
  the runtime instead of a blocking thread.
- **dolphin_base**: `DolphinNetplayClosedEvent.exit_code` and `DolphinPlaybackClosedEvent.exit_code`
  are `Option<i32>`; a Windows exit code is a DWORD (a crash is 3221225477), which Node reports as
  is. The port casts (`closed_code`), so such a code wraps to a negative number until the type is
  `Option<i64>` (or `JsNumber`).
- **The traits other crates wait for are implemented on `DolphinManager`** in `src/for_others.rs`
  (this crate depends on each; none depends on it): dolphin_mods `ModsDolphin` and
  `ModsDolphinSetup`, dolphin_games `GamesDolphin`, brawlback `BrawlbackDolphin`, emissary
  `EmissaryDolphin`, game_assets `DolphinManagerForGameAssets`, main `GameDataDolphin` and
  `DolphinManagerForMain`, project_punch `PunchDolphin`, settings `DolphinManagerForSettings` (its
  `get_installation` answers `SettingsInstallation`, this crate's newtype of dolphin_install's
  installation, for `DolphinInstallationForSettings`), spectate `SpectateDolphin`. The app passes
  `Arc::new(manager.clone())` to each setup (`tests/for_others.rs` checks every one is implemented
  and the calls not proved elsewhere). No trait is left to the app.
- **The app** wires what has no trait: social's closures (`is_netplay_running`,
  `running_plus_family`, `running_other_game`, `netplay_online_dir`, `is_playback_open`,
  `playback_status`), replays' (`spectate_dir`, `netplay_online_dir`, `set_replay_path_rebaser`, the
  PLAYBACK_STATUS events through `subscribe`, `follow_room_watch_clips`, `set_replay_marks`), main's
  `is_busy` and `set_launch_gate`, game_assets' `set_project_plus_look`, emissary's `set_emissary`,
  the shutdown (`is_netplay_running`, `close_netplay_for_quit`, its failure logged "Could not close
  the netplay Dolphin on quit:"), `start_snapshot_makers` 60 s after ready, and
  `dolphin::setup::setup` with a `DolphinIpcHost`.
- **project_punch**: `PunchDolphin::pplus_release_version` answers a `String`, but the original's
  `pplusReleaseVersion()` throws when the test mode file cannot be read; the impl answers the pinned
  release's version then. A `Result` there would carry the error.
- **dolphin_base**: `DolphinError` has no `name`, so settings' and game_assets' rejections of a
  manager error read "Error: <message>" where the original's has the class's name
  (`GameFilesMoveError` and `DiskSpaceError` are the ones a settings call can meet).

### What other crates waited for (from their PORT_NOTES; done in part C, see above)

Their final traits also have brawlback's `BrawlbackDolphin` and dolphin_mods' `ModsDolphin` and
`ModsDolphinSetup`.

- settings: `DolphinManagerForSettings` (get_installation, input_delay_for_running_game,
  send_input_delay_to_game, send_input_display_to_game, send_rank_display_to_game,
  send_clip_hotkey_to_game, send_chat_settings_to_game, write_quick_chat, install_dolphin,
  subscribe_events, is_netplay_running, is_emissary_running, netplay_online_dir) and
  `DolphinInstallationForSettings` (user_folder, add_game_path, set_default_iso, update_settings).
- spectate: `SpectateDolphin` (spectateDir, netplayOnlineDir, writePlaybackChat,
  writePlaybackSpectators, launchPlaybackDolphin(id, comm, {pplusRelease}), playbackStatus,
  isPlaybackOpen, closePlaybackDolphin).
- main: `DolphinManagerForMain` (the two User folders, Brawlback's, EmissaryRecomp's UserData
  folders, the render User folder, each type's executable and cached version, describeSdCard of
  the netplay card), `isBusy` for AppUpdater's busy check, and the launch gate calling
  AppUpdater's assert_up_to_date (`set_launch_gate`).
- game data / game_assets: bundledDolphinReady, dolphinToolPath, netplay_sd_card_image,
  ensure_netplay_user_folder, on_dolphin_event (`subscribe`), project_plus_look keep/refresh
  (`set_project_plus_look`).
- games: netplayFolder, runningCatalogId, set_game_releases, startCardMigration (part C).
- project_punch: netplayFolder, plainSdCardImage, pplusReleaseVersion, removeCardWithEmissaryLinks,
  launchProjectPunch(card, onClosed) (all ported by part B: `pplus_release_version` answers a
  `ManagerResult`, `remove_card_with_emissary_links` takes the removal as a future).
- emissary: netplayFolder, dolphinToolPath, isEmissaryRunning, netplayOnlineDir,
  closeEmissaryForUpdate.
- social (Discord): is_netplay_running, running_plus_family, running_other_game,
  netplay_online_dir, is_playback_open, playback_status.
- replays: spectateDir, netplayOnlineDir (RoomWatch), setReplayPathRebaser, PLAYBACK_STATUS events,
  followRoomWatchClips, replayMarks (`set_replay_marks`).
- app shutdown (app/PORT_NOTES.md section 7): BeforeQuit closes the netplay Dolphin
  (is_netplay_running, close_netplay_for_quit; a failure logged "Could not close the netplay
  Dolphin on quit:"), the snapshot makers 60 s after ready (part C), play_replay_and_show_stats.

## What parts B and C must know

- Part B is done: `stubs.rs` is gone, `renders()` gets `launch_render_dolphin`'s `RenderHandle`.
  Part C's snapshot makers call `online_game_setup(id, shown)`; `prepare_plus_family_sd_card` and
  `install_online_plugin` are there for the card migration. A close callback is `OnClosed` (a
  future answering `ManagerResult<()>`, its failure logged as the original logs it).
- `TestHooks` has `load_plugin`, `card_online_files`, `prepare_card_in_place` (the `vi.mock`s of
  sd_card / sd_card_in_place) and `pplus_versions_fetch` (the versions store's fetch: set it in any
  test that reaches `pplus_versions().index()`, or the test reads the hosted index).
- Never call a method that takes the lock inside an expression that still holds `self.state()`
  (`check_state(self.state().x, self.netplay_open_message())` deadlocks: bind the value first).
- Every field is in `State` already (playback maps as `Vec<(String, _)>` with `map_set`/`map_get`/
  `map_delete`, `netplay_*`, `plus_family_sd_card_jobs`, `card_migration`, `snapshot_*`,
  `aside_cards_read`, ...). Take `state()` only between waits; copy what is needed out.
- Use `deferred()` for a promise stored in a field (store, then `start()` outside the lock);
  `instance::start_now` for a fire-and-forget async listener.
- `sd_card_starts`, `netplay_starts`, `plus_family_starts` are in `Inner`, ready for launching.
- Log a thrown error as `error_text(&err)`; turn a settings save error with `settings_error`; a
  dolphin_base error with `closing::from_dolphin`.
- Left for part B/C: ppo-dolphin-games' `gameReleases` hook now answers
  `GamesResult<Vec<KeptRelease>>`, and `KeptRelease.reason` / `.at` are JSON values. The
  manager's `GameReleasesFn` (mod.rs) still answers `ManagerResult<...>`: whoever sets the hook
  (setup, part C) or reads it (replay release choice, part B) maps the games error into an
  `InstallError` with the same name and message (or changes the alias).
- `rebase_paths` uses dolphin_install's `try_rebase_settings`: a manual clip that is null or has
  no text `path` fails the move with the original's TypeError.
- A committed binary fixture whose ending is not `.gz`/`.zip`/`.sqlite`/`.dat` needs a line in
  `launcher/src-tauri/.gitattributes`.
- `configure.rs::closed_code` turns an exit code into the CLOSED event's `i32` (see Needs from others).
- Tests: `TestHooks` stands in for `vi.spyOn(manager, "installDolphin" | "bundledDolphinReady")`;
  add hooks there for other spied methods. The stand-in program and `tests/golden_manager.rs`'s
  `Run` harness can be reused for launching goldens.

## Looks wrong in the original

- `configureDolphin`'s `instance.on("error", (err) => { log.error(err); throw err; })`: the throw
  happens inside an EventEmitter listener, so it is an uncaught exception in the main process, not
  a rejection of `configureDolphin`. The port logs and does not throw. The same listener in the
  playback, netplay, mods, Project Punch and mod-of-Project+ starts: logged, not thrown.
- `_launchPlusFamilyDolphin` handles an EmissaryRecomp answer other than `started` ("Could not start
  ... in Emissary (...)"), but `_launchEmissary` only ever answers `started` or a fallback: the
  branch is unreachable (ported as a comment).
- `remove_project_plus.test.ts` calls `pplusVersionStates`, which fetches the hosted Project+
  versions index: the test reads a real server (offline it falls back to the file on disk). The
  Rust test gives the store a fetch that answers as offline.
- `decideReplayRelease`/`decideRenderReleases` resolve the replays with `Promise.all` and one
  shared `modCache`: two replays of the same mod both miss the cache and look for its card twice.

## Deviations

- instance.rs: the program name is always quoted by Rust's std on Windows (libuv quotes it only when
  needed); the job object is assigned right after the spawn (libuv creates the process suspended and
  assigns it first); stdout is read and dropped (Node buffers it); a status file that is an array or
  has wrong types reads as no status.
- Log lines of errors have no stack (electron-log writes the stack of an `Error`).
- `Map`s of the class (playback instances, releases, engines, render settings) are `Vec`s in insertion
  order (`map_set` keeps a key's place, as `Map.set` does).
- `exit_code` of a CLOSED event: see "Needs from others".
- `moveGameFiles`/`moveMainFolder` clear `movingGameFiles` also when the caller drops the future
  (a JavaScript promise cannot be dropped).
- `_resolveReplayTarget` runs for one replay after another (the original runs them at once): the
  answers are the same, and a mod's card is looked for once (see "Looks wrong").
- `launchPlaybackDolphin` takes the request as a JSON map (its keys keep their order); the
  `commandId` it adds to a request without one is set in the manager's copy, where the original
  writes it into the caller's object.
- `find_mod_textures` and `find_playback_textures` answer None for any failure, so the original's
  warnings for a failed look ("Could not look for the mod folder's HD textures: ...") never appear.
- Without `DolphinHost::search_game_art_host`, a search game's picture is not kept (no warning).
- The play-anyway question's listener holds a weak reference to its playback instance (the
  original's closure keeps it alive).
- `pplus_versions()` takes `TestHooks.pplus_versions_fetch` as the store's fetch when set (tests only).
- setup.rs: a payload that is not what ipc.ts types is refused by the registry with its own text
  ("<channel>: the payload is not what the endpoint takes: ..."), where setup.ts goes on with it: a
  `dolphinType` other than "netplay"/"playback" (the original takes it as playback's), a playback
  overlay without `toasts`. A `reason` of preparePPlusRelease other than "replay"/"download" is none.
- The Brawl Online folder moved onto a file: "EEXIST: file already exists, mkdir '<file>\Brawl
  Online\Game Files'" where the original says "ENOTDIR: not a directory, mkdir '<file>'" (dolphin_install,
  see Needs from others).
- `_cardJob`: a waiter whose job ended yields until the job's own task has taken its entry out of
  the map (in the original the job's `finally` runs a tick before any waiter goes on; without the
  yield a waiter could read the finished entry again and again on its thread, and a test hung one
  run in five).
- The card migration: a file of a copy's manifest whose path or hash is not text fails the copy with
  "A file of the copy's manifest has no path or hash" (the original compares whatever is there).
- The snapshot maker's Dolphin is started with CREATE_NO_WINDOW only (Node's `windowsHide` also asks
  for SW_HIDE); its NAND copy follows links (Node's `cp` copies a link as a link); a spawn failure's
  message is built from the error's code as Node words it.
- for_others.rs: a mod build given as JSON (`ModsDolphin::launch_mods_dolphin`,
  `ModsDolphinSetup::launch_plus_family_dolphin`) that does not read as dolphin_mods' `ModBuild`
  fails with a TypeError "Not a mod build: ..." (the original reads its fields as they are), and
  `set_mod_builds` leaves such builds out. Spectate's `comm` that is not an object is an empty
  request. A manager error reaches settings and game_assets without its name (Needs from others).
- checkPlayKeyExists: a play key file that is not JSON is logged with serde's parse error text, not V8's.
- renderHighlights: a request without `names[0]` names the video "" (the original's `undefined`).
