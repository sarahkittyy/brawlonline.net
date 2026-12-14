# ppo-common: `src/common` and `src/utils`

One Rust module per TypeScript file, with the file's name: `ppo_common::<file>::<name>`
(`common/test_mode.ts` `readTestMode` is `ppo_common::test_mode::read_test_mode`). `src/utils` files are
modules of the same crate (`ppo_common::copy_file`). `ppo_common::js` is not a TypeScript file: it
holds JavaScript's string and number behaviour that the ports share (UTF-16 `length`/`slice`, `trim`,
default sort order, `String(n)`, `toFixed`, `Math.round`, `setTimeout`'s delay).

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| (JavaScript itself) | `js.rs` | - | `js.json`: 455 numbers as text, 2275 `toFixed`, 455 `Math.round`, 31 strings (length, trim, case, JSON, slice, sort) |
| `common/types.ts` | `types.rs` | no test file | - |
| `common/product.ts` | `product.rs` | 7 / 7 | - |
| `common/constants.ts` | `constants.rs` | no test file | - |
| `common/test_mode.ts` | `test_mode.rs` | 4 / 4 | `test_mode.json`: 178 |
| `common/launcher_update.ts` | `launcher_update.rs` | 4 / 4 | - |
| `common/preconditions.ts` | `preconditions.rs` | no test file | - |
| `common/delay.ts` | `delay.rs` | no test file | - |
| `common/chunk.ts` | `chunk.rs` | no test file | - |
| `common/clip_resolution.ts` | `clip_resolution.rs` | no test file | - |
| `common/interface_zoom.ts` | `interface_zoom.rs` | no test file | - |
| `utils/is_subdirectory.ts` | `is_subdirectory.rs` (+ `node_path.rs`: Node's `path.relative`/`resolve`/`isAbsolute`, win32 and posix) | no test file | `is_subdirectory.json`: 3182 pairs, each with win32 and posix `resolve`, `relative`, `isAbsolute`, `isSubdirectory` |
| `utils/file_exists.ts` | `file_exists.rs` | no test file | - |

How TypeScript shapes became Rust ones:

- A function with a default argument has two forms where both are used: `get_launcher_update_mode(platform)`
  and `get_launcher_update_mode_with(platform, mac_self_update)`.
- A constant that is computed (`PRODUCT_SLUG`, `defaultServiceUrls`, `appVersion`, `INACTIVE_TEST_MODE`)
  is a `const` where Rust can write it (with a test that it is what the TypeScript computes) and
  otherwise a function of the same name (`default_service_urls()`, `app_version()`, `inactive_test_mode()`).
- `process.env` is passed as a lookup: `read_test_mode(&test_mode::process_env, packaged)`.
- A thrown `Error` is a `Result` whose error type has the original message and converts to
  `ppo_ipc::IpcError` (`PreconditionError`, `TestModeError`).
- `is_subdirectory(parent, dir)` is the system's own (`path` in Node); `is_subdirectory_win32` and
  `is_subdirectory_posix` take the current folder as a parameter (tests, and paths of another system).
  `node_path::{relative, resolve, is_absolute}` are there for other ports that need Node's answers.
- `appVersion` reads `release/app/package.json` with `include_str!` at build time (no copy).

## Differences

- `test_mode`: `PPO_PPLUS_RELEASE`'s `size` is kept as an `f64` (JavaScript's number) and written
  to JSON as an integer. A size JSON.parse reads as `Infinity` (`1e999`) is an error in
  serde_json, so the whole value is rejected with the same message the original gives for a bad one;
  the original would reject it too (`Number.isInteger(Infinity)` is false).

## Building while other crates are being made

`cargo test -p ppo-common` in the shared workspace fails whenever another crate's folder exists
without a complete manifest (`members = ["crates/*"]`). These tests were also run in a scratch
workspace with only `common`, `ipc` and `core` as members (junctions to the real folders).

## Needs from others

Nothing yet.

## Looks wrong in the original

Nothing yet.
