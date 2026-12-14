# ppo-spectate: port notes

`launcher/src/spectate` in Rust. Status and open points; kept current with the code.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `live_game_file.ts` | `src/live_game_file.rs` | 3 / 3 ("LiveGameFile" of spectate_client.test.ts) | `files.json`: 24 runs of 191 steps (create, append, end, close), after each the file's bytes on disk, its size, whether it is ended and the error; 512 chunks read by `frmsLastFrame` (whole, cut at every length, wrong lengths and flags, 400 damaged) |
| `spectate_client.ts` | `src/spectate_client.rs` | 12 / 12 (3 "choosing what to watch", 9 "SpectateClient" against an HTTP server on 127.0.0.1) | `pick.json`: 318 lists (120 made from a seed, 198 damaged ones with the TypeError the original throws), 41 entries for `startPlace` |
| `types.ts` | `src/types.rs` | - | `pick.json`: 4 of `liveGameOf` |
| `spectator_chat.ts` | `src/spectator_chat.rs` | 8 / 8 (spectator_chat.test.ts) | `chat.json`: one run of 101 steps (start, stop, end, refresh, flush, watch events, Dolphin's outboxes, answers of the server that are refused, empty, no JSON or none at all, a Dolphin that is not open, files that cannot be written, an ignore list that cannot be read or written, Disable Chat, no session): after each step the 59 files written as JSON text, the 10 Spectators lists, the 7 changes of the ignore list, the 44 requests (line, headers, body) and the log lines |

`src/js.rs` is not a file of the TypeScript: Node's and V8's own behaviour the module leans on. `js.json`: 45
`path.join`s (Windows and POSIX), 326 `Buffer.from(text, "base64")`, 12 `encodeURIComponent`, 9 `toString(36)`, 8
range errors of `writeUInt32LE`, 304 sorts (300 with a comparator that is not consistent, on fewer than 64 items).

`src/chain.rs` is not a file of the TypeScript either: a chain of promises (`queue = queue.then(job)`), which both the
watch's writes and the chat file's writes are.

The golden scripts that ask a server (`chat.golden.ts`) count their requests and end with an error when one did not
arrive: while other work fills this computer's loopback, Node's connections to 127.0.0.1 fail after 0.3 s (`connect
ETIMEDOUT`, with `net.setDefaultAutoSelectFamily(false)` too), and such a run is no golden file.

## Left

- The golden files of the client itself (its requests, and a recorded stream through both).
- `ipc.ts`, `setup.ts`.
