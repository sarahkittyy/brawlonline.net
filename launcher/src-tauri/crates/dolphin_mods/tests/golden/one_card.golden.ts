/* eslint-disable */
// one_card.ts (no test file in the original): planCardCopies over netplay folders of card copies, releaseOwnGames
// and adoptOwnGame over games' installed.json files. Each scenario is a list of files written under a scratch root
// (`<root>` in a text: the root, escaped for JSON; `<mtime:rel>`: that file's mtimeMs after its time is set).
import { emit } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { adoptOwnGame, planCardCopies, releaseOwnGames } from "../../../../../src/dolphin/mods/one_card";

const message = (err: unknown) => (err instanceof Error ? err.message : String(err));
type Scenario = { files: [string, string][]; mtimes: [string, number][]; adopt?: { gameDir: string; launcherPath: unknown }[] };

const T = 1700000000;
const sd = "x".repeat(10);
function manifest(source: string, o: Record<string, unknown> = {}): string {
  return JSON.stringify({
    version: 1,
    source: { path: `<root>\\${source}`, size: sd.length, mtimeMs: `<mtime:${source}>` },
    plugin: { sdPath: "/pponline/plugin.bin", sha256: "ab".repeat(32) },
    files: [{ sdPath: "/Mod/pf/menu3/dnet.cmnu", sha256: "cd".repeat(32), size: 4 }],
    ...o,
  }).replace(/"<mtime:([^>]*)>"/g, "<mtime:$1>");
}
const installed = (o: Record<string, unknown>) => JSON.stringify(o, null, 2);

const scenarios: Scenario[] = [
  {
    files: [
      ["games\\A\\sd.raw", sd],
      ["games\\A\\installed.json", installed({ id: "A", complete: true })],
      ["games\\B\\installed.json", installed({ id: "B", own: { sdPath: "<root>\\mine\\b.raw", launcherPath: "<root>\\mine\\boot.elf" }, launcherName: "boot.elf", complete: true })],
      ["games\\C\\installed.json", installed({ own: { sdPath: "<root>\\mine\\c.raw" }, complete: false, launcherName: "x.dol" })],
      ["games\\D\\installed.json", "{ not json"],
      ["games\\file.txt", "x"],
      ["mine\\b.raw", sd],
      ["mine\\c.raw", sd],
      ["mine\\added.raw", sd],
      ["mine\\boot.elf", "elf"],
      ["mine\\big.raw", sd + "y"],
      ["netplay\\pponline-sd-a\\sd.raw", sd],
      ["netplay\\pponline-sd-a\\manifest.json", manifest("games\\A\\sd.raw")],
      ["netplay\\pponline-sd-b\\sd.raw", sd],
      ["netplay\\pponline-sd-c\\manifest.json", manifest("games\\A\\sd.raw", { version: 2 })],
      ["netplay\\pponline-sd-c2\\manifest.json", manifest("games\\A\\sd.raw", { version: "1" })],
      ["netplay\\pponline-sd-c3\\manifest.json", manifest("games\\A\\sd.raw", { plugin: null })],
      ["netplay\\pponline-sd-c4\\manifest.json", manifest("games\\A\\sd.raw", { source: { path: 5 } })],
      ["netplay\\pponline-sd-c5\\manifest.json", manifest("games\\A\\sd.raw", { source: "<root>\\games\\A\\sd.raw" })],
      ["netplay\\pponline-sd-d\\manifest.json", manifest("games\\Gone\\sd.raw").replace(/<mtime:[^>]*>/, "1")],
      ["netplay\\pponline-sd-e\\sd.raw", sd],
      ["netplay\\pponline-sd-e\\manifest.json", manifest("mine\\big.raw")],
      ["netplay\\pponline-sd-f\\sd.raw", sd],
      ["netplay\\pponline-sd-f\\manifest.json", manifest("games\\A\\sd.raw").replace(/<mtime:[^>]*>/, "1700000000001")],
      ["netplay\\pponline-sd-f2\\sd.raw", sd],
      ["netplay\\pponline-sd-f2\\manifest.json", manifest("games\\A\\sd.raw").replace(/"size":10/, '"size":"10"')],
      ["netplay\\pponline-sd-g\\sd.raw", sd],
      ["netplay\\pponline-sd-g\\manifest.json", manifest("games\\A\\sd.raw", { variant: "rules" })],
      ["netplay\\pponline-sd-g2\\sd.raw", sd],
      ["netplay\\pponline-sd-g2\\manifest.json", manifest("games\\A\\sd.raw", { variant: "" })],
      ["netplay\\pponline-sd-h\\manifest.json", manifest("games\\A\\sd.raw")],
      ["netplay\\pponline-sd-h2\\sd.raw", sd + "z"],
      ["netplay\\pponline-sd-h2\\manifest.json", manifest("games\\A\\sd.raw")],
      ["netplay\\pponline-sd-i\\sd.raw", sd],
      ["netplay\\pponline-sd-i\\manifest.json", manifest("mine\\b.raw", { files: null })],
      ["netplay\\pponline-sd-j\\sd.raw", sd],
      ["netplay\\pponline-sd-j\\manifest.json", manifest("mine\\c.raw", { plugin: 1, files: [{}, "s", 3, { sdPath: 1, sha256: [true] }] })],
      ["netplay\\pponline-sd-k\\sd.raw", sd],
      ["netplay\\pponline-sd-k\\manifest.json", manifest("mine\\added.raw")],
      ["netplay\\pponline-sd-l\\manifest.json", "\ufeff" + manifest("games\\A\\sd.raw")],
      ["netplay\\pponline-sd-m\\manifest.json", "0"],
      ["netplay\\pponline-sd-n\\manifest.json", "[1]"],
      ["netplay\\pponline-sd-o\\manifest.json", "null"],
      ["netplay\\pponline-sd-p\\sd.raw", sd],
      ["netplay\\pponline-sd-p\\manifest.json", manifest("games\\A\\..\\A\\sd.raw")],
      ["netplay\\pponline-sd-q\\sd.raw", sd],
      ["netplay\\pponline-sd-q\\manifest.json", manifest("games\\A\\sd.raw", { version: 1, version2: 1, __proto__x: 1 })],
      ["netplay\\pponline-sd-file", "a file"],
      ["netplay\\pponline-sdx\\manifest.json", manifest("games\\A\\sd.raw")],
      ["netplay\\pponline-sd\\manifest.json", manifest("games\\A\\sd.raw")],
    ],
    mtimes: [["games\\A\\sd.raw", T], ["mine\\b.raw", T + 1], ["mine\\c.raw", T + 2], ["mine\\added.raw", T + 3], ["mine\\big.raw", T + 4]],
    adopt: [
      { gameDir: "<root>\\games\\D", launcherPath: "<root>\\mine\\boot.elf" },
      { gameDir: "<root>\\games\\None", launcherPath: null },
    ],
  },
  // What throws.
  { files: [["src.raw", sd], ["netplay\\pponline-sd-a\\sd.raw", sd], ["netplay\\pponline-sd-a\\manifest.json", manifest("src.raw", { files: 5 })]], mtimes: [["src.raw", T]] },
  { files: [["src.raw", sd], ["netplay\\pponline-sd-a\\sd.raw", sd], ["netplay\\pponline-sd-a\\manifest.json", manifest("src.raw", { files: { a: 1 } })]], mtimes: [["src.raw", T]] },
  { files: [["src.raw", sd], ["netplay\\pponline-sd-a\\sd.raw", sd], ["netplay\\pponline-sd-a\\manifest.json", manifest("src.raw", { files: [{}, null] })]], mtimes: [["src.raw", T]] },
  {
    files: [["src.raw", sd], ["games\\G\\installed.json", installed({ own: { sdPath: 5 }, complete: true })], ["netplay\\pponline-sd-a\\sd.raw", sd], ["netplay\\pponline-sd-a\\manifest.json", manifest("src.raw")]],
    mtimes: [["src.raw", T]],
  },
  {
    files: [["src.raw", sd], ["games\\G\\installed.json", installed({ own: { sdPath: ["x"] }, complete: true })], ["netplay\\pponline-sd-a\\sd.raw", sd], ["netplay\\pponline-sd-a\\manifest.json", manifest("src.raw")]],
    mtimes: [["src.raw", T]],
  },
  // No netplay folder; releases and adoptions.
  {
    files: [
      ["games\\R1\\installed.json", installed({ id: "R1", complete: true, own: { sdPath: "C:\\cards\\r1.raw" }, size: 1.5, "10": "ten", "2": "two" })],
      ["games\\R2\\installed.json", installed({ own: { sdPath: "C:\\x" } })],
      ["games\\R3\\installed.json", installed({ complete: true })],
      ["games\\R4\\installed.json", installed({ own: 1, complete: 1 })],
      ["games\\R5\\installed.json", installed({ own: { sdPath: [1, null, 2, [3, 4]] }, complete: "yes", __proto__: { a: 1 } }).replace('"complete"', '"__proto__": {"b": 2},\n  "complete"')],
      ["games\\R6\\installed.json", "[1,2]"],
      ["games\\R7\\installed.json", installed({ own: { sdPath: 12345678901234567890 }, complete: true, n: 1e21, m: -0 })],
      ["games\\A1\\installed.json", installed({ own: { sdPath: "a" }, launcherName: "boot.dol", complete: true, after: [1] })],
      ["games\\A2\\installed.json", '"a\u00e9\u{1F600}"'],
      ["games\\A3\\installed.json", "[1,{\"own\":2}]"],
      ["games\\A4\\installed.json", "5"],
      ["games\\A5\\installed.json", installed({ own: {}, launcherName: 7 })],
      ["games\\A6\\installed.json", installed({ own: {}, launcherName: "l.elf" })],
      ["games\\A7\\installed.json", installed({ own: {}, launcherName: "l.elf" })],
      ["games\\A8\\installed.json", installed({ own: {}, launcherName: "" })],
      ["games\\A9\\installed.json", "false"],
      ["boot.dol", "dol bytes"],
    ],
    mtimes: [],
    adopt: [
      { gameDir: "<root>\\games\\A1", launcherPath: "<root>\\boot.dol" },
      { gameDir: "<root>\\games\\A2", launcherPath: null },
      { gameDir: "<root>\\games\\A3", launcherPath: "<root>\\boot.dol" },
      { gameDir: "<root>\\games\\A4", launcherPath: null },
      { gameDir: "<root>\\games\\A5", launcherPath: "<root>\\boot.dol" },
      { gameDir: "<root>\\games\\A6", launcherPath: "<root>\\missing.dol" },
      { gameDir: "<root>\\games\\A7", launcherPath: 5 },
      { gameDir: "<root>\\games\\A8", launcherPath: "<root>\\boot.dol" },
      { gameDir: "<root>\\games\\A9", launcherPath: "<root>\\boot.dol" },
    ],
  },
];

const base = fs.mkdtempSync(path.join(os.tmpdir(), "golden-one-card-"));

function listTree(dir: string, rel = ""): [string, string][] {
  const out: [string, string][] = [];
  for (const e of fs.readdirSync(path.join(dir, rel), { withFileTypes: true })) {
    const r = rel ? `${rel}\\${e.name}` : e.name;
    if (e.isDirectory()) out.push([r + "\\", ""], ...listTree(dir, r));
    else out.push([r, fs.readFileSync(path.join(dir, r), "latin1")]);
  }
  return out;
}

async function main() {
  const results: unknown[] = [];
  for (const [i, s] of scenarios.entries()) {
    const root = path.join(base, `s${i}`);
    const fill = (t: string) =>
      t
        .split("<root>")
        .join(JSON.stringify(root).slice(1, -1))
        .replace(/<mtime:([^>]*)>/g, (_, rel) => String(fs.statSync(path.join(root, rel)).mtimeMs));
    const mask = (t: string) => t.split(JSON.stringify(root).slice(1, -1)).join("<root>").split(root).join("<root>");
    const later = s.files.filter(([, t]) => t.includes("<mtime:"));
    for (const [rel, text] of s.files.filter(([, t]) => !t.includes("<mtime:"))) {
      fs.mkdirSync(path.dirname(path.join(root, rel)), { recursive: true });
      fs.writeFileSync(path.join(root, rel), text.split("<root>").join(JSON.stringify(root).slice(1, -1)));
    }
    for (const [rel, t] of s.mtimes) fs.utimesSync(path.join(root, rel), t, t);
    for (const [rel, text] of later) {
      fs.mkdirSync(path.dirname(path.join(root, rel)), { recursive: true });
      fs.writeFileSync(path.join(root, rel), fill(text));
    }
    let plan: unknown;
    let owns: { gameDir: string; launcherPath: string | null }[] = [];
    try {
      const copies = await planCardCopies(path.join(root, "netplay"), path.join(root, "games"));
      plan = JSON.parse(mask(JSON.stringify(copies)));
      owns = copies.flatMap((c) => (c.takes?.own ? [c.takes.own] : []));
    } catch (err) {
      plan = { error: mask(message(err)), code: (err as any)?.code ?? null };
    }
    const logs: string[] = [];
    const steps: unknown[] = [];
    const adopts = [...owns, ...(s.adopt ?? []).map((a) => ({ gameDir: typeof a.gameDir === "string" ? fill(a.gameDir) : a.gameDir, launcherPath: typeof a.launcherPath === "string" ? fill(a.launcherPath) : a.launcherPath }))];
    for (const own of adopts) {
      try {
        await adoptOwnGame(own as any, (m) => logs.push(mask(m)));
        steps.push({ adopt: mask(own.gameDir), ok: true });
      } catch (err) {
        steps.push({ adopt: mask(own.gameDir), error: mask(message(err)), code: (err as any)?.code ?? null });
      }
    }
    try {
      await releaseOwnGames(path.join(root, "games"), (m) => logs.push(mask(m)));
      steps.push({ release: true });
    } catch (err) {
      steps.push({ release: mask(message(err)) });
    }
    results.push({ scenario: s, plan, adopted: adopts.map((a) => ({ gameDir: mask(a.gameDir), launcherPath: typeof a.launcherPath === "string" ? mask(a.launcherPath) : a.launcherPath })), steps, logs, tree: listTree(root).map(([r, t]) => [r, mask(t)]) });
  }
  const missing = await planCardCopies(path.join(base, "none"), path.join(base, "none"));
  fs.rmSync(base, { recursive: true, force: true });
  emit({ results, missing });
}

main();
