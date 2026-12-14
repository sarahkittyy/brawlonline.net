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
6. `server_api`, `ws_client` - done; `auth` (the sign-in listener) - left
7. `peer_ping` (UDP), `match` (the child process, its files)
8. `install` (the emulator's tree, its release zip through `ppo-dolphin-install::remote_zip`)
9. `brawlback` (the manager), `transition_window` (logic + a trait the app implements)
10. `ipc` + `setup` (endpoints; golden of the real setup.ts with stubs), `testing` (the stand-in
    server, for the Rust tests)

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
| `card_build.ts` | `src/card_build.rs` (fetch is `ppo_dolphin_install::fetch::Fetch`, the signal its `AbortSignal`) | 7 / 9 (the 2 cases of install.ts' `ensureCard` come with install) | `card_build.json`: `blockRuns` over 11 index lists and block sizes; `buildCardFromLocal` over 22 cards (changed in 0 to more than half the blocks, odd and whole block sizes, runs longer than a request, the release replaced, cut short, cut before the block, missing, no or a short local card, hash lists too long/short, 4- and 32-byte hashes, cancelled): the answer or error text, the requests, the copy progress, the download progress' first/last/count, the log, the card written |
| `pplus_card_blocks.ts` | `src/pplus_card_blocks.rs` + `src/pplus_card_blocks.bin` (the base64 decoded: 64,000 bytes, SHA-256 896da4ad...) | 1 / 1 (in card_build) | - |
| `server_api.ts` | `src/server_api.rs` (the injected `fetch` is the trait `HttpFetch`; `NodeHttp` is Node's, through `ppo_accounts::fetch`) | 2 / 2 (auth.test.ts' "server address and accounts") | `wire.json`: `httpBase`/`isLocalServer` over 23 addresses (ports, IPv6, IDN, user info, bad ones with "Invalid URL"), `accountFrom` over 15 values; every call of `BrawlbackServerApi` (7) over 17 answers (statuses, bodies that are not JSON or not objects, a BOM, 204, thrown fetches, a body that fails) on 3 servers: the requests (URL, method, headers in order, body, whether a timeout is set) and the answer or the error's class, text and `why` |
| `ws_client.ts` | `src/ws_client.rs` | 2 / 2 (auth.test.ts' "WebSocket frames") | `wire.json`: frame heads of 8 lengths, `decodeFrames` over 15 inputs x 3 limits; `openWebSocket` against a stand-in server in 14 scenarios (messages in pieces with ping, binary, invalid UTF-8, close frames, the server dropping, a frame too long, an unknown opcode, path and query, a bad accept, 404, silence with the timeout, a socket closed at once, not ws:, nothing listening): the handshake request byte for byte, the frames the client sent, the messages and close reasons, or the error text |
| `auth.ts` | `src/auth.rs` (the listener is an HTTP/1.1 server of its own, written to answer as Node's `http.createServer`) | 6 / 6 (auth.test.ts' sign-in describe) | `auth.json`: `authorizeUrl` over 4 inputs (odd text, empty, own client id), `readCallback` over 31 request targets (repeated, empty and escaped parameters, dot segments, absolute and scheme-relative targets, fragments, bad escapes), the listener's answer byte for byte (Date masked) and whether it closed the connection for 23 raw requests (warm-up, 404, redirect, page, HEAD, POST with a body, pipelined, HTTP/1.0 with and without keep-alive, HTTP/2.0, no Host, bad request lines and headers) |
| `peer_ping.ts` | `src/peer_ping.rs` | 1 / 1 (auth.test.ts' connection check) | `auth.json`: `summarize` over 48 sample sets (8 made, 40 random; empty lists give NaN), `splitHostPort` over 17 addresses, `runPeerPing` over 4 addresses that fail before a socket and 6 scenarios against a stand-in rendezvous and peer on 127.0.0.1 (the register packet byte for byte, how many, the pings sent, the pongs answered to good and bad pings, the result; a manifest with own, named, duplicate, silent and unanswering players; no samples; the manifest never sent; cancelled while registering and while measuring) |
| `testing.ts` | `src/testing.rs` | - | `saveWithTags` only so far (`makeZip`, the stand-in server and `until` come with install/brawlback) |
| `types.ts` | `src/types.rs` | - | - (the state's struct comes with the manager's port: `installed` and `match` are spread copies of the manager's own objects) |

## What is left

Everything from `match` on (see the order above): `match.ts`,
`install.ts`, `brawlback.ts` (the manager), `transition_window.ts`, `ipc.ts`, `setup.ts`, the rest of
`testing.ts`, and the state struct of `types.ts`. Tests not yet ported: `match.test.ts`, `brawlback.test.ts`, `updates.test.ts`,
`card_build.test.ts`' two `ensureCard` cases, and the controls cases of `brawlback.test.ts` if any. `brawlback.e2e.test.ts` is not part of the normal test run (it needs
`BRAWLBACK_E2E=1`, Brawlback's real release, a card and a disc, and starts two real Dolphins): it is
not to be ported as a test that runs; `updates.test.ts` runs in the normal run (install.ts'
`releaseSettings`, `latestRelease`, `platformPackage`, `isReleaseAsset`, `checkedSettings`).

## Needs from others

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

## Deviations

- `auth.rs`: the listener's HTTP server is the port's own. What it answers was compared with Node's server byte for byte (`auth.json`); not compared: Node's `requestTimeout` (300 s, not ported; `headersTimeout` 60 s is, with Node's 408 answer), chunked request bodies (taken as having none), `Expect: 100-continue`, header lines split by obsolete folding. A failure to listen has Rust's error text, not Node's `listen E...`. `tryOnce`'s 25 s limit is on the whole try (Node's: on inactivity; the listener answers at once, so the same).
- `peer_ping.rs`: an IPv6 peer with a zone that is not a number is sent to with scope 0 (Node resolves the interface name). The name lookup is std's `getaddrinfo` (hints: stream sockets); Node's has no socket type; the first address is the same.

- `card_build.rs`: when one request fails for good, `Promise.all` rejects but the original's other
  workers go on fetching (and writing into the closed file) in the background; the Rust drops them
  (`try_join_all`). Nothing the caller sees differs: the answer, the error and the deleted `out` are
  the same. The local card and `out` are read and written with tokio's file (the original's
  `FileHandle` reads/writes at offsets).

- `server_api.rs`: `fetch` is called with the body read whole (`HttpResponse::body`); the original
  reads it with `response.json()` (a failure is `{}`, as here) and `deleteSession` cancels it
  unread, which throws only when the body had failed already. `NodeHttp` reads the body of a
  DELETE too, so a connection that breaks while that body comes in fails `deleteSession` where
  Node's cancel would not; the callers ignore its failure.
- `ws_client.rs`: wss:// checks the server's certificate with the system's store
  (rustls-platform-verifier); Node checks it against its own bundled list. A connection error after
  the handshake is reported as `read <CODE>` (Node's text of a socket error); TLS errors have
  rustls' texts. `onMessage` panicking is caught as the original catches a handler's throw.

(`toLowerCase` is Rust's `to_lowercase`: both full Unicode lower-casing with the final
sigma rule; their Unicode versions may differ for letters added lately.)
