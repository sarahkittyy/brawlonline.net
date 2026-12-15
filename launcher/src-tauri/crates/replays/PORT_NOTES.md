# ppo-replays: port notes

Port of `launcher/src/replays/` to Rust, one Rust module per TypeScript file. Part 1 was the files
(the format, the stats, the highlights and clips); part 2 is the list (the database provider, the
indexing pool, the folder services, `setup.ts` and `ipc.ts`). `api.ts` is the page's half and stays
TypeScript.

Run: `cargo test --manifest-path src-tauri/Cargo.toml -p ppo-replays`.
Golden files: `node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/<name>.golden.ts > src-tauri/crates/replays/tests/golden/<name>.json`
(from `launcher/`; `_lib.ts` beside them has the seeded generator and the replay pieces).

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
| --- | --- | --- | --- |
| `replay_format.ts` | `src/replay_format.rs` | 7 / 7 (`tests/replay_format.rs`) | `replay_format.json`: 769 (18 names, 4 CRCs, 709 parses, 18 windows of a file, 18 files on disk, 2 missing files) |
| `types.ts` | `src/types.rs` (data types; the provider and service interfaces are part 2's) | none exist | through the others |
| `extract_player_names.ts` | `src/extract_player_names.rs` | none exist (1 Rust test added) | none |
| `highlights/types.ts` | `src/highlights/types.rs` | none exist (2 Rust tests added) | through the others |
| `highlights/replay_frames.ts` | `src/highlights/replay_frames.rs` | 13 / 13 of `highlights.test.ts` (`tests/highlights.rs`), which covers these four files | `highlights.json`: 210 replays (30 seeded games of 2 to 4 fighters, an 8200-frame game with and without a fighter's pads, a game of one fighter, 100 with chunks that do not fit each other or odd INFO, FTSP and AFTR, 36 cut short, 40 with a bit flipped, 3 that are no replay), each with every column's CRC, the players, the moves' starts, every conversion, the clips for 5 hotkeys and 4 analyses |
| `highlights/detect_highlights.ts` | `src/highlights/detect_highlights.rs` | (the same 13) | (the same 210: every conversion with all its fields, the scores without variety) |
| `highlights/lrz_clips.ts` | `src/highlights/lrz_clips.rs` | (the same 13) | (the same 210: the longest hold, the clips for 5 hotkeys) |
| `highlights/analyze_replay.ts` | `src/highlights/analyze_replay.rs` | (the same 13) | (the same 210: 4 analyses each) and 11 files on disk (whole, in progress, no fighter memory, empty, missing, a folder) |
| `highlights/match_frames.ts` | `src/highlights/match_frames.rs` | none exist | the 11 files on disk (results with and without their frames, of one frame, last before first) |
| `stats/brawl_stats.ts` (with slippi-js's `generateOverallStats`, `overall.esm.js`) | `src/stats/brawl_stats.rs` | 14 / 14 (`tests/brawl_stats.rs`) | `stats.json`: 56 replays (44 seeded games with wavedashes, dash dances, rolls, named moves, specials by the stick, KOs, with and without the hit record and the L-cancel counters, of 1 to 4 fighters; teams; trades; a quiet game; one and two frames), the whole `StatsType` of each, and 6 files on disk through `read_stats` |
| `own_replay_folder.ts` | `src/own_replay_folder.rs` | 4 / 4 (`tests/own_replay_folder.rs`) | `folders.json` `folders`: 15 folders (a replay in the folder, one and two levels down, names in other cases, a folder named as a replay, a file named Replays) with the replay folders listed 21 ways each. Windows' answers: the test runs on Windows only |
| `rebase_replay_paths.ts` | `src/rebase_replay_paths.rs` | 1 / 1 (`tests/rebase_replay_paths.rs`) | `rebase.json`: 100 seeded databases (moves beside, into, above and onto the old folder, given with a separator or by a longer way; rows at, under and next to both, with names of characters outside the BMP), each with the statements run and their values, and both tables' rows afterwards |
| `highlights/replay_marks.ts` | `src/highlights/replay_marks.rs` | 4 / 4 (`tests/replay_marks.rs`) | `folders.json` `marks`: 120 seeded sets (frames that are not a clip, the same clip several times, more than Dolphin takes, replays whose highlights can't be read), each through `replay_marks` twice and `request_marks` |
| `highlights/highlight_service.ts` | `src/highlights/highlight_service.rs` | none exist (1 Rust test added) | `service.json`: 550 steps on 7 files (two games, one with a Zelda and a Sheik, one dated by its file, no fighter memory, not a replay, missing) under 5 settings: what `cached`, `get_highlights` and `get_stats` answer, the cache's row after each (its `result` text byte for byte) and the log lines; then 19 rows as an older launcher or anything else could have left them, for 4 files (detector 5, 6 and 8, no recorder or build in the result, an error, unknown keys, another size, time or mode, `null`, not JSON) |
| `highlights/highlights.worker.ts`, `highlights.worker.interface.ts` (with `utils/register_worker.ts`) | `src/highlights/highlights_worker.rs` | none exist | `worker.json` (`tests/highlights_worker.rs`): 17 steps of the real highlight_service.ts and register_worker.ts with only threads' `spawn` stood in for: made at the first call, kept while calls come, ended by the idle timer (fired by the script) and at the quit, a timer after the quit, a worker that cannot start (the work done without it, made again after the timer); each step's answer and log lines. A second test lets the real 2-minute timer (300 ms there) end it |
| `highlights/all_highlights.ts` | `src/highlights/all_highlights.rs` | 3 / 3 (`tests/all_highlights.rs`) | `clips.json`: 192 dates from names in 4 time zones (clock changes, months and hours past their ends, years 0 to 9999, names that are no date), 5 from a file's time, the replays found in a tree for 9 lists of folders |
| `highlights/manual_clips.ts` | `src/highlights/manual_clips.rs` | 6 / 6 (`tests/manual_clips.rs`) | `clips.json`: 174 names of kept games in 4 time zones (start times of every kind, modes, characters no file name has, names cut at 150 in and beside a character outside the BMP and before dots and spaces), 138 lengths (a replay cut at every one of its first 60 bytes and at 60 other places, trailers, header and chunk sizes that lie) |
| `database_replay_provider/database_replay_provider.ts` | `src/database_replay_provider/database_replay_provider.rs` | 3 / 3 of `game_ending.test.ts` (`tests/game_ending.rs`), 1 / 1 of `load_file.test.ts` (`tests/load_file.rs`), 7 / 7 of `pagination.test.ts` (`tests/pagination.rs`) | `provider.json` (`tests/provider.rs`): 352 steps, the same 88 on a tree of 30 real replay files in 9 folders without a worker pool and with pools of 4, 1 and 2 workers; for each step the answer, every statement with its values in order (`begin` and `commit` too), the progress events and the log's lines. The steps: first and later searches of a folder and of everything, pages by token to the end in the 4 orders, filters, tokens that are none, limits 0, -1 and 2.5, a folder that is missing and one that is a file, the paths of a list, the version counts, 6 player searches, the replays of 9 match ids with their endings (after a file was touched, damaged, removed), single files (indexed, new and twice at once, a name with a time that does not exist, not a replay, no players, missing, a folder), files and folders added, removed, renamed and moved between searches, two searches at once, deletes by id (ids of no file, text that is no number, a file the bin refuses), the pool's size before, after and after its end; `list_units.json` `ending`: 81 endings |
| `database_replay_provider/continuation.ts` | `src/database_replay_provider/continuation.rs` | none exist | `list_units.json`: 164 tokens read (base64 as Node reads it: both alphabets, characters that are none, padding in the middle), 23 pages cut and tokens made |
| `database_replay_provider/infer_start_time.ts` (with date-fns's `parse` for `yyyyMMdd'T'HHmmss`) | `src/database_replay_provider/infer_start_time.rs` | none exist | `list_units.json`: 2436 (start times, file names and creation times of every kind in 6 time zones: clock changes, times that do not exist, year 0, dates past a month's end) |
| `database_replay_provider/record_mapper.ts` | `src/database_replay_provider/record_mapper.rs` | none exist | `list_units.json`: 60 seeded rows with their players (nulls, relative and absolute folders) |
| kysely's `insertInto(...).values(...).returningAll()` as the provider uses it | `src/database_replay_provider/insert.rs` | not a file of the TypeScript | through `provider.json` (every insert's text and values) |
| `replay_indexing_pool/replay_indexing.worker.ts`, `replay_indexing.worker.interface.ts` | `src/replay_indexing_pool/replay_indexing_worker.rs` | none exist | through `provider.json` (the pools' scenarios) |
| `replay_indexing_pool/replay_indexing_pool.ts` | `src/replay_indexing_pool/replay_indexing_pool.rs` | none exist | through `provider.json`: the pool's size for 8, 2 and 3 cores, how a batch is shared out, each log line of its start and end |
| `replay_indexing_pool/replay_indexing_pool_manager.ts` | `src/replay_indexing_pool/replay_indexing_pool_manager.rs` | none exist | through `provider.json`: made at the first batch, its size and whether it is active, ended twice |
| `streaming_folder_service.ts` | `src/streaming_folder_service.rs` | none exist | `folder_services.json` (`tests/folder_services.rs`): on a tree of 180 folders and files, 37 lists of a folder's folders (30 of them a folder of 96 names in 30 languages), 16 scans of folders and 16 of replay files with every progress yield (chunks of 1 to 200 and 0, a missing folder, a file given as a folder), and the order of 140 names in 30 languages (the whole list sorted, and 150 pairs each) |
| `folder_tree_service.ts` | `src/folder_tree_service.rs` | none exist (1 Rust test added) | `folder_services.json`: 44 steps on 6 trees (roots that are missing, given twice or inside each other, folders opened from the top and from deep down first, folders that are not in the tree, another spelling of a folder, a tree in Swedish, German, Japanese and Turkish), the whole tree after each |
| `ipc.ts` | `src/ipc.rs` | none exist | the 12 channels' names and every answer's shape through `endpoints.json` |
| `setup.ts` | `src/setup.rs` | none exist (1 Rust test added: the database in the user data folder, and in memory where that cannot be opened) | `endpoints.json` (`tests/endpoints.rs`): setup.ts itself with Electron, the settings and the Dolphin manager stood in for, 48 steps: 43 calls of the 12 channels (the defaults of a search, limits that are no limit, the player search's limit kept between 1 and 20 and left out, a replay's stats and highlights, a file that is no replay, one that is another game's, one that is missing, the Highlights tab's fill with its events), and what setup gives the Dolphin manager and the app (a replay's marks, a moved replay folder, the quit); for each the answer as the bridge sends it or the rejection's text, the events and the log's lines |
| (not a file: payloads of any shape) | `src/payload.rs`, `src/setup.rs` | none exist | `payload.json` (`tests/payload.rs`): setup.ts with the database as the launcher makes it (kysely-sqlite-worker, in memory), 540 calls of the 12 channels: no payload, null, 6 values that are no object, an extra field and an extra BigInt for each, every field missing, null, 5, -1.5, NaN, "x", "", "5", true, false, [], ["x"], {}, {a: 1}, 1n and a Date, the lists' elements 5, null, undefined, true, [], {}, 1n, a Date and NaN (the search's order and its field and direction too); the answer or rejection, the events, the log lines and the files given to the bin |

Helpers that are JavaScript's or Node's own behaviour, private to this crate where `ppo-common` has
not got them (each marked `TODO(port)`), checked by `tests/js.rs` against `js.json` (made by the
launcher's Electron as Node). What `ppo-common` has is used from it: `Math.round`
(`ppo_common::js::math_round`), `path.resolve`, `path.relative` and `path.isAbsolute`
(`ppo_common::node_path`), `replayPplusRelease`
(`ppo_common::pplus_releases`), `chunk`, `is_subdirectory`, `trim`; the private copies of those are
gone and every golden test passes with them.

Since work package 25 the crate's copies of `js_date`, Node's `path` (`join`, `normalize`, `extname`,
`basename`, `dirname`), its fs errors, `zlib`, and from `js.rs` numbers as text, `Math.hypot`, V8's sort,
`parseInt(text, 10)` and the order of an object's keys are ppo-common's (`ppo_common::{js_date, node_path,
node_error, node_fs::time_ms, node_zlib, js}`); `js.json` stays here and is also ppo-common's
`js_v8.json` (made by the same script). What is still here: `js.rs`'s `JSON.parse` (`Json`) and
`JSON.stringify` of tagged values, and in `database_replay_provider/continuation.rs` base64 as Node's
`Buffer.from(text, "base64")` reads it.

| Helper | What | Golden cases |
| --- | --- | --- |
| `ppo_common::js_date` | `Date.parse` (V8's ES5 and legacy parsers), `new Date(y, m, d, h, min)`, the local getters, `toISOString` | 9230 parses, 1380 local dates and 1020 sets of local fields over 6 time zones, 170 ISO strings |
| `ppo_common::node_path` | `path.win32` and `path.posix`: join, normalize, resolve, relative, isAbsolute, extname, basename, dirname | 73 paths (6 functions each), 400 pairs and 400 lists per flavour; dirname: 55 paths per flavour (`list_units.json`) |
| `src/js.rs` (+ `ppo_common::js`) | `JSON.parse`, numbers as text, `JSON.stringify`, `Math.round`, `Math.hypot`, `Array.prototype.sort`, `parseInt(text, 10)`, the order of an object's keys | 86 texts, 533 numbers, 218 rounds, 5888 hypots, 300 sorts; 38 `parseInt` texts and 8 key lists (`list_units.json`) |
| `ppo_common::node_error` | Node's file system error codes and messages | through `replay_format.json` (missing files), `provider.json` (ENOTDIR) |
| `ppo_common::node_zlib` | `zlib.inflateSync` with `maxOutputLength` | through `replay_format.json` |

## Not ported yet (part 1)

Nothing. Part 1's files are all here.

## Not ported yet (part 2)

Nothing: `api.ts` is the page's and is not ported. In `types.ts` the `ReplayProvider` and `ReplayService`
interfaces have no trait: `DatabaseReplayProvider` and `FolderTreeService` are the only ones.

## Differences from the TypeScript

- A whole number in a replay's metadata written as `-0` is `0` here (the fields are integers). JSON
  and the page show both as 0; only `Object.is` tells them apart. `damage` keeps its sign.
- Text with half of a surrogate pair (a `\ud83d` escape alone in the metadata JSON) has U+FFFD in its
  place: a Rust string cannot hold it. The golden script writes such strings the same way
  (`toWellFormed`).
- `sort_by_number` is V8's sort for fewer than 64 items (its insertion sort of runs); from 64 items
  it gives the same order only when the comparison is consistent (no NaN).
- Local time is from chrono-tz's zone data, V8's from ICU's. They agree on every golden case; a zone
  whose listed changes stop late in the century (Morocco, 2087) can differ for years from 2100.
- The file readers (`read_replay_header`, `read_timeline`, `analyze_replay`, `match_frames`) are not
  async: a caller on the async runtime runs them with `spawn_blocking`.
- `Timeline.pads` of a port is always `frames * 10` bytes. The TypeScript's is shorter for a port
  with fighter memory and no pads in a game of over 64 seconds; its readers take what is past the
  end as 0, which is what is there here.
- A float's NaN is one NaN (the TypeScript's typed arrays may keep which); nothing reads the bits.
- `own_replay_folder` and `rebase_replay_paths_on` are not async either (`rebase_replay_paths`, on the
  `Database` handle, is). `request_marks` takes the highlights as a function of an owned path.
- A highlight's and a hotkey clip's frames are whole numbers (`i64`) in `ReplayHighlights`; a cached
  result with another number there is not read (`from_stored` gives `None`). The launcher only
  writes whole ones.
- The highlights worker is a thread of this process ("highlights"), made at the first call, ended
  two minutes after the last call or at the quit (`Replays::quit` ends it after the indexing pool,
  as its quit listener came after setup's), with register_worker's lines. A worker that cannot
  start: the system refusing a thread here, threads.js failing to load or start the worker within
  30 s there (neither can be made to happen on purpose; the tests stand in for it); its unscoped
  error line had the Error's stack in the original, here "Error: <the system's text>". Without a
  worker the original did the work on its main thread, this port on a blocking thread of the
  runtime (nothing to see). A panic in a job is an error with its text (a result with `error` for
  highlights, a failed call for stats).
- `highlight_service`: a cached row whose `result` the original throws on is logged with V8's text
  and found again, as there: JSON.parse's SyntaxError, reading `players` of a version 6 result
  without them or with a null player, and setting the recorder of a result that is a number, a
  text or `true` ("Cannot create property 'recorderPort' on number '5'"; the module is strict).
  `service.json` has each. A version 6 result whose `players` is no list gives the shipped
  bundle's "TypeError: e.players.some is not a function" (`e` is the minifier's name; run from the
  TypeScript it is `result`; a unit test, not the golden file). Left: an object or a list that is
  no result but has what the original reads (an object without `players` at the current detector
  version, `[]`) is returned by the original as that object, with the recorder and build added and
  written back; here it is logged as "highlight cache: TypeError: the stored result is not a
  replay's highlights" and found again (`ReplayHighlights` cannot carry it). Only a row changed by
  hand is any of these.
- `HighlightService::new` takes the database as a shared future (`DatabasePromise`; `opened(db)` for
  one that is open) and the settings as a function; its clip hotkeys are the stored setting's JSON
  values (`ppo_common::clip_hotkey`).
- `AllHighlights` takes the service as a `HighlightsSource` (implemented for `HighlightService`).
  Its "finding the highlights of N replays" line is logged before the fill starts as a task.
- `ManualClips::new` must be called on the async runtime (the clips handed over are kept by a task);
  `on_status` takes the status' `savedClips` (`SavedClip`, defined here), not the whole status, and
  the checks that an entry is an object with a text path are the caller's when it reads the file.
  `save` fails with the text the log line shows.
- `spectated_name` takes `now` as milliseconds; `spectated_name_in` and `replay_date_in` take the
  time zone (the golden files' four), the plain ones use the system's.
- A kept game's name cut at 150 UTF-16 units in the middle of a character outside the BMP has
  U+FFFD there where the original's text has half a surrogate pair. The file is the same: Node
  writes a path through UTF-8, so its file is named with U+FFFD too (seen with the launcher's
  Electron: `writeFile("a\ud83d.txt")` makes `a\ufffd.txt`, and both names find it). What differs is
  the path kept in the clip list: the original's settings file has it with the escape `\ud83d`, the
  port's with U+FFFD, and the page gets the one or the other; either finds the file. Not removable
  here: the path would have to stay UTF-16 through ppo-settings' file and the bridge to the page.
- Node's error code for a rare Windows error (other than not found, access denied, a folder, in use)
  may differ; the message keeps Node's form.

Part 2 (the list):

- The indexing workers are threads of this process (`replay-indexing-N`), not threads.js workers:
  the same number for a number of cores, started at the first batch and ended after five idle
  minutes or at the quit, a batch shared out the same way, the same log lines in the same order.
  This cannot be made the same where a worker fails to start, which neither side can be made to do
  on purpose: the lines are ported ("Failed to create worker N/M: ...", register_worker's unscoped
  error line, and "Error: Failed to create any workers for the pool" when none started), but what
  makes them differs. In the original a threads.js worker fails when its script cannot be loaded or
  does not answer within 30 s (the line then has threads.js' error with its stack); here when the
  system refuses a thread (the line has Rust's text of the system's error). setup.ts's "Failed to
  create replay indexing pool manager" is never logged by either: `createManagedReplayIndexingPool`
  only makes an object and cannot throw. A worker that panics fails its batch with the panic's text.
- A batch's file that the pool did not parse is parsed again inside the batch's transaction, on the
  database's thread, where the original awaited the pool inside the transaction on the main thread.
  Not a difference anyone can see: in both the transaction holds the only connection while it
  waits (kysely's connection is taken; here the database's thread is), so other queries wait for
  the commit in both, and the statements run in the same order. (The case does not arise with
  either's pool: its parse of a file does not fail.)
- The log line of a batch's failed files is "Failed to add N replay(s):  { code: 'SQLITE_ERROR' }"
  for SQLite's errors, as in the Electron launcher, where the database is behind
  kysely-sqlite-worker and better-sqlite3's error reaches the main thread as a structured clone, a
  plain object with only `code`, which electron-log writes as that object
  (`tests/golden/batch_error.golden.ts` runs the launcher's `createDatabase` and formats the line as
  electron-log does; `provider.json`'s script has the database in its own thread, and
  `tests/provider.rs` reads its lines as the launcher's). An error of the original's own in that
  line ("RangeError: Invalid time value") was written with its stack: here its first line. A
  rejection that reaches the page is "[object Object]" here too, as `ppo-database`'s `Database`
  gives it; its IpcError keeps the object (`IpcError::thrown_value`, `{ code }`), so utils/ipc.ts'
  "(ipc)" line is `{ code: 'SQLITE_MISMATCH' }` as in the Electron launcher's main.log, not
  "[object Object]" (the end-to-end run of 2026-12-15; `setup.rs`' test
  `a_rejection_with_the_database_workers_object_is_logged_as_the_object`). The app writes that line
  with `ppo_platform::log::ipc_rejection_line`.
- `DatabaseReplayProvider::search_replays` takes the limit and the order (the defaults, 20 and
  newest first, are the endpoint's, as they were); `find_replays_for_matches` answers a list of
  pairs in the order of the original object's keys. `calculate_game_stats` is always its error.
- The provider's `ReplayProvider` and the service's `ReplayService` interfaces of `types.ts` have no
  trait: there is one of each.
- A folder or file name with half a surrogate pair has U+FFFD in its place (a Rust string cannot
  hold it): such a folder is listed but cannot be opened by the name the page was given.
- Folder names are ordered as V8's `localeCompare` (ICU 74.2, CLDR 44.1, Unicode 15.1) orders them,
  with ICU4X 1.4, which is built from the same data (as `ppo-database`'s migrations). One place
  where ICU4X 1.4 differs is handled: Traditional Chinese (zh-TW, zh-HK, zh-Hant), whose collation
  ICU4X 1.4 finds without putting Han first; `zh-u-co-stroke` (the same order with Han first) is
  asked for there. The language is V8's default locale in the main process, which is the
  system's (`ppo_database::collation::default_locale()`), not `app.getLocale()`: Electron 34
  started with `--lang=sv` on an en-US Windows answered `app.getLocale()` "sv" and
  `new Intl.Collator().resolvedOptions().locale` "en-US". `folder_services.json` has 9 letters of
  Unicode 16 among the names (ICU 74 orders them by code point after the scripts it knows; ICU4X
  2.x, used before, ordered them otherwise: 102 of its 4530 cases failed).
- `stream_sub_folders_chunked` and `stream_slp_files` are iterators that read the folder as they are
  advanced, not async; their chunk size is a whole number (0: no progress yields, as the original's
  `n % 0`). `FolderTreeService::select` runs on a blocking thread and holds the tree while it reads;
  two selects at once come one after the other (the original's could interleave).
- `console.warn` and `console.log` of the folder services go to the process's standard error and
  output, as Node's console wrote them in the main process: the warning is util.format's text of
  the fs error (`[Error: ENOENT: ..., opendir '...'] {` and its `errno` (libuv's number), `code`,
  `syscall` and `path` in util.inspect's quotes, `}`). `console.json` (`tests/console.rs`): a missing
  folder, a file, a name with both quotes, and a folder that is fine, through the four functions
  that write. (The former text was "Error reading directory X: Error: <message>".) A write to a
  closed stream is dropped (the original: main.ts's stream error listener). `errno` off Windows is
  from a table of the common codes (Linux's and macOS' numbers), not compared.
- `setup` takes the indexing pool, the settings and the Dolphin manager's functions in
  `ReplaysSetup`, and gives what the original handed the Dolphin manager and Electron's `app` as
  methods of `Replays` (see "Needs from others").
- The 12 endpoints take their payload as the original's handlers had it, whatever its shape
  (`src/payload.rs`; `tests/payload.rs` against `payload.json`): a missing payload fails to
  destructure, a field of another kind goes on to where JavaScript or Node fails on it, with their
  texts (`TypeError [ERR_INVALID_ARG_TYPE]: The "path" argument must be of type string. Received
  type number (5)`, kysely's "modifiers is not a function" and "Invalid order by direction",
  `Cannot mix BigInt and other types`, better-sqlite3's "SQLite3 can only bind ..."), or is taken
  as JavaScript takes it (`limit + 1` of a text, `Math.max` of a list, a continuation read by
  `Buffer.from`, a text gone through by its characters, a falsy match id skipped); a BigInt
  anywhere fails utils/ipc.ts's hash after the handler. Texts that name a variable are the
  launcher's bundle's (release/app/dist/main/app.js: `e.map`, `n.endsWith`, `e.reduce`, `e.trim`,
  `e.slice`, `t.slice`), as the Electron launcher has them; run from the TypeScript they name the
  source's variables. The handlers take the bridge's value (`Registry::handle_wire`), so a null
  payload is null and an `undefined` in a list undefined, as in the original (tests/payload.rs
  compares those steps with the original's own: 13 differed before). What still differs, each
  for a payload the page never sends:
  - a Date's text (the log line of a search given one as its folder, a continuation given one)
    names its zone by its IANA name; V8 writes ICU's long name ("Central European Standard
    Time");
  - a filter of a type the launcher knows whose fields are not of their types is refused with
    "TypeError: the filter is not what the launcher reads: ..." (`ppo-database`'s filters are
    typed); the original builds its query with whatever it is given;
  - a typed array (bytes) in a field is taken as an object without elements (the original's
    `Buffer` and typed arrays have `map`, `slice` and bind as a blob);
  - a match id that is a number is looked for as SQLite's text of a REAL ("5.0"), written by the
    port for whole numbers below 1e15 and as JavaScript's text otherwise (SQLite's `%!.15g`).
  Found on the way, as the original does it (listed under its faults): a stats call given "" or a
  relative name indexes a file of the launcher's working folder, and a delete of that file's id
  sends the working folder itself to the bin.
- The database's own log lines at start are those of `ppo-database`'s `create_database`.
- `Replays::database` and `Replays::provider`, `setup_with_pool`, `managed_replay_indexing_pool_for` and
  `DatabaseReplayProvider::with_options` are for the tests (a pool for a given number of cores, a
  time zone, the statements run, the database closed so its folder can be removed); the launcher
  needs none of them.

## Needs from others

- `ppo-common`'s `NodeFsError::from_io` names a path as it was given; Node on Windows names it made
  absolute (`stat 'x'` fails as `stat 'D:\launcher\x'`, checked with the launcher's Electron:
  `fs.promises.stat`, `statSync` and `readFile` alike; "" stays ""). `highlight_service.rs`'s
  `stat` does it itself; other callers of `from_io` given a relative path would differ.

- `ppo-common`: dates (`js_date`), Node's `path` (`node_path`), fs errors (`node_error`, `node_fs::time_ms`),
  `inflateSync` (`node_zlib`), numbers as text, `Math.hypot`, `parseInt`, the order of an object's keys and
  V8's sort (`js`) are ppo-common's since work package 25 (they were this crate's copies, moved there).
  `js.rs` still has the JSON reader `Json` (it keeps 8 levels) and the writers of tagged values.
  Windows' error 1920 (ERROR_CANT_ACCESS_FILE) is EACCES now, as in libuv's table (this crate's
  table had ENOENT); nothing in the golden files has it.
- slippi-js: `generateOverallStats` and `Timers.PUNISH_RESET_FRAMES` are ported in
  `stats/brawl_stats.rs`, with its `StatsType` shapes (`Stats`, `Conversion`, `Stock`, `ActionCounts`,
  `Overall`, `Ratio`); a field that is `undefined` there (`endFrame`, `endPercent`, `deathAnimation`,
  `ratio`) is written as the bridge's `undefined`.
- `ppo-dolphin-base`: its `types::PlaybackMark` writes `startFrame, endFrame, position, path`;
  `replay_marks.ts` builds a replay's marks as `path, startFrame, endFrame, position`, which is the
  order in Dolphin's request file. `highlights/replay_marks.rs` has its own `PlaybackMark` in that
  order (with `path` always there); the dolphin crate should write a replay's marks from it.
- `dolphin/install/main_folder.ts`: `FolderMove` is defined in `rebase_replay_paths.rs` until the
  dolphin crate has it.
- `ppo-dolphin-base`: its `types::SavedClip` and `ReplayPlaybackStatus` are what `ManualClips::on_status`
  is given in the original; `manual_clips.rs` has its own `SavedClip` (path and two numbers), as that
  crate holds copies of this crate's types (`from_others.rs`) and is the one to depend on the other.
- `dolphin/render_queue.ts`: `safeFileName` is ported privately in `manual_clips.rs` (`TODO(port)`).
- The settings module calls `with_own_replay_folder`.
- The app calls `ppo_replays::setup(&mut registry, events, ReplaysSetup { .. })` on the async
  runtime. Each field stands for a call of setup.ts:
  - `user_data`: `app.getPath("userData")`; `locale`: `app.getLocale()` (not used: see the order of
    folder names); `is_development`:
    `process.env.NODE_ENV === "development"`; `migrations_folder`: what `createDatabase` logs;
  - `trash_item`: `shell.trashItem(path)` (`Err` is the rejection's text);
  - `highlight_settings`: `settingsManager.get().settings` as `{ detectHighlights:
    !disableHighlightDetection, clipOnLrz, clipHotkeys: clipHotkeys ?? [] }`;
  - `replay_folders`: `[rootSlpPath, ...extraSlpPaths]` of `settingsManager.get().settings`;
  - `manual_clips`: `settingsManager.get().settings.manualClips` (each entry read as a `ManualClip`);
  - `save_manual_clips`: `settingsManager.updateSetting("manualClips", clips)`;
  - `root_slp_path`: `settingsManager.getRootSlpPath()`;
  - `spectate_dir`: `dolphinManager.spectateDir()`;
  - `room_watch_dir`: `path.join(dolphinManager.netplayOnlineDir(), ROOM_WATCH_FOLDER)`.
- The app does with the `Replays` handle what setup.ts did itself:
  - `dolphinManager.setReplayPathRebaser(async (move) => ...)`: `replays.rebase_replay_paths(&move)`;
  - `dolphinManager.events.subscribe(...)` for `DolphinEventType.PLAYBACK_STATUS`:
    `replays.on_playback_status(&status.saved_clips)`;
  - `dolphinManager.followRoomWatchClips()`: the app calls it after `setup`;
  - `dolphinManager.replayMarks = (paths) => ...`: `replays.replay_marks(&paths)`;
  - `app.on("quit", ...)`: `replays.quit()`.
- `ipc_statsPageRequestedEvent` (`replays_showStatsPage`) is sent by the launcher's file opening
  (main.ts), not by this module: `ipc::STATS_PAGE_REQUESTED_EVENT` and `ipc::StatsPageRequested`
  are its name and payload.
- `ppo-social` (the Discord activity's `read_replay_header`): the function is
  `ppo_replays::replay_format::read_replay_header(full_path: &str) -> Result<ReplayHeaderInfo,
  ReplayReadError>`. It is public and reads the file on the calling thread (`spawn_blocking`). A
  `DiscordReplay` is `meta.stage_id`, `meta.game_build` and each of `meta.players`'
  `display_name`, `character_id`, `team_id`; the error's message is `ReplayReadError::message()`.
- `ppo-database`:
  - `FileRepository::insert_file`, `GameRepository::insert_game` and `PlayerRepository::insert_player`
    write a fixed list of columns. kysely compiles an insert from the object it is given (a key
    left out or `undefined` is no column, a row lacking a column another row has gets a literal
    `null`, no rows is a statement SQLite refuses), and the provider's objects give other
    statements than those functions write. `database_replay_provider/insert.rs` compiles them as
    kysely does; it could be the database crate's.
  - `FileRepository::delete_file_by_id` takes whole numbers; the provider's `deleteReplays` passes
    `parseInt` of the page's texts, which can be NaN (bound as NULL). The provider writes that
    statement and its `select` itself.
  - `schema::FileRecord::read` and its like are private and `rusqlite::Row` is not given on, so a
    row of a statement written here is read column by column with `sqlite::Columns`.

## Looks wrong in the original

- `replay_frames.ts`: a first FRMS or FTRM chunk of no frames sets the first frame, the ports and the
  block size, and the next chunk sets them again (they are set while the count is 0). A file made by
  hand can so change its first frame after fighter memory was read. Ported as it is.
- `replay_frames.ts`: a folder given as a replay reads differently by system (Windows: "not a Brawl
  Online replay" from `readReplayHeader`, which opens it as an empty file; `readTimeline` fails with
  EISDIR). Ported as Windows does it.
- `detect_highlights.ts`: a damage of Infinity in the fighter memory (a damaged file) gives a
  conversion a share and a score of NaN; the list is then sorted with a comparison that answers NaN.
  The Rust sorts as V8 does (the golden games with such values match).

- `rebase_replay_paths.ts`: a move into the folder itself (`/a` to `/a/b`) moves the rows of `/a`
  twice: the row of the folder itself gets `/a/b`, which the next statement then finds inside `/a`
  and makes `/a/b/b`. A move to a parent (`/a/b` to `/a`) first removes every row under `/a`, the
  moved ones included. `moveMainFolder` does not ask for either. Ported as it is (both are in
  `rebase.json`).
- `manual_clips.ts`: the mode's label is looked up in a plain object, so a replay whose mode is
  the name of a member every object has ("constructor", "toString", "__proto__") is named with that
  member's text ("Spectated function toString() { [native code] } G1"). Ported as it is.
- `highlight_service.ts`: a result cached without `recorderPort` whose replay can no longer be read
  gets `gameBuild: null` written over the build it had. Ported as it is.
- `all_highlights.ts`: a replay named with a year below 100 ("0099-12-31 2359") is dated 1999, as
  `new Date(year, ...)` reads such a year. Ported as it is.
- `replay_format.ts` reads `startTime` with `Date.parse`, which takes far more than ISO dates
  (`"12"`, `"Oct 12"`, `"2026 UTC+5"`): a damaged or hand-made file gets a date from them.

Part 2 (the list):

- `setup.ts` passes a payload's paths on unchecked: `calculateStadiumStats` (and the file half of
  `calculateGameStats`) given "" or a relative name indexes that name in the launcher's working
  folder ("" is the working folder itself, listed with folder "." and an empty name), and a
  `deleteReplays` with that row's id gives the working folder itself to `shell.trashItem`
  (`payload.json`'s script refuses it in its stand-in for the bin; the launcher's would move the
  folder to the Recycle Bin). The page sends neither. Ported as it is.

- `database_replay_provider.ts`: a batch inserts a replay's players even when it has none (a file
  that is no replay, a replay without players), which is a statement SQLite refuses. The file and
  its game are kept (the error is caught per file) but the file counts as failed: "Added 5/9
  replays" and "Failed to add 4 replay(s):  SqliteError: near ")": syntax error" for a folder with
  four such files, which are then listed all the same. `loadFile` has the check. Ported as it is.
- A file named with a time that does not exist (`Game_20261301T000000.brep`) and no start time
  inside throws "RangeError: Invalid time value" after its file row was inserted. In a batch the
  row stays without a game, so the file is never listed and never tried again; `loadFile` of it
  then fails with SQLite's UNIQUE error, since the file row is there and the game is not.
- `Continuation.truncate` with a limit of -1 and no rows reads a field of `undefined`: a search
  with `limit: -1` rejects with "TypeError: Cannot read properties of undefined (reading
  'start_time')". A limit that is no whole number (2.5) rejects with SQLite's "datatype mismatch".
- `deleteReplays` reads the ids with `parseInt`, so " 7junk" deletes file 7, and the log's
  "deleted N records" counts the ids given, not the rows deleted.
- The player search's limit left out is NaN after `Math.min(Math.max(limit, 1), 20)`, which
  SQLite refuses ("datatype mismatch"); so is a limit that is no whole number.
- `calculateGameStats` and `calculateStadiumStats` load the file with `Promise.all` beside the
  stats: a file whose stats are refused is still indexed (another game's `x.slp`, `notes.txt`),
  and is in the list from then on, with the folder's name as its only data.
- `loadFile` of a folder indexes the folder as a file; of a file that does not exist it adds a row
  with size 0 and no times.
- `findReplaysForMatches`: the answer's keys are an object's, so a match id that is a whole number
  comes before the others whatever the order asked, and "__proto__" is never a key.
- `replay_indexing_pool_manager.ts`: two first batches at once can each make a pool (the second
  replaces the first, whose workers are never ended).
- `folder_tree_service.ts`: a folder given in another spelling than the tree's (another case, `/`
  for `\`, a separator at the end) is not found ("Could not find folder ..."), although
  `isSubdirectory` takes it as inside the root. `init` writes `collapsed: false` on the roots,
  which `FolderResult` does not have and nothing reads.
- `streaming_folder_service.ts` warns with `console.warn`, not the log, so a replay folder that
  cannot be read leaves no line in the launcher's log file.
- kysely prints "orderBy(array) is deprecated, use multiple orderBy calls instead." on the console
  at every search.

