/**
 * Node's own request stacks in the launcher's Electron (34, Node 20.19.1): the global `fetch` (undici) and the
 * `http`/`https` modules, against a raw server on 127.0.0.1 that records each request's bytes. For every case:
 * what was asked (the calls), what the server answered (bytes), and what arrived there (each request's bytes,
 * by connection), the ALPN protocols offered over TLS, and what each call gave (the answer or the error).
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/http/tests/golden/node_stacks.golden.ts > src-tauri/crates/http/tests/golden/node_stacks.json
 */
import http from "http";
import https from "https";
import net from "net";
import zlib from "zlib";

import type { Answer } from "./_raw_server";
import { describe, freePorts, RawServer, testCertificate } from "./_raw_server";

net.setDefaultAutoSelectFamily(false);
process.env.NODE_TLS_REJECT_UNAUTHORIZED = "0";
// (the warning Node prints for the line above goes to stderr)

type Body = { kind: "text" | "bytes" | "stream"; data?: string; chunks?: string[] };
type FetchCall = {
  method?: string;
  path: string;
  port?: number;
  /** A port of its own (not one of the server's): the bad ports. */
  at?: number;
  headers?: [string, string][];
  headersAs?: "array" | "object" | "headers";
  body?: Body;
  redirect?: "follow" | "manual" | "error";
  cache?: string;
  timeoutMs?: number;
  abortMs?: number;
  /** "text" (the default): read the body; "none": leave it. */
  read?: "text" | "none";
  /** A pause before this call. */
  waitMs?: number;
  /** Say whether fetch answered at once (under 500 ms) or later. */
  timed?: boolean;
  /** Say whether the answer's body is null. */
  nullCheck?: boolean;
};
type HttpCall = {
  module: "http" | "https";
  method?: string;
  path: string;
  port?: number;
  headers?: [string, string | string[]][];
  agent?: "none" | "global";
  timeout?: number;
  body?: string;
  waitMs?: number;
};
type Case = {
  name: string;
  stack: "fetch" | "http";
  tls?: boolean;
  calls: (FetchCall | HttpCall)[];
  answers: Answer[];
};

const latin1 = (bytes: Buffer | Uint8Array) => Buffer.from(bytes).toString("latin1");
const ok = (body = "ok", extra = "") =>
  `HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n${extra}Content-Length: ${Buffer.byteLength(
    body,
    "latin1",
  )}\r\nConnection: close\r\n\r\n${body}`;
const encoded = (encoding: string, body: Buffer) =>
  `HTTP/1.1 200 OK\r\nContent-Encoding: ${encoding}\r\nContent-Length: ${
    body.length
  }\r\nConnection: close\r\n\r\n${latin1(body)}`;
const redirect = (status: number, location: string) =>
  `HTTP/1.1 ${status} Moved\r\nLocation: ${location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n`;

const cases: Case[] = [];
const fetchCase = (name: string, calls: FetchCall[], answers: Answer[], tls = false) =>
  cases.push({ name, stack: "fetch", tls, calls, answers });
const one = (raw: string): Answer[] => [{ raw }];

// --- What a request looks like.
fetchCase("get", [{ path: "/a" }], one(ok()));
fetchCase("get with a query and non-ASCII path", [{ path: "/ä b?q=ö&x=1#frag" }], one(ok()));
fetchCase(
  "headers as an array, odd case, duplicates, defaults overridden",
  [
    {
      path: "/h",
      headers: [
        ["X-Custom", "One"],
        ["x-custom", "Two"],
        ["ACCEPT", "text/plain"],
        ["User-Agent", "BrawlOnline"],
        ["accept-language", "sv"],
        ["Sec-Fetch-Mode", "navigate"],
        ["Accept-Encoding", "identity"],
      ],
    },
  ],
  one(ok()),
);
fetchCase(
  "headers as an object (accounts)",
  [
    {
      path: "/v1/me",
      headersAs: "object",
      headers: [
        ["accept", "application/json"],
        ["user-agent", "BrawlOnline/0.2.40"],
        ["authorization", "Bearer abc"],
      ],
    },
  ],
  one(ok()),
);
fetchCase(
  "headers as a Headers object",
  [
    {
      path: "/h",
      headersAs: "headers",
      headers: [
        ["B-Second", "2"],
        ["a-first", "1"],
        ["b-second", "3"],
      ],
    },
  ],
  one(ok()),
);
fetchCase(
  "header values: spaces around, latin1, empty",
  [
    {
      path: "/h",
      headers: [
        ["X-Spaces", "  padded \t"],
        ["X-Latin1", "café"],
        ["X-Empty", ""],
      ],
    },
  ],
  one(ok()),
);
fetchCase("a Range", [{ path: "/r", headers: [["Range", "bytes=5-"]] }], one(ok()));
fetchCase(
  "a Range with User-Agent (pack)",
  [
    {
      path: "/r",
      headers: [
        ["Range", "bytes=0-9"],
        ["User-Agent", "ua"],
      ],
    },
  ],
  one(ok()),
);
fetchCase("a Host header", [{ path: "/h", headers: [["Host", "example.invalid"]] }], one(ok()));
fetchCase("Connection: close", [{ path: "/h", headers: [["Connection", "close"]] }], one(ok()));
fetchCase("Connection: upgrade is refused", [{ path: "/h", headers: [["Connection", "upgrade"]] }], []);
fetchCase("Transfer-Encoding is refused", [{ path: "/h", headers: [["Transfer-Encoding", "chunked"]] }], []);
fetchCase("Keep-Alive header", [{ path: "/h", headers: [["Keep-Alive", "timeout=5"]] }], []);
fetchCase("Expect header", [{ path: "/h", headers: [["Expect", "100-continue"]] }], []);
fetchCase(
  "a Content-Length header of the caller's",
  [{ method: "POST", path: "/h", headers: [["Content-Length", "3"]], body: { kind: "text", data: "abc" } }],
  one(ok()),
);
for (const cache of ["no-store", "no-cache", "reload", "force-cache", "only-if-cached"]) {
  fetchCase(`cache: ${cache}`, [{ path: "/c", cache }], one(ok()));
}
fetchCase(
  "cache: no-store with Cache-Control set",
  [{ path: "/c", cache: "no-store", headers: [["Cache-Control", "max-age=1"]] }],
  one(ok()),
);

// --- Methods and bodies.
fetchCase(
  "POST JSON text with a content type (accounts)",
  [
    {
      method: "POST",
      path: "/v1/session",
      headers: [["content-type", "application/json"]],
      body: { kind: "text", data: '{"code":"x","é":1}' },
    },
  ],
  one(ok()),
);
fetchCase(
  "POST text without a content type",
  [{ method: "POST", path: "/p", body: { kind: "text", data: "plain" } }],
  one(ok()),
);
fetchCase(
  "POST bytes",
  [{ method: "POST", path: "/p", body: { kind: "bytes", data: "\u0000\u0001ÿ\r\n" } }],
  one(ok()),
);
fetchCase("POST an empty text", [{ method: "POST", path: "/p", body: { kind: "text", data: "" } }], one(ok()));
fetchCase("POST empty bytes", [{ method: "POST", path: "/p", body: { kind: "bytes", data: "" } }], one(ok()));
fetchCase(
  "POST a stream",
  [{ method: "POST", path: "/p", body: { kind: "stream", chunks: ["one,", "two"] } }],
  one(ok()),
);
for (const method of ["POST", "PUT", "PATCH", "DELETE", "OPTIONS", "HEAD", "post", "patch", "delete", "PROPFIND"]) {
  fetchCase(`${method} without a body`, [{ method, path: "/m" }], one(ok()));
}
fetchCase("DELETE with a body", [{ method: "DELETE", path: "/m", body: { kind: "text", data: "x" } }], one(ok()));
fetchCase("GET with a body is refused", [{ method: "GET", path: "/m", body: { kind: "text", data: "x" } }], []);
fetchCase("CONNECT is refused", [{ method: "CONNECT", path: "/m" }], []);

// --- Redirects.
for (const status of [301, 302, 303, 307, 308]) {
  for (const [method, body] of [
    ["GET", undefined],
    ["POST", { kind: "text", data: "{}" }],
    ["PUT", { kind: "text", data: "{}" }],
    ["HEAD", undefined],
  ] as [string, Body | undefined][]) {
    fetchCase(
      `${status} after ${method}`,
      [
        {
          method,
          path: "/from",
          headers: [
            ["Content-Type", "application/json"],
            ["X-Keep", "1"],
          ],
          body,
        },
      ],
      [{ raw: redirect(status, "/to?x=1") }, { raw: ok("arrived") }],
    );
  }
  fetchCase(
    `${status} after POST bytes`,
    [{ method: "POST", path: "/from", body: { kind: "bytes", data: "abc" } }],
    [{ raw: redirect(status, "/to") }, { raw: ok("arrived") }],
  );
  fetchCase(`${status} manual`, [{ path: "/from", redirect: "manual" }], [{ raw: redirect(status, "/to") }]);
  fetchCase(`${status} error`, [{ path: "/from", redirect: "error" }], [{ raw: redirect(status, "/to") }]);
}
fetchCase(
  "redirect to another origin drops authorization",
  [
    {
      path: "/from",
      headers: [
        ["Authorization", "Bearer t"],
        ["Cookie", "a=1"],
        ["Proxy-Authorization", "x"],
        ["X-Other", "y"],
      ],
    },
  ],
  [{ raw: redirect(302, "http://127.0.0.1:PORT1/other") }, { raw: ok("there") }],
);
fetchCase(
  "redirect to the same origin keeps authorization",
  [{ path: "/from", headers: [["Authorization", "Bearer t"]] }],
  [{ raw: redirect(302, "http://127.0.0.1:PORT0/same") }, { raw: ok("here") }],
);
fetchCase("redirect with a fragment", [{ path: "/from#start" }], [{ raw: redirect(302, "/to#end") }, { raw: ok() }]);
fetchCase(
  "redirect without a location",
  [{ path: "/from" }],
  one("HTTP/1.1 302 Found\r\nContent-Length: 2\r\nConnection: close\r\n\r\nno"),
);
fetchCase("redirect to another scheme", [{ path: "/from" }], [{ raw: redirect(302, "ftp://127.0.0.1/x") }]);
fetchCase(
  "redirect to a URL with credentials",
  [{ path: "/from" }],
  [{ raw: redirect(302, "http://u:p@127.0.0.1:PORT0/x") }],
);
fetchCase("redirect to a bad URL", [{ path: "/from" }], [{ raw: redirect(302, "http://[bad/") }]);
fetchCase(
  "21 redirects",
  [{ path: "/0" }],
  Array.from({ length: 21 }, (_, i) => ({ raw: redirect(302, `/${i + 1}`) })),
);
fetchCase(
  "20 redirects",
  [{ path: "/0" }],
  [...Array.from({ length: 20 }, (_, i) => ({ raw: redirect(302, `/${i + 1}`) })), { raw: ok("twenty") }],
);
fetchCase(
  "redirect manual keeps the body",
  [{ path: "/from", redirect: "manual" }],
  one("HTTP/1.1 302 Found\r\nLocation: /to\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbody"),
);

// --- Answers.
fetchCase(
  "status words of the server's",
  [{ path: "/s" }],
  one("HTTP/1.1 200 Fine Thanks\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
);
fetchCase("no status words", [{ path: "/s" }], one("HTTP/1.1 404\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"));
fetchCase(
  "status words empty",
  [{ path: "/s" }],
  one("HTTP/1.1 500 \r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
);
fetchCase("HTTP/1.0 to the close", [{ path: "/s" }], one("HTTP/1.0 200 OK\r\nX-A: 1\r\n\r\nall of it"));
fetchCase("no length, to the close", [{ path: "/s" }], one("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nuntil close"));
fetchCase(
  "chunked with an extension and trailers",
  [{ path: "/s" }],
  one(
    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4;ext=1\r\nabcd\r\n3\r\nefg\r\n0\r\nX-Trailer: t\r\n\r\n",
  ),
);
fetchCase(
  "repeated answer headers",
  [{ path: "/s" }],
  one(
    "HTTP/1.1 200 OK\r\nSet-Cookie: a=1\r\nX-B: one\r\nset-cookie: b=2\r\nx-b: two\r\nX-Empty:\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
  ),
);
fetchCase(
  "204 with a length",
  [{ path: "/s" }],
  one("HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
);
fetchCase("304", [{ path: "/s" }], one("HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n"));
fetchCase(
  "HEAD answer with a length",
  [{ method: "HEAD", path: "/s" }],
  one("HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n"),
);
fetchCase(
  "100 Continue first",
  [{ path: "/s" }],
  one("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"),
);
const text = Buffer.from("compressed text, compressed text, compressed text");
fetchCase("gzip", [{ path: "/z" }], one(encoded("gzip", zlib.gzipSync(text))));
fetchCase("x-gzip", [{ path: "/z" }], one(encoded("x-gzip", zlib.gzipSync(text))));
fetchCase("GZIP in capitals", [{ path: "/z" }], one(encoded("GZIP", zlib.gzipSync(text))));
fetchCase("deflate (zlib)", [{ path: "/z" }], one(encoded("deflate", zlib.deflateSync(text))));
fetchCase("deflate (raw)", [{ path: "/z" }], one(encoded("deflate", zlib.deflateRawSync(text))));
fetchCase("br", [{ path: "/z" }], one(encoded("br", zlib.brotliCompressSync(text))));
fetchCase("gzip then br", [{ path: "/z" }], one(encoded("gzip, br", zlib.brotliCompressSync(zlib.gzipSync(text)))));
fetchCase("identity", [{ path: "/z" }], one(encoded("identity", text)));
fetchCase("an encoding fetch does not know", [{ path: "/z" }], one(encoded("zstd", text)));
fetchCase("damaged gzip", [{ path: "/z" }], one(encoded("gzip", Buffer.from("not gzip at all"))));
fetchCase("gzip cut short", [{ path: "/z" }], one(encoded("gzip", zlib.gzipSync(text).subarray(0, 20))));
fetchCase("damaged br", [{ path: "/z" }], one(encoded("br", Buffer.from("not brotli at all, not brotli at all"))));
fetchCase(
  "br with a damaged middle",
  [{ path: "/z" }],
  one(
    encoded(
      "br",
      (() => {
        const packed = zlib.brotliCompressSync(Buffer.from(text.toString().repeat(20)));
        packed[Math.floor(packed.length / 2)] ^= 0xff;
        return packed;
      })(),
    ),
  ),
);
fetchCase("br cut short", [{ path: "/z" }], one(encoded("br", zlib.brotliCompressSync(text).subarray(0, 10))));
fetchCase(
  "gzip of a 204",
  [{ path: "/z" }],
  one("HTTP/1.1 204 No Content\r\nContent-Encoding: gzip\r\nConnection: close\r\n\r\n"),
);
fetchCase(
  "gzip of a HEAD",
  [{ method: "HEAD", path: "/z" }],
  one("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 30\r\nConnection: close\r\n\r\n"),
);
fetchCase(
  "gzip with a redirect",
  [{ path: "/z" }],
  [
    {
      raw: `HTTP/1.1 302 Found\r\nLocation: /y\r\nContent-Encoding: gzip\r\nContent-Length: 3\r\nConnection: close\r\n\r\nbad`,
    },
    { raw: encoded("gzip", zlib.gzipSync(text)) },
  ],
);

// --- Bad answers and no answer.
fetchCase("not HTTP", [{ path: "/bad" }], one("hello there\r\n\r\n"));
fetchCase("closed before an answer", [{ path: "/bad" }], [{ raw: "", then: "destroy" }]);
fetchCase(
  "a length longer than the body",
  [{ path: "/bad" }],
  one("HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nshort"),
);
fetchCase(
  "a length that is no number",
  [{ path: "/bad" }],
  one("HTTP/1.1 200 OK\r\nContent-Length: abc\r\nConnection: close\r\n\r\n"),
);
fetchCase(
  "two lengths that differ",
  [{ path: "/bad" }],
  one("HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\nConnection: close\r\n\r\nab"),
);
fetchCase(
  "a bad chunk size",
  [{ path: "/bad" }],
  one("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\nzz\r\nabc\r\n0\r\n\r\n"),
);
fetchCase(
  "a header line without a colon",
  [{ path: "/bad" }],
  one("HTTP/1.1 200 OK\r\nNo colon here\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
);
fetchCase(
  "a status that is no number",
  [{ path: "/bad" }],
  one("HTTP/1.1 abc OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
);
fetchCase("status 99", [{ path: "/bad" }], one("HTTP/1.1 099 Low\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"));
fetchCase("status 600", [{ path: "/bad" }], one("HTTP/1.1 600 High\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"));
fetchCase(
  "HTTP/2.0 status line",
  [{ path: "/bad" }],
  one("HTTP/2.0 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
);
fetchCase("LF line ends", [{ path: "/bad" }], one("HTTP/1.1 200 OK\nContent-Length: 2\nConnection: close\n\nok"));
fetchCase("nothing listens", [{ path: "/none", port: 2 }], []);

// --- The Fetch standard's bad ports: refused before connecting, also after a redirect (nothing listens at
// any of them; 26 and 6680 are allowed neighbours, refused by the system).
for (const at of [1, 25, 4190, 6679, 10080, 26, 6680]) {
  fetchCase(`bad port ${at}`, [{ path: "/x", at }], []);
}
fetchCase("redirect to a bad port", [{ path: "/from" }], one(redirect(302, "http://127.0.0.1:25/x")));

// --- Abort and timeouts.
fetchCase("timeout before the answer", [{ path: "/slow", timeoutMs: 400 }], [{ raw: "", then: "hang" }]);
fetchCase("abort before the answer", [{ path: "/slow", abortMs: 400 }], [{ raw: "", then: "hang" }]);
fetchCase(
  "timeout while the body comes",
  [{ path: "/slow", timeoutMs: 600 }],
  [{ raw: "HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nhalf", then: "hang" }],
);
fetchCase(
  "abort while the body comes",
  [{ path: "/slow", abortMs: 600 }],
  [{ raw: "HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nhalf", then: "hang" }],
);
fetchCase("a body that comes late, in time", [{ path: "/slow", timeoutMs: 3000 }], [{ raw: ok("late"), pauseMs: 300 }]);

// --- Connections.
const kept = (body: string) => `HTTP/1.1 200 OK\r\nContent-Length: ${body.length}\r\n\r\n${body}`;
fetchCase(
  "kept alive: two requests, one connection",
  [{ path: "/1" }, { path: "/2" }],
  [
    { raw: kept("one"), then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
fetchCase(
  "Connection: close answer: a new connection",
  [{ path: "/1" }, { path: "/2" }],
  [
    { raw: "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\none", then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
fetchCase(
  "HTTP/1.0 answer: a new connection",
  [{ path: "/1" }, { path: "/2" }],
  [
    { raw: "HTTP/1.0 200 OK\r\nContent-Length: 3\r\n\r\none", then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
fetchCase(
  "body not read: a new connection",
  [{ path: "/1", read: "none" }, { path: "/2" }],
  [
    { raw: kept("one"), then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
fetchCase(
  "kept alive: the second asked 100 ms later",
  [{ path: "/1" }, { path: "/2", waitMs: 100 }],
  [
    { raw: kept("one"), then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
fetchCase(
  "kept alive: the second asked 5 s later",
  [{ path: "/1" }, { path: "/2", waitMs: 5000 }],
  [
    { raw: kept("one"), then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
fetchCase(
  "kept alive: Keep-Alive timeout=1, the second asked 1.5 s later",
  [{ path: "/1" }, { path: "/2", waitMs: 1500 }],
  [
    { raw: "HTTP/1.1 200 OK\r\nKeep-Alive: timeout=1\r\nContent-Length: 3\r\n\r\none", then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
// undici takes 2 s off the server's timeout (keepAliveTimeoutThreshold), keeps none when nothing is left, and reads
// the first "timeout=<digits>" anywhere in the header (/timeout=(\d+)/).
fetchCase(
  "kept alive: Keep-Alive timeout=3, the second asked 1.5 s later",
  [{ path: "/1" }, { path: "/2", waitMs: 1500 }],
  [
    { raw: "HTTP/1.1 200 OK\r\nKeep-Alive: timeout=3\r\nContent-Length: 3\r\n\r\none", then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
fetchCase(
  "kept alive: Keep-Alive timeout=2, the second asked 100 ms later",
  [{ path: "/1" }, { path: "/2", waitMs: 100 }],
  [
    { raw: "HTTP/1.1 200 OK\r\nKeep-Alive: timeout=2\r\nContent-Length: 3\r\n\r\none", then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
fetchCase(
  "kept alive: Keep-Alive max=5, timeout=4s, the second asked 2.5 s later",
  [{ path: "/1" }, { path: "/2", waitMs: 2500 }],
  [
    { raw: "HTTP/1.1 200 OK\r\nKeep-Alive: max=5, timeout=4s\r\nContent-Length: 3\r\n\r\none", then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);

// --- TLS.
fetchCase("https GET", [{ path: "/tls", headers: [["User-Agent", "BrawlOnline-Launcher"]] }], one(ok()), true);
fetchCase("https POST", [{ method: "POST", path: "/tls", body: { kind: "text", data: "{}" } }], one(ok()), true);
fetchCase("https gzip", [{ path: "/tls" }], one(encoded("gzip", zlib.gzipSync(text))), true);
fetchCase("https Range", [{ path: "/tls", headers: [["Range", "bytes=0-0"]] }], one(ok()), true);
fetchCase(
  "https kept alive",
  [{ path: "/1" }, { path: "/2", waitMs: 100 }],
  [
    { raw: kept("one"), then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
  true,
);

// --- Node's http and https modules.
const httpCase = (name: string, calls: HttpCall[], answers: Answer[], tls = false) =>
  cases.push({ name, stack: "http", tls, calls, answers });
const KEY = "dGhlIHNhbXBsZSBub25jZQ==";
const upgradeHeaders: [string, string][] = [
  ["Connection", "Upgrade"],
  ["Upgrade", "websocket"],
  ["Sec-WebSocket-Key", KEY],
  ["Sec-WebSocket-Version", "13"],
];
const switching =
  "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n\u0081\u0002hi";
httpCase(
  "http.get, no agent (sign-in warm-up)",
  [{ module: "http", path: "/warm-up", agent: "none", timeout: 2000 }],
  one(ok()),
);
httpCase(
  "http.request upgrade (WebSocket)",
  [{ module: "http", path: "/v1/ws?ticket=abc", headers: upgradeHeaders, timeout: 15000 }],
  [{ raw: switching, then: "keep" }],
);
httpCase(
  "http.request upgrade answered 200",
  [{ module: "http", path: "/v1/ws", headers: upgradeHeaders, timeout: 15000 }],
  one(ok("no")),
);
httpCase(
  "https.request upgrade (WebSocket)",
  [{ module: "https", path: "/v1/ws?ticket=abc", headers: upgradeHeaders, timeout: 15000 }],
  [{ raw: switching, then: "keep" }],
  true,
);
httpCase(
  "http.get, global agent, kept alive",
  [
    { module: "http", path: "/1" },
    { module: "http", path: "/2" },
  ],
  [
    { raw: kept("one"), then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
httpCase(
  "http.request headers: case, arrays, Host of the caller's",
  [
    {
      module: "http",
      path: "/h",
      agent: "none",
      headers: [
        ["X-A", ["1", "2"]],
        ["x-b", "b"],
        ["Host", "example.invalid"],
        ["ACCEPT", "*/*"],
      ],
    },
  ],
  one(ok()),
);
httpCase(
  "http.request POST with a body",
  [{ module: "http", method: "POST", path: "/p", agent: "none", body: "abc" }],
  one(ok()),
);
httpCase(
  "http.request POST without a body",
  [{ module: "http", method: "POST", path: "/p", agent: "none" }],
  one(ok()),
);
httpCase("http.request DELETE", [{ module: "http", method: "DELETE", path: "/p", agent: "none" }], one(ok()));
httpCase(
  "http.request timeout",
  [{ module: "http", path: "/slow", agent: "none", timeout: 400 }],
  [{ raw: "", then: "hang" }],
);
httpCase("http.request nothing listens", [{ module: "http", path: "/none", port: 2, agent: "none" }], []);
httpCase(
  "http.request closed before an answer",
  [{ module: "http", path: "/bad", agent: "none" }],
  [{ raw: "", then: "destroy" }],
);
httpCase("http.request not HTTP", [{ module: "http", path: "/bad", agent: "none" }], one("hello there\r\n\r\n"));
httpCase(
  "http.request gzip is not unpacked",
  [{ module: "http", path: "/z", agent: "none" }],
  one(encoded("gzip", zlib.gzipSync(text))),
);
httpCase(
  "http.request redirect is not followed",
  [{ module: "http", path: "/from", agent: "none" }],
  one(redirect(302, "/to")),
);

// --- Informational answers before the answer, and a 205's body (added after the cases above; read in undici
// 6.21.2's source first: a 1xx other than 100 is skipped, a 205 has no body for fetch). `timed` says whether the
// answer came at once or only after the body's pause.
const final = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
fetchCase(
  "103 Early Hints, then 200",
  [{ path: "/i" }],
  one(`HTTP/1.1 103 Early Hints\r\nLink: </style.css>; rel=preload; as=style\r\n\r\n${final}`),
);
fetchCase("102 Processing, then 200", [{ path: "/i" }], one(`HTTP/1.1 102 Processing\r\n\r\n${final}`));
fetchCase(
  "102, 103, 103, then 200",
  [{ path: "/i" }],
  one(
    `HTTP/1.1 102 Processing\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: </a.js>; rel=preload\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: </b.js>; rel=preload\r\n\r\n${final}`,
  ),
);
fetchCase("199, then 200", [{ path: "/i" }], one(`HTTP/1.1 199 Whatever\r\nX-A: 1\r\n\r\n${final}`));
fetchCase(
  "103, then 100, then 200",
  [{ path: "/i" }],
  one(`HTTP/1.1 103 Early Hints\r\n\r\nHTTP/1.1 100 Continue\r\n\r\n${final}`),
);
fetchCase(
  "100, then 103, then 200",
  [{ path: "/i" }],
  one(`HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\n\r\n${final}`),
);
fetchCase(
  "103, then 200 after a pause",
  [{ path: "/i", timed: true }],
  [{ raw: `HTTP/1.1 103 Early Hints\r\nLink: </a.js>; rel=preload\r\n\r\n${final}`, pauseMs: 1000 }],
);
fetchCase("103, then the connection ends", [{ path: "/i" }], one("HTTP/1.1 103 Early Hints\r\n\r\n"));
fetchCase(
  "103 with a Content-Length, then 200",
  [{ path: "/i" }],
  one(`HTTP/1.1 103 Early Hints\r\nContent-Length: 5\r\n\r\n${final}`),
);
fetchCase(
  "103, then 200 kept alive, then a second request",
  [{ path: "/1" }, { path: "/2" }],
  [
    { raw: `HTTP/1.1 103 Early Hints\r\n\r\n${kept("one")}`, then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
fetchCase(
  "101 without an upgrade asked",
  [{ path: "/i" }],
  one("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n"),
);
fetchCase(
  "101 without upgrade headers, then 200",
  [{ path: "/i" }],
  one(`HTTP/1.1 101 Switching Protocols\r\n\r\n${final}`),
);
fetchCase(
  "205 with a body",
  [{ path: "/r", nullCheck: true }],
  one("HTTP/1.1 205 Reset Content\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"),
);
fetchCase(
  "205 with Content-Length: 0",
  [{ path: "/r", nullCheck: true }],
  one("HTTP/1.1 205 Reset Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
);
fetchCase(
  "205 chunked",
  [{ path: "/r", nullCheck: true }],
  one("HTTP/1.1 205 Reset Content\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n0\r\n\r\n"),
);
fetchCase(
  "205 with a body and no length",
  [{ path: "/r", nullCheck: true }],
  one("HTTP/1.1 205 Reset Content\r\nConnection: close\r\n\r\nhello"),
);
fetchCase(
  "205 whose body comes after a pause",
  [{ path: "/r", timed: true, nullCheck: true }],
  [{ raw: "HTTP/1.1 205 Reset Content\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello", pauseMs: 1000 }],
);
fetchCase(
  "205 kept alive with a body, then a second request",
  [{ path: "/1", nullCheck: true }, { path: "/2" }],
  [
    { raw: "HTTP/1.1 205 Reset Content\r\nContent-Length: 5\r\n\r\nhello", then: "keep" },
    { raw: kept("two"), then: "keep" },
  ],
);
fetchCase(
  "205 kept alive, its body after a pause, then a second request",
  [{ path: "/1", read: "none", nullCheck: true }, { path: "/2" }],
  [
    { raw: "HTTP/1.1 205 Reset Content\r\nContent-Length: 5\r\n\r\nhello", then: "keep", pauseMs: 1000 },
    { raw: kept("two"), then: "keep" },
  ],
);

let PORT = 0;
const url = (call: { path: string; port?: number; at?: number }, secure: boolean) =>
  `${secure ? "https" : "http"}://127.0.0.1:${call.at ?? PORT + (call.port ?? 0)}${call.path}`;

function headersOf(call: FetchCall): unknown {
  const pairs = call.headers ?? [];
  if (call.headersAs === "object") {
    return Object.fromEntries(pairs);
  }
  if (call.headersAs === "headers") {
    return new Headers(pairs);
  }
  return pairs;
}

function bodyOf(body: Body | undefined): unknown {
  if (!body) {
    return undefined;
  }
  if (body.kind === "text") {
    return body.data;
  }
  if (body.kind === "bytes") {
    return new Uint8Array(Buffer.from(body.data ?? "", "latin1"));
  }
  const chunks = [...(body.chunks ?? [])];
  return new ReadableStream({
    pull(controller) {
      const chunk = chunks.shift();
      if (chunk === undefined) {
        controller.close();
      } else {
        controller.enqueue(new Uint8Array(Buffer.from(chunk, "latin1")));
      }
    },
  });
}

async function runFetch(call: FetchCall, secure: boolean): Promise<unknown> {
  const init: Record<string, unknown> = {};
  if (call.method) {
    init.method = call.method;
  }
  if (call.headers) {
    init.headers = headersOf(call);
  }
  if (call.body) {
    init.body = bodyOf(call.body);
    if (call.body.kind === "stream") {
      init.duplex = "half";
    }
  }
  if (call.redirect) {
    init.redirect = call.redirect;
  }
  if (call.cache) {
    init.cache = call.cache;
  }
  if (call.timeoutMs) {
    init.signal = AbortSignal.timeout(call.timeoutMs);
  }
  if (call.abortMs) {
    const controller = new AbortController();
    setTimeout(() => controller.abort(), call.abortMs);
    init.signal = controller.signal;
  }
  let response: Response;
  const asked = Date.now();
  const when = () => (Date.now() - asked < 500 ? "at once" : "later");
  try {
    response = await fetch(url(call, secure), init as RequestInit);
  } catch (err) {
    return call.timed ? { error: describe(err), answered: when() } : { error: describe(err) };
  }
  const answered = call.timed ? when() : undefined;
  const out: Record<string, unknown> = {
    status: response.status,
    statusText: response.statusText,
    url: response.url,
    redirected: response.redirected,
    type: response.type,
    headers: [...response.headers],
    getSetCookie: response.headers.getSetCookie(),
  };
  if (answered) {
    out.answered = answered;
  }
  if (call.nullCheck) {
    out.bodyIsNull = response.body === null;
  }
  if (call.read === "none") {
    return out;
  }
  try {
    out.body = latin1(new Uint8Array(await response.arrayBuffer()));
  } catch (err) {
    out.bodyError = describe(err);
  }
  return out;
}

function runHttp(call: HttpCall): Promise<unknown> {
  return new Promise((resolve) => {
    const options: Record<string, unknown> = {
      host: "127.0.0.1",
      port: PORT + (call.port ?? 0),
      path: call.path,
      method: call.method,
    };
    if (call.headers) {
      options.headers = Object.fromEntries(call.headers);
    }
    if (call.agent === "none") {
      options.agent = false;
    }
    if (call.timeout) {
      options.timeout = call.timeout;
    }
    const events: string[] = [];
    let done = false;
    const finish = (value: Record<string, unknown>) => {
      if (!done) {
        done = true;
        resolve({ ...value, events });
      }
    };
    const request = (call.module === "https" ? https : http).request(options as http.RequestOptions);
    request.on("timeout", () => {
      events.push("timeout");
      request.destroy(new Error("timed out"));
    });
    request.on("error", (err) => finish({ error: describe(err) }));
    request.on("response", (response) => {
      const chunks: Buffer[] = [];
      response.on("data", (chunk: Buffer) => chunks.push(chunk));
      response.on("end", () =>
        finish({
          statusCode: response.statusCode,
          statusMessage: response.statusMessage,
          httpVersion: response.httpVersion,
          rawHeaders: response.rawHeaders,
          body: latin1(Buffer.concat(chunks)),
        }),
      );
      response.on("error", (err) => finish({ bodyError: describe(err) }));
    });
    request.on("upgrade", (response, socket, head: Buffer) => {
      socket.destroy();
      finish({
        upgrade: {
          statusCode: response.statusCode,
          statusMessage: response.statusMessage,
          rawHeaders: response.rawHeaders,
          head: latin1(head),
        },
      });
    });
    if (call.body !== undefined) {
      request.end(Buffer.from(call.body, "latin1"));
    } else {
      request.end();
    }
  });
}

async function main() {
  PORT = await freePorts(19240, 3);
  const cert = testCertificate();
  const plain = new RawServer();
  await plain.listen([PORT, PORT + 1], null);
  const out: unknown[] = [];
  for (const c of cases) {
    const secureServer = c.tls ? new RawServer() : null;
    if (secureServer) {
      await plain.close();
      await secureServer.listen([PORT, PORT + 1], cert);
    }
    const server = secureServer ?? plain;
    const answers = c.answers.map((a) => ({
      ...a,
      raw: a.raw.replace(/PORT(\d)/g, (_, i) => String(PORT + Number(i))),
    }));
    server.start(answers);
    const results: unknown[] = [];
    for (const call of c.calls) {
      if (call.waitMs) {
        await new Promise((resolve) => setTimeout(resolve, call.waitMs));
      }
      results.push(c.stack === "fetch" ? await runFetch(call as FetchCall, !!c.tls) : await runHttp(call as HttpCall));
    }
    // Requests still on their way (an abort) are given a moment.
    await new Promise((resolve) => setTimeout(resolve, 200));
    out.push({ ...c, requests: [...server.recorded], alpn: c.tls ? [...server.alpn] : undefined, results });
    await server.endAll();
    if (secureServer) {
      await secureServer.close();
      await plain.listen([PORT, PORT + 1], null);
    }
  }
  await plain.close();
  let json = JSON.stringify({ node: process.versions.node, cases: out }, null, 1);
  for (const i of [0, 1, 2]) {
    json = json.split(String(PORT + i)).join(`<p${i}>`);
  }
  process.stdout.write(`${json}\n`);
  process.exit(0);
}

void main();
