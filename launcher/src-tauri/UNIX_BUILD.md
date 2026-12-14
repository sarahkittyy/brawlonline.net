# The finished crates on macOS and Linux

What the port's finished crates do when built and tested off Windows. Run on 2026-12-14 from the
commits up to the one that added this file.

## How it was run

- **macOS**: Apple M4 Max, macOS 27.2 (arm64), Rust 1.98.1, native. Source copied with
  `git -c core.autocrlf=false archive HEAD launcher/src-tauri launcher/src launcher/package.json launcher/tsconfig.json`
  plus the files the tests read outside `src-tauri`: `launcher/electron-builder.json`,
  `launcher/release/app/package.json`, `server/config/games.json`, `.github/workflows/client.yml`.
  The copy's workspace `Cargo.toml` (never committed) has `members = ["crates/*"]` and excludes
  `app`, `crates/brawlback`, `crates/dolphin`, `crates/dolphin_mods`, `crates/http`.
  `cargo test --workspace --no-fail-fast`.
- **Linux**: Debian bookworm arm64 in Docker Desktop on the same Mac (`rust:1-bookworm`, Rust
  1.100.1), as user 1000 (not root: the permission tests mean something), the source in a volume,
  `cargo test --workspace --no-fail-fast`.
- **Node stand-in**: the launcher's `node_modules` is not installed there. Tests that compare with
  the launcher's Electron run as Node (`ELECTRON_RUN_AS_NODE`) find Node 22 at the Electron path
  instead (macOS: nvm's v22.21.1; Linux: `node:22-bookworm`'s v22.24.0); without it they return
  early and count as passed. `node` is on the PATH too (`dolphin_install`'s command tests spawn it).
- **Time zone**: `America/New_York` on both (the Mac's own; `TZ=` in Docker). The golden files were
  made on a PC in that zone, and some answers hold local time: `ppo-dolphin-base`'s
  `js::golden_date_parse` and `ppo-dolphin-install`'s FAT card bytes (pplus_cards, pplus_release)
  fail in UTC. That is a dependency on the machine, on Windows too; see "Next steps".

## The table

Compiles: whether `cargo test --no-run` built the crate's library and tests. Tests: the crate's
whole `cargo test`, after the fixes below. Windows-only: test functions that are `#[cfg(windows)]`
(new ones from this work in **bold**). Not compared: golden cases or steps the runner lets
through on that system because the expected answer is Windows' (each prints
`not compared on this system (Windows' answer): ...` with `--nocapture`).

| crate | macOS compiles | macOS tests | Linux compiles | Linux tests | Windows-only tests | not compared (macOS / Linux) |
|---|---|---|---|---|---|---|
| ppo-ipc | yes | 9 pass | yes | 9 pass | - | - |
| ppo-core | yes | 1 pass | yes | 1 pass | - | - |
| ppo-platform | yes | 82 pass | yes | 82 pass | **a_log_that_cannot_take_its_old_name_keeps_its_end**; reads_the_release_of_this_windows | - |
| ppo-common | yes | 181 pass | yes | 181 pass | the_table_is_libuvs, golden_node_error, a_file_held_by_another_program_is_ebusy_and_access_denied_is_eperm, a_held_file_fails_as_in_node, a_really_held_folder_is_copied, deletes_a_tree_once_a_held_file_is_let_go | download.json: 1 error message / 1 |
| ppo-database | yes | 93 pass, 1 ignored | yes | 93 pass, 1 ignored | - | - |
| ppo-settings | yes | 29 pass | yes | 29 pass | a_read_only_settings_file_refuses_the_save_as_node_says_it | - |
| ppo-social | yes | 84 pass | yes | 84 pass (after a test fix) | - (the tests' stand-in servers are named pipes on Windows, TCP elsewhere) | - |
| ppo-replays | yes | 97 pass | yes | 97 pass | **golden_rebase**; the_scans_and_the_tree_are_the_typescripts_on_the_same_folders, a_row_is_the_pages_file_result_as_the_typescript_maps_it, golden_folders | service.json 63 of 550, highlights 1, replay_format 1 / same |
| ppo-dolphin-base | yes | 204 pass | yes | 204 pass (after a fix) | - | - |
| ppo-brawl-assets | yes | 94 pass | yes | 94 pass | - | extract.json 13 + fat.json 1 = 14 / 19 (5 more: case rules) |
| ppo-main | yes | 141 pass | yes | 141 pass | **the_engine_does_what_electron_updater_did_in_electron**; tells_the_windows_installer_the_folder_it_runs_from_bug_report_359, nsis_install_commands | logs_archive.json: listing order only (files compared by name) |
| ppo-game-assets | yes | 12 pass | yes | 12 pass | an_errors_path_is_the_resolved_one, windows_is_asked_for_an_endings_type | - |
| ppo-accounts | yes | 36 pass | after a fix (secret-service needs a cipher feature) | 36 pass | - | - |
| ppo-spectate | yes | 30 pass | yes | 30 pass | - | - |
| ppo-emissary | yes | 98 pass | yes | 98 pass | **endpoints** (golden); switches_to_the_staged_version_once_current_json_is_no_longer_held_open_bug_report_540 | - |
| ppo-dolphin-install | yes | 184 pass | yes | 184 pass | install_trees_match_the_typescript, paths_match_the_typescript, says_another_program_has_dolphin_open_when_an_old_file_cannot_be_moved_or_deleted | 265 / 266 steps or results (brawl_save 139 of 142, sd_cards 73 of 104, pplus_release 19 of 45, pplus_versions 15 of 54, small_files 10 of 26, pplus_cards 7 / 6 of 65, remote_zip's results with paths; Linux: 2 sd_cards steps after a case-rule write) |
| ppo-dolphin-games | yes | 73 pass | yes | 73 pass | - | 56 checks of games.json, endpoints.json, cards.json / same |
| ppo-project-punch | yes | 14 pass | yes | 14 pass | - | 133 checks of the endpoints golden file / same |
| ppo-brawlback-inflate64 | yes | 7 pass | yes | 7 pass | - | - |

Totals: macOS 1469 passed, 0 failed, 1 ignored; Linux 1469 passed, 0 failed, 1 ignored. Every
crate compiled on macOS at the first try; on Linux all but `ppo-accounts`. Warnings left (all
existing before: unused imports in Windows-only tests of `ppo-dolphin-install`, `ppo-replays`,
`ppo-main`'s app_updater, and `ppo-database`'s unused `thiserror`).

Tests that pass without proving anything off Windows (they return early when a Windows program is
missing): `ppo-platform` and `ppo-accounts` `tests/electron_live.rs` (look for `electron.exe`),
`ppo-platform` `locale::the_locale_list_is_the_installed_electron_s` (Electron's locales folder).

## Fixes (commits)

Real differences from the TypeScript on macOS and Linux, fixed:

1. **fs.readdir order** (140ad3ae4 and each crate's commit). Node's `fs.readdir` on macOS and Linux
   is libuv's scandir, which sorts the names by their bytes (checked on the Mac: Node 22's
   `readdirSync` gives byte order, `opendirSync` the file system's). Rust's `read_dir` gives the
   file system's order, which on APFS and ext4 is neither. `ppo_common::node_fs::sort_as_readdir`
   (no-op on Windows) is now applied where the port reads a folder for an `fs.readdir` of the
   original: `ppo-main` logs_archive (proved by a new test against Node's readdirSync),
   `ppo-replays` streaming_folder_service and own_replay_folder, `ppo-dolphin-base`
   snapshot_makers, `ppo-emissary` emissary.rs / fetch.rs / launch.rs, `ppo-dolphin-install` fsx
   `readdir_types`, `ppo-dolphin-games` `dirs_in`. (`ppo-social` chat_history already sorted.)
   Not changed: listings whose order cannot show (sums of sizes, deletions of every entry,
   crash_log which sorts after), and `copy_dir` (Node's cp uses opendir).
2. **mp4_concat on Linux** (d669144be): a sample past a damaged piece's end was read by seeking
   there first; on Linux a seek past the file system's largest file fails with EINVAL, where
   libuv's pread answers 0 bytes and the original fails with "... ends inside a sample". Now a
   positional read (pread; `seek_read` on Windows).
3. **secret-service** (9e077985d): the Linux build did not compile: secret-service 6 refuses to
   build without `crypto-rust` or `crypto-openssl`. Built with `crypto-rust`. **Cargo.lock** gets
   hkdf and its RustCrypto pieces: the coordinator's to commit (cargo adds them on the next build).

Tests that assumed Windows, fixed without changing what they assert:

- Scratch paths built with a hard-coded backslash: `ppo-dolphin-games` (endpoints, games_local,
  golden cards/endpoints/games) and `ppo-project-punch` golden now use the system's separator.
- `ppo-platform` electron_log `the_log_is_where_every_scope_writes` split the file at every line
  end, and a line break inside a text is one on macOS and Linux.
- `ppo-social` history golden: the files it writes get times 1 ms apart (on Linux files written in
  one clock tick have the same time, and conversations are ordered by file time).
- `ppo-game-assets` `a_stamps_numbers_are_nodes` asked Node about `C:\Windows\System32`.

## Windows' answers (no proof yet for macOS and Linux)

Each of these is a place where the golden file was made by running the TypeScript on Windows, so
what the original does on macOS and Linux is not known from a run:

- Paths with Windows' separator (`<dir>\x`, `C:\x`) in answers and log lines: download.json,
  extract.json (DolphinTool calls), service.json, games.json / endpoints.json / cards.json of
  dolphin_games, project_punch's endpoints, every dolphin_install golden file, emissary endpoints.
- File system case rules: dolphin_install sd_cards' "patchImage: protected" names the card in
  capitals (Windows and macOS lower-case both sides as the original does; Linux does not, so the
  file is written and the next two steps' card differs); brawl_assets' source reads of
  `MENU2/A.PAC` (Linux only).
- A folder: Windows says its size is 0 (highlights "a folder": nothing read, "not a Brawl Online
  replay"; elsewhere EISDIR on the read), and libuv opens a folder for writing on Windows (fat.json
  "folder": EISDIR at the read; elsewhere at the open).
- `path.extname` of a name ending in a backslash (replay_format).
- The drive root (`D:` against `""`) in rebase.json's path lengths: `golden_rebase` is Windows-only.
- The disk space message: Windows names the drive, other systems "the disk of <folder>".
- A copy-on-write clone: APFS clones an SD card in one step (the original's `COPYFILE_FICLONE_FORCE`
  works there), Windows never can, so the golden files' chunked-copy progress is Windows'.
  The Linux Docker volume cannot clone either, so there it was compared and matched.
- Listing order (logs_archive.json) and one-byte line ends (electron_log's cropped log).
- Releases with Windows downloads only (emissary endpoints) and electron-updater's Windows updater
  (update_engine_live).

Golden files that would need a run of their script on macOS and on Linux to prove these:
`brawl_assets` extract, fat; `common` download; `dolphin_games` games, endpoints, cards;
`dolphin_install` brawl_save, pplus_cards, pplus_release, pplus_versions, sd_cards, small_files,
remote_zip, install_trees, paths; `emissary` endpoints (with releases that hold macOS and Linux
downloads); `main` logs_archive, update_engine_live (Electron on macOS/Linux); `platform`
electron_log; `project_punch` endpoints; `replays` service, highlights, rebase, replay_format,
folders/own_replay_folder, folder_services, list_units. They were not run: the launcher's
`node_modules` is not installed on the Mac.

## Next steps

1. Run the golden scripts above on the Mac (and in the Linux container) with the launcher's
   dependencies installed there, commit the files as `<name>.macos.json` / `<name>.linux.json`,
   and let the runners pick the file of the system they run on; then the "not compared" cases go.
2. The local-time dependency: tests that read the machine's zone (dolphin_base js date parse,
   dolphin_install FAT dates) should set it, as PORTING.md asks of the scripts, or any machine
   outside New York fails them.
3. Not built here at all: `app` (its macOS/Linux web view is an open decision), `ppo-brawlback`,
   `ppo-dolphin`, `ppo-dolphin-mods`, `ppo-http` (being edited by others). Their non-Windows code
   has still never been compiled.
4. Not tested anywhere: the macOS Keychain and Linux Secret Service reads of `ppo-accounts`
   (compiled only; a test would touch the login keychain), and the update engine's macOS install.

## Reproducing

On the Mac, `~/code/brawlonline.net/tauri-port/`: `src/` (the copy), `target/` (macOS build),
`linux.sh <cargo args>` (copies `src/` into the Docker volume `tauriport-src` and runs cargo in
`rust:1-bookworm` with the volumes `tauriport-cargo`, `tauriport-target`, `tauriport-node`).
macOS: `cd src/launcher/src-tauri && CARGO_TARGET_DIR=../../../target PATH=$HOME/.cargo/bin:$HOME/.nvm/versions/node/v22.21.1/bin:$PATH caffeinate -s -i cargo test --workspace --no-fail-fast`.
Linux: `caffeinate -s -i ./linux.sh test --workspace --no-fail-fast`.
