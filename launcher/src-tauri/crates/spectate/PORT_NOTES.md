# ppo-spectate: port notes

`launcher/src/spectate` in Rust. Status and open points; kept current with the code.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `live_game_file.ts` | `src/live_game_file.rs` | 3 / 3 ("LiveGameFile" of spectate_client.test.ts) | `files.json`: 24 runs of 191 steps (create, append, end, close), after each the file's bytes on disk, its size, whether it is ended and the error; 512 chunks read by `frmsLastFrame` (whole, cut at every length, wrong lengths and flags, 400 damaged) |
| `spectate_client.ts` | `src/spectate_client.rs` | 12 / 12 (3 "choosing what to watch", 9 "SpectateClient" against an HTTP server) | `pick.json`: 318 lists (120 made from a seed, 198 damaged ones with the TypeError the original throws), 41 entries for `startPlace`; `client.json`: 13 runs, 330 steps (the list and every kind of failed answer; a set watched from its first game to the stream's end with the chat; streams that drop, are refused and come back; a first connection that fails; what watch refuses and where it starts; a Spectate folder that is a file; games that are not the expected one; Auto play with and without the games filter; the playback Dolphin; a watch stopped while its token is asked for), after each step the client's state, the listeners' calls, the requests as they arrived, the playback requests, the games' files on disk (size and CRC), the waits between reconnects, the timers set, the chat's files and the log lines, on the test's own clock |
| `types.ts` | `src/types.rs` | - | `pick.json`: 4 of `liveGameOf`; the state and results in `client.json` and `endpoints.json` |
| `spectator_chat.ts` | `src/spectator_chat.rs` | 8 / 8 (spectator_chat.test.ts) | `chat.json`: one run of 101 steps (start, stop, end, refresh, flush, watch events, Dolphin's outboxes, answers of the server that are refused, empty, no JSON or none at all, a Dolphin that is not open, files that cannot be written, an ignore list that cannot be read or written, Disable Chat, no session): after each step the 59 files written as JSON text, the 10 Spectators lists, the 7 changes of the ignore list, the 44 requests (line, headers, body) and the log lines |
| `ipc.ts` | `src/ipc.rs` | - | the channel names in `endpoints.json` |
| `setup.ts` | `src/setup.rs` | - (no test file) | `endpoints.json`: the real `setupSpectateIpc` with Electron and the three managers stood in for, against a plain HTTP server: a setup whose `spectateDir()` throws (nothing registered), the setup (the old Spectate folder cleared, the listener of Disable Chat), then 49 steps through all 6 channels and the event (`getState`, `list` with and without a session, `setAutoPlayGames` with a list, a text, a number and nothing, `setAutoPlay` with true, false and nothing (`undefined` in the state), `watch` refused for each reason, failing in `mkdir` and in `spectateDir()` (logged, answered as a result), a watch from its welcome to the stream's end with the chat (ignore list written in `Online/chat-hidden.json`, a line sent, the Spectators list, Disable Chat changed, Close Dolphin after spectating changed, Dolphin's request to be closed), a mod's game played on `mod:<id>` and a game without a build on `null`, a playback Dolphin that cannot start, `stop`): after each step the answer as the bridge sends it or the rejection's text, the events, every call of the stand-ins (comm, chat file, list, options), the requests (line, Authorization, User-Agent, Accept, Content-Type, body), the files and the log lines |

`api.ts` is the page's half: not ported (unchanged, it stays the page's).

`src/js.rs` is not a file of the TypeScript: Node's and V8's own behaviour the module leans on. `js.json`: 45
`path.join`s (Windows and POSIX), 326 `Buffer.from(text, "base64")`, 12 `encodeURIComponent`, 9 `toString(36)`, 8
range errors of `writeUInt32LE`, 304 sorts (300 with a comparator that is not consistent, on fewer than 64 items).
It also has Node's `fs.mkdir(path, { recursive: true })` (its error names the folder it stopped at; checked by the
"Spectate folder is a file" run of `client.json`).

`src/chain.rs` is not a file of the TypeScript either: a chain of promises (`queue = queue.then(job)`), which both the
watch's writes and the chat file's writes are.

The golden scripts talk to their server over a named pipe (`fetchOver`), and so do the tests (`tests/common`):
connections to 127.0.0.1 on this computer fail at times while other work fills it. The scripts that ask a server
count their requests and end with an error when one did not arrive.

`endpoints.rs` compares the stand-ins' calls of each step by chain (the chat file's calls in their order, the rest in
theirs): the chat's writes and the watch's are two promise chains that each wait for the disk, and which reaches its
call first when both run at once is the disk's doing in the TypeScript as well (at the stream's end the chat file is
written before or after the last request to playback).

## Left

Nothing of the module. Not switched: its handlers are registered once the Dolphin manager, the accounts manager and
the settings manager are in Rust (below).

## Needs from others

`setup` takes what setup.ts took as calls (src/setup.rs):

- `SpectateSetup::session_token`: `accountsManager.sessionToken(uid)` (ppo-accounts).
- `SpectateSetup::accounts_api`: `accountsApi` as main.ts passes it.
- `SpectateDolphin` (ppo-dolphin, the Dolphin manager): `spectateDir()`, `netplayOnlineDir()`,
  `writePlaybackChat(id, chat)`, `writePlaybackSpectators(id, list)`, `launchPlaybackDolphin(id, replayComm, { pplusRelease })`
  (the release is made here: `build ? modReleaseKey(build) : null`, with `MOD_RELEASE_PREFIX` "mod:" of
  dolphin/mods/plus_family.ts copied, as ppo-dolphin-mods does not exist yet), `playbackStatus(id)`,
  `isPlaybackOpen(id)`, `closePlaybackDolphin(id)`. The id is always "playback".
- `SpectateSettings` (ppo-settings): `getDisableChat()`, `getCloseDolphinAfterSpectating()`,
  `onSettingChange("disableChat", listener)`.
- ppo-social: `shared_files::write_hidden` answers a Rust `io::Error`; the TypeScript's `writeHidden` rejects with
  Node's error (`EPERM: operation not permitted, rename '…' -> '…'`), which the chat logs as
  `spectator chat: <message>`. With an error of Node's text from ppo-social, that log line would be the original's.

## Looks wrong in the original (ported as is)

- A watch stopped while its session token was asked for still opens its stream (spectate_client.ts `watch`).
- The setup's first line, `rm(dolphinManager.spectateDir())`, throws out of `setupSpectateIpc` when `spectateDir()`
  throws, so no spectate endpoint is registered at all (`setup` answers that error).

## Deviations

- The log line of an ignore-list write that failed has Rust's `io::Error` text, not Node's (see "Needs from others").
- `spectate_watch`'s `log.error(err)` logs `String(err)` (`Error: <message>`), as the golden capture writes it;
  electron-log's file has the stack after it (the platform's deviation: a Rust error has no stack).
- A payload's `uid` that is not a string reaches `sessionToken` as `""` (the original passes the value itself; a
  session store has no token under either).
