# ppo-settings: port notes

`launcher/src/settings` in Rust: the settings' shape and defaults, the Settings file as
electron-settings kept it, the SettingsManager, what a changed setting does (setup.ts) and the
page's two endpoints. `cargo test -p ppo-settings`: 31 pass (29 unit tests, the manager's golden test, the `updateSettings` payload golden test).

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `settings/types.ts` | `types.rs` | no test file (3 tests of the port's own) | - |
| `settings/default_settings.ts` | `default_settings.rs` | no test file | `default_settings.json`: 7 (the replay folder's default with the product's folder there, an earlier name's, both, neither, no Documents folder) |
| `settings/settings_manager.ts` | `settings_manager.rs` | 5 / 5 of `settings_manager.test.ts`, same names (4 more of the port's own) | `settings_manager.json.gz`: 80 scenarios, 312 steps (below) |
| electron-settings 4.0.4 and write-file-atomic 3.0.3, as the manager uses them | `electron_settings.rs` | not ours (6 tests of the port's own) | in `settings_manager.json.gz` |
| lodash 4.18.1 `set` and `merge`, as electron-settings and the manager use them | `ppo_common::lodash` (moved there in work package 25; `ppo_settings::lodash` is it) | not ours | `lodash.json.gz`: 716 `set` calls, 539 merges |
| `JSON.parse`, `JSON.stringify(value, null, 2)`, `Date.prototype.toISOString` | `ppo_common::js_json` (moved; `ppo_settings::js_json` is it) | not ours | `js_json.json.gz`: 569 texts parsed (152 read, 417 refused with V8's message), 44 values written |
| a JavaScript value (key order, `undefined`, Date, NaN) and the bridge's form of it | `js_value.rs` | not ours (3 tests of the port's own) | - |
| `settings/ipc.ts` | `ipc.rs` | no test file | - |
| `settings/setup.ts` | `setup.rs` | no test file (10 tests of the port's own) | - |
| `settings/api.ts` | the page's half: not ported | - | - |

`settings_manager.json.gz` is made by the TypeScript SettingsManager on real files with the real
electron-settings (Electron and electron-log stood in for, `tests/golden/support.ts`). Each scenario
starts a manager on a profile folder and runs steps: changes one at a time and in batches, changes
not waited for, restarts, the file written another way, damaged, deleted or made read-only while the
launcher runs. After every step the Rust test (`tests/settings_manager_golden.rs`) compares the
file's bytes, each message to the windows, each `settingChange` event in order, how each save ended
(with its error text), `get()` with its key order, and the getters. The scenarios: a new install,
the Match Offline split, a disc that is gone, files with unknown settings, files that hold no object,
`undefined`, dates and NaN, keys that are no setting, and 40 made from a seed.

The golden tests of the manager and of the defaults run on Windows only (the files have Windows
paths and Windows' error texts).

The golden files are made again from `launcher/`:

```
node src-tauri/tools/golden/run.js src-tauri/crates/settings/tests/golden/default_settings.golden.ts > src-tauri/crates/settings/tests/golden/default_settings.json
node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/js_json.golden.ts | gzip -9 -n > src-tauri/crates/common/tests/golden/js_json.json.gz
node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/lodash.golden.ts | gzip -9 -n > src-tauri/crates/common/tests/golden/lodash.json.gz
node src-tauri/tools/golden/run.js src-tauri/crates/settings/tests/golden/settings_manager.golden.ts | gzip -9 -n > src-tauri/crates/settings/tests/golden/settings_manager.json.gz
```

## What is left

Nothing of `src/settings`. Not done, and not this crate's to do:

- The wiring in `app/`: making the manager at start, calling `setup`, and the three things under
  "Needs from others".
- On Linux and macOS nothing here was built or run (this PC is Windows). ppo-common's
  `write_file_atomic` has write-file-atomic's ownership and mode steps for them, written from its source.
- `updateSettings` given a RegExp, a wrapper object or an object that contains itself (run 2026-12-14,
  not fixed; nothing committed of it). update_payload.golden.ts was given 11 cases more at its end (in the
  bridge's form: a key that is a RegExp, a String object "potatoMode", a Number object 1, a BigInt object
  1n; a value that is a RegExp, a Boolean object false, a String object "x"; a value `{ k: 1, self }`
  that contains itself; an update that contains itself; updates a RegExp; updates a String object "ab").
  The script gave the same file twice (the diff only adds the cases) once its `get` record falls back to
  codec.ts' `encode` for a value `enc` cannot write (a cycle). The original, and what the port did
  (19 differences in 9 of the 11 cases):
  - a key's text is `String(key)` then split at dots: a RegExp is "/a.b/gi" (stored as `"/a": { "b/gi": 1 }`),
    a String object its text (it sets `potatoMode`), a Number or BigInt object "1". The port's
    `setup.rs` `string_of` gives "" for all four: add the arm for "regexp" | "booleanObject" |
    "numberObject" | "stringObject" | "bigintObject" | "ref" to ppo-common's `js_payload::string_of`
    (and the same in `js_string`, the Dolphin.ini option's text).
  - the hash after the handler: a BigInt object and a cycle (in the value or in the update itself)
    reject with V8's errors; the port answers success: use ppo-common's `js_payload::json_failure`.
  - a value that contains itself: the original keeps it in memory (`get` has it), the save's
    JSON.stringify throws so the Settings file is not written (an unhandled rejection), and the call
    rejects with the circle's error; the port writes the file with `"self": {}` and answers success.
  - updates a String object "ab": the original iterates it (two updates "a" and "b", whose key and
    value are undefined), tells the windows and answers success; the port refuses with `e is not iterable`.
  - a stored RegExp or wrapper as a value: the file is as the original's; the test's `get` comparison
    needs the golden's `enc` form for them (a RegExp and a Boolean/Number object are `{}`, a String
    object its indexes `{ "0": "x" }`): compare through such a mapping, not the tags.
  The extended script and its file are not in the repository: redo the 11 cases from this list.

The save itself is ppo-common's `write_file_atomic` (the copy this crate had, moved there): its
rename is libuv's `MoveFileExW` (`node_fs::rename_sync`) and the delete of its temporary file libuv's
unlink (`node_fs::unlink_sync`: a temporary file an antivirus holds open is left delete-pending, as
Node leaves it, where `remove_file` freed its name at once). Proved against the real write-file-atomic
by ppo-common's `tests/node_fs_calls.rs` (a read-only, a held and a folder target, a missing folder).

## How other crates use this

One `SettingsManager` is made at start and handed to every module. It is a handle: `clone()` is
cheap, every clone is the same manager, and it works from threads and from async code alike.

```rust
use ppo_settings::{SettingsManager, SettingUpdate};

// At start (main/install_modules.ts `new SettingsManager()`): reads <userData>/Settings.
// An Err is what the original's constructor throws.
let settings = SettingsManager::new(&app_info, events.clone())?;

// Reading: the typed settings, or one of the original's getters.
let all = settings.get();                       // AppSettings { accounts, settings, .. }
let iso = all.settings.iso_path;                // Option<String>
let delay = settings.get_game_input_delay(false);
let active = all.accounts.active_id;

// Changing: the change is made when the call returns (the launcher's copy has it, the windows
// were told, the subscribers ran). The future only waits for the Settings file; dropping it does
// not stop the save.
settings.update_setting("potatoMode", true).await?;
let _ = settings.update_setting("lastRunVersion", "0.3.0");            // not waited for
settings.update_settings(vec![SettingUpdate::new("theme", "dark"), SettingUpdate::new("isoPath", None::<String>)]).await?;
settings.update_setting("clipsFolder", ppo_ipc::js::undefined()).await?; // a root-level key taken away

// Subscribing (`onSettingChange`): called inside the change, with no lock held, with the new and
// the previous value in the bridge's form. It may read and change settings.
let _ = settings.on_setting_change("rootSlpPath", move |value, previous| { /* ... */ });

// Quitting (main.ts): wait for the saves on their way, for as long as main.ts waits.
if settings.is_saving() { let _ = tokio::time::timeout(wait, settings.when_saved()).await; }
```

- `get()` is `AppSettings` (`types.rs`): fields in snake_case, serde names the TypeScript's,
  numbers `f64`. A stored value of another type than its field reads as the default (see
  "Differences").
- `get_value()` is the same object as a `serde_json::Value` in the bridge's form (`ppo_ipc::js`),
  with every key that is stored, known or not, in the original's order. It is what the page gets.
- `update_setting(key, value)` takes anything that serializes. Keys are the TypeScript's
  (`"potatoMode"`); a key that is a setting goes under `settings`, any other at the root, as
  `isNestedSetting` decides.
- `on_setting_change` returns an `Unsubscribe`; dropping it leaves the listener on.
  `on_any_setting_change` is `on("settingChange", ...)`.
- `fresh_install()` and `impl ppo_platform::changelog_version::LaunchVersionSettings for
  SettingsManager` are what `noteLaunchVersion` needs.
- `SettingsError { name, message, code }` is the JavaScript error a save or the start ends with
  (`Error` with Node's text, `SyntaxError` with `JSON.parse`'s); it converts to `IpcError`.
- `setup::setup(&mut registry, SettingsSetup { .. })` is `setupSettingsIpc`. It is called inside
  the tokio runtime, after the manager and the Dolphin manager exist. It has no `events` argument:
  the manager already has the `Events` it was made with.

## Needs from others

`setup.rs` takes these; each is listed with the TypeScript call it stands for.

1. **The Dolphin manager** (`dolphin/manager.ts`), as `Arc<dyn DolphinManagerForSettings>`:

   | Trait method | TypeScript |
   |---|---|
   | `get_installation(launch_type)` | `dolphinManager.getInstallation(launchType)` |
   | `input_delay_for_running_game()` | `dolphinManager.inputDelayForRunningGame()` |
   | `send_input_delay_to_game(change)` | `dolphinManager.sendInputDelayToGame(change)` |
   | `send_input_display_to_game(input_display)` | `dolphinManager.sendInputDisplayToGame(inputDisplay)` |
   | `send_clip_hotkey_to_game(buttons)` | `dolphinManager.sendClipHotkeyToGame(buttons)` |
   | `write_quick_chat()` | `dolphinManager.writeQuickChat()` |
   | `send_chat_settings_to_game(disable_chat)` | `dolphinManager.sendChatSettingsToGame(disableChat)` |
   | `send_rank_display_to_game(shown)` | `dolphinManager.sendRankDisplayToGame(shown)` |
   | `install_dolphin(dolphin_type)` | `dolphinManager.installDolphin(dolphinType)` |
   | `subscribe_events(listener)` | `dolphinManager.events.subscribe(listener)` |
   | `is_netplay_running()`, `is_emissary_running()`, `netplay_online_dir()` | the same three of `dolphinManager`, which `watchLastOnlineDelay` reads |

   and of the installation it answers, as `Arc<dyn DolphinInstallationForSettings>`:

   | Trait method | TypeScript |
   |---|---|
   | `user_folder()` | `installation.userFolder` |
   | `add_game_path(game_dir)` | `installation.addGamePath(gameDir)` |
   | `set_default_iso(iso_path)` | `installation.setDefaultIso(isoPath)` (`LocalDolphinInstallation`'s: `ppo_dolphin_base`'s `DolphinInstallation` trait does not have it) |
   | `update_settings(options)` | `installation.updateSettings(options)` |

   A future of these should take its turn on Dolphin.ini when it is first polled (as
   `IniFile::modify` does): `setup.rs` polls a subscriber once inside the change, which is where the
   original's call queued its write.

2. **The replays module** (`replays/own_replay_folder.ts`), as `WithOwnReplayFolder`, a plain
   function `Fn(&str, &str, &[String]) -> Option<Vec<String>>`:
   `withOwnReplayFolder(netplayUserFolder, rootSlpPath, extraSlpPaths)`. `ppo-replays`'
   `own_replay_folder::with_own_replay_folder` has this shape. It is called on a blocking thread.

3. **The updater** (`electron-updater`), as `set_auto_install_on_app_quit: Fn(bool)`:
   `autoUpdater.autoInstallOnAppQuit = value`. `setup.rs` works the value out
   (`autoUpdateLauncher && getLauncherUpdateMode(process.platform) === "install"`); `platform` in
   `SettingsSetup` is `process.platform`.

Used as they are: `ppo_dolphin_base::last_online_delay::watch_last_online_delay` (setup.rs gives it
the two managers as its `LastOnlineDelayHost`), `ppo_common` (`input_delay`, `input_display`,
`quick_chat`, `clip_hotkey`, `launcher_update`, `product`, `node_error`, `js`),
`ppo_dolphin_base::node_path`.

`PartialSyncedDolphinSettings.input_display` is `ppo_dolphin_base::from_others::InputDisplaySettings`
for now (its file says it will take `ppo_common`'s). `setup.rs` fills it through JSON so that it
builds with either.

## Looks wrong in the original

Ported as it is unless "Differences" says otherwise.

- A Settings file that holds no object (`5`, `"text"`, `[1, 2]`) is never changed: lodash's `set`
  does nothing to a number or a text, and a list's named properties are lost when it is written.
  The launcher takes each change as saved (no error) and has lost them at its next start.
- A stored `settings` that is a text is spread into `{"0":"a","1":"b",...}` by the Match Offline
  split at start, and written so.
- `isNestedSetting` is `key in defaultAppSettings.settings`, which is true for every member of
  `Object.prototype` (`toString`, `constructor`, `hasOwnProperty`, ...): such a key goes under
  `settings`. lodash refuses `constructor` and `__proto__`, so the launcher's copy and the file
  do not get them, while the windows are told the change.
- An ISO that is gone is taken out of the launcher's copy at start, and stays in the file until
  another disc is picked.
- A Settings file that is not JSON, or that cannot be written when the Match Offline split wants
  to save, makes the constructor throw: the launcher does not start.
- A stored list shorter than its default (`quickChat` with 2 texts) keeps the default's tail:
  lodash's `merge` joins lists by index.
- `updateSetting` compares with `===`, so a list or an object is always a change, also when equal.
- In setup.ts, `isoPath`'s subscriber awaits the save of `launchGameOnPlay` before it tells the
  Dolphins the disc's folder: when the Settings file cannot be written, Dolphin.ini is not given
  the disc either.
- In setup.ts, `Promise.all` of the two Dolphins' writes: when one fails, the other still runs and
  what follows (`sendInputDisplayToGame`) does not.

## Differences

Where the port knowingly does not do what the original does.

- **A stored value of another type, read typed.** `get()` and the getters that go through it read
  each field as its type: a wrong-typed number or text reads as the default, a switch by its
  truthiness, a list keeps its texts. The original hands back whatever is stored
  (`getClipsFolder()` a stored `7`, `getRootSlpPath()` a stored `null`, `getEnableMusic()` a
  stored `"yes"`). `get_value()`, the file, the messages to the windows and the getters that
  normalise (`get_input_delay`, `get_quick_chat`, `get_input_display`, `get_clip_hotkey_buttons`,
  `get_offline_delay_frames`) are exact. The same holds in `setup.rs`: a changed value reaches the
  Dolphin manager as the option's type (a switch by truthiness, a text as `String(value)`), where
  the original passed the value itself (`sendChatSettingsToGame(undefined)` wrote no `disabled`).
- **What a value can be.** Values are JSON with `undefined`, dates and NaN/Infinity/-0. A list's
  named properties and holes, functions, and what the bridge carries as bytes are not modelled
  (bytes are written `{}`, as `JSON.stringify` writes a Map). A key path through a member of
  `Object.prototype` (`toString.x`) changes nothing here; the original set a property on the
  built-in function. A surrogate pair cut in half becomes U+FFFD. lodash's `set` makes a list up
  to index 2^20 - 1 here and refuses a larger one; the original made a sparse list.
- **The page's payload.** `ppo_ipc`'s registry takes `undefined` fields out of a payload before the
  handler sees it, so an `undefined` inside a setting's value arrives absent (Electron's clone kept
  it; neither writes it to the file), and a value with a `$ppo` key of its own is misread. A
  message to the windows has each update as `{ key, value }` only, but for `updateSettings`'s,
  which tells the page's updates as they came (their keys in their order, a missing `value`
  missing; one the page sent as `undefined` arrives missing too).
- **`updateSettings`'s payload** (setup.rs `handle_update_settings`, tests/update_payload_golden.rs
  against tests/golden/update_payload.json, 31 payloads): taken as the original takes it, the
  bridge's value (`Registry::handle_wire`, so no payload and null, and an `undefined` and a `null`
  in the list, are two things). No payload, null, `updates` that is not iterable (an ArrayBuffer
  too), a `null` or `undefined` in the list (the updates before it made in the launcher's copy
  only), and a BigInt in the payload (after the change, from utils/ipc.ts's hash) fail where and
  as the original fails. A text, a Map, a Set or a typed array as the list are gone through as
  `for...of` goes through them, and an update that is no object, or whose `key` is no text, sets
  what lodash's `set` makes of the key (`PageUpdate`: a number, null or undefined one key of its
  text, a list each item a key, `settings.<String(key)>` for a nested setting's name), with the
  windows told the list as it was sent. One text is not the source's: "e is not iterable", which
  run from the source is "updates is not iterable": the Electron launcher's bundle
  (release/app/dist/main/app.js, esbuild's minifier) names `change`'s parameter `e`, and that build
  is what the port replaces (the name is the minifier's choice, so another build of other source
  could name it otherwise). A key that is a Date is not taken by its text (no page sends one).
- **Threads.** Two changes made at the same moment from two threads are both made and saved in one
  order, but their messages and events may interleave; JavaScript had one thread. The saves run on
  a thread of the manager's own, one at a time in the order of the changes.
- **setup.rs, after a subscriber's first wait.** A subscriber runs inside the change up to its
  first wait, as in the original. What follows runs on the runtime's threads, beside the code that
  made the change, where the original ran it on the one thread between other work: two subscribers
  of one batch may write Dolphin.ini in the other order (each write is whole; the file ends the same).
- **Log lines.** An unhandled rejection is one line, `Unhandled rejection Error: <message>`, with
  no stack. A failed save in the last online delay's watch is logged as `Error: <message>` also
  when it was a `SyntaxError`.
- **The temporary file's name.** `Settings.<number>`: the number is a hash of the process id and a
  count; write-file-atomic's also hashes its own script's path.
- **`getAppSettingsSync`** answers through the bridge's form, which the page's codec decodes
  (`src/tauri/codec.ts`); an invalid Date in the settings arrives as 1970 (the codec's doing: see
  below).

## For the coordinator

- `src/tauri/codec.ts` `decode` of `{"$ppo":"date","v":null}` (an invalid Date, which `encode`
  writes so) gives `new Date(null)`, 1970-01-01, not an invalid Date. `decodeRecord` assigns
  `out["__proto__"] = ...`, which sets the prototype instead of making an own property.
- PORTING.md says a crate's `setup` is `setup(registry, events, ...)`. This crate's has no
  `events`: setup.ts sends nothing itself, and the manager is made before it with its `Events`.
- PORTING.md does not say whether a large golden file may be gzipped. Three here are
  (`*.json.gz`, read with `flate2` as a dev-dependency): plain they were 1 MB and more.
- `CARGO_TARGET_TMPDIR` has forward slashes on Windows when `CARGO_TARGET_DIR` is given with them;
  a test that compares Node's error texts has to turn them.
- The log's sink is one per process: this crate's tests that read the log share a lock
  (`test_support::log_lock`).
