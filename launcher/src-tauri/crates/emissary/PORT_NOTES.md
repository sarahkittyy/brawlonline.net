# ppo-emissary: `src/dolphin/emissary`

EmissaryRecomp: the native build of the game the launcher offers beside the emulator. One Rust
module per TypeScript file, with the file's name. `api.ts` is the page's half and is not ported.

## Order of the work

1. `types.ts` -> `types.rs` (first: Project Punch's crate uses `EmissaryFallback`).
2. `host_cpu.ts`, `close.ts`, `update_watch.ts` (small, pure or with stand-ins).
3. `launch.ts` (config files, the card's codes, the Brawl save link).
4. `emissary.ts` (releases, downloads, unpacking, the program folders, state).
5. `ipc.ts` + `setup.ts` (endpoints, events, the auto-update and the update watch).
6. Golden files: the pure functions; the files the module writes; the endpoints.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `types.ts` | `types.rs` | no test file | - |
| (JSON.stringify's numbers) | `js_number.rs` | - | - |
| `host_cpu.ts` | `host_cpu.rs` | 4 / 4 | - |
| `close.ts` | `close.rs` | 6 / 6 | - |
| `update_watch.ts` | `update_watch.rs` | 7 / 7 | - |
| `launch.ts` | `launch.rs` (+ `fsx.rs`: junctions, unlink of a folder link, `mtimeMs`) | 9 / 9 of launch.test.ts, and 9 of emissary.test.ts that test it | - |
| `emissary.ts` | `emissary.rs` (+ `fetch.rs`: its `Fetch`, Node's fetch, `localReleasesFetch`; `abort.rs`: AbortController) | 60 / 60 of emissary.test.ts' others (69 in all with launch.rs' 9) | pure.golden.ts: parseRelease (164 releases x 6 platforms), releaseFromManifest (22), parseManifest (13), compareTags (225 pairs), parseExtractProgress (14) |
| `ipc.ts` + `setup.ts` | `ipc.rs` + `setup.rs` | no test file | endpoints.golden.ts: setup and 7 calls over the 4 channels (answers, state events, log, settings calls, current.json as written); payload.golden.ts: the 4 channels given 75 odd payloads (tools/golden/payload_cases.ts), releases from an empty folder (tests/golden_payload.rs; a Date's zone name is not compared) |
| (the errors thrown) | `error.rs` | - | - |

## Left

game.json and staged.json have no golden file (current.json's, written by the same code, is in endpoints.golden.ts).

## Programs started

tar (`unpack_archive` / `run_tar`), the game's engine question (`ask_engine`) and disc probe (`run_probe`),
DolphinTool's extract (`run_extract`) and `close.rs`' taskkill start as the original's `spawn` / `execFile` do, through
`ppo_common::node_spawn` and `node_exec` (libuv's command line, Node's environment without the Windows-hidden `=`
names, the handles each `stdio` gives, `windowsHide`, the cwd, the program ended on abort or time-out).
spawn.json (`tests/golden/spawn.golden.ts`, Windows) runs the original's five calls with ppo-common's stand-in in each
program's place (tar under a made-up SystemRoot, taskkill first in PATH) and records what it saw and what the call
answered; `tests/spawn.rs` compares the port's. With tokio's Command before, all five differed: tar and DolphinTool got
their path quoted on the command line, the engine question and the probe got the two hidden variables, DolphinTool's
output was NUL where Node gives a pipe it reads, and taskkill was looked for by Rust's search (System32 before PATH),
so the real one ran in place of the one PATH names (in the test against PID 4242, which did not exist).

## How other crates use this

- `types::EmissaryFallback` (Project Punch's `ipc.ts` / `types.ts`, `dolphin/types.ts`), `EmissaryJob`,
  `EmissaryState`, `EmissaryStatus`, the constants (`EMISSARY_REPO_URL`, `EMISSARY_AUTHOR`).
  `EmissaryFallback` serializes as the TypeScript's union: `{ "reason": "status", "status": "needsDisc" }`,
  `{ "reason": "noOnline" }`, `{ "reason": "noMods" }`, `{ "reason": "updateFailed", "message": "..." }`.
- Numbers the TypeScript keeps as JavaScript numbers (sizes, progress, the protocol) are `f64`
  written by `js_number` (a whole number without `.0`, as `JSON.stringify`).

## Needs from others

- `codeFolders(folder)` of `mods/plus_family.ts` (ppo-dolphin-mods, not committed yet): launch.rs takes it as
  `launch::CodeFolders` (`Arc<dyn Fn(&str) -> Vec<String>>`); pass `ppo_dolphin_mods::plus_family::code_folders`.
- `EmissaryRecomp` takes from the Dolphin manager and Settings only closures (`EmissaryOptions`: `iso_path`,
  `iso_valid`, `check_disc`, `dolphin_tool`, `missing_cpu`), as the TypeScript's options.
- setup.ts' calls of the Dolphin manager and the settings manager: `setup::EmissaryDolphin` (`netplayFolder`,
  `dolphinToolPath`, `isEmissaryRunning`, `netplayOnlineDir`, `closeEmissaryForUpdate`) for the Dolphin manager
  (not ported); `setup::EmissarySettings` is implemented here for `ppo_settings::SettingsManager`. `checkIso` is a
  closure answering whether the image is VALID. `testing` (`readTestMode(...).active || !app.isPackaged`) and
  `under_arm64_translation` (`app.runningUnderARM64Translation`) are given by the app. `setup` returns an
  `EmissaryHandle` (`() => EmissaryRecomp`); the Dolphin manager's `launch`/`close` code takes the add-on from it.

## Looks wrong in the original

- `close.ts` `closeEmissary` off Windows: the default `ask` is `Promise.resolve(void process.kill(p, "SIGTERM"))`,
  so a `kill` that throws (the process already gone: ESRCH) throws before the promise exists, past `.catch`,
  and `closeEmissary` rejects instead of logging "could not ask it to close". Ported as it is:
  `close_emissary` returns `Err(CloseError)` then.
- `launch.ts` `prepareEmissaryLaunch` copies the save template with `fs.cp(..., { recursive: true })`
  (force, no errorOnExist); the port uses `ppo_common::node_fs::cp_recursive` (errorOnExist, no force).
  The destination was removed just before, so nothing differs.
- `parseRelease` takes an asset of size NaN (`NaN <= 0` and `NaN > MAX` are both false); JSON can't hold NaN, so it never
  comes. The port refuses it.
- `emissary.ts` `readManifest`: a manifest.json that answers 404 is read as `JSON.parse("")`, so the log says
  `(Unexpected end of JSON input)` instead of the HTTP status the next line was written for. Ported as it is.

## Deviations

- setup.rs' timers are Tokio tasks on the runtime `setup` is called on (the original's are unref'd Node timers). The
  update watch's 2 s interval skips ticks while one runs, as the original's `watching` flag.
- The endpoints golden compares answers and events as JSON (undefined fields absent), not through the bridge's codec.
- current.json, staged.json and game.json are kept as the JSON object read (every key written back as it was), but a
  field of the wrong type (`programBytes: "x"`, `installedAt: 5`) reads as absent (0, "") where the TypeScript
  would hand it on as it is. Only a hand-edited file has one.
- `compareTags` of two tags with the same numbers ends with UTF-16 order (`ppo_common::js::compare`), not
  `localeCompare` (ICU). Tags are `[\w.+-]`; they differ only where a capital letter meets another letter (`v1a` / `v1B`: 4 of pure.golden.ts' 225 pairs, which the test checks as reversed).
- (Removed in package 27: every request, the HEAD to the latest-release page with `redirect: "manual"` included,
  goes through `ppo_common::node_fetch`, ppo-http's undici, so it leaves as Node's fetch writes it and fails with
  its texts; a GET's `res.url` is the address after redirects. ppo-http's own deviations remain: the TLS
  ClientHello and TLS error texts are rustls'.)
- `prepare_for_play` returns `Err` where the TypeScript's promise rejects (only when the staged version can't be
  switched to).
- The bug-540 test (current.json held open as the game closes) holds the file without FILE_SHARE_DELETE: Rust's
  rename (`ppo_common::move_tree`) replaced a file open with it (POSIX rename), which Node's MoveFileEx does not.
  (No longer a deviation: see below.)
- File deletes, renames and copies are libuv's (ppo-common's `node_fs`): removeTree and moveTree are
  `remove_tree_node(_with)` and `move_tree_node`, the program link's and the download's renames `node_fs::rename`
  (MoveFileExW: EPERM on a held or read-only target), copies `node_fs::copy_file`, `fsx::unlink`, the card link's
  unlink and Config.toml's temporary file `node_fs::unlink_path`, `rm(file, { force: true })` `node_fs::rm`. Rust's
  delete freed at once the name of a file another program holds open shared for delete, where libuv leaves it
  pending. `tests/ported/launch.rs`'s `cannot_link_the_card_over_an_old_one_another_program_holds_open` failed
  with Rust's delete (the link was made).