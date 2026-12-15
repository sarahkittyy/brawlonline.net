# ppo-http: requests byte for byte (work package 27, first half)

Not a TypeScript module: what the original's runtime does when the main process makes a request. One
crate, one client per stack the main process uses, each writing the request line and headers as that
stack writes them, proved against the real stacks by golden runs.

| Stack in the original | Here |
|---|---|
| global `fetch` (Node 20.19.1's undici 6) | `undici::Fetch` (`fetch(url, RequestInit)` -> `Response`) |
| `http.request` / `https.request` / `http.get` | `node_http::NodeHttp` (`request(&Options)` -> `Outcome`) |
| Electron's `net.fetch` / `net.request` (Chromium 132) | `electron_net::NetSession` (`call(Api::Fetch \| Api::Request, ..)` -> `NetResponse`) |
| `AbortController`, `AbortSignal.timeout` | `signal::{AbortController, Signal}` |
| the thrown values | `error::HttpError` (`name`, `message`, `code`, `cause`) |

## Inventory: every request of the main process

From `launcher/src` without `src/renderer`, tests and golden scripts. "fetch" is Node's global fetch.

| File | Stack | Method | Headers it sets | Redirect | Body | Timeout / abort |
|---|---|---|---|---|---|---|
| `accounts/client.ts` `request` | fetch (`fetchImpl`) | the caller's (GET, POST, PUT, PATCH, DELETE) | object: `accept: application/json`, `user-agent`, the caller's `headers`, `authorization: Bearer` (with a token), `content-type` (with a body) | follow | JSON text, or a `Uint8Array` with its content type | `AbortSignal.timeout(opts.timeoutMs ?? REQUEST_TIMEOUT_MS)` |
| `social/social_client.ts` stream | fetch | GET `/v1/social/stream` | `Authorization`, `Accept: text/event-stream`, `User-Agent`, `X-Chat-Key`, `X-Chat-Kx`, `X-Chat-Kx-Sig` | follow | none | `AbortController`, aborted by an idle timer |
| `social/social_client.ts` `request` | fetch | GET, POST, PUT, DELETE | `Authorization`, `Content-Type: application/json` (with a body), `User-Agent` | follow | JSON text | `AbortSignal.timeout(10000)` |
| `spectate/spectate_client.ts` `get` | fetch | GET | `Authorization`, `User-Agent` | follow | none | none |
| `spectate/spectate_client.ts` watch | fetch | GET `/v1/live/<stream>/watch` (event stream) | `Authorization`, `Accept: text/event-stream`, `User-Agent` | follow | none | `AbortController` (idle timer) |
| `spectate/spectator_chat.ts` `request` | fetch | GET, POST | `Authorization`, `User-Agent`, `Content-Type` (with a body) | follow | JSON text | none |
| `utils/download.ts` (through `fetch_error.ts` `fetchRetrying` in its callers) | fetch | GET | `Range: bytes=<have>-` when resuming | follow | none | none |
| `dolphin/emissary/emissary.ts` | fetch (`fetchRetrying`) | GET release API; HEAD latest-release page; GET manifest; GET download | `Accept: application/vnd.github+json` + `User-Agent: BrawlOnline-Launcher` (API); `User-Agent` (others) | follow; `manual` for the HEAD | none | the install's signal for the download |
| `dolphin/project_punch/project_punch.ts` | fetch (`fetchRetrying`) | GET release API, GET download | as Emissary's | follow | none | the install's signal |
| `dolphin/install/pplus_versions.ts` `fetchBytes` | fetch | GET index, manifests, blobs | none | follow | none | the caller's signal |
| `dolphin/mods/mods_manager.ts` `fetchCodeDatabase` | fetch | GET | none | follow | none | `AbortSignal.timeout(15000)` |
| `dolphin/games/games.ts` catalog | fetch | GET | none (`cache: "no-store"` adds `pragma` and `cache-control`) | follow | none | `AbortSignal.timeout(CATALOG_TIMEOUT_MS)` |
| `dolphin/games/pack.ts` range reads (card files, saves, launcher, packs) | fetch | GET | `Range: bytes=a-b`, `User-Agent` when given | follow | none | `AbortController` (stall timer and the caller's signal) |
| `dolphin/brawlback/server_api.ts` | fetch | POST `/v1/accounts/session`, POST `/v1/test/session`, GET `/v1/account/profile`, DELETE `/v1/accounts/session`, POST `/v1/ws-ticket` | `user-agent: BrawlOnline` then `content-type: application/json` or `authorization: Bearer` | follow | JSON text; none for the ticket (so `content-length: 0`) | `AbortSignal.timeout(SESSION_TIMEOUT_MS)` for the session |
| `dolphin/brawlback/install.ts` | fetch | GET raw source files, GET releases/latest API, GET release page, GET `SHA256SUMS`, GET card download | `accept: application/vnd.github+json` (API); `Range` when resuming | follow; `manual` for the release page (the redirected address is the answer) | none | the caller's signal |
| `dolphin/brawlback/remote_zip.ts` `fetchRange`, `card_build.ts` | fetch | GET | `Range: bytes=a-b` | follow | none | the caller's signal |
| `dolphin/brawlback/auth.ts` `tryOnce` | `http.get` | GET `/` warm-up path on 127.0.0.1 | none (`agent: false`) | none | none | `timeout: WARM_UP_TRY_MS` (then destroyed) |
| `dolphin/brawlback/ws_client.ts` `openWebSocket` | `http.request` / `https.request` | GET with upgrade | `Connection: Upgrade`, `Upgrade: websocket`, `Sec-WebSocket-Key`, `Sec-WebSocket-Version: 13` | none | none | `timeout: 15000` (socket idle) |
| `dolphin/search_game_art.ts` `artBytes` | Electron `net.fetch`, default session | GET | none | follow | none | `AbortSignal.timeout(8000)` |
| `main/app_updater.ts` (electron-updater 6.8.9's `ElectronHttpExecutor`) | Electron `net.request`, partition `electron-updater` | GET feed (`latest.yml?noCache=`), GET download | `x-user-staging-id`, `User-Agent: electron-builder`, `Cache-Control: no-cache` (feed); `accept: */*`, the same two (download) | Chromium follows the feed's; the download's are taken by hand | none | none |

Not requests over the network: `game_assets/protocol.ts` and `main/app_scheme.ts` call `net.fetch` on
`file://` URLs; `main/network_diagnostics.ts` does DNS lookups and UDP STUN only;
`dolphin/install/fetch_latest_version.ts` asks nothing; `dolphin/install/pplus_builds_cli.ts` is a
development tool (not ported). WebSocket clients: the main process has no `ws` package; its only
WebSocket is `ws_client.ts`'s own, over `http(s).request` (above). The sign-in listener (`auth.ts`) is a
server, not a client (ppo-brawlback's own).

## What each stack writes (all from the golden runs)

**undici fetch** (`node_stacks.json`, 173 fetch cases): request line; `host` (the URL's: a caller's
`Host` is dropped); `connection: keep-alive` (`close` for HEAD or a caller's `Connection: close`); the
caller's headers in insertion order, the case of the first of each name, repeats joined with ", " (a
`Headers` object is taken as its list: the same); `content-type: text/plain;charset=UTF-8` for a text body
without one; then what the caller did not set: `accept: */*`, `accept-language: *`; `sec-fetch-mode: cors`
always (put in the caller's place, lower-cased, if it set one); `user-agent: node`; `pragma: no-cache` and
`cache-control: no-cache` (no-store, reload) or `cache-control: max-age=0` (no-cache); `accept-encoding:
identity` with a Range, else `gzip, deflate` (http) or `br, gzip, deflate` (https); last `content-length: N`
(also `0` for PUT, POST, PATCH, PROPFIND without a body), or `transfer-encoding: chunked` for a stream.
Refused before connecting: `connection` other than close/keep-alive, `transfer-encoding`, `keep-alive`,
`upgrade` (InvalidArgumentError), `expect` (NotSupportedError), a body on GET/HEAD, CONNECT/TRACE/TRACK,
`only-if-cached`. Method names are upper-cased only for DELETE, GET, HEAD, OPTIONS, POST, PUT ("patch"
goes out as is). Redirects: up to 20 (the 21st is `redirect count exceeded`); POST becomes GET on 301/302,
anything but GET/HEAD on 303, dropping the body and `content-encoding/-language/-location/-type`; 307/308
send the body again (a byte body that is not empty cannot be sent again: the detached ArrayBuffer TypeError; an empty one
is sent again, ppo-accounts' `wire.json` "308 on an upload of nothing"); another origin
drops `authorization`, `proxy-authorization`, `cookie`; the answer's `url` has no fragment, `redirected` is
true, `type` becomes "cors" after another origin. `manual` hands the 3xx on with its body; `error` is
`unexpected redirect`. Answers: llhttp's refusals with its codes (`HPE_INVALID_CONSTANT`, ...), a 100 is
`bad response` (also after another 1xx), a 101 with `Upgrade` and `upgrade` in `Connection` is `bad upgrade`, any
other 1xx (102, 103, 199, a bare 101; several in a row) is skipped with no body whatever its headers say, and the
answer after it is read (a 1xx and then the end of the connection: `other side closed`); a 205 has a null body and
is answered at once, its body (by length, chunked or to the end) read in the background; a status under 100 an
AssertionError; `gzip`/`x-gzip`/`deflate` (zlib or raw)/`br`
unpacked in reverse order, an unknown coding leaves the body as it came, a cut gzip ends without an error,
a damaged one is `terminated` with zlib's text and `Z_DATA_ERROR`. The Fetch standard's bad ports (undici's
`badPorts`: 1, 7, 9, ..., 4190, ..., 6679, 6697, 10080; `undici::BAD_PORTS`) are refused before connecting,
also as a redirect's target: `fetch failed`, cause `Error: bad port` ("bad port" cases). A connection is kept 4 s, or
the server's `Keep-Alive: timeout` less 2 s (the first `timeout=<digits>` anywhere in the header's values, as undici's
`/timeout=(\d+)/` reads them; none kept when that leaves nothing; at most 600 s, `keepAliveMaxTimeout`), and is not
free for a request made at once after the answer. A redirect that is followed does not wait for its body: what came
with the head is read (the connection is then free again), the rest is read in the background under the body limit.
ALPN over TLS: `http/1.1`. The 10 s connect timeout covers the TCP connection and the TLS handshake (undici
clears it at `secureConnect`): `fetch failed`, cause `ConnectTimeoutError: Connect Timeout Error (attempted
address: <host>:<port>, timeout: 10000ms)`, `UND_ERR_CONNECT_TIMEOUT` (`stalls.json`; a name with more than
one address says `attempted addresses: <ip>:<port>, ...` in Node, see Deviations). A caller's
`AbortSignal.timeout` that ends first gives its `TimeoutError` (code 23), before the answer or while the
body comes. undici's own limits (`timeouts.json`): no whole head 300 s after the request was sent (over TLS: after
the handshake) is `fetch failed`, cause `HeadersTimeoutError: Headers Timeout Error`, `UND_ERR_HEADERS_TIMEOUT`
(head bytes that come meanwhile do not start it again); 300 s without a piece of the body is `terminated` on the
body's read, cause `BodyTimeoutError: Body Timeout Error`, `UND_ERR_BODY_TIMEOUT` (each piece starts it again). Both
are undici's fast timers, on a clock that ticks every 499 ms, each tick armed when the one before has run: a tick
that wakes late makes every later one late, so on Windows (15.6 ms system timer tick) they end at 304 s, not 300
(`undici::fast_timer` counts the ticks the same way).

**Node http/https** (`node_stacks.json`, 15 cases; no time limit of its own: a request without `timeout` against a
server that stops answering was still waiting after 640 s, `timeouts.json`): the caller's headers in order and case (an array is a
line per value), `Host` (port only when not the scheme's) unless given, `Connection: close` (no agent) or
`keep-alive` (global agent, socket reused, free 5 s) unless given, `Content-Length` for a body and `0` for
methods other than GET, HEAD, DELETE, OPTIONS, TRACE, CONNECT. No ALPN. A 101 hands the socket and the bytes
after the head on (`upgrade`); answers are not unpacked, redirects not followed. Errors: `socket hang up`
(ECONNRESET), `Parse Error: <reason>` with llhttp's code, `connect ECONNREFUSED <ip>:<port>`.

**Electron net** (`electron_net.json`, 109 cases; no time limit for a head or a body that does not come: `net.fetch`
and `net.request` against a server that accepts and never answers, or sends the head and half the body, were still
waiting after 640 s, `timeouts.json`, and so is the port): Chromium 132's restricted ports (the Fetch standard's list
without 4190 and 6679, `electron_net::RESTRICTED_PORTS`) are `net::ERR_UNSAFE_PORT` before connecting, over
http and https, for both APIs, and for a redirect's target (`net.request` emits the `redirect` event first);
port 0 is `net::ERR_ADDRESS_INVALID` ("restricted port" cases; the check is before the connection, so the same
for HTTP/2, which has no case of its own). `Host`, `Connection: keep-alive`, `Content-Length` (a
body, or 0 for POST/PUT), the caller's headers (`net.fetch`: lower case, sorted, repeats joined;
`net.request`: `setHeader` order, a name set again keeps its place with the new case and value),
`Sec-Fetch-Site: none`, `Sec-Fetch-Mode: no-cors`, `Sec-Fetch-Dest: empty`, then unless set: the session's
`User-Agent`, `Accept-Encoding: gzip, deflate, br, zstd` (`identity` with a Range), `Accept-Language`
(the app's locale); `net.fetch` puts a Range after those and the session's cookies last (a Range and a cookie together were not captured: the port writes the Range first); `net.request`
neither sends nor stores cookies. Redirects: 20 (then `net::ERR_TOO_MANY_REDIRECTS`), POST to GET on
301/302, non-HEAD to GET on 303 (the body and its `Content-Type` dropped), `authorization` kept across
origins; `net.fetch` manual is `Redirect was cancelled`, error mode `Attempted to redirect, but redirect
policy was 'error'`; `net.request` emits `redirect` (status, new method, URL, the answer's headers by
lower-case name). `net.fetch`'s answer has `url` "" and `redirected` false. Errors are `net::ERR_...`
(`EMPTY_RESPONSE`, `INVALID_HTTP_RESPONSE`, `CONNECTION_REFUSED`, `CONTENT_LENGTH_MISMATCH`,
`CONTENT_DECODING_FAILED`). Chromium offers ALPN `h2, http/1.1` (and so does the port: below).
`net.fetch` types a text body without a `Content-Type` as `text/plain;charset=UTF-8` (a sorted caller header);
`net.request` does not.

**Electron net over HTTP/2** (`electron_h2.json`, 131 cases; `h2.rs`, `hpack.rs`): when the server picks h2,
the connection starts with the preface, SETTINGS `HEADER_TABLE_SIZE 65536, ENABLE_PUSH 0, INITIAL_WINDOW_SIZE
6291456, MAX_HEADER_LIST_SIZE 262144` in that order, and WINDOW_UPDATE 15663105 on stream 0; the SETTINGS ACK
goes when the server's SETTINGS are read (before or after the first HEADERS: both happen). A request is one
HEADERS (END_HEADERS, PRIORITY; END_STREAM without a body) with priority exclusive, weight 110 (IDLE), on
the latest still-open stream or 0; fields `:method`, `:authority`, `:scheme`, `:path`, then the HTTP/1.1
lines without `Host` and `Connection`, lower-cased, in the same order (content-length, the caller's,
sec-fetch-*, user-agent, accept-encoding, accept-language, range, cookie), then `priority: u=4, i`. HPACK is
quiche's: indexed when in a table, `:path` (and `:method`, `:scheme` values not in the static table) as a
literal without indexing, every other field a literal with incremental indexing, Huffman when strictly
shorter, the cookie split into its crumbs; the raw header blocks are byte for byte Chromium's in every case.
A body goes in DATA frames read in pieces of 16375 bytes, each piece split by the peer's windows (35 + 16340
when the window had 35 left). One connection per origin carries the requests (redirects on it are new
streams; three at once are streams 1, 3, 5 each depending on the one before). Answers: `statusText`/
`statusMessage` "", `httpVersion` "1.1", rawHeaders as sent, `net.fetch` joins a repeated Set-Cookie with
", " (HTTP/1.1 keeps them apart); a 1xx and trailers are dropped; a `content-length` the body does not
reach is not an error. A RST_STREAM of any code before or during the answer is `net::ERR_HTTP2_PROTOCOL_ERROR`,
except REFUSED_STREAM before the head (sent again on the same connection) and HTTP_1_1_REQUIRED (sent again
over HTTP/1.1 on a new connection offering ALPN `http/1.1` only, for that origin from then on); a GOAWAY
whose last stream is below the request's sends it again on a new connection, and after a GOAWAY the next
request takes a new connection; a frame longer than 16384 bytes ends the connection with GOAWAY (last 0,
PROTOCOL_ERROR, `Framer error: 2 (INVALID_CONTROL_FRAME).`) and `net::ERR_HTTP2_PROTOCOL_ERROR`; a connection
that ends before the answer is `net::ERR_CONNECTION_CLOSED`. An abort sends RST_STREAM CANCEL. `net.fetch`
holds back an answer whose type is missing or `text/plain` until 1024 bytes or the body's end (the network
service's type sniffing): an abort meanwhile rejects the fetch itself; with another type (`application/json`)
the answer comes at once and an abort ends its body with `AbortError: The operation was aborted`
(`ABORT_ERR`, cause `Premature close`). A server that offers only `http/1.1`, or no ALPN at all, gets the
HTTP/1.1 request of `electron_net.json`.

## Why not hyper or reqwest

hyper (and reqwest on it) stores headers in `http::HeaderMap`: names are lower-cased, a repeated name is
grouped, and hyper writes its own `host` and order; reqwest adds `accept: */*` to every request and cannot
leave it out. A server sees all of that. The request here is a byte string built as the stack builds it,
written over tokio's `TcpStream` or rustls' `TlsStream`; the answer is read by `parse.rs` (llhttp's rules).

## HTTP/2: frames written by hand, not the `h2` crate

The `h2` crate (0.4) writes the pseudo-headers as `:method, :scheme, :authority, :path` (Chromium:
`:method, :authority, :scheme, :path`), has no way to put a priority in HEADERS (Chromium sends one on every
request), takes headers through `http::HeaderMap` (grouped by name, its own order), and makes its own HPACK
choices (which fields it indexes, never Huffman-or-not by length as quiche does). A server sees each of these:
the field order and priority in its decoded frames, the HPACK choices in the header block's bytes (and in its
dynamic table). So `h2.rs` writes and reads the frames itself (one task per connection owning the write half
and the HPACK encoder, a reader task handing it frames), and `hpack.rs` is a port of quiche's `HpackEncoder`
with its default policy; `huffman.rs` is RFC 7541's code table (taken from the `h2` crate's generated copy).

## Proof

- `tests/golden/node_stacks.golden.ts` (run with `tools/golden/run.js`: the launcher's Electron as Node)
  and `tests/golden/electron_net.golden.ts` (the runner holds the server and starts the real Electron 34
  on a scratch app, without a window, which takes each case's calls over a local socket; stdin does not
  reach Electron's main process on Windows) against `tests/golden/_raw_server.ts`: a raw server on
  127.0.0.1 (the first free ports from 19240 and 19250) that records every request's bytes by connection
  and port, the ALPN list offered over TLS (a P-256 certificate made by the script), and answers with the
  case's bytes.
- `tests/golden_node.rs`, `tests/golden_electron.rs`: the same calls through this crate against
  `tests/common/mod.rs` (the server in Rust, with its own fresh certificate trusted as an extra root)
  must give the same bytes for every request (ports masked as `<pN>`), the same connection numbers (reuse),
  the same ALPN for the Node stacks, and the same answers and errors. `PPO_HTTP_CASE=<part of a name>`
  runs only the matching cases of the Node file.
- `tests/golden/electron_h2.golden.ts` runs Electron 34 the same way against `tests/golden/_h2_server.ts`: TLS
  on 127.0.0.1 (ports from 19400), h2 picked through ALPN (or http/1.1, or no ALPN, for the fallback cases),
  which records every frame the client sends decoded (the preface; type, flags, stream; SETTINGS pairs in
  order; WINDOW_UPDATE increments; HEADERS as ordered fields after its own HPACK decoder, with how each field
  was represented and the raw header block in hex; priorities; DATA lengths and bytes; RST_STREAM, GOAWAY with
  its debug text, PING) and answers each stream as the case scripts (heads, pieces, CONTINUATION, trailers,
  1xx, resets, GOAWAY, a dropped connection, bytes that are not HTTP/2). `tests/golden_h2.rs` makes the same
  calls through `NetSession` against `tests/common/h2_server.rs` (the same server in Rust, with its own HPACK
  decoder) and compares every frame (raw header blocks included, when the port is the script's 19400), the
  ALPN offered, the HTTP/1.1 fallback requests byte for byte and every answer and error. The client's SETTINGS
  ACK is compared by count per connection, not by position. `PPO_HTTP_CASE=<part of a name>` runs only the
  matching cases (in the script and in the test).
- `tests/golden/stalls.golden.ts` (Node, as node_stacks): fetch with the games catalog's init
  (`AbortSignal.timeout`, `cache: "no-store"`) against a server on 127.0.0.1:20410 that accepts and never
  writes (over https: the handshake never ends; over http: no answer) and one on 20411 that writes the head
  and half the body, with timeouts of 5 s and 15 s (shorter and longer than undici's 10 s connect timeout):
  the error's name, message, code and cause, and the seconds, rounded. Node: TimeoutError at 5 s in the three
  5 s cases; at 15 s, the handshake case is `fetch failed` with the ConnectTimeoutError above at 10 s, the
  other two TimeoutError at 15 s (the half body's from reading the body). `tests/golden_stalls.rs` gives the
  same. Before this, the port's connect timeout ended at the TCP connection, so a handshake that never ended
  gave the caller's TimeoutError at 15 s where Node gives `fetch failed` at 10 s (the games catalog's log
  line), and the cause's text had no address and timeout.
- `tests/golden/timeouts.golden.ts` (Node and Electron 34, as electron_net: the runner makes the Node calls and starts
  Electron for the `net` ones): 14 cases at once against stand-in servers on 127.0.0.1 that stall (`/<behaviour>/<case>/
  <step>`: accepted and no answer, over http and over https; a status line and then one header line at 120 s; the
  head and half the body; the same with a piece at 120 s; a 302 whose body stops; `Keep-Alive: timeout=3600` with the
  second request at 580 s and at 620 s), for 640 s (one wait of 11 minutes): each result with the seconds it took,
  `pending` for a call still waiting at the end, the requests by connection, and when the stalled redirect's
  connection closed. Node: the three heads that never come end at 304 s with the HeadersTimeoutError, the half body
  at 304 s and the one with a piece at 120 s at 424 s with the BodyTimeoutError, the redirect is followed at once on a
  new connection and the first is closed at 304 s, the connection is reused at 580 s and not at 620 s; Node's http
  and both `net` APIs, every case still waiting. `tests/golden_timeouts.rs` runs the same cases through `Fetch`,
  `NodeHttp` and `NetSession` against the same servers in Rust: `timeouts_scaled` with every limit and time 50 times
  shorter (`Fetch::with_limits_for_tests`, behind the crate's `testing` feature, which only its tests turn on; fast
  timers as plain timers; seconds compared after scaling back within 6), `timeouts_real` (`#[ignore]`, 11 minutes)
  with the real limits and fast timer, seconds within 1. Before the port the scaled test failed 7 of 14 cases (every
  undici case waited to the end, and the 620 s request reused the connection).
- `cargo test -p ppo-http`: 4 unit tests (errno names, an HPACK round trip, `keep_alive_timeouts_as_undici_reads_them`,
  `testing`'s warm-up), `golden_electron_net` (109 cases, also comparing the ALPN offered: `h2, http/1.1`),
  `golden_electron_h2` (131 cases), `golden_node_stacks` (169 cases), `only_a_held_up_connection_is_run_again`,
  `golden_stalls` (6 cases, about 55 s), `timeouts_scaled` (14 cases, 13 s; `timeouts_real` ignored),
  `refused_connect` (2 tests, Windows only, about 6 s).
- **Five runs of each golden test while other builds ran** (2026-12-14, under six rustc compile loops of this
  package and other agents' cargo processes; the probe below recorded stalls during it): `golden_node_stacks`
  5/5 passed, no case run again; `golden_electron_net` 5/5 passed, runs again: 2 (one case twice), 1, 1, 0, 1 (each a
  held-up connection: "fetch: nothing listens", "request: br", "request: redirect to a restricted port",
  "fetch: deflate (raw)"); `golden_electron_h2` 5/5 passed, none run again. Before the rule below, the same
  load failed h2 4 runs of 5 and electron 1 of 5.
- **Connections this PC holds up.** For stretches of seconds to minutes, connections to 127.0.0.1 on this PC
  time out (`connect ETIMEDOUT`, undici's 10 s `Connect Timeout Error`, `net::ERR_CONNECTION_TIMED_OUT`) or are
  reset, for every program: a Node process with its own listener (`net.connect` every 250 ms), run beside the
  tests on 2026-12-14, failed to connect (ETIMEDOUT after ~300 ms) at exactly the times the golden tests failed
  (13:54-13:58, 14:57-14:58, 15:03-15:09, 15:14 UTC), and not otherwise. The stalls came with other agents' builds
  and tests and with this package's own compile loops, but not every time; a pure CPU load did not bring them. Not
  the stand-in server: its listener (a fresh one per case, tokio's backlog of 1024) is not involved in the
  probe's failures, and the cases run one at a time. Node's own golden script, run three times under the same
  compile load, matched its file each time (no stall happened during those runs, so it shows nothing either way).
  So the three golden tests run a case again (after 5, 15, 30, 60, 120 s) only when its run differs from the
  golden case in this way alone: what reached the servers is nothing, or exactly the first part of the golden
  record (a later connection never got through), and every result that differs is such an error or a call that
  never ended (`tests/common/mod.rs`, `held_up`; the rule's own test is `only_a_held_up_connection_is_run_again`).
  Any other difference fails at once. Before collecting a case's record the tests wait (at most 5 s) for it to
  reach the golden's length (a client's last frame, such as an h2 SETTINGS ACK, reached the server after the
  300 ms pause under load, every other frame and answer equal). Each test prints how many cases were run again
  (`-- --show-output`). `golden_stalls` runs a case again (after 5, 15, 30, 60 s) only when it got `fetch
  failed` with ETIMEDOUT or ECONNRESET within 2 s; Node's script got exactly that in 3 of its 5 runs on
  2026-12-14 (`connect ETIMEDOUT` in under a second, on both of its ports), and those files were not kept.
  The kept file is the one the first and fifth runs gave alike.
- **A listener's first connection** (2026-12-14: plain Python on this PC, 2 of 40 new listeners took no first
  connection for 21 s, one took 2 s; minutes later 0 of 750). Every stand-in listener of this crate's tests and golden
  scripts is warmed before a case uses it: a connection is made and closed, a try that is not through in 2 s is given
  up and made again after 1 s (at most 30), each such try printed with its reason and counted; a connection that was
  made is waited for on the listener's side up to 30 s (it was seen to reach the listener seconds after the client had
  it) and closed there, so that it is never a server's first connection (the scripts' RawServer leaves it out by its
  port) (`ppo_http::testing::warm` for tokio listeners,
  `warm_std` for std ones, `warm_retries()` the count, which the golden tests' last line gives; `warm` in
  `_raw_server.ts` for the scripts, which say their count on stderr). Seen on 2026-12-14 evening: the real
  `timeouts_real` run's four listeners needed 9, 1, 2 and 0 tries again (each "not connected in 2 s"), a
  `cargo test -p ppo-http` 28 for the warm-up's own test and 19 in `golden_electron_h2`, and once
  `stalls.golden.ts`'s first listener 30 quick tries in a row (Node's `connect ETIMEDOUT` in about 300 ms each, before
  the pause between tries was added): the stretches hit any connection, not only a listener's first. The rules above
  for running a case again stay for connections held up later: the 620 s request of `timeouts.golden.ts` got `connect ETIMEDOUT` to a listener that
  had taken connections for ten minutes (that run's file was not kept; the script writes no file when a result shows
  a held-up connection, and `golden_timeouts.rs` runs every case again, at most three times, only when every
  difference is a call whose connection never reached the servers). The other crates' tests can use the same helper:
  `ppo_http::testing` is compiled always (it is small), only `with_limits_for_tests` needs the `testing` feature.

Making the files again: `node src-tauri/tools/golden/run.js src-tauri/crates/http/tests/golden/node_stacks.golden.ts > src-tauri/crates/http/tests/golden/node_stacks.json`
(about 2 minutes) and `node src-tauri/tools/golden/run.js src-tauri/crates/http/tests/golden/electron_net.golden.ts <empty scratch folder> > src-tauri/crates/http/tests/golden/electron_net.json`
(about 3 minutes), and `node src-tauri/tools/golden/run.js src-tauri/crates/http/tests/golden/electron_h2.golden.ts <empty scratch folder> > src-tauri/crates/http/tests/golden/electron_h2.json`
(about 4 minutes), and `node src-tauri/tools/golden/run.js src-tauri/crates/http/tests/golden/stalls.golden.ts > src-tauri/crates/http/tests/golden/stalls.json`
(about 1 minute), and `node src-tauri/tools/golden/run.js src-tauri/crates/http/tests/golden/timeouts.golden.ts <empty scratch folder> > src-tauri/crates/http/tests/golden/timeouts.json`
(about 11 minutes), from `launcher/`. Never run a golden script and `cargo test -p ppo-http` at once: they
listen on the same ports.

## How each existing client switches

ppo-http depends on no crate of the port (its socket errno names are `errno.rs`, the socket subset of
`ppo_common::node_error::code_of`), so `ppo-common` can depend on it.

Switched (package 27, 2026-12-14), each with its tests run:

| Crate | Commit | Through | Goldens that now compare the request exactly |
|---|---|---|---|
| ppo-common | 5c74cb47e, aaf0afcfb | `node_fetch::NodeFetch` over `undici::Fetch` (one global `Fetch`); `request(url, RequestInit)` adds redirect manual/error, `url`, `redirected`; `From<HttpError> for JsError` | `node_fetch.json` (each request's raw head) |
| ppo-emissary | bf679fe8d | `NodeFetch::request` (the HEAD with `Redirect::Manual`); reqwest gone | none record request heads (its fetch is stubbed) |
| ppo-dolphin-games | 5c883047c | catalog: `NoStoreFetch` (`Cache::NoStore`); packs: ppo-dolphin-install's `NodeFetch` | `games.json.gz` (the caller's headers in name case and order) |
| ppo-project-punch | eb731a201 (notes) | already ppo-common's `NodeFetch` (`Transport`) | none record request heads |
| ppo-brawlback | 227e7d781, 7287422b8 | `server_api` and `NodePageFetch` (`Redirect::Manual`) through `NodeFetch::request`; `auth.rs` warm-up through `NodeHttp` (`Agent::None`, timeout); `ws_client.rs`'s handshake through `NodeHttp` (`Agent::Global`, 15 s, `head_only`, the stream from `Outcome::Upgrade`) | `wire.json`'s handshake head (byte for byte, as before: the hand-written one was the same) |
| ppo-dolphin-mods | (no change) | its code database already goes through `NodeFetch` | - |
| ppo-dolphin-install | 02ab7c337 | `fetch::NodeFetch` is `NodeFetch::get_with` (the answer's `url` handed on); progress carries `totalBytes` | `small_files.json` (each request's lines), `pplus_release.json.gz` (as recorded), `pplus_versions.json` (as recorded, the list only put in order) |
| ppo-social | 48dd70ca6 | `undici::Fetch` (`node_fetch::global()`, or the deps' own): `request` with `Signal::timeout(10_000)`, the stream with an `AbortController` and the idle timer; the tests reach their pipe through `Fetch::with_socket_path` | `wire.json` (26 requests, each line in order and case; it failed on reqwest's lower-cased, reordered names) |
| ppo-main (update engine) | 79ca1d302 | `electron_net::NetSession` for the session "electron-updater", `Api::Request` with electron-updater's `setHeader` order; the feed `Redirect::Follow`, the download `Redirect::Manual` (the event's URL asked again by hand); `closeAllConnections` is a new session; reqwest and hyper gone | `update_engine_live.json` (heads real Electron sent; now compared line by line: it failed on reqwest's case, order, extra `accept` and missing zstd) |
| ppo-accounts | ee3604fb7 | `undici::Fetch` (`node_fetch::global()`, or `Client::with_http`'s): `Signal::timeout` for the 15 s and 5 min limits; its own redirect loop, header checks and reqwest gone | `wire.json` (each request's lines; the reqwest client already matched them; the move found the empty-PUT 308 case below) |
| ppo-spectate | 9c4f5120c | `undici::Fetch` (`node_fetch::global()`, or the deps' own): the list's GET, the watch stream with an `AbortController` (stop, idle timer, end), the chat's GET/POST; ppo-social's `fetch_client()` and reqwest gone from both crates | `client.json`, `chat.json` (each request's lines in order and case; both failed on reqwest's lower-cased, reordered names) |
| app (`host/art.rs`, ppo-dolphin's `search_game_art` host) | 2da0923ba | `AppArtHost::fetch` is `NetSession::call(Api::Fetch, url, NetCall { signal: Some(Signal::timeout(8000)), .. })` in a session with the launcher's user agent and locale (Electron's default session) | `electron_net.json`'s `net.fetch` cases (default session); no golden of the art host itself |

Every client is switched. ppo-brawlback's former `install::PageFetch` is now ppo-dolphin-install's
`Fetch::fetch_manual` (the original has one `fetchFn` for both); its `NodeFetch` answers it with Node's fetch and
`redirect: "manual"` through `NodeFetch::request`, so its requests are Node's.
ppo-game-assets' `net_fetch.rs` and ppo-database make no network requests (file:// and none).

- `ppo-common`: add `ppo-http = { path = "../http" }` and `impl From<ppo_http::HttpError> for
  fetch_error::JsError` (class TypeError when `name == "TypeError"`, else Error; text `code` and `cause`
  carried over; an AbortError/TimeoutError's numeric code dropped as JsError has none). Then
  `node_fetch::NodeFetch::fetch` becomes: one `static FETCH: OnceLock<ppo_http::undici::Fetch>`,
  `FETCH.fetch(url, RequestInit { headers: HeadersInit::List(headers), ..Default::default() })`, and
  `FetchResponse { status, status_text, headers: response.headers, body: Some(Box::new(..)) }` whose
  `chunk()` is `response.chunk()`; the `Range` -> `identity` rule and the redirect handling in
  node_fetch.rs go (the crate does both). reqwest and hyper leave ppo-common's dependencies.
- `ppo-accounts` `fetch.rs`: `fetch(http, url, method, headers, body, deadline)` becomes
  `Fetch::fetch(url, RequestInit { method, headers: HeadersInit::List(headers), body: Some(Body::Text|Bytes), signal: Some(Signal::timeout(ms)), .. })`;
  `read_body` is `response.bytes()`; `JsThrown { name, message }` is `HttpError { name, message }` (same
  texts: `fetch failed`, `terminated`, TimeoutError's). Its own redirect loop and header checks go.
- `ppo-social`, `ppo-spectate` (stream, chat, get): `Fetch` with `HeadersInit::List` in the TypeScript's
  object order, `Signal::timeout(10_000)` or an `AbortController` for the idle timers; event streams read
  with `response.chunk()`. This removes "request header names go out lower-case in hyper's order".
- `ppo-dolphin-install` (`fetch.rs`, `remote_zip.rs`, `pplus_versions.rs`, `download.rs`), `ppo-emissary`
  (`fetch.rs`, including the HEAD with `Redirect::Manual`: its own client goes), `ppo-project-punch`,
  `ppo-dolphin-games` (`games.rs` with `Cache::NoStore`, `pack.rs`), `ppo-brawlback` (`server_api.rs`,
  `install.rs` with `Redirect::Manual`: the 3xx's `location` is read from `Response::header`,
  `card_build.rs`), `ppo-dolphin-mods` (code database, `Signal::timeout(15000)`): one shared `Fetch` (the
  global dispatcher's pool) through ppo-common's `NodeFetch` or directly.
- `ppo-brawlback` `ws_client.rs`: `NodeHttp::request(&Options { headers: [Connection, Upgrade,
  Sec-WebSocket-Key, Sec-WebSocket-Version], agent: Agent::Global, timeout: Some(15 s), .. })`; an
  `Outcome::Upgrade` gives the stream and the bytes after the head for the frames; `auth.rs`'s warm-up is
  `Options { agent: Agent::None, timeout: Some(WARM_UP_TRY_MS), .. }`.
- `ppo-main` update engine (`update_engine/http.rs`): one `NetSession::new(<the launcher's user agent>,
  <app locale>, Trust::System { extra: vec![] })` for the `electron-updater` partition, `call(Api::Request,
  ..)` with the headers in electron-updater's `setHeader` order; the feed with `Redirect::Follow`, the
  download with `Redirect::Manual` (the event gives the next URL, asked again by hand as now). This removes
  its extra `accept`, the lower case and order, and the missing zstd.
- `search_game_art` (done in the app's `host/art.rs`): `NetSession` for the default session,
  `call(Api::Fetch, url, NetCall { signal: Some(Signal::timeout(8000)), .. })`.

**`head_only`** (`node_http::Options`): the answer is handed on at its head, with no body read, for a caller
that is done at the `response` event (ws_client.ts's `response.resume()` and destroy for an answer that is no
upgrade).

**A local socket** (`undici::Fetch::with_socket_path`, undici's `Agent({ connect: { socketPath } })`): every plain
connection goes to a named pipe (Windows) or Unix socket instead of the URL's host and port, with the same request
bytes; a pipe that is busy is waited for (at most 30 s, as libuv), one that is not there is `fetch failed`, cause
`connect ENOENT <path>`. A pipe opened at once is taken up when the runtime's driver reports it (its first event,
writable), as libuv reports it on its loop as a pending request before the request is written: two connections
opened one after the other are written in that order by a task that takes up what it waits for in order. For tests whose stand-in servers are behind a pipe (connections to 127.0.0.1 are held up at
times on this PC); no launcher call uses it.

## Deviations (what an outsider could tell)

- **TLS ClientHello.** rustls writes its own: cipher suites, extensions, their order, GREASE (Chromium
  sends GREASE values, rustls none), the key shares. A server that fingerprints TLS (JA3/JA4) tells the
  port from Node's OpenSSL 3.0 and from Chromium's BoringSSL. The Node stacks use ring's provider (no
  post-quantum key share, like Node 20); the Chromium one uses aws-lc-rs' (X25519MLKEM768 offered first, as
  Chrome 131+). ALPN is each stack's (`http/1.1` for fetch, none for https, `h2, http/1.1` for Chromium).
- **HTTP/2 for Electron's net** (what the golden run cannot show or does not cover):
  - TCP write timing: Chromium writes a request's frames, then reads; here a reader task reads all the time.
    Where that shows (a body held up by the server's window), the port waits 20 ms for window updates before
    sending on, which gives Chromium's DATA sizes when the server answers promptly; a slower server can see
    other DATA sizes than Chromium would send it (the bytes and order are the same).
  - The GOAWAY this side sends when the server breaks the protocol: only the frame-too-long case is compared
    (`Framer error: 2 (INVALID_CONTROL_FRAME).`); for a bad header block, a PUSH_PROMISE, a DATA before the
    head, a bad padding the port sends GOAWAY with the code and an empty debug text, Chromium its own texts.
  - Receive windows: a WINDOW_UPDATE is sent when half of the stream's (6 MB) or the connection's (15 MB)
    window has been read; Chromium also sends smaller ones after a time. No answer in the launcher comes near.
  - Chromium's PING health checks of a session that has been idle, and its closing of idle sessions, are not
    done: a connection is kept until the server ends it or the session is dropped.
  - Retries: a refused stream or one past a GOAWAY is sent again at most 3 times; a reused connection that
    closes before answering is not retried on a new one (Chromium retries a request on a session that was
    already in use).
  - The origins that asked for HTTP/1.1 are remembered in memory only (Chromium keeps them in the profile's
    Network Persistent State, with its other knowledge of servers, so after a restart it remembers them).
  - Every request is IDLE priority (weight 110, `u=4, i`): what both `net` APIs send in the launcher's calls;
    another priority (`net.request`'s `priority` option) is not offered.
  - The type sniffing that holds a `net.fetch` answer back is applied to no type and `text/plain` (proved),
    and to `application/octet-stream`, `unknown/unknown`, `application/unknown`, `*/*` and not with
    `X-Content-Type-Options: nosniff` (from Chromium's rules, not run); it is applied over HTTP/1.1 too, where
    no case of `electron_net.json` shows it.
- **Root certificates.** Node's bundled list (Node 20.19.1's copy of NSS) vs webpki-roots' (a newer copy
  of the same Mozilla list): a CA added or removed between the two is trusted by one only. TLS error texts
  are rustls' (Node: OpenSSL's text and code; Chromium: `net::ERR_CERT_...`, mapped to
  `ERR_CERT_AUTHORITY_INVALID` for every TLS failure).
- **TCP.** One address of a name is tried (Node 20's happy eyeballs tries IPv4 and IPv6 in turn with
  250 ms between them; Chromium races them); socket options and window sizes are tokio's. So for a name with
  several addresses undici's connect timeout text lists only the first (`attempted addresses: <ip>:<port>,`;
  Node lists each it tried, checked with `net.connect` and a lookup giving two addresses; a name with one
  address gives `attempted address: <name>:<port>` in both).
- **A refused connect to this computer** (`conn::libuv_tcp_connect`, `conn::libuv`). On Windows a connect that
  nobody takes is answered only after the SYN is sent again, about 2 s; libuv 1.46 (Node 20.19.1 in Electron 34)
  asks Windows 10.0.16299 and later not to send it again for a loopback address (`SIO_TCP_INITIAL_RTO` with
  `TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS`), so there `connect ECONNREFUSED` comes in about a millisecond. The
  Node stacks (`Connector::Libuv`: undici, Node http and the ws clients over it) now connect as libuv does: an
  unspecified address becomes 127.0.0.1 / ::1 (so `0.0.0.0` is ECONNREFUSED, not EADDRNOTAVAIL), an IPv6 socket
  is dual-stack, and the no-retransmission option is set for 127.0.0.0/8 and `::1` (not `::ffff:127.0.0.1`, not
  this PC's own LAN address: both take 2 s in Node too). ppo-main's UPnP exchange (`net/http1.rs`) connects the
  same way. Electron net (`Connector::Chromium`) keeps the plain connect: Chromium 132 sets no such option and its
  first refused loopback request takes about 2 s (measured). Before, every one of them took 2 s.
  `tests/golden/refused_connect.golden.ts` (`refused_connect.json`) runs Node's `net.connect`, `fetch` and
  `http.get` in the launcher's Electron as Node, and `net.fetch` / `net.request` in an Electron app, to a port
  nobody listens on at 127.0.0.1, 127.0.0.2, 127.255.255.254, ::1, 0.0.0.0, ::ffff:127.0.0.1 and this PC's own
  address, three tries each, and records each error and its time; `tests/refused_connect.rs` checks libuv's
  rules and makes the same calls through the port: a fast case must end within 250 ms, a slow one within
  Node's time -0.5 s / +1.5 s, with the same error text (it fails on the old connect: 2 s, and EADDRNOTAVAIL for
  0.0.0.0). Not modelled: Chromium's later requests to the same refused origin end sooner (0.2 to 1.8 s in the
  recording: its connect jobs are shared between requests); only the first is compared. Other systems connect
  as before (libuv sets the option on Windows only).
- **undici's `headersTimeout` and `bodyTimeout`** (ported, above). What is not the same: undici's fast timer clock
  is one per process, so where in its first tick a timer starts depends on the process's other timers; here each
  timer takes half a tick (up to 0.25 s either way). The body timer runs from the last piece read here, where undici
  counts from the last piece that arrived (a caller that reads late is given what is there before the time is checked,
  as undici's stream holds it, but a piece that arrived after undici's limit would have passed is still handed on);
  undici's timer does not fire while its parser is paused (the caller's stream full, 16 KiB unread), here a caller
  that reads nothing lets nothing be read either and the limit applies at its next read. A request body still being
  written as a stream holds undici's headers timer back unless the socket is full; here the timer covers the writing
  (the launcher's stream bodies are in memory). A followed redirect's body is read to its end in the background
  (undici stops reading it at 16 KiB and so never ends that connection). The accounts client's 5-minute signal starts
  before the connection and ends before either limit (on Windows they end at about 304 s; on a system with a finer
  timer tick undici's would end at about 300.5 s, not run), here as in Node.
- **Keep-alive timing.** undici makes a connection free again a tick after the answer; here 2 ms after
  (`Pool::settle`), which gives the golden file's connections; a request made between the two could take
  another connection than in Node. Node http's socket `timeout` is an idle timeout; here it covers the
  whole exchange (the two callers use it for the handshake only).
- **Electron net** (beyond the above): no proxy resolution (Chromium reads the system's proxy and WPAD),
  no HTTP cache, cookies in memory only (Electron's default session keeps them in the profile's Cookies
  database: the art host's cookies are sent after a restart there, not here), cookie attributes other than
  `Path`, `Domain` and `Max-Age=0` ignored; a body's `Content-Type` when `net.fetch` is given text without
  one was not captured; zstd answers are unpacked at their end, not piece by piece.
- **Errors not compared with the original:** a name that does not resolve (Node's `getaddrinfo ENOTFOUND
  <host>`, Chromium's `net::ERR_NAME_NOT_RESOLVED`, are written, not run: any name that does not resolve
  locally makes the resolver ask the network's DNS server, which a golden run may not contact); `read
  ECONNRESET` in the middle of a body. (undici's connect timeout text is now proved, over a TLS handshake
  that never ends: `stalls.json`.) (brotli's error is now proved:
  `Decompression failed` with `ERR_PADDING_2`, `ERR_CL_SPACE`, ...: `node_stacks.json`, "damaged br", "br
  with a damaged middle"; a cut brotli stream ends without an error, "br cut short".)

## Not covered by the golden runs

- (Proved now: `net.request` after a 308, over plain HTTP/1.1 in `electron_net.json`, over TLS HTTP/1.1 and
  HTTP/2 in `electron_h2.json`; the request is sent again with its method and body, as after a 307. The
  earlier run where it never finished was not seen again.)
- Answers with `Transfer-Encoding` and `Content-Length` together, obsolete line folding, a gzip of several
  members: llhttp's lenient flags were not explored.
- A server that never accepts the TCP connection (SYNs dropped). On Windows a listener on 127.0.0.1 whose
  backlog is full refuses at once (checked: a Python listener with `listen(0)` and 400 pending connects; Node's
  fetch got `connect ECONNREFUSED` in under a second), loopback traffic passes the Windows firewall, and an
  address that drops SYNs would be off this PC. undici's connect timeout is the same timer for TCP and TLS
  (one `setupConnectTimeout` cleared at `connect` or `secureConnect`), so the TLS case stands for it, and the
  port uses one deadline for both; the TCP-only path was not run against Node.
- The stalls through Node's http/https (`NodeHttp`) and Electron's net: not run (no launcher call of them meets
  a stalled server with a timer of its own besides `auth.rs`'s warm-up and `ws_client`'s socket timeout).

## What is left (with the next step)

1. (done) HTTP/2 for `electron_net`: above, proved by `electron_h2.json`.
2. (done) Every client goes through this crate. (done) ppo-brawlback's `install::PageFetch` is
   folded into a default method `fetch_manual(url)` on `ppo_dolphin_install::fetch::Fetch` (overridden by its
   `NodeFetch` with `Redirect::Manual`, by `WithLocalFiles` and brawlback's `LocalFiles` by delegation);
   `latest_release` takes the one `Fetch` and `BrawlbackOptions::page_fetch` is gone. A golden of the art host's own
   request (the app's `AppArtHost` beside real Electron's `net.fetch`) would also be new.
3. (done) `ppo-main`'s update engine through `NetSession`.
4. Within this crate, if wanted: HTTP/2 cases for a server's SETTINGS other than
   `MAX_CONCURRENT_STREAMS 100` (a smaller header table, a larger frame size, a stream limit of 1 with three
   requests at once) and for answers large enough to need this side's WINDOW_UPDATEs (over 3 MB), each a case
   in `electron_h2.golden.ts` and the same in `tests/common/h2_server.rs`. Also an h2 case for a restricted
   port (the check is before the connection, so it is the HTTP/1.1 one's).
5. (done) undici's `headersTimeout`/`bodyTimeout` (300 s), the keep-alive threshold (2 s, it was 1 s here) and cap
   (600 s): `timeouts.json`, `node_stacks.json`'s three Keep-Alive cases.
6. (done) A 1xx before the answer and a 205's body through undici fetch: `node_stacks.json`'s last 19 cases (103, 102,
   several, 199, 100 after and before a 103, a 1xx then a pause, a 1xx then the end, a 1xx with a length, a 1xx on a
   kept connection, 101 with and without upgrade headers; 205 with a body, a length of 0, chunked, to the end, after a
   pause, kept alive). Left: undici starts its headers timer again at each skipped 1xx (`this.timeout.refresh()`),
   ported as read in its source, not run (it takes 5 minutes); Electron's `net` meeting the same answers was not run
   (`electron_net.golden.ts` starts Electron as an app): over HTTP/1.1 the port hands a 1xx on as the answer, which
   Chromium is not known to do; Node's `http` module (an `information` event, then the answer) has no 1xx case.

## Needs from others

- `Cargo.lock` gains `ruzstd` (and this crate's entry): not committed here (the coordinator commits it).
- The workspace `Cargo.toml` needs no line: its members are `crates/*`.
