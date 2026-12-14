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
| `setup.ts` | `src/setup.rs` | - (no test file) | `endpoints.json`: the real `setupSpectateIpc` with Electron and the three managers stood in for, against a plain HTTP server: a setup whose `spectateDir()` throws (nothing registered), the setup (the old Spectate folder cleared, the listener of Disable Chat), then 72 steps through all 6 channels and the event (`getState`, `list` with and without a session, `setAutoPlayGames` with a list, a text, a number and nothing, `setAutoPlay` with true, false and nothing (`undefined` in the state), `watch` refused for each reason, failing in `mkdir` and in `spectateDir()` (logged, answered as a result), a watch from its welcome to the stream's end with the chat (ignore list written in `Online/chat-hidden.json`, a line sent, the Spectators list, Disable Chat changed, Close Dolphin after spectating changed, Dolphin's request to be closed, an ignore request while the netplay folder
is under a file: the chat's `spectator chat: ENOTDIR: not a directory, mkdir '<dir>\a-file'` line), `list` and `watch` with a `uid` that is a
number, `null`, missing, an object, a list, `true`, NaN or a BigInt, and every channel with no payload, a mod's game played on `mod:<id>` and a game without a build on `null`, a playback Dolphin that cannot start, `stop`): after each step the answer as the bridge sends it or the rejection's text, the events, every call of the stand-ins (comm, chat file, list, options), the requests (line, Authorization, User-Agent, Accept, Content-Type, body), the files and the log lines |

`api.ts` is the page's half: not ported (unchanged, it stays the page's).

`src/js.rs` is not a file of the TypeScript: Node's and V8's own behaviour the module leans on. `js.json`: 45
`path.join`s (Windows and POSIX), 326 `Buffer.from(text, "base64")`, 12 `encodeURIComponent`, 9 `toString(36)`, 8
range errors of `writeUInt32LE`, 304 sorts (300 with a comparator that is not consistent, on fewer than 64 items).
It also has Node's `fs.mkdir(path, { recursive: true })` (its error names the folder it stopped at; checked by the
"Spectate folder is a file" run of `client.json`).

`src/uid.rs` is not a file of the TypeScript either: the `uid` of `spectate_list` and `spectate_watch` kept as the value
the page sent, as the TypeScript passes it on unchecked: `sessionToken(String(uid))` (the session store's
`sessions[uid]`), `===` with the players' uids, `!account` and `you` in the chat file (left out when `undefined`).
setup.rs also does what utils/ipc.ts's wrapper and the handlers' destructuring do: a payload with a BigInt rejects
after the handler ran ("TypeError: Do not know how to serialize a BigInt"), and no payload rejects with the
destructuring's TypeError.

`src/chain.rs` is not a file of the TypeScript either: a chain of promises (`queue = queue.then(job)`), which both the
watch's writes and the chat file's writes are.

The golden scripts talk to their server over a named pipe (`fetchOver`), and so do the tests (`tests/common`):
connections to 127.0.0.1 on this computer fail at times while other work fills it. The scripts that ask a server
count their requests and end with an error when one did not arrive.

The requests (the list, the watch stream, the chat's) go through `ppo-http`'s undici (`ppo_common::node_fetch::global()`,
or the `Fetch` given to `setup_with_http` and the deps; the tests' reaches its pipe through `Fetch::with_socket_path`):
the head is Node's fetch's, names in the TypeScript's case and the object's order; what fetch throws and a body cut
short (`terminated`) are its messages; the stream's `AbortController` is aborted by a stop, the idle timer and the
end. `client.json` and `chat.json` compare every request's head lines as they came, in order and case (only the port
masked). On the former reqwest client (ppo-social's `fetch_client()`) both failed: names lower-cased and in hyper's
order (`authorization, user-agent, accept-encoding, accept, connection, accept-language, sec-fetch-mode, host` where
Node sends `host, connection, Authorization, User-Agent, accept, accept-language, sec-fetch-mode, accept-encoding`).
`endpoints.json` keeps only Authorization, User-Agent, Accept and Content-Type, lower-cased and sorted (its script
records them so).

`endpoints.rs` compares the stand-ins' calls of each step in two ways: each chain's calls in their order (the chat
file's, and the rest), and every call that changes something (a playback request, a file written, Dolphin closed, a
listener added) in one order. Where two chains' pure reads (settings, folder names, the session token) fall between
each other is not compared: nobody can see it. One step, marked `race` in the script, is compared by chain only: at the
stream's end the game's file is closed before the last playback request while the chat file waits for the ignore list
to be read, two chains that each wait for the disk (the TypeScript writes the chat file first there because closing a
file just written is slow on Windows, not because anything orders it). The test's picture of the folder while it waits
for a step to settle counts a file that went while it was read as a change (the old Spectate folder is cleared by
setup.ts without anyone waiting, `void rm(...)`), as the script's does; the picture compared after a step must be whole.

`tests/ordering.rs`: at a watch's first welcome the playback request comes before the chat file is written, as in Node,
where the chat's ignore list (read from disk) cannot come back before the microtasks that make the request. The port
holds the chat's reading open (`chain::Gate`, `SpectatorChat::hold_disk`) from the welcome until the request is made.

## Left

Nothing of the module. Not switched: its handlers are registered once the Dolphin manager, the accounts manager and
the settings manager are in Rust (below).

## Needs from others

`setup` takes what setup.ts took as calls (src/setup.rs):

- `SpectateSetup::session_token`: `accountsManager.sessionToken(uid)` (ppo-accounts), called with `String(uid)`: all
  the store does with the uid is `sessions[uid]` and `${uid}` in its warning.
- `SpectateSetup::accounts_api`: `accountsApi` as main.ts passes it.
- `SpectateDolphin` (ppo-dolphin, the Dolphin manager): `spectateDir()`, `netplayOnlineDir()`,
  `writePlaybackChat(id, chat)`, `writePlaybackSpectators(id, list)`, `launchPlaybackDolphin(id, replayComm, { pplusRelease })`
  (the release is made here: `build ? modReleaseKey(build) : null`, with `MOD_RELEASE_PREFIX` "mod:" of
  dolphin/mods/plus_family.ts copied, as ppo-dolphin-mods does not exist yet), `playbackStatus(id)`,
  `isPlaybackOpen(id)`, `closePlaybackDolphin(id)`. The id is always "playback".
- `SpectateSettings` (ppo-settings): `getDisableChat()`, `getCloseDolphinAfterSpectating()`,
  `onSettingChange("disableChat", listener)`.
- ppo-social: `shared_files::write_hidden` answers Node's error (`NodeError`, the text `writeHidden` rejects with),
  which the chat logs as `spectator chat: <message>`, as the original does.

## Looks wrong in the original (ported as is)

- A watch stopped while its session token was asked for still opens its stream (spectate_client.ts `watch`).
- The setup's first line, `rm(dolphinManager.spectateDir())`, throws out of `setupSpectateIpc` when `spectateDir()`
  throws, so no spectate endpoint is registered at all (`setup` answers that error).

## Deviations

- `spectate_watch`'s `log.error(err)` logs `String(err)` (`Error: <message>`), as the golden capture writes it;
  electron-log's file has the stack after it (the platform's deviation: a Rust error has no stack). Not removed: the
  stack's lines name the original's bundled JavaScript files, lines and columns.
- (Removed: a payload of `null` read as no payload. The handlers take the bridge's value through
  `Registry::handle_wire`, so `null` throws V8's "of 'object null' as it is null." as the original; checked by
  tests/endpoints.rs on the four channels that destructure, the golden file having no step of null.)
- A Date sent as the `uid`: `sessionToken` gets the Date's text in local time as the original, but with the zone
  named by its IANA name where V8 writes ICU's long name (no account has either for a key). A BigInt `uid` is
  written in the chat file as the bridge's tagged value (the original's `JSON.stringify` of the file throws in the
  Dolphin manager); it rejects at the end in any case (utils/ipc.ts's payload hash).
- tests/golden_payload.rs (tests/golden/payload.golden.ts, tools/golden/payload_cases.ts): the 6 channels given 219
  odd payloads, signed out. It found, now fixed: a payload of 0n rejected with the BigInt hash error (the original
  writes `payload || {}`), a Date `uid` asked for as "", `setAutoPlayGames` refusing a Set, a Map or a typed array
  (all iterable), and its TypeError worded with the source's name (`games is not iterable`) where the launcher's
  bundle has `e is not iterable` (tests/endpoints.rs and client_golden.rs now compare it so).
