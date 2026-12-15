/**
 * How long a connection to a port nothing listens on takes to fail, in the launcher's Node (20.19.1, libuv
 * 1.46: `net.connect`, `fetch`, `http.get`) and in its Electron's `net` (Chromium 132: `net.fetch`,
 * `net.request`), by address: 127.0.0.1, another address of 127.0.0.0/8, ::1, an IPv4-mapped 127.0.0.1,
 * 0.0.0.0 and this PC's own network address. Windows sends the SYN again after a refusal (about 2 s in
 * all) unless the socket was told not to (`SIO_TCP_INITIAL_RTO`), which libuv does for a loopback address.
 * A handful of connections only: thousands to closed ports hold up this PC's loopback (PORTING.md).
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/http/tests/golden/refused_connect.golden.ts <scratch folder> > src-tauri/crates/http/tests/golden/refused_connect.json
 */
import { spawn } from "child_process";
import fs from "fs";
import http from "http";
import net from "net";
import os from "os";
import path from "path";

net.setDefaultAutoSelectFamily(false);

type Try = { ms: number; error: string; message?: string };

/** A port nothing listens on: a listener's, closed. */
async function closedPort(host: string): Promise<number> {
  const server = net.createServer();
  await new Promise<void>((resolve) => server.listen(0, host, () => resolve()));
  const { port } = server.address() as net.AddressInfo;
  await new Promise((resolve) => server.close(resolve));
  return port;
}

const ms = (began: bigint) => Math.round(Number(process.hrtime.bigint() - began) / 1e5) / 10;

function netConnect(host: string, port: number): Promise<Try> {
  return new Promise((resolve) => {
    const began = process.hrtime.bigint();
    const socket = net.connect({ host, port });
    socket.once("connect", () => {
      socket.destroy();
      resolve({ ms: ms(began), error: "connected" });
    });
    socket.once("error", (err: NodeJS.ErrnoException) =>
      resolve({ ms: ms(began), error: `${err.code}`, message: err.message }),
    );
  });
}

async function nodeFetch(url: string): Promise<Try> {
  const began = process.hrtime.bigint();
  try {
    await fetch(url);
    return { ms: ms(began), error: "answered" };
  } catch (err) {
    const cause = (err as { cause?: NodeJS.ErrnoException }).cause;
    return { ms: ms(began), error: `${(err as Error).message}: ${cause?.code}`, message: cause?.message };
  }
}

function nodeHttp(url: string): Promise<Try> {
  return new Promise((resolve) => {
    const began = process.hrtime.bigint();
    http
      .get(url, (res) => {
        res.resume();
        resolve({ ms: ms(began), error: "answered" });
      })
      .once("error", (err: NodeJS.ErrnoException) =>
        resolve({ ms: ms(began), error: `${err.code}`, message: err.message }),
      );
  });
}

/** The PC's own IPv4 network address (not loopback), if it has one. */
function ownAddress(): string | null {
  for (const list of Object.values(os.networkInterfaces())) {
    for (const a of list ?? []) {
      if (a.family === "IPv4" && !a.internal) {
        return a.address;
      }
    }
  }
  return null;
}

const APP = String.raw`
const { app, net, session } = require("electron");
const fs = require("fs");
app.setPath("userData", process.env.PPO_GOLDEN_USER_DATA);
const jobs = JSON.parse(process.env.PPO_GOLDEN_JOBS);
const ms = (began) => Math.round(Number(process.hrtime.bigint() - began) / 1e5) / 10;
function viaFetch(url) {
  const began = process.hrtime.bigint();
  return session.defaultSession.fetch(url).then(
    () => ({ ms: ms(began), error: "answered" }),
    (err) => ({ ms: ms(began), error: String(err.message) }),
  );
}
function viaRequest(url) {
  return new Promise((resolve) => {
    const began = process.hrtime.bigint();
    const request = net.request({ url, session: session.fromPartition("electron-updater", { cache: false }) });
    request.on("response", (res) => { res.on("data", () => undefined); resolve({ ms: ms(began), error: "answered" }); });
    request.on("error", (err) => resolve({ ms: ms(began), error: String(err.message) }));
    request.end();
  });
}
app.whenReady().then(async () => {
  const out = [];
  for (const job of jobs) {
    const tries = [];
    for (let i = 0; i < job.tries; i++) {
      tries.push(await (job.api === "fetch" ? viaFetch(job.url) : viaRequest(job.url)));
    }
    out.push({ ...job, tries });
  }
  fs.writeFileSync(process.env.PPO_GOLDEN_OUT, JSON.stringify(out));
  app.quit();
});
app.on("window-all-closed", () => undefined);
`;

async function main() {
  if (!process.argv[2]) {
    console.error("refused_connect.golden.ts <scratch folder>");
    process.exit(2);
  }
  // (a folder of this run's own: run.js runs the script again when this PC's loopback held it up)
  const scratch = path.join(path.resolve(process.argv[2]), `run-${process.pid}`);
  const v4 = await closedPort("127.0.0.1");
  const v6 = await closedPort("::1");
  const own = ownAddress();
  const targets: { name: string; host: string; port: number; loopback: boolean }[] = [
    { name: "127.0.0.1", host: "127.0.0.1", port: v4, loopback: true },
    { name: "127.0.0.2", host: "127.0.0.2", port: v4, loopback: true },
    { name: "127.255.255.254", host: "127.255.255.254", port: v4, loopback: true },
    { name: "::1", host: "::1", port: v6, loopback: true },
    { name: "0.0.0.0", host: "0.0.0.0", port: v4, loopback: true },
    { name: "::ffff:127.0.0.1", host: "::ffff:127.0.0.1", port: v4, loopback: false },
  ];
  if (own) {
    targets.push({ name: "own address", host: own, port: v4, loopback: false });
  }
  const node: unknown[] = [];
  for (const t of targets) {
    const tries: Try[] = [];
    for (let i = 0; i < (t.loopback ? 3 : 1); i++) {
      tries.push(await netConnect(t.host, t.port));
    }
    node.push({ api: "net.connect", target: t.name, tries });
  }
  const urls: [string, string, number][] = [
    ["127.0.0.1", `http://127.0.0.1:${v4}/`, 3],
    ["127.0.0.2", `http://127.0.0.2:${v4}/`, 1],
    ["::1", `http://[::1]:${v6}/`, 1],
    ["0.0.0.0", `http://0.0.0.0:${v4}/`, 1],
    ["::ffff:127.0.0.1", `http://[::ffff:127.0.0.1]:${v4}/`, 1],
  ];
  for (const [api, call] of [
    ["fetch", nodeFetch],
    ["http.get", nodeHttp],
  ] as const) {
    for (const [target, url, count] of urls) {
      const tries: Try[] = [];
      for (let i = 0; i < count; i++) {
        tries.push(await call(url));
      }
      node.push({ api, target, tries });
    }
  }

  const appDir = path.join(scratch, "app");
  fs.mkdirSync(appDir, { recursive: true });
  fs.writeFileSync(
    path.join(appDir, "package.json"),
    JSON.stringify({ name: "refused-connect", version: "1.0.0", main: "main.js" }),
  );
  fs.writeFileSync(path.join(appDir, "main.js"), APP);
  const jobs = [
    { api: "fetch", target: "127.0.0.1", url: `http://127.0.0.1:${v4}/`, tries: 3 },
    { api: "request", target: "127.0.0.1", url: `http://127.0.0.1:${v4}/`, tries: 3 },
    { api: "fetch", target: "127.0.0.2", url: `http://127.0.0.2:${v4}/`, tries: 2 },
    { api: "fetch", target: "::1", url: `http://[::1]:${v6}/`, tries: 2 },
    { api: "fetch", target: "localhost", url: `http://localhost:${v4}/`, tries: 1 },
  ];
  if (own) {
    jobs.push({ api: "fetch", target: "own address", url: `http://${own}:${v4}/`, tries: 1 });
  }
  const outFile = path.join(scratch, "electron.json");
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    PPO_GOLDEN_USER_DATA: path.join(scratch, "user-data"),
    PPO_GOLDEN_JOBS: JSON.stringify(jobs),
    PPO_GOLDEN_OUT: outFile,
  };
  delete env.ELECTRON_RUN_AS_NODE;
  delete env.NODE_OPTIONS;
  const child = spawn(path.resolve("node_modules/electron/dist/electron.exe"), [appDir], { env, stdio: "ignore" });
  const killer = setTimeout(() => child.kill(), 2 * 60 * 1000);
  await new Promise((resolve) => child.once("exit", resolve));
  clearTimeout(killer);
  const electron = (JSON.parse(fs.readFileSync(outFile, "utf8")) as { url: string }[]).map(
    ({ url: _url, ...rest }) => rest,
  );
  let out = JSON.stringify(
    {
      node: process.versions.node,
      uv: process.versions.uv,
      os: os.release(),
      ownAddress: own !== null,
      nodeTries: node,
      electronTries: electron,
    },
    null,
    1,
  );
  out = out.split(`:${v4}`).join(":<v4>").split(`:${v6}`).join(":<v6>");
  if (own) {
    out = out.split(own).join("<own>");
  }
  process.stdout.write(`${out}\n`);
  process.exit(0);
}

void main();
