# ppo-dolphin-install: port notes

The port of `launcher/src/dolphin/install/` (22 files) and `launcher/src/dolphin/brawlback/remote_zip.ts`.
One Rust module per TypeScript file, with the file's name. Kept current with every commit.

## Plan (files and order)

1. `paths`, `disk_space`, `download`, `execute_command`, `fetch_latest_version` (the small files).
2. `brawl_save`.
3. `pplus_builds` (+ its JSON), `pplus_card_update` (+ its JSON), `sd_card`, `sd_card_in_place`.
4. `remote_zip`, then `pplus_release`, `pplus_boot_files`, `pplus_versions`.
5. `bundled_dolphin`, `local_installation`, `move_game_files`, `main_folder`.
6. The installers: `windows`, `linux`, `macos`, `extract_dmg`.

`pplus_builds_cli.ts` is a development tool run with ts-node (it makes
`pplus_build_fingerprints.json` from GitHub's releases); the launcher never runs it. Not ported.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
| --- | --- | --- | --- |
| `paths.ts` | `src/paths.rs` | 11 / 11 | `paths.json`: 1,344 contexts and 80 other inputs |
| `disk_space.ts` | `src/disk_space.rs` | 7 / 7 (two of them are `common/disk_space.ts`'s) | none yet |
| `download.ts` | `src/download.rs` | no test file | `small_files.json`: 9 downloads |
| `execute_command.ts` | `src/execute_command.rs` | no test file | `small_files.json`: 11 commands |
| `fetch_latest_version.ts` | `src/fetch_latest_version.rs` | no test file | `small_files.json`: 6 calls |
| `brawl_save.ts` | `src/brawl_save.rs` | 16 / 16 | `brawl_save.json`: 142 steps |
| `pplus_builds.ts` (+ `pplus_build_fingerprints.json`, read from `src/`) | `src/pplus_builds.rs` | 13 / 13 (the 3 of `setAsideProjectPlusCard` are in `tests/ported/pplus_release.rs`, with the file the functions are in) | `pplus_cards.json`: 45 steps |
| `pplus_card_update.ts` (+ `pplus_card_updates.json`, read from `src/`) | `src/pplus_card_update.rs` | 6 / 6 | `pplus_cards.json`: 20 steps |
| `sd_card.ts` | `src/sd_card.rs` | 26 / 26 | `sd_cards.json`: 75 steps |
| `sd_card_in_place.ts` | `src/sd_card_in_place.rs` | 9 / 9 | `sd_cards.json`: 28 steps |
| `brawlback/remote_zip.ts` | `src/remote_zip.rs` | 7 / 7 | `remote_zip.json.gz`: 26 steps (see below) |
| (the `fetch` the files are given; `brawlback/local_fetch.ts`) | `src/fetch.rs` | with remote_zip's | with remote_zip's |
| `pplus_release.ts` | `src/pplus_release.rs` | 27 / 27 (against a local server, `tests/ported/http.rs`: on Windows behind a named pipe reached by Node's fetch with `socketPath`, as connections of this PC to itself stop getting through for minutes at a time; elsewhere on 127.0.0.1) | `pplus_release.json.gz`: 18 installs and 26 calls |
| (node-stream-zip, as `pplus_release.ts` uses it) | `src/stream_zip.rs` | with pplus_release's | none yet |
| `pplus_boot_files.ts` | `src/pplus_boot_files.rs` | 4 / 4 (local server, as pplus_release's) | none yet |
| `pplus_versions.ts` | `src/pplus_versions.rs` | 9 / 9 (with `replayPPlusRelease` of `common/pplus_releases.ts`, tested here as in the original) | `pplus_versions.json`: 43 steps and 10 searches |
| `bundled_dolphin.ts` | `src/bundled_dolphin.rs` | 15 / 15 (the copyFile spy is the `copy_file` hook) | `install_trees.json`: 38 steps |
| `move_game_files.ts` | `src/move_game_files.rs` | 11 / 11 | `install_trees.json`: 10 steps |
| `main_folder.ts` | `src/main_folder.rs` | 8 / 8 | `install_trees.json`: 16 steps |
| `local_installation.ts` | `src/local_installation.rs` | 5 / 5 (the LF/CRLF loop is two tests, `_lf` and `_crlf`) | `install_trees.json`: 11 steps (the seed, `importConfig` 10 ways) |
| `windows.ts` | `src/windows.rs` | no test file (1 of the port's own, `tests/ported/installers.rs`) | none |
| `linux.ts` | `src/linux.rs` | no test file; never run | none |
| `macos.ts` | `src/macos.rs` | no test file; its paths tested | none |
| `extract_dmg.ts` (+ the npm `dmg` package) | `src/extract_dmg.rs` | no test file; commands and hdiutil's answer tested | none |
| (node-stream-zip's `extract(null, dest)`) | `StreamZip::extract_all` | 1 of the port's own | none |
| (`fs.symlink(.., "junction")`, libuv's `fs__create_junction`) | `src/junction.rs` | with move_game_files' | none |

`remote_zip.json.gz` (from `tests/golden/remote_zip.golden.ts`, which reads archives through
`brawlback/local_fetch.ts`, no network): one archive of 7 entries (deflate, stored, empty, Deflate64,
a method that is not read) listed and extracted 4 ways, one entry taken the large way 10 ways (from
nothing, continued, all there, too much there, stored, Deflate64, bytes that do not unpack, a method
not read, cancelled, empty), 5 damaged archives each read both ways, 4 files that are no archive,
and a cancelled extraction. Compared for each: the `Range` of every request in order, every
progress call's numbers, the files left with their SHA-256, and the error's class, text and code.

`install_trees.json` (from `tests/golden/install_trees.golden.ts`, Windows only): 75 steps.
`installBundledDolphin` 15 ways (fresh, unchanged, a file missing, a file of another size, update,
another launcher's version, staging, an old bundle over its own install, short bundle, no executable
on Windows and on Linux, an entry outside the bundle, no manifest, no totals, no room), 17 hand-edited
manifests whose entries are not all texts (in the bundle: 0, false, null, a number, true, an
object, arrays; installed: the same version, five ways of installing over one, the launcher's own
release), the bundle helpers 6 ways; `moveGameFiles` by rename and by copy, `removeGameFiles`, a failed move put back,
`checkGameFilesTarget` 6 ways; `chooseMainFolder` 5 ways, `rebaseSettings` and 10 hand-edited
manual clip lists (`null`, no path, a path that is a number, an array, an object, `null`, a clip
that is a text, `true`; with and without a move); one template seed with its progress and log
lines; `importConfig` 10 ways (over a User folder with file and folder links, into a new folder,
no User folder, the same folder, into itself, a folder over a file and the reverse, a link over
a file, a link over a link inside its target, a folder link over a link inside it). Compared for each: the answer or the error's class, text and code
(the disk space text's drive written as `<drive>`), every progress call, the log lines, the tree
left (kind, size, SHA-256, link targets) and the manifest's text.

`sd_cards.json` (from `tests/golden/sd_cards.golden.ts`, the clock fixed): six cards built by the
script (an empty FAT32 card with P+'s files written on it; FAT32 with long, lower case, non-ASCII,
fragmented and deleted entries; a nearly full partitioned card with P+'s replays; FAT16; a
partitioned card of 8 sectors a cluster; bytes that are no card), then `installPluginOnSdCard` 34
ways (fresh copy, unchanged, plugin replaced and repaired, files written, changed and dropped,
another plugin path, in use 5 ways, source changed, short copy, variants, unreadable manifest, no
room, clone, protected paths, no card, a full card, FAT16, garbage), `loadPlugin` 9 ways,
`pruneGameReplays`, `patchImage`, `readFileHashFromImage`, `describeSdCard`, `statSdSource`,
`assertNotProtected`, `relocatePatchedSdSource`; `prepareCardInPlace` 18 ways, `readInPlaceState`,
`forgetCardInPlace`, `waitForCard`, `recordCardInPlace` and `cardOnlineFiles` 5 ways. Compared for
each: the answer or error, log lines, progress calls, every file left by SHA-256 (the cards' bytes,
the kept originals) and the JSON files' text. The FAT entries' times come from the crate's clock
(`clock::open_writable`), as the original's come from its `Date`.

`brawl_save.json` (from `tests/golden/brawl_save.golden.ts`, the clock fixed): `ensureBrawlSave`
from 9 starting saves (none, an empty folder, good, without unlocks, a short autosv0, no autosv1,
a banner of another size, BANNER.BIN, files without a banner) by 5 template lists (good; missing,
empty then good; another banner size then no banner; a short autosv1; none) by 3 option sets
(default, brokenOnly, withUnlocks), and backups where the time's folder names are taken and into a
given folder: every file left by SHA-256, answers and log lines. Then `lacksUnlocksOf` over 40
saves, `isUsableBrawlSave` over 8 lists, `nandRootFor` over 30 inputs and `brawlSaveDir`.

`paths.json` (from `tests/golden/paths.golden.ts`, on Windows): `defaultDolphinExecutable` (both
launch types), `defaultUserTemplate` and `defaultPluginLocation` for 1,344 contexts (no platform,
win32, darwin, linux; each variable unset, empty, blank, padded, non-ASCII, relative; development or
not; four repository roots incl. UNC and forward slashes; three netplay folders; two resource
folders), `launcherInstallFolder` for 48, `netplayFolder` for 16, the three folder functions for 7
folders, the executable names per platform and `launchTypeFolder`.

`small_files.json` (from `tests/golden/small_files.golden.ts`): `downloadLatestDolphin` against a
raw server on 127.0.0.1 (whole with a length, chunked without one, an escaped name, 404, 500 with
its own reason, cut short, empty, not a URL, nothing listening), each compared by its request line
and headers, progress calls, log lines, error and the folder's files; `executeCommand` running Node
(quoting of spaces, quotes, backslashes, an empty argument, non-ASCII, `%PATH%`, `&|`; stdout,
stderr, both; exit codes with and without output; 70,000 two-byte characters in pieces; its own
environment; a program not found, by name and by path); `fetchLatestVersion`'s answer and log line.

`pplus_cards.json` (from `tests/golden/pplus_cards.golden.ts`, the clock fixed): a made-up card
update (the probe, four files written, one in a new folder with a non-ASCII name, two removed, one
of them never there) run on a card on the old release (with beforeWrite's calls), on the new one,
on neither, unreadable, missing, with beforeWrite failing, a wrong or a missing source file, no or
an unreadable source card and a nearly full card; `cardRelease` on six cards and `cardUpdateTo`.
Then `otherProjectPlusBuild` for 10 cards by 3 releases against made-up fingerprints and against
the real ones, `PPLUS_BUILDS`, `readInfoVersion` over 9 texts and `compareVersions` over 196 pairs.
Compared: answers, errors, log lines, progress calls, the cards left by SHA-256.

`pplus_release.json.gz` (from `tests/golden/pplus_release.golden.ts`, the clock fixed, the
release zips made by the script and kept in the file): `installProjectPlusFiles` against a raw
server on 127.0.0.1 (fresh, present, resumed from a part, a part too long, broken off and tried
again, 404, corrupt, short, a verified zip reused, a stale one discarded, a blank and another card in
the way, no card or no save template in the zip, a bad save entry, no room, one DOL missing, another
release's marker), each compared by its requests (request line, `Range`, headers), progress calls
of every phase, log lines, error and every file left; then `missingProjectPlusFiles`,
`notProjectPlusCard`, `setAsideProjectPlusCard`, `asideProjectPlusCards`, the removed note,
`readMarker`, `ensureNetplaySave`, `verifyReleaseZip` and the path functions.
The Rust test's stand-in is the script's server behind a named pipe on Windows (Node's fetch with
undici's `socketPath`, through `http_download_with`: the same request bytes, the URL's port fixed
at 24101): over 127.0.0.1 the run failed under load, an install ending in `fetch failed` or a body
`terminated` mid-piece where the original gives a result, a download that hung for good (the
client's socket waiting with the server's gone), and two pieces read as one (a progress call
fewer). Each piece is written once the client has read the one before (FlushFileBuffers), so the
pieces reach it one by one as the script's did 100 ms apart. Elsewhere it stays on 127.0.0.1.

`pplus_versions.json` (from `tests/golden/pplus_versions.golden.ts`, the clock fixed, the hosted
index, manifests and blobs made by the script and kept in the file): `PPlusVersions` against a raw
server on 127.0.0.1: the index (fetched, cached, refreshed to one it does not read, 404, not JSON,
another version), manifests (known, unknown, a damaged hash, not readable), plans (with a path in
another case and two paths of one blob), downloads four at a time with progress (the server answers
the blobs in the manifest's order, 600 ms apart, so that the progress is the same each run), again,
unknown, a damaged blob, offline from what is on disk; playback cards (files missing, made with
progress, unchanged, from a card on another release, from what is not a card), kept notes, imports
from a card, kept files before an update, stored blobs, states and removal (with and without an
index, cards of releases on disk); then `findProjectPlusCard` over 10 folders. Compared for each: the
answer or error, log lines, progress calls, the requests (sorted, headers as sets: plan reads two
manifests at once and download fetches four blobs at once) and every file under the root (a state's
`cardBytes` as if the card's manifest had `<root>` in it). The index is fetched before the first
plan, and the current release's manifest before the last `states`: without that the original's two
fetches at once race (see Looks wrong).

## What is left

`pplus_builds_cli.ts` is not ported (see above).

## How other crates use this

- Errors: every function returns `InstallResult<T>`; `InstallError` has the thrown error's
  `message`, its class (`kind`: `DiskSpace`, `SdCard`, `SdCardInUse`, `GameFilesMove`, `MainFolder`,
  `PPlusVersion(code)`, ...) and Node's `code` and `path` for a file system failure. It converts to
  `IpcError` (with `name` "DiskSpaceError" where the original set it) and to `DolphinError`.
- Paths are texts (`&str`, `String`), joined by Node's rules (`ppo_dolphin_base::node_path`).
- `paths`: `platform` is `ppo_core::Platform`; `DolphinPathEnv.env` is a lookup
  (`&paths::process_env` for `process.env`); `default_plugin_location(ctx, resources_path)`;
  `launcher_install_folder(platform, is_packaged, exe_path)`.
- `disk_space`: byte counts are `f64` (JavaScript's numbers); `FreeBytes` is
  `dyn Fn(&str) -> BoxFuture<'static, Option<f64>>` and the functions take `Option<&FreeBytes>`
  (`None`: `free_disk_bytes`); `disk_space_error(message)` makes a `DiskSpaceError`;
  `as_disk_space_error(err, dir, what, need_bytes, free_bytes)`.
- `brawl_save`: `ensure_brawl_save(EnsureBrawlSave { with_unlocks: true, ..EnsureBrawlSave::new(nand_root, &template_roots) })`;
  `BrawlSaveResult` is an enum (`action()` gives the original's text); a file's size is -1 where it could not be read.
- `clock`: `Date.now()` of this crate (backup folder names, markers, manifests); tests can fix it.
- `execute_command(command, args, env)`: `env` is the child's whole environment as pairs, or `None`. It starts the
  program with `ppo_common::node_spawn` as `spawn(command, args, { env })` does (libuv's command line, environment
  block, pipes, start-up flags; a batch file refused with `spawn EINVAL`). spawn.json (`tests/golden/spawn.golden.ts`,
  Windows): the original's `executeCommand` with ppo-common's stand-in as Dolphin, 5 calls (the launcher's
  environment, `{ ...process.env, more }`, a small environment with two names differing in case, arguments to
  quote, failures); `tests/spawn.rs` compares what the program saw and the answer. With tokio's Command before, all
  5 differed: the two Windows-hidden `=` variables Node's `process.env` leaves out, no `STARTF_USESHOWWINDOW`
  (libuv's `SW_SHOWDEFAULT`), and an argument with a quote but no space (`tail\"`) left unquoted where libuv
  quotes it. A program to give a caller's `process.env` copy to: `ppo_common::node_spawn::process_env()`.
- `download_latest_dolphin(url, folder, on_progress)`; `_with(transport, ...)` takes the `fetch`.
- Options objects are structs with `::new(required...)` and the rest by struct update:
  `SdInstallOptions { in_use: true, ..SdInstallOptions::new(source_image, output_dir, &plugin) }`,
  `InPlaceOptions::new(image, &files)`, `UpdateProjectPlusCard::new(card, new_card, &update)`,
  `PruneOptions`, `PatchImageOptions`, `WaitForCard`, `CardOnlineFiles` (all `Default`).
- `log` callbacks are `Option<&(dyn Fn(String) + Send + Sync)>`.
- `ByteProgress` (`(done, total) => void`) is `dyn FnMut(u64, u64) -> InstallResult<()>`: `Err` is
  the callback throwing (it stops a copy, as the original's does).
- A `{ sdPath, data }` is `sd_card::SdFile`, a `{ sdPath, sha256 }` is `sd_card::SdFileHash`.
- `sd_card`: actions are enums with `as_str()` for the original's text; `SdVariant.apply` and
  `SdInstallOptions.clone` are boxed closures that return a future; `prune` is `Option<PruneSizes>`;
  `SdSource.mtime_ms` is `stats.mtimeMs` (`f64`); `load_plugin(&PluginLocation)`.
- `sd_card_in_place`: `prune?: {...} | false` is `InPlacePrune::{Default, Sizes, Off}`;
  `card_online_files(image, key, make, opts)` takes `make` as a closure returning a future;
  `wait_for_card_using` is `wait_for_card` with the open passed in (the tests' spy on
  `fs.promises.open`); `read_in_place_state` gives the typed `InPlaceState`.
- `fetch`: what the original takes as `fetch?: typeof fetch` is `Option<&dyn fetch::Fetch>` (`None`:
  `fetch::NodeFetch`); `fetch::WithLocalFiles(&inner)` is `withLocalFiles(inner)` of
  `brawlback/local_fetch.ts` (staging and tests read release zips from `file:` addresses);
  `AbortSignal`/`AbortController` are `ppo_dolphin_base::abort`'s, re-exported.
- `remote_zip`: `open_remote_zip(url, OpenRemoteZip { fetch, signal })`,
  `extract_remote_entries(&zip, &items, ExtractRemoteEntries { .. })`,
  `extract_large_entry(&zip, &entry, file, packed_file, ExtractLargeEntry { .. })`; sizes and offsets
  are `u64`; progress callbacks are `&mut dyn FnMut(u64, u64)` and `FnMut(LargePhase, u64, u64)`.
- `pplus_builds`: `pplus_builds()` is `PPLUS_BUILDS`; `other_project_plus_build(card, release, None)`
  uses it. `pplus_card_update`: `pplus_card_updates()` is `PPLUS_CARD_UPDATES`; `card_release` and
  `update_project_plus_card` answer with enums (`as_str()`).

- `pplus_release`: `pplus_release()` is `PPLUS_RELEASE`; a `release = PPLUS_RELEASE` parameter is
  `Option<&PPlusRelease>` (`None`: the pinned one). `install_project_plus_files(InstallProjectPlusFiles
  { release, on_progress, log, download_file, download_options, free_bytes, ..InstallProjectPlusFiles::new(&target) })`
  answers `PPlusInstallResult::{Present, Installed}` (`as_str()`). `PPlusTarget::new(user_folder,
  store_dir, download_dir)`; its `before_card_update` is an `Arc` of the closure. `on_progress` is
  `&mut dyn FnMut(PPlusProgress)`; `PPlusProgress` serialises as the original's object. The test
  hook `downloadFile` is a `&Downloader` (a closure given a `DownloadRequest { url,
  destination_file, resume, on_progress }`); `http_download` is the real one. `read_marker` gives
  the typed `PPlusMarker`. `not_project_plus_card` answers `Option<NotProjectPlus>` (`as_str()`:
  "blank", "other"). `sha256_file` and `verify_release_zip` take the progress as
  `Option<Box<ByteProgress>>`.
- `stream_zip`: the local zip reader `pplus_release` reads the downloaded release with
  (node-stream-zip's `entries()`, `entry(name)` and `stream(name)`), public for the installers.

- `pplus_boot_files`: `PPLUS_BOOT_FILES` is `pplus_boot_files()` (a map by release);
  `install_project_plus_boot_files(InstallProjectPlusBootFiles { pinned, on_progress, log, fetch,
  signal, ..InstallProjectPlusBootFiles::new(&target) })` answers `PPlusInstallResult`.
- `pplus_versions`: `PPlusVersions::new(PPlusVersionsOptions { base_url, fetch, log, ..PPlusVersionsOptions::new(root, current_release) })`,
  a clone is the same object (its lock and index cache are shared). `index(refresh)`; `card(release,
  source, &plugin, CardOptions { .. })`; `download(release, on_progress, signal)` with
  `on_progress: Option<Arc<dyn Fn(f64, f64)>>` (the four workers call it); `keep_replaced_files(card,
  &paths, Some((from, to)))`; `PPlusVersionError` is `InstallError` of kind
  `PPlusVersion(code)` (`pplus_version_error(code, message)`); `PPlusVersionState.kept` is the note
  as `kept.json` has it (a `serde_json::Value`).
- JSON files the original reads with `JSON.parse` are read with `ppo_settings::js_json` (V8's
  parse and its SyntaxError texts, which reach log lines).

- `bundled_dolphin`: `install_bundled_dolphin(InstallBundledDolphin { launcher_version, on_progress, log, ..InstallBundledDolphin::new(source, dest) })`
  answers `BundledDolphinResult { action, manifest }`; `DolphinBundleManifest` serialises as the file
  had it (`value`), `entries` are its texts and `raw_entries` the array as read; `PROTECTED_ENTRIES` is an array in the Set's order (`is_protected(name)`);
  `bundled_dolphin_source(&BundledDolphinSourceCtx { env, is_packaged, resources_path })`.
- `move_game_files`: `GameFilesMoveError` is kind `GameFilesMove`; `GAME_DATA_ENTRIES` is
  `game_data_entries()`; the `rename` test hook is `Option<&RenameFn>`; `install_folder: string |
  null = null` is `Option<&str>`.
- `main_folder`: `MainFolderError` is kind `MainFolder`; `FolderMove` is defined here (ppo-replays
  has a copy); `rebase_settings` takes `RebaseSettingsInput` (`From<&ppo_settings::types::SettingsSchema>`),
  manual clips as the setting's JSON objects, and answers `ppo_settings::types::SettingUpdate`s;
  `try_rebase_settings` is the same with the original's TypeError for a clip that is `null` or has
  no text `path`.
- `local_installation`: `LocalDolphinInstallation::new(launch_type, executable, data_folder,
  user_template, portable).with_default_root_slp_path(..)`; implements
  `ppo_dolphin_base::types::DolphinInstallation`; the TypeScript getters are methods
  (`user_folder()`, `sys_folder()`, `netplay_launcher_dol()`, `sd_card_image()`);
  `ensure_user_folder(Option<SeedProgress>)` (an `Arc<dyn Fn(u64, u64)>`); the seeds in flight are
  one map per process, as the module's `seeds`; `dolphin_version_of(out)` is what
  `getDolphinVersion` makes of `--version`.
- The installers: `install_dolphin_on_windows/linux/mac(Install...{ .. })`; `log: None` is
  `console.log` (stdout). `linux` takes the installation as `&dyn DolphinInstallation`.

## Needs from others

- The Dolphin manager (ppo-dolphin): `LocalDolphinInstallation.with_default_root_slp_path` with
  settings/default_settings.ts `rootSlpPath` (config.ts `getOnlineSettings` reads it itself in the
  original; `ppo_dolphin_base::config::get_online_settings` takes it as a parameter).
- (Done) deletes with Node's (libuv 1.46) semantics: `fsx`'s rm, rm_force, rm_rf, rmdir, unlink,
  rename and copy_file are ppo-common's `node_fs::rm`, `rmdir_path`, `unlink_path`, `rename` and
  `copy_file`, and `move_aside`'s and `remove_game_files`' removeTree is
  `remove_tree::remove_tree_node`. Rust's `remove_file` freed a held file's name at once, where
  Node's leaves it taken until the other handle closes (the case `bundled_dolphin`'s `move_aside`
  was written for); its rename replaced a held or read-only file, where MoveFileExW fails with
  EPERM. The blob store's renameSync (`store_blob_blocking`) is `node_fs::rename_sync`. The test
  `says_another_program_has_dolphin_open_when_an_old_file_cannot_be_moved_or_deleted` deletes
  with `node_fs::unlink_sync` (its own copy, `unlink_like_node`, removed). `delete_errors.json`
  (`tests/golden/delete_errors.golden.ts`): clearProjectPlusRemoved with removed.json read-only
  and held each way, installDolphinOnWindows with a file in Sys held each way (the answer or
  `String(err)` and code, the folder while held and after); with Rust's delete the held-for-delete
  case failed.
- The Dolphin manager (ppo-dolphin), `rebase_paths`: `main_folder::try_rebase_settings` instead of
  `rebase_settings`, its error handled as the original's `_rebasePaths` throw (see Deviations).
- The brawlback package, `brawlback/inflate64.ts` (`createInflate64()`): its port, to stand in for
  the `deflate64` crate in `remote_zip::Unpacker::Deflate64` (see Deviations).

## Looks wrong in the original

- `windows.ts`, `linux.ts`, `macos.ts`, `extract_dmg.ts`: nothing calls them
  (`LocalDolphinInstallation.downloadAndInstall` throws "not available yet"). Ported anyway.
- `macos.ts`: a copy out of the DMG that fails is only logged, and the install then reports
  success with no Dolphin.app.
- node-stream-zip 1.15's `extract`: when the entry's stream fails before the file is open, it
  calls `fs.close(fd, ...)` with the archive's `fd` variable of another scope (the file's handle
  stays open). The port closes the file.
- `local_installation.ts` `getDolphinVersion`: a semver anywhere in the output wins over the first
  line, so a version line like "Dolphin 5.0-12345 (built 1.2.3)" answers "1.2.3".

- `remote_zip.ts` `extractEntry`, a deflate or Deflate64 entry whose packed stream ends before its
  last block: the unpacker's error comes after the packed bytes were all handed over, when nothing
  listens for it any more, the file's stream never finishes and `extractRemoteEntries` never
  returns (the `.part` file stays, open). Seen with the golden script (step "damaged: a packed
  stream that ends early": no answer in 3 s). The port returns the error `extractLargeEntry` gives
  for the same stream (`unexpected end of file`, code `Z_BUF_ERROR`) and removes the `.part` file.

- `pplus_versions.ts`: `plan` reads both manifests at once (`Promise.all`); with no index cached,
  each fetches the index and both write `index.json` through the same temporary name
  (`index.json.<pid>.<Date.now()>.tmp`), so when both answers come in the same millisecond one
  rename fails with ENOENT and is logged ("Project+ versions index: ENOENT ... using the one on
  disk"); seen with the golden script. Likewise a plan that fails on one manifest leaves the other's
  fetch going, and the next plans fetch it again and race to write it. Harmless (the file is
  written once) but logged; the port has the same races.

## Deviations

Each with what someone outside could tell.

- (Removed in package 27: `download`'s `on_progress` and `DownloadRequest::on_progress` get the
  original's `totalBytes` as a JavaScript number (`ppo_common::download::DownloadProgress::total`;
  0 without a `content-length`, as `Number(get("content-length") ?? 0)`), and `PPlusProgress::total`
  is an `f64` with the download's `totalBytes || release.size`. `small_files` has a download with no
  length that ends at the close.)
- `execute_command`: a child that could not be waited for is an error with Node's text of the
  system's failure; Node has no such case (its `close` event always comes). Only a failing
  operating system shows it.
- `sd_card`: a `manifest.json` in the card's folder that someone edited so that its
  `plugin.sdPath` or a `files` entry's `sdPath` is not a text makes the in-place patch fail with a
  TypeError's text of this port's wording; the copy is then made again, as in the original. Only
  the log line's text differs.
- `sd_card_in_place`: `read_in_place_state` answers `None` for a hand-edited `state.json` whose
  entries are not `{ sdPath, sha256 }` and `{ sdPath, file }` (the original hands such a record
  out as it is, and its callers then fail on it); the record itself is kept and rewritten as the
  file has it. A `files.json` entry without a text `sdPath` makes the online files be made again
  (the original returns it). Only hand-edited files show it.
- (Removed in package 27: `fetch::NodeFetch` and `download` go through `ppo_common::node_fetch`, ppo-http's
  undici, so every request leaves as Node's fetch writes it, header names' case and order included, and the
  answer's `url` is the address after redirects, so a release zip's ranges go straight to the signed
  address as in the original. `small_files`, `pplus_release` and `pplus_versions` compare each request's
  lines exactly. ppo-http's own deviations remain: rustls' TLS ClientHello and error texts.)
- Deflate64 (zip method 9) is unpacked by the `deflate64` crate, not by a port of
  `brawlback/inflate64.ts`: a damaged stream's error is "The packed data is damaged." where the
  original adds which part in brackets ("(a stored block's length)", ...). Only a damaged
  Deflate64 entry in a Brawlback archive shows it, in the error text.
- `stream_zip` stands in for node-stream-zip (written from its source, for the calls
  `pplus_release.ts` makes of it); it was not run beside node-stream-zip on odd archives (zip64,
  comments, encrypted or damaged entries). Nobody outside can tell for the release zips: they are
  checked against their SHA-256 before they are opened.
- A cancelled request or download ends with `InstallError` of kind `Abort` and the text "This
  operation was aborted"; the DOMException's number is not carried. The texts and names shown are
  the same.
- `pplus_versions`: a manifest's `size` that is an array or an object counts as NaN (the
  original's `Math.max` turns `[]` into 0 and `["5"]` into 5), and `1e999` is NaN here, Infinity
  in the original; `null`, booleans and texts are turned into numbers as JavaScript does. Only a
  hosted manifest that tools/pplus_packs did not write shows it, in the sizes and progress. A
  `kept.json` whose keys look like array indexes keeps them in the file's order when it is
  written again (V8 puts such keys first); release names never look like that.
- `bundled_dolphin`: a `dolphin.json` whose `files` or `size` is not a number counts as without
  it (the original computes with the value as JavaScript does: `"5"` counts, in texts as "5").
  Only a hand-edited manifest shows it, in the progress totals and the log lines' numbers.
- `main_folder`: `rebase_settings` leaves a manual clip that is `null` or has no text `path` as
  it is; the original's `rebaseSettings` throws a TypeError, as `try_rebase_settings` does
  (`install_trees.json` checks it). Until the Dolphin manager calls `try_rebase_settings` (Needs
  from others), a hand-edited settings file with such a clip shows it: moving the main folder
  rebases the other settings where the original's move failed with the TypeError.
- `local_installation`: a seed's progress listener cannot throw (the original's throw would stop
  the copy); the listeners are the launcher's own, so nothing outside shows it. A Dolphin.ini
  that cannot be saved fails with the original's text (`IniFile::save` answers Node's error of
  the call that failed: ppo-dolphin-base's `save_errors.json`); when the failed call is the
  `mkdir` of the Config folder the error object has no `path` or `syscall` field (its text,
  which names them, is the same). `import_config`'s copy refuses what Node 20's fs.cp refuses, with its texts
  (`install_trees.json`), except sockets and FIFOs on macOS and Linux, which are copied as files
  (Node refuses them); Windows has none.
- `move_game_files` and `bundled_dolphin`: a link's `lstat` size is 0 on Windows (libuv gives the
  target's length); only links' existence is used, so nothing outside shows it. A link without a
  type made on Windows from an absolute target keeps it as written, where Node writes it with
  `\\?\` in front: a program reading the raw reparse data sees the difference; `readlink`
  (libuv's, Explorer) gives the same target. A relative target gets backslashes, as Node's.
- The FAT work of a card (the writer and the reader are synchronous in `ppo-brawl-assets`) runs on
  a blocking thread per step; `stream_zip::extract_all` writes each file with one synchronous
  handle. Nothing outside shows either.

## Never run

- `disk_space::statfs_free` for unix (`libc::statfs`): written from libuv's source, not compiled here.
- `extract_dmg::exec` (macOS: `/bin/sh -c hdiutil ...`), `mount_dmg`, `unmount_dmg`, `extract_dmg`,
  `macos::install_dolphin_on_mac` and `chown_to_user`: never compiled for macOS, never run.
- `linux::install_dolphin_on_linux`: compiled here, never run; `fsx::chmod_mode`,
  `fsx::chmod_like` and `utimes_like` on unix and `make_link` for unix: never compiled.
