/* eslint-disable */
/**
 * What electron-updater 6.8.9 does in the launcher's own Electron (34) on Windows, against a local raw
 * HTTP server: the requests as they arrive (bytes of the head), the events and their values, the
 * logger's lines, the check's and the download's outcome and the files left in the cache folder, for
 * many feeds and failures; then the install step with a stand-in installer (which writes down how it
 * was started), in four separate runs because each ends the app.
 *
 *   cd launcher
 *   node src-tauri/crates/main/tests/golden/update_engine_live.golden.js <empty scratch folder> <stand-in.exe>
 *   copy <scratch>/update_engine_live.json src-tauri/crates/main/tests/golden/update_engine_live.json
 *
 * Add --reuse to keep the runs whose result.json is there.
 *
 * Under plain Node this is the runner: it makes an app folder (package.json with the launcher's name,
 * product name and a version) per run and starts Electron on it; under Electron it is that app.
 * Nothing is written outside the scratch folder (userData, the cache folder and resourcesPath are
 * moved there), and nothing is asked of any server but the local one.
 */
const fs = require("fs");
const path = require("path");
const net = require("net");
const crypto = require("crypto");

const RUNS = ["checks", "install", "install-on-quit", "elevate", "enoent"];
const VERSION = "0.2.40";

if (!process.versions.electron || process.env.ELECTRON_RUN_AS_NODE) {
  // The runner.
  const { spawnSync } = require("child_process");
  const scratch = path.resolve(process.argv[2] || "");
  const standIn = process.argv[3] && path.resolve(process.argv[3]);
  if (!process.argv[2] || !standIn || !fs.existsSync(standIn)) {
    console.error("node update_engine_live.golden.js <empty scratch folder> <stand-in.exe>");
    process.exit(2);
  }
  const launcher = path.resolve(__dirname, "../../../../..");
  const electron = path.join(launcher, "node_modules/electron/dist/electron.exe");
  const out = { electron: null, version: VERSION, runs: {} };
  for (const run of RUNS) {
    const dir = path.join(scratch, run);
    const app = path.join(dir, "app");
    fs.mkdirSync(app, { recursive: true });
    fs.writeFileSync(
      path.join(app, "package.json"),
      JSON.stringify({ name: "brawl-online-launcher", productName: "Brawl Online", version: VERSION, main: "main.js" }),
    );
    fs.writeFileSync(path.join(app, "main.js"), `require(${JSON.stringify(__filename)});\n`);
    const env = { ...process.env, PPO_GOLDEN_RUN: run, PPO_GOLDEN_DIR: dir, PPO_GOLDEN_STAND_IN: standIn, PPO_STAND_IN_OUT: path.join(dir, "stand-in.jsonl") };
    delete env.ELECTRON_RUN_AS_NODE;
    delete env.NODE_ENV;
    // --reuse: a run whose result.json is there is not made again.
    const reuse = process.argv[4] === "--reuse" && fs.existsSync(path.join(dir, "result.json"));
    // The ENOENT run: after shell.openPath of the missing installer the app quits ("quit 0") but its
    // process stays; it is ended after a minute.
    const result = reuse
      ? { status: 0 }
      : spawnSync(electron, [app], { env, stdio: "inherit", timeout: run === "enoent" ? 60 * 1000 : 10 * 60 * 1000 });
    if (run === "enoent") {
      result.status = 0;
    }
    if (result.status !== 0) {
      console.error(`run ${run}: exit ${result.status} ${result.error || ""}`);
      process.exit(1);
    }
    // The stand-in runs detached: give it a moment to write.
    const until = Date.now() + 15000;
    const wantsStandIn = run !== "checks" && run !== "enoent";
    while (wantsStandIn && !fs.existsSync(env.PPO_STAND_IN_OUT) && Date.now() < until) {
      spawnSync(process.execPath, ["-e", "setTimeout(() => {}, 200)"]);
    }
    const result2 = JSON.parse(fs.readFileSync(path.join(dir, "result.json"), "utf8"));
    out.electron = result2.electron;
    delete result2.electron;
    const started = fs.existsSync(env.PPO_STAND_IN_OUT)
      ? fs.readFileSync(env.PPO_STAND_IN_OUT, "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l))
      : [];
    // Of the environment only what tells how it was made: the variables that differ from the runner's
    // own environment (Electron's additions) and the update folder variable.
    result2.started = started.map((s) => ({
      exe: norm(s.exe, dir, standIn),
      args: s.args.map((a) => norm(a, dir, standIn)),
      cwdIsRunners: s.cwd === process.cwd(),
      envAdded: Object.keys(s.env)
        .filter((k) => process.env[k] !== s.env[k] && !k.startsWith("PPO_GOLDEN") && k !== "PPO_STAND_IN_OUT")
        .sort()
        .map((k) => [k, norm(s.env[k], dir, standIn)]),
      envMissing: Object.keys(process.env).filter((k) => !(k in s.env) && k !== "ELECTRON_RUN_AS_NODE" && k !== "NODE_ENV").sort(),
    }));
    out.runs[run] = result2;
  }
  fs.writeFileSync(path.join(scratch, "update_engine_live.json"), JSON.stringify(out, null, 1) + "\n");
  console.log(`wrote ${path.join(scratch, "update_engine_live.json")}`);
  process.exit(0);
}

function norm(text, dir, standIn) {
  if (typeof text !== "string") {
    return text;
  }
  return text.split(dir).join("<dir>").split(standIn).join("<stand-in>");
}

// ---------------------------------------------------------------------------------------------
// The app (under Electron).
const { app } = require("electron");
const run = process.env.PPO_GOLDEN_RUN;
const dir = process.env.PPO_GOLDEN_DIR;
const standIn = process.env.PPO_GOLDEN_STAND_IN;
net.setDefaultAutoSelectFamily(false);
app.setPath("userData", path.join(dir, "userData"));
app.setPath("sessionData", path.join(dir, "userData"));
const resources = path.join(dir, "resources");
fs.mkdirSync(resources, { recursive: true });

const launcher = path.resolve(__dirname, "../../../../..");
const updaterModule = require(path.join(launcher, "node_modules/electron-updater"));
const { NsisUpdater } = updaterModule;

const result = { electron: process.versions.electron, scenarios: [] };
function save() {
  fs.writeFileSync(path.join(dir, "result.json"), JSON.stringify(result, null, 1));
}

// The raw server: each request's head as it arrives, answered from `routes`.
let routes = {};
let requests = [];
const server = net.createServer((socket) => {
  let buffer = Buffer.alloc(0);
  socket.on("data", (data) => {
    buffer = Buffer.concat([buffer, data]);
    for (;;) {
      const end = buffer.indexOf("\r\n\r\n");
      if (end < 0) {
        return;
      }
      const head = buffer.subarray(0, end).toString("latin1");
      buffer = buffer.subarray(end + 4);
      requests.push(head);
      const target = head.split("\r\n")[0].split(" ")[1];
      const route = routes[target.split("?")[0]] || { status: 404, headers: [["Content-Type", "text/plain"]], body: "no such file" };
      answer(socket, route);
    }
  });
  socket.on("error", () => {});
});

function answer(socket, route) {
  const body = route.body == null ? Buffer.alloc(0) : Buffer.isBuffer(route.body) ? route.body : Buffer.from(route.body);
  const status = route.status || 200;
  const reason = route.reason || { 200: "OK", 302: "Found", 404: "Not Found", 500: "Internal Server Error" }[status] || "Status";
  let head = `HTTP/1.1 ${status} ${reason}\r\n`;
  const headers = route.headers || [];
  for (const [k, v] of headers) {
    head += `${k}: ${v}\r\n`;
  }
  if (route.chunked) {
    head += "Transfer-Encoding: chunked\r\n\r\n";
    socket.write(head);
    socket.write(`${body.length.toString(16)}\r\n`);
    socket.write(body);
    socket.write("\r\n0\r\n\r\n");
    return;
  }
  if (!headers.some(([k]) => k.toLowerCase() === "content-length")) {
    head += `Content-Length: ${body.length}\r\n`;
  }
  head += "\r\n";
  if (route.trickle) {
    // `trickle` pieces, `route.every` ms apart; `stallAfter` pieces and then nothing.
    socket.write(head);
    const piece = Math.ceil(body.length / route.trickle);
    let i = 0;
    const next = () => {
      if (socket.destroyed) {
        return;
      }
      if (route.stallAfter != null && i >= route.stallAfter) {
        return;
      }
      socket.write(body.subarray(i * piece, (i + 1) * piece));
      i += 1;
      if (i * piece < body.length) {
        setTimeout(next, route.every);
      }
    };
    next();
    return;
  }
  socket.write(Buffer.concat([Buffer.from(head, "latin1"), body]));
}

const sha512 = (b) => crypto.createHash("sha512").update(b).digest("base64");
const sha512hex = (b) => crypto.createHash("sha512").update(b).digest("hex");
const sha256hex = (b) => crypto.createHash("sha256").update(b).digest("hex");

// What each scenario serves. `feed` is the latest.yml text with {sha512}, {sha512hex}, {sha256},
// {size} filled in for `payload`; `files` maps more paths (under the scenario's folder) to routes.
function payloadBytes(name) {
  if (name === "stand-in") {
    return fs.readFileSync(standIn);
  }
  return Buffer.from(`installer ${name} `.repeat(name === "big" ? 40000 : 200));
}
function fill(text, payload) {
  return text
    .split("{sha512}").join(sha512(payload))
    .split("{sha512hex}").join(sha512hex(payload))
    .split("{sha256}").join(sha256hex(payload))
    .split("{size}").join(String(payload.length));
}

const FEED = (version, extra = "", file = "Brawl-Online-Setup-{version}.exe") =>
  `version: ${version}\nfiles:\n  - url: ${file.split("{version}").join(version)}\n    sha512: {sha512}\n    size: {size}\n${extra}path: ${file.split("{version}").join(version)}\nsha512: {sha512}\nreleaseDate: '2026-12-01T10:00:00.000Z'\n`;

const SCENARIOS = [
  { name: "update", feed: FEED("0.2.41"), download: { at: "Brawl-Online-Setup-0.2.41.exe" } },
  { name: "again", sameUpdaterAs: "update", feed: FEED("0.2.41"), download: { at: "Brawl-Online-Setup-0.2.41.exe" } },
  { name: "cached", cacheOf: "update", feed: FEED("0.2.41"), download: { at: "Brawl-Online-Setup-0.2.41.exe" } },
  { name: "cached-other-sha", cacheOf: "update", payload: "other", feed: FEED("0.2.41"), download: { at: "Brawl-Online-Setup-0.2.41.exe" } },
  { name: "not-newer", feed: FEED("0.2.40") },
  { name: "older", feed: FEED("0.2.39") },
  { name: "prerelease-newer", feed: FEED("0.2.41-beta.1"), download: { at: "Brawl-Online-Setup-0.2.41-beta.1.exe" } },
  { name: "staging-out", feed: FEED("0.2.41", "stagingPercentage: 0\n") },
  { name: "staging-in", feed: FEED("0.2.41", "stagingPercentage: 100\n"), download: { at: "Brawl-Online-Setup-0.2.41.exe" } },
  { name: "staging-nan", feed: FEED("0.2.41", "stagingPercentage: lots\n"), download: { at: "Brawl-Online-Setup-0.2.41.exe" } },
  { name: "min-os-above", feed: FEED("0.2.41", "minimumSystemVersion: 99.0.0\n") },
  { name: "min-os-bad", feed: FEED("0.2.41", "minimumSystemVersion: eleven\n"), download: { at: "Brawl-Online-Setup-0.2.41.exe" } },
  { name: "feed-404", feedRoute: { status: 404, headers: [["Content-Type", "text/html"]], body: "<h1>Not here</h1>" } },
  { name: "feed-500", feedRoute: { status: 500, headers: [["Content-Type", "text/plain"]], body: "it broke" } },
  { name: "feed-500-json", feedRoute: { status: 500, headers: [["Content-Type", "application/json"]], body: '{"error":"it broke","token":"abc"}' } },
  { name: "feed-503-empty", feedRoute: { status: 503, reason: "Service Unavailable", body: "" } },
  { name: "feed-empty", feedRoute: { status: 200, body: "" } },
  { name: "refused", refused: true },
  { name: "bad-yaml", feedRoute: { status: 200, body: "version: [0.2.41\nfiles: x\n" } },
  { name: "html", feedRoute: { status: 200, headers: [["Content-Type", "text/html"]], body: "<html><body>Maintenance</body></html>\n" } },
  { name: "bad-version", feed: FEED("abc") },
  { name: "number-version", feed: FEED("1.2") },
  { name: "redirect-feed", feedRoute: { status: 302, headers: [["Location", "/moved/latest.yml"]] }, moved: true, download: { at: "Brawl-Online-Setup-0.2.41.exe" } },
  { name: "redirect-download", feed: FEED("0.2.41"), download: { at: "Brawl-Online-Setup-0.2.41.exe", redirectTo: "/files/real.exe" } },
  { name: "sha-mismatch", feed: FEED("0.2.41").split("{sha512}").join("AAAA"), download: { at: "Brawl-Online-Setup-0.2.41.exe" } },
  { name: "download-404", feed: FEED("0.2.41") },
  { name: "download-500", feed: FEED("0.2.41"), download: { at: "Brawl-Online-Setup-0.2.41.exe", route: { status: 500, body: "no" } } },
  { name: "no-length", feed: FEED("0.2.41"), download: { at: "Brawl-Online-Setup-0.2.41.exe", chunked: true } },
  {
    name: "sha512-hex",
    feed: `version: 0.2.41\nfiles:\n  - url: Brawl-Online-Setup-0.2.41.exe\n    sha512: {sha512hex}\n    size: {size}\n`,
    download: { at: "Brawl-Online-Setup-0.2.41.exe" },
  },
  {
    name: "sha2-only",
    feed: `version: 0.2.41\nfiles:\n  - url: Brawl-Online-Setup-0.2.41.exe\n    sha2: {sha256}\n    size: {size}\n`,
    download: { at: "Brawl-Online-Setup-0.2.41.exe" },
  },
  { name: "no-checksum", feed: `version: 0.2.41\nfiles:\n  - url: Brawl-Online-Setup-0.2.41.exe\n    size: {size}\n` },
  { name: "no-files", feed: `version: 0.2.41\nreleaseDate: '2026-12-01T10:00:00.000Z'\nreleaseNotes: hello\n` },
  {
    name: "path-legacy",
    feed: `version: 0.2.41\npath: Brawl-Online-Setup-0.2.41.exe\nsha512: {sha512}\n`,
    download: { at: "Brawl-Online-Setup-0.2.41.exe" },
  },
  { name: "url-encoded", feed: FEED("0.2.41", "", "Brawl%20Online%20Setup%20{version}.exe"), download: { at: "Brawl%20Online%20Setup%200.2.41.exe" } },
  { name: "sub-folder", feed: FEED("0.2.41", "", "win/x64/Brawl-Online-Setup-{version}.exe"), download: { at: "win/x64/Brawl-Online-Setup-0.2.41.exe" } },
  { name: "base-query", feed: FEED("0.2.41"), baseQuery: "?channel=beta", download: { at: "Brawl-Online-Setup-0.2.41.exe" } },
  {
    name: "admin",
    feed: `version: 0.2.41\nfiles:\n  - url: Brawl-Online-Setup-0.2.41.exe\n    sha512: {sha512}\n    size: {size}\n    isAdminRightsRequired: true\n`,
    download: { at: "Brawl-Online-Setup-0.2.41.exe" },
  },
  {
    name: "two-files",
    feed: `version: 0.2.41\nfiles:\n  - url: Brawl-Online-0.2.41.zip\n    sha512: {sha512}\n  - url: Brawl-Online-Setup-0.2.41-ia32.exe\n    sha512: {sha512}\n  - url: Brawl-Online-Setup-0.2.41-x64.exe\n    sha512: {sha512}\n    size: {size}\n`,
    download: { at: "Brawl-Online-Setup-0.2.41-x64.exe" },
  },
  { name: "web-installer", feed: FEED("0.2.41", "packages:\n  x64:\n    path: Brawl-Online-0.2.41-x64.nsis.7z\n    sha512: {sha512}\n") },
  { name: "trickle", payload: "big", feed: FEED("0.2.41"), download: { at: "Brawl-Online-Setup-0.2.41.exe", trickle: 6, every: 450 } },
  { name: "cancel", payload: "big", feed: FEED("0.2.41"), download: { at: "Brawl-Online-Setup-0.2.41.exe", trickle: 10, every: 300, stallAfter: 2 }, cancelAfterMs: 1500 },
  { name: "notify", notify: true, feed: FEED("0.2.41"), download: { at: "Brawl-Online-Setup-0.2.41.exe" } },
  { name: "notify-none", notify: true, feed: FEED("0.2.40") },
];

const INSTALL_SCENARIO = { name: "install", payload: "stand-in", feed: FEED("0.2.41"), download: { at: "Brawl-Online-Setup-0.2.41.exe" } };

function summarize(value) {
  return JSON.parse(
    JSON.stringify(value, (k, v) => (typeof v === "string" ? norm(v, dir, standIn) : v)),
  );
}

const updaters = {};

async function runScenario(s, port) {
  const base = `/s/${s.sameUpdaterAs || s.name}`;
  const payload = payloadBytes(s.payload || "default");
  routes = {};
  requests = [];
  const feedText = s.feed && fill(s.feed, payload);
  if (s.feedRoute) {
    routes[`${base}/latest.yml`] = s.feedRoute;
  } else if (feedText) {
    routes[`${base}/latest.yml`] = { status: 200, headers: [["Content-Type", "application/x-yaml"]], body: feedText };
  }
  if (s.moved) {
    routes["/moved/latest.yml"] = { status: 200, body: fill(FEED("0.2.41"), payload) };
    routes["/moved/Brawl-Online-Setup-0.2.41.exe"] = { status: 200, headers: [["Content-Type", "application/octet-stream"]], body: payload };
  }
  if (s.download) {
    const at = `${base}/${s.download.at}`;
    if (s.download.redirectTo) {
      routes[at] = { status: 302, headers: [["Location", s.download.redirectTo]] };
      routes[s.download.redirectTo] = { status: 200, headers: [["Content-Type", "application/octet-stream"]], body: payload };
    } else if (s.download.route) {
      routes[at] = s.download.route;
    } else {
      routes[at] = { status: 200, headers: [["Content-Type", "application/octet-stream"]], body: payload, chunked: s.download.chunked, trickle: s.download.trickle, every: s.download.every, stallAfter: s.download.stallAfter };
    }
  }

  const cacheRoot = path.join(dir, "cache", s.cacheOf || s.sameUpdaterAs || s.name);
  process.env.LOCALAPPDATA = cacheRoot;
  const devConfig = path.join(dir, "dev-app-update.yml");
  fs.writeFileSync(devConfig, "provider: generic\nurl: https://example.invalid/unused\nupdaterCacheDirName: brawl-online-launcher-updater\n");

  const logs = [];
  const events = [];
  let updater = s.sameUpdaterAs ? updaters[s.sameUpdaterAs] : null;
  if (!updater) {
    updater = new NsisUpdater();
    updater.updateConfigPath = devConfig;
    updater.forceDevUpdateConfig = true;
    updater.autoDownload = true;
    updater.disableWebInstaller = true;
    updater.disableDifferentialDownload = true;
    updater.autoInstallOnAppQuit = run === "install-on-quit";
    const feedPort = s.refused ? s.refusedPort : port;
    updater.setFeedURL({ provider: "generic", url: `http://127.0.0.1:${feedPort}${base}${s.baseQuery || ""}` });
    updaters[s.name] = updater;
  }
  updater._ppoLogs = logs;
  updater._ppoEvents = events;
  if (!updater._ppoHooked) {
    updater._ppoHooked = true;
    updater.logger = {
      info: (m) => updater._ppoLogs.push(["info", norm(String(m), dir, standIn)]),
      warn: (m) => updater._ppoLogs.push(["warn", norm(String(m), dir, standIn)]),
      error: (m) => updater._ppoLogs.push(["error", norm(String(m), dir, standIn)]),
      debug: (m) => updater._ppoLogs.push(["debug", norm(String(m), dir, standIn)]),
    };
    for (const name of ["checking-for-update", "update-available", "update-not-available", "download-progress", "update-downloaded", "update-cancelled", "error", "appimage-filename-updated"]) {
      updater.on(name, (...args) => {
        const values = args.map((a) =>
          a instanceof Error ? { error: { name: a.name, message: norm(a.message, dir, standIn), code: a.code } } : summarize(a),
        );
        updater._ppoEvents.push([name, ...values]);
      });
    }
  }

  const started = Date.now();
  const out = { name: s.name, port };
  try {
    const check = s.notify ? updater.checkForUpdatesAndNotify() : updater.checkForUpdates();
    const answer = await check;
    out.check = answer == null ? null : { isUpdateAvailable: answer.isUpdateAvailable, updateInfo: summarize(answer.updateInfo), versionInfoSame: answer.versionInfo === answer.updateInfo, hasDownload: answer.downloadPromise != null, hasToken: answer.cancellationToken != null };
    if (answer && answer.downloadPromise) {
      if (s.cancelAfterMs) {
        setTimeout(() => answer.cancellationToken.cancel(), s.cancelAfterMs);
      }
      try {
        const files = await answer.downloadPromise;
        out.download = { files: summarize(files) };
      } catch (e) {
        out.download = { error: { name: e.name, message: norm(e.message, dir, standIn), code: e.code } };
      }
    }
  } catch (e) {
    out.checkError = { name: e.name, message: norm(e.message, dir, standIn), code: e.code };
  }
  out.overThreeSeconds = Date.now() - started > 3000;
  out.requests = requests.map((r) => r.split(`127.0.0.1:${port}`).join("127.0.0.1:<port>"));
  out.events = events.splice(0);
  out.logs = logs.splice(0);
  // The files in the cache folder (names, sizes, update-info.json's bytes) and .updaterId, once a
  // cancelled download's file is closed.
  await new Promise((resolve) => setTimeout(resolve, 1000));
  out.cache = listFiles(cacheRoot);
  const infoFile = path.join(cacheRoot, "brawl-online-launcher-updater", "pending", "update-info.json");
  if (fs.existsSync(infoFile)) {
    out.updateInfoJson = fs.readFileSync(infoFile, "latin1");
  }
  out.feedText = feedText || null;
  out.payloadSha512 = sha512(payload);
  return { out, updater };
}

function listFiles(root) {
  const list = [];
  const walk = (d) => {
    if (!fs.existsSync(d)) {
      return;
    }
    for (const e of fs.readdirSync(d, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) {
        list.push([path.relative(root, p).split(path.sep).join("/") + "/", null]);
        walk(p);
      } else {
        let size;
        try {
          size = fs.statSync(p).size;
        } catch (e) {
          size = e.code;
        }
        list.push([path.relative(root, p).split(path.sep).join("/"), size]);
      }
    }
  };
  walk(root);
  return list;
}

process.on("unhandledRejection", (e) => {
  console.error(e);
  app.exit(3);
});
app.whenReady().then(async () => {
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = server.address().port;
  // A port nothing listens on.
  const closed = net.createServer();
  await new Promise((resolve) => closed.listen(0, "127.0.0.1", resolve));
  const refusedPort = closed.address().port;
  await new Promise((resolve) => closed.close(resolve));

  if (run === "checks") {
    for (const s of SCENARIOS) {
      const { out } = await runScenario({ ...s, refusedPort }, port);
      result.scenarios.push(out);
      save();
    }
    result.updaterId = fs.readFileSync(path.join(dir, "userData", ".updaterId"), "latin1");
    // An id file that is no UUID is replaced; one with a line end too.
    for (const content of ["not a uuid", result.updaterId + "\n", result.updaterId.toUpperCase()]) {
      fs.writeFileSync(path.join(dir, "userData", ".updaterId"), content);
      const { out } = await runScenario({ name: "id-file", feed: FEED("0.2.40") }, port);
      out.idFileBefore = content === result.updaterId.toUpperCase() ? "<upper>" : content === "not a uuid" ? content : "<id>\\n";
      out.idFileAfter = fs.readFileSync(path.join(dir, "userData", ".updaterId"), "latin1");
      result.scenarios.push(out);
      save();
    }
    save();
    app.exit(0);
    return;
  }

  // The install runs: download the stand-in as the installer, then install.
  process.env.BRAWL_ONLINE_UPDATE_DIR = path.join(dir, "install folder");
  const installScenario = { ...INSTALL_SCENARIO };
  if (run === "elevate") {
    installScenario.feed = `version: 0.2.41\nfiles:\n  - url: Brawl-Online-Setup-0.2.41.exe\n    sha512: {sha512}\n    size: {size}\n    isAdminRightsRequired: true\n`;
    fs.copyFileSync(standIn, path.join(resources, "elevate.exe"));
  }
  try {
    process.resourcesPath = resources;
  } catch (e) {
    result.resourcesPathNotSet = String(e);
  }
  result.resourcesPathMoved = process.resourcesPath === resources;
  const { out, updater } = await runScenario(installScenario, port);
  result.scenarios.push(out);
  const { autoUpdater } = require("electron");
  autoUpdater.on("before-quit-for-update", () => result.quitSteps.push("before-quit-for-update"));
  result.quitSteps = [];
  app.on("before-quit", () => result.quitSteps.push("before-quit"));
  app.on("will-quit", () => result.quitSteps.push("will-quit"));
  app.on("quit", (_e, code) => {
    result.quitSteps.push(`quit ${code}`);
    result.installLogs = updater._ppoLogs.splice(0);
    result.installEvents = updater._ppoEvents.splice(0);
    save();
  });
  if (run === "enoent") {
    fs.unlinkSync(updater.installerPath);
  }
  if (run === "install-on-quit") {
    result.quitSteps.push("app.quit()");
    save();
    app.quit();
  } else {
    // What app_updater.ts calls.
    updater.quitAndInstall(false, true);
    result.afterQuitAndInstall = { quitAndInstallCalled: updater.quitAndInstallCalled, logs: updater._ppoLogs.slice(0) };
    save();
  }
  // If nothing quits within 20 s, say so.
  setTimeout(() => {
    result.didNotQuit = true;
    save();
    app.exit(0);
  }, 20000);
});
