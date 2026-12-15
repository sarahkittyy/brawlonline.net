# ppo-brawlback: port notes

The port of `launcher/src/dolphin/brawlback/` (work package 18): the launcher's support for
Brawlback, another rollback build of the game with its own emulator, matchmaking server and SD card.
Not ported here: `remote_zip.ts` and `local_fetch.ts` (ported in `ppo-dolphin-install`:
`remote_zip`, `fetch`), `api.ts` (the page's half).

`inflate64.ts` is its own crate, `crates/brawlback_inflate64` (`ppo-brawlback-inflate64`, re-exported
here as `ppo_brawlback::inflate64`): `ppo-dolphin-install`'s `remote_zip` needs it, and this crate
depends on `ppo-dolphin-install`, so it cannot live in this crate without a cycle.

## Order of the port (leaves first)

1. `inflate64` - done
2. `ini_text`, `qt_geometry`, `transition_page` (pure text), `types` (enums and small types) - done
3. `protocol` (pure: messages, hashes, ticket, game configs) - done
4. `sdl_mapping`, `controls` (file text; `mods/controllers` from `ppo-dolphin-mods`) - done
5. `pplus_card_blocks`, `card_build` (the card from the player's own and fetched blocks) - done
6. `server_api`, `ws_client`, `auth` (the sign-in listener) - done
7. `peer_ping` (UDP), `match` (the child process, its files) - done
8. `install` (the emulator's tree, its release zip through `ppo-dolphin-install::remote_zip`) - done
9. `transition_window` (logic + a trait the app implements), `brawlback` (the manager) - done
10. `ipc` + `setup` (endpoints; golden of the real setup.ts with stand-ins), `testing` (the stand-in
    server, for the Rust tests) - done

## What is ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `inflate64.ts` | `crates/brawlback_inflate64/src/lib.rs` | 5 / 5 | `inflate64.json.gz`: 198 whole streams (Node zlib's stored, fixed, level 1/9, Huffman-only, random, empty; 160 damaged by one bit, cut short, hand-made blocks) with the error's text; the pieces handed back per push for the fixture in 8 piece sizes, cut in 2, and a 9 MB stream that wraps the output buffer in 3 |
| `ini_text.ts` | `src/ini_text.rs` (+ `src/text.rs`: `split(/\r?\n/)`, the section header regex, `toLowerCase`) | no test file of its own (its cases are in controls/match tests) | `text.json`: 15 ini files (CRLF, LF, lone CR, odd headers, U+2028, NBSP, non-ASCII) x 10 sections x 10 keys read, 3 section writes each, 5 value writes each |
| `qt_geometry.ts` | `src/qt_geometry.rs` | 4 / 4 | `text.json`: 19 saved geometries (escapes, long hex/octal runs, quoted, damaged), 5 Qt.ini files read/written per section, `ourGameGeometry` 15 |
| `transition_page.ts` | `src/transition_page.rs` | 3 / 3 (its other describe tests controls.ts) | `text.json`: the page for 4 matches (escaping, colours), the 5 phase texts |
| `protocol.ts` | `src/protocol.rs` (+ `src/jsv.rs`: `isRecord`/`isText`/`isInt`, `String(value)`, compact `JSON.stringify` over `ppo_settings::js_value::JsValue`) | 20 / 20 | `protocol.json`: 472 server messages (every field of a match_found, its players and a match_probe made wrong in turn with 18 odd values; every event type; lobbies, users, counts), 32 status files, 118 game configs through both parsers (with V8's SyntaxError texts), 3 game hashes, 9 release tags, 2 queue_join requests, 4 launch tickets (key order, overrides, codes hashing) |
| `sdl_mapping.ts` | `src/sdl_mapping.rs` | 11 / 11 | `controls.json.gz`: 10 device names, 10 bitmaps (with BigInt's error text), evdev controls of 60 made-up nodes and their device names, 21 expressions and 8 section lines renamed for 3 backends |
| `controls.ts` | `src/controls.rs` | 12 / 12 (+ 2 of `transition_page.test.ts` and 1 ini section case) | `controls.json.gz`: 4 saves x 10 tag names, 20 layouts, 180 User folders (5 Dolphin.ini x 3 GCPadNew.ini x 3 WiimoteNew.ini x 4 pick sets) x 4 runs: `carryOverControls`' answer and the files it leaves, `padNeedsOurGameToLetGo`, `controllerIsHeldByOurGame`, `ourPad`; `ourTag` over 11 last-tag.json files |
| `card_build.ts` | `src/card_build.rs` (fetch is `ppo_dolphin_install::fetch::Fetch`, the signal its `AbortSignal`) | 9 / 9 (with the 2 cases of install.ts' `ensureCard`) | `card_build.json`: `blockRuns` over 11 index lists and block sizes; `buildCardFromLocal` over 22 cards (changed in 0 to more than half the blocks, odd and whole block sizes, runs longer than a request, the release replaced, cut short, cut before the block, missing, no or a short local card, hash lists too long/short, 4- and 32-byte hashes, cancelled): the answer or error text, the requests, the copy progress, the download progress' first/last/count, the log, the card written |
| `pplus_card_blocks.ts` | `src/pplus_card_blocks.rs` + `src/pplus_card_blocks.bin` (the base64 decoded: 64,000 bytes, SHA-256 896da4ad...) | 1 / 1 (in card_build) | - |
| `server_api.ts` | `src/server_api.rs` (the injected `fetch` is the trait `HttpFetch`; `NodeHttp` is Node's fetch, through `ppo_common::node_fetch`, ppo-http's undici) | 2 / 2 (auth.test.ts' "server address and accounts") | `wire.json`: `httpBase`/`isLocalServer` over 23 addresses (ports, IPv6, IDN, user info, bad ones with "Invalid URL"), `accountFrom` over 15 values; every call of `BrawlbackServerApi` (7) over 17 answers (statuses, bodies that are not JSON or not objects, a BOM, 204, thrown fetches, a body that fails) on 3 servers: the requests (URL, method, headers in order, body, whether a timeout is set) and the answer or the error's class, text and `why` |
| `ws_client.ts` | `src/ws_client.rs` | 2 / 2 (auth.test.ts' "WebSocket frames") | `wire.json`: frame heads of 8 lengths, `decodeFrames` over 15 inputs x 3 limits; `openWebSocket` against a stand-in server in 14 scenarios (messages in pieces with ping, binary, invalid UTF-8, close frames, the server dropping, a frame too long, an unknown opcode, path and query, a bad accept, 404, silence with the timeout, a socket closed at once, not ws:, nothing listening): the handshake request byte for byte, the frames the client sent, the messages and close reasons, or the error text |
| `auth.ts` | `src/auth.rs` (the listener is an HTTP/1.1 server of its own, written to answer as Node's `http.createServer`) | 6 / 6 (auth.test.ts' sign-in describe) | `auth.json`: `authorizeUrl` over 4 inputs (odd text, empty, own client id), `readCallback` over 31 request targets (repeated, empty and escaped parameters, dot segments, absolute and scheme-relative targets, fragments, bad escapes), the listener's answer byte for byte (Date masked) and whether it closed the connection for 23 raw requests (warm-up, 404, redirect, page, HEAD, POST with a body, pipelined, HTTP/1.0 with and without keep-alive, HTTP/2.0, no Host, bad request lines and headers) |
| `peer_ping.ts` | `src/peer_ping.rs` | 1 / 1 (auth.test.ts' connection check) | `auth.json`: `summarize` over 48 sample sets (8 made, 40 random; empty lists give NaN), `splitHostPort` over 17 addresses, `runPeerPing` over 4 addresses that fail before a socket and 6 scenarios against a stand-in rendezvous and peer on 127.0.0.1 (the register packet byte for byte, how many, the pings sent, the pongs answered to good and bad pings, the result; a manifest with own, named, duplicate, silent and unanswering players; no samples; the manifest never sent; cancelled while registering and while measuring) |
| `install.ts` | `src/install.rs` (errors are `InstallError`s; `BrawlbackCancelled` is `cancelled()`; `execFile` is the trait `ExecFile`, `NodeExecFile` by default; GitHub's release page with `redirect: "manual"` is ppo-dolphin-install's `Fetch::fetch_manual`) | `updates.test.ts` 6 / 6, `match.test.ts`' 3 install cases, `card_build.test.ts`' 2 `ensureCard` cases | `install.json`: `checkedSettings` over 31 values; `releaseSettings` over 6 sources (regex edge cases, a BOM, null and array card files) with the requests; `latestRelease` over 16 answer sets (bad JSON, null, assets not an array, wrong types, the rate-limited page with and without a location, escaped and malformed tags, SHA256SUMS lines) with the requests and their options; `isReleaseAsset` 13 names x 2 platforms; `releaseAssetName` 8 versions; `installItems` 5 zips; state.json: 12 texts read and written back byte for byte |
| `match.ts` | `src/match.rs` (the child process is `SpawnProcess` -> `Spawned`: its events and `kill`; `node_spawn` by default; `done` is a shared future; `MatchRun::from_parts` for the manager's tests' stand-in Dolphin) | 7 / 7 (the `ourSearchOf` case is in tests/match.rs) | `install.json`: `carryOverSettings` over 5 User folders (backends, scales, fullscreen, volume, Qt geometry, existing ini, Logger.ini, overrides): the answer, the log line and every file it leaves |
| `transition_window.ts` | `src/transition_window.rs` (the window is the app's: `HandOverWindows` / `HandOverWindow`) | no test file of its own; 2 Rust tests of the port's logic with a stand-in for the windows (placement kept whole on the screen, one window per match, the page loaded again only when its text changes, closed when playing, the 90 s limit, the two log lines) | - (no input-to-output function: the page is `transition_page`'s, golden there) |
| `testing.ts` | `src/testing.rs`: `make_zip`, `until`, `save_with_tags`, and `FakeBrawlback`, the stand-in server of `tools/staging/fake_brawlback.mjs` (HTTP, its WebSocket, matchmaking, rooms, the UDP rendezvous) ported so the Rust tests need no node | 2 Rust tests (tests/testing.rs) | - (the manager golden runs the original against the .mjs server and the port against this one, and finds the same requests and events) |
| `types.ts` | `src/types.rs` (`BrawlbackState` and its parts; numbers serialize as JavaScript writes them) | - | through `manager.json` and `endpoints.json` (every state the page was sent) |
| `brawlback.ts` | `src/brawlback.rs` (one handle with an `Arc` inside; the fields behind one lock taken only between two waits of the original; log lines, `onChange`, socket closes and match stops done in order after the lock is let go; `void this.x()` is the part before its first wait under the lock and the rest a spawned task; timers are spawned tasks with tokens; `BrawlbackOptions::new` with the original's defaults; the test hooks are options as in the original) | `brawlback.test.ts` 37 / 37 (tests/brawlback.rs, same names in snake case) | `manager.json`: the real class in 13 scenarios against the stand-in server (sign-in, set-up and removal; a card that can't be had; a queue match played to its end; one the server cancels; one whose Dolphin fails; a candidate declined; a match after ours; a session the server no longer knows; rooms listed, refused, joined, left, closed; a room's match; an update before a search; GitHub down then back; tickets refused): the log, the states, what the server saw, each step's answer |
| `ipc.ts` | `src/ipc.rs` (the channel names) | - | through `endpoints.json` |
| `setup.ts` | `src/setup.rs`: `setup(registry, events, BrawlbackSetup) -> BrawlbackHandle` (`brawlback()` is the returned function, `quit()` the `will-quit` listener). The Dolphin manager, the settings manager and the social client are the traits `BrawlbackDolphin`, `BrawlbackSettings` (implemented for `ppo_settings::SettingsManager`) and `BrawlbackSocial` (implemented for `ppo_social::social_client::SocialClient`); Electron's parts are fields | no test file | `endpoints.json`: the real setup.ts in 22 steps against the stand-in server as a test set-up has it (env with a padded server address, a test player and name, a release zip that is not a zip, bad DOLPHIN_ARGS/INI), a stored session the server does not know ended by the 5 s start, every channel (getState, connect with and without a mode, cancelConnect, disconnect, setUp, cancelJob, remove, watchRooms on and off, joinRoom refused, leaveRoom), the disc and crossplay settings changing, our game opening, our Unranked search, our game closing, the match hook, the netplay folder moving, quitting: each answer, the states, the calls made of the stand-ins, the log, what the server saw, userData's session and account files, the netplay folder |

File deletes and renames are libuv's (ppo-common's `node_fs`): the ignored unlinks (a failed card build's output,
the install's `.partial`, `.download` and old card, the match's ticket and status files) `node_fs::unlink_path`,
the logout's and the controls' `rm(file, { force: true })` `node_fs::rm` (Node's error text), the install's
renames and the match's dolphin.prev.log `node_fs::rename` (MoveFileExW), removeAll's removeTree
`remove_tree::remove_tree_node`. Rust's delete freed at once the name of a file another program holds open shared
for delete, where libuv leaves it pending: `tests/remove_all_held.rs` (not in the original's tests) failed with it.
`carry_over_controls` keeps its `io::Error`, made from Node's error's message.

## What is left

Nothing of the TypeScript folder. `brawlback.e2e.test.ts` is not part of the normal test run (it needs
`BRAWLBACK_E2E=1`, Brawlback's real release, a card and a disc, and starts two real Dolphins): it is
not to be ported as a test that runs.

Next step: the app (package 22) calls `ppo_brawlback::setup::setup` with the Dolphin manager, the
settings manager and the social client behind the three traits (see "Needs from others"), and calls
`BrawlbackHandle::quit()` at `will-quit`.

Not proven by a golden file or a test (the original has none either): `installDolphin`, `ensureGameCard`, `dolphinDownloadBytes`, `discMd5`, `validateTicket`, `removeAll`, `readGames`, `cardReady`, `cardNeedsBytes`; `runMatch`'s log lines are checked only through its tests' assertions. The endpoints golden never gets past the set-up's first step (its release zip is not a zip), so that no set-up asks GitHub for the release's source or runs Brawlback's Dolphin; the set-up itself is in `manager.json`.

Payloads (tests/golden_payload.rs, 216 steps from tests/golden/payload.golden.ts): the 10 endpoints take the bridge's value as it came, with V8's destructuring errors for no payload or null and the `JSON.stringify` BigInt error after the work. `watchRooms` keeps the value as given and compares the next with `===` (`Brawlback::watch_rooms_value`), reading it as true or false where it is used. `connect`'s mode that is not undefined is its `String`. The golden has nothing installed, no session and a plain http server elsewhere, so every sign-in fails at once and no room is listed. Not reached by it: a `joinRoom` password that is not text (brawlback.ts sends it to the server as it is, a number or an object included; the port sends its `String`), and an id that is not text (no listed room has it; the port asks for the room "", which none has either). connect, watchRooms and joinRoom are compared on the answer, the stand-ins' calls, the log and the pages opened; the others on whether they answered and the rejection's text.

Tests and TCP on 127.0.0.1: the sign-in listener is a TCP listener in the original and here, the
WebSocket client connects with Node's http (ppo-http's `node_http`, which has no `socketPath`), and
the stand-in server (`testing::FakeBrawlback`) is reached by both, so these tests stay on TCP:
`auth.rs` (the three listener tests), `auth_golden.rs` (the listener's bytes), `brawlback.rs` (its 37
tests with the stand-in), `testing.rs`, `manager_golden.rs` (per scenario), `endpoints_golden.rs` and
`wire_golden.rs` (per WebSocket scenario). On the PC the port is developed on, connections of this
computer to itself stop getting through for minutes at a time; each of these runs a failed case again
only when `ppo_common::testing::loopback`'s watcher saw a connection not get through while it ran (at
most 3 times, printed on stderr with the failure). A failure while connections get through fails at
once. (`wire_golden.rs`' server calls and `golden_payload.rs` use stand-in fetches, no socket.)

## Needs from others

- The Dolphin manager (`crates/dolphin`), for `setup::BrawlbackDolphin`: `netplay_folder()`,
  `netplay_user_folder()`, `plain_sd_card_image()`, `close_netplay_for_brawlback(patient_ms)` (its
  error as text), `is_netplay_running()`, `running_other_game()` (`runningOtherGame() != null`),
  `set_brawlback_match(hook)`, and `on_netplay_closed(listener)`: called for each `CLOSED` event of
  the `NETPLAY` Dolphin (setup.ts subscribes to `dolphinManager.events`; setup.rs runs the listener's
  work a turn later, as `setImmediate`).
- The app (package 22) for `setup::BrawlbackSetup`: `windows` (the `HandOverWindows` below),
  `user_data`, `is_packaged`, `when_ready` (`app.whenReady()`), `safe_storage` (Electron's
  `safeStorage` as `ppo_accounts::session_store::Cipher`, `None` for none), `open_external`
  (`shell.openExternal`), `env`, `platform`; and `BrawlbackHandle::quit()` at `will-quit`.

- The app (package 22): `transition_window::HandOverWindows` for the hand-over window: `work_area_near(point)` is `screen.getDisplayNearestPoint(point ?? screen.getCursorScreenPoint()).workArea`; `open(place)` is the original's `new BrowserWindow({...})` with the options listed on `WindowPlace` (hidden, frameless, never focusable, not in the taskbar, always on top at "screen-saver" level, no menu bar, background `#171a2e`, sandboxed page without JavaScript) and `showInactive()` at `ready-to-show`; `HandOverWindow` is `isDestroyed`, `loadURL` (its error as `String(err)`), `destroy`. Quitting calls `TransitionWindow::close()` (app/PORT_NOTES.md section 7).
- Package 27 (one HTTP client): `latest_release` takes the one fetch the original takes (ppo-dolphin-install's `Fetch`) and asks for the release page with its `fetch_manual`; the trait's default calls `fetch`, and its `NodeFetch` overrides it with `ppo_common::node_fetch::NodeFetch::request` and `redirect: "manual"` (ppo-http's undici), as the former `install::PageFetch`/`NodePageFetch` did. `WithLocalFiles` and setup.rs' `LocalFiles` pass it on for anything that is not a `file:` URL. `BrawlbackOptions::page_fetch` is gone; `install_golden.rs` and `wire.json` show the requests unchanged. `ws_client.rs`'s handshake goes through ppo-http's `node_http` (`http(s).request` with the four headers, the global agent, `timeout: 15000`, the connection taken from the `upgrade` outcome; an answer that is no upgrade fails at its head, `head_only`). It wrote the same request bytes itself before (`wire.json` records the head byte for byte and passed then too); what changed is the client's TLS (Node's: ring's provider, as ppo-http's Node stacks, where it used aws-lc-rs' key exchanges), an idle connection of the global agent being taken for it as Node's agent would, and the error texts (llhttp's `Parse Error: ...` with its code, `socket hang up`, `connect <CODE> <ip>:<port>`).
- `ppo-dolphin-install` (`remote_zip`): to use `ppo_brawlback_inflate64::Inflate64` in place of the
  `deflate64` crate for zip method 9 (its PORT_NOTES lists it). `Inflate64::push(Some(piece))` is
  `inflater.push(piece)`, `push(None)` the end, `flush()` the Transform's flush (an error when the
  last block never came); the pieces handed back are the original's.

## How other crates use this

- Messages and files are read with `ppo_settings::js_json::parse` (V8's `JSON.parse`) into
  `JsValue`; a `match_found` / `match_probe` stays the server's own object (`MatchFound(JsObject)`,
  `MatchProbe(JsObject)`) with typed accessors, as the original casts it and hands it on.

- `ppo_brawlback_inflate64::{Inflate64, inflate64_sync, Inflate64Error}`.

## Looks wrong in the original

- `sdl_mapping.ts` `evdevDeviceNames` answers a Map filled group by group, so its `values()` are not
  in the nodes' order when one controller's nodes are apart; callers only `get` one node's name. The
  Rust answers one name per node, in the nodes' order.
- `controls.ts` `tagName` builds the name from UTF-16 units: a lone surrogate in a save's name
  never equals a name from last-tag.json. Rust reads the units with `from_utf16_lossy` (U+FFFD), so
  a tag named "\u{FFFD}" would match such a save; nothing else differs.

- `protocol.ts` `parseMatchFound` checks `input_delay_mode` with `String(value)`, so `["safe"]` passes
  and the array goes on into the ticket and the session fingerprint; `parseDolphinStatus` the same
  for `state` (`["started"]` passes, then never equals "started"). Ported as it is (`JsValue`).

- `ini_text.ts` `setIniValues` takes its sections and keys as objects, so a key that is an integer
  ("0") would be handled before the others (`Object.entries` order). The Rust takes ordered slices
  in the order the caller's literal writes them; no caller has integer keys.

- `inflate64.ts`: a stream cut inside a dynamic block can make the decoder unpack the zero bytes it
  puts in past the end as literals for ever (memory runs out: "Array buffer allocation failed" in
  the golden script). Ported as it is; such cases are left out of the golden file.
- `inflate64.ts` `Inflate64.push` after an error: the generator is finished, so the next push says
  the stream `ended` and hands out what was unpacked before the error. Ported as it is.

- `auth.ts` `SignInListener.ready`: once the listener is closed, its warm-up interval goes on ticking (doing nothing) for the rest of the process. The Rust stops it at its next tick. `ready` given a signal that is aborted already waits its whole `maxMs` (`addEventListener` on an aborted signal never fires); ported so.

- `install.ts` `discMd5` replaces the whole `discs` map with the one disc it read (`state.discs = { [disc]: ... }`), so a second disc forgets the first; ported so.

## Deviations

- `install.rs`: `BrawlbackCancelled` is an `InstallError` with code "BrawlbackCancelled" (message "Cancelled"), told apart by `is_cancelled`. In `ensureCard`'s build from the player's card, a cancel during `buildCardFromLocal` ends with card_build's `AbortError` ("This operation was aborted") where the original's progress callback throws `BrawlbackCancelled` first; both are rethrown as cancels. `latestRelease`'s look at the release page goes through `Fetch::fetch_manual` (on ppo-dolphin-install's `NodeFetch`: Node's fetch with `redirect: "manual"` through ppo-common's `node_fetch`, so the request is undici's), because that `Fetch`'s `fetch` always follows redirects. `NodeExecFile` is ppo-common's `exec_file_node` (Node's execFile: output, timeout with SIGTERM, the AbortError, error texts and codes as Node's), and `dolphin_env`'s `{ ...process.env }` is `node_spawn::process_env()` (without Windows' hidden `=C:`-like names). A batch file as the Dolphin makes Node's execFile throw (`spawn EINVAL`), which rejects `validateTicket`; here it is an error result, so `validate_ticket` answers false with that text. `readGames` answers pairs in folder order (the Map).
- `match.rs`: `node_spawn` starts the Dolphin with ppo-common's `node_spawn` (libuv's command line, environment, NUL handles, `SW_SHOWDEFAULT`, its job); `kill` is `child.kill()`, SIGTERM, and on Windows the exit is then `{ code: null, signal: "SIGTERM" }` as libuv reports it; a Windows exit code is read unsigned as Node gives it. A batch file as the Dolphin makes Node's spawn throw (`startMatch` rejects); here it is the `error` event with `spawn EINVAL`.
- Programs started, compared: spawn.json (`tests/golden/spawn.golden.ts`, Windows) runs the original's `validateTicket` and `discMd5` with ppo-common's stand-in as the Dolphin, and `spawn` with match.ts' options (`startMatch` needs a whole match), also killed; `tests/spawn.rs` compares what the program saw and each answer. With tokio's Command before, all 6 differed: the hidden variables (both execFile calls), no `STARTF_USESHOWWINDOW` (the match), and a killed match's exit was code 1 where Node's is null with SIGTERM. The status file is read one poll at a time (the original's 100 ms timer may start a read while one is running). An error from `carryOverControls` has Rust's I/O text. `read_ini_value`/`set_ini_values` are not re-exported from `match` (they are in `ini_text`).

- `auth.rs`: the listener's HTTP server is the port's own. What it answers was compared with Node's server byte for byte (`auth.json`); not compared: Node's `requestTimeout` (300 s, not ported; `headersTimeout` 60 s is, with Node's 408 answer), chunked request bodies (taken as having none), `Expect: 100-continue`, header lines split by obsolete folding. A failure to listen has Rust's error text, not Node's `listen E...`. `tryOnce`'s request is Node's `http.get` through ppo-http's `node_http` (no agent, the 25 s `timeout` on inactivity as Node's).
- `peer_ping.rs`: an IPv6 peer with a zone that is not a number is sent to with scope 0 (Node resolves the interface name). The name lookup is std's `getaddrinfo` (hints: stream sockets); Node's has no socket type; the first address is the same.

- `card_build.rs`: when one request fails for good, `Promise.all` rejects but the original's other
  workers go on fetching (and writing into the closed file) in the background; the Rust drops them
  (`try_join_all`). Nothing the caller sees differs: the answer, the error and the deleted `out` are
  the same. What an outsider could tell: Project+'s download server gets fewer range requests after a failure (the original's other workers go on asking for their runs). The local card and `out` are read and written with tokio's file (the original's
  `FileHandle` reads/writes at offsets).

- `setup.rs`: `readTestMode` throwing (a test mode that is on with a bad value) made setup.ts throw;
  setup.rs goes on with the test mode on. `watchRooms`' payload is read as JavaScript's truthiness of
  `watching` (the original hands the value on as it is; the page sends a boolean). `joinRoom` without
  an `id` sends "undefined". The page's events can't fail to send, so the original's
  `.catch(log.error)` on `brawlback_state` has nothing to log. The registry lists the channels sorted
  (setup.ts registers them in its own order). The 5 s start and the 6 h update look are tokio tasks
  (the original's timers are `unref`ed: they never keep the process alive; neither do the tasks).
  The settings manager's listeners are never taken off, as in the original (`mem::forget` of the
  `Unsubscribe`). An account file that can't be deleted has the error text of `rm` from
  `InstallError::io` (Node's `fs.rm` text was not compared).
- `brawlback.rs`: an `outdated` state's error is `String(reason)` of the compat file's reason; the
  original puts the value itself in the state (a number in a damaged state.json would be sent as a
  number). The manager golden stores every zip entry (Node's zlib and Rust's deflate write different
  bytes and the download's size is in the state) and binds the .mjs stand-in on fixed ports from 21400
  (ports the system chose timed out on this PC).
- `server_api.rs`: `NodeHttp` without a timeout gives the request a deadline of 2^31-1 ms (a JavaScript
  timer longer than that fires after 1 ms, which is what made the earlier 30-day deadline abort calls).
- `server_api.rs`: `fetch` is called with the body read whole (`HttpResponse::body`); the original
  reads it with `response.json()` (a failure is `{}`, as here) and `deleteSession` cancels it
  unread, which throws only when the body had failed already. `NodeHttp` reads the body of a
  DELETE too, so a connection that breaks while that body comes in fails `deleteSession` where
  Node's cancel would not; the callers ignore its failure. What an outsider could tell: nothing on the wire (the request is the same); Brawlback's server sees the client read a DELETE's answer to its end where Node may close the connection before it.
- `ws_client.rs`: the handshake is ppo-http's Node http, with its deviations (its PORT_NOTES: the TLS ClientHello, webpki-roots for Node's bundled list, rustls' TLS error texts, one address of a name tried; Node's `timeout` is the socket's idle time, here it covers the connection and the answer's head together, which differ only for a server that sends the head slowly in pieces). A connection error after
  the handshake is reported as `read <CODE>` (Node's text of a socket error). `onMessage` panicking is caught as the original catches a handler's throw.

(`toLowerCase` is Rust's `to_lowercase`: both full Unicode lower-casing with the final
sigma rule; their Unicode versions may differ for letters added lately.)

- Odd values added to the payload golden (2026-12-14): tools/golden/payload_cases.ts `oddSteps` (a RegExp, the
  wrapper objects, an object that contains itself) for connect's `mode`, watchRooms' `watching` and joinRoom's `id`
  and `password`, appended to the steps (the same file twice; the diff only adds 721 lines). `jsv::js_string` of a
  RegExp, a wrapper or a cycle's place is ppo-common's (it was `[object Object]`). Whether a step failed before
  the change was not run.
