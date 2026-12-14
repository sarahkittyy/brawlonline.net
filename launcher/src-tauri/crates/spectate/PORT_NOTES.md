# ppo-spectate: port notes

`launcher/src/spectate` in Rust. Status and open points; kept current with the code.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `live_game_file.ts` | `src/live_game_file.rs` | 3 / 3 ("LiveGameFile" of spectate_client.test.ts) | `files.json`: 24 runs of 191 steps (create, append, end, close), after each the file's bytes on disk, its size, whether it is ended and the error; 512 chunks read by `frmsLastFrame` (whole, cut at every length, wrong lengths and flags, 400 damaged) |
| `spectate_client.ts` `pickAutoPlay`, `startPlace` | `src/spectate_client.rs` | 3 / 3 ("choosing what to watch") | `pick.json`: 318 lists (120 made from a seed, 198 damaged ones with the TypeError the original throws), 41 entries for `startPlace` |
| `types.ts` | `src/types.rs` | - | `pick.json`: 4 of `liveGameOf` |

`src/js.rs` is not a file of the TypeScript: Node's and V8's own behaviour the module leans on. `js.json`: 45
`path.join`s (Windows and POSIX), 326 `Buffer.from(text, "base64")`, 12 `encodeURIComponent`, 9 `toString(36)`, 8
range errors of `writeUInt32LE`, 304 sorts (300 with a comparator that is not consistent, on fewer than 64 items).

## Left

- `spectator_chat.ts`, the rest of `spectate_client.ts`, `ipc.ts`, `setup.ts`.
