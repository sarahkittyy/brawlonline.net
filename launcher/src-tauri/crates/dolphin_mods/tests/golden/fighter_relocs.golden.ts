/* eslint-disable */
// fighter_relocs.ts (main's 7518f791f): movesets of random events, arguments and relocation tables (whole, cut
// short, their headers patched) to isMovesetHead, strayCollisionRelocs and withoutRelocs (its own entries, and lists
// of any entries); and fighterRelocFix over FAT32 cards (folder spellings, costume, motion and other files, files
// that are no moveset, short and empty files, a fragmented one), a missing card and one that is not FAT.
//
//   cd launcher && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_mods/tests/golden/fighter_relocs.golden.ts > src-tauri/crates/dolphin_mods/tests/golden/fighter_relocs.json
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { buildFat } from "../../../../../src/brawl_assets/testing/fat_image";
import { fighterRelocFix, isMovesetHead, strayCollisionRelocs, withoutRelocs } from "../../../../../src/dolphin/mods/fighter_relocs";

const random = rng(7518);
const int = (n: number) => Math.floor(random() * n);
const message = (err: unknown) => (err instanceof Error ? err.message : String(err));

/** The test's fighter file (fighter_relocs.test.ts). */
function fighter(stray: boolean): Buffer {
  const data = Buffer.alloc(0x50);
  const pair = (at: number, a: number, b: number) => {
    data.writeUInt32BE(a >>> 0, at);
    data.writeUInt32BE(b >>> 0, at + 4);
  };
  pair(0x00, 0x06000300, 0x10);
  pair(0x10, 0, 0x450000);
  pair(0x18, 1, 0);
  pair(0x20, 0, 0x39033a00);
  pair(0x28, 0x00090100, 0x38);
  pair(0x38, 0, 0x10);
  pair(0x40, 0x06010100, 0x48);
  pair(0x48, 2, 0x00);
  const relocs = stray ? [0x04, 0x1c, 0x24, 0x2c, 0x3c, 0x44, 0x4c] : [0x04, 0x2c, 0x3c, 0x44, 0x4c];
  return pack(data, relocs, 1, 0, 0x20);
}

/** An ARC whose first file is a moveset of `data`, `relocs`, `sections` + `externals` (8 bytes each) and names. */
function pack(data: Buffer, relocs: number[], sections: number, externals: number, tail: number, type = 1, index = 0): Buffer {
  const table = Buffer.alloc(relocs.length * 4);
  relocs.forEach((r, i) => table.writeUInt32BE(r >>> 0, 4 * i));
  const secs = Buffer.alloc(8 * (sections + externals));
  for (let i = 0; i < sections + externals; i++) {
    secs.writeUInt32BE(int(data.length) & ~3, 8 * i);
    secs.writeUInt32BE(5 * i, 8 * i + 4);
  }
  const names = Buffer.from(Array.from({ length: sections + externals }, (_, i) => `sec${i}\0`).join(""), "latin1");
  const body = Buffer.concat([data, table, secs, names]);
  const head = Buffer.alloc(0x20);
  const size = 0x20 + body.length;
  head.writeUInt32BE(size, 0);
  head.writeUInt32BE(data.length, 4);
  head.writeUInt32BE(relocs.length, 8);
  head.writeUInt32BE(sections, 12);
  head.writeUInt32BE(externals, 16);
  const arc = Buffer.alloc(0x60);
  arc.write("ARC\0", 0, "latin1");
  arc.writeUInt16BE(type, 0x40);
  arc.writeUInt16BE(index, 0x42);
  arc.writeUInt32BE(size, 0x44);
  return Buffer.concat([arc, head, body, Buffer.alloc(tail)]);
}

/** A random moveset: events (collision ones of 1 to 33 arguments, gotos, others) with their arguments, and a table. */
function randomMoveset(): Buffer {
  const words = 0x20 + 4 * int(40);
  const data = Buffer.alloc(words * 4);
  for (let i = 0; i < words; i++) {
    if (random() < 0.3) data.writeUInt32BE(int(0x100000000), 4 * i);
  }
  const relocs: number[] = [];
  const events = 1 + int(6);
  for (let k = 0; k < events; k++) {
    const at = 8 * int(words / 2 - 1);
    const n = random() < 0.1 ? pick(random, [0, 33, 0xff]) : 1 + int(13);
    const r = random();
    const id = r < 0.6 ? (0x06000000 | (int(0x100) << 16) | ((n & 0xff) << 8) | (random() < 0.1 ? 1 : 0)) >>> 0 : r < 0.75 ? 0x00090100 : int(0x100000000);
    const args = random() < 0.1 ? int(words * 4) : 8 * int(words / 2);
    data.writeUInt32BE(id, at);
    data.writeUInt32BE(args, at + 4);
    relocs.push(at + 4);
    for (let j = 0; j < Math.min(n, 13); j++) {
      const a = args + 8 * j;
      if (a + 8 > data.length) break;
      const type = random() < 0.05 ? pick(random, [7, 0xff, 0x80000000]) : int(7);
      data.writeUInt32BE(type >>> 0, a);
      if (type === 2 || random() < 0.4) relocs.push(a + 4);
    }
  }
  const q = random();
  if (q < 0.05) relocs.push(4 * int(words) + 1);
  else if (q < 0.1) relocs.push(words * 4 + pick(random, [0, 4, 0x100]));
  else if (q < 0.2) relocs.push(pick(random, relocs));
  else if (q < 0.25) relocs.push(0);
  if (random() < 0.3) relocs.sort(() => random() - 0.5);
  return pack(data, relocs, int(3), int(2), pick(random, [0, 0, 4, 0x20]), random() < 0.05 ? 2 : 1, random() < 0.05 ? 1 : 0);
}

function damage(b: Buffer): Buffer {
  const out = Buffer.from(b);
  const r = random();
  if (r < 0.1) {
    return out.subarray(0, int(out.length + 1));
  }
  if (r < 0.3) {
    // A header field: the ARC's size, the moveset's size, table, count, sections, externals.
    const at = pick(random, [0x44, 0x60, 0x64, 0x68, 0x6c, 0x70]);
    out.writeUInt32BE(pick(random, [0, 1, 4, 0xffffffff, out.readUInt32BE(at) + 4, out.readUInt32BE(at) - 4, int(0x100000000)]) >>> 0, at);
  } else if (r < 0.4) {
    for (let k = 0; k < 1 + int(4); k++) out[int(out.length)] = int(256);
  }
  return out;
}

const movesets: unknown[] = [];
const files = [fighter(true), fighter(false), Buffer.from("not an ARC"), Buffer.alloc(0), Buffer.alloc(0x7f), Buffer.alloc(0x80)];
for (let i = 0; i < 500; i++) {
  const m = randomMoveset();
  files.push(random() < 0.3 ? damage(m) : m);
}
for (const pac of files) {
  const stray = strayCollisionRelocs(pac);
  const without = withoutRelocs(pac, stray);
  const count = pac.length >= 0x6c ? pac.readUInt32BE(0x68) : 0;
  const lists = Array.from({ length: 2 }, () =>
    Array.from({ length: int(5) }, () => (random() < 0.8 ? int(Math.max(1, Math.min(count, 50))) : pick(random, [count, count + 1, 1000]))),
  );
  const cut = pick(random, [0x44, 0x43, 0x48, pac.length]);
  movesets.push({
    pac: pac.toString("hex"),
    cut,
    head: isMovesetHead(pac.subarray(0, cut)),
    stray,
    without: without === pac ? "same" : without.toString("hex"),
    lists: lists.map((entries) => {
      const out = withoutRelocs(pac, entries);
      return { entries, out: out === pac ? "same" : out.toString("hex") };
    }),
  });
}

// Cards.
type T = { name: string; children?: T[]; data?: Buffer; fragment?: boolean };
const dir = (name: string, children: T[]): T => ({ name, children });
const file = (name: string, data: Buffer, fragment = false): T => ({ name, data, ...(fragment ? { fragment } : {}) });
function toJson(t: T): any {
  return t.children
    ? { name: t.name, children: t.children.map(toJson) }
    : { name: t.name, data: t.data!.toString("hex"), ...(t.fragment ? { fragment: true } : {}) };
}

const chief = fighter(true);
const clean = fighter(false);
const big = (() => {
  const m = Buffer.from(chief);
  return Buffer.concat([m, Buffer.alloc(3000, 0x5a)]);
})();
const costume = (() => {
  const c = Buffer.from(chief);
  c.writeUInt16BE(2, 0x40);
  return c;
})();
const CARDS: { tree: T[]; folders: string[] }[] = [
  {
    tree: [
      dir("rex_", [
        dir("pf", [
          dir("Fighter", [
            dir("chief", [file("FitChief.pac", chief), file("FitChief00.pac", chief), file("FitChiefMotionEtc.pac", chief), file("FitChiefEtc05.pac", chief)]),
            dir("mario", [file("FitMario.pac", clean), file("readme.txt", Buffer.from("hi"))]),
            dir("Bayo", [file("fitbayo.PAC", chief), file("FITBAYO2.pac", costume), file("Fit.pac", chief), file("FitBig.pac", big, true)]),
            dir("Zed", [file("FitZed.pac", chief.subarray(0, 0x40)), file("FitZero.pac", Buffer.alloc(0)), dir("FitDir.pac", [])]),
            dir(".hidden", [file("FitHidden.pac", chief)]),
            dir("\xe9t\xe9", [file("Fit\xe9.pac", chief)]),
            dir("a", [file("FitA.pac", chief)]),
            dir("B", [file("FitB.pac", chief)]),
            file("FitLoose.pac", chief),
          ]),
        ]),
      ]),
    ],
    folders: ["rex_", "REX_", "other"],
  },
  { tree: [dir("Raturdays", [dir("pf", [dir("fighter", [dir("chief", [file("FitChief.pac", chief)])])])])], folders: ["Raturdays"] },
  { tree: [dir("Up", [dir("PF", [dir("FIGHTER", [dir("chief", [file("FITCHIEF.PAC", chief)])])])])], folders: ["Up", "up"] },
  { tree: [dir("Plain", [dir("pf", [dir("menu3", [])])])], folders: ["Plain"] },
  { tree: [dir("NoPf", [file("info.txt", Buffer.from("x"))])], folders: ["NoPf"] },
  { tree: [dir("FileFighter", [dir("pf", [file("fighter", chief)])])], folders: ["FileFighter"] },
  { tree: [dir("PfFile", [file("pf", chief)])], folders: ["PfFile"] },
  { tree: [dir("Two", [dir("pf", [dir("Fighter", [dir("x", [file("FitX.pac", chief)])]), dir("fighter2", [dir("y", [file("FitY.pac", chief)])])])])], folders: ["Two"] },
];
for (let i = 0; i < 10; i++) {
  const fighters: T[] = [];
  for (let k = 0; k < 1 + int(4); k++) {
    const kids: T[] = [];
    for (let j = 0; j < 1 + int(4); j++) {
      const m = random() < 0.5 ? randomMoveset() : pick(random, [chief, clean, costume]);
      kids.push(file(pick(random, [`FitF${k}${j}.pac`, `FitF${k}x${j}0${j}.pac`, `FitF${k}Motion${j}.pac`, `fitf${k}_${j}.pac`]), random() < 0.2 ? damage(m) : m));
    }
    fighters.push(dir(`f${k}`, kids));
  }
  CARDS.push({ tree: [dir(`Rand${i}`, [dir("pf", [dir("Fighter", fighters)])])], folders: [`Rand${i}`] });
}

const root = fs.mkdtempSync(path.join(os.tmpdir(), "golden-fighter-relocs-"));
const mask = (t: string) => t.split(root).join("<root>");

async function main() {
  const cards: unknown[] = [];
  for (const [i, c] of CARDS.entries()) {
    const image = path.join(root, `card${i}.raw`);
    fs.writeFileSync(image, buildFat({ fat: 32, partitioned: true, tree: c.tree } as any));
    const runs: unknown[] = [];
    for (const folder of c.folders) {
      const logs: string[] = [];
      const fix = await fighterRelocFix(image, folder, (m) => logs.push(mask(m)));
      runs.push({ folder, files: fix.map((f) => ({ sdPath: f.sdPath, data: f.data.toString("hex") })), logs });
    }
    fs.unlinkSync(image);
    cards.push({ tree: c.tree.map(toJson), runs });
  }
  const errors: unknown[] = [];
  const junk = path.join(root, "junk.raw");
  fs.writeFileSync(junk, Buffer.alloc(4096, 7));
  for (const image of [path.join(root, "missing.raw"), junk, root]) {
    const logs: string[] = [];
    const fix = await fighterRelocFix(image, "rex_", (m) => logs.push(mask(m)));
    errors.push({ image: mask(image), files: fix.length, logs, quiet: (await fighterRelocFix(image, "rex_")).length });
  }
  fs.rmSync(root, { recursive: true, force: true });
  emit({ movesets, cards, errors });
}

void main();
