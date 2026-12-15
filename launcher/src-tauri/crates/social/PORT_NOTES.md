# ppo-social: port notes

`launcher/src/social` in Rust. Status and open points; kept current with the code.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `crypto.ts` | `src/crypto.rs` | 4 / 4 ("chat crypto" of crypto.test.ts) | `crypto.json`: 24 whole exchanges, 73 signatures at the edges, 111 identity keys, 35 session keys, 13 boxes, 9 plaintexts, 75 `fromHex`, 7 groups |
| `chat_text.ts` | `src/chat_text.rs` | 4 / 4 ("chat text" of crypto.test.ts) | `chat_text.json`: 1755 strings, 717 byte strings |
| `chat_history.ts` | `src/chat_history.rs` | 10 / 10 | `files.json`: 52 steps of writes with evictions (every file compared), 61 pages and 5 lists read from the TypeScript's files, 54 stored lines, 20 proofs |
| `shared_files.ts` | `src/shared_files.rs` | 2 / 2 ("shared chat files" of social_client.test.ts) | `files.json`: 5 lists written, 16 files read, 15 identity key files |
| `feeds.ts` | `src/feeds.rs` | 8 / 8 | `feeds.json`: 360 events (whole lists, changes, values that are neither) on lists made from a seed, 299 of which change the list; the list and the room list after each, and for the 296 with a list before, the changes the launcher sends its page (`diffFeed`) |
| `search_found.ts` | `src/search_found.rs` | - (it has none; a case of social_client.test.ts covers it) | `stream.json`: 1 |
| `social_client.ts` | `src/social_client.rs` | 30 / 30 (`tests/social_client.rs`: "global chat" 7, "feeds" 3, the other 15 of "social client", "friends and the account's ignore list" 5) | `wire.json`: 26 requests of a fixed run, as they arrived at a TCP server; `stream.json`: 17 steps (5 refusals of the stream with their waits, a welcome in pieces, 34 events, line endings, a stream that ends, 4 refusals for good, a ban), after each the state as the page gets it, the events, the waits and the log lines |
| `types.ts` | `src/types.rs` | - | the states and events of `stream.json` |
| `ipc.ts` | `src/ipc.rs` (the channel names) | - | - |
| `setup.ts` | `src/setup.rs` (`ppo_social::setup`), `src/payload.rs` | - (it has none); `tests/setup.rs`: 2 of this crate's own | `payload.json`: 64 values of every kind the page can send (`!!v`, `String(v)`, `JSON.stringify`, `===` of every pair), 894 calls of the endpoints with payloads of every shape; `hidden_write.json`: 8 writes of the ignore list (5 that fail) and `social_setIgnored`'s rejection and log line |
| `discord/discord_rpc.ts` | `src/discord/discord_rpc.rs` | 5 / 5 (`tests/discord.rs`; the client's two against a named pipe, or a Unix socket, the test opens) | `discord.json`: 22 activities as Discord gets them, 6 frames written, 10 buffers read, the places looked at for 11 platforms and environments |
| `discord/types.ts` | `src/discord/types.rs` | - | - |
| `discord/ipc.ts` | `src/discord/ipc.rs` (the channel names) | - | - |
| `discord/setup.ts` | `src/discord/setup.rs` (`ppo_social::discord::setup::setup`) | - (it has none); `tests/discord.rs`: 1 of this crate's own for the two endpoints, 1 for the numbers the bridge tags | `discord.json`: 12 values of game-status.json's `game` |

Golden files are in `tests/golden/`, each made by the `*.golden.ts` beside it (the command is at the top of the script).
`tests/golden.rs` reads the crypto, text, file and feed ones; `tests/social_client.rs` (its last test) `wire.json`;
`tests/stream.rs` `stream.json`; `tests/discord.rs` `discord.json`; `tests/payload.rs` `payload.json`;
`tests/hidden_write.rs` `hidden_write.json` (Windows). `tests/poll_hidden.rs` holds the unhandled rejection of a
failed look at the ignore list to electron-log's line (run under Electron 34's Node with electron-log 5.4.3: an
`async` function that throws, called with `void` from `setInterval`, logs `[error] Unhandled rejection Error: <message>`
on the unscoped log, then the stack).

The endpoints take their payload as the Electron launcher's main process had it, a structured clone of what the page
sent (`payload.rs`, against `payload.json`): a payload that is not there fails to destructure with V8's `TypeError`;
`ignored`, a feed's `want` and a reported line's `own` and `proof` are taken by JavaScript's truth (`NaN`, `-0`, `0n`
are false); a feed's `want` is compared with `===` (`-0` is `0`, `NaN` never equal); `markRead`'s `uid` is a key by
`String(uid)` (`[uid]` finds the uid's conversation); `accept` and the feeds are sent as `JSON.stringify` writes them
(a Date as its ISO text, bytes as an object of indices, NaN as null) and a BigInt in them fails inside the request
("Can't reach the server."); after the handler, a BigInt anywhere in the payload rejects the call with
`TypeError: Do not know how to serialize a BigInt` (utils/ipc.ts writes the payload as JSON for its hash).

How the client's tests run: the TypeScript's tests gave the client a `fetch` of their own. Here the client makes real
HTTP requests to a small server that the test starts (`tests/common/mod.rs`): the stream is pushed by the test, the
other requests are recorded and answered by the test's routes. On Windows the server is behind a named pipe and the
client is `Server::http()` (ppo-http's Node fetch made with `Fetch::with_socket_path`, undici's `connect: { socketPath }`);
elsewhere it is on a port of 127.0.0.1 (not run there yet). The requests are the same either way: `wire.json` matches
over the pipe.

The client's requests (`request` and the stream) go through ppo-http's Node fetch (`ppo_common::node_fetch::global()`
unless `SocialClientDeps::http` gives one): the request line, the headers in the TypeScript's object order with their
names' case, undici's own headers after them, the body, `AbortSignal.timeout(10_000)` on the answer and its body, and
the stream's `AbortController` aborted by the run or by the idle timer (which starts before the fetch and again after
each piece of the body, as `resetIdle`). The stream's failure texts are the fetch's (`fetch failed`, `terminated`,
`This operation was aborted`), and a 2xx answer without a body (204, 205) is "No stream". `tests/social_client.rs`'s
last test compares every request of `wire.json` line by line, names in their case and in order. Before the switch
(reqwest) that test, made order- and case-sensitive, failed: reqwest wrote every name in lower case and in its own
order (`authorization`, `user-agent`, `accept-encoding`, `accept`, `connection`, `accept-language`,
`sec-fetch-mode`, `host`; Node: `host`, `connection`, `Authorization`, `User-Agent`, `accept`, `accept-language`,
`sec-fetch-mode`, `accept-encoding`); those requests went to the accounts server.

It was on 127.0.0.1 on Windows too at first, and on the PC the port is made on whole runs failed that way: connections
to 127.0.0.1 are at times held up there by 1, 3, 7 or 15 s (the times at which Windows sends a connection's first
packet again; `netstat` shows them waiting as SYN_SENT) or given up after 21 s, for every program at once: a Python
script connecting to its own listener saw the same, during runs of these tests and also with none running. The client's
requests give up after 10 s as the TypeScript's do, so in such a run 2 to 32 of the 32 tests failed, each after a wait
of its own or with a request's "Can't reach the server.". What drops the packets was not found (the tools for it need
an administrator). Other crates' tests that use a server on 127.0.0.1 are open to the same.

The waits (`until`, the wait for a stream) give up after 60 s, not after the TypeScript's 3 s: a busy PC is slow, and
only a hang should fail (at idle priority beside 20 busy processes a run took 19 s instead of 2 s, and passed). Three
places wait for more than the TypeScript's tests did, because a request is counted here when the server reads it, not
inside the client's own turn:

- `Server::welcome` (the fixtures' `connect`, the `welcome` helper of "global chat", `tests/setup.rs`) sends a welcome
  and waits for the three requests every welcome sets off (the friends lists, the account's ignore list, the feeds), so
  that none of them arrives among the requests the test makes next. Before, "global chat shows the player's own line at
  once" failed about one loaded run in four: the helper counted the requests of the fixture's welcome as its own, and
  the feeds request of its own welcome arrived after the chat line's.
- `connect` waits for the connection's own stream before it sends the welcome: after a disconnect the server may not
  have seen yet that the stream before it is gone.
- `send` waits for the stream the client is asking for.

File deletes and renames are libuv's: chat_history's chunk and player.json unlinks and the folder's rmdir are
ppo-common's `node_fs::unlink_sync` / `rmdir_sync`, player.json's rename `node_fs::rename_sync` (MoveFileExW),
shared_files' temporary files' unlinks `node_fs::unlink_sync`, and the identity seed's `.bad` rename this crate's
`shared_files::rename` (its own MoveFileExW, kept: ppo-accounts calls it with an `io::Error`). Rust's delete freed
at once the name of a chunk another program holds open shared for delete, where libuv leaves it pending (still
listed): `keeps_the_player_json_while_another_program_holds_the_last_chunk_open` (chat_history.rs, not in the
original's tests) failed with it. The hard link of `createExclusively` is CreateHardLinkW in both.

## How callers use the crate

```rust
let client: SocialClient = ppo_social::setup(&mut registry, events, SocialSetup {
    accounts_api,          // serviceUrls.accountsApi
    user_data,             // app.getPath("userData")
    session_token,         // accountsManager.sessionToken(uid)
    netplay_online_dir,    // dolphinManager.netplayOnlineDir()
});
```

It registers the 21 endpoints of `ipc.ts` and sends `social_stateChanged` `{ changes }` (the state's top-level fields
whose value differs from the state sent before, every field at the first send, a field that is gone as `undefined`:
`state_changes.rs`, social/state_changes.ts) and `social_event` `{ event }`.
The client it returns is what `setupBrawlbackIpc` takes (`get_state()`, `on_state(...)`). Listeners are called with no
lock held, one at a time, in the order things happened: a listener may call the client.
(`setup_with_http(registry, events, deps, Some(fetch))` is `setup` with the `ppo_http::undici::Fetch` given: for
tests, whose server is behind a pipe on Windows.)

`get_state()` gives an `Arc<SocialState>`; it serializes as the page got it: the ten keys of `emptyState()` in its
order, then `message`, `you`, `globalChat`, `feeds` in the order they were first written, each staying once written
(a value that is `undefined` is written as the bridge writes `undefined`).

The Discord activity:

```rust
let rpc: DiscordRpc = ppo_social::discord::setup::setup(&mut registry, DiscordSetup {
    is_netplay_running, running_plus_family, running_other_game, netplay_online_dir,   // dolphinManager's
    is_playback_open, playback_status,                                                 // dolphinManager's
    read_game_status,      // readGameStatus(dir): the status when it is fresh
    read_replay_header,    // readReplayHeader(file): its stage, build and players
    rpc: None,
});
// when the app quits (app.on("will-quit")):
rpc.close();
```

It registers `discord_setActivity` and `discord_gameState`.

## Left

- The client against the real Discord app: the frames are the TypeScript's (`discord.json`, and the whole
  SET_ACTIVITY frames in `tests/discord.rs`), but only a stand-in on a pipe has answered them here.
- Values the payload goldens lacked (tools/golden/payload_cases.ts `oddSteps`: a RegExp, the wrapper objects, an
  object that contains itself), appended to payload_sweep.golden.ts for every field of the 16 channels that read one
  (the same file twice; the diff only adds steps): 1,058 steps, all the same; 70 of the new ones differed before (the
  hash of a payload with a BigInt object or a cycle: `payload_hash_error` is now ppo-common's `json_failure`, with V8's
  circle lines). `payload::string_of` of a RegExp, a wrapper or a cycle's place is ppo-common's, and `to_json` writes a
  wrapper as its primitive (a BigInt object throws). Not extended: the older payload.golden.ts (its own generator) and
  `src/js.rs` `string_of` (log texts of values that come from the server, not the page).
- `src/js.rs` (`Date.parse`, `Number(string)`, `String(value)`, `JSON.stringify`) has no golden file of its own; the
  cases of `stream.json`, `wire.json`, `discord.json` and `files.json` go through it.
- The payload sweep (tests/golden_payload_sweep.rs, payload_sweep.golden.ts with tools/golden/payload_cases.ts)
  gives the 21 social channels 818 odd payloads, every field each reads, signed out: all the same. The two Discord
  channels: tests/discord_payload.rs with golden/discord_payload.golden.ts (the same file twice), 334 steps:
  discord/setup.ts itself, a setup per step whose `./discord_rpc` is a subclass with a stand-in Discord app in
  memory (the real pipe is never opened; the Rust test gives `DiscordSetup::rpc` a `connect` to a duplex stream).
  discord_setActivity: every whole payload, every kind of `activity`, every field of an activity given every kind,
  the party's two numbers, the buttons' items and both their fields, 13 parties of mixed types (texts, BigInts,
  lists, Dates), texts cut and trimmed; discord_gameState: every whole payload. All 334 the same: the answer (V8's
  destructuring errors, the bridge's BigInt hash), the SET_ACTIVITY frames byte for byte, the error thrown in the
  timer that sends, the log lines. Before, `discord_setActivity` took its payload typed (`SetActivity`): a
  payload or an activity of another shape was refused with the registry's text, where the original stores any
  value and its timer then sends it or throws. Now the handler is on `handle_wire`, `DiscordRpc::set_activity`
  keeps a `JsValue`, and `wire_activity` reads it as wireActivity does: values passed on as they came (a Date's
  JSON, a Map as `{}`, a list as a button's url), `>` and `>=` between any two values (`js_compare`), and its
  TypeErrors: `n.trim is not a function`, `(n.buttons ?? []).map is not a function`, reading `label` of
  undefined or null, and JSON.stringify's for a BigInt in what is sent. Those are thrown in the original's timer
  with nothing to catch them: electron-log's handler writes `Unhandled <error>` (then its stack) on the unscoped
  log and shows its error box; the port writes the line (no stack) and shows no box (the app has no hook for
  one yet). The texts are the shipped bundle's (`n`, the minifier's name); the ts-node run says `s.trim` and
  `(a.buttons ?? []).map`, which the test reads as the bundle's. Not compared: a hole in the buttons list (the
  bridge sends it as undefined, which throws here where `map` skips it) and a typed array as the buttons (it has
  a `map`; the port throws).

## Needs from others

- accounts: `session_token: Fn(uid) -> Future<Option<String>>` (`AccountsManager.sessionToken`).
- dolphin: `netplay_online_dir: Fn() -> IpcResult<PathBuf>` (`DolphinManager.netplayOnlineDir`, which can throw: its
  error is the endpoint's).
- the app: calls `ppo_social::setup` in the place of `setupSocialIpc` (main/install_modules.ts) and hands the client to
  the Brawlback setup; calls `ppo_social::discord::setup::setup` in the place of `setupDiscordIpc` and closes the
  client it returns when the app quits.
- dolphin, for the Discord activity: `isNetplayRunning`, `runningPlusFamily`, `runningOtherGame`, `netplayOnlineDir`,
  `isPlaybackOpen`, `playbackStatus` (its `state` and `replay`), and `readGameStatus` (room_handoff.ts) as
  `Fn(PathBuf) -> Future<Option<Value>>`: the status object when the read is `fresh`.
- replays, for the Discord activity: `readReplayHeader` as `Fn(String) -> Future<Result<DiscordReplay, String>>`: the
  header's `stageId`, `gameBuild` and its players' `displayName`, `characterId`, `teamId`, or the error's message.
- `ppo-common`: used for `badges`, `profile`, `js`, `js_date`, `node_path`, `constants`, `product`.
- `ppo-common::js`: `src/js.rs` has what this crate needed and `ppo_common::js` did not have: `JSON.stringify` of a
  value (numbers the JavaScript way, also indented), `String(value)`, a string cut at a UTF-16 length that says when
  it cut a character in half, `Number.isInteger` / `isSafeInteger` of a JSON value, `Math.random`. `Number(string)`,
  `Date.parse` (now V8's whole parser, where the copy read ISO dates only) and `Date.now` are ppo-common's since work
  package 25, and `path.posix.join` (discord_rpc.rs) is `ppo_common::node_path`'s.
- `ppo-http`: the client's requests (Node's fetch). `reqwest` and `fetch_client()` are gone (ppo-spectate, their last
  user, goes through ppo-http too).

## Looks wrong in the original

- `crypto.ts` `verify`: the comment says "Strict (RFC 8032) like the server's `verify_strict`", but noble's
  `verify(..., { zip215: false })` checks `[8]sB = [8]R + [8]kA`, and ed25519-dalek's `verify_strict` checks
  `sB = R + kA` and refuses an R of small order. A sender can sign a DM with an R that has a part of small order: the
  launcher shows it, and the server refuses it in a report (`tests/golden/crypto.json`, "R plus the small point":
  18 signatures noble takes). Ported as noble does it (`crypto.rs` `verify`, from curve25519-dalek's group
  operations), so both launchers show the same lines.
- `chat_history.ts`: chunk number 99999999 + 1 is written as `100000000.jsonl`, which `CHUNK_RE` (eight digits) does
  not read back. Ported as it is.
- `social_client.ts` `streamOnce`: `\r\n?` is replaced in the whole buffer after each read, so a `\r` that ends one
  read and the `\n` that starts the next count as two line ends (an empty line: the event is cut there). Ported as it
  is (the server writes `\n`).
- `social_client.ts` `connect`: `setInterval(() => void this.pollHidden(), ...)`: when `onlineDir()` throws, the promise
  is rejected and nothing catches it. Ported as it is: electron-log's error handler logs it on the unscoped log,
  `Unhandled rejection Error: <message>` (`tests/poll_hidden.rs`), and the next look comes as before.
- `social_client.ts` `sendMessage`: the sequence number is taken before the request, so a refused or failed send
  leaves a gap in the numbers (the receiver only needs them to rise). Ported as it is.
- `social_client.ts` `streamOnce`: a refusal's `error.message` goes to the state's `message` as `String(value)` (an
  object is `[object Object]`); a request's `error.message` goes to the page whatever its type. Ported as it is.
- `types.ts`: `online` is said to be "by name"; the client lists the players in a random order that holds.
- `social_client.test.ts`: the `welcome` helper of "global chat" waits for a number of lines that is already there
  after the first welcome, so the test goes on at once; it passes because the fake stream is read before the test's
  next line runs.

- `discord/discord_rpc.ts` `handshake`: `log.warn(err)` for a frame that is too long logs the error object (with
  its stack); the other lines of the file log a text. Here the line is `Error: Discord sent a N-byte frame`.
- `discord/setup.ts` `readStatusGame`: a player that is `null` in game-status.json throws (`p.port` of null), and
  `discord_gameState` fails with that `TypeError`; every other wrong value is replaced by a default. Ported as it is.

## Differences that cannot be avoided

- A Rust string has no lone surrogates. `cleanText("a\ud800b")` (refused in TypeScript) cannot be asked; a string cut
  by `slice` inside a surrogate pair before the cleaner (`slice_whole`) is refused as the TypeScript refuses it. An
  event whose JSON has a lone surrogate escape (`"\ud800"`) is not read at all here (serde_json refuses it), where the
  TypeScript read the event and refused the one string. The same for a number too large for a double (`1e400`).
- Log lines that print an error object (`log.warn("can't save a chat line", err)`, `log.error("chat identity key",
  err)`) have Rust's text of the error after the same words, not Node's. `log.warn("ignore list", err)` of a failed
  write of the list has Node's (`write_hidden` answers Node's error: `mkdir` as fs/promises' recursive mkdir names it,
  `open` and `write` of the temporary file, `rename` as libuv's `MoveFileExW`; `hidden_write.json`).
- An error that electron-log writes is its `stack`: the message's line, then lines naming the JavaScript functions it
  passed through (`at async Object.rename (node:internal/fs/promises:782:10)`, `at async writeHidden (...)`, and for
  the unhandled rejection of `pollHidden` its own frames). Here only the first line is written: the frames are places
  in the Electron launcher's bundle, which this launcher has not got. Someone reading main.log sees the same first line
  and no `    at ...` lines after it.
- Requests: what ppo-http's Node fetch does not do as Node does (its PORT_NOTES, "Deviations": the TLS ClientHello,
  one address of a name tried, undici's 300 s header and body timeouts).
- JavaScript ran a method up to its first `await` when it was called; a Rust future does that at its first poll. The
  endpoints poll at once. (`tests/social_client.rs` polls `send_global` once by hand where the TypeScript's test
  looked at the state between the call and its answer.)
- Payloads, one case that the bridge's form loses before a handler sees the payload (the page sends it never): an
  object of the page's own that has a `$ppo` key reads as the value that key names (`{ $ppo: "number", v: "NaN" }`
  as NaN). (A payload of `null` is no longer taken as `undefined`: the handlers are registered with
  `Registry::handle_wire`, and tests/payload.rs compares the null steps with the original's own; 16 differed.)
  Every other payload in `payload.json` gets the original's answer, rejection and file.
- Discord's pipe on Windows when every instance of it is taken (`ERROR_PIPE_BUSY`): Node waited for one inside
  libuv (30 s at a time); here the open is tried again every 50 ms for 30 s, then given up until the next retry.
- `Discord connection error: <text>`: the text is Rust's for the error, not Node's.
- `discord_setActivity` with a field of the wrong type (a number for `details`): as the TypeScript, the endpoint
  answers and the timer that sends throws; the log line has no stack and no error box is shown (see "Left").
