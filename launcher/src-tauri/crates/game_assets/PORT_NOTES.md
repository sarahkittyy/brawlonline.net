# ppo-game-assets: port notes

`launcher/src/game_assets` in Rust. Status and open points; kept current with the code.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `game_assets_manager.ts` | `src/game_assets_manager.rs` | 3 / 3 (game_assets.test.ts) | none yet |
| `protocol.ts` | `src/protocol.rs`, `src/net_fetch.rs` | 2 / 2 (game_assets.test.ts) | `protocol.json` (Electron 34.5.8 on Windows, the real handler over a made-up cache folder of 287 files): 610 addresses asked from a page of the scheme and from the main process, 1223 answers compared (status, status text, every header, the body's length and SHA-256) and 8 that never reached the handler; 11 files whose whole path is 254 to 264 characters; 1982 `resolveSchemePath` cases over 10 ways of naming the folder (file, null, `URIError`, `TypeError`), 4 of them skipped where the test's folders are on other drives than the script's |
| `extractor.ts` | `src/extractor.rs` | - (no test of its own) | none yet |
| `game_stage_icons.ts` | `src/game_stage_icons.rs` | - (no test of its own) | none yet |
| `ipc.ts` | `src/ipc.rs` | - | none yet |
| `setup.ts` | `src/setup.rs` | - | none yet |
| `types.ts` | `src/types.rs` | - | - |
| `api.ts` | not ported: the page's half | - | - |

`src/net_fetch.rs` is not a file of the TypeScript: what Electron's `net.fetch` of a file answers (Chromium's loader
of file addresses, its type lists and its sniffer). `src/js.rs` is not one either: `JSON.parse` with JavaScript's key
order, truthiness, `fs.stat`'s numbers, Node's error texts.

## Left

- The golden file of the service over made-up sources (the cache folder, the states, the endpoints and events) and
  its Rust test.
- The notes below.
