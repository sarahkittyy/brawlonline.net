# ppo-http

The launcher's HTTP client. Every request goes out as one of three client stacks writes it: Node's global
`fetch` (Node 20.19.1's undici 6), Node's `http`/`https` modules, and Chromium's network stack (Chromium 132)
with its two request APIs `net.fetch` and `net.request`. Servers and third parties see these bytes (the
update feed sees electron-builder's user agent), so the request line, the headers (names' case, order, the
defaults each stack adds), the body framing, redirects, content codings, connection reuse and error texts are
each stack's own.

| Stack | Type |
|---|---|
| Node's global `fetch` (undici) | `undici::Fetch` (`fetch(url, RequestInit)` -> `Response`) |
| `http.request` / `https.request` / `http.get` | `node_http::NodeHttp` (`request(&Options)` -> `Outcome`) |
| Chromium's `net.fetch` / `net.request` | `electron_net::NetSession` (`call(Api::Fetch \| Api::Request, ..)` -> `NetResponse`) |
| `AbortController`, `AbortSignal.timeout` | `signal::{AbortController, Signal}` |
| what a call throws | `error::HttpError` (`name`, `message`, `code`, `cause`) |

Most of the launcher's requests (accounts, social, spectate, downloads, Emissary, Project Punch, the games
catalog and packs, Brawlback's server API and install, the code database) go through `undici::Fetch`, most of
them by ppo-common's `NodeFetch`. Brawlback's sign-in warm-up (`http.get` with `agent: false`) and its
WebSocket handshake (`Connection: Upgrade`) go through `NodeHttp`. The game art search uses `net.fetch` in the
default session, the update engine `net.request` in its own session. ppo-http depends on no other crate of the
launcher (its socket error names are `errno.rs`), so ppo-common can be built on it.

## What each stack writes

**undici fetch** (`node_stacks.json`): the request line; `host` (the URL's: a caller's `Host` is dropped);
`connection: keep-alive` (`close` for HEAD or a caller's `Connection: close`); the caller's headers in
insertion order, the case of the first of each name, repeats joined with ", " (a `Headers` object is taken as
its list: the same); `content-type: text/plain;charset=UTF-8` for a text body without one; then what the
caller did not set: `accept: */*`, `accept-language: *`; `sec-fetch-mode: cors` always (put in the caller's
place, lower-cased, if it set one); `user-agent: node`; `pragma: no-cache` and `cache-control: no-cache`
(no-store, reload) or `cache-control: max-age=0` (no-cache); `accept-encoding: identity` with a Range, else
`gzip, deflate` (http) or `br, gzip, deflate` (https); last `content-length: N` (also `0` for PUT, POST, PATCH,
PROPFIND without a body), or `transfer-encoding: chunked` for a stream.

- Refused before connecting: `connection` other than close/keep-alive, `transfer-encoding`, `keep-alive`,
  `upgrade` (InvalidArgumentError), `expect` (NotSupportedError), a body on GET/HEAD, CONNECT/TRACE/TRACK,
  `only-if-cached`; the Fetch standard's bad ports (`undici::BAD_PORTS`), also as a redirect's target: `fetch
  failed`, cause `Error: bad port`. Method names are upper-cased only for DELETE, GET, HEAD, OPTIONS, POST,
  PUT ("patch" goes out as is).
- Redirects: up to 20 (the 21st is `redirect count exceeded`); POST becomes GET on 301/302, anything but
  GET/HEAD on 303, dropping the body and `content-encoding/-language/-location/-type`; 307/308 send the body
  again (a byte body that is not empty cannot be sent again: the detached ArrayBuffer TypeError; an empty one
  is sent again); another origin drops `authorization`, `proxy-authorization`, `cookie`; the answer's `url`
  has no fragment, `redirected` is true, `type` becomes "cors" after another origin. `manual` hands the 3xx
  on with its body; `error` is `unexpected redirect`. A redirect that is followed does not wait for its body:
  what came with the head is read (the connection is then free again), the rest is read in the background.
- Answers: llhttp's refusals with its codes (`HPE_INVALID_CONSTANT`, ...); a 100 is `bad response` (also
  after another 1xx); a 101 with `Upgrade` and `upgrade` in `Connection` is `bad upgrade`; any other 1xx is
  skipped with no body whatever its headers say, and the answer after it is read; a 205 has a null body and is
  answered at once, its body read in the background; a status under 100 is an AssertionError.
  `gzip`/`x-gzip`/`deflate` (zlib or raw)/`br` are unpacked in reverse order, an unknown coding leaves the
  body as it came, a cut gzip or brotli stream ends without an error, a damaged one is `terminated` with
  zlib's text and `Z_DATA_ERROR` (brotli: `Decompression failed` with its code).
- Connections: ALPN over TLS is `http/1.1`. One is kept 4 s, or the server's `Keep-Alive: timeout` less 2 s
  (the first `timeout=<digits>` anywhere in the header's values, as undici's `/timeout=(\d+)/` reads them;
  none kept when that leaves nothing; at most 600 s, `keepAliveMaxTimeout`), and it is free again 2 ms after
  the answer (undici: a tick after), not for a request made at once.
- Time limits: the 10 s connect timeout covers the TCP connection and the TLS handshake: `fetch failed`,
  cause `ConnectTimeoutError: Connect Timeout Error (attempted address: <host>:<port>, timeout: 10000ms)`,
  `UND_ERR_CONNECT_TIMEOUT` (a name with several addresses says `attempted addresses: <ip>:<port>,
  <ip>:<port>`). A name's addresses are tried in the resolver's order, IPv6 and IPv4 in turns, the next when one
  fails or 250 ms after it (Node's `autoSelectFamily`, but a slow one is not given up). A caller's `AbortSignal.timeout` that ends first gives
  its `TimeoutError` (code 23), before the answer or while the body comes. No whole head 300 s after the
  request was sent (over TLS: after the handshake) is `fetch failed`, cause `HeadersTimeoutError: Headers
  Timeout Error`, `UND_ERR_HEADERS_TIMEOUT`; 300 s without a piece of the body is `terminated` on the body's
  read, cause `BodyTimeoutError: Body Timeout Error`, `UND_ERR_BODY_TIMEOUT` (the timer runs from the last
  piece read). Both run on undici's fast timer clock, which ticks every 499 ms, each tick armed when the one
  before has run: on Windows (15.6 ms system tick) they end at 304 s, not 300 (`undici::fast_timer` counts the
  ticks the same way).
- `undici::Fetch::with_socket_path` (undici's `connect: { socketPath }`) sends every plain connection to a
  named pipe or Unix socket with the same request bytes; a busy pipe is waited for (at most 30 s), a missing
  one is `fetch failed`, cause `connect ENOENT <path>`. Only tests use it.

**Node http/https** (`node_stacks.json`): the caller's headers in order and case (an array is a line per
value), `Host` (port only when not the scheme's) unless given, `Connection: close` (no agent) or
`keep-alive` (global agent, socket reused, free 5 s) unless given, `Content-Length` for a body and `0` for
methods other than GET, HEAD, DELETE, OPTIONS, TRACE, CONNECT. No ALPN. No time limit of its own: the
socket `timeout` option ends the exchange with `Outcome::Timeout` (here it covers the whole exchange; the two
callers use it for the handshake only). A 101 hands the socket and the bytes after the head on (`upgrade`);
answers are not unpacked, redirects not followed. `head_only` hands the answer on at its head, with no body
read, for a caller that is done there (the WebSocket handshake's answer that is no upgrade). Errors: `socket
hang up` (ECONNRESET), `Parse Error: <reason>` with llhttp's code, `connect ECONNREFUSED <ip>:<port>`.

**Chromium net over HTTP/1.1** (`chromium_net.json`): `Host`, `Connection: keep-alive`, `Content-Length` (a
body, or 0 for POST/PUT), the caller's headers (`net.fetch`: lower case, sorted, repeats joined;
`net.request`: `setHeader` order, a name set again keeps its place with the new case and value),
`Sec-Fetch-Site: none`, `Sec-Fetch-Mode: no-cors`, `Sec-Fetch-Dest: empty`, then unless set: the session's
`User-Agent`, `Accept-Encoding: gzip, deflate, br, zstd` (`identity` with a Range), `Accept-Language` (the
app's locale); `net.fetch` puts a Range after those and the session's cookies last (a Range is written
before a cookie); `net.request` neither sends nor stores cookies. `net.fetch` types a text body without a
`Content-Type` as `text/plain;charset=UTF-8` (a sorted caller header); `net.request` does not.

- Chromium 132's restricted ports (the Fetch standard's list without 4190 and 6679,
  `electron_net::RESTRICTED_PORTS`) are `net::ERR_UNSAFE_PORT` before connecting, over http, https and
  HTTP/2, for both APIs and for a redirect's target (`net.request` emits the `redirect` event first); port 0
  is `net::ERR_ADDRESS_INVALID`.
- Redirects: 20 (then `net::ERR_TOO_MANY_REDIRECTS`), POST to GET on 301/302, non-HEAD to GET on 303 (the
  body and its `Content-Type` dropped), `authorization` kept across origins; `net.fetch` manual is `Redirect
  was cancelled`, error mode `Attempted to redirect, but redirect policy was 'error'`; `net.request` emits
  `redirect` (status, new method, URL, the answer's headers by lower-case name), and after a 307 or 308 sends
  the request again with its method and body. `net.fetch`'s answer has `url` "" and `redirected` false.
- Errors are `net::ERR_...` (`EMPTY_RESPONSE`, `INVALID_HTTP_RESPONSE`, `CONNECTION_REFUSED`,
  `CONTENT_LENGTH_MISMATCH`, `CONTENT_DECODING_FAILED`; every TLS failure `CERT_AUTHORITY_INVALID`). No time
  limit for a head or a body that does not come.
- No proxy resolution, no HTTP cache; cookies are kept in memory only and of their attributes only `Path`,
  `Domain` and `Max-Age=0` are read; zstd answers are unpacked at their end. A connection is kept until the
  server ends it or the session is dropped (no PING health checks, no closing of idle sessions).

**Chromium net over HTTP/2** (`chromium_h2.json`; `h2.rs`, `hpack.rs`): ALPN offers `h2, http/1.1`. When the
server picks h2, the connection starts with the preface, SETTINGS `HEADER_TABLE_SIZE 65536, ENABLE_PUSH 0,
INITIAL_WINDOW_SIZE 6291456, MAX_HEADER_LIST_SIZE 262144` in that order, and WINDOW_UPDATE 15663105 on stream
0; the SETTINGS ACK goes when the server's SETTINGS are read (before or after the first HEADERS: both happen).

- A request is one HEADERS (END_HEADERS, PRIORITY; END_STREAM without a body) with priority exclusive, weight
  110 (IDLE, `u=4, i`: every request of the launcher), on the latest still-open stream or 0; fields `:method`,
  `:authority`, `:scheme`, `:path`, then the HTTP/1.1 lines without `Host` and `Connection`, lower-cased, in
  the same order, then `priority: u=4, i`.
- HPACK is quiche's `HpackEncoder` with its default policy (`hpack.rs`): indexed when in a table, `:path` (and
  `:method`, `:scheme` values not in the static table) as a literal without indexing, every other field a
  literal with incremental indexing, Huffman when strictly shorter, the cookie split into its crumbs.
  `huffman.rs` is RFC 7541's code table.
- A body goes in DATA frames read in pieces of 16375 bytes, each piece split by the peer's windows (35 + 16340
  when the window had 35 left). The writer waits 20 ms for window updates before sending on when the
  server's window holds the body up. A WINDOW_UPDATE is sent when half of a stream's (6 MB) or the
  connection's (15 MB) window has been read.
- One connection per origin carries the requests (redirects on it are new streams; three at once are streams
  1, 3, 5, each depending on the one before).
- Answers: `statusText`/`statusMessage` "", `httpVersion` "1.1", rawHeaders as sent, `net.fetch` joins a
  repeated Set-Cookie with ", " (HTTP/1.1 keeps them apart); a 1xx and trailers are dropped; a
  `content-length` the body does not reach is not an error.
- A RST_STREAM of any code before or during the answer is `net::ERR_HTTP2_PROTOCOL_ERROR`, except
  REFUSED_STREAM before the head (sent again on the same connection) and HTTP_1_1_REQUIRED (sent again over
  HTTP/1.1 on a new connection offering ALPN `http/1.1` only, for that origin from then on, in memory). A
  GOAWAY whose last stream is below the request's sends it again on a new connection (at most 3 times), and
  after a GOAWAY the next request takes a new connection. A frame longer than 16384 bytes ends the connection
  with GOAWAY (last 0, PROTOCOL_ERROR, `Framer error: 2 (INVALID_CONTROL_FRAME).`) and
  `net::ERR_HTTP2_PROTOCOL_ERROR`; for other protocol breaks the GOAWAY has the code and an empty debug text.
  A connection that ends before the answer is `net::ERR_CONNECTION_CLOSED`. An abort sends RST_STREAM CANCEL.
- `net.fetch` holds back an answer whose type is missing, `text/plain`, `application/octet-stream`,
  `unknown/unknown`, `application/unknown` or `*/*` (not with `X-Content-Type-Options: nosniff`) until 1024
  bytes or the body's end (the network service's type sniffing, over HTTP/1.1 too): an abort meanwhile rejects
  the fetch itself; with another type the answer comes at once and an abort ends its body with `AbortError:
  The operation was aborted` (`ABORT_ERR`, cause `Premature close`).
- A server that offers only `http/1.1`, or no ALPN at all, gets the HTTP/1.1 request.

## Connections and TLS

- TLS is rustls: its own ClientHello (no GREASE). The Node stacks use ring's provider and Node's bundled
  Mozilla roots (webpki-roots); Chromium net uses aws-lc-rs' provider (X25519MLKEM768 offered first) and the
  system's certificate verifier, falling back to the Mozilla roots on a system without a certificate store.
- One address of a name is tried.
- A refused connect to this computer (`conn::libuv_tcp_connect`). On Windows a connect that nobody takes is
  answered only after the SYN is sent again, about 2 s. libuv 1.46 asks Windows 10.0.16299 and later not to
  send it again for a loopback address (`SIO_TCP_INITIAL_RTO` with `TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS`),
  so there `connect ECONNREFUSED` comes in about a millisecond. The Node stacks (`Connector::Libuv`) connect
  as libuv does: an unspecified address becomes 127.0.0.1 / ::1 (so `0.0.0.0` is ECONNREFUSED, not
  EADDRNOTAVAIL), an IPv6 socket is dual-stack, and the no-retransmission option is set for 127.0.0.0/8 and
  `::1` (not `::ffff:127.0.0.1`, not this PC's own LAN address). ppo-main's UPnP exchange connects the same
  way. Chromium net (`Connector::Chromium`) keeps the plain connect: Chromium 132 sets no such option, and its
  first refused loopback request takes about 2 s. Other systems connect as the system does.

## Why not hyper, reqwest or the h2 crate

hyper (and reqwest on it) stores headers in `http::HeaderMap`: names are lower-cased, a repeated name is
grouped, and hyper writes its own `host` and order; reqwest adds `accept: */*` to every request and cannot
leave it out. A server sees all of that. The request here is a byte string built as the stack builds it,
written over tokio's `TcpStream` or rustls' `TlsStream`; the answer is read by `parse.rs` (llhttp's rules).

The `h2` crate (0.4) writes the pseudo-headers as `:method, :scheme, :authority, :path` (Chromium:
`:method, :authority, :scheme, :path`), has no way to put a priority in HEADERS (Chromium sends one on every
request), takes headers through `http::HeaderMap` (grouped by name, its own order), and makes its own HPACK
choices. A server sees each of these. So `h2.rs` writes and reads the frames itself: one task per connection
owns the write half and the HPACK encoder, and a reader task hands it frames.

## Tests

The files in `tests/golden` are recordings of the real stacks on Windows 10.0.22631: Node 20.19.1's own
`fetch` and `http`/`https`, and Chromium 132's network stack (through Electron 34's `net` module), each
against stand-in servers on 127.0.0.1 that record every request's bytes by connection and port, the ALPN
offered and, for HTTP/2, every frame decoded with the raw header blocks. Nothing in this repository makes them
again; the tests make the same calls through this crate against the same servers in Rust (`tests/common`):

- `golden_node` (`node_stacks.json`): every request's bytes (ports masked as `<pN>`), the connection numbers
  (reuse), the ALPN offered, and what each call gave. `PPO_HTTP_CASE=<part of a name>` runs only the matching
  cases.
- `golden_chromium` (`chromium_net.json`): the same for `net.fetch` in a default session and `net.request` in
  the updater's session; the cases run in order on one pair of sessions (a cookie set in one is sent in the
  next).
- `golden_h2` (`chromium_h2.json`): every frame the client sent (raw header blocks compared when the test's
  first port is the recording's, 19400), the ALPN offered, the HTTP/1.1 fallback requests byte for byte and
  every answer and error. The client's SETTINGS ACK is compared by count per connection, not by position.
  `PPO_HTTP_CASE` works here too.
- `golden_stalls` (`stalls.json`, about 55 s): fetch with the games catalog's init against servers on 20410
  and 20411 that never write or stop halfway, with 5 s and 15 s timeouts: the error, its cause and the
  seconds.
- `golden_timeouts` (`timeouts.json`): undici's headers, body and keep-alive limits, and the other stacks
  against the same stalled servers (no limit in the 640 s of the recording). `timeouts_scaled` runs every
  limit and time 50 times shorter (`Fetch::with_limits_for_tests`, behind the `testing` feature, which only
  this crate's tests turn on), about 13 s; `timeouts_real` is `#[ignore]` (11 minutes):
  `cargo test -p ppo-http --test golden_timeouts -- --ignored --nocapture`.
- `refused_connect` (Windows only, `refused_connect.json`): libuv's rules and how long a refused connect takes
  through each stack.
- `socket_path` (Windows only): a request over a named pipe.

`golden_node`, `golden_chromium`, `golden_h2` and `golden_stalls` are `#[ignore]` (each takes 1 to 3 minutes,
together most of the launcher's test time): run them after a change to this crate's requests, connections or
time limits, `cargo test -p ppo-http -- --ignored`.

The stand-in servers listen from ports 19240, 19250, 19400 and 20410: run one `cargo test -p ppo-http` at a
time.

**Connections this PC holds up.** For stretches of seconds to minutes, connections to 127.0.0.1 on this PC
time out (`connect ETIMEDOUT`, `Connect Timeout Error`, `net::ERR_CONNECTION_TIMED_OUT`) or are reset, for
every program (a Node process with its own listener failed at the same times as the tests), most often while
other builds run. So the golden tests run a case again (after 5, 15, 30, 60, 120 s) only when it differs from
the recording in this way alone: what reached the servers is nothing, or exactly the first part of the
recording, and every result that differs is such an error or a call that never ended (`tests/common/mod.rs`,
`held_up`; the rule's own test is `only_a_held_up_connection_is_run_again`). Any other difference fails at
once. Before collecting a case's record the tests wait (at most 5 s) for it to reach the recording's length.
Each test prints how many cases were run again (`-- --show-output`). `golden_stalls` runs a case again only
when it got `fetch failed` with ETIMEDOUT or ECONNRESET within 2 s; `golden_timeouts` runs every case again,
at most three times, only when every difference is a call whose connection never reached the servers.

**A listener's first connection** is at times not taken for seconds. Every stand-in listener is warmed before
a case uses it (`ppo_http::testing::warm` for tokio listeners, `warm_std` for std ones): a connection is made
and closed, a try that is not through in 2 s is given up and made again after 1 s (at most 30), and the
count (`warm_retries()`) is on each golden test's last line. Other crates' tests can use the same helpers:
`ppo_http::testing` is always compiled (it is small); only `with_limits_for_tests` needs the `testing`
feature.
