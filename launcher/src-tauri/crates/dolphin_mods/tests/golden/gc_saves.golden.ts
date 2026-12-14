/* eslint-disable */
// gc_save.ts and template_saves.ts: .gci files and memory card images read (made by the helpers of
// gc_save.test.ts, copied here with a card size, from specs the Rust test makes again, then cut
// short and patched), save names, saves found in folders, imports into a store one after another
// (the tree left after each), and the template save cleanup over store layouts.
import { emit, pick, rng } from "./_support";
import { createHash } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";

import { pattern } from "../../../../../src/brawl_assets/testing/fat_image";
import {
  DENTRY_SIZE,
  GC_BLOCK_SIZE,
  gciFileName,
  importGcSave,
  readCardImage,
  readGci,
  readGcSaves,
} from "../../../../../src/dolphin/mods/gc_save";
import { clearTemplateSeededSaves } from "../../../../../src/dolphin/mods/template_saves";

const random = rng(11);
const message = (err: unknown) => (err instanceof Error ? err.message : String(err));
const sha = (b: Buffer) => createHash("sha256").update(b).digest("hex");

type Save = { game: string; maker?: string; name: string; modified?: number; blocks: number; fill: number };
function entry(save: Save, firstBlock: number): Buffer {
  const e = Buffer.alloc(DENTRY_SIZE, 0);
  e.write(save.game, 0, "latin1");
  e.write(save.maker ?? "01", 4, "latin1");
  e[6] = 0xff;
  e.write(save.name, 8, "latin1");
  e.writeUInt32BE(save.modified ?? 1000, 0x28);
  e.writeUInt16BE(firstBlock, 0x36);
  e.writeUInt16BE(save.blocks, 0x38);
  e.writeUInt16BE(0xffff, 0x3a);
  return e;
}
const block = (fill: number, i: number) => Buffer.alloc(GC_BLOCK_SIZE, (fill + i) & 0xff);
const gci = (save: Save) => Buffer.concat([entry(save, 5), ...Array.from({ length: save.blocks }, (_, i) => block(save.fill, i))]);
function card(saves: Save[], places: number[][], backupNewer: boolean, total: number): Buffer {
  const c = Buffer.alloc(total * GC_BLOCK_SIZE, 0);
  const dir = Buffer.alloc(GC_BLOCK_SIZE, 0xff);
  const bat = Buffer.alloc(GC_BLOCK_SIZE, 0);
  saves.forEach((save, i) => {
    entry(save, places[i][0]).copy(dir, i * DENTRY_SIZE);
    places[i].forEach((b, j) => {
      block(save.fill, j).copy(c, b * GC_BLOCK_SIZE);
      bat.writeUInt16BE(j + 1 < places[i].length ? places[i][j + 1] : 0xffff, 0xa + (b - 5) * 2);
    });
  });
  const emptyDir = Buffer.alloc(GC_BLOCK_SIZE, 0xff);
  dir.writeInt16BE(5, 0x1ffa);
  emptyDir.writeInt16BE(4, 0x1ffa);
  bat.writeInt16BE(5, 0x4);
  const [d1, d2] = backupNewer ? [emptyDir, dir] : [dir, emptyDir];
  d1.copy(c, 1 * GC_BLOCK_SIZE);
  d2.copy(c, 2 * GC_BLOCK_SIZE);
  bat.copy(c, 3 * GC_BLOCK_SIZE);
  bat.copy(c, 4 * GC_BLOCK_SIZE);
  return c;
}

type CardSpec = { saves: Save[]; places: number[][]; backupNewer: boolean; total: number; patches: [number, number][]; cut: number | null };
const buildCard = (s: CardSpec) => {
  const c = card(s.saves, s.places, s.backupNewer, s.total);
  for (const [at, v] of s.patches) c[at] = v;
  return s.cut === null ? c : c.subarray(0, s.cut);
};
type GciSpec = { save: Save; patches: [number, number][]; cut: number | null; extra: number };
const buildGci = (s: GciSpec) => {
  let g = Buffer.concat([gci(s.save), Buffer.alloc(s.extra, 7)]);
  for (const [at, v] of s.patches) g[at] = v;
  return s.cut === null ? g : g.subarray(0, s.cut);
};

const GAMES = ["GALE", "GM2E", "GALP", "GAL", "GALEX", "", "gale", "GÄLE"];
const MAKERS = ["01", "8P", "BJ", "0", "", "01X"];
const FILES = ["SuperSmashBros0110290334", "super_monkey_ball_2.dat", "a/b:c", "x".repeat(40), "", "é?*", "con", "__", "..."];
const randomSave = (): Save => ({
  game: pick(random, GAMES),
  maker: pick(random, MAKERS),
  name: pick(random, FILES),
  modified: pick(random, [0, 1000, 2000, 0xffffffff, 5]),
  blocks: pick(random, [1, 2, 3, 0, 5]),
  fill: Math.floor(random() * 256),
});
const summary = (s: { game_code?: string; gameCode: string; maker: string; fileName: string; modified: number; data: Buffer }) => ({
  gameCode: s.gameCode,
  maker: s.maker,
  fileName: s.fileName,
  modified: s.modified,
  data: sha(s.data),
});

async function main() {
  const root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "mods-gc-"));
  const mask = (text: string) => text.split(root).join("<root>");
  const out: Record<string, unknown> = {};

  const gcis = [];
  for (let i = 0; i < 60; i++) {
    const spec: GciSpec = { save: randomSave(), patches: [], cut: null, extra: 0 };
    const len = buildGci(spec).length;
    const r = random();
    if (r < 0.15) spec.cut = Math.floor(random() * len);
    else if (r < 0.3) spec.patches = [[pick(random, [0, 3, 4, 0x28, 0x38, 0x39, 0x36]), Math.floor(random() * 256)]];
    else if (r < 0.4) spec.extra = pick(random, [1, GC_BLOCK_SIZE, 100]);
    let result: unknown;
    try {
      result = summary(readGci(buildGci(spec)));
    } catch (err) {
      result = { error: message(err) };
    }
    gcis.push({ spec, result });
  }
  out.gcis = gcis;

  const cards = [];
  for (let i = 0; i < 60; i++) {
    const total = pick(random, [64, 64, 64, 6, 8, 2048, 7]);
    const free = Array.from({ length: total - 5 }, (_, k) => k + 5);
    const saves: Save[] = [];
    const places: number[][] = [];
    const n = Math.floor(random() * 4);
    for (let k = 0; k < n; k++) {
      const save = randomSave();
      const want = Math.max(1, save.blocks);
      if (free.length < want) break;
      const p: number[] = [];
      for (let b = 0; b < want; b++) p.push(free.splice(Math.floor(random() * free.length), 1)[0]);
      saves.push(save);
      places.push(p);
    }
    const spec: CardSpec = { saves, places, backupNewer: random() < 0.3, total, patches: [], cut: null };
    const len = total * GC_BLOCK_SIZE;
    const r = random();
    if (r < 0.1) spec.cut = Math.floor(random() * len);
    else if (r < 0.2) spec.cut = len - GC_BLOCK_SIZE;
    else if (r < 0.45) {
      spec.patches = Array.from({ length: 3 }, () => [
        pick(random, [GC_BLOCK_SIZE, 2 * GC_BLOCK_SIZE, 3 * GC_BLOCK_SIZE, 4 * GC_BLOCK_SIZE]) + pick(random, [0, 0x36, 0x37, 0x38, 0x39, 0xa, 0xb, 0xc, 0xd, 0x1ffa, 0x1ffb, 4, 5]),
        Math.floor(random() * 256),
      ]);
    }
    let result: unknown;
    try {
      result = readCardImage(buildCard(spec)).map(summary);
    } catch (err) {
      result = { error: message(err) };
    }
    cards.push({ spec, result });
  }
  out.cards = cards;
  out.bigCard = (() => {
    try {
      return readCardImage(Buffer.alloc(2049 * GC_BLOCK_SIZE));
    } catch (err) {
      return message(err);
    }
  })();

  out.names = FILES.flatMap((f) => MAKERS.slice(0, 3).map((m) => ({ maker: m, game: "GALE", file: f, name: gciFileName({ maker: m, gameCode: "GALE", fileName: f }) })));

  // readGcSaves over folders.
  const MELEE: Save = { game: "GALE", name: "SuperSmashBros0110290334", blocks: 3, fill: 0x10 };
  const SMB2: Save = { game: "GM2E", maker: "8P", name: "super_monkey_ball_2.dat", blocks: 2, fill: 0x40 };
  type FileSpec = { gci?: Save; card?: CardSpec; bytes?: [number, number] };
  const layouts: Record<string, FileSpec>[] = [
    {
      "GC/USA/Card A/01-GALE-a.gci": { gci: { ...MELEE, modified: 2000 } },
      "GC/USA/Card A/8P-GM2E-b.gci": { gci: SMB2 },
      "GC/MemoryCardA.USA.raw": { card: { saves: [{ ...MELEE, fill: 0x77 }], places: [[5, 6, 7]], backupNewer: false, total: 64, patches: [], cut: null } },
    },
    {
      "User/GC/EUR/card b/x.GCI": { gci: { ...MELEE, modified: 3000, fill: 1 } },
      "User/GC/EUR/Card A/y.gci": { gci: { ...MELEE, modified: 3000, fill: 2 } },
      "a.gcp": { card: { saves: [MELEE, { ...MELEE, name: "other" }], places: [[5, 6, 7], [8, 9, 10]], backupNewer: false, total: 64, patches: [], cut: null } },
      "bad.gci": { bytes: [100, 1] },
      "z.raw": { bytes: [GC_BLOCK_SIZE * 7, 2] },
    },
    {
      "Card A/m.gci": { gci: { ...MELEE, maker: "BJ" } },
      "JAP/Card B/n.gci": { gci: { ...SMB2, modified: 1 } },
      "JAP/Card B/o.gci": { gci: { ...SMB2, modified: 9 } },
      "q.txt": { bytes: [10, 3] },
    },
    { "sub/deeper/GC/USA/Card A/x.gci": { gci: MELEE } },
    {},
  ];
  const finds = [];
  for (let l = 0; l < layouts.length; l++) {
    const base = path.join(root, `layout${l}`);
    await fs.promises.mkdir(base, { recursive: true });
    for (const [rel, f] of Object.entries(layouts[l])) {
      const p = path.join(base, rel);
      await fs.promises.mkdir(path.dirname(p), { recursive: true });
      await fs.promises.writeFile(p, f.gci ? gci(f.gci) : f.card ? buildCard(f.card) : pattern(f.bytes![0], f.bytes![1]));
    }
    const picks = ["", "GC", "GC/USA", "GC/USA/Card A", "User", "User/GC/EUR", "Card A", "JAP", ...Object.keys(layouts[l]), "missing"];
    for (const p of [...new Set(picks)]) {
      for (const id of ["GALE01", "gm2e8p", "GALEBJ", "GZLE01"]) {
        let result: unknown;
        try {
          result = (await readGcSaves(path.join(base, p), id)).map(summary);
        } catch (err) {
          result = { error: mask(message(err)) };
        }
        finds.push({ layout: l, pick: p, id, result });
      }
    }
  }
  out.layouts = layouts;
  out.finds = finds;

  // importGcSave, one after another into one store.
  const listTree = async (dir: string): Promise<string[]> => {
    const res: string[] = [];
    const walk = async (d: string, rel: string) => {
      for (const e of await fs.promises.readdir(d, { withFileTypes: true }).catch(() => [] as fs.Dirent[])) {
        const r = rel ? `${rel}/${e.name}` : e.name;
        if (e.isDirectory()) {
          res.push(`${r}/`);
          await walk(path.join(d, e.name), r);
        } else res.push(`${r} ${sha(await fs.promises.readFile(path.join(d, e.name)))}`);
      }
    };
    await walk(dir, "");
    return res.sort();
  };
  const user = path.join(root, "netplay");
  const sources: FileSpec[] = [
    { card: { saves: [MELEE, SMB2], places: [[5, 6, 7], [8, 9]], backupNewer: false, total: 64, patches: [], cut: null } },
    { gci: { ...MELEE, name: "a/b" } },
    { gci: SMB2 },
    { card: { saves: [MELEE, { ...MELEE, maker: "01", name: "SUPERSMASHBROS0110290334", fill: 3 }], places: [[5, 6, 7], [8, 9, 10]], backupNewer: false, total: 64, patches: [], cut: null } },
    { bytes: [10, 1] },
  ];
  const imports = [];
  let n = 0;
  for (const src of sources) {
    for (const nowMs of [Date.UTC(2026, 9, 23, 3, 0, 0, 0) + n * 1007, Date.UTC(2026, 9, 23, 3, 0, 0, 0) + n * 1007 + 1]) {
      const ext = src.card ? "raw" : "gci";
      const sourcePath = path.join(root, `src${n++}.${ext}`);
      await fs.promises.writeFile(sourcePath, src.gci ? gci(src.gci) : src.card ? buildCard(src.card) : pattern(src.bytes![0], src.bytes![1]));
      let result: unknown;
      try {
        const r = await importGcSave({ source: sourcePath, gameId: "GALE01", userFolder: user, buildHash: "14E34197D0329E2E" + "0".repeat(48), now: new Date(nowMs) });
        result = { files: r.save.files, bytes: r.save.bytes, folder: mask(r.save.folder), modified: r.save.modified !== null, backup: r.backup ? mask(r.backup) : null };
      } catch (err) {
        result = { error: mask(message(err)) };
      }
      imports.push({ source: src, now: nowMs, result, tree: await listTree(user) });
    }
  }
  out.imports = imports;

  // clearTemplateSeededSaves over store layouts.
  const templates = [];
  const storeLayouts: string[][] = [
    [],
    ["aaaaaaaaaaaaaaaa/title/00010000/52534245/data/a.bin", "bbbbbbbbbbbbbbbb/title/00010000/534d4e45/data/b.bin", "not-a-build/title/00010000/52534245/data/c"],
    ["AAAAAAAAAAAAAAAA/title/00010000/52534245/", "cccccccccccccccc/title/00010000/52534245", "dddddddddddddddd/title/00010000/52534250/data/x"],
    [".pplus-template-saves-cleared", "aaaaaaaaaaaaaaaa/title/00010000/52534245/data/a.bin"],
    ["0123456789abcdefg/title/00010000/52534245/data/a", "0123456789abcde/title/00010000/52534245/data/a", "eeeeeeeeeeeeeeee"],
  ];
  for (let l = 0; l < storeLayouts.length; l++) {
    const u = path.join(root, `tpl${l}`);
    for (const rel of storeLayouts[l]) {
      const p = path.join(u, "Saves", rel);
      if (rel.endsWith("/") || !rel.includes(".")) await fs.promises.mkdir(p, { recursive: true });
      else {
        await fs.promises.mkdir(path.dirname(p), { recursive: true });
        await fs.promises.writeFile(p, "x");
      }
    }
    const logs: string[] = [];
    const cleared = await clearTemplateSeededSaves(u, (m) => logs.push(m));
    const tree = (await listTree(u)).map((line) => (line.startsWith("Saves/.pplus-template-saves-cleared ") ? "Saves/.pplus-template-saves-cleared" : line));
    const marker = await fs.promises.readFile(path.join(u, "Saves", ".pplus-template-saves-cleared"), "utf8");
    const again = await clearTemplateSeededSaves(u, (m) => logs.push(m));
    templates.push({ layout: storeLayouts[l], cleared, again, logs, tree, marker: /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z\n$/.test(marker) || marker === "x" });
  }
  out.templates = templates;

  emit(out);
  await fs.promises.rm(root, { recursive: true, force: true });
}

void main();
