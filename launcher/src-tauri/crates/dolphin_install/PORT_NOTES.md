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
| `paths.ts` | `src/paths.rs` | 11 / 11 | none yet |
| `disk_space.ts` | `src/disk_space.rs` | 7 / 7 (two of them are `common/disk_space.ts`'s) | none yet |
| `download.ts` | `src/download.rs` | no test file | none yet |
| `execute_command.ts` | `src/execute_command.rs` | no test file | none yet |
| `fetch_latest_version.ts` | `src/fetch_latest_version.rs` | no test file | none |
| `brawl_save.ts` | `src/brawl_save.rs` | 16 / 16 | none yet |
| `pplus_builds.ts` (+ `pplus_build_fingerprints.json`, read from `src/`) | `src/pplus_builds.rs` | 13 / 13 (the 3 of `setAsideProjectPlusCard` are in `tests/ported/pplus_release.rs`, with the file the functions are in) | none yet |
| `pplus_card_update.ts` (+ `pplus_card_updates.json`, read from `src/`) | `src/pplus_card_update.rs` | 6 / 6 | none yet |
| `sd_card.ts` | `src/sd_card.rs` | 26 / 26 | none yet |
| `sd_card_in_place.ts` | `src/sd_card_in_place.rs` | 9 / 9 | none yet |
| `brawlback/remote_zip.ts` | `src/remote_zip.rs` | 7 / 7 | `remote_zip.json.gz`: 26 steps (see below) |
| (the `fetch` the files are given; `brawlback/local_fetch.ts`) | `src/fetch.rs` | with remote_zip's | with remote_zip's |
| `pplus_release.ts` | `src/pplus_release.rs` | 27 / 27 (against a local server on 127.0.0.1, `tests/ported/http.rs`) | none yet |
| (node-stream-zip, as `pplus_release.ts` uses it) | `src/stream_zip.rs` | with pplus_release's | none yet |
| `pplus_boot_files.ts` | `src/pplus_boot_files.rs` | 4 / 4 (local server, as pplus_release's) | none yet |
| `pplus_versions.ts` | `src/pplus_versions.rs` | 9 / 9 (with `replayPPlusRelease` of `common/pplus_releases.ts`, tested here as in the original) | none yet |

`remote_zip.json.gz` (from `tests/golden/remote_zip.golden.ts`, which reads archives through
`brawlback/local_fetch.ts`, no network): one archive of 7 entries (deflate, stored, empty, Deflate64,
a method that is not read) listed and extracted 4 ways, one entry taken the large way 10 ways (from
nothing, continued, all there, too much there, stored, Deflate64, bytes that do not unpack, a method
not read, cancelled, empty), 5 damaged archives each read both ways, 4 files that are no archive,
and a cancelled extraction. Compared for each: the `Range` of every request in order, every
progress call's numbers, the files left with their SHA-256, and the error's class, text and code.

## What is left

Steps 5 and 6, and golden files for everything but `remote_zip`.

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
- `execute_command(command, args, env)`: `env` is the child's whole environment as pairs, or `None`.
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

## Needs from others

- `ppo-common`, `download::FetchResponse`: the address the answer came from (`response.url` in
  `openRemoteZip`: `const resolved = firstResponse.url || url`, "A release download redirects to a
  signed address: the next requests go straight there"). `fetch::NodeFetch` here is
  `ppo_common::node_fetch::NodeFetch` and has to answer `url: ""` until then (one line in
  `fetch.rs`, marked NEEDS), see Deviations.
- The brawlback package, `brawlback/inflate64.ts` (`createInflate64()`): its port, to stand in for
  the `deflate64` crate in `remote_zip::Unpacker::Deflate64` (see Deviations).

## Looks wrong in the original

- `remote_zip.ts` `extractEntry`, a deflate or Deflate64 entry whose packed stream ends before its
  last block: the unpacker's error comes after the packed bytes were all handed over, when nothing
  listens for it any more, the file's stream never finishes and `extractRemoteEntries` never
  returns (the `.part` file stays, open). Seen with the golden script (step "damaged: a packed
  stream that ends early": no answer in 3 s). The port returns the error `extractLargeEntry` gives
  for the same stream (`unexpected end of file`, code `Z_BUF_ERROR`) and removes the `.part` file.

## Deviations

- `download`: `on_progress`'s total is 0 where the original has NaN (a `content-length` that is not
  a number): `ppo_common::download`'s own deviation.
- `execute_command`: a child that could not be waited for is an error with Node's text of the
  system's failure; Node has no such case (its `close` event always comes).
- `sd_card`: two files are one when the system says so (`same_file`: volume and file index, or
  device and inode); the original also wants a non-zero inode. A manifest that someone edited so
  that its `plugin.sdPath` or a `files` entry's `sdPath` is not a text makes the in-place patch
  fail with a TypeError's text of this port's wording (the copy is then made again, as in the
  original, and the log line names the failure).
- `sd_card_in_place`: `read_in_place_state` answers `None` for a `state.json` whose entries are not
  `{ sdPath, sha256 }` and `{ sdPath, file }` (the original hands such a record out as it is); the
  record itself is kept and rewritten as the file has it, unknown keys included. A `files.json`
  entry without a text `sdPath` makes the online files be made again (the original returns it).
- `fetch::NodeFetch` does not know the address a redirected answer came from (Needs from others):
  the ranges of a release zip are each asked at the release's own address and redirected again,
  where the original asks the signed address directly after the first (GitHub: one more request to
  github.com per range). The requests themselves, their headers and their order are the same.
- Deflate64 (zip method 9) is unpacked by the `deflate64` crate, not by a port of
  `brawlback/inflate64.ts`: a damaged stream's error is "The packed data is damaged." where the
  original adds which part in brackets ("(a stored block's length)", ...); a stream that ends early
  has the original's text. The unpacked pieces handed on (the `unpack` progress calls of
  `extract_large_entry`) are one per piece read, as the original's; they were compared for stored
  blocks only (the golden file's Deflate64 entry).
- `pplus_release`: `read_marker` gives a marker's `version`, `sha256` and `installedAt` as texts,
  "" for one the file lacks or has as something else (the original hands out the parsed JSON as it
  is). A `pplus.json` that is JSON but no object (a number, a text) counts as a marker without a
  version, as in the original, where `marker.version` of it is undefined.
- `stream_zip` stands in for node-stream-zip (written from its source, for the calls
  `pplus_release.ts` makes of it): the same entries, checks and error texts for the archives of the
  ported tests; it was not yet run beside node-stream-zip on odd archives (zip64, comments,
  encrypted or damaged entries).
- A cancelled request or download ends with `InstallError` of kind `Abort` and the text "This
  operation was aborted" (the DOMException's name and number are not carried).
- The FAT work of a card (the writer and the reader are synchronous in `ppo-brawl-assets`) runs on
  a blocking thread per step; nothing an outsider sees depends on it.

- `pplus_versions`: a manifest's `size` that is an array or an object counts as NaN (the
  original's `Math.max` turns `[]` into 0 and `["5"]` into 5); `null`, booleans and texts are
  turned into numbers as JavaScript does. A `kept.json` whose keys look like array indexes keeps
  them in the file's order when it is written again (V8 puts such keys first); releases never are.
  A manifest `size` of `1e999` is NaN here, Infinity in the original.

## Never run

- `disk_space::statfs_free` for unix (`libc::statfs`): written from libuv's source, not compiled here.
