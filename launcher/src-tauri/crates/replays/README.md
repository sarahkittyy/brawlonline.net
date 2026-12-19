# ppo-replays

Replays: the `.brep` file format (`replay_format`), a replay's stats (`stats`, with slippi-js's overall
stats), its highlights and clips (`highlights`), the replay list in replays.sqlite
(`database_replay_provider`) with its indexing workers (`replay_indexing_pool`), the folder services
(`folder_tree_service`, `streaming_folder_service`), and the 12 endpoints (`ipc`, `setup`). The page's
side is `launcher/src/replays/api.ts` and `ipc.ts`.

`cargo test -p ppo-replays` runs every test.

## Setting it up

The app calls `ppo_replays::setup(&mut registry, events, ReplaysSetup { .. })` on the async runtime. The
fields: `user_data` (replays.sqlite's folder), `locale` (not used for the order of folder names, below),
`is_development` (the database in memory), `migrations_folder` (its log line), `trash_item` (the shell's
move to the bin; `Err` is the rejection's text), `highlight_settings` (`{ detectHighlights:
!disableHighlightDetection, clipOnLrz, clipHotkeys }`), `replay_folders` (the root and extra replay
folders), `manual_clips` and `save_manual_clips` (the setting `manualClips`), `root_slp_path`,
`spectate_dir` and `room_watch_dir` (the Dolphin manager's).

It returns a `Replays` handle, and the app does with it:

- the Dolphin manager's replay path rebaser: `replays.rebase_replay_paths(&move)`;
- each playback status: `replays.on_playback_status(&status.saved_clips)`;
- the Dolphin manager follows the room watch's clips after `setup`;
- the Dolphin manager's replay marks: `replays.replay_marks(&paths)`;
- at the quit: `replays.quit()` (it ends the indexing pool, then the highlights worker).

`replays_showStatsPage` is sent by the launcher's file opening; `ipc::STATS_PAGE_REQUESTED_EVENT` and
`ipc::StatsPageRequested` are its name and payload. The settings call `with_own_replay_folder`.
ppo-social's Discord activity reads a replay with `replay_format::read_replay_header(full_path)`, on the
calling thread.

`Replays::database`, `Replays::provider`, `setup_with_pool`, `managed_replay_indexing_pool_for` and
`DatabaseReplayProvider::with_options` are for the tests.

## Values

- What crosses to the page keeps the page's field names and key order; a field typed `T | undefined` is
  written as the bridge's `undefined` when it has none (`ppo_ipc::js`), and NaN, the infinities and -0
  travel tagged (`js::ser_f64`).
- A whole number in a replay's metadata written as `-0` is `0` (the fields are integers; `damage` keeps its
  sign). Text with half of a surrogate pair has U+FFFD in its place, in metadata, kept games' names and
  folder names (such a folder is listed but cannot be opened by the name the page was given).
- `js.rs` holds `JSON.parse` (`Json`, which keeps 8 levels) and `JSON.stringify` of tagged values; dates,
  Node's path, fs errors, zlib, numbers as text, `Math.hypot`, `parseInt` and V8's sort are ppo-common's.
  `sort_by_number` is V8's sort for fewer than 64 items; from 64 items it gives the same order when the
  comparison is consistent (no NaN). A float's NaN is one NaN.
- Local time is from chrono-tz's zone data (V8 reads ICU's); a zone whose listed changes stop late in the
  century (Morocco, 2087) can differ for years from 2100.
- Folder names are ordered as V8's `localeCompare(..., { numeric: true, sensitivity: "base" })` orders them
  (ICU 74.2, CLDR 44.1, Unicode 15.1) with ICU4X 1.4, built from the same data; for Traditional Chinese
  `zh-u-co-stroke` is asked for, which puts Han first as ICU does. The locale is the system's
  (`ppo_database::collation::default_locale()`), not the app's: that is V8's default locale.
- `ppo_dolphin_base::types::PlaybackMark` writes `startFrame, endFrame, position, path`; a replay's marks
  go to Dolphin's request file as `path, startFrame, endFrame, position`, so `highlights::replay_marks` has
  its own `PlaybackMark`. `manual_clips::SavedClip` and `rebase_replay_paths::FolderMove` are this crate's
  copies of ppo-dolphin-base's and ppo-dolphin-install's types.
- `database_replay_provider/insert.rs` compiles inserts as kysely does (a key left out or `undefined` is no
  column, a row lacking a column another row has gets a literal `null`, no rows is a statement SQLite
  refuses); `FileRepository::delete_file_by_id` takes whole numbers, so the provider writes the delete of
  `parseInt` of the page's texts (NaN bound as NULL) itself.

## Workers and threads

- The highlights worker is a thread ("highlights"), made at the first call, ended two minutes after the
  last call or at the quit, with a worker's log lines. When it cannot start, the work is done on a blocking
  thread of the runtime and the error line is "Error: <the system's text>". A panic in a job is an error with
  its text.
- The indexing workers are threads (`replay-indexing-N`), `max(1, min(4, cores - 1))` of them, started at the
  first batch and ended after five idle minutes or at the quit. A worker that cannot start logs "Failed to
  create worker N/M: ..." and, when none started, "Error: Failed to create any workers for the pool". A file
  the pool did not parse is parsed again inside the batch's transaction, on the database's thread.
- The file readers (`read_replay_header`, `read_timeline`, `analyze_replay`, `match_frames`),
  `own_replay_folder` and `rebase_replay_paths_on` are not async: an async caller uses `spawn_blocking`.
  The folder scans are iterators that read as they are advanced (a chunk size of 0 gives no progress
  yields); `FolderTreeService::select` holds the tree while it reads, so two selects come one after the
  other.
- The folder services write `console.warn` and `console.log` to the process's standard error and output,
  not the log: the warning is util.format's text of the fs error (`[Error: ENOENT: ..., opendir '...'] {`,
  its `errno`, `code`, `syscall` and `path`, `}`; `errno` off Windows from a table of the common codes). A
  write to a closed stream is dropped.

## Behaviours to know

- The log line of a batch's failed files is "Failed to add N replay(s):  { code: 'SQLITE_ERROR' }" for
  SQLite's errors: the database worker's error is a plain object with only `code`, written as main.log's
  format writes an object. A rejection with it reaches the page as "[object Object]"; its `IpcError` keeps
  the object (`IpcError::thrown_value`), so the rejection's log line is `{ code: 'SQLITE_MISMATCH' }`
  (`ppo_platform::log::ipc_rejection_line`).
- A batch inserts a replay's players even when it has none, which SQLite refuses: the file and its game
  are kept, the file counts as failed, and it is listed all the same. `load_file` has the check.
- A file named with a time that does not exist (`Game_20261301T000000.brep`) and no start time inside
  fails with "RangeError: Invalid time value" after its file row was inserted: in a batch the row stays
  without a game and is never tried again; `load_file` of it then fails on SQLite's UNIQUE constraint.
- A file is indexed once, except one indexed unfinished: no game, no mode (its header was not readable) or no
  last frame (no end yet). The sync looks at those alone and indexes one again when its size on disk is no
  longer the size it was indexed at: a sync as a game starts can see Dolphin's file with its 32-byte header
  alone, which kept no match id, and the match history never found the game (bug report #854).
- A search with `limit: -1` and no rows rejects with "TypeError: Cannot read properties of undefined
  (reading 'start_time')"; a limit that is no whole number with SQLite's "datatype mismatch"; the player
  search's limit left out is NaN after `Math.min(Math.max(limit, 1), 20)`, refused the same way.
- `deleteReplays` reads the ids with `parseInt` (" 7junk" deletes file 7), and its log line counts the ids
  given, not the rows deleted.
- A stats call loads the file beside the stats: a file whose stats are refused (another game's, a text
  file) is still indexed and listed from then on. `load_file` of a folder indexes it as a file; of a file
  that does not exist it adds a row with size 0 and no times. A stats call given "" or a relative name
  indexes that name in the launcher's working folder, and a delete of that row's id sends the working
  folder itself to the bin (the page sends neither).
- `find_replays_for_matches` answers in an object's key order: whole-number match ids first, and
  "__proto__" never a key.
- Two first batches at once can each make an indexing pool; the second replaces the first, whose workers
  are never ended.
- The folder tree does not find a folder given in another spelling than the tree's (another case, `/` for
  `\`, a separator at the end), although `is_subdirectory` takes it as inside the root. `init` writes
  `collapsed: false` on the roots, which nothing reads.
- A move of the replay folder into itself (`/a` to `/a/b`) moves the folder's own rows twice (`/a/b/b`); a
  move to a parent first removes every row under it, the moved ones included.
- `replay_format` reads `startTime` with `Date.parse`, which takes far more than ISO dates (`"12"`,
  `"Oct 12"`): a damaged or hand-made file gets a date from them. A first FRMS or FTRM chunk of no frames
  lets the next chunk set the first frame, the ports and the block size again. A folder given as a replay
  reads as Windows has it ("not a Brawl Online replay"; reading its timeline fails with EISDIR).
- `Timeline.pads` of a port is always `frames * 10` bytes (a port with fighter memory and no pads in a game
  of over 64 seconds reads as 0 past what the file has).
- A damage of Infinity in the fighter memory gives a conversion a share and a score of NaN, and the list is
  sorted as V8 sorts with a comparison that answers NaN.
- A kept game's name uses the mode's label from a plain object, so a mode named like an `Object.prototype`
  member ("toString") gives that member's text. A name cut at 150 UTF-16 units inside a character outside
  the BMP has U+FFFD there. A replay named with a year below 100 is dated 19xx, as `new Date(year, ...)`
  reads it.
- The highlight cache: a highlight's and a hotkey clip's frames are whole numbers, and a cached result with
  another number there is not read. A row whose `result` cannot be read is logged with V8's text and found
  again (JSON.parse's SyntaxError, `players` missing or null in a version 6 result, the recorder set on a
  number, a text or `true`, "TypeError: e.players.some is not a function" for a version 6 result whose
  `players` is no list); any other object or list that is no result is logged as "highlight cache:
  TypeError: the stored result is not a replay's highlights" and found again. A result cached without
  `recorderPort` whose replay can no longer be read gets `gameBuild: null` written over its build.
- The endpoints take their payload as it is (`Registry::handle_wire`, `payload.rs`): a missing payload
  fails to destructure, a field of another kind goes on to where JavaScript or Node fails on it, with
  their texts and esbuild's minified variable names, or is taken as JavaScript takes it; a BigInt anywhere
  fails the payload's hash after the handler. A Date's text names its zone by its IANA name; a filter of a
  known type whose fields are not of their types is refused with "TypeError: the filter is not what the
  launcher reads: ..."; a typed array is taken as an object without elements; a match id that is a number
  is looked for as SQLite's text of a REAL ("5.0").
- Node's error code for a rare Windows error (other than not found, access denied, a folder, in use) may
  differ; the message keeps Node's form. ppo-common's `NodeFsError::from_io` names a path as it was given,
  where Node makes it absolute; `highlight_service.rs`'s `stat` does that itself.
- The database's own log lines at start are ppo-database's `create_database`'s.

## Tests

The golden files in `tests/golden` are recorded reference answers (Windows paths; `.darwin` and `.linux`
variants where they differ): `replay_format.json`, `highlights.json`, `stats.json`, `folders.json`,
`rebase.json`, `service.json`, `worker.json`, `clips.json`, `provider.json` (352 steps on 30 real replay
files, without a pool and with pools of 4, 1 and 2 workers), `list_units.json`, `folder_services.json`,
`console.json`, `endpoints.json`, `batch_error.json` and `js.json` (also ppo-common's
`js_v8.json`). Each has a test file of the same name or theme; the others are cases per module.
