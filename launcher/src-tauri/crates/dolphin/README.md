# ppo-dolphin

The launcher's Dolphin core: the running emulator processes (`instance`), the Dolphin manager that
starts, closes, installs and moves them (`manager`), its 34 endpoints (`setup`, `ipc`), the snapshot
makers' processes (`maker_process`, `leftover_makers`, `nand_copy`) and the other crates' traits
implemented on the manager (`for_others`).

## Design

- **One manager, a handle.** `DolphinManager(Arc<Inner>)`: clones are the same manager. Its methods
  are in files by area under `src/manager/`: `mod.rs` (state, events, hooks, queries), `closing.rs`,
  `to_game.rs`, `paths.rs`, `bundled.rs`, `configure.rs`, `moving.rs`, `pplus_files.rs`,
  `progress.rs`, `playback.rs` (replays, renders, spectating), `netplay.rs` (Play),
  `emissary_launch.rs` (EmissaryRecomp as the game or the playback program), `other_games.rs` (mods,
  Project Punch, mods of Project+, the search's games), `cards.rs` (SD cards, the Brawl save, the
  plugin), `releases.rs` (Project+'s card and its older releases), `card_migration.rs` and
  `snapshots.rs`.
- **One lock for the state.** Every field is in `State`, behind one `std::sync::Mutex`
  (`DolphinManager::state()`). It is taken for one run of synchronous code between two waits and let
  go before any `.await`, any listener (`emit`), any callback (hooks, the Brawlback check, the launch
  gate, the replay path rebaser, the host) and any call into another crate that may call back. A
  read-then-write that must not interleave is done under one taking of the lock (`start_moving`,
  `install_bundled_dolphin`'s check-and-set). Never call a method that takes the lock inside an
  expression that still holds `self.state()` (`check_state(self.state().x,
  self.netplay_open_message())` deadlocks: bind the value first). The listeners have their own lock
  (`Inner.listeners`), copied out before they are called, so a listener may subscribe, unsubscribe
  or call the manager. The progress throttle has its own lock, let go before its event is sent.
- **Promises in fields.** The bundled Dolphin's, Project+'s and a mod's boot files' installs, the
  install folder rescue, the version probes and the card migration are `Promise<T>` =
  `Shared<BoxFuture<'static, T>>` of a task that runs by itself: `deferred()` makes it, it is stored
  in the field under the lock, then `start()` runs it to its first wait and the rest on the runtime
  (`instance::start_now`, also used for a fire-and-forget async listener). The task clears its own
  field when done. A failed install is `Err` inside the promise (shared, so `InstallError: Clone`).
- **Starts.** `Inner.sd_card_starts` is a `tokio::sync::Mutex<()>` held across a start's waits;
  nothing that takes it holds `state` across a wait. `netplay_starts` and `plus_family_starts` are
  dolphin_base's `SharedStart`, in `Inner`, as they hold running starts.
- **Async recursion.** Installing a Dolphin may move the game files out of the install folder, and a
  move installs again: `finish_game_files_move` calls it through `install_dolphin_boxed`.
- **Errors.** The manager's error is dolphin_install's `InstallError` (`ManagerResult<T>`), with the
  error classes the page tells apart (`GameFilesMoveError`, `DiskSpaceError`, `MainFolderError`, ...)
  as kinds, Node's `code`/`path`, and `name()`. A log line of an error is `error_text`
  (`<name>: <message>`); a settings save error goes through `settings_error`, a dolphin_base error
  through `closing::from_dolphin`, which keeps its class's name.
- **What the app gives.** `AppInfo` (paths, whether packaged, version, platform) and the
  `DolphinHost` trait: `env(name)` (the default reads the process's), `show_message_box` (on the
  focused launcher window, else the first, else none; its `on_window` says whether the box is
  parented: true for adopting game files found at a move's target, false for the replay's play
  anyway question) and `search_game_art_host()` for a search game's picture (none by default, and
  then no picture is kept, without a warning).
- **File deletes, renames and copies** are libuv's (ppo-common's `node_fs`: `rm`, `unlink_path`,
  `rmdir_path`, `rename`, `copy_file`, `copy_file_sync`, `remove_tree_node`): a file another program
  holds open shared for delete stays pending under its name, and a rename onto a held or read-only
  file fails with EPERM. A rename's error names both paths (`rename 'tmp' -> 'file'`;
  search-games.json's names only the temporary file). A crashed run's log and EmissaryRecomp's core
  log are kept by dolphin_base's `try_keep_crash_log` / `try_keep_emissary_log`.
- **Test hooks.** `TestHooks` (`set_test_hooks`, doc-hidden) stands in for `bundled_dolphin_ready`,
  `install_dolphin` (used by every caller, the manager's own included), `load_plugin`,
  `card_online_files`, `prepare_card_in_place` and `pplus_versions_fetch` (the versions store's
  fetch: set it in any test that reaches `pplus_versions().index()`, or the test reads the hosted
  index).

## Endpoints

`setup::setup(registry, events, manager, host)` registers the 34 handlers, sends every manager event
as `dolphin_dolphinEvent` and gives the manager back. `DolphinIpcHost` opens folders (`open_path`)
and installs Rosetta (`install_rosetta`, dolphin_base's `install_rosetta_elevated` by default). The
handlers print "configuring dolphin..." to stdout. Every handler reads its payload through
`handle_wire` and ppo-common's `js_payload` (destructuring, property reads of any value, Node's path
TypeErrors, `String()` in texts, lodash's `isEqual` for the play key, the hash's BigInt and cycle
errors). A `dolphinType` is any value: "netplay" and "playback" are the two Dolphins; anything else,
none included, gets the default executable and the `<userData>/playback` folder without a template,
`configure_dolphin_of_other` checks and sets up that folder and starts nothing, and
DOWNLOAD_START / DOWNLOAD_COMPLETE carry the value as it came (dolphin_base's `DolphinTypeValue`).
The overlay of setPlaybackOverlay is written as it came; none is `undefined`, whose write to each
open playback Dolphin is logged as a TypeError.

Values the payload sweep does not give are read by an approximation: preparePPlusRelease refuses a
`release` or `importFrom` that is no text with its own text, and takes a `reason` other than
"replay"/"download" as none; `ids` items that are no text are each taken by `String()`; a `code`
that is a list passes only as a room code; a `press` whose `code` or `key` is no text has no key;
`looks` of null with a game set up, a render request whose inner fields are of other types and a
`release` of null for removePPlusRelease while a playback Dolphin plays get the launcher's own
errors.

## Wiring in the app

Each other crate's trait is implemented on `DolphinManager` in `src/for_others.rs` (this crate
depends on each; none depends on it): dolphin_mods `ModsDolphin` and `ModsDolphinSetup`,
dolphin_games `GamesDolphin`, brawlback `BrawlbackDolphin`, emissary `EmissaryDolphin`, game_assets
`DolphinManagerForGameAssets`, main `GameDataDolphin` and `DolphinManagerForMain`, project_punch
`PunchDolphin`, settings `DolphinManagerForSettings` (its installation is `SettingsInstallation`, a
newtype for `DolphinInstallationForSettings`) and spectate `SpectateDolphin`. The app passes
`Arc::new(manager.clone())` to each setup. A mod build given as JSON that does not read as
dolphin_mods' `ModBuild` fails with the TypeError "Not a mod build: ...", and `set_mod_builds`
leaves such builds out; spectate's `comm` that is not an object is an empty request.

The app also wires social's closures, the replays' (spectate folder, rebaser, PLAYBACK_STATUS events
through `subscribe`, room watch clips, replay marks), main's `is_busy` and `set_launch_gate` (whose
`LauncherUpdateRequiredError` becomes `InstallError::named`, so the page's rejection keeps the
name), game_assets' `set_project_plus_look`, emissary's `set_emissary`, the shutdown
(`close_netplay_for_quit`, its failure logged "Could not close the netplay Dolphin on quit:"),
`start_snapshot_makers` 60 s after ready, and `maker_process::kill_makers_now()` (synchronous, no
runtime needed) when the launcher quits and again as the process ends, so no snapshot maker
outlives it.

## Decided behaviours

- An `error` event of a started Dolphin (Configure, playback, netplay, mods, Project Punch, mods of
  Project+) is logged, not thrown.
- Replays are resolved together with one shared mod cache looked up before and set after the card
  search, so two replays of the same mod both read its card. Nothing is logged on the way.
- A Dolphin's stdout is read and dropped. A status file that is a list or has fields of other types
  is still a status: play anyway reads `needsPlayAnyway` by its truthiness and writes any `error` as
  `String()` does.
- Error log lines have no stack under them.
- The manager's maps (playback instances, releases, engines, render settings) are `Vec`s in
  insertion order (`map_set` keeps a key's place).
- A game files or main folder move clears its moving flag also when its future is dropped.
- The `commandId` added to a replay request without one is set in the manager's copy; one that is
  not text is replaced by a random id, and the stars hook skips it.
- `find_mod_textures` and `find_playback_textures` answer None for anything they cannot read, with
  no warning.
- The play anyway question's listener holds a weak reference to its playback instance.
- A card job's waiter whose job ended yields until the job's task has taken its entry out of the
  map (without it a waiter could read the finished entry again and again).
- The card migration fails a copy whose manifest has a file without a text path or hash: "A file of
  the copy's manifest has no path or hash".
- `pplus_release_version` for project_punch answers the pinned release's version: the test mode's
  variables are read and checked once at start (`ppo_platform::startup`), which stops the app when
  they are malformed.
- Snapshot makers: they set the games up again only when `snapshot_fingerprint` changes (the app's
  version, the launcher's settings, the disc's and the netplay Dolphin's stamps, Project+'s card and
  Netplay Launcher, the plugin and its manifest, the games folder and whether it is shared, each
  Brawl Mods build's card and launcher stamps, EmissaryRecomp's program, current.json and game.json,
  the held settings of Dolphin.ini and GFX.ini, the Brawl save's files with sizes and times). It is
  None after a look that could not set up a game, broke off because a game opened, or found
  EmissaryRecomp's maker refused while Play plays with it, since those can pass by themselves.
  A maker is started by dolphin_base's `node_spawn` from the executable's folder, with
  BRAWL_ONLINE_SNAPSHOT_MAKER added to the environment, every stdio ignored, hidden, then at
  below-normal priority; a spawn failure's message is built from the error's code as Node words it.
- `nand_copy` copies a maker's NAND as Node 20's `fs.cp` does with the manager's filter: a link or
  junction is made again as a link to the resolved target, read-only files and folders stay
  read-only, and without Windows' symbolic-link right a link fails with EPERM (asked with the
  unprivileged flag, then without it, as libuv does) and the maker is not started.
- `maker_process`: the running makers are a process-wide set keyed by the maker's `Arc` address.
  `end_maker` sends SIGTERM, then SIGKILL after the grace (5000 ms from the manager) with the warning
  "A game switch snapshot maker (pid N) did not end 5000 ms after it was asked to: killed"; its timer
  is a tokio task. A maker that times out or is aborted is ended so; its later exit still logs "quit
  with ..." with the code or signal. A listener added to a maker after its exit is called at once.
- `leftover_makers`: a process's pid is an `f64` (`99999999999999999999` is 1e20), checked as a
  32-bit whole number before a kill; the `ps` line pattern uses JavaScript's `\s` and `.` (a command
  with `\r`, U+2028 or U+2029 is no line). Windows lists none. A `ps` that cannot start is logged as
  "Leftover snapshot makers: Error: ...". The manager clears leftovers between the card migration and
  the makers' start.

## The stand-in

Tests never start the real Dolphin: the crate's bin `ppo-dolphin-stand-in` (`stand_in/main.rs`,
whose docs list its arguments) plays Dolphin and EmissaryRecomp. A copy the manager starts as its
Dolphin reads its own arguments from the lines of `stand-in.args` next to it. `--exit` takes a
DWORD as Windows has it (3221225477).

## Tests

The goldens are recorded reference data; each test replays the same steps on the Rust code and
compares each part of a step with its keys' order (equal values and equal JSON text):

- `tests/golden/manager.json` (`golden_manager.rs`, 62 steps): the manager with the real
  `SettingsManager` and the stand-in as Dolphin; per step the answer or error (name and message),
  the events, the log lines, the message boxes, the hooks called, 13 settings and every file under
  the scratch folder. Moves, closing and the running game, the bundled Dolphin (packaged), the
  set-up, launching, the card migration and the snapshot makers' queries.
- `tests/golden/endpoints.json` (`golden_endpoints.rs`, 79 steps): the 34 channels through the
  `Registry`, with `fetch` offline and sockets refused; the answer as the bridge sends it or the
  rejection's text, the events sent to the windows, the folders opened, the log lines and every file.
  Not invoked: preparePPlusRelease, getProjectPlus, replaceProjectPlusCard and highlights that play
  or queue (each gets Project+'s files).
- `tests/golden/payload.json.gz` (`golden_payload.rs`, 1,492 steps): the 31 channels that get no
  Project+ files given every kind of payload and field value (none, null, numbers, texts, lists, a
  BigInt, a Date, a Map, a RegExp, wrapper objects, a cycle). Texts that name a variable (`e.map is not a function`)
  are kept as recorded.
- `tests/golden/launch.json` (`golden_launch.rs`, 57 steps): on a made-up installed Project+ v3.2.1
  (a FAT card, the two Launcher DOLs, `pplus/pplus.json`, the NetplaySave, a disc, the plugin and the
  User folder template), with the stand-in's arguments, raw command line, environment and working
  folder: Play, replays, renders, EmissaryRecomp's fallbacks and plays, refusals (the launch gate,
  a held Project+ download), the bundled Dolphin repaired and another Project+ build. Its download
  step reaches a server on 127.0.0.1, so the test runs the golden again (at most 3 times) only when
  `ppo_common::testing::loopback` saw a connection of this computer to itself not get through.
- `.darwin.json` / `.linux.json` are the same goldens recorded on those systems.
- `tests/golden/leftover_makers.json`: 331 `ps` lines (300 random from a fixed seed), 39 leftover
  cases with Windows paths (`#[cfg(windows)]`) and one oversized-logs tree (compared by line count
  off Windows).
- `tests/golden/nand_copy.json`: a NAND copy with links of each kind, a dangling one and a link to a
  big file.
- The other test files check the instance, moving the main folder, the card migration, Project+'s
  SD card jobs, Remove of Project+ (read-only and held cards), the makers (fake makers on tokio's
  paused clock and the stand-in as a real maker), the snapshot fingerprint and the traits.

A committed binary fixture whose ending is not `.gz`/`.zip`/`.sqlite`/`.dat` needs a line in
`launcher/src-tauri/.gitattributes`.

Not covered: a card of another release by its NETPLAY.GCT fingerprint and a supported mod of
Project+ (both compare sha256 sums of real files not in the repo), EmissaryRecomp closing when asked
(the windowless stand-in ignores `taskkill` without /F, so it is ended after 15 s), a replay, a mod
of Project+ or Project Punch in EmissaryRecomp, an update downloaded before Play, a program that
cannot start, Project Punch with a disc, preparePPlusRelease, the hosted versions index, a replays
move that fails half-way, old files that cannot be deleted, the NAND copy without the symbolic-link
right, and the makers' signals and the leftover search on Linux and macOS.
