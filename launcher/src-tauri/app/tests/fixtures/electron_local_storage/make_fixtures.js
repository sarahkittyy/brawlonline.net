/* eslint-disable */
/**
 * Makes the fixtures of legacy_storage.rs: the localStorage of app://launcher (and of file://, the
 * origin of launchers before app://) as the launcher's own Electron keeps it on disk, in Chromium's
 * LevelDB, and the map the Electron page itself reads back.
 *
 *   set ELECTRON_RUN_AS_NODE=1
 *   electron.exe make_fixtures.js all <scratch folder> <fixtures folder>
 *
 * For each fixture a profile is made in the scratch folder by runs of Electron (each its own
 * process). "clean" and "crashed": the first run writes a set of keys and quits; the second opens
 * the same profile (LevelDB then turns the first run's log into a table file), overwrites, removes
 * and adds keys, records what the page reads, and either quits cleanly ("clean") or is ended after
 * Chromium has committed the changes, without a quit ("crashed": the changes are only in the log
 * file). "crashed_first": one run writes the first set and is ended without a quit (everything is
 * in the log, no table). The profile's `Local Storage/leveldb` is copied into
 * <fixtures folder>/<name>/leveldb; then one more run opens the profile again (not the copy) and
 * records what Electron reads after that ending. Both records go to
 * <fixtures folder>/<name>/expected.json, and the script fails if they differ.
 *
 * A single run is
 * `electron.exe make_fixtures.js <write1|write1crash|write2|write2crash|writefile|read> <profile> [<out.json>]`
 * ("writefile": only the file:// set, the profile of a launcher before app://, for a run of the
 * launcher by hand).
 */
const fs = require("fs");
const path = require("path");

const [mode, ...args] = process.argv.slice(2);

const APP_ORIGIN = "app://launcher";
const FILE_ORIGIN = "file://";

// Texts long enough to span log blocks (32 KiB) and table blocks (4 KiB): one Latin-1 (stored a
// byte a character), one with characters past U+00FF (stored as UTF-16, two bytes each).
function longLatin1() {
  let s = "";
  let i = 0;
  while (s.length < 70000) {
    s +=
      JSON.stringify({
        game: i,
        name: `Brawl ${i * 7919}`,
        fair: i % 3 === 0,
        é: (i * 31) % 97,
      }) + ",";
    i++;
  }
  return s.slice(0, 70001);
}
function longWide() {
  let s = "";
  let i = 0;
  while (s.length < 34000) {
    s += `日本${i}🎮ü`;
    i++;
  }
  return s;
}

const FIRST_APP = [
  ["ascii", "hello world"],
  ["latin1", "café über naïve ÿ ©"],
  ["cjk", "日本語のテキスト"],
  ["emoji", "🎮👾 Brawl 🕹️"],
  ["empty", ""],
  ["", "the empty key"],
  ["ключ", "значение"],
  ["nul", "a\u0000b"],
  [
    "json",
    JSON.stringify({
      a: [1, 2, 3],
      s: 'x"y\\z',
      n: null,
      nested: { k: "ü", e: "🎉" },
    }),
  ],
  ["SIDEBAR", JSON.stringify({ collapsed: false, width: 248 })],
  [
    "OTHER_GAMES_ORDER",
    JSON.stringify(["mario-party-4", "kirby-air-ride", "melee"]),
  ],
  ["SPECTATE_AUTO_PLAY", "true"],
  ["long", longLatin1()],
  ["longWide", longWide()],
  ["toOverwrite", "old value"],
  ["toRemove1", "gone in the second run"],
  ["toRemove2", "also gone"],
  ["readded", "first value"],
];
const FIRST_FILE = [
  ["language", "fr"],
  ["fileKey", "from the file:// page"],
  ["toOverwrite", "file old"],
];

function second(storage, origin) {
  if (origin === "app://launcher") {
    storage.setItem("toOverwrite", "new value 🎉");
    storage.removeItem("toRemove1");
    storage.removeItem("toRemove2");
    storage.setItem("added", "added in the second run");
    storage.setItem("emoji", "changed é");
    storage.removeItem("readded");
    storage.setItem("readded", "second value");
    storage.setItem("long", longLatin1().split("").reverse().join(""));
  } else {
    storage.removeItem("language");
    storage.setItem("toOverwrite", "file new");
  }
}

if (mode === "all") {
  runAll(args[0], args[1]);
} else {
  runElectron(mode, args[0], args[1]);
}

function runAll(scratch, fixtures) {
  const { spawnSync } = require("child_process");
  const run = (m, profile, out) => {
    const env = { ...process.env };
    delete env.ELECTRON_RUN_AS_NODE;
    const r = spawnSync(
      process.execPath,
      [__filename, m, profile, out].filter(Boolean),
      { env, stdio: "inherit" }
    );
    console.log(`${m} ${profile}: exit ${r.status} ${r.signal ?? ""}`);
    return r.status;
  };
  // The runs of each fixture; the last one records what the page reads, and a "crash" run ends
  // without a quit.
  for (const [name, runs] of [
    ["clean", ["write1", "write2"]],
    ["crashed", ["write1", "write2crash"]],
    ["crashed_first", ["write1crash"]],
  ]) {
    const profile = path.join(scratch, name);
    fs.rmSync(profile, { recursive: true, force: true });
    const before = path.join(scratch, `${name}-before.json`);
    runs.forEach((m, i) => {
      const last = i === runs.length - 1;
      const status = run(m, profile, last ? before : undefined);
      if (!m.endsWith("crash") && status !== 0)
        throw new Error(`${m} of ${name} failed`);
    });
    const dest = path.join(fixtures, name, "leveldb");
    fs.rmSync(dest, { recursive: true, force: true });
    fs.mkdirSync(dest, { recursive: true });
    const src = path.join(profile, "Local Storage", "leveldb");
    for (const file of fs.readdirSync(src)) {
      if (file === "LOG" || file === "LOG.old") continue;
      fs.copyFileSync(path.join(src, file), path.join(dest, file));
    }
    const after = path.join(scratch, `${name}-after.json`);
    if (run("read", profile, after) !== 0)
      throw new Error(`read of ${name} failed`);
    const a = fs.readFileSync(before, "utf8");
    const b = fs.readFileSync(after, "utf8");
    if (a !== b)
      throw new Error(
        `${name}: Electron read other values after the ending than before it`
      );
    fs.writeFileSync(path.join(fixtures, name, "expected.json"), b + "\n");
    console.log(`${name}: ${fs.readdirSync(dest).join(", ")}`);
  }
}

function runElectron(m, profile, outFile) {
  const { app, BrowserWindow, protocol } = require("electron");
  fs.mkdirSync(profile, { recursive: true });
  app.setPath("userData", profile);
  app.setPath("sessionData", profile);
  // main/app_scheme.ts's registration.
  protocol.registerSchemesAsPrivileged([
    {
      scheme: "app",
      privileges: {
        standard: true,
        secure: true,
        supportFetchAPI: true,
        codeCache: true,
      },
    },
  ]);
  const blank = path.join(profile, "storage.html");

  async function page(url) {
    const win = new BrowserWindow({
      show: false,
      webPreferences: { sandbox: true },
    });
    await win.loadURL(url);
    return win;
  }
  async function entries(win) {
    return JSON.parse(
      await win.webContents.executeJavaScript(
        "JSON.stringify(Object.entries(localStorage))"
      )
    );
  }
  async function write(win, list) {
    await win.webContents.executeJavaScript(
      `(() => { for (const [k, v] of ${JSON.stringify(
        list
      )}) localStorage.setItem(k, v); return localStorage.length; })()`
    );
  }
  async function change(win, origin) {
    await win.webContents.executeJavaScript(
      `(${second.toString()})(localStorage, ${JSON.stringify(
        origin
      )}); ${longLatin1.toString()}; 0`
    );
  }
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));

  app
    .whenReady()
    .then(async () => {
      protocol.handle(
        "app",
        () =>
          new Response("<!doctype html><title>s</title>", {
            headers: { "content-type": "text/html" },
          })
      );
      fs.writeFileSync(blank, "<!doctype html><title>s</title>");
      const appWin = await page("app://launcher/index.html");
      const fileWin = await page(
        require("url").pathToFileURL(blank).toString()
      );
      if (m === "write1" || m === "write1crash") {
        await write(appWin, FIRST_APP);
        await write(fileWin, FIRST_FILE);
      } else if (m === "writefile") {
        // A profile of a launcher before app://: only the file:// page's storage.
        await write(fileWin, FIRST_FILE);
      } else if (m === "write2" || m === "write2crash") {
        await change(appWin, APP_ORIGIN);
        await change(fileWin, FILE_ORIGIN);
      }
      if (outFile) {
        const out = {
          [APP_ORIGIN]: await entries(appWin),
          [FILE_ORIGIN]: await entries(fileWin),
        };
        for (const k of Object.keys(out))
          out[k].sort((x, y) => (x[0] < y[0] ? -1 : x[0] > y[0] ? 1 : 0));
        fs.writeFileSync(outFile, JSON.stringify(out, null, 1));
      }
      if (m.endsWith("crash")) {
        // Chromium commits localStorage a few seconds after a change; then the process ends with no quit.
        await wait(15000);
        process.kill(process.pid, "SIGKILL");
        return;
      }
      await wait(1000);
      app.quit();
    })
    .catch((err) => {
      console.error(err);
      app.exit(1);
    });
}
