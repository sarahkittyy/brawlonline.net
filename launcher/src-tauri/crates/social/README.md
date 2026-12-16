# ppo-social

The launcher's social features: the stream from the accounts server (who is online, direct
messages, invites, friends, the global chat, the room and live feeds), the chat crypto, history and
shared files, and the Discord activity. The page's contract is launcher/src/social/ipc.ts and
launcher/src/social/discord/ipc.ts.

## Using it

```rust
let client: SocialClient = ppo_social::setup(&mut registry, events, SocialSetup {
    accounts_api,          // the accounts server's address
    user_data,             // the profile folder
    session_token,         // the accounts manager's session token of a uid
    netplay_online_dir,    // the Dolphin manager's netplay online folder (its error is the endpoint's)
});
```

It registers the 21 social endpoints and sends `social_stateChanged` `{ changes }` (the state's
top-level fields whose value differs from the state sent before, every field at the first send, a
field that is gone as `undefined`: `state_changes.rs`) and `social_event` `{ event }`. The client it
returns is what the Brawlback setup takes (`get_state()`, `on_state(...)`). Listeners are called with
no lock held, one at a time, in the order things happened: a listener may call the client.
`setup_with_http(registry, events, deps, Some(fetch))` is `setup` with the `ppo_http::undici::Fetch`
given (the tests' server is behind a pipe on Windows).

`get_state()` gives an `Arc<SocialState>`; it serializes with the ten keys of `emptyState()` in
order, then `message`, `you`, `globalChat`, `feeds` in the order they were first written, each
staying once written.

The Discord activity:

```rust
let rpc: DiscordRpc = ppo_social::discord::setup::setup(&mut registry, DiscordSetup {
    is_netplay_running, running_plus_family, running_other_game, netplay_online_dir,   // the Dolphin manager's
    is_playback_open, playback_status,                                                 // the Dolphin manager's
    read_game_status,      // game-status.json when it is fresh
    read_replay_header,    // a replay's stage, build and players
    rpc: None,
});
// when the app quits:
rpc.close();
```

It registers `discord_setActivity` and `discord_gameState`.

## Payloads

The endpoints take their payload as the page sent it, any value (`payload.rs`): a payload that is
not there fails to destructure with V8's `TypeError`; `ignored`, a feed's `want` and a reported
line's `own` and `proof` are taken by JavaScript's truth (`NaN`, `-0`, `0n` are false); a feed's
`want` is compared with `===`; `markRead`'s `uid` is a key by `String(uid)`; `accept` and the feeds
are sent as `JSON.stringify` writes them (a Date as its ISO text, bytes as an object of indices, NaN
as null) and a BigInt in them fails inside the request ("Can't reach the server."); after the
handler, a BigInt anywhere in the payload rejects the call with `TypeError: Do not know how to
serialize a BigInt`. An object of the page's own with a `$ppo` key reads as the value that key names
(the page sends none).

`discord_setActivity` stores any value; the timer that sends reads it as JavaScript would
(`wire_activity`: values passed on as they came, `>` and `>=` between any two values) and fails with
the TypeErrors `n.trim is not a function`, `(n.buttons ?? []).map is not a function`, reading `label`
of undefined or null, or JSON.stringify's for a BigInt. Such a failure has nothing to catch it: the
line `Unhandled <error>` is written on the unscoped log and the send is not made. A hole in the
buttons list and a typed array as the buttons fail too. `discord_gameState` fails with a `TypeError`
for a player that is `null` in game-status.json; every other wrong value is replaced by a default.

## Requests

The client's requests (`request` and the stream) go through ppo-http's Node-fetch client
(`ppo_common::node_fetch::global()` unless `SocialClientDeps::http` gives one): the request line,
the headers in the client's order with their names' case (`host`, `connection`, `Authorization`,
`User-Agent`, `accept`, `accept-language`, `sec-fetch-mode`, `accept-encoding`), the body,
`AbortSignal.timeout(10_000)` on the answer and its body, and the stream's `AbortController` aborted
by the run or by the idle timer (which starts before the fetch and again after each piece of the
body). The stream's failure texts are the fetch's (`fetch failed`, `terminated`, `This operation was
aborted`), and a 2xx answer without a body (204, 205) is "No stream".

## Behaviours to know

- `crypto.rs` `verify` checks signatures as noble's `ed25519.verify(..., { zip215: false })` does:
  `[8]sB = [8]R + [8]kA`. The server's `verify_strict` checks `sB = R + kA` and refuses an R of small
  order, so a DM signed with an R that has a part of small order is shown by the launcher and refused
  by the server in a report. Installed launchers check so, and all of them show the same lines.
- chat_history: chunk number 99999999 + 1 is written as `100000000.jsonl`, which the chunk pattern
  (eight digits) does not read back.
- The stream: `\r\n?` is replaced in the whole buffer after each read, so a `\r` that ends one read
  and the `\n` that starts the next count as two line ends (the server writes `\n`).
- The ignore list is looked at on a timer; when the online folder cannot be had, the line
  `Unhandled rejection Error: <message>` is written on the unscoped log and the next look comes as
  before.
- A DM's sequence number is taken before the request, so a refused or failed send leaves a gap (the
  receiver only needs them to rise).
- A refusal's `error.message` goes to the state's `message` as `String(value)`; a request's
  `error.message` goes to the page whatever its type.
- `online` is listed in a random order that holds.
- A Rust string has no lone surrogates: an event whose JSON has a lone surrogate escape (`"\ud800"`)
  or a number too large for a double (`1e400`) is not read at all. A string cut inside a surrogate
  pair (`slice_whole`) is refused by the chat cleaner.
- Log lines that print an error have Rust's text of it, with no `    at ...` lines, except the
  ignore list's failed write, which has Node's (`write_hidden` answers Node's error).
  `Discord connection error: <text>` has Rust's text.
- File deletes and renames are libuv's (ppo-common's `node_fs`): a chunk another program holds open
  shared for delete is left delete-pending and still listed, so the conversation keeps its
  player.json and folder. The identity seed's `.bad` rename is this crate's
  `shared_files::rename` (MoveFileExW; ppo-accounts calls it with an `io::Error`). The hard link of
  `createExclusively` is CreateHardLinkW.
- Discord's pipe on Windows when every instance of it is taken (`ERROR_PIPE_BUSY`): the open is
  tried again every 50 ms for 30 s, then given up until the next retry.

## Tests

tests/golden holds recorded reference data: crypto.json (exchanges, signatures at the edges, keys,
boxes), chat_text.json, files.json (history writes with evictions, pages read, shared files),
feeds.json (360 feed events), stream.json (17 steps of the stream with its states, events, waits and
log lines), wire.json (26 requests of a fixed run, as they arrived at a server, compared line by
line), discord.json, discord_payload.json (334 steps of Discord's two endpoints), payload.json and
payload_sweep.json (payloads of every shape for every field the endpoints read), and
hidden_write.json (8 writes of the ignore list, 5 that fail; Windows).

The client's tests make real HTTP requests to a small server the test starts (`tests/common`). On
Windows it listens on a named pipe and the client is `Server::http()` (`Fetch::with_socket_path`):
connections to 127.0.0.1 on a busy PC are at times held up for seconds for every program at once
(first packets sent again after 1, 3, 7 and 15 s, or given up after 21 s), longer than the client's
10 s. The waits give up after 60 s, so only a hang fails. A request is counted when the server reads
it, so `Server::welcome` waits for the three requests every welcome sets off (the friends lists, the
account's ignore list, the feeds), `connect` waits for the connection's own stream, and `send` for
the stream the client asks for.
