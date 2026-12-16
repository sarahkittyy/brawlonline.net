# ppo-dolphin-install

Installing what the game runs on: the bundled Dolphin (`bundled_dolphin`), Project+'s files from
its official release (`pplus_release`, `pplus_boot_files`), older Project+ releases for replays
(`pplus_versions`), the card's release and its update (`pplus_builds`, `pplus_card_update`), the
Brawl save (`brawl_save`), SD card images with the plugin (`sd_card`, `sd_card_in_place`), the game
files' and the main folder's moves (`move_game_files`, `main_folder`), the paths of it all
(`paths`), and zips read from a web server by ranges (`remote_zip`) or from this computer
(`stream_zip`). `windows`, `linux`, `macos` and `extract_dmg` install a downloaded Dolphin, which
the launcher does not offer today (`LocalDolphinInstallation::download_and_install` refuses):
nothing calls them.

`data/` has the fingerprints of P+'s releases (`pplus_build_fingerprints.json`, made from the
cards of every release of P+'s GitHub repository; make it again with each new release) and the
card update from v3.2.0 to v3.2.1.

## Conventions

- Every function returns `InstallResult<T>`. `InstallError` has the error's `message`, its kind
  (`DiskSpace`, `SdCard`, `SdCardInUse`, `GameFilesMove`, `MainFolder`, `PPlusVersion(code)`, ...)
  and Node's `code` and `path` for a file system failure. It converts to `IpcError` (with `name`
  "DiskSpaceError" for a disk space error) and to `DolphinError`. A cancel is kind `Abort`, "This
  operation was aborted".
- Paths are texts, joined by Node's rules (`ppo_dolphin_base::node_path`). File system calls fail
  with Node's errors (fsx.rs), which log lines and `code` branches read; deletes, renames and copies
  are libuv's (ppo-common's `node_fs`, `remove_tree`): a file another program holds open shared
  for delete keeps its name until it is closed, and a rename onto a held or read-only file fails
  with EPERM. `bundled_dolphin`'s move aside and the "another program has Dolphin open" error are
  written for that.
- Byte counts of disk space are `f64`; sizes and offsets of zips are `u64`. `ByteProgress` is
  `FnMut(done, total) -> InstallResult<()>`: an `Err` stops the copy and is what the call returns.
- Options are structs with `::new(required...)` and the rest by struct update
  (`SdInstallOptions { in_use: true, ..SdInstallOptions::new(source_image, output_dir, &plugin) }`).
  `log` callbacks are `Option<&(dyn Fn(String) + Send + Sync)>`; the installers' `log: None` is
  stdout.
- Answers that the page or the log shows as a text are enums with `as_str()`.
- `fetch`: `Option<&dyn fetch::Fetch>`, `None` being `fetch::NodeFetch` (ppo-http's undici: every
  request leaves as Node's fetch writes it, header names' case and order included, and a release
  zip's ranges go to the address after redirects). `fetch::WithLocalFiles` answers `file:`
  addresses as a web server would, byte ranges included (staging and tests).
- `clock` is this crate's `Date.now()` (backup folder names, markers, manifests, FAT entry times);
  tests fix it.
- JSON files are read with `ppo_settings::js_json` (V8's parse and its SyntaxError texts, which
  reach log lines).
- `execute_command(command, args, env)` starts the program with `ppo_common::node_spawn` as Node's
  `spawn(command, args, { env })` does (libuv's command line, environment block, pipes and start-up
  flags; a batch file is refused with `spawn EINVAL`). `env` is the child's whole environment, or
  `None`.
- `local_installation`: the Dolphin manager gives the default settings' `rootSlpPath`
  (`with_default_root_slp_path`), read for a Dolphin.ini without `ReplayDir`. The seeds of User
  folders in flight are one map per process.
- `main_folder`: the Dolphin manager calls `try_rebase_settings`, which fails with JavaScript's
  TypeError for a manual clip that is `null` or has no text `path`; `rebase_settings` leaves such a
  clip as it is.
- `pplus_versions`: a clone of `PPlusVersions` is the same object (its lock and index cache are
  shared).

## Decided behaviours

- `dolphin_version_of`: a semver anywhere in `--version`'s output wins over the first line, so
  "Dolphin 5.0-12345 (built 1.2.3)" answers "1.2.3".
- `macos`: a copy out of the DMG that fails is only logged, and the install then reports success
  with no Dolphin.app.
- `remote_zip`: a deflate or Deflate64 entry whose packed stream ends before its last block fails
  with `unexpected end of file` (code `Z_BUF_ERROR`) and its `.part` file is removed. A damaged
  Deflate64 stream's error is "The packed data is damaged.".
- `stream_zip` reads what the release zips need (they are checked against their SHA-256 before
  they are opened); zip64, comments and encrypted entries were not tried. When an entry's stream
  fails before its file is open, the file is closed.
- `pplus_versions`: `plan` reads both manifests at once; with no index cached, both fetch it and
  write `index.json` through the same temporary name, so when both answers come in the same
  millisecond one rename fails with ENOENT and is logged ("using the one on disk"). Harmless (the
  file is written once). A manifest's `size` that is an array or an object counts as NaN, `1e999`
  as NaN; `null`, booleans and texts are numbers as JavaScript makes them. A `kept.json` whose keys
  look like array indexes keeps them in the file's order.
- `bundled_dolphin`: a `dolphin.json` whose `files` or `size` is not a number counts as without it.
- `sd_card`: a hand-edited `manifest.json` whose `plugin.sdPath` or a `files` entry's `sdPath` is
  not a text makes the in-place patch fail, and the copy is made again.
- `sd_card_in_place`: `read_in_place_state` answers `None` for a hand-edited `state.json` whose
  entries are not `{ sdPath, sha256 }` and `{ sdPath, file }` (the record is kept and rewritten as
  the file has it); a `files.json` entry without a text `sdPath` makes the online files be made
  again.
- `local_installation`: a seed's progress listener cannot stop the copy. A Dolphin.ini that cannot
  be saved fails with Node's error of the call that failed. `import_config`'s copy refuses what
  Node 20's `fs.cp` refuses, with its texts, except sockets and FIFOs on macOS and Linux, which are
  copied as files.
- `move_game_files` and `bundled_dolphin`: a link's `lstat` size is 0 on Windows (only links'
  existence is used). A link without a type made on Windows from an absolute target keeps the
  target as written; a relative target gets backslashes.
- `execute_command`: a child that could not be waited for is an error with Node's text of the
  system's failure.
- The FAT work of a card (`ppo-brawl-assets`' synchronous reader and writer) runs on a blocking
  thread per step.

## Tests

`tests/cases` has the cases of each module; `tests/golden` holds the modules to recorded runs
(each `.json` or `.json.gz` beside its `.rs`), most with the clock fixed, compared for each step:
the answer or the error's kind, text and code, log lines, progress calls, requests (request line,
`Range`, headers) and every file left by SHA-256.

- `paths.json`: the paths for 1,344 contexts (platforms, variables unset, empty, padded, non-ASCII
  or relative, development or packaged, repository roots, netplay and resource folders).
- `small_files.json`: Dolphin downloads against a raw server on 127.0.0.1, `execute_command`
  (quoting, output, exit codes, environments, a program not found), the update channel.
- `brawl_save.json`: `ensure_brawl_save` from 9 starting saves by 5 template lists by 3 option sets,
  backups, and the save checks.
- `pplus_cards.json`: a made-up card update on cards of every state, `card_release`, the builds
  against made-up and real fingerprints, `compareVersions` over 196 pairs.
- `sd_cards.json`: six cards (FAT32 with odd entries, a nearly full partitioned card, FAT16, bytes
  that are no card), the plugin's install 34 ways, the in-place card 18 ways, and the helpers.
- `remote_zip.json.gz`: an archive of every method listed and extracted, one entry the large way 10
  ways, damaged archives, files that are no archive, cancels.
- `pplus_release.json.gz`: Project+'s install against a stand-in server (fresh, resumed, broken
  off, damaged, a card in the way, no room, ...) and the release's helpers. On Windows the server
  is behind a named pipe reached by Node's fetch with undici's `socketPath` (the URL's port fixed
  at 24101), each piece written once the client has read the one before: loopback connections of a
  busy PC can stall. Elsewhere it is on 127.0.0.1.
- `pplus_versions.json`: the index, manifests, plans, downloads four at a time (blobs answered
  600 ms apart so the progress is the same each run), playback cards, kept files and states; the
  index is fetched before the first plan so the two-fetch race above does not show.
- `install_trees.json` (Windows): the bundled Dolphin 15 ways and 17 hand-edited manifests, the
  game files' moves, the main folder and settings rebases, a User folder's seed, `import_config`
  10 ways; trees compared with kinds, sizes, hashes and link targets.
- `delete_errors.json` (Windows): files held open each way during a removal and an install.
- `spawn.json` (Windows, with `tests/spawn.rs`): what a stand-in program put where Dolphin would be
  (`ppo-dolphin-install-probe`, ppo-common's node_probe) saw of 5 calls: environments, arguments
  to quote, failures.

Not run in the tests: `disk_space`'s `statfs_free` for unix, the DMG commands and
`install_dolphin_on_mac`, `install_dolphin_on_linux`, and the unix permission helpers.
