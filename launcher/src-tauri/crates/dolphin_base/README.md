# ppo-dolphin-base

What every part of the launcher's Dolphin module stands on: the shared types (`types`), Dolphin's
INI files (`config`), and the leaf modules: the files handed to the game and read from it
(`room_handoff`, `input_delay_handoff`, `quit_if_idle`, `room_watch_files`, `playkey`,
`snapshot_makers`, ...), the command lines Dolphin is started with (`netplay_args`,
`app_image_env`, `playback_textures`), DolphinTool (`dolphin_tool`, `game_data`), and small helpers
of the manager (`render_queue`, `mp4_concat`, `missing_dlls`, `crash_log`, `repeat_play`, ...).
Nothing here knows the manager, an install, a mod or a game: those crates build on this one.

## What other crates give it

- `last_online_delay`: `LastOnlineDelayHost` (the two calls it makes of the Dolphin manager and
  the settings).
- `playback_textures`: `GfxTextureSettings` (the netplay User folder's custom texture settings,
  read by the mods crate).
- `search_game_art`: `SearchGameArtHost` (the download, the picture's decoding) and `ArtImage`
  (empty, size, resize at "best", PNG bytes). The file's name holds a hash of the PNG's bytes, so
  another encoder gives another name for the same picture; the game only needs the name to change
  when the picture does. `keep_search_game_art` does not make its folder: the caller does.
- `render_queue`: `RenderDolphin`, which plays a request given as an ordered JSON object (`mode,
  output, height, queue, commandId, playAnyway`, the order Dolphin's comm file has always had).
- `config::get_online_settings` takes the default replay folder.
- `from_others.rs` has this crate's own copies of a few items of ppo-common and ppo-replays
  (`ChatKeyPress`, `InputDisplaySettings`, `ClipResolution`, `HighlightPlayItem`,
  `HighlightListView`), each marked with the item that is to replace it, and gives on ppo-common's
  tree removal and move (libuv's deletes).
- Types defined here for want of their crate: `NetplayTestMode`, `DolphinVersionResponse`, and
  `NetplayLaunchResult`'s `emissaryFallback` as a JSON value (the emissary crate depends on this
  one).
- `node_path`, `js`, `node_errors`, `node_fs` and `abort` are ppo-common's, given on in the shape
  the Dolphin crates call them; `js`'s JSON writers (`JsNumber`, `json_stringify*`) are this
  crate's. `JsNumber` writes a few doubles (`0.000005`, `1e21`) through serde_json's raw values
  (the `raw_value` feature): serializing one with another serializer is an error.

## Decided behaviours

- A failed file call fails with Node's text and code (`DolphinError::fs`, `fs_dest`, `read_file`,
  `node_fs::mkdir_recursive`); an `io::Error` turned into one by `?` keeps Rust's text with Node's
  code in `code`. `IniFile::save`, the config writers and the tree helpers answer `NodeError`.
- Deletes, renames and copies are libuv's (ppo-common's `node_fs`): a read-only file is deleted, a
  file another program holds open shared for delete is left pending (a tree removal then fails
  with "EPERM: operation not permitted, lstat '<file>'" and leaves its folders; a move's delete
  after a copy logs "Could not delete ..."), and a temporary file renamed onto a held target fails
  with EPERM. `crash_log::try_keep_crash_log` fails when an older copy cannot be deleted;
  `keep_crash_log` then answers `None`.
- JSON a file holds is read with serde_json, which refuses an escape of half a surrogate pair, a
  number past a double's range (`1e999`) and more than 128 levels of nesting: such a file (a
  status, a record, a hand-off file, which neither the launcher nor Dolphin writes) does not parse.
- `game_data`, `dolphin_tool`: the child's output is decoded whole, so a character of several
  bytes is never cut in two by the pipe's reads. They are started with `node_spawn` (hidden
  window), and a timeout ends the child (Windows: `TerminateProcess` with 1; elsewhere SIGTERM).
  `node_spawn` is libuv's own on Windows and tokio's `Command` on macOS and Linux.
- `app_image_env`: the environment is a list of text pairs (a variable that is not Unicode is read
  with replacement characters).
- `hand_off_target::queue_of`: a code that is no target comes back as the queue, unpaired.
- `repeat_play`, `room_handoff`: a shared start goes on only while one of its callers waits for
  it.
- `snapshot_makers`: a pass is a tokio task; dropping the makers stops the timer. With
  `SnapshotMakersOptions::fingerprint` set (the manager sets it), a look first takes the
  fingerprint and what it sees of the last whole look's targets (card and boot file stamps,
  whether the .sav and .json are there) and of the record; when all of it is as at the start of
  the last whole look that ended with every target up to date or waiting on a timer, and that
  look's `until` has not come (the earliest of the retry after a failure, the remake time and the
  10-minute full check), `targets()` and `inputs()` are not called. A look a game stops, an error
  or no fingerprint settles on nothing; the look's own writes make one more whole look, never one
  less. A settings section named like a member of `Object.prototype` (`[constructor]`,
  `[toString]`, `[__proto__]`) makes the settings stamp "none" for that file. A record file
  holding a JSON array is taken as the record, and the entries set on it in a pass are not
  written.
- `mp4_concat`: the pieces are read one after another (of two bad pieces, the first is reported).
  A list longer than 112,813,858 numbers is "Invalid array length" (V8's limit for a list of small
  whole numbers), also for an `stsz` box with one size for all samples and a count past it; a
  damaged count fails there instead of listing billions. The samples' order is V8's TimSort by the
  same comparison (`ppo_common::js_sort`), also when a time is NaN or infinite (a track whose
  timescale is 0). A sample said to be 2 GiB or larger is read as far as the file goes. A piece of
  more than 125,599 samples in a track, or a joined track of more than 124,850 (about 34 minutes
  of 60 fps video), fails with "RangeError: Maximum call stack size exceeded" and nothing written:
  the lowest of V8's stack limits measured. One buffer is used for every box header, so a header
  cut short by the file's end is read with the bytes of the header before it.
- `render_queue`: `add` of a job whose name is `None` fails as `safeFileName(undefined)` does
  (TypeError "Cannot read properties of undefined (reading 'replace')"), the job's id used up and
  the jobs before it kept unannounced. `add` must be called in a tokio runtime. A status the
  playback Dolphin wrote is compared and logged as the file's object (`ReplayPlaybackStatus::raw`);
  `from_raw` takes any parsed value (a field of another type is `None`, its value still in `raw`);
  a status field that is not a number is taken by JavaScript's ToNumber ("2" is 2, `true` 1, `[7]`
  7, `{}` and "x" NaN, sent as null); a failed render's error is `status.error || "Dolphin could
  not render it."`. A name cut at 150 UTF-16 units inside a pair has U+FFFD there. A job without
  clips ends as "Dolphin finished without writing the video." after a file name was chosen for it.

## Tests

`tests/cases.rs` is one binary with a module per source module under `tests/cases/`, and most
golden tests of `tests/golden/*.json` (`node_rm.rs`, `delete_errors.rs` and `rename_errors.rs` are
binaries of their own), recorded on Windows (paths in them are Windows'; the
command line and spawn cases are only compared there). JSON is compared with its keys' order
(`support::assert_json`), since serde_json's `==` ignores order.

- `ini_file.json`: 152 INI texts loaded, saved, reloaded and put through 7 lists of edits.
- `config.json`: 95 files with 2-5 writes each, and the settings read back.
- `leaves.json`: hand-off targets, room and input delay requests, quit-if-idle requests, last
  online delays, crash exits, netplay, playback and render command lines, spawn failures, build
  versions and repeat starts.
- `tools.json`: 473 PE files (whole, cut short, damaged), DolphinTool's `gamedata` answers and
  progress, play key files.
- `misc.json`: room watch clips and overlays, 200 AppImage environments.
- `snapshot.json`: settings files, save folders with file times, names and orders.
- `mp4.json`: files described and joined, damaged files each joined three ways, long pieces at
  the stack limit, tracks whose times are NaN.
- `render.json`: names made safe, statuses' progress (also of odd field types), 160 queues against
  a scripted Dolphin with jobs cancelled and added at every moment: the states in order, the
  requests and the files left.
- `art.json` and `file_url.json`: search game pictures kept in folders with older ones, and 94
  `file:` URLs through `new URL` and Node 20's win32 `fileURLToPath`.
- `spawn.json`: what `ppo-spawn-probe` (a stand-in program, never a real one) saw of 17 starts:
  its raw command line, environment block, working folder, start-up flags, C runtime descriptors
  and handles.
- `io_errors.json`, `save_errors.json`, `rename_errors.json`, `delete_errors.json`,
  `node_rm.json`: file calls on missing folders, read-only files and files `ppo-file-holder` (a
  stand-in program) holds open with and without delete sharing: the answer or `String(err)` and
  code, the lines logged, the folder while held and after.
- `node_path.json`, `js.json`: Node's `path` and JavaScript's number, text and date behaviour.

`tests/snapshot_fingerprint.rs` checks the makers' fingerprint.
