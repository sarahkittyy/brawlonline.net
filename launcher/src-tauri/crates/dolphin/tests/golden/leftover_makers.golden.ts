/* eslint-disable no-console, no-await-in-loop */
/**
 * leftover_makers.ts run by itself: parsePs on the test's input, edge cases and random lines from a fixed seed;
 * leftoverMakers on Windows' paths (path.resolve and path.sep are the system's: made on Windows); deleteOversizedLogs
 * on a tree in the scratch folder (its path is `<root>` in the lines), with the files that are left.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin/tests/golden/leftover_makers.golden.ts > src-tauri/crates/dolphin/tests/golden/leftover_makers.json
 */
import fs from "fs";
import path from "path";

import { deleteOversizedLogs, leftoverMakers, parsePs } from "../../../../../src/dolphin/leftover_makers";

const SCRATCH = process.env.PPO_DOLPHIN_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\makers";

// A fixed-seed generator (mulberry32).
let seed = 0x5eed1e57;
const random = () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = seed;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const pick = <T>(list: T[]): T => list[Math.floor(random() * list.length)];

const psInputs = [
  "  123 /Applications/x y/Emissary --flag\n4 /bin/zsh\n\n",
  "",
  "\n",
  "123",
  "123 ",
  "123  ",
  " 123 a",
  "123\ta b",
  "123\u00a0a",
  "123\u3000a",
  "\ufeff123 a",
  "\u2028 5 x",
  "5 \u2028 x",
  "5 x\u2028y",
  "5 x\u2029",
  "5 x\r",
  "5 x\r\n6 y\r\n",
  "5\r x",
  "007 zero",
  "99999999999999999999 big",
  "12345678901234567890123 bigger",
  "-1 negative",
  "1.5 fraction",
  "a1 letter",
  "1a letter after",
  "\u0661\u0662 arabic digits",
  "\uff11 fullwidth",
  "12 caf\u00e9 \ud83d\ude00",
  "  PID COMMAND",
  "1 \t \v \f x",
  "1 /x/snapshot-maker/program/WiiCompiled \u0000arg",
];
const alphabet = [
  " ",
  " ",
  " ",
  "\t",
  "\r",
  "\n",
  "\u000b",
  "\u000c",
  "\u00a0",
  "\u2028",
  "\u2029",
  "\u3000",
  "\ufeff",
  "\u0085",
  "0",
  "1",
  "2",
  "7",
  "9",
  "9",
  "a",
  "/",
  "-",
  "\u00e9",
  "\ud83d\ude00",
];
for (let i = 0; i < 300; i++) {
  const length = Math.floor(random() * 24);
  let text = "";
  for (let j = 0; j < length; j++) {
    text += pick(alphabet);
  }
  psInputs.push(text);
}

const base = "C:\\Users\\p\\AppData\\Roaming\\Brawl Online\\netplay";
const dolphinMaker = `${base}\\snapshot-maker`;
const emissaryMaker = `${base}\\emissary-recomp\\snapshot-maker`;
const commands = [
  `${emissaryMaker}\\program\\WiiCompiled.exe `,
  `"C:\\Program Files\\Dolphin\\Dolphin.exe" -u ${dolphinMaker}\\User -b`,
  `${base}\\emissary-recomp\\program\\WiiCompiled.exe `,
  `C:\\Dolphin\\Dolphin.exe -u ${base}\\User`,
  `C:\\cat.exe ${dolphinMaker}-old\\x`,
  `C:\\vim.exe ${emissaryMaker}\\UserData\\Config.toml`,
  `C:\\x.exe ${dolphinMaker}`,
  `C:\\x.exe ${dolphinMaker}/User`,
  `C:\\x.exe ${dolphinMaker.toLowerCase()}\\User`,
  `C:\\x.exe c:\\users\\p\\AppData\\Roaming\\Brawl Online\\netplay\\snapshot-maker\\User`,
  `\\\\server\\share\\maker\\x.exe`,
  `C:\\x.exe D:\\games\\snapshot-maker\\a`,
  "",
];
const processes = commands.map((command, i) => ({ pid: 100 + i, command }));
const folderSets: { name: string; folders: string[] }[] = [
  { name: "both makers", folders: [dolphinMaker, emissaryMaker] },
  { name: "only Dolphin's", folders: [dolphinMaker] },
  { name: "none", folders: [] },
  { name: "a trailing separator", folders: [`${dolphinMaker}\\`] },
  { name: "forward slashes", folders: [dolphinMaker.replace(/\\/g, "/")] },
  { name: "dot-dot", folders: [`${base}\\emissary-recomp\\..\\snapshot-maker`] },
  { name: "a lower-case drive", folders: [`c:${dolphinMaker.slice(2)}`] },
  { name: "doubled separators", folders: [`${base}\\\\snapshot-maker`] },
  { name: "a drive's root", folders: ["C:\\"] },
  { name: "a share", folders: ["\\\\server\\share\\maker"] },
  { name: "a share's root", folders: ["\\\\server\\share"] },
  { name: "another drive", folders: ["D:\\games\\snapshot-maker"] },
  { name: "dot", folders: [`${dolphinMaker}\\.`] },
];
const leftover = [];
for (const { name, folders } of folderSets) {
  for (const self of [99, 100, 101]) {
    leftover.push({
      name: `${name}, self ${self}`,
      processes,
      folders,
      self,
      found: leftoverMakers(processes, folders, self).map((p) => p.pid),
    });
  }
}

async function logs() {
  fs.mkdirSync(SCRATCH, { recursive: true });
  const root = fs.mkdtempSync(path.join(SCRATCH, "logs-"));
  const now = Date.now();
  const files = [
    { rel: "maker/Logs/brawl_1_pid2/console.log", size: 2000, age: 0 },
    { rel: "maker/Logs/brawl_1_pid2/at-limit.log", size: 1000, age: 600000 },
    { rel: "maker/Logs/brawl_1_pid2/over.log", size: 1001, age: 600000 },
    { rel: "maker/Logs/brawl_1_pid2/sub/deeper.log", size: 9000, age: 600000 },
    { rel: "maker/Logs/brawl_3_pid4/console.log", size: 150000000, age: 0 },
    { rel: "maker/Logs/brawl_3_pid4/empty.log", size: 0, age: 0 },
    { rel: "maker/Logs/flat.log", size: 4000, age: 0 },
    { rel: "own/Logs/brawl_5_pid6/console.log", size: 5000, age: 61000 },
    { rel: "own/Logs/brawl_7_pid8/console.log", size: 5000, age: 59000 },
    { rel: "own/Logs/brawl_7_pid8/a.log", size: 6000, age: 600000 },
    { rel: "own/Logs/old.log", size: 3000, age: 600000 },
    { rel: "own/Logs/new.log", size: 3000, age: 1000 },
    { rel: "other/Logs/x.log", size: 3000, age: 600000 },
  ];
  for (const f of files) {
    const p = path.join(root, f.rel);
    fs.mkdirSync(path.dirname(p), { recursive: true });
    fs.writeFileSync(p, "");
    fs.truncateSync(p, f.size);
    const at = (now - f.age) / 1000;
    fs.utimesSync(p, at, at);
  }
  const roots = [
    { folder: "maker/Logs", own: false },
    { folder: "own/Logs", own: true },
    { folder: "missing/Logs", own: true },
    { folder: "maker/Logs/flat.log", own: false },
  ];
  const lines: string[] = [];
  const limit = 1000;
  const freed = await deleteOversizedLogs(
    roots.map((r) => ({ folder: path.join(root, r.folder), own: r.own })),
    (m) => lines.push(m.split(root).join("<root>")),
    limit,
    now,
  );
  const left = files.map((f) => ({ rel: f.rel, there: fs.existsSync(path.join(root, f.rel)) }));
  fs.rmSync(root, { recursive: true, force: true });
  return { now, limit, files, roots, freed, lines, left };
}

void (async () => {
  const out = {
    parsePs: psInputs.map((input) => ({ input, output: parsePs(input) })),
    leftoverMakers: leftover,
    deleteOversizedLogs: await logs(),
  };
  console.log(JSON.stringify(out, null, 1));
})();
