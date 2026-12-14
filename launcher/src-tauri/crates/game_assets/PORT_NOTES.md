# ppo-game-assets: port notes

`launcher/src/game_assets` in Rust. Status and open points; kept current with the code.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `game_assets_manager.ts` | `src/game_assets_manager.rs` | 3 / 3 (game_assets.test.ts) | none yet |
| `protocol.ts` | `src/protocol.rs`, `src/net_fetch.rs` | 2 / 2 (game_assets.test.ts) | none yet |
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

- The golden files and the Rust tests that replay them: the protocol's answers (`tests/golden/protocol.golden.js`
  is written and was run, its Rust test is not), the service over made-up sources, the endpoints and events.
- The notes below.
