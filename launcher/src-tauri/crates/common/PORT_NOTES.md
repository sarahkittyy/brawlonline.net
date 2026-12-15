# ppo-common: `src/common` and `src/utils`

One Rust module per TypeScript file, with the file's name: `ppo_common::<file>::<name>`
(`common/test_mode.ts` `readTestMode` is `ppo_common::test_mode::read_test_mode`). `src/utils` files are
modules of the same crate (`ppo_common::copy_file`). `ppo_common::js` is not a TypeScript file: it
holds JavaScript's string and number behaviour that the ports share (UTF-16 `length`/`slice`, `trim`,
default sort order, `String(n)`, `toFixed`, `Math.round`, `setTimeout`'s delay).

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| (JavaScript itself) | `js.rs` | - | `js.json`: 455 numbers as text, 2275 `toFixed`, 455 `Math.round`, 31 strings (length, trim, case, JSON, slice, sort) |
| `common/types.ts` | `types.rs` | no test file | - |
| `common/product.ts` | `product.rs` | 7 / 7 | - |
| `common/constants.ts` | `constants.rs` | no test file | - |
| `common/test_mode.ts` | `test_mode.rs` | 4 / 4 | `test_mode.json`: 178 |
| `common/launcher_update.ts` | `launcher_update.rs` | 4 / 4 | - |
| `common/preconditions.ts` | `preconditions.rs` | no test file | - |
| `common/delay.ts` | `delay.rs` | no test file | - |
| `common/chunk.ts` | `chunk.rs` | no test file | - |
| `common/clip_resolution.ts` | `clip_resolution.rs` | no test file | - |
| `common/interface_zoom.ts` | `interface_zoom.rs` | no test file | - |
| `common/chat_key.ts` | `chat_key.rs` | 5 / 5 | `chat_key.json`: 6696 key presses (every code, 20 layouts' symbols, 4 platforms, modifiers), 194 labels |
| `common/input_display.ts` | `input_display.rs` (not `INPUT_DISPLAY_LAYOUTS`, the page's preview) | 2 / 3 | `input_display.json`: 1035 stored values, 8 picture shapes |
| `common/input_delay.ts` | `input_delay.rs` | 14 / 14 | `input_delay.json`: 74 stored values, 26 numbers through every function, 624 offline cases |
| `common/clip_hotkey.ts` | `clip_hotkey.rs` | 5 / 5 | `clip_hotkey.json`: 340 masks, 224 histories each at 11 times and with 6 new hotkeys |
| `common/quick_chat.ts` | `quick_chat.rs` | 5 / 5 | `quick_chat.json`: 420 messages, 60 stored settings, 80 files |
| `common/badges.ts` | `badges.rs` | 3 / 3 | `badges.json`: 23 icon ids, 260 lists as the server could send them, each shown in the 6 places |
| `common/pplus_releases.ts` | `pplus_releases.rs` | no test file (1 / 1 of its case in `dolphin/install/pplus_versions.test.ts`) | `pplus_releases.json`: 220 names, 141 replay builds, 2799 pairs compared (1681 among release-like names, 1118 that differ in a number), 529 pairs with the same numbers and other letters (capitals, accents, a combining accent, spaces, ß, Greek, Cyrillic, Han) compared where the system's language is the file's (en-US), 24 sorts |
| `common/disk_space.ts` | `disk_space.rs` | no test file (2 / 2 of its cases in `dolphin/install/disk_space.test.ts`) | `disk_space.json`: 300 sizes, 80 messages, 140 texts through `isDiskSpaceError` and `withoutIpcPrefix` |
| `common/online_games.ts` | `online_games.rs` (+ `games_catalog.rs`: `server/config/games.json`, read where it is) | 3 / 3 | `online_games.json`: the list, 18 ids through every function |
| `common/stages.ts` | `stages.rs` | 4 / 4 | in `game_stages.json` and `rulesets.json` (P+'s table, 256 ids by name) |
| `common/game_stages.ts` | `game_stages.rs` | 8 / 8 | `game_stages.json`: 19 games (none, unknown, mm's 9, 8 others) through every function with ids 0-255, 68 builds, 40 filters |
| `common/game_special.ts` | `game_special.rs` | 4 / 4 | `game_stages.json` `special`: 19 games, 30 words each |
| `common/items.ts` | `items.rs` | 4 / 4 | `items.json`: the table, 140 switches (64 bits, all on / off, 11 bits set and cleared, 5 frequencies each) |
| `common/profile.ts` | `profile.rs` (`countries.json` read where it is) | no test file | `profile.json`: the three lists, 51 keys, 277 codes |
| `common/rulesets.ts` | `rulesets.rs`: the constants, `defaultMatchRules`, `defaultRuleset`, `stageName`, `specialOn`, `rulesetForServer`, `parseRulesetCode` (the rest is the page's, see Skipped) | 1 / 10 whole, and the lines about these of 3 more | `rulesets.json`: the constants and defaults, 12 games x 256 stage names, 263 codes (3 in Unicode 16's outlined capitals), 60 special boxes, 360 rulesets sent (9 of them errors) |
| `common/brawl_link.ts` | `brawl_link.rs` | 6 / 6 | `brawl_link.json`: 1100 links (265 acted on), 30 command lines |
| `utils/is_subdirectory.ts` | `is_subdirectory.rs` (+ `node_path.rs`: Node's `path.relative`/`resolve`/`isAbsolute`, win32 and posix) | no test file | `is_subdirectory.json`: 3182 pairs, each with win32 and posix `resolve`, `relative`, `isAbsolute`, `isSubdirectory` |
| `utils/file_exists.ts` | `file_exists.rs` | no test file | - |
| `utils/copy_file.ts` | `copy_file.rs` | 13 / 13 | `copy_file.json`: 30 hashes with their progress reports, 24 `throttleProgress` runs, the read-only copy |
| `utils/remove_tree.ts` | `remove_tree.rs` (+ `node_fs.rs`: Node's `rm`) | 4 / 4 | - |
| `utils/move_tree.ts` | `move_tree.rs` (+ `node_fs.rs`: Node's `cp`) | 6 / 6 | - |
| `utils/fetch_error.ts` | `fetch_error.rs` | 8 / 8 (the first, which makes a real request, is `node_fetch`'s test of the same name) | `fetch_error.json`: 800 error values |
| `utils/download.ts` | `download.rs` | no test file | `download.json`: 49 scenarios (7 with a Content-Length that is no whole number) with a scripted `fetch` (what was asked, how it ended, every progress report, the file) |
| (Node's fetch) | `node_fetch.rs` (on `ppo-http`'s undici) | - | `node_fetch.json`: 10 scenarios with Node's own fetch against a server on 127.0.0.1, each request head byte for byte |
| (Node's fs errors) | `node_error.rs` | - | texts checked against the launcher's Node on Windows 11 (see below) |
| (JavaScript's numbers, more) | `js.rs`: `parse_int_10`, `own_keys_in_order`, `math_hypot`, `sort_by_number` (ppo-replays'), `number_to_string_hex` (ppo-dolphin-base's) | - | `js_numbers.txt.gz`: `String(n)` of 150,000 doubles and 30,000 `toFixed`; `js_v8.json` (ppo-replays' `js.json`, same bytes): 533 numbers, 218 rounds, 5888 hypots, 300 sorts |
| (JavaScript's `Array.prototype.sort`, any length) | `js_sort.rs`: `array_sort`, V8's TimSort (array-sort.tq) with its comparator calls in its order; `js::sort_by_number` is the same sort below 64 items and only an insertion sort above | - | `js_sort.json.gz` (`js_sort.golden.js`, run with the launcher's Electron as Node, V8 13.2): 599 arrays of 2 to 600 items under comparators that are no order (NaN differences; mp4_concat.ts's `a.time - b.time \|\| a.track - b.track`): the order left, the count of calls and a hash of the pairs called. `sort_by_number` differs from V8 (order or calls) on 482 of them, none below 64 items |
| (JavaScript's Date) | `js_date.rs` (ppo-replays'): V8's `Date.parse` with its legacy forms, local time by IANA zone, `toISOString` | - | `js_v8.json`: 9230 parses, 1380 local dates, 1020 sets of fields in 6 zones, 170 ISO strings |
| (Node's path, more) | `node_path.rs`: `join`, `normalize`, `extname`, `basename`, `dirname`, `sep`, `delimiter`, `Flavor`, `Cwd` (ppo-replays') | - | `node_path.json`: the union of ppo-replays' and ppo-dolphin-base's paths and more, 154 paths x 6 functions, 1200 pairs, 1209 lists per flavour; `js_v8.json` paths |
| (JSON.parse / stringify) | `js_json.rs`, `js_value.rs` (ppo-settings') | - | `js_json.json.gz`: 569 texts parsed (417 refused with V8's message), 44 values written |
| (lodash `set`, `merge`) | `lodash.rs` (ppo-settings') | - | `lodash.json.gz`: 716 `set` calls, 539 merges |
| (Node's zlib) | `node_zlib.rs` (ppo-replays'): `inflateSync` | - | through ppo-replays' `replay_format.json` |
| (Node's os, net, regex classes) | `node_os.rs` (`tmpdir`, `mkdtemp`: ppo-dolphin-base's and ppo-brawl-assets'; `networkInterfaces`: ppo-main's copy), `node_net.rs`, `js_regex.rs` (ppo-main's copies) | - | unit tests |
| (Node's child_process) | `node_spawn.rs` (from ppo-dolphin-base, which re-exports it): `spawn` as libuv 1.46 starts a program; `node_exec.rs`: `execFile` on it (`exec_file_node`, `exec_file_blocking`; `exec_file` and `exec_shell` are the narrower calls ppo-main's copy had); `node_probe.rs` and `node_probe/main.rs`: the stand-in program and its comparison, for every crate's tests | - | `node_exec.json` (`node_exec.golden.ts`, see "Starting programs" below) |
| (AbortController) | `abort.rs` (ppo-dolphin-base's) | - | - |

How TypeScript shapes became Rust ones:

- A function with a default argument has two forms where both are used: `get_launcher_update_mode(platform)`
  and `get_launcher_update_mode_with(platform, mac_self_update)`.
- A constant that is computed (`PRODUCT_SLUG`, `defaultServiceUrls`, `appVersion`, `INACTIVE_TEST_MODE`)
  is a `const` where Rust can write it (with a test that it is what the TypeScript computes) and
  otherwise a function of the same name (`default_service_urls()`, `app_version()`, `inactive_test_mode()`).
- `process.env` is passed as a lookup: `read_test_mode(&test_mode::process_env, packaged)`.
- A thrown `Error` is a `Result` whose error type has the original message and converts to
  `ppo_ipc::IpcError` (`PreconditionError`, `TestModeError`).
- `is_subdirectory(parent, dir)` is the system's own (`path` in Node); `is_subdirectory_win32` and
  `is_subdirectory_posix` take the current folder as a parameter (tests, and paths of another system).
  `node_path::{relative, resolve, is_absolute}` are there for other ports that need Node's answers.
- Errors of the file system are `node_error::NodeError`: `code` is Node's (`ENOENT`, `EBUSY`, `EPERM`,
  by libuv's table of Win32 errors on Windows, the errno's name elsewhere) and `message` is Node's
  text (`ENOENT: no such file or directory, stat 'C:\x'`). Ports that branch on `err.code` or show
  `err.message` of an fs call can make one with `NodeError::from_io(&io_error, "open", path)`.
- `copy_file`: a progress callback is `FnMut(u64, u64) -> Result<(), E>`; its `Err` is the
  TypeScript callback throwing (it stops the copy and is what the call returns). `E` is the
  caller's error type and needs `From<NodeError>`. Options are `CopyOptions { .., ..Default::default() }`.
  `throttle_progress(f, interval_ms, now)` and `throttle_progress_default(f)`.
- `remove_tree(p)` / `remove_tree_with(p, RemoveTreeOptions { tries, delay_ms })`;
  `move_tree(from, to, MoveTreeOptions { tries, delay_ms, copy_fallback, log })`. The TypeScript's
  test hooks (`rm`, `rename`, `cp`) are the `_using` forms.
- `node_fs::rm_recursive_force` and `node_fs::cp_recursive` are Node's `fs.promises.rm(p, { recursive: true, force: true })`
  and `fs.promises.cp(a, b, { recursive: true, errorOnExist: true, force: false })` by Node's own
  steps (rimraf.js, cp.js), for other ports that call them directly.
- A setting that can hold anything (the settings file, Dolphin.ini, a payload) is taken as
  `&serde_json::Value`, as the TypeScript takes `unknown`: `normalize_input_delay(&Value)`,
  `normalize_input_display(&Value)`, `clip_buttons_at(&[Value], time)`. What comes out is typed
  (`i32` delays, `InputDisplaySettings`, `u32` button masks). JSON has no `undefined` or `NaN`: a
  missing setting is `Value::Null` (or `&[]` for a list, `None` where the TypeScript tells the two apart).
- `unknown` checked with a type guard has two forms: `badges::is_icon_id(&Value)` and `is_icon_id_str(&str)`,
  `pplus_releases::is_pplus_release(&Value)` and `is_pplus_release_str(&str)`.
  `replay_pplus_release(pplus, dolphin)` takes the two fields of `build` as `Option<&str>` (a value
  that is not a text counts as absent, as in the original).
- `compare_pplus_releases` gives the original's number; `pplus_release_order` is the same as an
  `Ordering` for `sort_by` (stable, like `Array.prototype.sort`).
- `is_disk_space_error(message)` takes the message (the original takes an Error or a text).
  `disk_space_message(DiskSpace { what, place, need_bytes, free_bytes })`.
- `normalize_quick_chat(&Value)` for a stored setting; `normalize_quick_chat_messages` and
  `quick_chat_file_text` take texts.
- A game (`GameRef`: mm's id, `undefined`, `""` or `null`) is `game_stages::GameRef`: `Id("cobalt-1.35")`
  (a `&str` converts), `Absent` (undefined: Project+) and `Unknown` (null: a game the launcher
  doesn't know). `GameRef::of_build(game_of_build(..))` and `GameRef::or_pplus(optional)` make one from
  an `Option`. Stage ids are `u32`.
- Lists the TypeScript builds when it loads are functions: `online_games()`, `countries()`,
  `item_switch_items()`, `item_switch_settings()`. Tables written out in the TypeScript are `const`s
  (`PPLUS_STAGES`, `ITEM_SWITCH`, `CHARACTERS`); their rows were copied by a script, and the golden
  files compare every row.
- A ruleset is a `serde_json::Value` (`rulesets::ruleset_for_server(&Value) -> Result<Value, IpcError>`,
  `default_ruleset() -> Value`): the main process passes rulesets between the page and the server
  as they are, with keys the launcher may not know and in the order they came, which a struct would
  lose. `RuleStyle`, `RulePause` and `StageChoice` are lists of their texts.
- `BrawlLink` is an enum that serializes to the TypeScript's objects (`{"kind":"create-room","ruleset":null,"isPrivate":false}`).
- A thrown JavaScript error whose `message`, `code` or `cause` the launcher reads is a
  `fetch_error::JsError` (`class`: TypeError, another Error, or an object that is not one;
  `message`, `code`, `errors`, `cause`). It converts from `NodeError` and to `IpcError`.
  `fetch_error_message(&JsError)`, `is_no_answer(&JsError)`.
- `fetch_retrying(fetch_impl, aborted, on_retry, delays_ms)`: `fetch_impl` is a closure that makes
  the request (the original's `fetchImpl(url, init)`), `aborted` a closure for `init.signal?.aborted`,
  and the error type is the caller's (it implements `fetch_error::NoAnswer`).
- `download(DownloadOptions { on_progress: Some(&mut f), overwrite: true, ..DownloadOptions::new(url, file) })`
  returns `Result<(), JsError>`. `download_with(&transport, options)` takes the `fetch` to use (the
  original's tests swap the global `fetch`). `node_fetch::NodeFetch` is that transport as Node's
  fetch (a thin form of `ppo_http::undici::Fetch`, one per process: the request written as undici writes
  it, the caller's header names in their case and order). `NodeFetch.request(url, RequestInit { method,
  headers, body, redirect: Redirect::Manual | Error, cache, signal })` takes the whole `init` and answers a
  `NodeResponse` with the final `url` and `redirected`; `JsError: From<ppo_http::HttpError>` (class, message,
  text code and cause).
- `appVersion` reads `release/app/package.json` with `include_str!` at build time (no copy).

## Tests not ported

- `input_display.test.ts` "draws every controller inside its 200 x 100 canvas": it tests
  `INPUT_DISPLAY_LAYOUTS`, which only the page's preview draws (`src/renderer`), so the layouts are
  not in the crate.

## Differences

- `test_mode`: `PPO_PPLUS_RELEASE`'s `size` is kept as an `f64` (JavaScript's number) and written
  to JSON as an integer. A size JSON.parse reads as `Infinity` (`1e999`) is an error in
  serde_json, so the whole value is rejected with the same message the original gives for a bad one;
  the original would reject it too (`Number.isInteger(Infinity)` is false).

- A Rust string cannot hold half of a surrogate pair. `badges::parse_badges` cuts a label at 60
  UTF-16 units as the original does; where that cut falls inside a pair the original keeps the
  first half and the port has U+FFFD in its place. `quick_chat` is given whole characters only.
  Not removable in this crate alone: the label would need a type that holds UTF-16 (`NameBadge.label`
  is a `String`, used by ppo-social), and the bridge to the page (ppo-ipc and the app) would have to
  write a lone surrogate into its JSON as an escape, which serde_json neither writes nor reads. What an
  outsider could see: nothing on screen (the page draws a lone surrogate and U+FFFD alike, as the
  replacement glyph); the page's script would find `label.length` the same and the last unit
  0xFFFD where the original has 0xD800..0xDBFF.

- `brawl_link::parse_brawl_link` reads the link with the `url` crate where the original has Node's
  `URL`. Both follow the WHATWG URL Standard; the 1100 links of the golden file (hosts, ports,
  escapes, dot segments, links without `//`, white space) are read the same.
- `items::with_item` with a bit outside 0-63 changes nothing; the original, given a negative bit,
  writes past the 8 bytes. Nothing passes one.
- `game_stages`, `game_special`: the original looks a game up in plain objects, so the id
  "constructor" or "toString" finds JavaScript's own members there (`knowsGameStages("constructor")`
  is true, `gameSpecialValue("vbrawl-v4", "constructor")` is a function). The port knows no such games or words.
- `ruleset_for_server`: a JavaScript object lists keys that are whole numbers first; a
  `serde_json` map keeps them where they were. No ruleset has such keys.

- `download`: A progress callback cannot fail (the original's could
  throw, which ended the download as an error; no caller's does). The folder is
  `Path::parent`, not Node's `path.dirname`. The file is opened before the first piece is written,
  and failing to open it is the call's error (see "Looks wrong").
- `node_fetch` is `ppo-http`'s undici: its deviations are that crate's (`crates/http/PORT_NOTES.md`,
  "Deviations": the TLS ClientHello and TLS error texts are rustls', only a name's first address is tried, so
  a name with several addresses none of which answers has one error where Node has an AggregateError).
  `NODE_EXTRA_CA_CERTS` is not read. The request heads, redirects, statuses, a body cut short and a port
  nothing listens on give Node's bytes and texts (golden file).
- `fetch_error_message` takes an object; of a thrown value that is not one (a text, a number) the
  original gives `String(value)`.

- `remove_tree`: the test hook has no options argument, so the original's check that `rm` is
  called without `maxRetries` has no Rust form; the ported test checks instead that each try is
  the whole tree from the top.
- `node_fs::rm_recursive_force` deletes a folder's children one after the other (Node starts them
  all at once): after a failure the same files are gone, the error is the first in folder order
  rather than the first in time.
- `node_fs::cp_recursive` does not port cp.js's `checkParentPaths` (walking up the destination's
  parents to see whether one is the source through a link) and does not copy a Windows folder's
  read-only attribute (`setDestMode`); `move_tree` copies a fresh unpack into a new folder, where
  neither can be told.
- `copy_file::force_clone` on Linux (ioctl FICLONE) and macOS (clonefile) is written from libuv's
  source and has not been compiled or run: this PC builds Windows only. On Windows it always fails
  with ENOSYS, as libuv does, and the chunked copy runs.
- `copy_file`: the next chunk is read while the current one is written, as in the original, but the
  progress report for a chunk comes after both are done (the original reports while the read may
  still be running). The sequence of reports is the same.
- `hash_file_with_progress` knows "md5", "sha1" and "sha256" (all the launcher asks for); another
  name fails with Node's "Digest method not supported".

## What was checked against the launcher's Node (Electron 34, Node 20.19.1, Windows 11)

- `intl.rs`: `localeCompare` and `normalize("NFKC")` with ICU4X 1.4, which has ICU 74's data (CLDR 44.1, Unicode
  15.1); V8's default locale is the system's (as in ppo-database's `collation`, copied here: this crate cannot
  depend on that one). `compare_pplus_releases` ends in it, `parse_ruleset_code` normalizes with it. Unicode 16
  gave the outlined Latin capitals and digits (U+1CCD6..U+1CCF9) compatibility forms, so the `unicode-normalization`
  crate (Unicode 16) read "𜳠𜳛𜳦𜳗𜳩𜳧" as KFQBTR where Node 20 refuses it; rulesets.json has three such codes.

Node's fetch: the headers it adds, its redirect limit and the statuses without a body were read
in undici's source inside that Electron (`process.binding("natives")`), then recorded from a
real request (`tests/golden/node_fetch.golden.ts`); a failed name lookup's error
(`getaddrinfo ENOTFOUND no-such-host.invalid`, code ENOTFOUND), a text that is no URL and a
scheme fetch does not speak were read by hand. On this PC Node gives up a connection to
127.0.0.1 after 250 ms unless address family autoselection is off, so the script turns it off.

The file system:

Run once by hand (not a golden file, the texts hold scratch paths): stat/open/rename of a missing
path, rmdir of a folder with files, unlink of a folder, rm of a tree with a read-only file, rm /
rename / unlink / open of a file another program holds without sharing (EBUSY for the file, EPERM
for renaming its folder), `copyFile(..., COPYFILE_FICLONE_FORCE)` (ENOSYS), and `cp` onto an
existing file, of a missing source, of a folder onto a file and into itself. The Rust tests
recreate the same situations and assert the same codes and texts
(`node_error::tests`, `node_fs::tests`, `remove_tree::tests::deletes_a_tree_once_a_held_file_is_let_go`,
`move_tree::tests::a_really_held_folder_is_copied`).

Starting programs (`node_spawn`, `node_exec`):

`tests/golden/node_exec.golden.ts`, run under the launcher's Electron as Node (Node 20, libuv
1.46), starts the stand-in program (`node_probe/main.rs`, built as `ppo-node-probe`; it uses no
crate so that any crate's tests can build it as a `[[bin]]` of their own) 35 ways with Node's own
`spawn` and `execFile`, and once from Electron's main process itself (no window); the same file
twice. `tests/node_exec.rs` starts it the same ways with `node_spawn::spawn` and
`node_exec::exec_file_node` and compares, key order included: the raw command line (arguments
with spaces, quotes, backslashes before quotes, empty ones, tabs, non-ASCII, a program path with
spaces and other scripts, verbatim arguments, `shell: true` through cmd.exe), the environment
block in its order (names that differ only in case, an empty `env`, the launcher's own, one
added), the working folder, the start-up flags and window state, the C runtime's descriptor
table, the standard handles (libuv's pipes, NUL for `ignore`, the mix `["ignore", "pipe",
"ignore"]`), the console (none when detached), the job (libuv's, flags 0x3C00; a detached child
and a program a shell starts are in the parent's), a missing program and a missing working
folder (ENOENT, emitted, with errno, syscall, path and spawnargs), a batch file (EINVAL, thrown),
`kill()` and `kill("SIGKILL")` (code null and the signal), and execFile's callback: output and
success, an exit code (and one above 2^31), maxBuffer passed on stdout (cut inside a character:
the cut is in UTF-16 units of the decoded text, so more bytes than the limit are kept, as Node
keeps them), on stderr and at the 1 MiB default, the timeout with SIGTERM and with SIGKILL,
`encoding: "buffer"`, an AbortSignal (the AbortError comes at once, before the exit), the error
object's `name`, `message`, `code`, `killed`, `signal` and `cmd` (and `child.exitCode`, which is
libuv's error number after a failed start).

Found by it and fixed in `node_spawn`: with no `env` the launcher's environment went to the child
with the names Windows hides (`=C:` and the like; Node's `process.env` leaves them out), seen in
27 of the 35 cases with that filter taken out. Electron's main process puts
`ORIGINAL_XDG_CURRENT_DESKTOP` into its own environment as it starts (`String(XDG_CURRENT_DESKTOP)`:
`"undefined"` on Windows, whatever it was before; checked by hand with both variables set), so
every program the Electron launcher starts with its environment has it:
`node_spawn::electron_env_additions` / `init_electron_env`, which the app calls first thing.

Added to `node_spawn` for the other callers: `NodeKiller::kill_with(signal)` and
`NodeChild::wait_exit()` (libuv reports the signal of a kill that was sent and no code, whatever
code TerminateProcess left), `shell_command` (normalizeSpawnArguments' `shell`), the batch-file
refusal, `spawn_error_is_emitted` and `uv_errno` (which failed starts Node emits and their
numbers), `process_env`. On macOS and Linux a detached child now gets `setsid()` as libuv gives it
(was a new process group only); `kill_with` sends the named signal and `wait_exit` names the
signal that ended a child. `Stdin::into_writer()` gives the parent's end of a child's input to
write to (`child.stdin.write(...)`, then dropped for `end()`; on Windows the overlapped named pipe
libuv made): network-default-gateway pipes its programs' input on macOS and Linux. Checked by the
unit test `writes_the_input_and_closes_it` (findstr on Windows, sort elsewhere).

Not compared: off Windows, nothing is (the Unix side is tokio's spawn: libuv also resets every
signal's handler to the default in the child and unblocks all signals, where Rust's std resets
the mask and SIGPIPE only, and libuv uses its own fork/exec with `O_CLOEXEC` descriptors as std
does); `stdio: "inherit"` and extra descriptors (no caller uses them); `uid`/`gid`, `argv0`,
`serialization` (no caller). A child's output that is decoded by the caller piece by piece
(`data.toString()` on each chunk, as several of the original's callers do) differs from a whole
decode only where a piece ends inside a multi-byte character, and the original itself varies there
with timing; execFile's own decode (`setEncoding`) does not, and `node_exec` decodes as it does.

## Tests that connect to this computer over TCP (`testing::loopback`)

On the PC the port is developed on, connections of this computer to itself stop getting through in
stretches (measured 2026-12-14 with plain Python: every connect given 0.5 s failed from 22:26:51 to
22:34:21, to 127.0.0.1, ::1, 127.0.0.2 and the PC's own address alike, to a listener open for an hour
as to one just opened; outside such stretches 0 of hundreds failed). Warming a new listener does not
help. What starts a stretch (measured 2026-12-15 with Node): a few thousand connections to 127.0.0.1 in a
few seconds from any process (3,621 in 2 s to a listener that answers, or a loop of connects to a port
nothing listens on); connections then stop getting through for about 20 to 25 s, longer while the churn
goes on (other crates' tests running at the same time, a golden script connecting case after case). 1 to
30 connects at a time did not start one. A test's stand-in server is best behind a named pipe (ppo-http's `socketPath`, see the social,
spectate, dolphin-install and accounts tests). Where the code under test must connect over TCP,
`testing::loopback` runs a watcher in the test process (a connect to its own listener every 200 ms)
and `again_when_held_up` / `checked_again_when_held_up` / `again_when_held_up_blocking` run a failed
case again only if the watcher saw a connection not get through while it ran, after connections have
got through for 30 s (a stretch has gaps of a few seconds in it: with 2 s a golden script was held
up again in each of its runs from 23:13 to 23:17), at most 3 times, each wait at most 10 minutes; each run again is printed on stderr
past the harness' capture with the failure it follows. A case that fails while connections get
through fails at once. Its own tests: `testing::loopback::tests` (the rule, with the watcher's
answers given). `tools/golden/run.js` does the same for a golden script that names 127.0.0.1: it
runs the whole script again, its standard output kept back until a run is trusted.

## Building while other crates are being made

`cargo test -p ppo-common` in the shared workspace fails whenever another crate's folder exists
without a complete manifest (`members = ["crates/*"]`). While that was so (the first four
commits), the tests were run in a scratch workspace with only `common`, `ipc` and `core` as
members (junctions to the real folders, since removed); from `quick_chat` on they ran in the real
workspace.

## Skipped, and why

- `common/group_by.ts`, `common/exists.ts`, `common/partition.ts`, `common/time_expiry_cache.ts`,
  `common/game_characters.ts`: no file outside `src/renderer` imports them.
- `common/input_display.ts` `INPUT_DISPLAY_LAYOUTS`: the page's preview only.
- `common/rulesets.ts`: `hazardsOn`, `withStageHazards`, `newRuleset`, `strikesUsed`, `picksUsed`,
  `suggestStrikes`, `normalizeRuleset`, `validateMatchRules`, `validateRuleset`, `rulesetProblem`,
  `rulesetFromJson`, `rulesetToJson`: the Rulesets page's. The main process imports
  `rulesetForServer` (accounts/client.ts) and the types (accounts/types.ts) only.
- `common/profile.ts` imports the type `SocialPlatform` from `@accounts/types`: `SOCIAL_PLATFORMS`
  has the platform as a text.
- `utils/ipc.ts`: not this package's (`ppo-ipc`).
- `utils/register_worker.ts`: glue for the `threads` library, not ported. What it does, for the
  ports of its callers: `registerWorker(name, worker)` logs `Spawning worker [name]...` (debug),
  starts the worker thread and waits up to 30 s for it, then logs `Worker [name] spawned successfully`
  (debug); on failure it logs the error itself (error level) and throws it. The worker it returns
  has `terminate()` and `onCleanup(callback)`. `terminate()` runs once (also on the app's `quit`,
  whose listener it removes): it logs `Disposing worker [name]...` (debug) and calls the worker's
  `dispose()` (a failure is logged as `Error disposing worker [name]:` with the error), runs the
  cleanup callbacks in the order they were added (a failure is logged as
  `Error in cleanup callback for worker [name]:`), then logs `Terminating worker thread [name]...`
  (debug) and ends the thread (`Error terminating worker thread [name]:` on failure). In Rust a
  worker is a task or a thread of the module that owns it; the log lines and the order (dispose,
  callbacks, end) are what to keep.

## What is left

Nothing that the main process uses. Not done: the files and functions under "Skipped", and the
checks named under "Differences" as not run (`copy_file::force_clone` on Linux and macOS, TLS
errors and names with several addresses in `node_fetch`). The crate has only been built and
tested on Windows.

## Needs from others

- `download::DownloadProgress::total` is the original's `totalBytes` (NaN, a fraction, a negative number or
  Infinity as the header has it); `total_bytes` stays the whole number it was. ppo-dolphin-install
  (`download.rs`, `pplus_release.rs`) passes `total.0` on since package 27. Through ppo-http's undici a Content-Length is digits or the response fails, so only a number
  past 2^64 differs there.

- `launcher/src-tauri/Cargo.lock` is changed by cargo for this crate's dependencies (`md-5`,
  `sha1`, `sha2`, `libc`, `icu_collator`, `icu_locid`, `icu_locid_transform`, `icu_normalizer`, `icu_provider` (1.4; `unicode-normalization` left), `url`, `ppo-http`; `reqwest` and `hyper` left). This package's
  commits do not include it: whoever owns the workspace files commits it.
- Work package 25 moved the ported crates' private JavaScript and Node helpers here. Switched:
  ppo-replays, ppo-dolphin-base, ppo-brawl-assets, ppo-social, ppo-settings (the last four keep their
  modules' names as thin forms of these for the crates that call them). Not switched yet:
  - `ppo-main` (another package was working in it): its `node_os`, `node_net`, `js_regex`, `node_exec`
    are copied here as they are; its `node_stat::ms_from_time` is `node_fs::time_ms`, `mtime_ms` and
    `mtime_date_ms` are in `node_fs`. Switch it by deleting its copies and using these.
  - ppo-replays' `js::Json` (a reader that keeps 8 levels) and its writers of tagged values, the
    JSON writers of ppo-dolphin-base (`JsNumber`, `json_stringify*`) and ppo-social (`json_stringify`,
    `string_of`): four writers of JSON text from `serde_json::Value`, each tested by its crate's golden
    files, not yet one.
  - ppo-dolphin-base's `from_others` `remove_tree`/`move_tree` (io::Error, not Node's texts) and its
    `InputDisplaySettings`, `ChatKeyPress`, `HighlightPlayItem`/`HighlightListView` copies.
- Not here yet: `JSON.parse` past the stack's depth (`js_json::parse` recurses; V8's parser has no
  depth limit: a text of some ten thousand brackets would overflow the stack here), `parseFloat`, Node's base64 reading (ppo-replays' `continuation.rs` has one),
  `path.parse`.

## Looks wrong in the original

- `utils/copy_file.ts` `copyFileWithProgress`: the clone and its `onProgress(size, size)` are in one
  `try` whose `catch` is empty, so a progress callback that throws after a successful clone (a
  cancel) is swallowed and the file is then copied again in chunks over the clone. Ported as it is.
- `utils/move_tree.ts`: with `tries: 0` it throws `undefined` (or, with `copyFallback`, a TypeError
  about reading `message`). Nobody passes 0; the port returns an error with that TypeError's text.
- `common/pplus_releases.ts` `comparePPlusReleases` falls back to `localeCompare` with the system's
  language, so two names with the same numbers could sort differently on two PCs. Release names are
  limited to characters every language orders the same way, so nothing shows.
- `common/badges.ts` `parseBadges` cuts a label with `slice(0, 60)`, which can leave half an emoji at
  the end of a 60-unit label.
- `common/game_stages.ts` (`TABLES`, `PAGE_SIZES`, `HIDDEN`, `OFF_SELECT`) and `common/game_special.ts`
  (`BRAWL_VALUES`, `BRAWL_HELP`, `BRAWL_ROWS`) are plain objects indexed by a game id or a word from
  outside: an id such as "constructor" finds `Object`'s own members (`key in TABLES` is true for it).
- `common/brawl_link.ts`: `brawlonline:play` and `brawlonline:room/create?ruleset=...` (no `//`) are
  acted on like the links with `//`, since the host and the path are joined before they are compared.
  Harmless; ported as it is.
- `utils/download.ts`: the write stream's `error` is listened for only after `out.end()`, so a
  write that fails while the body is still arriving (a full disk) is an `error` event nobody
  listens to at that moment. What Node does with it was not tried here.
- `utils/download.ts`: with `overwrite` and without `resume`, a failed download deletes the file
  that was there before (a 404 loses the old copy). And a 206 answer to a request that had no
  `Range` whose range starts at 0 is taken as a continuation, which appends to the old file.
