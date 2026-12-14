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
| `highlights/highlights.worker.ts`, `highlights.worker.interface.ts` | `src/highlights/highlights_worker.rs` | none exist | through `service.json` |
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

Helpers that are JavaScript's or Node's own behaviour, private to this crate until `ppo-common` has
them (each marked `TODO(port)`), checked by `tests/js.rs` against `js.json` (made by the launcher's
Electron as Node):

| Helper | What | Golden cases |
| --- | --- | --- |
| `src/js_date.rs` | `Date.parse` (V8's ES5 and legacy parsers), `new Date(y, m, d, h, min)`, the local getters, `toISOString` | 9230 parses, 1380 local dates and 1020 sets of local fields over 6 time zones, 170 ISO strings |
| `src/node_path.rs` | `path.win32` and `path.posix`: join, normalize, resolve, relative, isAbsolute, extname, basename, dirname | 73 paths (6 functions each), 400 pairs and 400 lists per flavour; dirname: 55 paths per flavour (`list_units.json`) |
| `src/js.rs` | `JSON.parse`, numbers as text, `JSON.stringify`, `Math.round`, `Math.hypot`, `Array.prototype.sort`, `parseInt(text, 10)`, the order of an object's keys | 86 texts, 533 numbers, 218 rounds, 5888 hypots, 300 sorts; 38 `parseInt` texts and 8 key lists (`list_units.json`) |
| `src/node_fs.rs` | Node's file system error codes and messages | through `replay_format.json` (missing files) |
| `src/zlib.rs` | `zlib.inflateSync` with `maxOutputLength` | through `replay_format.json` |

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
- The highlights worker is not a thread that is started and ended: each job runs on one of the
  runtime's blocking threads, one at a time and in the order asked, as the original's queue ran
  them. So there is no "highlights worker: ...; finding them on the main thread" log line and no
  two-minute idle timer. A panic in a job is an error with its text (a result with `error` for
  highlights, a failed call for stats).
- `highlight_service`: a cached row whose `result` is not JSON, or is JSON that is not a result
  (no `players`, a number), is logged as "highlight cache: SyntaxError: the stored result is not
  JSON" or "highlight cache: TypeError: the stored result is not a replay's highlights" and read
  again; the original logs V8's own message for the first, and for some of the second kind (an
  object without `players` at the current detector version) it returned that object. Only a row
  changed by hand is either.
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
  U+FFFD there (the original has half a surrogate pair, which Windows takes in a file name).
- Node's error code for a rare Windows error (other than not found, access denied, a folder, in use)
  may differ; the message keeps Node's form.

## Needs from others

- `ppo-common`: JavaScript's `Date.parse`, local dates and `toISOString` (`js_date.rs`); Node's `path`
  (`node_path.rs`); `JSON.parse` to a value that keeps key order and numbers as doubles, number text,
  `Math.round`, `Math.hypot`, V8's sort (`js.rs`); Node's fs errors (`node_fs.rs`); `inflateSync`
  (`zlib.rs`). All are here privately with `TODO(port)`.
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
- Part 2 (`setup.ts`) wires these: `HighlightService::new(db, settings)`, `AllHighlights::new(service,
  folders, emit)`, `ManualClips::new(deps)` with `on_status` from the playback status events,
  `request_marks(paths, |p| service.get_highlights(&p), &manual_clips)` for `dolphinManager.replayMarks`,
  `rebase_replay_paths(&db, &move)` for the path rebaser; the settings module calls
  `with_own_replay_folder`.
- `common/pplus_releases.ts`: a private copy of what `replay_format.ts` uses is in
  `replay_format.rs` (`pplus_releases`).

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
