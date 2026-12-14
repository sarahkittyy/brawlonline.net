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

`highlights/replay_frames.ts`, `detect_highlights.ts`, `lrz_clips.ts`, `analyze_replay.ts`,
`match_frames.ts`, `replay_marks.ts`, `all_highlights.ts`, `manual_clips.ts`, `highlight_service.ts`,
`highlights.worker(.interface).ts`, `stats/brawl_stats.ts`, `own_replay_folder.ts`,
`rebase_replay_paths.ts`.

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
- Node's error code for a rare Windows error (other than not found, access denied, a folder, in use)
  may differ; the message keeps Node's form.

## Needs from others

- `ppo-common`: JavaScript's `Date.parse`, local dates and `toISOString` (`js_date.rs`); Node's `path`
  (`node_path.rs`); `JSON.parse` to a value that keeps key order and numbers as doubles, number text,
  `Math.round`, `Math.hypot`, V8's sort (`js.rs`); Node's fs errors (`node_fs.rs`); `inflateSync`
  (`zlib.rs`). All are here privately with `TODO(port)`.
- `common/pplus_releases.ts`: a private copy of what `replay_format.ts` uses is in
  `replay_format.rs` (`pplus_releases`).

## Looks wrong in the original

- `replay_format.ts` reads `startTime` with `Date.parse`, which takes far more than ISO dates
  (`"12"`, `"Oct 12"`, `"2026 UTC+5"`): a damaged or hand-made file gets a date from them.
