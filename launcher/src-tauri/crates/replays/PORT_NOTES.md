# ppo-replays: port notes

Port of `launcher/src/replays/` to Rust. Part 1 is the files (this document's first half); part 2
(the database provider, the indexing pool, the folder services, `setup.ts`, `ipc.ts`, `api.ts`) is
for a later agent and goes in this same crate, one Rust module per TypeScript file.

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

Helpers that are JavaScript's or Node's own behaviour, private to this crate until `ppo-common` has
them (each marked `TODO(port)`), checked by `tests/js.rs` against `js.json` (made by the launcher's
Electron as Node):

| Helper | What | Golden cases |
| --- | --- | --- |
| `src/js_date.rs` | `Date.parse` (V8's ES5 and legacy parsers), `new Date(y, m, d, h, min)`, the local getters, `toISOString` | 9230 parses, 1380 local dates and 1020 sets of local fields over 6 time zones, 170 ISO strings |
| `src/node_path.rs` | `path.win32` and `path.posix`: join, normalize, resolve, relative, isAbsolute, extname, basename | 73 paths (6 functions each), 400 pairs and 400 lists per flavour |
| `src/js.rs` | `JSON.parse`, numbers as text, `JSON.stringify`, `Math.round`, `Math.hypot`, `Array.prototype.sort` | 86 texts, 533 numbers, 218 rounds, 5888 hypots, 300 sorts |
| `src/node_fs.rs` | Node's file system error codes and messages | through `replay_format.json` (missing files) |
| `src/zlib.rs` | `zlib.inflateSync` with `maxOutputLength` | through `replay_format.json` |

## Not ported yet (part 1)

`highlights/all_highlights.ts`, `manual_clips.ts`, `highlight_service.ts`,
`highlights.worker(.interface).ts`.

## Left for part 2

`database_replay_provider/`, `replay_indexing_pool/`, `folder_tree_service.ts`,
`streaming_folder_service.ts`, `setup.ts`, `ipc.ts`, `api.ts`; in `types.ts`: `ReplayProvider`,
`ReplayService`, `SearchGamesOptions`, `SearchGamesResult` (they need `ppo-database`'s `ReplayFilter`).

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
- `common/clip_hotkey.ts`: `DEFAULT_CLIP_BUTTONS` is copied in `highlights/lrz_clips.rs`.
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
- `replay_format.ts` reads `startTime` with `Date.parse`, which takes far more than ISO dates
  (`"12"`, `"Oct 12"`, `"2026 UTC+5"`): a damaged or hand-made file gets a date from them.
