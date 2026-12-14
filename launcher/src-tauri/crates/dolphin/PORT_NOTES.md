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
| `manager.ts` part B, part C | | 0 (`plus_family_sd_card_jobs`, `remove_project_plus`, `one_card_migration`) | |
| `setup.ts`, `ipc.ts` | | part C | |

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
  `progress.rs`, and `stubs.rs` (part B/C methods part A names, `todo!`). Parts B and C add files
  (`launching.rs`, `playback.rs`, `cards.rs`, `snapshots.rs`, ...) and move each stub there.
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

## manager.ts methods (part A's range and what it reaches)

State: P = ported, T = proved by ported tests, G = proved by golden runs, S = stub (`todo!`).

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
| 985 | launchRenderDolphin | B | `stubs.rs` | S |
| 2677 | configureDolphin | A | `configure_dolphin` | P, G |
| 2738 | reinstallDolphin | A | `reinstall_dolphin` | P, G (refused while open) |
| 2773-2905 | moveGameFiles, _moveGameFiles, _assertCanMoveGameFiles, _relocateGameFiles, _finishGameFilesMove, _rebasePaths, setReplayPathRebaser, moveMainFolder, _moveMainFolder | A | `moving.rs` | P, T (moveMainFolder), G |
| 3031-3087 | _launcherInstallFolder, _gameFilesInInstallFolder, _moveGameFilesOutOfInstallFolder, _assertNotMoving | A | `paths.rs`, `moving.rs` | P |
| 3097-3139 | ensureNetplayUserFolder, _withProgress, cachedDolphinVersion, _cachedVersion, _assertBrawlOnlineDolphin | A | `paths.rs` | P |
| 3182 | _otherReleaseBundledDolphin | A | `other_release_bundled_dolphin` | P |
| 3219-3288 | _installBundledDolphin, bundledDolphinReady, _repairBundledDolphin | A | `bundled.rs` | P, G (but _repairBundledDolphin) |
| 3305 | _ensureProjectPlusFiles | B (reached by A) | `pplus_files.rs` | P |
| 3353 | projectPlusRemoved | B (reached by A) | `project_plus_removed` | P |
| 3445-3493 | _switchedToMod, _ensureModBootFiles, _pplusRelease, _keepCrashLog | B (reached by A) | `pplus_files.rs` | P, G (_keepCrashLog) |
| 3577 | pplusVersions | B (reached by A) | `pplus_versions` | P |
| 4228-4333 | _getIsoPath, importConfig, _updateDolphinSettings, _updateLauncherSettings, _updateLauncherSetting | A | `configure.rs` | P, G (but importConfig, _getIsoPath) |
| 4335-4357 | _onStart, _onProgress, _onComplete | A | `progress.rs` | P, G |
| 4366-4425 | GameFilesMoveResult, MainFolderMoveResult, isInside, fileId, defaultGameFilesTarget, confirmAdoptGameFiles | A | `moving.rs` | P, G (but isInside, fileId: part B uses them) |

Everything else of manager.ts (899-2676 but 985, 3364-3440, 3517-3576, 3594-4227) is part B or C
and not started.

## Golden

`tests/golden/manager.golden.ts` runs the real `DolphinManager` with the real TypeScript
`SettingsManager` (electron-settings in memory, Electron stood in for with AppInfo::for_tests's
folders) and the stand-in as Dolphin; `tests/golden_manager.rs` replays the 41 steps on the Rust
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

Not covered by a golden run: the refusals that need a Dolphin or a download running during a move
("Close Dolphin first.", "Wait for the Project+ download to finish first.", "Wait for the videos
being rendered to finish first."), a replays move that fails half-way, old files that cannot be
deleted, `installDolphin` with Project+ itself (it downloads its release from GitHub) and with a disc image set,
`importConfig`, EmissaryRecomp's closing (part B starts it).

## Needs from others

- **The app (`DolphinHost`)**: `show_message_box(MessageBoxOptions) -> u32` as
  `dialog.showMessageBox` on the focused launcher window, else the first, else none
  (`confirmAdoptGameFiles`), and `env(name)` (`process.env`; the default reads the process's).
- **dolphin_base**: `DolphinNetplayClosedEvent.exit_code` and `DolphinPlaybackClosedEvent.exit_code`
  are `Option<i32>`; a Windows exit code is a DWORD (a crash is 3221225477), which Node reports as
  is. The port casts (`closed_code`), so such a code wraps to a negative number until the type is
  `Option<i64>` (or `JsNumber`).
- The traits other crates wait for (part C writes them from `src/manager`): SpectateDolphin,
  DolphinManagerForMain / GameDataDolphin, GamesDolphin, PunchDolphin, EmissaryDolphin,
  DolphinManagerForGameAssets, DolphinManagerForSettings (+ DolphinInstallationForSettings),
  social's closures, replays' wiring, the app's shutdown steps. Their methods that part A ported:
  `netplay_folder`, `netplay_online_dir`, `netplay_user_folder`, `get_installation`,
  `get_dolphin_executable_path`, `cached_dolphin_version`, `dolphin_tool_path`,
  `bundled_dolphin_ready`, `ensure_netplay_user_folder`, `install_dolphin`, `is_netplay_running`,
  `is_emissary_running`, `running_other_game`, `running_plus_family`, `running_catalog_id`,
  `is_busy`, `close_netplay_for_quit`, `close_emissary_for_update`, `input_delay_for_running_game`,
  `send_*_to_game`, `write_quick_chat`, `subscribe`, `set_replay_path_rebaser`, `set_launch_gate`,
  `set_brawlback_match`, `set_emissary`, `set_replay_marks`, `set_mod_builds`, `set_game_releases`,
  `set_project_plus_look`, `follow_room_watch_clips`, `pplus_versions`, `project_plus_removed`.

### What other crates wait for (from their PORT_NOTES, for part C)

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
  launchProjectPunch(card, onClosed) (part B).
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

- Add methods in new files under `src/manager/` and move the stub of `launch_render_dolphin` out of
  `stubs.rs` (its signature may change: `renders()` is its only caller).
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
  a rejection of `configureDolphin`. The port logs and does not throw.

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
