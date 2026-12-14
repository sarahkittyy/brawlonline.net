// Golden file for brawl_save.ts: ensureBrawlSave from good, damaged and missing saves and
// templates, with every option, the clock fixed (the backup folders are named by it); each step
// keeps the answer, the log lines and every file left under the case's folder by SHA-256. Then the
// pure functions over many inputs.
//
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_install/tests/golden/brawl_save.golden.ts <scratch> > brawl_save.json
//
// Paths under the scratch folder are written as <root>.

/* eslint-disable @typescript-eslint/no-var-requires */
import { createHash } from "crypto";
import fs from "fs";
import path from "path";

const FIXED_MS = Date.UTC(2026, 9, 1, 12, 34, 56, 789);
const RealDate = Date;
class FixedDate extends RealDate {
  constructor(...args: unknown[]) {
    if (args.length === 0) {
      super(FIXED_MS);
    } else {
      super(...(args as [number]));
    }
  }
  static now() {
    return FIXED_MS;
  }
}
(globalThis as unknown as { Date: DateConstructor }).Date = FixedDate as unknown as DateConstructor;

const save = require("../../../../../src/dolphin/install/brawl_save");
/* eslint-enable @typescript-eslint/no-var-requires */

const scratch = path.resolve(process.argv[2]);
fs.rmSync(scratch, { recursive: true, force: true });
fs.mkdirSync(scratch, { recursive: true });

const masked = (text: string) => text.split(scratch).join("<root>");
const maskedValue = (v: unknown): unknown =>
  typeof v === "string"
    ? masked(v)
    : Array.isArray(v)
    ? v.map(maskedValue)
    : v && typeof v === "object"
    ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, maskedValue(x)]))
    : v ?? null;
const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");

/** Bytes that differ by seed (a small LCG). */
function bytes(n: number, seed: number): Buffer {
  const b = Buffer.alloc(n);
  let s = seed >>> 0;
  for (let i = 0; i < n; i++) {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    b[i] = s >>> 24;
  }
  return b;
}

function tree(dir: string): unknown[] | null {
  if (!fs.existsSync(dir)) {
    return null;
  }
  const out: unknown[] = [];
  const walk = (where: string, rel: string) => {
    for (const name of fs.readdirSync(where).sort()) {
      const p = path.join(where, name);
      const r = rel ? `${rel}/${name}` : name;
      if (fs.statSync(p).isDirectory()) {
        out.push({ path: r, kind: "dir" });
        walk(p, r);
      } else {
        const data = fs.readFileSync(p);
        out.push({ path: r, kind: "file", size: data.length, sha256: sha256(data) });
      }
    }
  };
  walk(dir, "");
  return out;
}

function writeFiles(dir: string, files: Record<string, Buffer>) {
  fs.mkdirSync(dir, { recursive: true });
  for (const [name, data] of Object.entries(files)) {
    fs.writeFileSync(path.join(dir, name), data);
  }
}

/** An autosv file: random bytes, the unlock ranges all set (`unlocked`) or all clear. */
function autosv(seed: number, unlocked: boolean, size = 0x2000): Buffer {
  const b = bytes(size, seed);
  for (const [from, to] of save.SAVE_UNLOCK_BYTES) {
    for (let i = from; i < to && i < size; i++) {
      b[i] = unlocked ? b[i] | 0x5a : b[i] & 0xa5;
    }
  }
  return b;
}

const goodSave = (seed: number, unlocked = true): Record<string, Buffer> => ({
  "banner.bin": bytes(save.BRAWL_BANNER_SIZE, seed),
  "autosv0.bin": autosv(seed + 1, unlocked),
  "autosv1.bin": autosv(seed + 2, unlocked),
  "filelist.dat": bytes(64, seed + 3),
});

const steps: unknown[] = [];

async function main() {
  // Templates, laid out like NAND roots.
  const t = (name: string) => path.join(scratch, "templates", name);
  writeFiles(save.brawlSaveDir(t("good")), goodSave(100));
  writeFiles(save.brawlSaveDir(t("big-banner")), { ...goodSave(200), "banner.bin": bytes(61600, 201) });
  fs.mkdirSync(save.brawlSaveDir(t("empty")), { recursive: true });
  writeFiles(save.brawlSaveDir(t("no-banner")), { "autosv0.bin": autosv(300, true), "Ünïcödé.dat": bytes(10, 301) });
  writeFiles(save.brawlSaveDir(t("half")), { ...goodSave(400), "autosv1.bin": autosv(401, true, 0x250) });
  steps.push({ name: "templates", tree: tree(path.join(scratch, "templates")) });

  const starts: Record<string, Record<string, Buffer> | "folder" | null> = {
    none: null,
    "empty folder": "folder",
    good: goodSave(1),
    "good, no unlocks": goodSave(2, false),
    "good, short autosv": { ...goodSave(3), "autosv0.bin": autosv(4, true, 0x30) },
    "good, no autosv1": (() => {
      const s = goodSave(5);
      delete s["autosv1.bin"];
      return s;
    })(),
    "banner too big": { ...goodSave(6), "banner.bin": bytes(61600, 7) },
    "BANNER.BIN": (() => {
      const s = goodSave(8);
      s["BANNER.BIN"] = s["banner.bin"];
      delete s["banner.bin"];
      return s;
    })(),
    "no banner": { "filelist.dat": bytes(64, 9), "wc24pubk.mod": bytes(32, 10), "zz last.bin": bytes(5, 11) },
  };
  const templateSets: Record<string, string[]> = {
    good: [t("good")],
    "missing, empty, then good": [t("missing"), t("empty"), t("good")],
    "big banner, then no banner": [t("big-banner"), t("no-banner")],
    half: [t("half")],
    none: [],
  };
  const optionSets: Record<string, Record<string, unknown>> = {
    default: {},
    brokenOnly: { brokenOnly: true },
    withUnlocks: { withUnlocks: true },
  };
  let n = 0;
  for (const [startName, start] of Object.entries(starts)) {
    for (const [setName, roots] of Object.entries(templateSets)) {
      for (const [optName, opts] of Object.entries(optionSets)) {
        const caseDir = path.join(scratch, "cases", String(n++));
        const nandRoot = path.join(caseDir, "Wii");
        if (start === "folder") {
          fs.mkdirSync(save.brawlSaveDir(nandRoot), { recursive: true });
        } else if (start) {
          writeFiles(save.brawlSaveDir(nandRoot), start);
        }
        const logs: string[] = [];
        const s: Record<string, unknown> = { name: `${startName} / ${setName} / ${optName}` };
        try {
          s.result = maskedValue(
            await save.ensureBrawlSave({ nandRoot, templateRoots: roots, log: (m: string) => logs.push(m), ...opts }),
          );
        } catch (err) {
          s.error = masked(String((err as Error).message));
        }
        s.logs = logs.map(masked);
        s.tree = tree(caseDir);
        steps.push(s);
      }
    }
  }

  // A backup folder of that time already there, and one given.
  const caseDir = path.join(scratch, "cases", "backups");
  const nandRoot = path.join(caseDir, "Wii");
  const stamp = new Date().toISOString().replace(/[:.]/g, "-");
  for (const [name, backupRoot] of [
    ["taken backup names", undefined],
    ["a backup folder given", path.join(caseDir, "elsewhere", "Bäckups")],
  ] as [string, string | undefined][]) {
    writeFiles(save.brawlSaveDir(nandRoot), goodSave(50, false));
    fs.mkdirSync(path.join(caseDir, "SaveBackups", "RSBE", stamp), { recursive: true });
    fs.mkdirSync(path.join(caseDir, "SaveBackups", "RSBE", `${stamp}-1`), { recursive: true });
    const logs: string[] = [];
    const result = await save.ensureBrawlSave({
      nandRoot,
      templateRoots: [t("good")],
      withUnlocks: true,
      backupRoot,
      log: (m: string) => logs.push(m),
    });
    steps.push({ name, result: maskedValue(result), logs: logs.map(masked), tree: tree(caseDir) });
  }

  // The pure functions.
  const pairs: [string, Buffer, Buffer][] = [];
  for (let i = 0; i < 40; i++) {
    const size = [0, 8, 0x40, 0x244, 0x260, 0x278, 0x300][i % 7];
    const template = autosv(500 + i, i % 3 !== 0, Math.max(size, 1)).subarray(0, size);
    let s = Buffer.from(template);
    if (i % 4 === 1) {
      s = autosv(600 + i, true, 0x300);
    } else if (i % 4 === 2 && s.length > 0x30) {
      s[0x30 + (i % 8)] &= 0xfe;
    } else if (i % 4 === 3) {
      s = s.subarray(0, Math.floor(s.length / 2));
    }
    pairs.push([`pair ${i}`, s, template]);
  }
  steps.push({
    name: "lacksUnlocksOf",
    cases: pairs.map(([name, s, tpl]) => ({
      name,
      save: s.toString("base64"),
      template: tpl.toString("base64"),
      lacks: save.lacksUnlocksOf(s, tpl),
    })),
  });
  const lists = [
    [],
    [{ name: "banner.bin", size: save.BRAWL_BANNER_SIZE }],
    [{ name: "Banner.Bin", size: save.BRAWL_BANNER_SIZE }],
    [{ name: "banner.bin", size: 61600 }],
    [{ name: "banner.bin", size: -1 }],
    [
      { name: "x", size: 1 },
      { name: "BANNER.BIN", size: save.BRAWL_BANNER_SIZE },
    ],
    [
      { name: "banner.bin", size: 5 },
      { name: "banner.bin", size: save.BRAWL_BANNER_SIZE },
    ],
    [{ name: "banner.bin.bak", size: save.BRAWL_BANNER_SIZE }],
  ];
  steps.push({
    name: "isUsableBrawlSave",
    cases: lists.map((files) => ({ files, usable: save.isUsableBrawlSave(files) })),
  });
  const users = ["C:\\Users\\Ünï\\User", "D:\\game\\User", "\\\\server\\share\\User"];
  const configured = [
    undefined,
    "",
    "   ",
    "D:\\NAND",
    " D:\\NAND ",
    "nand",
    "..\\Wii2",
    "/abs",
    "Wïï Rööt",
    "\tE:\\x\t",
  ];
  steps.push({
    name: "nandRootFor",
    cases: users.flatMap((u) =>
      configured.map((c) => ({ user: u, configured: c ?? null, root: masked(save.nandRootFor(u, c)) })),
    ),
  });
  steps.push({
    name: "brawlSaveDir",
    cases: users.map((u) => ({ root: u, dir: save.brawlSaveDir(u) })),
  });
  process.stdout.write(JSON.stringify({ clock: FIXED_MS, steps }, null, 1) + "\n");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
