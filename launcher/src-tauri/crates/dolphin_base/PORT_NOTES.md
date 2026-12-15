# ppo-dolphin-base: port notes

The port of `launcher/src/dolphin/types.ts`, `dolphin/config/`,
`dolphin/app_image_env/`, `dolphin/rosetta/` and the leaf files directly in
`launcher/src/dolphin/` (the ones that stand on `common/`, `utils/`, Node
built-ins and each other). The rest of `dolphin/` (`manager.ts`, `instance.ts`,
`setup.ts`, `ipc.ts`, `api.ts`, `install/`, `mods/`, ...) is the dolphin core
package's.

This file is kept current with every commit of the crate.

## Ported

Every candidate file of the package is ported; none is left for the core
package. Some take what they need of another package as a parameter (see
"Ported with a parameter").

| TypeScript | Rust | Tests ported / total | Golden cases |
| --- | --- | --- | --- |
| `dolphin/config/ini_file.ts` | `src/config/ini_file.rs` | 13 / 13 (`ini_file.test.ts`; the LF and CRLF halves of one `it.each` are two tests) | `ini_file.json`: 152 INI texts, each loaded, saved, reloaded and put through 7 lists of edits; one file of bytes that are not UTF-8; 240 lines for `splitInterleavedLine` |
| `dolphin/config/config.ts` | `src/config/config.rs` | 15 / 15 (`config.test.ts`) | `config.json`: 95 files, 2-5 writes each (`setOnlineSettings`, `addGamePath`, `setDefaultIso`, `setChatKey`), the file after each write, `getOnlineSettings` and `getChatKey` of the result |
| `dolphin/types.ts` | `src/types.rs` | none in the original | none of its own: its shapes are compared where the other files' golden cases write or read them (requests and statuses in `leaves.json`, `misc.json` and `render.json`, `GameData` and `MissingDll` in `tools.json`) |
| `dolphin/hand_off_target.ts` | `src/hand_off_target.rs` | 2 / 2 | `leaves.json`: 111 codes |
| `dolphin/room_handoff.ts` | `src/room_handoff.rs` | 17 / 17 | `leaves.json`: 1665 `writeRoomRequest` calls (file text or error), 21 status files |
| `dolphin/input_delay_handoff.ts` | `src/input_delay_handoff.rs` | 5 / 5 | `leaves.json`: 196 requests (file text or error) |
| `dolphin/quit_if_idle.ts` | `src/quit_if_idle.rs` | 11 / 11 | `leaves.json`: 3 requests (file text, log lines) |
| `dolphin/last_online_delay.ts` | `src/last_online_delay.rs` | 2 / 2 | `leaves.json`: 19 statuses |
| `dolphin/crash_log.ts` | `src/crash_log.rs` | 4 / 4 | `leaves.json`: 8 exits |
| `dolphin/netplay_args.ts` | `src/netplay_args.rs` | 13 / 13 | `leaves.json`: 180 netplay and playback command lines, 10 render ones |
| `dolphin/playback_textures.ts` | `src/playback_textures.rs` | 5 / 5 | none |
| `dolphin/spawn_refused.ts` | `src/spawn_refused.rs` | 5 / 5 | `leaves.json`: 72 failures |
| `dolphin/brawl_online_build.ts` | `src/brawl_online_build.rs` | 6 / 6 | `leaves.json`: 32 versions, each under 8 launcher versions, with both messages |
| `dolphin/brawl_disc.ts` | `src/brawl_disc.rs` | none in the original | none (two constants) |
| `dolphin/setup_progress.ts` | `src/setup_progress.rs` | 5 / 5 | none |
| `dolphin/repeat_play.ts` | `src/repeat_play.rs` | 5 / 5 | `leaves.json`: 7 `repeatsStart` calls |
| `dolphin/missing_dlls.ts` | `src/missing_dlls.rs` | 5 / 5 | `tools.json`: 473 PE files (whole, cut short, damaged): the imports, or Node's out-of-range error text |
| `dolphin/dolphin_tool.ts` | `src/dolphin_tool.rs` | none in the original | none |
| `dolphin/game_data.ts` | `src/game_data.rs` | 5 / 5 | `tools.json`: 63 `gamedata` answers (parsed, described, or the error), 24 progress lines, 18 file headers, 301 numbers in base 16 |
| `dolphin/playkey.ts` | `src/playkey.rs` | none in the original | `tools.json`: 4 `user.json` files |
| `dolphin/room_watch_files.ts` | `src/room_watch_files.rs` | 4 / 4 | `misc.json`: 73 clips files, 13 overlays (6 objects and 7 other values; `false`, `0` and `""` leave no file) byte for byte |
| `dolphin/app_image_env/app_image_env.ts` | `src/app_image_env/app_image_env.rs` | 12 / 12 | `misc.json`: 200 environments (Linux, macOS, Windows) |
| `dolphin/rosetta/install_rosetta.ts` | `src/rosetta/install_rosetta.rs` | none in the original | none (it runs macOS's osascript) |
| `dolphin/snapshot_makers.ts` | `src/snapshot_makers.rs` | 19 / 19 (and one of the record file's text) | `snapshot.json`: 54 settings files (the held settings, their stamp, or the TypeError), 6 save folders with file times (file, folder, save and target stamps), 8 file names, 40 orders |
| `dolphin/mp4_concat.ts` | `src/mp4_concat.rs` | 3 / 3 | `mp4.json`: 87 files described; 203 joins (150 files by SHA-256, size and tracks; 53 errors with what was left of the output); 522 damaged files, each described and joined three ways (1566 joins: 921 files, 645 errors of 28 kinds); 6 joins of long pieces (124,850 to 130,000 samples: one file, five stack errors); 8 joins of pieces with a track whose timescale is 0, whose samples' times are NaN and infinite (`nanTimes`, the files and the joined file) |
| `dolphin/render_queue.ts` | `src/render_queue.rs` | 6 / 6 | `render.json`: 197 names made safe; 400 statuses' progress, by the bits of the number, and 540 whose fields are text, booleans, lists or objects (`oddProgress`); 160 queues run against a scripted Dolphin (404 jobs: 271 done, 67 cancelled, 66 failed in 9 ways; jobs cancelled and added at every moment): the 3429 states the queue reports in their order, what `add` returns, the 465 requests to 412 Dolphins, the files left |
| Node's `child_process.spawn` / `execFile` on Windows (libuv 1.46's `uv_spawn`: command line, environment block, flags, start-up info, pipes, the global job) | `src/node_spawn.rs` (`spawn`); `spawn_probe/main.rs` is the probe the golden starts | 2 (quoting, environment order) | `spawn.json`: 17 spawns of the probe by Node and by the port: the raw `GetCommandLineW`, the environment block's names in order, the working folder, the start-up flags and show state, the C runtime's descriptor table, the handles it got; awkward arguments, a program in a folder with a space and non-ASCII name, no extension, verbatim arguments, hidden, detached, ignored output, names in any case, the launcher's environment, a kill, a missing program and folder |
| `dolphin/search_game_art.ts` | `src/search_game_art.rs` | none in the original | `art.json`: 90 folders with older pictures and near misses in them, 182 calls (95 pictures kept, 9 that are no picture, 78 failures): the file's name, the size asked for, the folder afterwards. The picture and the download are stand-ins on both sides. `file_url.json` (made by `tests/golden/file_url.golden.js`, run with the launcher's Electron as Node: `ELECTRON_RUN_AS_NODE=1 node_modules/electron/dist/electron.exe src-tauri/crates/dolphin_base/tests/golden/file_url.golden.js`): 94 `file:` URLs (drive letters, `C\|`, hosts, encoded slashes and backslashes, bad escapes, non-ASCII hosts, not URLs) through `new URL` and Node 20's win32 `fileURLToPath`, the path or the error's text and code; `file_url_to_path` follows it, and a picture read from such a path fails with Node's `readFile` text |
| A failed file call (Node's `err.message` and `err.code`) | `error.rs` (`DolphinError::fs`, `fs_dest`, `read_file`), `node_fs.rs` (`mkdir_recursive`) | none | `io_errors.json`: 21 calls of writePlayKeyFile, deletePlayKeyFile, writeInputDelayRequest, writeRoomRequest, closeIfIdle, findMissingDlls and `fs.promises.mkdir(recursive)` on a missing folder, a folder in a file's place and a file in a folder's: `String(err)` and `err.code`, or what it answered |
| The writes that rename a temporary file into place (input_delay_handoff, room_handoff, quit_if_idle, room_watch_files' overlay, snapshot_makers' record) | ppo-common's `node_fs::rename` | `tests/rename_errors.rs` (its own binary: it collects the log) | `rename_errors.json` (`tests/golden/rename_errors.golden.ts`): 20 writes, each with nothing, a folder with a file, a read-only file and a file held open at the target: the answer or `String(err)` and code, the lines logged, the files left |
| Node 20's `fs.promises.rm` / `fs.rm` / `fs.promises.unlink` / `fs.promises.rmdir` on Windows (libuv 1.46: the plain delete flag, no POSIX semantics) | ppo-common's `node_fs::rm`, `unlink_path`, `rmdir_path` (the trees' deletes, `from_others.rs`); `holder/main.rs` is `ppo-file-holder`, the other program holding a file open | `tests/node_rm.rs` | `node_rm.json` (`tests/golden/node_rm.golden.ts`, needs `cargo build -p ppo-dolphin-base --bin ppo-file-holder` first): 112 calls, rm with five sets of options, fs.rm's callback, unlink and rmdir, on a file, a read-only file, a file held open with and without FILE_SHARE_DELETE, folders with files, with a read-only file, with a held file each way and with a junction, an empty folder, a missing path, links to a file and a folder, a junction: `String(err)`, code, syscall, path, the folder while held and after. ppo-common's older delete (`rm_recursive_force`) differs in 4 of its 28 cases (a file held shared for delete: deleted at once) |

Helpers the port stands on are ppo-common's since work package 25; the modules
below are kept as thin forms of them for this crate's users (other crates call
`ppo_dolphin_base::node_path` and `js`), and this crate's golden files still
check them:

| What | Rust | Golden cases |
| --- | --- | --- |
| Node's `path` (win32 and posix) | `src/node_path.rs` over `ppo_common::node_path` | `node_path.json`: over 1500 calls per flavour (its paths are also in ppo-common's `node_path.json`) |
| JavaScript's `String(number)`, `Number(string)`, `trim`, `Math.round`, `Date.parse`, `toISOString`, `toString(16)` | `src/js.rs` over `ppo_common::{js, js_date}` | `js.json`: number, string and date cases |
| `JSON.stringify` of numbers and of a parsed value (`JsNumber`, `json_stringify*`) | `src/js.rs` (this crate's still) | `js.json` |
| libuv's error codes (`err.code`) for a `std::io::Error` | `src/node_errors.rs` over `ppo_common::node_error::code_of` | ppo-common's table test (every line of libuv's error.c) |
| `os.tmpdir()`, `mkdtemp` | `src/node_fs.rs` over `ppo_common::node_os` | ppo-common's tests |
| An `AbortSignal` | `src/abort.rs`: `ppo_common::abort`'s | none |

Golden files are made from `launcher/` with
`node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_base/tests/golden/<name>.golden.ts > src-tauri/crates/dolphin_base/tests/golden/<name>.json`,
on Windows (paths in them are Windows'; the command line and spawn cases are
only compared on the platform they were made on).

JSON in the golden tests is compared with its keys' order (`support::assert_json`:
equal values and equal text), since `serde_json`'s `==` takes no account of
order even with `preserve_order`. Before, `render.json`, `config.json`,
`tools.json`, `leaves.json`, `misc.json`, `art.json` and `mp4.json` were
compared without it; with it, `render.json` showed the render request written
with `commandId` before `queue` (render_queue.ts writes `mode, output, height,
queue, commandId, playAnyway`), now built in that order (`RenderDolphin::play`
takes the request as an ordered JSON object).

## Ported with a parameter

- `last_online_delay.ts` imports `DolphinManager` and `SettingsManager`: here
  the trait `LastOnlineDelayHost` (the two calls it makes of them).
- `playback_textures.ts` imports `mods/mod_textures`
  (`readHiresTexturesSetting`, `readCacheHiresTexturesSetting`): here the trait
  `GfxTextureSettings`.
- `search_game_art.ts` imports Electron's `nativeImage` and `net`: here the
  traits `SearchGameArtHost` (`fetch`, `create_image`) and `ArtImage` (empty,
  size, resize at "best", PNG bytes). The file's name holds a hash of the PNG's
  bytes, so the same name as the Electron launcher's needs Chromium's decoder,
  scaler and PNG writer behind these traits; another encoder gives another
  name for the same picture (the game only needs the name to change when the
  picture does).
- `render_queue.ts`'s `RenderDolphin` (a TypeScript type there) is a trait.
- `config.ts`'s `getOnlineSettings` takes the default replay folder
  (`defaultRootSlpPath`, which asks Electron's `app`) as a parameter.

## Needs from others

Private copies in `src/from_others.rs`, each marked `// TODO(port): use ...`:

- `ppo-common`: `chat_key::ChatKeyPress`, `normalizeInputDelay` of a number,
  `input_display::InputDisplaySettings` (its numbers are `JsNumber` here),
  `clip_resolution::ClipResolution`. `remove_tree` and `move_tree` are ppo-common's since 12-14
  (with `NodeError`, renames as libuv's), their deletes ppo-common's `node_fs::rm` (libuv's; the
  fallback of `move_tree` is in `from_others.rs` so that its deletes are that one, not
  `ppo_common::move_tree`'s). `DOLPHIN_INI_SECTION`, `DEFAULT_CHAT_KEY`, the input delay constants,
  `inputDelayForGame`, `inputDelayFromFrames`, `matchOfflineFrames` and
  `fileExists` are ppo-common's, given on from `from_others`.
- `ppo-replays`: `highlights/types`' `HighlightPlayItem`, `HighlightListView`.

Types this crate defines for want of their package: `types.rs`'s
`NetplayTestMode` (`common/test_mode`'s `TestModeOptions`),
`DolphinVersionResponse`, and `NetplayLaunchResult.emissaryFallback` as a JSON
value (`emissary/`'s type).

From the dolphin core package: the hosts of the traits above; the default
replay folder for `get_online_settings`.

## Where the port differs

- A failed file call rejects with Node's text and code since 12-14 (`DolphinError::fs`,
  `fs_dest`, `read_file`, and `node_fs::mkdir_recursive` for `mkdir(..., { recursive: true })`):
  playkey, input_delay_handoff, room_handoff, quit_if_idle, missing_dlls, search_game_art's
  write, snapshot_makers' record, render_queue's folder, room watch's overlay line, ini_file's
  read error line, dolphin_tool's scratch folder (`mkdtemp '<prefix>XXXXXX'`). `io_errors.json`
  proves the first five and the folder making (21 calls of the original on a missing folder, a
  folder where a file is written, a file where a folder is looked into). `IniFile::save`,
  config.rs's four writers and from_others' `remove_tree` / `move_tree` answer `NodeError` (12-14):
  `save_errors.json`, 50 calls of the original (read-only file, folder in the file's place, parent
  that is a file, file held open by another handle; a missing tree, a read-only one; a move over
  each, with and without the copy fallback). (Not a difference since 12-14: a file another program
  holds open, shared for delete, is left pending by the trees' delete as by libuv's unlink, so
  `removeTree` fails with "EPERM: operation not permitted, lstat '<file>'" and leaves its folders,
  and `moveTree`'s delete after a copy logs "Could not delete ...": `ppo_common::node_fs::rm`,
  proved by `node_rm.json`; `save_errors.json`'s four cases of it, accepted as different before,
  are compared as the rest.)
- `serde_json` refuses what `JSON.parse` takes in three cases: an escape of
  half a surrogate pair, a number past a double's range (`1e999`), more than
  128 levels of nesting. Seen only in a file the crate reads (a status, a record, a hand-off
  file) that holds such JSON, which neither the launcher nor Dolphin writes: the port reads it
  as a file that does not parse, the original reads it.
- `JsNumber` writes a few doubles (`0.000005`, `1e21`) through `serde_json`'s
  raw values, which only `serde_json`'s own serializers understand; the crate
  turns on its `raw_value` feature. The text written is JavaScript's; a caller that
  serializes a `JsNumber` with another serializer gets an error. Nothing outside shows it.
- (Not a difference since 12-14: input_delay_handoff, quit_if_idle, room_handoff,
  room_watch_files, search_game_art and snapshot_makers put their temporary file in place with
  ppo-common's `node_fs::rename`, libuv's MoveFileExW, as `IniFile::save` and the trees do; Rust's
  rename replaced a target another program held open, shared for delete, where the original fails
  with EPERM. `rename_errors.json`: the first five with a folder with a file, a read-only file and
  a held file at the target; the five held cases differed before. search_game_art renames only
  when `fileExists` finds nothing at the target, so no case of it can differ there.)
- (Not a difference since 12-14: every single-file delete is libuv's, ppo-common's
  `node_fs::unlink_path` / `node_fs::rm`: clearInputDelayRequest, clearRoomRequest, closeIfIdle's
  request and answer, room watch's overlay, search game art's older pictures, render_queue's
  output and `.part`, deletePlayKeyFile, keepCrashLog's older copies, `IniFile::save`'s temporary
  file (`rm` with force, no longer recursive). Rust's `remove_file` failed on a read-only file
  (libuv takes the attribute away) and freed the name of a file another program held open shared
  for delete (libuv leaves it pending until that program closes it). keepCrashLog's copy is
  `node_fs::copy_file`, and an older copy that cannot be deleted rejects as the original's `rm`
  does (`crash_log::try_keep_crash_log` / `try_keep_emissary_log`; `keep_crash_log` answers
  `None` then, as brawlback's `.catch(() => null)`), where the port ignored it.
  `delete_errors.json` (`tests/golden/delete_errors.golden.ts`, `tests/delete_errors.rs`): the
  original's clearInputDelayRequest, clearRoomRequest, deletePlayKeyFile and keepCrashLog on a
  read-only file and a file ppo-file-holder holds with and without delete sharing (12 calls: the
  answer or `String(err)` and code, the folder while held and after); with `remove_file` put back
  the test failed. closeIfIdle's, room watch's, search game art's and render_queue's deletes
  ignore their failure and are not in that golden: the same call, proved by `node_rm.json`.
  `remove_tree` and `move_tree` (from_others) are ppo-common's `remove_tree_node_with` and
  `move_tree_node`, the copies this crate had, moved there.)
- `game_data`, `dolphin_tool`: the child's output is decoded whole (the
  original decodes each chunk: a character split between two chunks is
  U+FFFD characters there, itself here). Not made the same: a chunk is what
  one read of the pipe got (libuv reads up to 64 KiB, as much as the child
  has written by then), so where the chunks end depends on the child's
  writes and the timing, and the original itself gives the character on one
  run and U+FFFD on another. An outsider sees it only when DolphinTool's
  output has a character of several bytes (a game's title, a path) that a
  read happens to cut, and then only in that run's text. They are started with `node_spawn` (as Node's
  `spawn`/`execFile` with `windowsHide`), and a timeout ends the child as
  `child.kill()` does (Windows: `TerminateProcess` with 1; elsewhere SIGTERM).
- `app_image_env`: the environment is a list of pairs of text (a variable
  that is not Unicode is read with replacement characters). Seen only with such a variable in
  the launcher's environment, in what the child Dolphin gets.
- `snapshot_makers`: a pass is a tokio task (the original runs `targets()`
  inside `kick`, before it returns); dropping the makers stops the timer. What a pass reads,
  writes and logs is the same; only whether `kick` has read the targets when it returns differs,
  which no caller looks at.
- `snapshot_makers`, decided (PORTING.md, "Differences that are decided"): with
  `SnapshotMakersOptions::fingerprint` set (the manager sets it), a look first takes the
  fingerprint and what it sees of the last whole look's targets (card and boot file stamps, whether
  the .sav and .json are there) and of the record; when all of it is as at the start of the last
  whole look that ended with every target up to date or waiting on a timer, and that look's
  `until` has not come (the earliest of a failed maker's RETRY_AFTER_FAILURE_MS, a recent maker's
  SNAPSHOT_REMAKE_MS and SNAPSHOT_FULL_CHECK_MS, 10 minutes), `targets()` and `inputs()` are not
  called. A look a game stops, an error or a fingerprint of None settles on nothing. What is seen
  is taken before the look acts, so its own writes (the record, a new snapshot) make one more
  whole look, never one less. `tests/snapshot_fingerprint.rs`. Without a fingerprint every look
  is whole, as the original's.
- `repeat_play`, `room_handoff`: a shared start only goes on while one of its
  callers waits for it (a dropped future stops it; a JavaScript promise runs on). The launcher's
  callers always wait, so nothing outside shows it.
- `mp4_concat`:
  - the pieces are read one after another (the original reads them at once:
    of two bad pieces it reports the one that failed first, here the first).
    Nothing else of it shows: the reads only read, nothing is logged, and the
    output is opened after all of them. Which bad piece fails first there
    depends on how its reads and the other's interleave on libuv's threads, so
    the original has no one answer to copy; a piece that cannot be opened is
    Node's `open` error (12-14);
  - a list longer than 112,813,858 numbers is "Invalid array length", V8's
    limit for a list of small whole numbers. V8's limit is 50,139,473 once the
    same list has held another kind of number in an earlier call, which the
    port does not follow;
  - a `stsz` box with one size for all samples and a count past that limit is
    the same error (the original lists them until the launcher is out of
    memory);
  - (not a difference since 12-14: the samples' order is V8's TimSort by the original's
    comparison, `ppo_common::js_sort`, which when a time is NaN or two are infinite (a track whose
    timescale is 0) is no order: mp4.json's `nanTimes`, 8 joins of such pieces of up to 500
    samples, of which the merge sort used before got one wrong;)
  - a sample said to be 2 GiB or larger is read as far as the file goes (in
    Node the length wraps to a negative number and the read is refused);
  - (since 12-14 a piece of more than 125,599 samples in a track, or a joined track of more than
    124,850, fails as the original does, "RangeError: Maximum call stack size exceeded" with
    nothing written: mp4.json's `long`, 6 joins.) The original's limit is V8's stack, which moves
    with what ran before: over 5 runs a piece's `push` passed 125,599 to 125,610 samples; over 9
    runs in three contexts (a fresh process, after 200 and 2,000 small joins, and the golden
    script) the writer's `be32(...sizes)` passed 124,850 to 124,882. The port takes the lowest
    seen, so a joined track of 124,851 to 124,882 samples (about 34 minutes 41 seconds of 60 fps
    video) is joined here and may fail there. The writer's other lists (stts and ctts runs, stss,
    stsc) are held to the same 124,850; only `be32`'s was measured.
- `render_queue`:
  - (not a difference) `add` of a job whose name is `None` (setup.ts's `names[0]` of an empty
    list) fails as `safeFileName(undefined)` throws: a TypeError "Cannot read properties of
    undefined (reading 'replace')", the job's id used up, the jobs before it kept unannounced;
  - `cancel` is not `async`; `add` must be called in a tokio runtime (the
    rendering is a task of it); the calls' shape only, nothing outside shows it;
  - a status the playback Dolphin wrote is compared and logged as the file's
    object (`ReplayPlaybackStatus::from_raw` keeps it in `raw`, which its
    `Serialize` writes, as the PLAYBACK_STATUS event does); only a status made
    without `raw` (the tests' doubles) is written from the type's fields, in
    its key order. Since 12-14 `from_raw` takes any parsed value (a list, fields of other types:
    each field this type reads that is not of its type is `None`, its value still in `raw`), and a
    failed render's error is `status.error || "Dolphin could not render it."` over the raw value
    (`error` 7 is "7"; ppo-dolphin's launch.json). (Not a difference since 12-14: a status whose
    `index`, `rendered`, `frame`, `clipStart`, `clipEnd` or `seekFrom` is not a number is taken
    as the original's arithmetic takes it, its ToNumber in `Math.min`/`Math.max` and the
    subtractions: "2" is 2, `true` 1, `[7]` 7, `{}` and "x" NaN, so the progress and the clip
    can be NaN, sent as null. `render.json`'s `oddProgress`, 540 statuses, and its last two
    runs, a Dolphin whose statuses have such fields.)
  - a name cut at 150 UTF-16 units inside a pair has U+FFFD where the
    original's string has half the pair (the file's name is the same: Node
    writes U+FFFD too). Seen only in the job's name sent to the page, for a name of more than
    150 units with an emoji or other pair at the cut.
- `node_spawn` on macOS and Linux is tokio's `Command` (only Windows' spawn is
  libuv's own: there a SIGTERM is sent by `kill`, and `detached` is a new
  process group). Not compared with Node there: on macOS and Linux a child's file descriptors
  and process group may differ from what libuv gives it; on Windows nothing of it shows.

## Looks wrong in the original

- `snapshot_makers.ts`, `snapshotSettings`: a setting in a section named like
  a member of `Object.prototype` (`[constructor]`, `[toString]`,
  `[__proto__]`) throws "(skipped ?? []).some is not a function", so
  `settingsStamp` is "none" for that file. Ported as it is.
- `snapshot_makers.ts`, `readRecord`: a record file holding a JSON array is
  taken as the record; the entries set on it in a pass are not written.
  Ported as it is.
- `hand_off_target.ts`, `queueOf`: for a code that is no target it returns
  the code as the queue (its type says a queue). Ported as it is (`QueueOf.queue`
  is text; `leaves.json`'s 111 codes are all compared).
- `game_data.ts`: the tool's output is decoded chunk by chunk, so a character
  of several bytes split between two chunks becomes replacement characters.
- `mp4_concat.ts`, `out.samples.push(...samples)` and `be32(...sizes)`: a call's
  arguments are limited by the stack. In the launcher's Electron a joined track
  of 124,850 samples is written and one of 124,883 fails with "Maximum call
  stack size exceeded": a render longer than about 34 minutes of 60 fps video
  cannot be joined. Ported as it is (see "Where the port differs" for the
  limits).
- `mp4_concat.ts`, `topLevel`: one buffer is used for every box header, so a
  header cut short by the file's end is read with the bytes of the header
  before it. Ported as it is.
- `mp4_concat.ts`: a damaged count in `stts`, `ctts` or `stsz` makes it list
  up to billions of numbers before anything fails (seconds of work and
  hundreds of megabytes; with `stsz`'s one size for all, until the process is
  out of memory).
- `render_queue.ts`: a job without clips ends as "Dolphin finished without
  writing the video." after a file name was chosen for it.
- `search_game_art.ts`, `keepSearchGameArt`: it does not make `dir`; the
  write fails when the caller has not.
