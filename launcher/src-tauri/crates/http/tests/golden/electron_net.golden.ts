/**
 * Electron's `net` (Chromium's network stack) in the launcher's Electron 34, against the raw server of
 * _raw_server.ts: `net.fetch` in the default session (search_game_art.ts) and `net.request` in the session
 * electron-updater makes (partition "electron-updater", no cache). This script is the runner: it holds the
 * server, writes a small app into a scratch folder and starts the real Electron on it (no window), which makes
 * each case's calls when the runner says so and answers what they gave.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/http/tests/golden/electron_net.golden.ts <empty scratch folder> > src-tauri/crates/http/tests/golden/electron_net.json
 */
import { spawn } from "child_process";
import fs from "fs";
import net from "net";
import path from "path";
import zlib from "zlib";

import type { Answer } from "./_raw_server";
import { freePorts, RawServer, testCertificate } from "./_raw_server";

net.setDefaultAutoSelectFamily(false);

type Call = {
  api: "fetch" | "request";
  method?: string;
  path: string;
  port?: number;
  /** A port of its own (not one of the server's), and its scheme: the restricted ports. */
  at?: number;
  scheme?: "http" | "https";
  headers?: [string, string][];
  /** latin1 bytes; for `request` written with `write` then `end`. */
  body?: string;
  bodyKind?: "text" | "bytes";
  redirect?: "follow" | "manual" | "error";
  timeoutMs?: number;
  waitMs?: number;
};
type Case = { name: string; tls?: boolean; calls: Call[]; answers: Answer[] };

const latin1 = (bytes: Buffer) => bytes.toString("latin1");
const ok = (body = "ok") =>
  `HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: ${body.length}\r\nConnection: close\r\n\r\n${body}`;
const encoded = (encoding: string, body: Buffer) =>
  `HTTP/1.1 200 OK\r\nContent-Encoding: ${encoding}\r\nContent-Length: ${
    body.length
  }\r\nConnection: close\r\n\r\n${latin1(body)}`;
const redirect = (status: number, location: string) =>
  `HTTP/1.1 ${status} Moved\r\nLocation: ${location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n`;
const kept = (body: string) => `HTTP/1.1 200 OK\r\nContent-Length: ${body.length}\r\n\r\n${body}`;
const one = (raw: string): Answer[] => [{ raw }];
const text = Buffer.from("compressed text, compressed text, compressed text");

const cases: Case[] = [];
const add = (name: string, calls: Call[], answers: Answer[], tls = false) => cases.push({ name, tls, calls, answers });

for (const api of ["fetch", "request"] as const) {
  add(`${api}: GET`, [{ api, path: "/a" }], one(ok()));
  add(`${api}: GET with a query and non-ASCII path`, [{ api, path: "/ä b?q=ö&x=1" }], one(ok()));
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
    one(ok()),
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
    one(ok()),
  );
  add(`${api}: a Range`, [{ api, path: "/r", headers: [["Range", "bytes=5-"]] }], one(ok()));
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
    one(ok("version: 1.0.0")),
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
    one(ok("MZ")),
  );
  add(
    `${api}: POST text`,
    [{ api, method: "POST", path: "/p", body: '{"a":1}', headers: [["Content-Type", "application/json"]] }],
    one(ok()),
  );
  add(`${api}: POST bytes`, [{ api, method: "POST", path: "/p", body: "\u0000ÿ", bodyKind: "bytes" }], one(ok()));
  add(`${api}: POST without a body`, [{ api, method: "POST", path: "/p" }], one(ok()));
  add(`${api}: PUT without a body`, [{ api, method: "PUT", path: "/p" }], one(ok()));
  add(
    `${api}: HEAD`,
    [{ api, method: "HEAD", path: "/p" }],
    one("HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n"),
  );
  add(`${api}: DELETE`, [{ api, method: "DELETE", path: "/p" }], one(ok()));
  for (const status of [301, 302, 303, 307, 308]) {
    add(
      `${api}: ${status} after GET`,
      [{ api, path: "/from", headers: [["X-Keep", "1"]] }],
      [{ raw: redirect(status, "/to?x=1") }, { raw: ok("arrived") }],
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
      [{ raw: redirect(status, "/to") }, { raw: ok("arrived") }],
    );
  }
  add(`${api}: 302 manual`, [{ api, path: "/from", redirect: "manual" }], [{ raw: redirect(302, "/to") }]);
  add(`${api}: 302 error`, [{ api, path: "/from", redirect: "error" }], [{ raw: redirect(302, "/to") }]);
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
    [{ raw: redirect(302, "http://127.0.0.1:PORT1/other") }, { raw: ok("there") }],
  );
  add(
    `${api}: 21 redirects`,
    [{ api, path: "/0" }],
    Array.from({ length: 21 }, (_, i) => ({ raw: redirect(302, `/${i + 1}`) })),
  );
  add(
    `${api}: status words of the server's`,
    [{ api, path: "/s" }],
    one("HTTP/1.1 200 Fine Thanks\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
  );
  add(
    `${api}: no status words`,
    [{ api, path: "/s" }],
    one("HTTP/1.1 404\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
  );
  add(
    `${api}: repeated answer headers`,
    [{ api, path: "/s" }],
    one("HTTP/1.1 200 OK\r\nSet-Cookie: a=1\r\nX-B: one\r\nx-b: two\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
  );
  add(`${api}: gzip`, [{ api, path: "/z" }], one(encoded("gzip", zlib.gzipSync(text))));
  add(`${api}: deflate (zlib)`, [{ api, path: "/z" }], one(encoded("deflate", zlib.deflateSync(text))));
  add(`${api}: deflate (raw)`, [{ api, path: "/z" }], one(encoded("deflate", zlib.deflateRawSync(text))));
  add(`${api}: br`, [{ api, path: "/z" }], one(encoded("br", zlib.brotliCompressSync(text))));
  add(`${api}: damaged gzip`, [{ api, path: "/z" }], one(encoded("gzip", Buffer.from("not gzip at all"))));
  add(`${api}: unknown encoding`, [{ api, path: "/z" }], one(encoded("snappy", text)));
  add(
    `${api}: chunked`,
    [{ api, path: "/s" }],
    one("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4\r\nabcd\r\n3\r\nefg\r\n0\r\n\r\n"),
  );
  add(
    `${api}: a length longer than the body`,
    [{ api, path: "/bad" }],
    one("HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nshort"),
  );
  add(`${api}: not HTTP`, [{ api, path: "/bad" }], one("hello there\r\n\r\n"));
  add(
    `${api}: closed before an answer`,
    [{ api, path: "/bad" }],
    [
      { raw: "", then: "destroy" },
      { raw: "", then: "destroy" },
    ],
  );
  add(`${api}: nothing listens`, [{ api, path: "/none", port: 2 }], []);
  // Chromium's restricted ports: refused before connecting, also after a redirect, also over https (nothing
  // listens at any of them; 26, 4190 and 6679 are allowed here, refused by the system); port 0 is no address.
  for (const at of [1, 25, 10080, 26, 4190, 6679, 0]) {
    add(`${api}: restricted port ${at}`, [{ api, path: "/x", at }], []);
  }
  add(`${api}: restricted port over https`, [{ api, path: "/x", at: 25, scheme: "https" }], []);
  add(`${api}: redirect to a restricted port`, [{ api, path: "/from" }], one(redirect(302, "http://127.0.0.1:25/x")));
  add(
    `${api}: kept alive`,
    [
      { api, path: "/1" },
      { api, path: "/2", waitMs: 100 },
    ],
    [
      { raw: kept("one"), then: "keep" },
      { raw: kept("two"), then: "keep" },
    ],
  );
  add(`${api}: https GET`, [{ api, path: "/tls" }], one(ok()), true);
  add(
    `${api}: https kept alive`,
    [
      { api, path: "/1" },
      { api, path: "/2", waitMs: 100 },
    ],
    [
      { raw: kept("one"), then: "keep" },
      { raw: kept("two"), then: "keep" },
    ],
    true,
  );
}
add("fetch: timeout before the answer", [{ api: "fetch", path: "/slow", timeoutMs: 400 }], [{ raw: "", then: "hang" }]);
// A zstd frame of one raw block (Node 20 has no zstd writer): magic, a single-segment header with the size in
// one byte, the block header (last, raw, the size), the bytes.
const zstd = Buffer.concat([
  Buffer.from([0x28, 0xb5, 0x2f, 0xfd, 0x20, text.length, (1 | (text.length << 3)) & 0xff, (text.length << 3) >> 8, 0]),
  text,
]);
add("fetch: zstd", [{ api: "fetch", path: "/z" }], one(encoded("zstd", zstd)));
add("request: zstd", [{ api: "request", path: "/z" }], one(encoded("zstd", zstd)));

/** The app Electron runs: makes a case's calls when asked on stdin, answers on stdout (one JSON line each). */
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
async function runFetch(call, url, ses) {
  const init = {};
  if (call.method) init.method = call.method;
  if (call.headers) init.headers = call.headers;
  if (call.body !== undefined) init.body = call.bodyKind === "bytes" ? new Uint8Array(Buffer.from(call.body, "latin1")) : call.body;
  if (call.redirect) init.redirect = call.redirect;
  if (call.timeoutMs) init.signal = AbortSignal.timeout(call.timeoutMs);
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
      response.on("data", (chunk) => chunks.push(chunk));
      response.on("end", () => finish({ statusCode: response.statusCode, statusMessage: response.statusMessage, httpVersion: response.httpVersion, rawHeaders: response.rawHeaders, body: latin1(Buffer.concat(chunks)) }));
      response.on("error", (err) => finish({ bodyError: describe(err) }));
    });
    if (call.body !== undefined) request.write(Buffer.from(call.body, "latin1"));
    request.end();
  });
}
app.whenReady().then(() => {
  const updater = session.fromPartition("electron-updater", { cache: false });
  for (const ses of [session.defaultSession, updater]) ses.setCertificateVerifyProc((request, callback) => callback(0));
  // (stdin does not reach Electron's main process on Windows: the runner talks over a socket)
  require("net").setDefaultAutoSelectFamily(false);
  const control = require("net").connect(Number(process.env.PPO_GOLDEN_CONTROL), "127.0.0.1");
  const say = (value) => control.write(JSON.stringify(value) + "\n");
  const lines = readline.createInterface({ input: control });
  say({ ready: true, electron: process.versions.electron, userAgent: session.defaultSession.getUserAgent(), locale: app.getLocale() });
  lines.on("line", async (line) => {
    const job = JSON.parse(line);
    if (job.quit) { app.quit(); return; }
    const results = [];
    for (const call of job.calls) {
      if (call.waitMs) await new Promise((resolve) => setTimeout(resolve, call.waitMs));
      const url =
        call.at === undefined
          ? (job.tls ? "https" : "http") + "://127.0.0.1:" + (job.port + (call.port || 0)) + call.path
          : (call.scheme || "http") + "://127.0.0.1:" + call.at + call.path;
      const run = call.api === "fetch" ? runFetch(call, url, session.defaultSession) : runRequest(call, url, updater);
      results.push(await Promise.race([run, new Promise((resolve) => setTimeout(() => resolve({ hung: true }), 15000))]));
    }
    say({ results });
  });
});
app.on("window-all-closed", () => undefined);
`;

async function main() {
  const scratch = path.resolve(process.argv[2] ?? "");
  if (!process.argv[2] || (fs.existsSync(scratch) && fs.readdirSync(scratch).length > 0)) {
    console.error("electron_net.golden.ts <empty scratch folder>");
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
  const port = await freePorts(19250, 3);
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
  const child = spawn(path.resolve("node_modules/electron/dist/electron.exe"), [appDir], { env, stdio: "ignore" });
  const killer = setTimeout(() => child.kill(), 10 * 60 * 1000);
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
  for (const c of cases) {
    process.stderr.write(`${c.name}\n`);
    const server = new RawServer();
    await server.listen([port, port + 1], c.tls ? cert : null);
    server.start(c.answers.map((a) => ({ ...a, raw: a.raw.replace(/PORT(\d)/g, (_, i) => String(port + Number(i))) })));
    const answer = nextLine();
    socket.write(`${JSON.stringify({ calls: c.calls, tls: !!c.tls, port })}\n`);
    const { results } = await answer;
    await new Promise((resolve) => setTimeout(resolve, 200));
    out.push({ ...c, requests: [...server.recorded], alpn: c.tls ? [...server.alpn] : undefined, results });
    await server.close();
  }
  socket.write(`${JSON.stringify({ quit: true })}\n`);
  await new Promise((resolve) => child.once("exit", resolve));
  clearTimeout(killer);
  control.close();
  let json = JSON.stringify(
    { electron: hello.electron, userAgent: hello.userAgent, locale: hello.locale, cases: out },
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
