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
| `common/pplus_releases.ts` | `pplus_releases.rs` | no test file (1 / 1 of its case in `dolphin/install/pplus_versions.test.ts`) | `pplus_releases.json`: 220 names, 141 replay builds, 2799 pairs compared (1681 among release-like names, 1118 that differ in a number), 24 sorts |
| `common/disk_space.ts` | `disk_space.rs` | no test file (2 / 2 of its cases in `dolphin/install/disk_space.test.ts`) | `disk_space.json`: 300 sizes, 80 messages, 140 texts through `isDiskSpaceError` and `withoutIpcPrefix` |
| `common/online_games.ts` | `online_games.rs` (+ `games_catalog.rs`: `server/config/games.json`, read where it is) | 3 / 3 | `online_games.json`: the list, 18 ids through every function |
| `common/stages.ts` | `stages.rs` | 4 / 4 | in `game_stages.json` and `rulesets.json` (P+'s table, 256 ids by name) |
| `common/game_stages.ts` | `game_stages.rs` | 8 / 8 | `game_stages.json`: 19 games (none, unknown, mm's 9, 8 others) through every function with ids 0-255, 68 builds, 40 filters |
| `common/game_special.ts` | `game_special.rs` | 4 / 4 | `game_stages.json` `special`: 19 games, 30 words each |
| `common/items.ts` | `items.rs` | 4 / 4 | `items.json`: the table, 140 switches (64 bits, all on / off, 11 bits set and cleared, 5 frequencies each) |
| `common/profile.ts` | `profile.rs` (`countries.json` read where it is) | no test file | `profile.json`: the three lists, 51 keys, 277 codes |
| `common/rulesets.ts` | `rulesets.rs`: the constants, `defaultMatchRules`, `defaultRuleset`, `stageName`, `specialOn`, `rulesetForServer`, `parseRulesetCode` (the rest is the page's, see Skipped) | 1 / 10 whole, and the lines about these of 3 more | `rulesets.json`: the constants and defaults, 12 games x 256 stage names, 260 codes, 60 special boxes, 360 rulesets sent (9 of them errors) |
| `common/brawl_link.ts` | `brawl_link.rs` | 6 / 6 | `brawl_link.json`: 1100 links (265 acted on), 30 command lines |
| `utils/is_subdirectory.ts` | `is_subdirectory.rs` (+ `node_path.rs`: Node's `path.relative`/`resolve`/`isAbsolute`, win32 and posix) | no test file | `is_subdirectory.json`: 3182 pairs, each with win32 and posix `resolve`, `relative`, `isAbsolute`, `isSubdirectory` |
| `utils/file_exists.ts` | `file_exists.rs` | no test file | - |
| `utils/copy_file.ts` | `copy_file.rs` | 13 / 13 | `copy_file.json`: 30 hashes with their progress reports, 24 `throttleProgress` runs, the read-only copy |
| `utils/remove_tree.ts` | `remove_tree.rs` (+ `node_fs.rs`: Node's `rm`) | 4 / 4 | - |
| `utils/move_tree.ts` | `move_tree.rs` (+ `node_fs.rs`: Node's `cp`) | 6 / 6 | - |
| (Node's fs errors) | `node_error.rs` | - | texts checked against the launcher's Node on Windows 11 (see below) |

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
- `pplus_releases::compare_pplus_releases` ends, as the original, in the order of the two texts.
  The original's is `localeCompare` (the system language's order, from ICU); the port's is the order
  of the characters. They are the same for texts of ".", digits and lowercase English letters, which
  is every release name (`isPPlusRelease`) and all the launcher sorts with it; the golden file's
  pairs are of that kind or differ in a number. For other texts (capitals, accents, spaces) that
  have the same numbers the two can differ.

- `brawl_link::parse_brawl_link` reads the link with the `url` crate where the original has Node's
  `URL`. Both follow the WHATWG URL Standard; the 1100 links of the golden file (hosts, ports,
  escapes, dot segments, links without `//`, white space) are read the same.
- `rulesets::parse_ruleset_code` normalizes with the `unicode-normalization` crate (Unicode 16)
  where Node 20 has ICU's (Unicode 15.1): a code typed in characters Unicode 16 added with a
  compatibility form of a Latin letter (the "outlined" capitals U+1CCD6..) is read by the port and
  not by the original.
- `items::with_item` with a bit outside 0-63 changes nothing; the original, given a negative bit,
  writes past the 8 bytes. Nothing passes one.
- `game_stages`, `game_special`: the original looks a game up in plain objects, so the id
  "constructor" or "toString" finds JavaScript's own members there (`knowsGameStages("constructor")`
  is true, `gameSpecialValue("vbrawl-v4", "constructor")` is a function). The port knows no such games or words.
- `ruleset_for_server`: a JavaScript object lists keys that are whole numbers first; a
  `serde_json` map keeps them where they were. No ruleset has such keys.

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

Run once by hand (not a golden file, the texts hold scratch paths): stat/open/rename of a missing
path, rmdir of a folder with files, unlink of a folder, rm of a tree with a read-only file, rm /
rename / unlink / open of a file another program holds without sharing (EBUSY for the file, EPERM
for renaming its folder), `copyFile(..., COPYFILE_FICLONE_FORCE)` (ENOSYS), and `cp` onto an
existing file, of a missing source, of a folder onto a file and into itself. The Rust tests
recreate the same situations and assert the same codes and texts
(`node_error::tests`, `node_fs::tests`, `remove_tree::tests::deletes_a_tree_once_a_held_file_is_let_go`,
`move_tree::tests::a_really_held_folder_is_copied`).

## Building while other crates are being made

`cargo test -p ppo-common` in the shared workspace fails whenever another crate's folder exists
without a complete manifest (`members = ["crates/*"]`). These tests were also run in a scratch
workspace with only `common`, `ipc` and `core` as members (junctions to the real folders).

## Needs from others

Nothing yet.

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
