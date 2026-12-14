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

## What is left

Everything from step 3 of the plan on, and golden files for steps 1 and 2.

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

## Needs from others

Nothing yet.

## Looks wrong in the original

Nothing yet.

## Deviations

- `download`: `on_progress`'s total is 0 where the original has NaN (a `content-length` that is not
  a number): `ppo_common::download`'s own deviation.
- `execute_command`: a child that could not be waited for is an error with Node's text of the
  system's failure; Node has no such case (its `close` event always comes).

## Never run

- `disk_space::statfs_free` for unix (`libc::statfs`): written from libuv's source, not compiled here.
