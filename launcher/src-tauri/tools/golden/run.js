/* eslint-disable */
// Runs a TypeScript file of the launcher's with its path aliases (@common/..., utils/...), under the
// launcher's own Electron as Node (so native modules such as better-sqlite3 load):
//   node src-tauri/tools/golden/run.js <script.ts> [args...]
//
// A script that names 127.0.0.1 connects to this computer over TCP, and on the PC the port is made on
// those connections stop getting through for minutes at a time (every program's, to any address of
// this computer, to a listener just opened as to one open for an hour). For such a script a watcher
// here connects to a listener of its own every 200 ms (each try given 0.5 s), as
// ppo_common::testing::loopback does in the Rust tests. When one of its connections did not get
// through while the script ran, what the script wrote is not trusted: the script runs again once
// connections have got through for 30 s (waiting at most 10 minutes), at most 3 times, each time
// printed on stderr with the try that failed. Its standard output is kept back until a run is
// trusted and then written as it came; a script that writes its files itself empties its scratch
// folder at its start. A run in which every connection got through is the answer, whatever its exit.
const { spawn } = require("child_process");
const fs = require("fs");
const net = require("net");
const path = require("path");

const launcher = path.resolve(__dirname, "..", "..", "..");
const electron = path.join(
  launcher,
  "node_modules",
  "electron",
  "dist",
  process.platform === "win32"
    ? "electron.exe"
    : process.platform === "darwin"
    ? "Electron.app/Contents/MacOS/Electron"
    : "electron",
);
const [script, ...args] = process.argv.slice(2);
if (!script) {
  console.error("node run.js <script.ts> [args...]");
  process.exit(2);
}

const AGAIN = 3;
const WAIT_MS = 10 * 60 * 1000;
// A stretch is not one block: tries fail with gaps of a few seconds between (see loopback.rs).
const SETTLED_MS = 30 * 1000;

function start(stdout) {
  return spawn(electron, ["-r", "ts-node/register", "-r", "tsconfig-paths/register", path.resolve(script), ...args], {
    cwd: launcher,
    stdio: ["inherit", stdout, "inherit"],
    env: { ...process.env, ELECTRON_RUN_AS_NODE: "1", TS_NODE_TRANSPILE_ONLY: "true", TS_NODE_PROJECT: path.join(launcher, "tsconfig.json") },
  });
}

/** Connects to a listener of its own every 200 ms; `failures` holds [time, what] of the tries that did not get through. */
async function watcher() {
  if (net.setDefaultAutoSelectFamily) net.setDefaultAutoSelectFamily(false);
  const server = net.createServer((socket) => socket.destroy());
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  server.unref();
  const port = server.address().port;
  const w = { failures: [], lastTry: 0 };
  const tryOnce = () => {
    const began = Date.now();
    const socket = net.connect({ host: "127.0.0.1", port });
    let done = false;
    const end = (failure) => {
      if (done) return;
      done = true;
      clearTimeout(limit);
      socket.destroy();
      if (failure) w.failures.push([began, failure]);
      w.lastTry = began;
      setTimeout(tryOnce, Math.max(0, 200 - (Date.now() - began))).unref();
    };
    const limit = setTimeout(() => end("no connection in 0.5 s"), 500);
    socket.once("connect", () => end(null));
    socket.once("error", (e) => end(e.code || e.message));
  };
  tryOnce();
  return w;
}

const heldUp = (w, since) => w.failures.find(([t]) => t >= since);

/** Waits until no try failed in the SETTLED_MS before a try made at or after `after` (at most WAIT_MS). */
async function settled(w, after) {
  const until = Date.now() + WAIT_MS;
  for (;;) {
    const last = w.failures.length ? w.failures[w.failures.length - 1][0] : 0;
    if (w.lastTry >= after && w.lastTry - Math.max(last, after - SETTLED_MS) >= SETTLED_MS) return true;
    if (Date.now() > until) return false;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

function runOnce() {
  return new Promise((resolve) => {
    const child = start("pipe");
    const pieces = [];
    child.stdout.on("data", (piece) => pieces.push(piece));
    child.on("error", (e) => resolve({ code: 1, out: Buffer.concat(pieces), error: e }));
    child.on("close", (code) => resolve({ code: code ?? 1, out: Buffer.concat(pieces) }));
  });
}

function finish(code, out) {
  if (!out || !out.length) process.exit(code);
  process.stdout.write(out, () => process.exit(code));
}

async function main() {
  if (!fs.readFileSync(path.resolve(script), "utf8").includes("127.0.0.1")) {
    const child = start("inherit");
    child.on("error", (e) => {
      console.error(e);
      process.exit(1);
    });
    child.on("close", (code) => process.exit(code ?? 1));
    return;
  }
  const w = await watcher();
  for (let run = 0; ; run++) {
    const began = Date.now();
    const result = await runOnce();
    if (result.error) console.error(result.error);
    // A try made after the script ended counts for this run as well.
    const ended = Date.now();
    while (w.lastTry < ended) await new Promise((resolve) => setTimeout(resolve, 50));
    const failure = heldUp(w, began);
    if (!failure) return finish(result.code, result.out);
    const what = `run.js: a connection to 127.0.0.1 did not get through while ${path.basename(script)} ran (${failure[1]}, ${
      failure[0] - began
    } ms in; the script's exit ${result.code})`;
    if (run === AGAIN) {
      console.error(`${what}; ran ${AGAIN + 1} times, its output is not trusted`);
      process.exit(1);
    }
    console.error(`${what}; running it again (${run + 1} of ${AGAIN})`);
    if (!(await settled(w, Date.now()))) {
      console.error(`run.js: connections to 127.0.0.1 did not get through for ${WAIT_MS / 1000} s; not run again`);
      process.exit(1);
    }
  }
}

main();
