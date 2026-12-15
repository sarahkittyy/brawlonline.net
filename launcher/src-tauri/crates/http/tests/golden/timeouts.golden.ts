/**
 * The time limits of Node's fetch (Node 20.19.1's undici 6.21.2, as in the launcher's Electron 34) that a caller
 * meets, and whether Node's http and Electron's net have such limits: every case at once against stand-in servers
 * on 127.0.0.1 that stall, for 640 s (one wait for all). undici's Client defaults: `headersTimeout` 300 s (from the
 * request's sending to the whole head), `bodyTimeout` 300 s (between two pieces of the body), `keepAliveMaxTimeout`
 * 600 s (the most a server's `Keep-Alive: timeout` keeps a connection). For each case: the error with its name,
 * message, code and cause (of fetch, or of reading the body) and the seconds it took, rounded; `pending` for a call
 * that had not ended when the run ended; the requests each server got (`conn`: the connections in the order they
 * first carried a request of the case, `step`: the path's last part); and for the stalled redirect the second at
 * which the server saw its connection closed. The servers' times (120 s, 580 s, 620 s) and the limits are written
 * here in seconds: tests/golden_timeouts.rs runs the same cases with every time scaled down.
 *
 * Paths are /<behaviour>/<case>/<step>; each case has its own connections (the cap cases their own ports, so that
 * an idle connection of one cannot carry another's request). This script is the runner: it holds the servers,
 * makes the Node calls itself and starts the real Electron on a small app in the scratch folder for the `net`
 * calls (as electron_net.golden.ts). Each listener is warmed before use (a first connection made and closed); a run
 * in which a connection was held up (PORT_NOTES.md) says so and writes no file.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/http/tests/golden/timeouts.golden.ts <empty scratch folder> > src-tauri/crates/http/tests/golden/timeouts.json
 */
import { spawn } from "child_process";
import fs from "fs";
import http from "http";
import net from "net";
import path from "path";
import tls from "tls";

import { describe, freePorts, testCertificate, warm, warmRetries } from "./_raw_server";

net.setDefaultAutoSelectFamily(false);
process.env.NODE_TLS_REJECT_UNAUTHORIZED = "0";

/** How long the run lasts, in seconds; the servers' own times. */
const RUN = 640;
const LATE = 120;
const CAP_BEFORE = 580;
const CAP_AFTER = 620;

type Stack = "fetch" | "http" | "net.fetch" | "net.request";
type Case = {
  name: string;
  stack: Stack;
  behaviour: string;
  key: string;
  port: number;
  scheme: "http" | "https";
};
const cases: Case[] = [];
const add = (name: string, stack: Stack, behaviour: string, port = 0, scheme: "http" | "https" = "http") =>
  cases.push({
    name,
    stack,
    behaviour,
    key: name.replace(/[^a-z0-9]+/gi, "-").toLowerCase(),
    port,
    scheme,
  });

// Node's fetch.
add("fetch: accepted, no answer", "fetch", "silent");
add("fetch: https, no answer after the handshake", "fetch", "silent", 1, "https");
add("fetch: a head that stops after its status line (a header line at 120 s)", "fetch", "partial-head");
add("fetch: the head and half the body", "fetch", "half");
add("fetch: the head, half the body, a piece at 120 s", "fetch", "trickle");
add("fetch: a redirect whose body stops", "fetch", "redirect-stall");
add("fetch: Keep-Alive timeout=3600, the second asked at 580 s", "fetch", "cap-before", 2);
add("fetch: Keep-Alive timeout=3600, the second asked at 620 s", "fetch", "cap-after", 3);
// Node's http (no timeout given: the launcher's two calls always give one).
add("http.get: accepted, no answer (no agent)", "http", "silent");
add("http.get: the head and half the body (no agent)", "http", "half");
// Electron's net.
add("net.fetch: accepted, no answer", "net.fetch", "silent");
add("net.fetch: the head and half the body", "net.fetch", "half");
add("net.request: accepted, no answer", "net.request", "silent");
add("net.request: the head and half the body", "net.request", "half");

let base = 0;
/** When the calls were made: the servers' times are from it. */
let started = Date.now();
const at = (seconds: number) => new Promise((resolve) => setTimeout(resolve, started + seconds * 1000 - Date.now()));
const secondsSince = (from: number) => Math.round((Date.now() - from) / 1000);

type Seen = { conn: number; step: string };
const requests = new Map<string, Seen[]>();
const connsOf = new Map<string, net.Socket[]>();
const closed = new Map<string, (number | null)[]>();
const sockets = new Set<net.Socket>();

/** What a server does with a request for `/<behaviour>/<key>/<step>` on `socket`. */
function answer(socket: net.Socket, behaviour: string, key: string, step: string): void {
  switch (behaviour) {
    case "silent":
      return;
    case "partial-head":
      socket.write("HTTP/1.1 200 OK\r\n");
      void at(LATE).then(() => socket.write("X-Late: 1\r\n"));
      return;
    case "half":
      socket.write("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf");
      return;
    case "trickle":
      socket.write("HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\nhalf");
      void at(LATE).then(() => socket.write("more"));
      return;
    case "redirect-stall":
      if (step === "from") {
        socket.write(`HTTP/1.1 302 Found\r\nLocation: /${behaviour}/${key}/to\r\nContent-Length: 10\r\n\r\nhalf`);
      } else {
        socket.write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        socket.end();
      }
      return;
    case "cap-before":
    case "cap-after":
      if (step === "1") {
        socket.write("HTTP/1.1 200 OK\r\nKeep-Alive: timeout=3600\r\nContent-Length: 3\r\n\r\none");
      } else {
        socket.write("HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\ntwo");
        socket.end();
      }
      return;
    default:
      socket.write("HTTP/1.1 599 No Such Behaviour\r\nContent-Length: 0\r\n\r\n");
  }
}

function onSocket(socket: net.Socket): void {
  sockets.add(socket);
  socket.on("error", () => undefined);
  let got = "";
  socket.on("data", (chunk: Buffer) => {
    got += chunk.toString("latin1");
    let end: number;
    while ((end = got.indexOf("\r\n\r\n")) >= 0) {
      const head = got.slice(0, end);
      got = got.slice(end + 4);
      const [, behaviour = "", key = "", step = ""] = (head.split(" ")[1] ?? "").split("/");
      const conns = connsOf.get(key) ?? [];
      connsOf.set(key, conns);
      if (!conns.includes(socket)) {
        conns.push(socket);
        const index = conns.length - 1;
        socket.on("close", () => {
          const list = closed.get(key) ?? [];
          list[index] = secondsSince(started);
          closed.set(key, list);
        });
      }
      const list = requests.get(key) ?? [];
      list.push({ conn: conns.indexOf(socket), step });
      requests.set(key, list);
      answer(socket, behaviour, key, step);
    }
  });
}

async function listen(server: net.Server, port: number): Promise<void> {
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", () => resolve());
  });
  await warm(port);
}

const results = new Map<string, unknown>();

async function runFetch(c: Case): Promise<unknown> {
  const url = (step: string) => `${c.scheme}://127.0.0.1:${base + c.port}/${c.behaviour}/${c.key}/${step}`;
  const start = Date.now();
  const one = async (step: string): Promise<Record<string, unknown>> => {
    let response: Response;
    try {
      response = await fetch(url(step));
    } catch (err) {
      return { error: describe(err), seconds: secondsSince(start) };
    }
    const out: Record<string, unknown> = {
      status: response.status,
      url: response.url.replace(/^.*\//, ""),
    };
    try {
      out.body = await response.text();
    } catch (err) {
      out.bodyError = describe(err);
    }
    out.seconds = secondsSince(start);
    return out;
  };
  if (c.behaviour.startsWith("cap")) {
    const first = await one("1");
    await at(c.behaviour === "cap-before" ? CAP_BEFORE : CAP_AFTER);
    return { first, second: await one("2") };
  }
  return one(c.behaviour === "redirect-stall" ? "from" : "1");
}

function runHttp(c: Case): Promise<unknown> {
  const start = Date.now();
  return new Promise((resolve) => {
    const request = http.get(
      {
        host: "127.0.0.1",
        port: base + c.port,
        path: `/${c.behaviour}/${c.key}/1`,
        agent: false,
      },
      (response) => {
        response.on("data", () => undefined);
        response.on("end", () =>
          resolve({
            statusCode: response.statusCode,
            seconds: secondsSince(start),
          }),
        );
        response.on("error", (err) => resolve({ bodyError: describe(err), seconds: secondsSince(start) }));
      },
    );
    request.on("error", (err) => resolve({ error: describe(err), seconds: secondsSince(start) }));
  });
}

/** The app Electron runs: makes every `net` call at once when asked, and says each result as it comes. */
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
const seconds = (start) => Math.round((Date.now() - start) / 1000);
async function runFetch(url, ses) {
  const start = Date.now();
  let response;
  try {
    response = await ses.fetch(url);
  } catch (err) {
    return { error: describe(err), seconds: seconds(start) };
  }
  const out = { status: response.status };
  try {
    out.body = Buffer.from(await response.arrayBuffer()).toString("latin1");
  } catch (err) {
    out.bodyError = describe(err);
  }
  out.seconds = seconds(start);
  return out;
}
function runRequest(url, ses) {
  const start = Date.now();
  return new Promise((resolve) => {
    const request = net.request({ url, session: ses });
    request.on("error", (err) => resolve({ error: describe(err), seconds: seconds(start) }));
    request.on("response", (response) => {
      response.on("data", () => undefined);
      response.on("end", () => resolve({ statusCode: response.statusCode, seconds: seconds(start) }));
      response.on("error", (err) => resolve({ bodyError: describe(err), seconds: seconds(start) }));
    });
    request.end();
  });
}
app.whenReady().then(() => {
  const updater = session.fromPartition("electron-updater", { cache: false });
  require("net").setDefaultAutoSelectFamily(false);
  const control = require("net").connect(Number(process.env.PPO_GOLDEN_CONTROL), "127.0.0.1");
  const say = (value) => control.write(JSON.stringify(value) + "\n");
  const lines = readline.createInterface({ input: control });
  say({ ready: true, electron: process.versions.electron });
  lines.on("line", (line) => {
    const job = JSON.parse(line);
    if (job.quit) { app.quit(); return; }
    for (const call of job.calls) {
      const run = call.stack === "net.fetch" ? runFetch(call.url, session.defaultSession) : runRequest(call.url, updater);
      run.then((result) => say({ name: call.name, result }));
    }
  });
});
app.on("window-all-closed", () => undefined);
`;

async function startElectron(scratch: string, controlPort: number) {
  const appDir = path.join(scratch, "app");
  fs.mkdirSync(appDir, { recursive: true });
  const version = JSON.parse(fs.readFileSync(path.resolve("release/app/package.json"), "utf8")).version;
  fs.writeFileSync(
    path.join(appDir, "package.json"),
    JSON.stringify({
      name: "brawl-online-launcher",
      productName: "Brawl Online",
      version,
      main: "main.js",
    }),
  );
  fs.writeFileSync(path.join(appDir, "main.js"), APP);
  // (the runner's own warm-up connection to the control port sends nothing: Electron's is the one that says ready)
  let ready: (value: { socket: net.Socket; hello: { electron: string } }) => void = () => undefined;
  const hello = new Promise<{
    socket: net.Socket;
    hello: { electron: string };
  }>((resolve) => {
    ready = resolve;
  });
  const control = net.createServer((socket) => {
    socket.on("error", () => undefined);
    let pending = "";
    socket.on("data", (data: Buffer) => {
      pending += data.toString("utf8");
      let end: number;
      while ((end = pending.indexOf("\n")) >= 0) {
        const line = JSON.parse(pending.slice(0, end));
        pending = pending.slice(end + 1);
        if (line.ready) {
          ready({ socket, hello: line });
        } else {
          results.set(line.name, line.result);
        }
      }
    });
  });
  await listen(control, controlPort);
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    PPO_GOLDEN_USER_DATA: path.join(scratch, "user-data"),
    PPO_GOLDEN_CONTROL: String(controlPort),
  };
  delete env.ELECTRON_RUN_AS_NODE;
  delete env.NODE_OPTIONS;
  const child = spawn(path.resolve("node_modules/electron/dist/electron.exe"), [appDir], { env, stdio: "ignore" });
  process.stderr.write(`electron pid ${child.pid}\n`);
  const { socket, hello: said } = await hello;
  return { child, socket, control, hello: said };
}

async function main() {
  const scratch = path.resolve(process.argv[2] ?? "");
  if (!process.argv[2] || (fs.existsSync(scratch) && fs.readdirSync(scratch).length > 0)) {
    console.error("timeouts.golden.ts <empty scratch folder>");
    process.exit(2);
  }
  base = await freePorts(20420, 5);
  const cert = testCertificate();
  const plain = net.createServer(onSocket);
  const secure = tls.createServer({ key: cert.key, cert: cert.cert }, onSocket);
  secure.on("tlsClientError", () => undefined);
  const capBefore = net.createServer(onSocket);
  const capAfter = net.createServer(onSocket);
  await listen(plain, base);
  await listen(secure, base + 1);
  await listen(capBefore, base + 2);
  await listen(capAfter, base + 3);
  const electron = await startElectron(scratch, base + 4);
  const netCalls = cases
    .filter((c) => c.stack.startsWith("net."))
    .map((c) => ({
      name: c.name,
      stack: c.stack,
      url: `http://127.0.0.1:${base + c.port}/${c.behaviour}/${c.key}/1`,
    }));
  started = Date.now();
  electron.socket.write(`${JSON.stringify({ calls: netCalls })}\n`);
  for (const c of cases.filter((c) => !c.stack.startsWith("net."))) {
    void (c.stack === "fetch" ? runFetch(c) : runHttp(c)).then((result) => results.set(c.name, result));
  }
  for (let s = 60; s < RUN; s += 60) {
    await at(s);
    process.stderr.write(`${s} s: ${results.size} of ${cases.length} ended\n`);
  }
  await at(RUN);
  const out = cases.map((c) => ({
    name: c.name,
    stack: c.stack,
    behaviour: c.behaviour,
    port: c.port,
    scheme: c.scheme,
    result: results.get(c.name) ?? { pending: true },
    requests: requests.get(c.key) ?? [],
    ...(c.behaviour === "redirect-stall" ? { closed: closed.get(c.key) ?? [] } : {}),
  }));
  electron.socket.write(`${JSON.stringify({ quit: true })}\n`);
  await Promise.race([
    new Promise((resolve) => electron.child.once("exit", resolve)),
    new Promise((resolve) => setTimeout(resolve, 15000)),
  ]);
  if (electron.child.exitCode === null) {
    electron.child.kill();
  }
  for (const socket of sockets) {
    socket.destroy();
  }
  for (const server of [plain, secure, capBefore, capAfter, electron.control]) {
    server.close();
  }
  let json = JSON.stringify(
    {
      node: process.versions.node,
      electron: electron.hello.electron,
      run: RUN,
      cases: out,
    },
    null,
    1,
  );
  // A connection this PC held up (PORT_NOTES.md) makes the file useless: it is not written.
  if (/ETIMEDOUT|ECONNRESET|UND_ERR_CONNECT_TIMEOUT|ERR_CONNECTION_TIMED_OUT|ERR_CONNECTION_RESET/.test(json)) {
    process.stderr.write(`a connection was held up; run again\n${json}\n`);
    process.exit(3);
  }
  for (const i of [0, 1, 2, 3]) {
    json = json.split(String(base + i)).join(`<p${i}>`);
  }
  process.stderr.write(
    `listeners warmed; ${warmRetries()} first connections did not get through and were made again\n`,
  );
  process.stdout.write(`${json}\n`);
  process.exit(0);
}

void main();
