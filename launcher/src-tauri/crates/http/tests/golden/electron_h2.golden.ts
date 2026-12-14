/**
 * Electron's `net` over HTTP/2: the launcher's Electron 34 (Chromium 132) against the raw HTTP/2 server of
 * _h2_server.ts, which picks h2 through ALPN and records every frame the client sends, decoded (SETTINGS pairs,
 * WINDOW_UPDATE increments, HEADERS as ordered fields after HPACK with the raw header block, DATA, RST_STREAM,
 * GOAWAY). `net.fetch` runs in the default session, `net.request` in electron-updater's ("electron-updater",
 * no cache), as in electron_net.golden.ts; a few cases run against an HTTP/1.1-only server (fallback) and a
 * server without ALPN. This script is the runner: it holds the servers, writes a small app into a scratch
 * folder and starts the real Electron on it (no window), which makes each case's calls when told to.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/http/tests/golden/electron_h2.golden.ts <empty scratch folder> > src-tauri/crates/http/tests/golden/electron_h2.json
 */
import { spawn } from "child_process";
import fs from "fs";
import net from "net";
import path from "path";
import zlib from "zlib";

import type { H2Answer } from "./_h2_server";
import { H2Server } from "./_h2_server";
import type { Answer } from "./_raw_server";
import { freePorts, RawServer, testCertificate } from "./_raw_server";

net.setDefaultAutoSelectFamily(false);

type Call = {
  api: "fetch" | "request";
  method?: string;
  path: string;
  /** Added to the case's first port (1: the second h2 port, 2: the plain HTTP/1.1 port). */
  port?: number;
  scheme?: "http" | "https";
  headers?: [string, string][];
  /** latin1 bytes; for `request` written with `write` then `end`. */
  body?: string;
  /** A body of this many bytes ("a", "b", ... in turn). */
  bodySize?: number;
  bodyKind?: "text" | "bytes";
  redirect?: "follow" | "manual" | "error";
  timeoutMs?: number;
  /** Aborted this long after the call (fetch: its AbortController; request: `abort()`). */
  abortMs?: number;
  waitMs?: number;
  /** Started with the call before it, not after it has ended. */
  together?: boolean;
};
type Server = "h2" | "h2-only" | "h1" | "none";
type Case = { name: string; server: Server; calls: Call[]; answers: (H2Answer | Answer)[]; plain?: Answer[] };

const ok = (body = "ok", extra: [string, string][] = []): H2Answer => ({
  headers: [["content-type", "text/plain"], ["content-length", String(body.length)], ...extra],
  body,
});
const encoded = (encoding: string, body: Buffer): H2Answer => ({
  headers: [
    ["content-encoding", encoding],
    ["content-length", String(body.length)],
  ],
  body: body.toString("latin1"),
});
const redirect = (status: number, location: string): H2Answer => ({
  status,
  headers: [
    ["location", location],
    ["content-length", "0"],
  ],
});
const h1ok = (body = "ok") =>
  `HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: ${body.length}\r\nConnection: close\r\n\r\n${body}`;
const text = Buffer.from("compressed text, compressed text, compressed text");
// A zstd frame of one raw block, as in electron_net.golden.ts.
const zstd = Buffer.concat([
  Buffer.from([0x28, 0xb5, 0x2f, 0xfd, 0x20, text.length, (1 | (text.length << 3)) & 0xff, (text.length << 3) >> 8, 0]),
  text,
]);

const cases: Case[] = [];
const add = (name: string, calls: Call[], answers: (H2Answer | Answer)[], server: Server = "h2", plain?: Answer[]) =>
  cases.push({ name, server, calls, answers, plain });

for (const api of ["fetch", "request"] as const) {
  add(`${api}: GET`, [{ api, path: "/a" }], [ok()]);
  add(`${api}: GET with a query and non-ASCII path`, [{ api, path: "/ä b?q=ö&x=1" }], [ok()]);
  add(
    `${api}: headers, odd case, duplicates`,
    [
      {
        api,
        path: "/h",
        headers: [
          ["X-Custom", "One"],
          ["x-custom", "Two"],
          ["ACCEPT", "text/plain"],
          ["accept-language", "sv"],
        ],
      },
    ],
    [ok()],
  );
  add(
    `${api}: User-Agent and Accept-Encoding of the caller's`,
    [
      {
        api,
        path: "/h",
        headers: [
          ["User-Agent", "ua/1"],
          ["Accept-Encoding", "identity"],
        ],
      },
    ],
    [ok()],
  );
  add(`${api}: a Range`, [{ api, path: "/r", headers: [["Range", "bytes=5-"]] }], [ok()]);
  add(
    `${api}: electron-updater's feed request`,
    [
      {
        api,
        path: "/latest.yml?noCache=1abc",
        headers: [
          ["x-user-staging-id", "6f1c"],
          ["User-Agent", "electron-builder"],
          ["Cache-Control", "no-cache"],
        ],
      },
    ],
    [ok("version: 1.0.0")],
  );
  add(
    `${api}: electron-updater's download request`,
    [
      {
        api,
        path: "/file.exe",
        headers: [
          ["accept", "*/*"],
          ["User-Agent", "electron-builder"],
          ["Cache-Control", "no-cache"],
        ],
        redirect: "manual",
      },
    ],
    [ok("MZ")],
  );
  add(
    `${api}: POST text`,
    [{ api, method: "POST", path: "/p", body: '{"a":1}', headers: [["Content-Type", "application/json"]] }],
    [ok()],
  );
  add(`${api}: POST bytes`, [{ api, method: "POST", path: "/p", body: "\u0000ÿ", bodyKind: "bytes" }], [ok()]);
  add(`${api}: POST without a body`, [{ api, method: "POST", path: "/p" }], [ok()]);
  add(`${api}: PUT without a body`, [{ api, method: "PUT", path: "/p" }], [ok()]);
  add(`${api}: POST of 40000 bytes`, [{ api, method: "POST", path: "/p", bodySize: 40000 }], [ok()]);
  add(`${api}: POST of 100000 bytes`, [{ api, method: "POST", path: "/p", bodySize: 100000 }], [ok()]);
  add(`${api}: HEAD`, [{ api, method: "HEAD", path: "/p" }], [{ headers: [["content-length", "10"]] }]);
  add(`${api}: DELETE`, [{ api, method: "DELETE", path: "/p" }], [ok()]);
  add(`${api}: PATCH with a body`, [{ api, method: "PATCH", path: "/p", body: "x=1" }], [ok()]);
  for (const status of [301, 302, 303, 307, 308]) {
    add(
      `${api}: ${status} after GET`,
      [{ api, path: "/from", headers: [["X-Keep", "1"]] }],
      [redirect(status, "/to?x=1"), ok("arrived")],
    );
    add(
      `${api}: ${status} after POST`,
      [
        {
          api,
          method: "POST",
          path: "/from",
          body: "{}",
          headers: [
            ["Content-Type", "application/json"],
            ["X-Keep", "1"],
          ],
        },
      ],
      [redirect(status, "/to"), ok("arrived")],
    );
  }
  add(`${api}: 302 manual`, [{ api, path: "/from", redirect: "manual" }], [redirect(302, "/to")]);
  add(`${api}: 302 error`, [{ api, path: "/from", redirect: "error" }], [redirect(302, "/to")]);
  add(
    `${api}: redirect to another origin`,
    [
      {
        api,
        path: "/from",
        headers: [
          ["Authorization", "Bearer t"],
          ["X-Other", "y"],
        ],
      },
    ],
    [redirect(302, "https://127.0.0.1:PORT1/other"), ok("there")],
  );
  add(
    `${api}: redirect to plain HTTP/1.1`,
    [{ api, path: "/from" }],
    [redirect(302, "http://127.0.0.1:PORT2/plain")],
    "h2",
    [{ raw: h1ok("plain") }],
  );
  add(
    `${api}: 21 redirects`,
    [{ api, path: "/0" }],
    Array.from({ length: 21 }, (_, i) => redirect(302, `/${i + 1}`)),
  );
  add(`${api}: 404 without a body`, [{ api, path: "/s" }], [{ status: 404, headers: [["content-length", "0"]] }]);
  add(
    `${api}: repeated answer headers`,
    [{ api, path: "/s" }],
    [
      {
        headers: [
          ["set-cookie", "c=1"],
          ["x-b", "one"],
          ["x-b", "two"],
          ["content-length", "0"],
        ],
      },
    ],
  );
  add(`${api}: gzip`, [{ api, path: "/z" }], [encoded("gzip", zlib.gzipSync(text))]);
  add(`${api}: deflate (zlib)`, [{ api, path: "/z" }], [encoded("deflate", zlib.deflateSync(text))]);
  add(`${api}: deflate (raw)`, [{ api, path: "/z" }], [encoded("deflate", zlib.deflateRawSync(text))]);
  add(`${api}: br`, [{ api, path: "/z" }], [encoded("br", zlib.brotliCompressSync(text))]);
  add(`${api}: zstd`, [{ api, path: "/z" }], [encoded("zstd", zstd)]);
  add(`${api}: damaged gzip`, [{ api, path: "/z" }], [encoded("gzip", Buffer.from("not gzip at all"))]);
  add(`${api}: unknown encoding`, [{ api, path: "/z" }], [encoded("snappy", text)]);
  add(`${api}: body in pieces, no length`, [{ api, path: "/s" }], [{ pieces: ["abcd", "efg", "", "h"] }]);
  add(`${api}: head in HEADERS and CONTINUATION`, [{ api, path: "/s" }], [{ ...ok("split"), continuation: true }]);
  add(`${api}: trailers`, [{ api, path: "/s" }], [{ ...ok("t"), trailers: [["x-trailer", "1"]] }]);
  add(`${api}: 103 before the answer`, [{ api, path: "/s" }], [{ ...ok(), informational: 103 }]);
  add(
    `${api}: a length longer than the body`,
    [{ api, path: "/bad" }],
    [{ headers: [["content-length", "10"]], body: "short" }],
  );
  add(`${api}: RST_STREAM PROTOCOL_ERROR`, [{ api, path: "/bad" }], [{ rst: 1 }]);
  add(`${api}: RST_STREAM INTERNAL_ERROR`, [{ api, path: "/bad" }], [{ rst: 2 }]);
  add(`${api}: RST_STREAM REFUSED_STREAM`, [{ api, path: "/bad" }], [{ rst: 7 }, ok("again")]);
  add(`${api}: RST_STREAM CANCEL after the head`, [{ api, path: "/bad" }], [{ ...ok("cut short"), rstAfterHead: 8 }]);
  add(
    `${api}: GOAWAY before the answer`,
    [{ api, path: "/g" }],
    [{ goaway: { last: "before", code: 0 } }, ok("new connection")],
  );
  add(
    `${api}: GOAWAY after an answer`,
    [
      { api, path: "/1" },
      { api, path: "/2", waitMs: 300 },
    ],
    [{ ...ok("one"), goawayAfter: 0 }, ok("two")],
  );
  add(`${api}: closed before an answer`, [{ api, path: "/bad" }], [{ destroy: true }, { destroy: true }]);
  add(`${api}: not HTTP/2`, [{ api, path: "/bad" }], [{ raw: "hello there\r\n\r\n" }]);
  add(
    `${api}: kept alive`,
    [
      { api, path: "/1" },
      { api, path: "/2", waitMs: 100 },
    ],
    [ok("one"), ok("two")],
  );
  add(
    `${api}: three at once`,
    // (one request and one answer for the three: Chromium does not always start them in the order made; POST,
    // so that the HTTP cache does not make identical GETs wait for each other)
    [
      { api, method: "POST", path: "/n" },
      { api, method: "POST", path: "/n", together: true },
      { api, method: "POST", path: "/n", together: true },
    ],
    [ok("n"), ok("n"), ok("n")],
  );
  add(
    `${api}: cookies`,
    [
      { api, path: "/set" },
      { api, path: "/send", waitMs: 100 },
    ],
    [
      ok("set", [
        ["set-cookie", "h2a=1; Path=/"],
        ["set-cookie", "h2b=2; Path=/"],
      ]),
      ok("sent"),
    ],
  );
  add(
    `${api}: aborted in the body`,
    [{ api, path: "/slow", abortMs: 600 }],
    [{ ...ok("first piece"), pieces: ["first"], hangAfterHead: true }],
  );
  add(
    `${api}: aborted in the body, JSON`,
    [{ api, path: "/slow", abortMs: 600 }],
    [{ headers: [["content-type", "application/json"]], pieces: ["[1,"], hangAfterHead: true }],
  );
  add(
    `${api}: aborted in the body, no type`,
    [{ api, path: "/slow", abortMs: 600 }],
    [{ headers: [["x-a", "1"]], pieces: ["first"], hangAfterHead: true }],
  );
  add(`${api}: server with h2 only`, [{ api, path: "/a" }], [ok()], "h2-only");
  add(`${api}: server with http/1.1 only`, [{ api, path: "/a" }], [{ raw: h1ok() }], "h1");
  add(`${api}: server without ALPN`, [{ api, path: "/a" }], [{ raw: h1ok() }], "none");
}
for (const api of ["fetch", "request"] as const) {
  add(
    `${api}: 308 over HTTP/1.1`,
    [{ api, method: "POST", path: "/from", body: "{}", headers: [["Content-Type", "application/json"]] }],
    [
      { raw: "HTTP/1.1 308 Moved\r\nLocation: /to\r\nContent-Length: 0\r\nConnection: close\r\n\r\n" },
      { raw: h1ok("arrived") },
    ],
    "h1",
  );
}
add("fetch: timeout before the answer", [{ api: "fetch", path: "/slow", timeoutMs: 400 }], [{ hang: true }]);
// Last: Chromium remembers a server that asked for HTTP/1.1 and offers it http/1.1 only from then on.
for (const api of ["fetch", "request"] as const) {
  add(`${api}: RST_STREAM HTTP_1_1_REQUIRED`, [{ api, path: "/old" }], [{ rst: 13 }, { raw: h1ok("old") }]);
  add(`${api}: after HTTP_1_1_REQUIRED`, [{ api, path: "/old" }], [{ raw: h1ok("still old") }]);
}

/** The app Electron runs: makes a case's calls when asked over the control socket, answers one JSON line each. */
const APP = String.raw`
const { app, net, session } = require("electron");
const readline = require("readline");
app.setPath("userData", process.env.PPO_GOLDEN_USER_DATA);
const describe = (err) => {
  if (err === null || typeof err !== "object") return { value: String(err) };
  const out = { name: err.name, message: err.message };
  if (err.code !== undefined) out.code = err.code;
  if (err.cause !== undefined) out.cause = describe(err.cause);
  return out;
};
const latin1 = (bytes) => Buffer.from(bytes).toString("latin1");
const bodyOf = (call) => {
  if (call.bodySize) return Buffer.from(Array.from({ length: call.bodySize }, (_, i) => 97 + (i % 26)));
  return Buffer.from(call.body, "latin1");
};
async function runFetch(call, url, ses) {
  const init = {};
  if (call.method) init.method = call.method;
  if (call.headers) init.headers = call.headers;
  if (call.body !== undefined || call.bodySize) init.body = call.bodyKind === "bytes" || call.bodySize ? new Uint8Array(bodyOf(call)) : call.body;
  if (call.redirect) init.redirect = call.redirect;
  if (call.timeoutMs) init.signal = AbortSignal.timeout(call.timeoutMs);
  if (call.abortMs) {
    const controller = new AbortController();
    setTimeout(() => controller.abort(), call.abortMs);
    init.signal = controller.signal;
  }
  let response;
  try {
    response = await ses.fetch(url, init);
  } catch (err) {
    return { error: describe(err) };
  }
  const out = { status: response.status, statusText: response.statusText, url: response.url, redirected: response.redirected, type: response.type, headers: [...response.headers] };
  try {
    out.body = latin1(new Uint8Array(await response.arrayBuffer()));
  } catch (err) {
    out.bodyError = describe(err);
  }
  return out;
}
function runRequest(call, url, ses) {
  return new Promise((resolve) => {
    const events = [];
    let done = false;
    const finish = (value) => { if (!done) { done = true; resolve({ ...value, events }); } };
    const options = { url, method: call.method || "GET", session: ses, redirect: call.redirect || "follow" };
    const request = net.request(options);
    for (const [name, value] of call.headers || []) request.setHeader(name, value);
    request.on("redirect", (statusCode, method, redirectUrl, responseHeaders) => {
      events.push({ redirect: { statusCode, method, redirectUrl, responseHeaders } });
      if (call.redirect === "manual") request.abort();
    });
    request.on("abort", () => { events.push("abort"); finish({}); });
    request.on("error", (err) => finish({ error: describe(err) }));
    request.on("response", (response) => {
      const chunks = [];
      const head = { statusCode: response.statusCode, statusMessage: response.statusMessage, httpVersion: response.httpVersion, rawHeaders: response.rawHeaders };
      response.on("data", (chunk) => chunks.push(chunk));
      response.on("aborted", () => events.push("response aborted"));
      response.on("end", () => finish({ ...head, body: latin1(Buffer.concat(chunks)) }));
      response.on("error", (err) => finish({ ...head, bodyError: describe(err) }));
    });
    if (call.abortMs) setTimeout(() => request.abort(), call.abortMs);
    if (call.body !== undefined || call.bodySize) request.write(bodyOf(call));
    request.end();
  });
}
app.whenReady().then(async () => {
  const updater = session.fromPartition("electron-updater", { cache: false });
  for (const ses of [session.defaultSession, updater]) ses.setCertificateVerifyProc((request, callback) => callback(0));
  require("net").setDefaultAutoSelectFamily(false);
  // (a connection to 127.0.0.1 is at times not made on this PC: tried again until it is)
  const connect = () => new Promise((resolve) => {
    const socket = require("net").connect(Number(process.env.PPO_GOLDEN_CONTROL), "127.0.0.1");
    const timer = setTimeout(() => socket.destroy(new Error("slow")), 5000);
    socket.once("connect", () => { clearTimeout(timer); resolve(socket); });
    socket.once("error", () => { clearTimeout(timer); setTimeout(() => connect().then(resolve), 500); });
  });
  const control = await connect();
  const say = (value) => control.write(JSON.stringify(value) + "\n");
  const lines = readline.createInterface({ input: control });
  say({ ready: true, electron: process.versions.electron, chrome: process.versions.chrome, userAgent: session.defaultSession.getUserAgent(), locale: app.getLocale() });
  lines.on("line", async (line) => {
    const job = JSON.parse(line);
    if (job.quit) { app.quit(); return; }
    const results = [];
    const pending = [];
    for (const call of job.calls) {
      if (!call.together) {
        for (const p of pending.splice(0)) results.push(await p);
      }
      if (call.waitMs) await new Promise((resolve) => setTimeout(resolve, call.waitMs));
      const url = (call.scheme || "https") + "://127.0.0.1:" + (job.port + (call.port || 0)) + call.path;
      const run = call.api === "fetch" ? runFetch(call, url, session.defaultSession) : runRequest(call, url, updater);
      pending.push(Promise.race([run, new Promise((resolve) => setTimeout(() => resolve({ hung: true }), 15000))]));
    }
    for (const p of pending.splice(0)) results.push(await p);
    say({ results });
  });
});
app.on("window-all-closed", () => undefined);
`;

async function main() {
  const scratch = path.resolve(process.argv[2] ?? "");
  if (!process.argv[2] || (fs.existsSync(scratch) && fs.readdirSync(scratch).length > 0)) {
    console.error("electron_h2.golden.ts <empty scratch folder>");
    process.exit(2);
  }
  const appDir = path.join(scratch, "app");
  fs.mkdirSync(appDir, { recursive: true });
  const version = JSON.parse(fs.readFileSync(path.resolve("release/app/package.json"), "utf8")).version;
  fs.writeFileSync(
    path.join(appDir, "package.json"),
    JSON.stringify({ name: "brawl-online-launcher", productName: "Brawl Online", version, main: "main.js" }),
  );
  fs.writeFileSync(path.join(appDir, "main.js"), APP);
  const port = await freePorts(19400, 3);
  const cert = testCertificate();
  const control = net.createServer();
  await new Promise<void>((resolve) => control.listen(port + 5, "127.0.0.1", () => resolve()));
  const connected = new Promise<net.Socket>((resolve) => control.once("connection", resolve));
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    PPO_GOLDEN_USER_DATA: path.join(scratch, "user-data"),
    PPO_GOLDEN_CONTROL: String(port + 5),
  };
  delete env.ELECTRON_RUN_AS_NODE;
  delete env.NODE_OPTIONS;
  const child = spawn(path.resolve("node_modules/electron/dist/electron.exe"), [appDir], {
    env,
    stdio: process.env.PPO_GOLDEN_DEBUG ? ["ignore", 2, 2] : "ignore",
  });
  process.stderr.write(`electron pid ${child.pid}\n`);
  const killer = setTimeout(() => child.kill(), 20 * 60 * 1000);
  const socket = await connected;
  let pending = "";
  const waiting: ((line: unknown) => void)[] = [];
  socket.on("data", (data: Buffer) => {
    pending += data.toString("utf8");
    let at: number;
    while ((at = pending.indexOf("\n")) >= 0) {
      const line = pending.slice(0, at).trim();
      pending = pending.slice(at + 1);
      if (line.startsWith("{")) {
        waiting.shift()?.(JSON.parse(line));
      }
    }
  });
  const nextLine = () => new Promise<any>((resolve) => waiting.push(resolve));
  const hello = await nextLine();
  const out: unknown[] = [];
  const only = process.env.PPO_HTTP_CASE;
  for (const c of cases) {
    if (only && !c.name.includes(only)) {
      continue;
    }
    process.stderr.write(`${c.name}\n`);
    const fill = (raw: string) => raw.replace(/PORT(\d)/g, (_, i) => String(port + Number(i)));
    let h2: H2Server | null = null;
    let h1: RawServer | null = null;
    if (c.server === "h2" || c.server === "h2-only") {
      h2 = new H2Server();
      await h2.listen([port, port + 1], cert, { alpn: c.server });
      h2.start(
        (c.answers as H2Answer[]).map((a) => ({
          ...a,
          headers: a.headers?.map(([n, v]) => [n, fill(v)] as [string, string]),
        })),
      );
    } else {
      h1 = new RawServer();
      await h1.listen([port, port + 1], cert, c.server === "none");
      h1.start(c.answers as Answer[]);
    }
    let plain: RawServer | null = null;
    if (c.plain) {
      plain = new RawServer();
      await plain.listen([port + 2], null);
      plain.start(c.plain);
    }
    const answer = nextLine();
    socket.write(`${JSON.stringify({ calls: c.calls, port })}\n`);
    const { results } = await answer;
    await new Promise((resolve) => setTimeout(resolve, 300));
    out.push({
      ...c,
      frames: h2 ? [...h2.frames] : undefined,
      requests: h1 ? [...h1.recorded] : undefined,
      plainRequests: plain ? [...plain.recorded] : undefined,
      alpn: h2 ? [...h2.alpn] : h1 ? [...h1.alpn] : undefined,
      results,
    });
    if (process.env.PPO_GOLDEN_PARTIAL) {
      fs.appendFileSync(process.env.PPO_GOLDEN_PARTIAL, `${JSON.stringify(out[out.length - 1])}\n`);
    }
    await h2?.close();
    await h1?.close();
    await plain?.close();
  }
  socket.write(`${JSON.stringify({ quit: true })}\n`);
  await new Promise((resolve) => child.once("exit", resolve));
  clearTimeout(killer);
  control.close();
  let json = JSON.stringify(
    { electron: hello.electron, chrome: hello.chrome, userAgent: hello.userAgent, locale: hello.locale, cases: out },
    null,
    1,
  );
  for (const i of [0, 1, 2]) {
    json = json.split(String(port + i)).join(`<p${i}>`);
  }
  process.stdout.write(`${json}\n`);
  process.exit(0);
}

void main();
