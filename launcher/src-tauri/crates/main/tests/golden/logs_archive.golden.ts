/**
 * Reference answers of main/logs_archive.ts for tests/logs_archive.rs: Dolphin.ini without its
 * analytics ID, the files of seeded folders that go into a zip, and whole zips as yazl writes them
 * with the clock stopped.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/main/tests/golden/logs_archive.golden.ts > src-tauri/crates/main/tests/golden/logs_archive.json
 */
import fs from "fs";
import os from "os";
import path from "path";

import type { ArchiveFile } from "../../../../../src/main/logs_archive";
import {
  dolphinUserFiles,
  emissaryFiles,
  folderFiles,
  logsArchiveBuffer,
  macCrashReports,
  redactDolphinIni,
  writeLogsArchive,
} from "../../../../../src/main/logs_archive";

// A fixed sequence of numbers (mulberry32).
function random(seed: number) {
  let a = seed;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** The moment every `new Date()` gives while the zips are made (an odd second, with milliseconds). */
const NOW = 1765432101234;
const RealDate = Date;
function stopClock() {
  class StoppedDate extends RealDate {
    constructor(...args: unknown[]) {
      if (args.length === 0) {
        super(NOW);
      } else {
        super(...(args as [number]));
      }
    }
    static now() {
      return NOW;
    }
  }
  (globalThis as { Date: unknown }).Date = StoppedDate;
}

function redactCases() {
  const rand = random(3);
  const pieces = [
    "[Analytics]",
    "[Core]",
    " [Analytics] ; x",
    "[Analytics",
    "[]",
    "[Analytics]]",
    "\t[ Analytics ]",
    "ID = be3ed531",
    "ID=1",
    "  ID\t = 2",
    "id = 3",
    "IDX = 4",
    "ID",
    "ID : 5",
    "Enabled = False",
    "x[Analytics]",
    "\u00a0ID\u3000= 6",
    "",
    "ID = 7 [Core]",
    "[NetPlay] ID = 8",
    "\rID = 9",
    "a\r[Analytics]",
  ];
  const ends = ["\n", "\n", "\r\n", "\r\n", "\r", "\n\n", "\r\r\n", ""];
  const texts = [
    "[Core]\r\nID = keep\r\n[Analytics]\r\nEnabled = False\r\nID = be3ed531\r\n[NetPlay]\r\nID = keep\r\n",
    "",
    "\n",
    "[Analytics]\nID = abc",
    "\ufeff[Analytics]\nID = abc\n",
  ];
  for (let i = 0; i < 300; i++) {
    let text = "";
    const n = Math.floor(rand() * 9);
    for (let k = 0; k < n; k++) {
      text += pieces[Math.floor(rand() * pieces.length)] + ends[Math.floor(rand() * ends.length)];
    }
    texts.push(text);
  }
  return texts.map((text) => [text, redactDolphinIni(text)]);
}

type TreeFile = { rel: string; text: string; mtime: number };
type TreeDir = { rel: string; mtime: number };

async function build(dir: string, files: TreeFile[], dirs: TreeDir[]) {
  for (const file of files) {
    const full = path.join(dir, file.rel);
    await fs.promises.mkdir(path.dirname(full), { recursive: true });
    await fs.promises.writeFile(full, file.text);
    await fs.promises.utimes(full, file.mtime, file.mtime);
  }
  for (const d of dirs) {
    await fs.promises.mkdir(path.join(dir, d.rel), { recursive: true });
  }
  // Last: making a file changes its folder's time.
  for (const d of dirs) {
    await fs.promises.utimes(path.join(dir, d.rel), d.mtime, d.mtime);
  }
}

const shown = (dir: string, files: ArchiveFile[]) =>
  files.map((f) =>
    "text" in f.source
      ? { name: f.name, text: f.source.text }
      : { name: f.name, path: f.source.path.replace(dir, "%DIR%").replace(/\\/g, "/") },
  );

async function worlds(root: string) {
  const rand = random(17);
  const pick = <T>(list: T[]) => list[Math.floor(rand() * list.length)];
  const out = [];
  const day = 24 * 60 * 60;
  const nowSeconds = 2_000_000_000;
  for (let w = 0; w < 24; w++) {
    const dir = path.join(root, `world${w}`);
    const files: TreeFile[] = [];
    const dirs: TreeDir[] = [];
    const logNames = [
      "dolphin.log",
      "dolphin.prev.log",
      "recomp-12.dmp",
      "recomp-7.dmp",
      "recomp-.dmp",
      "recomp-1a.dmp",
      "xrecomp-3.dmp",
      "recomp-5.dmp.txt",
      "Recomp-9.dmp",
      "ünï.log",
      "a b.txt",
    ];
    for (const name of logNames) {
      if (rand() < 0.6) {
        files.push({
          rel: `User/Logs/${name}`,
          text: "x".repeat(Math.floor(rand() * 40)),
          mtime: 1_700_000_000 + Math.floor(rand() * 5),
        });
      }
    }
    if (rand() < 0.5) {
      dirs.push({ rel: "User/Logs/sub", mtime: 1_700_000_000 });
      files.push({ rel: "User/Logs/sub/inner.log", text: "inner", mtime: 1_700_000_000 });
    }
    for (const name of [
      "Dolphin.ini",
      "GFX.ini",
      "Logger.ini",
      "GCPadNew.ini",
      "Qt.ini",
      "RetroAchievements.ini",
      "WiimoteNew.ini",
    ]) {
      if (rand() < 0.6) {
        files.push({
          rel: `User/Config/${name}`,
          text: pick([
            "[Analytics]\nID = abc\n[Core]\nID = 1\n",
            "[Settings]\r\nx = 1\r\n",
            "",
            "\ufeff[Analytics]\r\nID = q\r\n",
            "caf\u00e9 \ud83d\ude00",
          ]),
          mtime: 1_700_000_100,
        });
      }
    }
    if (rand() < 0.2) {
      // A config file's name taken by a folder: it cannot be read.
      dirs.push({ rel: "User/Config/Logger.ini.d", mtime: 1_700_000_000 });
    }
    const runs = Math.floor(rand() * 6);
    for (let i = 0; i < runs; i++) {
      const run = `brawl_${i}_pid${100 + i}`;
      const n = Math.floor(rand() * 3);
      for (let k = 0; k < n; k++) {
        files.push({
          rel: `emissary/UserData/Logs/${run}/${pick(["console.log", "crash.txt", "state.bin"])}`,
          text: `run ${i}`,
          mtime: 1_700_000_000 + k,
        });
      }
      // Some runs at the same moment: they keep the folder's own order.
      dirs.push({ rel: `emissary/UserData/Logs/${run}`, mtime: 1_700_001_000 + Math.floor(rand() * 4) });
    }
    if (rand() < 0.5) {
      files.push({ rel: "emissary/UserData/Logs/loose.log", text: "not a run", mtime: 1_700_009_000 });
    }
    if (rand() < 0.7) {
      files.push({ rel: "emissary/UserData/Config.toml", text: "[audio]\nmuted = true\n", mtime: 1_700_000_000 });
    }
    const dumps = Math.floor(rand() * 6);
    for (let i = 0; i < dumps; i++) {
      files.push({
        rel: `User/Logs/recomp-${1000 + i}.dmp`,
        text: "d".repeat(pick([0, 1, 19, 20, 21, 50])),
        mtime: 1_700_002_000 + Math.floor(rand() * 4),
      });
    }
    const reports = [
      "Dolphin-2026-11-26-203505.ips",
      "Dolphin_2026.ips",
      "Dolphin 3.ips",
      "Dolphin.ips",
      "Dolphin-.ips",
      "dolphin-tool-2026-11-24-101010.ips",
      "Brawl Online Helper (Renderer)-2026-11-23-101010.ips",
      "Brawl Online-1.ips",
      "Safari-2026-11-26-101010.ips",
      "DolphinFoo.txt",
      "Dolphin-x.ips.bak",
      "dolphin-2.ips",
      "xDolphin-2.ips",
      "Dolphin-é.ips",
    ];
    for (const name of reports) {
      if (rand() < 0.6) {
        const age = pick([0, 1, 2, 3, 13, 14, 14.00001, 15, 20]);
        files.push({ rel: `DiagnosticReports/${name}`, text: name, mtime: nowSeconds - age * day });
      }
    }
    await build(dir, files, dirs);
    const user = path.join(dir, "User");
    const userData = path.join(dir, "emissary", "UserData");
    const calls = [
      {
        fn: "folderFiles",
        args: ["User/Logs", "logs"],
        result: shown(dir, await folderFiles(path.join(user, "Logs"), "logs")),
      },
      {
        fn: "folderFiles",
        args: ["missing", "x"],
        result: shown(dir, await folderFiles(path.join(dir, "missing"), "x")),
      },
      {
        fn: "dolphinUserFiles",
        args: ["User", "netplay-dolphin"],
        result: shown(dir, await dolphinUserFiles(user, "netplay-dolphin")),
      },
      {
        fn: "emissaryFiles",
        args: ["emissary/UserData", "User", "emissary-recomp", 20],
        result: shown(dir, await emissaryFiles(userData, user, "emissary-recomp", 20)),
      },
      {
        fn: "emissaryFiles",
        args: ["User", "emissary/UserData", "e", 0],
        result: shown(dir, await emissaryFiles(user, userData, "e", 0)),
      },
      {
        fn: "macCrashReports",
        args: ["DiagnosticReports", "crash-reports", nowSeconds * 1000],
        result: shown(
          dir,
          await macCrashReports(path.join(dir, "DiagnosticReports"), "crash-reports", nowSeconds * 1000),
        ),
      },
    ];
    out.push({ files, dirs, calls });
  }
  return out;
}

async function zips(root: string) {
  const rand = random(29);
  const dir = path.join(root, "zips");
  const noise = (n: number) => {
    let s = "";
    for (let i = 0; i < n; i++) {
      s += String.fromCharCode(33 + Math.floor(rand() * 90));
    }
    return s;
  };
  const logLines = (n: number) => {
    let s = "";
    for (let i = 0; i < n; i++) {
      s += `12:${String(i % 60).padStart(2, "0")}:01.${i} Core/Boot.cpp:${Math.floor(
        rand() * 900,
      )} I[BOOT]: line ${i}\n`;
    }
    return s;
  };
  const files: TreeFile[] = [
    { rel: "small.log", text: "old old old\nnew lines\n", mtime: 1_700_000_001 },
    { rel: "empty.log", text: "", mtime: 1_700_000_003.5 },
    { rel: "lines.log", text: logLines(4000), mtime: 1_750_000_000.75 },
    { rel: "noise.bin", text: noise(150_000), mtime: 1_765_000_059 },
    { rel: "old.log", text: "from before 1980", mtime: 1_000_000 },
    // (Past 2038, where the zip's 32-bit time stops. Node on Windows cannot set a time past 2106.)
    { rel: "far.log", text: "from after 2038", mtime: 4_200_000_000 },
    { rel: "ünï/cödé 😀.log", text: "caf\u00e9 \ud83d\ude00\n", mtime: 1_700_000_058 },
  ];
  await build(dir, files, [{ rel: "folder", mtime: 1_700_000_000 }]);
  const at = (rel: string) => ({ path: path.join(dir, rel) });
  const sets: { max: number; files: ArchiveFile[] }[] = [
    { max: 50 * 1024 * 1024, files: [] },
    {
      max: 10,
      files: [
        { name: "system.txt", source: { text: "Launcher: 1.0\n" } },
        { name: "big.log", source: at("small.log") },
      ],
    },
    {
      max: 10,
      files: [
        { name: "big.log", source: at("small.log") },
        { name: "empty.log", source: at("empty.log") },
        { name: "gone.log", source: at("gone.log") },
        { name: "folder.log", source: at("folder") },
      ],
    },
    {
      max: 8 * 1024 * 1024,
      files: [
        { name: "system.txt", source: { text: "Created: now\nLauncher: 0.2.44\nGPU: caf\u00e9 \ud83d\ude00\n" } },
        { name: "empty.txt", source: { text: "" } },
        { name: "launcher/lines.log", source: at("lines.log") },
        { name: "netplay-dolphin\\Logs\\noise.bin", source: at("noise.bin") },
        { name: "old/old.log", source: at("old.log") },
        { name: "far/far.log", source: at("far.log") },
        { name: "ünï/cödé 😀.log", source: at("ünï/cödé 😀.log") },
        { name: "netplay-dolphin/Config/Dolphin.ini", source: { text: logLines(300) } },
        { name: "a/empty.log", source: at("empty.log") },
      ],
    },
    {
      max: 70_000,
      files: [
        { name: "noise-end.bin", source: at("noise.bin") },
        { name: "lines-end.log", source: at("lines.log") },
      ],
    },
    { max: 1, files: [{ name: "one.log", source: at("small.log") }] },
  ];
  const bad: ArchiveFile[][] = [
    [{ name: "", source: { text: "x" } }],
    [{ name: "/abs.txt", source: { text: "x" } }],
    [{ name: "C:\\abs.txt", source: at("small.log") }],
    [{ name: "a/../b.txt", source: { text: "x" } }],
    [{ name: "a/", source: at("small.log") }],
    [{ name: "..", source: at("gone.log") }],
  ];
  const times = [NOW, ...files.map((f) => Math.trunc(f.mtime * 1000 + 0.5))];
  const local = times.map((ms) => {
    const d = new RealDate(ms);
    return [ms, [d.getFullYear(), d.getMonth() + 1, d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds()]];
  });
  stopClock();
  const out = [];
  for (const set of sets) {
    const zip = Buffer.from(await logsArchiveBuffer(set.files, set.max));
    const dest = path.join(dir, "out.zip");
    await writeLogsArchive(dest, set.files, set.max);
    const written = await fs.promises.readFile(dest);
    out.push({
      max: set.max,
      files: shown(dir, set.files),
      zip: zip.toString("base64"),
      sameOnDisk: written.equals(zip),
      partialLeft: fs.existsSync(dest + ".partial"),
    });
    await fs.promises.rm(dest);
  }
  const errors = [];
  for (const list of bad) {
    const dest = path.join(dir, "bad.zip");
    const message = await writeLogsArchive(dest, list, 100).then(
      () => null,
      (err: Error) => err.message,
    );
    errors.push({ files: shown(dir, list), message, left: fs.readdirSync(dir).filter((n) => n.startsWith("bad")) });
  }
  (globalThis as { Date: unknown }).Date = RealDate;
  return { now: NOW, files, local, sets: out, errors };
}

async function main() {
  const root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "logs-archive-golden-"));
  try {
    const result = { redact: redactCases(), worlds: await worlds(root), zips: await zips(root) };
    process.stdout.write(JSON.stringify(result, null, 1));
  } finally {
    await fs.promises.rm(root, { recursive: true, force: true });
  }
}

void main();
