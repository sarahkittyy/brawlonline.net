# ppo-platform: port notes

What the old main process took from Electron's `app` object, the first steps of `main/main.ts`
(before the modules are installed), and the log (electron-log 5.4.3 as main.ts sets it up).
Plain Rust: no Tauri dependency. The references are Electron 34.5.8 (Chromium 132, Node 20.19.1),
electron-log 5.4.3 and os-name 5.1.0, as installed in `launcher/node_modules`.

`cargo test -p ppo-platform` on Windows: 89 tests pass (78 unit tests, 7 in `tests/electron_log.rs`,
2 in `tests/electron_log_ipc.rs`, 2 in `tests/electron_live.rs`).

## What is ported

| TypeScript / Electron | Rust | Tests of the TypeScript ported | Golden files and other checks |
| --- | --- | --- | --- |
| `app.getName()`, `getVersion()`, `isPackaged`, `getPath(...)`, `process.resourcesPath`, `process.cwd()` | `app_info.rs`, `paths/` | none exist | Windows: `tests/electron_live.rs` runs the launcher's Electron and compares home, appData, temp, desktop, documents, downloads, videos, userData, logs and resourcesPath. Linux and macOS: unit tests of the rules only (6 tests), see "Not verified" |
| `app.getLocale()` | `locale.rs` | none exist | Windows: compared with the launcher's Electron in `tests/electron_live.rs`. The list of 55 locales is compared with the `locales/*.pak` of the installed Electron. 7 unit tests of Chromium's rules |
| main.ts, staging-env.json | `staging_env.rs` | none exist | 2 unit tests |
| `common/test_mode.ts` | `ppo_common::test_mode` (not this crate) | in ppo-common | |
| `main/legacy_user_data.ts` | `legacy_user_data.rs` | 5 of 5 | |
| `main/linux_input_method.ts` | `linux_input_method.rs` | 6 of 6 | |
| `main/appimage_name.ts` | `appimage_name.rs` | 4 of 4 | |
| `main/flags/flag_builder.ts` | `flags/flag_builder.rs` | 14 of 14 | |
| `main/flags/flags.ts` | `flags/flags.rs` | none exist | 1 unit test |
| `main/bootstrap.ts` (with os-name and macos-release) | `bootstrap.rs` | 2 of 2 | `operating_system_name.json`: 59 platform and release pairs from the TypeScript. `os_release()` is compared with `os.release()` of the launcher's Electron. A test of the field order of `AppBootstrap` |
| `main/changelog_version.ts` | `changelog_version.rs` | 4 of 4 | 1 more unit test |
| `main/url_scheme.ts` and Electron's `setAsDefaultProtocolClient` / `isDefaultProtocolClient` | `url_scheme.rs` | 1 of 1 | `url_scheme.json`: the desktop entry for 9 AppImage paths and the entry's file name, from the TypeScript. Windows: `tests/electron_live.rs` lets Electron register a scheme made for the test, registers a second one from Rust, compares the two registry trees (`reg query /s`), and has each side read the other's key; both keys are deleted |
| electron-log 5.4.3, file, console and ipc transports, `__ELECTRON_LOG__` | `log/` | electron-log's own tests are not ported | `electron_log.json`, made by electron-log under the launcher's Electron, see below |
| main.ts, the order of the first steps | `startup.rs` | none exist | 6 unit tests (a release, a development run, test mode, SteamOS, a staging file, the legacy folder) |

### An endpoint's rejection

utils/ipc.ts logs what a handler threw with `log.error(err)` on the scope "ipc".
`log::ipc_rejection_line(&IpcError)` is that line's text: an object or an array the handler threw
(`IpcError::thrown`, the database worker's `{ code }`) as electron-log's `util.inspect`, an Error as
its stack's first line, anything else as its text. `tests/golden/ipc_rejection.golden.js` runs the
real `makeEndpoint` and the handler ipcMain holds in the launcher's Electron for 20 rejections (plain,
nested, deep, long and empty objects, arrays, strings, numbers, a boolean, null, undefined, Errors
with and without extra fields, a TypeError, objects with a `message`); `tests/ipc_rejection.rs`
compares all 20 (an Error's stack frames are counted, not compared). An Error's extra fields are
not written by electron-log either.

### The log's golden file

`tests/golden/electron_log.golden.js` runs in the main process of the launcher's Electron with the
profile in a scratch folder and a fixed clock, and writes `electron_log.json`:

- 110 log calls of the main process: for each, the bytes added to main.log, the console's text and
  the console's text with terminal colours. Single texts (empty, `%` placeholders alone, several
  lines, non-ASCII, control characters), every level with and without a scope, several arguments,
  Errors with stacks (alone, after a text, after a placeholder), undefined, null, booleans, numbers,
  every `util.format` placeholder (`%s %d %i %f %j %o %O %c %%`, too few and too many arguments),
  `%c` styles, objects and arrays (key quoting, index keys, depth 0 to 7, lists of 7 to 250 items,
  texts longer than 10000 characters, texts with line breaks, quoting of `'`, `"` and a backquote,
  objects exactly at the 80 column break), and the file's level filter.
- 19 messages as the page sends them: built with electron-log's own page-side serializer, encoded
  with the bridge's codec (`src/tauri/codec.ts`), and given to electron-log's `__ELECTRON_LOG__`
  listener. With a scope, an Error, a Map and a Set (also inside an object), undefined, NaN, a
  typed array, a level electron-log does not know, a scope longer than any of the main process,
  and the file's level filter.
- 7 error reports of the page (`cmd: "errorHandler"`), 4 questions of the page (`invoke`).
- What the `ipc` transport sends the pages (`ipc` of every case above: the main process's calls,
  none for the page's own messages, the page's error reports and an unknown question, which the
  main process logs), and `ipcCases`: messages of the page that are not its logger's (no
  `processType: "renderer"`: they go back as the main process's, with the page's own fields,
  `variables` merged, a level it does not know written as info), a `__proto__` key (it makes no
  key), falsy values, index keys, data deeper than the transport's depth 3, and a call below the
  file's level (still sent). The golden run has no window: `externalApi.sendIpc` is replaced by one
  that keeps the message, encoded with the bridge's codec. `tests/electron_log_ipc.rs` compares
  every one, the date of messages the main process dated on arrival masked.
- Rotation: 25 lines with a size limit of 600 bytes, with main.log and main.old.log as they are
  left; and the same when main.old.log's name cannot be taken (the cropped file).

`tests/electron_log.rs` compares all of it byte for byte. The times in the file are those of the
PC that made it; on a PC in another time zone the test rewrites the expected time of the page's
messages (they carry a moment, not a local time) and compares the rest unchanged.

To make the golden files again, from `launcher/`:

```
node src-tauri/tools/golden/run.js src-tauri/crates/platform/tests/golden/operating_system_name.golden.ts > src-tauri/crates/platform/tests/golden/operating_system_name.json
node src-tauri/tools/golden/run.js src-tauri/crates/platform/tests/golden/url_scheme.golden.ts > src-tauri/crates/platform/tests/golden/url_scheme.json
node_modules/electron/dist/electron.exe src-tauri/crates/platform/tests/golden/electron_log.golden.js <an empty scratch folder>
    (then copy <scratch>/electron_log.json to tests/golden/)
```

The renames (the log's rotation to main.old.log, the legacy userData folder, the AppImage's name) are ppo-common's
`node_fs::rename_sync`, libuv's (MoveFileExW on Windows): Rust's POSIX rename replaced a main.old.log another
program has open shared for delete, where the original's fails and keeps the log's end
(`tests/electron_log.rs`' `a_log_whose_old_log_another_program_has_open_keeps_its_end`, not in the original's
tests, failed with it). `legacy_user_data::Fs::rename` answers Node's error (`NodeError`) instead of an
`io::Error`.

## How the app should call this at start

In main.ts's order. `startup::start` does steps 1 to 6 in one call.

```rust
// First thing in main(), before any other thread exists (it sets environment variables).
let (prepared, log) = ppo_platform::startup::start(
    &StartInput {
        identity: AppIdentity {
            packaged,                  // app.isPackaged
            version,                   // app.getVersion(): the build's constant
            resources: None,           // Some(folder) to say where process.resourcesPath is, else beside the exe as Electron has it
        },
        argv: std::env::args().collect(),
        node_env_development: false,   // NODE_ENV === "development"; the release build fixed it to "production"
        debug_prod: false,             // DEBUG_PROD === "true"
    },
    write_log_file,                    // see "The log file while the sidecar runs"
)?;                                    // Err: a PPO_* test switch has a bad value (readTestMode threw, the old launcher did not start)
```

What `start` does, in order:

1. The name: `Brawl Online`, `Brawl Online-dev` when not packaged (`prepared.app.name`), and on
   Windows the AppUserModelID (`product::APP_ID`).
2. `GTK_IM_MODULE=gtk-im-context-simple` on SteamOS and in gamescope (`prepared.gtk_input_method`).
3. A staging build's `<resources>/staging-env.json`: its `PPO_*` text values become environment
   variables, unless the variable is already set (`prepared.staging_env`).
4. Test mode (`prepared.test_mode`): with `PPO_USER_DATA_DIR`, userData is that folder and the logs
   are `<that folder>/logs`; both are made.
5. Otherwise the userData folder is made (Electron makes it when asked for its path) and the legacy
   folder check runs (`prepared.legacy_user_data`).
6. The log is installed (`ppo_core::log::set_sink`): the file's level is info in development and
   test mode, else warn; the console gets every line. A panic is logged as `Unhandled Error: ...`
   (`log.errorHandler.startCatching()`).

Then the app, as main.ts goes on:

7. The single instance lock (not in this crate).
8. `prepared.flags` (`getConfigFlags()`) goes to the modules.
9. `prepared.remote_debugging_port` (test mode's port, else 9222 in development, else none) is for
   the web view; on macOS in test mode main.ts also passed `use-mock-keychain`.
10. `prepared.log_start_lines()` once the modules are installed: the GTK line, the legacy folder
    line and the test mode line, as main.ts logs them at that point.
11. After the app is ready: `changelog_version::note_launch_version(&settings, &prepared.app.version).await`
    (the settings manager implements `LaunchVersionSettings`), then
    `url_scheme::register_url_scheme(&RegisterOptions { packaged, test_mode: prepared.test_mode.active, exe })`
    on a thread of its own (the original does not wait for it; on Linux it runs `xdg-mime`).
12. `bootstrap::get_app_bootstrap(&prepared.app, BootstrapEnv { is_development, test_mode, flags }, update_state)`
    is the answer to the page's bootstrap request. `is_development` there is
    `NODE_ENV !== "production"`, which is not `prepared.is_development`.
13. The page's log: a `send` on `log::renderer::CHANNEL` goes to `log.renderer_message(&value)` (the
    value as the bridge's codec encodes it); on `Outcome::ErrorBox { title, content }` the app shows
    an error box as electron-log did. An `invoke` on the same channel is answered with
    `log.renderer_invoke(&payload)`.
14. The updater's AppImage install goes through `appimage_name::do_install_keeping_app_image_name`
    (the updater implements `AppImageInstaller`).

Other code logs through `ppo_core::Scope` (one text). A call that had several arguments in the
TypeScript (`log.error("Could not ...:", err)`) writes the same line with
`LOG.error(ppo_platform::log::format_text(&["Could not ...:".into(), Arg::Error(stack)]))`, or
goes to `Log::log(level, scope, args)` directly.

## The log file while the sidecar runs

While the old main process runs beside the Rust one (the sidecar of PORTING.md), it writes
`<userData>/logs/main.log` itself with its own electron-log. Two processes appending to one file
would each rotate it by their own count of its size (electron-log reads the size once and then
adds what it wrote itself), so one of them would rename the file under the other.

The choice is the app's: `startup::start(input, write_log_file)` (`LogOptions::write_file`).
With `false` this process writes no file (the console still gets every line) and `Log::file()` is
`None`. Nothing in `app/` was changed for this. Three ways to use it while the sidecar is there:
write no file from Rust; or write no file and send each line to the sidecar to log; or give the
Rust side a file of its own (`LogOptions::file`), which bug reports would then need to include.
When the sidecar is gone, `true`.

## What is left

- macOS and Linux have never been compiled or run (this PC has only the `x86_64-pc-windows-msvc`
  target): `paths/mac.rs` and `paths/linux.rs` system calls, `locale.rs`'s macOS and Linux parts,
  `url_scheme.rs`'s Launch Services calls (`core-foundation`), `log/time.rs`'s `localtime_r`,
  `bootstrap.rs`'s `uname`. Their pure rules have unit tests that run on Windows.
- electron-log's third transport, `ipc` (`log/ipc.rs`: main process lines shown in the page's
  devtools console), is ported, and off until the app gives it a sender: see "Needs from others".
- The error box of electron-log's error handler ("A JavaScript error occurred in the browser
  process") is not shown by this crate (it has no window code): a panic is logged; the app shows
  the box (`app/src/applog.rs` `error_box` after a panic, and for the page's
  `Outcome::ErrorBox` in `app/src/life.rs`). Its content for a panic is `log::panic_stack`, see
  "Differences that remain".
- `app.setPath("sessionData", ...)`: the web view's profile folder must be
  `prepared.app.paths.user_data`; that is the app's.

## Not verified against the original

- Linux folders (XDG rules, `user-dirs.dirs`), Linux locale (GLib's `g_get_language_names` with
  `locale.alias`), macOS folders and locale (`NSBundle.preferredLocalizations`): written from the
  source of Chromium 132, Electron 34 and GLib, never compared with a running Electron.
- macOS `temp`: `NSTemporaryDirectory()`'s folder, taken here from `confstr(_CS_DARWIN_USER_TEMP_DIR)`
  without the closing slash.
- `locale::canonical_locale` stands for ICU's canonical form of a locale name and covers the
  common shapes (`en_US.UTF-8`, `sr_RS@latin`, `zh_Hant_TW`), not all of ICU.
- `log/inspect.rs`'s width of a character (for the alignment of lists of more than 6 items) uses
  the East Asian wide ranges of Node's fallback, not ICU's table: a list with rare wide or
  combining characters could be aligned differently. The golden file has Japanese, an emoji and
  full-width Latin, which match.
- The console's colours of values (numbers yellow, texts green on a terminal) are not written: the
  time and scope are coloured as electron-log colours them, the values are plain.
- The console transport when stdout is closed: turned off at the first failed write, as main.ts
  does; not run against a closed pipe.
- Rotation was compared at a size limit of 600 bytes, not at the real 1 MiB.
- A page message whose `date` is a text other than `toISOString`'s form gets the present time
  (`new Date(text)` reads more forms; electron-log's page side only sends this one).

## Differences that remain

- A Rust error has no JavaScript stack, and this cannot be removed. An `Arg::Error` carries what
  stands for the stack; for a Rust error that is `Error: <message>`, the first line of what the old
  launcher wrote, without the `    at ...` lines. In the Electron launcher those lines name its
  bundle, minified: a line of main.log from a run of the Electron launcher in this worktree
  (2026-12-13) is `Error: No playback Dolphin found at: ...` followed by
  `    at EF.findDolphinExecutable (<launcher>\release\app\dist\main\app.js:115:7339)`,
  `    at async EF.validate (...app.js:115:10223)`, `    at async qk.installDolphin (...app.js:124:12886)`
  and two more: the class names are the minifier's (`EF`, `qk`), the line and column are places in
  `app.js`, and both change with every build of the bundle; the path is where the launcher is
  installed. None of it is something a Rust process has or could give the same: no frame text is
  stable between two builds of the original itself. What an outsider can tell: an error line in
  main.log has no `    at` lines under it (the first line, `Error: <message>` or `<Name>: <message>`,
  is the same). The same for a page error report that has a message and no stack (the old main
  process made the Error itself, so its frames were electron-log's files), and for what the `ipc`
  transport sends of those.
- The `ipc` transport, for a message of the page that is not its logger's (the page's logger
  always sends `processType: "renderer"`, so the launcher's page sends none): a `variables` that is
  a typed array is not spread into the message's `variables` by index (an object, a list and a
  text are). Not compared with the original.
- A panic line is `Unhandled Error: <message>` and `    at <file>:<line>:<column>` of the Rust source.
- Every line is padded for the longest scope of the old main process (28 characters,
  `replay_indexing_pool_manager`) from the first line on. electron-log pads for the longest scope
  made so far: the old launcher's first lines, written while its modules were still loading, could
  be padded less. `log/mod.rs` has a test that reads the longest label from the TypeScript.
- A value that is in the argument list twice: electron-log's pass through JSON drops the second
  one inside one argument; `Arg::Json` cannot say that two values are the same object.
- A BigInt as an argument: electron-log's console transport throws on it (`JSON.stringify`), so the
  old launcher wrote no line and raised an error; `Arg::BigInt` writes `123n`.
- staging-env.json that is not JSON: the message on stderr is `staging-env.json: ` and serde's
  wording of the error, not V8's.

## Needs from others

- **App** (`app/src/host.rs`, `endpoint_error_line`): write an endpoint's rejection with
  `log::ipc_rejection_line(&err)`; until it does, a thrown object is logged as its `String()`,
  "[object Object]" (2026-12-15).
- **Settings manager**: implement `changelog_version::LaunchVersionSettings` (`last_run_version`,
  `fresh_install`, `set_changelog_pending`, `set_last_run_version`).
- **Updater**: implement `appimage_name::AppImageInstaller`; give `get_app_bootstrap` the update
  state as JSON (`AppBootstrap::update_state` is `Option<serde_json::Value>`, written as
  `undefined` when `None`).
- **App**: the calls of "How the app should call this at start"; the single instance lock; the
  error box for `Outcome::ErrorBox` and for a panic; the web view's remote debugging port and
  profile folder; the choice of `write_log_file`. And electron-log's `ipc` transport: when
  `prepared.log_ipc` (not packaged, not development), `log.set_ipc(Some(sender))` with a sender
  that hands the value to every window's page as the event `log::ipc::CHANNEL`
  (`__ELECTRON_LOG_IPC__`; Electron sends to each window whose page is neither destroyed nor
  crashed; the bridge already listens), and must not log. Done in `app/` since commit `956415b8d`
  (`main.rs`, `Host::deliver`; app PORT_NOTES "Closing (22d)", section 2). While the sidecar
  writes main.log, its own electron-log sends its lines to no window (it has none). And
  `Log::end` (or `Log::flush`) before the process ends at once (`std::process::exit`): lines are
  logged from many threads here, and one could otherwise reach the console and not the file (seen
  in a second start: "Game asset cache" on stdout, not in main.log). electron-log wrote each line to
  both before the next line of JavaScript, so a line is in both or neither; `flush` waits for the
  lines being written, `end` also keeps any later line from being begun. The app calls `end` before
  a second start exits. And `log::preload::write(userData)` at `ready`, in every start, before the
  modules' `whenReady` waits go on: electron-log's `initialize()` writes `electron-log-preload.js`
  into the profile then (the launcher's build bundles electron-log, so the file beside its source
  is not there). Its function text is the minified one of the Electron launcher's build: a test
  checks it against `release/app/dist/main` when that is there; a new build of the Electron
  launcher can change it.
- **macOS bundle**: the Info.plist must declare the `brawlonline` scheme (`CFBundleURLTypes`), as
  electron-builder.json's `protocols` did; Launch Services only accepts a handler that declares it.
- **Workspace `serde_json`**: it is built without the `float_roundtrip` feature, so reading a
  number from JSON can be one step off: `123456789012345680000` is read as the double that
  JavaScript writes as `123456789012345670000`. A number that goes from the page or a file through
  `serde_json` and is written again can so differ from what JavaScript wrote. Found by the log's
  golden test (the case is left out of the golden file and named in the script).
- **ppo-common** is used for `product`, `test_mode`, `launcher_update` and `js`. This crate has its
  own `node_error.rs` (Node's wording of a file system error) from before ppo-common had one; the
  two can become one. `js.rs` here has `parseInt`, `parseFloat`, `Number(text)`, `padStart` and
  `padEnd`, which ppo-common does not have.
- **ppo-core**: nothing is missing from `AppInfo`. What main.ts knows besides it (test mode,
  development, flags, the remote debugging port, the log file) is in `startup::Prepared`.

## Looks wrong in the original

- **The legacy userData migration never moves anything.** main.ts calls
  `migrateLegacyUserData(app.getPath("userData"), ...)`, and Electron makes the userData folder
  when it is asked for its path (seen with the launcher's Electron 34: the folder is not there
  before `getPath("userData")` and is there after; `tests/electron_live.rs` asserts it). The
  migration then finds the current folder and leaves both alone, so a profile under the old name
  `PlusOnline` is not carried over. The port does the same (`startup::prepare` makes the folder
  first); `legacy_user_data.rs` itself is a faithful port and moves a folder when asked before the
  new one exists.
- Electron's `setAsDefaultProtocolClient` answers true on Windows whether or not the registry took
  the values (it tests Win32 error codes with `FAILED`), so main.log's `Registered for
  brawlonline:// links: true` says nothing. Ported as is.
- On Linux, Chromium's `documents` and `downloads` are the home folder itself when
  `user-dirs.dirs` does not name them (only `desktop` falls back to `~/Desktop`, and `videos` to
  `~/Videos`). Ported as is.
- A message from the page with a level electron-log does not know is written to main.log as
  `info` and passes the file's level filter even when the file only takes warnings. Ported as is.
- A Map or a Set logged by the page is `{}` on the console and has its entries in main.log
  (electron-log's console transport copies own fields before its pass through JSON). Ported as is.
- A BigInt in a log call makes electron-log's console transport throw (see above).
