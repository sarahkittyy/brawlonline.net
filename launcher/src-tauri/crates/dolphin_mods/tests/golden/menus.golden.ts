/* eslint-disable */
// netplay_menu.ts: Code Menu files walked, their add-on tables, line maps between two builds of a
// menu, add-on indexes moved, and netplayMenuFix over cards.
import { emit, pick, rng } from "./_support";
import { createHash } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";

import { buildFat } from "../../../../../src/brawl_assets/testing/fat_image";
import { addonTable, codeMenuEntries, lineMap, netplayMenuFix, remapIndex } from "../../../../../src/dolphin/mods/netplay_menu";

const random = rng(41);
const sha = (b: Buffer) => createHash("sha256").update(b).digest("hex");
const message = (err: unknown) => (err instanceof Error ? err.message : String(err));
const BASE = 0x804e0000;
const int = (n: number) => Math.floor(random() * n);

const TEXTS = ["Raycast Display", "Volume Ratio", "Parries", "Hitfalling", "Tilt Cancels", "Comment", "", "Caf\xe9 \xff", "Melee Finish Freeze", "Parries"];

type Line = { text: string; size: number; page?: boolean; type?: number; textAt?: number; noStop?: boolean };

/** A menu: the header, then each line (a page header before those marked page), then a table of named lines. */
function menu(lines: Line[], table: number[] = [], tableGap = 0xc, first = 0x40): { file: Buffer; at: number[]; tableAt: number } {
  const parts: Buffer[] = [];
  const header = Buffer.alloc(0x40);
  header.writeUInt32BE(BASE + 0x40, 0);
  header.writeUInt32BE((BASE + first) >>> 0, 4);
  parts.push(header);
  const at: number[] = [];
  let offset = 0x40;
  for (const l of lines) {
    if (l.page) {
      parts.push(Buffer.alloc(0x14));
      offset += 0x14;
    }
    const line = Buffer.alloc(Math.max(l.size, 8));
    line.writeUInt16BE(l.size & 0xffff, 0);
    line[2] = l.type ?? 0;
    const textAt = l.textAt ?? 0x20;
    line.writeUInt16BE(textAt, 5);
    if (textAt < line.length) {
      line.write(`${l.text}:  %s`, textAt, "latin1");
      if (l.noStop) {
        line.fill(0x41, Math.min(line.length, textAt + l.text.length + 4));
      }
    }
    parts.push(line);
    at.push(offset);
    offset += line.length;
  }
  const start = offset + tableGap;
  const out = Buffer.alloc(start + 4 * table.length + 0xc);
  Buffer.concat(parts).copy(out);
  table.forEach((t, i) => out.writeUInt32BE((BASE + (at[t] ?? t)) >>> 0, start + 4 * i));
  return { file: out, at, tableAt: start };
}

function randomLines(n: number): Line[] {
  const out: Line[] = [];
  for (let i = 0; i < n; i++) {
    const r = random();
    out.push({
      text: pick(random, TEXTS),
      size: r < 0.05 ? pick(random, [4, 6, 0x42, 0]) : 0x28 + 4 * int(12),
      page: random() < 0.2,
      type: random() < 0.05 ? pick(random, [8, 9, 0xff]) : int(8),
      textAt: random() < 0.08 ? pick(random, [0, 0x60, 0x100, 0xfff, 0x24]) : undefined,
      noStop: random() < 0.1,
    });
  }
  return out;
}

function damage(b: Buffer): Buffer {
  const out = Buffer.from(b);
  const r = random();
  if (r < 0.15) {
    return out.subarray(0, int(out.length + 1));
  }
  if (r < 0.4) {
    for (let k = 0; k < 1 + int(4); k++) {
      if (out.length) {
        out[int(out.length)] = int(256);
      }
    }
  }
  return out;
}

function entriesJson(e: ReturnType<typeof codeMenuEntries>) {
  return { at: [...e.at.entries()], end: e.end };
}

function tableJson(b: Buffer, e: ReturnType<typeof codeMenuEntries>) {
  try {
    return { table: addonTable(b, e) };
  } catch (err) {
    return { error: message(err) };
  }
}

// Menus walked.
const menus: unknown[] = [];
const fixed = [
  Buffer.alloc(0),
  Buffer.alloc(0x3f),
  Buffer.alloc(0x40),
  Buffer.alloc(0x80),
  menu([{ text: "A", size: 0x40 }], [0, 0], 0xc, 0x40).file,
  menu([{ text: "A", size: 0x40 }], [0, 0], 0xc, 0x20).file,
  menu([{ text: "A", size: 0x40 }], [0, 0], 0xc, -0x1000).file,
  menu([{ text: "A", size: 0x40 }], [0, 0], 0xc, -0x804e0000).file,
  menu([{ text: "A", size: 0x40 }], [0, 0], 0xc, 0x7fb1ffff).file,
  menu([{ text: "A", size: 0x40 }], [0, 0], 0xc, 0x44).file,
  menu([{ text: "A", size: 0x40 }, { text: "B", size: 0x40 }], [0, 1, 0], 2).file,
  menu([{ text: "A", size: 0x40 }, { text: "B", size: 0x40 }], [0], 0).file,
];
for (const file of fixed) {
  const e = codeMenuEntries(file);
  menus.push({ file: file.toString("hex"), entries: entriesJson(e), ...tableJson(file, e) });
}
for (let i = 0; i < 300; i++) {
  const lines = randomLines(1 + int(10));
  const table = Array.from({ length: int(5) }, () => (random() < 0.9 ? int(lines.length) : 0x10000 + int(10)));
  const m = menu(lines, table, pick(random, [0, 1, 2, 4, 0xc, 0x10, 0x30]), random() < 0.1 ? pick(random, [0, 0x3c, 0x48, -4, 0x1000]) : 0x40);
  const file = damage(m.file);
  const e = codeMenuEntries(file);
  menus.push({ file: file.toString("hex"), entries: entriesJson(e), ...tableJson(file, e) });
}

// Two builds of a menu: line maps and indexes moved.
const pairs: unknown[] = [];
for (let i = 0; i < 200; i++) {
  const lines = randomLines(2 + int(8)).map((l) => ({ ...l, size: 0x28 + 4 * int(12), type: int(8), textAt: undefined }));
  const table = Array.from({ length: int(4) }, () => int(lines.length));
  const data = menu(lines, table, 0x10);
  const other = lines.map((l) => ({ ...l, size: random() < 0.3 ? 0x28 + 4 * int(12) : l.size }));
  const r = random();
  if (r < 0.3) {
    other.sort(() => random() - 0.5);
  } else if (r < 0.4) {
    other.pop();
  } else if (r < 0.5) {
    other.push({ text: pick(random, TEXTS), size: 0x30 });
  } else if (r < 0.55) {
    other[int(other.length)].text = "Renamed";
  }
  const dnet = menu(other, table, 0xc);
  const dataFile = random() < 0.1 ? damage(data.file) : data.file;
  const d = codeMenuEntries(dataFile);
  const n = codeMenuEntries(dnet.file);
  const map = lineMap(d, n);
  const indexes: unknown[] = [];
  for (let k = 0; k < 4; k++) {
    const words = Array.from({ length: int(6) }, () => {
      const q = random();
      return q < 0.15 ? 0xffffffff : q < 0.25 ? (BASE + int(0x400)) >>> 0 : q < 0.3 ? int(0x100000000) : (BASE + data.at[int(data.at.length)]) >>> 0;
    });
    const index = Buffer.alloc(4 * words.length + (random() < 0.2 ? int(4) : 0));
    words.forEach((w, j) => index.writeUInt32BE(w, 4 * j));
    const out = remapIndex(index, d, map);
    indexes.push({ index: index.toString("hex"), out: out ? out.toString("hex") : null });
  }
  pairs.push({ data: dataFile.toString("hex"), dnet: dnet.file.toString("hex"), map: [...map.entries()], indexes });
}

// Cards.
type T = { name: string; children?: T[]; data?: Buffer; lowerCase?: boolean };
const dir = (name: string, children: T[]): T => ({ name, children });
const file = (name: string, data: Buffer): T => ({ name, data });

const root = fs.mkdtempSync(path.join(os.tmpdir(), "golden-menus-"));
const mask = (t: string) => t.split(root).join("<root>");

function toJson(t: T): any {
  return t.children ? { name: t.name, children: t.children.map(toJson) } : { name: t.name, data: t.data!.toString("hex") };
}

const cobaltLines: Line[] = [
  { text: "Raycast Display", size: 0x40 },
  { text: "Volume Ratio", size: 0x40 },
  { text: "Parries", size: 0x40 },
  { text: "Hitfalling", size: 0x40 },
  { text: "Tilt Cancels", size: 0x40 },
];
const dnetLines: Line[] = [
  { text: "Volume Ratio", size: 0x40 },
  { text: "Raycast Display", size: 0x40 },
  { text: "Parries", size: 0x3c },
  { text: "Hitfalling", size: 0x3c },
  { text: "Tilt Cancels", size: 0x3c },
];
const data = menu(cobaltLines, [1, 0], 0x200 - (0x40 + 5 * 0x40));
const dnet = menu(dnetLines, [0, 1]);
const dnetLong = menu(dnetLines, [0, 1], 0x400);
const dataEarlyTable = menu(cobaltLines, [1, 0], 0);
function idx(lines: number[], from = data): Buffer {
  const out = Buffer.alloc(4 + 4 * lines.length);
  out.writeUInt32BE(0xffffffff, 0);
  lines.forEach((l, i) => out.writeUInt32BE(BASE + from.at[l], 4 + 4 * i));
  return out;
}
const hub = idx([2, 3]);
const sameLayout = Buffer.from(data.file);
sameLayout[data.at[2] + 0x13] = 1;

function mod(folder: string[], dataFile: Buffer | null, dnetFile: Buffer | null, addons: T[] | null, addonsAt = folder.length): T[] {
  // The folder chain, the menus in the deepest, the add-ons at the given depth.
  const build = (depth: number): T[] => {
    const kids: T[] = [];
    if (depth === folder.length) {
      const menu3: T[] = [];
      if (dataFile) menu3.push(file("data.cmnu", dataFile));
      if (dnetFile) menu3.push(file("dnet.cmnu", dnetFile));
      kids.push(dir("pf", [dir("menu3", menu3)]));
    } else {
      kids.push(dir(folder[depth], build(depth + 1)));
    }
    if (addons && depth === addonsAt) {
      kids.push(dir("Source", [dir("CM_Addons", addons)]));
    }
    return kids;
  };
  return build(0);
}

const CARDS: { tree: T[]; folders: string[] }[] = [
  { tree: mod(["Cobalt"], data.file, dnet.file, [dir("MECH_HUB", [file("idx.dat", hub)]), dir("VOLBLNCE", [file("Source.asm", Buffer.from("no index"))])]), folders: ["Cobalt", "cobalt", "Other", "Cobalt/x"] },
  { tree: mod(["vBrawl"], data.file, sameLayout, [dir("MECH_HUB", [file("idx.dat", hub)])]), folders: ["vBrawl"] },
  { tree: mod(["Project+"], data.file, dnet.file, null), folders: ["Project+", "Cobalt"] },
  { tree: mod(["Same"], data.file, data.file, [dir("MECH_HUB", [file("idx.dat", hub)])]), folders: ["Same"] },
  { tree: mod(["NoData"], null, dnet.file, [dir("MECH_HUB", [file("idx.dat", hub)])]), folders: ["NoData"] },
  { tree: mod(["NoDnet"], data.file, null, [dir("MECH_HUB", [file("idx.dat", hub)])]), folders: ["NoDnet"] },
  { tree: mod(["ComboMode+", "rsbe"], data.file, dnet.file, [dir("MECH_HUB", [file("idx.dat", hub)])], 1), folders: ["ComboMode+/rsbe", "ComboMode+"] },
  { tree: mod(["Deep", "a", "b"], data.file, dnet.file, [dir("MECH_HUB", [file("idx.dat", hub)])], 0), folders: ["Deep/a/b", "Deep/a"] },
  {
    tree: mod(["Many"], data.file, dnet.file, [
      dir(".hidden", [file("idx.dat", hub)]),
      file("LOOSE", hub),
      dir("NOIDX", []),
      dir("ZETA", [file("idx.dat", idx([4, 2]))]),
      dir("ALPHA", [file("idx.dat", idx([0]))]),
      dir("SAME", [file("idx.dat", idx([4], data))]),
      dir("BAD", [file("idx.dat", idx([2]).subarray(0, 6))]),
      dir("OFF", [file("idx.dat", Buffer.from([0xff, 0xff, 0xff, 0xff, 0x80, 0x4e, 0x00, 0x44]))]),
      dir("idxdir", [dir("idx.dat", [])]),
    ]),
    folders: ["Many"],
  },
  {
    tree: mod(["Many2"], data.file, dnet.file, [
      dir(".hidden", [file("idx.dat", hub)]),
      file("LOOSE", hub),
      dir("NOIDX", []),
      dir("ZETA", [file("idx.dat", idx([4, 2]))]),
      dir("ALPHA", [file("idx.dat", idx([0]))]),
      dir("SAME", [file("idx.dat", idx([4], data))]),
      dir("BAD", [file("idx.dat", idx([2]).subarray(0, 6))]),
      dir("OFF", [file("idx.dat", Buffer.from([0xff, 0xff, 0xff, 0xff, 0x80, 0x4e, 0x00, 0x44]))]),
    ]),
    folders: ["Many2"],
  },
  { tree: mod(["Early"], dataEarlyTable.file, dnet.file, [dir("MECH_HUB", [file("idx.dat", idx([2, 3], dataEarlyTable))])]), folders: ["Early"] },
  { tree: mod(["Long"], data.file, dnetLong.file, [dir("MECH_HUB", [file("idx.dat", hub)])]), folders: ["Long"] },
  { tree: mod(["NoTable"], menu(cobaltLines).file, dnet.file, [dir("MECH_HUB", [file("idx.dat", hub)])]), folders: ["NoTable"] },
  { tree: mod(["Lower"], data.file, dnet.file, [dir("MECH_HUB", [file("idx.dat", hub)])]).map((t) => ({ ...t, lowerCase: true })), folders: ["Lower", "LOWER"] },
];
for (let i = 0; i < 12; i++) {
  const lines = randomLines(3 + int(6)).map((l) => ({ ...l, size: 0x28 + 4 * int(12), type: int(8), textAt: undefined, noStop: false }));
  const table = Array.from({ length: int(4) }, () => int(lines.length));
  const d = menu(lines, table, pick(random, [0x10, 0x100]));
  const other = [...lines].sort(() => random() - 0.5).map((l) => ({ ...l, size: random() < 0.3 ? 0x28 + 4 * int(12) : l.size }));
  const n = menu(other, table.map(() => int(other.length)), pick(random, [0xc, 0x400]));
  const addons = Array.from({ length: 1 + int(3) }, (_, k) => dir(`ADD${k}`, [file("idx.dat", idx(Array.from({ length: 1 + int(3) }, () => int(lines.length)), d))]));
  CARDS.push({ tree: mod([`Rand${i}`], d.file, n.file, addons), folders: [`Rand${i}`] });
}

async function main() {
  const cards: unknown[] = [];
  for (const [i, c] of CARDS.entries()) {
    const image = path.join(root, `card${i}.raw`);
    fs.writeFileSync(image, buildFat({ fat: 32, partitioned: true, tree: c.tree } as any));
    const runs: unknown[] = [];
    for (const folder of c.folders) {
      const logs: string[] = [];
      const fix = await netplayMenuFix(image, folder, (m) => logs.push(mask(m)));
      runs.push({ folder, files: fix.map((f) => ({ sdPath: f.sdPath, data: f.data.toString("hex") })), logs });
    }
    fs.unlinkSync(image);
    cards.push({ tree: c.tree.map(toJson), lowerCase: c.tree.some((t) => t.lowerCase), runs });
  }
  const errors: unknown[] = [];
  const junk = path.join(root, "junk.raw");
  fs.writeFileSync(junk, Buffer.alloc(4096, 7));
  for (const image of [path.join(root, "missing.raw"), junk, root]) {
    const logs: string[] = [];
    const fix = await netplayMenuFix(image, "Cobalt", (m) => logs.push(mask(m)));
    errors.push({ image: mask(image), files: fix.length, logs });
    errors.push({ image: mask(image), quiet: (await netplayMenuFix(image, "Cobalt")).length });
  }
  fs.rmSync(root, { recursive: true, force: true });
  emit({ menus, pairs, cards, errors });
}

main();
