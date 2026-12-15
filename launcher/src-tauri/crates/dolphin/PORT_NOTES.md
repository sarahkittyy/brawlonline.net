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
| `setup.ts`, `ipc.ts` | `src/setup.rs` (`setup`, `DolphinIpcHost`), `src/ipc.rs` (the 34 channel names, `DOLPHIN_EVENT`) | none in TypeScript | 77 steps (`endpoints.golden.ts`); 1,492 payloads (`payload.golden.ts`) |
| the launch paths (manager.ts 960-1630, 2676-2770, 2810-2910, 3097-3350, 3440-3580, 4170-4310) | `src/manager/` | | 57 steps (`launch.golden.ts`) |
| the other modules' traits of the manager | `src/for_others.rs` | none in TypeScript; 5 of the port's own (`tests/for_others.rs`) | |
| `snapshot_makers.ts` | dolphin_base `src/snapshot_makers.rs` (done there, with its 19 tests and golden) | | |
| `maker_process.ts` (main 62e1ff958) | `src/maker_process.rs`, used by `src/manager/snapshots.rs` | 4 / 4 (`tests/maker_process.rs`; 2 of the port's own with the stand-in as a real maker) | none (no input to output) |
| `leftover_makers.ts` (main 96f76e1c7), manager.ts `_clearLeftoverMakers` | `src/leftover_makers.rs`, `snapshots.rs` `clear_leftover_makers` | 3 / 3 (`tests/leftover_makers.rs`; 1 of the port's own: a stand-in killed as a leftover) | `leftover_makers.json`: 331 parsePs inputs, 39 leftoverMakers cases (Windows paths), one deleteOversizedLogs tree |

The stand-in program for Dolphin is the crate's bin `ppo-dolphin-stand-in` (`stand_in/main.rs`):
tests and golden scripts start it, never the real Dolphin. Its own arguments come before `--`:
`--out <file>` (writes `{argv, env, cwd}`), `--stderr <text>`, `--version <text>` (printed, exit 0,
when `--version` is in its arguments), `--online <dir>` with `--answer closing|in-game|none` (answers
quit_if_idle's request; a forced one is `closing`; exits after closing), `--linger <file>`,
`--sleep <ms>`, `--exit <code>`, `--edit <file>` with `--from <text> --to <text>` pairs (replaced in
the file as it starts, as Dolphin saves its settings), `--play <file>` (plays replays: for each new
`commandId` of the comm file, `-i` or `BRAWL_ONLINE_REPLAY_COMM`, it writes `<comm>.status.json`
`{commandId, playing: true}`, until the file is there), with `--refuse <error>` (asks for play
anyway, `needsPlayAnyway` with the error, unless the id ends in "+anyway") and `--render
ended|error` (a render request: the video written to `output` and its state, or the error). `--exit`
takes a DWORD as Windows has it (3221225477). `--out` is not written on a `--version` probe. A copy
the manager starts as its Dolphin reads its own arguments from the lines of `stand-in.args` next to
it (then all its command line is the launcher's).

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
- **File deletes, renames and copies** are libuv's (ppo-common's `node_fs`: `rm`, `unlink_path`,
  `rmdir_path`, `rename`, `copy_file`, `copy_file_sync`; removeTree is `remove_tree_node`): the
  instance's hand-off files, the card migration, Remove of Project+ and of a release, the snapshot
  makers' folders and settings, the moves' clean-up, search-games.json and the to-game files. Rust's
  delete freed at once the name of a file another program holds open shared for delete, where libuv
  leaves it pending; Rust's rename replaced a held or read-only file, where MoveFileExW fails with
  EPERM. A rename's error is Node's (`rename 'tmp' -> 'file'`; search-games.json's named only the
  temporary file). `_keepCrashLog` and the EmissaryRecomp log copy call dolphin_base's
  `try_keep_crash_log` / `try_keep_emissary_log` and log the original's "Could not keep the crashed
  run's log." / "Could not keep the EmissaryRecomp run's core log." error. Tested by
  `remove_project_plus.rs`'s read-only and held card (the held one failed with Rust's delete).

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
| 3853 | _preparePlusFamilySdCard's makeFiles: fighterRelocFix (main 7518f791f, bug reports #664, #692) | after C | `cards.rs`: dolphin_mods' `fighter_reloc_fix` last in `make_files` | P (the fix is proved in dolphin_mods, 6a6a4c53e; no manager test of the TypeScript drives it, and the made-up cards of the tests and goldens have no fighter files, so it adds nothing there) |
| 3957, 3971 | _offlineCodeMenuFix, _plainDownloadedCard's `files` (main 269397231, bug report #705) | after C | `cards.rs` `offline_code_menu_fix`, `plain_downloaded_card(sd_path, files)`; `launch_mods_dolphin` passes the fix when no room is given | P (the fix itself is dolphin_mods' `netplay_menu_fix_with(.., true)`, proved there by netplay_menu.test.ts and menus.json; no manager test of the TypeScript drives it, and the manager golden's offline Other Games launch is a disc without a card, which the fix answers with none) |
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
A `dolphinType` is any value, as setup.ts passes it on: "netplay" and "playback" are the two
Dolphins, anything else (none included) is what the manager makes of it: `get_installation_of(None)`
and `get_dolphin_executable_path_of(None)` (the default executable whatever Settings name, since
Settings' `getDolphinPath` has no case for it; `<userData>/playback`, no template), and
`configure_dolphin_of_other` (checks, the playback folder's settings, nothing started). The overlay
of setPlaybackOverlay is any value, written as it came (dolphin_base `PlaybackOverlayFile::from_raw`).

## Golden

`tests/golden/manager.golden.ts` runs the real `DolphinManager` with the real TypeScript
`SettingsManager` (electron-settings in memory, Electron stood in for with AppInfo::for_tests's
folders) and the stand-in as Dolphin; `tests/golden_manager.rs` replays the 62 steps on the Rust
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
- The set-up (5 steps): installDolphin with a bundle without its manifest (logged, DOWNLOAD_COMPLETE
  without a version, the error thrown); switched to a mod whose share of Project+'s files is in place
  (the bundle installed, the User folder seeded, the save template copied, the version probe's
  second DOWNLOAD_COMPLETE); the playback Dolphin (its version from the cache); installDolphin and
  reinstallDolphin of a type that is neither ("nonsense", 5: the default executable, the playback
  folder, the value in the events and in fetchLatestVersion's line).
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
`tests/golden_endpoints.rs` invokes the same 79 payloads through the Rust `Registry` and compares the
answer as the bridge sends it (or the rejection's `String(err)`), the events sent to the windows (the
settings' too), the folders opened, the log lines and every file, per step. installDolphin and
bundledDolphinReady are stand-ins (a move calls them; the real ones get Project+'s files). Steps: the
paths of both types; settings folders opened (the User folder seeded); the play key stored, checked
(same, keys in another order, another key, not an object), removed twice, a key file that is no JSON
(cut short, empty, with a BOM: V8's SyntaxError texts; 1e999, which JSON.parse takes); the Brawl Online folder
moved, already there, onto a file; highlights played with `updateOnly`; renders of nothing and of a
replay that is not one; the playback overlay set and cleared; render jobs and a cancel of none;
missing DLLs; the Project+ versions offline, an older release removed, Project+ removed; close if
idle; the search's games (none, not set up); the switch request; a room joined in-game (not a code,
nothing running), room launches (a ruleset that is not one, not a code, cancels of another's and
none, a launch and its cancel); the chat key (read, set, refused keys); Rosetta; Configure until it
closes; a `dolphinType` that is neither or none (getDolphinPaths of "nonsense", none and 5;
openDolphinSettingsFolder, findMissingDlls and configureDolphin of "nonsense"; configureDolphin of
none); overlays without `toasts`, with a field of their own, and no overlay; downloadDolphin,
softResetDolphin and hardResetDolphin, of the two types and of "nonsense", none, 5 and `[1, null]`
(the value in DOWNLOAD_START, the stand-in's installDolphin given it); renders whose request has no
names (the render queue's TypeError, nothing queued); viewSlpReplay and launchNetplayDolphin refused for the missing
disc after the netplay set-up; the Brawl Online folder moved with Project+ in it (its card, launcher
DOLs, release marker and save store go with it; the Dolphins set up again; the paths after). Every
answer is the original's.

Not invoked by the endpoints golden: preparePPlusRelease, getProjectPlus, replaceProjectPlusCard,
and playHighlights/renderHighlights that play or queue: each gets Project+'s files (a download).
The manager calls behind them that play are in the launch golden.

The three goldens compare each part of a step with its keys' order (equal values and equal JSON
text: `serde_json`'s `==` takes no account of order even with `preserve_order`); before 12-14 none of
them did. They now hold a CLOSED event's keys (`{type, instanceId, dolphinType, exitCode, replaced}` for
playback, `{type, dolphinType, instanceId, exitCode}` for Configure's) and a mark's
(`{path, startFrame, endFrame, position}`, replay_marks.ts).

`tests/golden/launch.golden.ts` / `tests/golden_launch.rs` (57 steps, the same harness as the
manager golden plus the comm files' text and the stand-in's arguments, raw command line
(`GetCommandLineW`), environment and working folder from its `--out` file) run on a made-up installed Project+ v3.2.1 that both sides put in
place (`installed()`): the stand-in as both Dolphins in Settings, `Wii/sd.raw` a FAT card with
`/Project+/pf/info.txt` (made with the TypeScript FAT writer and dolphin_install's; listed as its
files), the two Launcher DOLs, `pplus/pplus.json` `{"version":"v3.2.1"}`, `pplus/NetplaySave` with
the banner and a save, a disc file, `PPO_PLUGIN_PATH` and `PPO_DOLPHIN_USER_TEMPLATE`; `fetch`
throws. Nothing is downloaded.

- Play (9): without a disc (the error); the game starts (its command line, environment, the card's
  plugin files, settings written); Play again while it starts; its close (CLOSED, settings taken
  back); with the test mode's harness port and extra arguments; its close; without the game; its
  close; a crash with 3221225477 (the CLOSED code as Windows gives it, the crash log kept).
- Replays (12): a replay with the disc (the comm file, the stars hook's marks written into it); a
  second request queued (commandId c2) in the same Dolphin; its close; a replay without a commandId
  (play's random id, scrubbed as "<random>", in the comm file, the status and the stars' write) and
  its close; play anyway answered yes and
  no (the message box, the comm file written again or not); a playback Dolphin closed by the
  manager; a status file whose fields are of other types (`error` 7, `needsPlayAnyway` "yes",
  `state` 5: the PLAYBACK_STATUS event as the file has it, "Replay refused: 7" and the question with
  "7") and one that is a list (its event), each closed by the manager. The stand-in's `--status`
  writes such a file.
- Renders (3): ended (the video, RENDER_PROGRESS events, the render folder gone), failed, and failed
  with a status whose `error` is the number 7 (the job's error "7").
- EmissaryRecomp fallbacks (6): Play with "Play Project+ with: EmissaryRecomp" not set up (Dolphin
  plays, `emissaryFallback: notInstalled`); an EmissaryRecomp not made for this computer
  (`unavailable` and the warning); a replay in Dolphin ("it isn't made for this computer"); the
  closes.
- EmissaryRecomp plays (12, 12-14): a ready install both sides make (`emissary-recomp/current.json`
  naming `versions/<v>/Stand-in.exe`, a copy of the stand-in that reads `stand-in.args` beside it;
  `game.json` naming the disc with its size and a fixed time over `game/DATA`; the card with
  `/Project+/NETPLAY.GCT`, `gc.txt` and an info.xml of 3.2), a fetch given to EmissaryRecomp that
  answers the latest release (told in `calls`, with its log; each Play makes a new EmissaryRecomp,
  so each asks). Steps: the game starts (linked into `program/`, its environment and folder); Play
  again while it runs; it closes by itself (exit 0); a crash with 3221225477 (the core log kept as
  `emissary-<date>.log`); a Brawlback match found while Play waits for the latest release (nothing
  open to close yet; the game starts after); an update staged (`staged.json`, v1.1.0) while its
  game is busy (stays) and idle (`taskkill` without /F does nothing to the windowless stand-in, so
  it is ended after 15 s: CLOSED with a null code, the update switched to, "replaced v1.0.0"); the
  update plays (relinked); the launcher quits (closed the same way); its program gone (Dolphin
  plays, `notInstalled`) and that Dolphin's close. The listing shows a link or junction as
  `{"link": true}` (the recomp's Brawl save); paths with forward slashes (its Config.toml) are
  scrubbed too.
- Refusals (6): the Brawl Online folder's move while a render waits to start (the launch gate holds
  it); the render then failing with the gate's error; Play refused by the gate
  (LauncherUpdateRequiredError, its name); both moves while Project+'s files come down (the test
  mode's release, from a stand-in server on 127.0.0.1:20818 that holds the download, then answers
  404); Play then failing with the missing-files error and the "Could not get Project+'s files"
  line.
- The bundled Dolphin repaired (3, packaged): installed at start; its executable gone, Play installs
  it again with its progress and starts it; its close.
- Another Project+ build (3): a card whose NETPLAY.GCT is no release's and whose info.xml says 3.0
  (`wrongPPlusBuild` with `cardRelease` "v3.0", the warning, nothing started); the same with "3.2"
  (a player's own codes on the right release: the game starts) and its close.

The download step reaches its server over 127.0.0.1 (the release's URL comes from the environment
and goes to the crate's own fetch, which has no `socketPath`); one full `cargo test -p ppo-dolphin`
run had it fail (every field of that step differed), while it passed alone and in every later run.
Connections of the PC this is developed on to itself stop getting through for minutes at a time, so
`tests/golden_launch.rs` runs the whole golden again only when `ppo_common::testing::loopback`'s
watcher saw a connection not get through while it ran (at most 3 times, each printed with the
failure); its server stops listening when its run ends, so a run again can take the same port.

Not covered by a golden run: a card that is another release's by its NETPLAY.GCT (the sha256 of
that release's real file, pplus_build_fingerprints.json: a made-up card cannot carry it, and the
real file is not in the repo, so that branch, the earliest release by `publishedAt` with that
hash, is only proved by ppo-dolphin-install's tests of the list), a supported mod of Project+ with its card (plus_family.ts compares the sha256 of the boot
DOL and the codesets against its list: the same, a made-up card cannot match), EmissaryRecomp
asked to close and closing by itself in time (the windowless stand-in ignores `taskkill` without /F,
so every launcher close of it is the end after 15 s), a replay, a mod of Project+ or Project Punch in
EmissaryRecomp, an update downloaded before Play (needs a release archive), a program that cannot
start, Project Punch with a disc, preparePPlusRelease, pplusVersionStates with the hosted index, a
replays move that fails half-way, old files that cannot be deleted. A Dolphin closed by the
manager and one that never answers the quit request are in the manager golden (netplay).

## What is left

Every method, setup.ts, ipc.ts and the traits are ported, and the launch paths have their golden
(above). Left, in order, with the exact next step:

1. EmissaryRecomp's remaining branches on the ready install of "EmissaryRecomp plays": a replay in
   it (`prepareForPlayback`, the playback program's links and comm file), a program that cannot
   start (a text file as Stand-in.exe), and one that closes when asked (a stand-in with a window).
2. A card of another release by its fingerprint and a supported mod of Project+: both are sha256
   comparisons against real files (a release's NETPLAY.GCT; a mod's boot DOL and codesets), so a
   golden run needs those files on the machine that runs it; the made-up card's older-info.xml case
   is in the launch golden.
3. The cross-crate items still open under "Needs from others" (project_punch's `Result`,
   dolphin_base's `DolphinError` name, the app's launch gate).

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
- **The app's launch gate** (`app/src/install_modules.rs`, `set_launch_gate`): it maps AppUpdater's
  `LauncherUpdateRequiredError` with `InstallError::new(err.message())`, so a refused Play or
  replay rejects with "Error: Version ... is out." where the original's reads
  "LauncherUpdateRequiredError: Version ... is out.". It should be
  `InstallError::named(LauncherUpdateRequiredError::NAME, err.message())` (dolphin_install, 2248fd62b;
  the launch golden proves the manager carries the name through).
- Done: dolphin_install `fsx::mkdir_p` makes folders as Node does (b52dd256c), its
  `PPlusVersions::states()` future is `Send` (380010c93; setup.rs awaits it on the runtime), and
  `InstallError::named` (2248fd62b); dolphin_base's CLOSED `exit_code` is `Option<i64>`, its
  `ReplayPlaybackStatus` and `PlaybackOverlayFile` keep the object they were read from (b5163b8e6).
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
- **The app: no snapshot maker outlives the launcher** (main.ts since 62e1ff958:
  `app.on("quit", () => killMakersNow())` and `process.on("exit", () => killMakersNow())`): the app
  calls `ppo_dolphin::maker_process::kill_makers_now()` (`pub fn kill_makers_now()`, synchronous,
  needs no runtime) when the launcher quits (after Electron's `will-quit` work, where `quit` comes)
  and once more as the process ends. Not wired yet: app/ is not this crate's. Until it is, a maker
  running when the launcher quits is ended on Windows by libuv's global job object (every
  node_spawn child is in it), and on Linux and macOS runs on, its 2-minute timer gone with the
  launcher (a recomp maker since 1ebfbf2 ends itself after 150 s; the next start's
  `clear_leftover_makers` kills what is left).
- **project_punch**: `PunchDolphin::pplus_release_version` answers a `String`; the original's
  `pplusReleaseVersion()` would throw `readTestMode`'s TestModeError for a malformed
  `PPO_PPLUS_RELEASE` (or `PPO_DOLPHIN_EXTRA_ARGS`, `PPO_*_PORT`) in test mode, and the impl
  answers the pinned release's version then. Not a difference a launcher can meet, so the trait is
  left as it is: the variables are read once more at start, before anything else (main.ts's
  top-level `readTestMode`, whose throw stops the Electron launcher before its first window; here
  `ppo_platform::startup`'s `read_test_mode(&env, packaged)?`, which stops the app the same way),
  and nothing sets them afterwards (main.ts only copies staging-env.json's `PPO_*` keys, before
  that read). A launcher that got past its start reads them as valid every time.
- **settings, game_assets**: `DolphinError` now has the class's `name` (`for_others::dolphin_error`
  keeps `DiskSpaceError`; `DolphinError::js_string()` is the original's `${err}`, and
  `IpcError::from(DolphinError)` keeps the name). Left to those crates: settings/src/setup.rs's
  `Rejection` writes `format!("Error: {err}")` and should write `err.js_string()`; game_assets/src/setup.rs's
  `of_dolphin` makes `IpcError::new(err.message)` and should be `err.into()`. Until then their
  rejections of a manager error read "Error: <message>" (`DiskSpaceError` is the one they can meet).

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
- `configure.rs::closed_code` passes the exit code to the CLOSED event as it is (`Option<i64>`).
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
  Ported as it is.

## Payload golden

`tests/golden/payload.golden.ts` gives the 31 channels that get no Project+ files (all but preparePPlusRelease,
getProjectPlus and replaceProjectPlusCard) the payloads of tools/golden/payload_cases.ts: the whole payload as each of
KINDS and ODD_KINDS (none, null, numbers, texts, lists, a BigInt, a Date, a Map, a RegExp, wrapper objects, a cycle),
{}, the channel's own with an extra field and an extra BigInt, then each field the handler reads as each kind
(moveMainFolder's `folder` without texts: a relative folder is the working folder's). 1,492 steps on the stand-ins of
endpoints.golden.ts (`fetch` offline, Node's sockets throwing), each with the answer or the rejection's text, the
events, the folders opened, the log's lines and the scratch folder's files where they changed. `tests/golden_payload.rs`
replays them on setup.rs; texts that name a variable are the launcher's bundle's (`e.map is not a function`; the
test maps the source's names). Before the switch to `handle_wire` 962 of the 1,492 differed (the registry's refusal,
no destructuring errors, no hash errors, `String()` of a tagged value, a cancel of a truthy id that is no text
taking any room request back, `bootGame` read as a boolean only). Made again with

```
cd launcher/src-tauri && cargo build -p ppo-dolphin --bin ppo-dolphin-stand-in
cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin/tests/golden/payload.golden.ts | gzip -9 -n > src-tauri/crates/dolphin/tests/golden/payload.json.gz
```

(`PPO_STAND_IN` and `PPO_DOLPHIN_SCRATCH` pick another stand-in and scratch folder.)

## Deviations

- Decided (PORTING.md, "Differences that are decided"): the snapshot makers get a fingerprint,
  `snapshot_fingerprint` (the app's version, the launcher's settings, the Settings disc's and the
  netplay Dolphin's stamps, Project+'s card and Netplay Launcher, the plugin file and its manifest,
  the games folder and whether it is shared, each Brawl Mods build and its card's and launcher's
  stamps, EmissaryRecomp's program, current.json and game.json, the held settings of Dolphin.ini
  and GFX.ini, the Brawl save's file list with sizes and times), and set the games up again only
  when it changes (dolphin_base's notes). It is None (a whole look) after a look whose
  `snapshot_targets` could not set up a game, broke off because a game opened, or found
  EmissaryRecomp's maker refused while Play plays with it, since some of those pass by themselves.
  `tests/snapshot_fingerprint.rs`.
- instance.rs: stdout is read and dropped (Node buffers it). (A status file that is an array or has
  fields of other types is a status since 12-14, as the original's parsed object: dolphin_base's
  `ReplayPlaybackStatus::from_raw` keeps the value and the fields of their type, play anyway's
  question reads `needsPlayAnyway` by its truthiness and its text writes any `error` as `String()`
  does; launch.json's "a status whose fields are of other types", "a status that is a list".) Dolphin, EmissaryRecomp and the snapshot makers are started by
  dolphin_base's `node_spawn` (libuv's command line, environment block, flags and global job, checked
  against Node's own spawns in dolphin_base's `spawn.json`; `launch.json` keeps each start's raw
  command line). libuv 1.46 assigns the job after CreateProcessW too (it does not create the process
  suspended).
  The child's output is not used either way, so nothing outside shows it.
- Log lines of errors have no stack (electron-log writes the stack of an `Error`). Seen in the log
  file: the line is there, the stack lines under it are not.
- `Map`s of the class (playback instances, releases, engines, render settings) are `Vec`s in insertion
  order (`map_set` keeps a key's place, as `Map.set` does). Nothing outside shows it.
- `moveGameFiles`/`moveMainFolder` clear `movingGameFiles` also when the caller drops the future
  (a JavaScript promise cannot be dropped). The launcher's callers wait for the move, so nothing
  outside shows it.
- (`_resolveReplayTarget` runs for all the replays at once since 12-14, `join_all` with one shared
  cache looked up before and set after the card search, as the original's `Promise.all`: nothing is
  logged on the way, and the files read are now the original's, two replays of one mod reading its
  card twice (see "Looks wrong"). No golden counts those reads: the manager golden's replays have
  no header.)
- `launchPlaybackDolphin` takes the request as a JSON map (its keys keep their order). The
  `commandId` it adds to a request without one is set in the manager's copy, where the original
  writes it into the caller's object: not a difference anyone can tell, since no caller reads its
  object again (setup.ts's viewSlpReplay and playHighlights, main.ts's playReplayAndShowStats and
  spectate's client pass an object literal made for the call and answer the page with
  `decideReplayRelease`'s result; render_queue.ts always sets its own id; the manager's own
  `addReplayMarks` reads the copy that has the id, as the original reads the object it changed).
  A `commandId` that is not text (playHighlights takes any value) is replaced by a random id where
  the original keeps a truthy one, and the stars hook skips it (the page sends text).
- `find_mod_textures` and `find_playback_textures` answer None where the original's lookups give
  null, and have no error: the original's warnings for a failed look ("Could not look for the mod
  folder's HD textures: ...", "... custom textures: ...") are not ported. Not a difference for a
  build the port takes: every file call in mod_textures.ts and playback_textures.ts is caught
  (`stat`, `readdir`, `readFile(GFX.ini)` answer null, [] or ""), and `readdir`'s entries for a link
  or junction are not folders, so the search never loops. What can throw there is a TypeError of
  a build whose `gameId`, `launcherPath` or `sdPath` is not text (`gameId.slice is not a function`,
  `path.basename`'s ERR_INVALID_ARG_TYPE), which the port refuses before as "Not a mod build" (see
  for_others.rs below).
- Without `DolphinHost::search_game_art_host`, a search game's picture is not kept (no warning).
  Seen only in an app that does not give that host: search games have no picture.
- The play-anyway question's listener holds a weak reference to its playback instance (the
  original's closure keeps it alive). It differs only when the instance is gone before the player
  answers, and then only in whether the answer still reaches it.
- `pplus_versions()` takes `TestHooks.pplus_versions_fetch` as the store's fetch when set (tests only;
  nothing outside shows it).
- setup.rs: every handler takes its payload as setup.ts takes it since 12-14 (`handle_wire`, ppo-common's
  `js_payload`: destructuring, property reads of any value, Node's path TypeErrors, `String()` in texts, lodash's
  `isEqual` for the play key, the hash's BigInt and circle errors; the payload golden below). Left: preparePPlusRelease
  (not swept: it gets Project+'s files) refuses a `release` or `importFrom` that is no text with the port's own text,
  and a `reason` other than "replay"/"download" is none; a value the sweep does not give and the port reads by an
  approximation: a list, Set or Map of `ids` items that are no text (each taken by its `String()`), a `code` that is
  a list (only its text as a room code passes; JavaScript also tests a list's length and text as a connect code), a
  `press` object whose `code` or `key` is no text (no key), `looks` of null with a game that is set up (the original
  throws reading its id), a render request whose fields inside are of other types (the port's own text), a
  `release` of null for removePPlusRelease while a playback Dolphin plays the launcher's own release (the original
  stops it before the path error). (A `dolphinType` of any
  value is passed on by every channel since 12-14: downloadDolphin, softResetDolphin and
  hardResetDolphin give it to `install_dolphin_of` / `reinstall_dolphin_of`, which set up the
  playback folder with the default executable as `getInstallation`'s other branch does, and the
  DOWNLOAD_START / DOWNLOAD_COMPLETE events carry the value as it came: dolphin_base's
  `DolphinTypeValue`, `undefined` included. Proved by the endpoints golden's six steps of
  "nonsense", none, 5 and `[1, null]` and the manager golden's two of a real set-up and reset.) (setPlaybackOverlay as the original since 12-14: no `overlay` is
  `undefined`, whose write to each open playback Dolphin is logged as the original's TypeError
  (launch.json "playback: an overlay of undefined, then of null"); `false`, `0` and `""` leave room
  watch's file out, dolphin_base misc.json.)
- `_cardJob`: a waiter whose job ended yields until the job's own task has taken its entry out of
  the map (in the original the job's `finally` runs a tick before any waiter goes on; without the
  yield a waiter could read the finished entry again and again on its thread, and a test hung one
  run in five). Timing only: nothing outside shows it.
- The card migration: a file of a copy's manifest whose path or hash is not text fails the copy with
  "A file of the copy's manifest has no path or hash" (the original compares whatever is there).
  Seen only with a hand-edited manifest, in the migration's log line.
- The snapshot maker: a spawn failure's message is built from the error's code as Node words it
  (seen only when the maker's program cannot start, in that log line).
  (Its start is the original's since part C: dolphin_base's `node_spawn` with the same options, the
  executable's folder as the working folder, the environment plus BRAWL_ONLINE_SNAPSHOT_MAKER,
  every stdio ignored, `windowsHide`, then below-normal priority.) Its NAND copy (`nand_copy.rs`) is
  Node 20's `cp` with the manager's filter: a link or junction is made again as a link to the
  resolved target, read-only files and folders stay read-only (tests/golden/nand_copy.json, from
  the launcher's Electron as Node, with links of each kind, a dangling one and a link to a big
  file). Not proved: the copy without Windows' symbolic-link right, where Node's `symlink` fails
  with EPERM and the maker is not started. The port asks CreateSymbolicLinkW as libuv does (with
  the unprivileged flag, then without it) and gives the same error, but this machine has Developer
  Mode on, so a link is always made here and the failure could not be run beside Node's. An
  outsider sees it only on a Windows PC without that right and with a link inside its Wii folder.
- maker_process.rs (62e1ff958): the module's `running` Set is a process-wide list keyed by the
  maker's `Arc` address; `MakerChild` is a trait (pid, exitCode, signalCode, kill, once exit/error)
  that `SpawnedMaker` implements for a node_spawn child, whose exit is waited for on a task from its
  start (`exitCode`/`signalCode` set then, as libuv's exit callback sets them). `end_maker` takes
  the grace in ms (the original's default `MAKER_END_GRACE_MS` is what the manager passes); its
  timer is a tokio task (needs the runtime; keeps nothing running, as the `unref()`ed one), its
  time counted from the call. Differences nobody outside can see: a listener added to a
  `SpawnedMaker` after its exit is called at once (an EventEmitter would never call it; the
  module's listeners only forget the maker or clear its timer); off Windows a kill is sent by pid
  (node_spawn's killer), so between the exit's reaping and the task setting `exitCode` (no wait in
  between) a kill could in theory reach a reused pid, where libuv closes the handle in the same
  callback. snapshots.rs: a maker that times out or is aborted is ended with `end_maker` (SIGTERM,
  then SIGKILL and the warning "A game switch snapshot maker (pid N) did not end 5000 ms after it
  was asked to: killed" 5 s later), the Dolphin maker's later exit still logs "quit with ..." with
  Node's code or signal (now the killer's record: SIGTERM, or SIGKILL after the grace). Proved: the
  4 ported cases on fake makers with tokio's paused clock, and with the stand-in as a real maker
  (killed by `kill_makers_now` with SIGKILL and forgotten; ended by SIGTERM with no grace kill and
  nothing sent after its exit). Run on Windows only: Linux and macOS' SIGTERM-then-SIGKILL is
  node_spawn's `kill_with` there, not run here.
- leftover_makers.rs (96f76e1c7): `ProcessInfo.pid` is an `f64` (JavaScript's `Number` of the
  digits: `99999999999999999999` is 1e20 in both); `process.kill`'s pid check (a 32-bit whole
  number, else a throw that the original catches) is `pid_of`. `/^\s*(\d+)\s+(.*)$/` is written out
  with JavaScript's `\s` and `.` (a line with `\r`, U+2028 or U+2029 in its command is none; the
  golden has 331 inputs, 300 of them random from a fixed seed). `process.kill(pid, 0 | "SIGKILL")`
  is `kill(2)` off Windows and libuv's `uv_kill` (OpenProcess, GetExitCodeProcess /
  TerminateProcess) on Windows, where `list_processes` answers none anyway. The `ps` start error
  that execFile throws (not ENOENT and the like, which reach its callback and give "") is the
  `Err` of `list_processes`, as `${err}` writes it ("Error: ..."), logged by the manager as the
  original's catch does ("Leftover snapshot makers: ..."). `listProcesses`' `platform` default and
  `leftoverMakers`' `self` default are passed by the caller (`process_platform()`, `own_pid()`).
  The manager clears the leftovers between the card migration and `makers.start()`, as the
  original's two `.finally`s. Not run: the Linux /proc and macOS ps branches (the unit cases and
  golden are their pure parts; the TS commit's own check was on WSL and the Mac). The
  leftoverMakers golden is Windows paths (`#[cfg(windows)]`); the deleteOversizedLogs golden's
  lines are compared by count off Windows (`\` in them).
- for_others.rs: a mod build given as JSON (`ModsDolphin::launch_mods_dolphin`,
  `ModsDolphinSetup::launch_plus_family_dolphin`) that does not read as dolphin_mods' `ModBuild`
  fails with a TypeError "Not a mod build: ..." (the original reads its fields as they are), and
  `set_mod_builds` leaves such builds out. Spectate's `comm` that is not an object is an empty
  request. Seen only with a mod catalog entry or a spectate request of the wrong shape, which the
  launcher's own crates do not make: another error text, or the entry left out. (A manager error reaches settings and game_assets with its name since a993bafa5, and
  since 12-14 a dolphin_base error keeps its class's name through `closing::from_dolphin` and
  setup.rs's `dolphin_error`, as the original rethrows the same object; dolphin_base's file
  errors are Node's text, its PORT_NOTES.)
