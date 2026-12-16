# ppo-dolphin-mods

Other Games: what a mod build is (the hashes of its disc, SD card and codes, which both players' launchers
must compute alike), Gecko code files and Dolphin's game ini sections, Wii and GameCube saves, SD card
listings, Dolphin's command lines for a room, the mods manager (`mods_manager/`, in files by area) and its
29 endpoints (`ipc.rs`, `setup.rs`). The page's side of the channels is `launcher/src/dolphin/mods/api.ts`
and `ipc.ts`; `code_rules.ts`, `search_room.ts`, `room_match.ts`, `build_hash_text.ts` and `types.ts` there
are the page's copies of the same rules and types.

## Setting it up

`setup::setup(registry, events, ModsSetup { settings, dolphin, dolphin_setup, accounts, open_path, base })`
registers the channels and sends `mods:event`; it returns the `ModsManager`, which the app hands to
ppo-dolphin-games' setup as its `GamesMods`. What the crate needs of others:

- the settings: the app's `SettingsManager` implements `ModsSettings`;
- the Dolphin manager (ppo-dolphin), through `mods_manager::ModsDolphin` (the netplay User and online
  folders, whether netplay runs, closing it for another game, configuring and launching Dolphin, whether a
  card is a downloaded one, the netplay launcher) and `setup::ModsDolphinSetup` (whether the bundled
  Dolphin is ready, DolphinTool's path, `set_mod_builds` for replays, launching a P+ family game);
- the accounts manager, through `setup::ModsAccounts` (`mod_room`, the SD listings and room saves, the
  rooms); a failure is an `AccountsFailure { code, status, message }`, and a 404 is read as none;
- the shell's `open_path`.

`ModsManager::new(settings, dolphin, ModsManagerOptions { .. })` takes the servers, clock, disc checks and
stores as options, each with its default when `None`; a clone is the same manager (`Arc`). Its errors are
`ModsError { name, message }`, shown `Error: <message>`. `@accounts/types`' `PublicModRoom` (in
`ModsJoinByCodeResult`'s `no-game`) is passed along as a `serde_json::Value`.

## Values

- Numbers: every serialized `f64` field carries `#[serde(with = "crate::serde_js::number")]` (or
  `opt_number`), which writes it as `JSON.stringify` does (`1`, not serde_json's `1.0`); numbers the manager
  puts into its JSON objects go through `mods_manager::num`. A new `f64` field needs the same: the goldens
  compare the JSON text.
- `types`: `x?: T` is `Option<T>` left out when `None`; `x?: T | null` is `Option<Option<T>>` (`None`
  absent, `Some(None)` null). Unions of strings that only pass through (a room status' `kind`, `state`,
  `step`) are `String`; numbers Dolphin writes are `f64`; `ModsState.status` is the status as Dolphin wrote
  it (`serde_json::Value`); records (`hashing`, `discAlone`, `roomGames`) are `serde_json::Map` in insertion
  order. Struct fields are in the type's order.
- Builds are kept as the stored JavaScript objects (`serde_json::Map`, insertion order) and changed as a
  spread changes them, so settings.json and the page get keys in the order they were stored in. A stored
  build field of the wrong type is read as absent; a room status from Dolphin is read field by field, a field
  of the wrong type absent.
- Errors of files are ppo-common's `NodeError` (Node's `code` and `message`; a plain `new Error(text)` has
  code ""); the FAT32 reader's are `ppo_brawl_assets::js::Error`. Functions that would throw on a damaged
  input (a short TMD, a menu read past its end, a bad title ID, a damaged manifest) return `Result` with
  Node's or V8's text.
- Many async functions have a `_sync` twin that runs on the caller's thread; the async ones run their file
  work on a blocking thread.
- `--mods-room`'s JSON (`mods_args.rs`) has its keys in the order the manager builds the object (a host's
  `lobby` before `codes`).

## Files

File calls are ppo-common's Node-style ones: renames are libuv's `MoveFileExW` (`node_fs::rename_sync`),
copies `node_fs::copy_file_sync`, unlinks `node_fs::unlink_sync`, and the recursive forced deletes of
gc_save, save_import (the staging folder, the store replaced, the backups pruned), room_save and
template_saves are `node_fs::rm_blocking`, the `fs/promises` `rm` steps. So a store with a file another
program holds open shared for delete is not deleted: the clean-up fails with ENOTEMPTY and keeps it
(`delete_errors.json`).

DolphinTool is started with `ppo_common::node_spawn` (`windowsHide`, as libuv starts it: without the
hidden `=C:` variables). Its output is read whole and decoded once, so a multi-byte character split between
two pieces reads whole. An error in the log is written `Error: <message>`.

## Behaviours to know

- `known_builds`: a key named like an `Object.prototype` member ("constructor", "__proto__") is no known
  build.
- `codes`: a game id whose first or third UTF-16 unit is half of a pair gives U+FFFD there (game ids are
  ASCII disc ids, so no caller reaches it); the golden test reads lone surrogates as U+FFFD.
- `save_import`: the backup folder is named by the millisecond, so two imports of one build in the same
  millisecond fail with EPERM on the rename onto the first one's backup, after the new save was staged. A
  failed recursive `mkdir` reports the path asked for.
- The catalog refresh writes the builds list from a read made before its disc reads, so a build added or
  changed meanwhile is lost; a host saves the room's save on the build read at the start; a host refused
  because a Dolphin is already open still logs that the room starts with no save before the refusal.
- `room_match`: the pick is left out of `choices` by address.
- The endpoints take the page's value as it is (`Registry::handle_wire`) and read it as JavaScript does
  (`payload.rs`), with V8's and Node's texts, the variable names esbuild's minified ones. A uid that is no
  text goes to the accounts manager as its text (`[]` as ""; `mods_joinByCode`'s "undefined" for none); a
  disc path that is no text reaches DolphinTool as its text, and a falsy one other than text and null is
  not kept in the new build. `mods_request` with a request of another shape than `ModRoomRequest` and
  `mods_setCodes` with a code whose lines are not all texts or whose `source` is no `ModCodeSource` are
  refused with the registry's text; `mods_updateBuild`'s `cardCodes` that is no codeset reads as null;
  `mods_setController` keeps any value as the setting and the state shows it, but a running room is told
  only `gc` or `wiimote`, and a Dolphin started meanwhile gets the default one. A Date's text names its zone
  by its IANA name.
- The log lines of work running at once (the built-in P+ and Brawl hashed together) can interleave
  differently from run to run; each task's own lines are in order.

## Tests

- `tests/cases` (`cargo test -p ppo-dolphin-mods --test cases`): cases per module.
- `tests/golden` (one binary, `main.rs`): recorded reference answers for every module's functions over
  generated inputs (`leaves.json`, `hashes.json`, `codes.json.gz`, `saves.json`, ...; Windows paths, with
  `.darwin` and `.linux` variants where paths differ). `sd_listing` runs `fake_dolphin_tool.js` through
  `node` as DolphinTool.
- `golden_manager`, `golden_endpoints`, `golden_payload`: the manager's 45 steps, the endpoints' 59 steps
  over all 29 channels, and 1,796 steps of payloads of every shape, each in a binary of its own (they
  capture the process's log and point USERPROFILE and APPDATA at their scratch folders).
- `spawn.rs`: how DolphinTool is started, against `spawn.json`, with ppo-common's stand-in program built as
  this crate's `ppo-dolphin-mods-probe`.
