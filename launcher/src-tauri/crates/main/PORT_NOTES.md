# ppo-main: port notes

The main module's services (`launcher/src/main`), apart from what the app itself has (the window,
the app's life) and what `ppo-platform` has. Work in progress: see "What is left".

## What is ported

| TypeScript | Rust | Tests ported / total | Golden cases and other checks |
| --- | --- | --- | --- |
| `main/verify_iso.ts` | `verify_iso.rs` | 11 / 11 (2 of them only run with a real disc image, as in the original) | `verify_iso.json`: 68 headers described, 7 MD5s, 10 game data judged, 18 files each checked 7 ways (no DolphinTool, 4 answers of it, 2 failures) with their progress reports, 2 missing files, 33 cache files each read for 2 images in 2 ways (the answer and the cache file as it is left) |
| `main/check_iso.ts` | `check_iso.rs` | no test file | 1 test: two callers share one check, the progress events, the cache file's place, the four log lines |
| (Node's `fs.Stats`) | `node_stat.rs` | - | `mtimeMs` and `mtime` of 10 files compared with the launcher's Node (skipped where Electron is not installed) |

## What is left

Everything else of the package: network diagnostics, the logs archive, the watchers, the updater,
`setup`.
