/* eslint-disable */
// save_import.ts: data.bin files read (made by makeDataBin of save_import.test.ts, copied here,
// from a spec the Rust test makes again, then cut short and patched), NAND names escaped, title
// IDs, saves found in folders, and saves imported into a store (the tree left, the backups).
import { emit, pick, rng } from "./_support";
import { createCipheriv, createHash } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";

import { pattern } from "../../../../../src/brawl_assets/testing/fat_image";
import {
  escapeNandName,
  findNandSave,
  importSave,
  readDataBin,
  saveStoreDir,
  titleDataDir,
  titleGameId,
  titleIdHex,
} from "../../../../../src/dolphin/mods/save_import";

const random = rng(5);
const message = (err: unknown) => (err instanceof Error ? err.message : String(err));
const sha = (b: Buffer) => createHash("sha256").update(b).digest("hex");

const SD_KEY = Buffer.from("ab01b9d8e1622b08afbad84dbfc2a55d", "hex");
const SD_IV = Buffer.from("216712e6aa1f689f95c5a22324dc6a98", "hex");
const BLANKER = Buffer.from("0e65378199be4517ab06ec22451a5793", "hex");
const encrypt = (data: Buffer, iv: Buffer) => {
  const c = createCipheriv("aes-128-cbc", SD_KEY, iv).setAutoPadding(false);
  return Buffer.concat([c.update(data), c.final()]);
};
type BinFile = { name: string; data?: Buffer };
function makeDataBin(titleId: string, banner: Buffer, files: BinFile[]): Buffer {
  const header = Buffer.alloc(0xf0c0);
  header.writeBigUInt64BE(BigInt("0x" + titleId), 0);
  header.writeUInt32BE(banner.length, 8);
  header[12] = 0x34;
  BLANKER.copy(header, 14);
  banner.copy(header, 32);
  createHash("md5").update(header).digest().copy(header, 14);
  const body: Buffer[] = [];
  for (const f of files) {
    const fh = Buffer.alloc(0x80);
    fh.writeUInt32BE(0x03adf17e, 0);
    fh[8] = 0x3c;
    fh[10] = f.data ? 1 : 2;
    fh.write(f.name, 11, "latin1");
    if (f.data) {
      fh.writeUInt32BE(f.data.length, 4);
      const padded = Buffer.alloc(Math.ceil(f.data.length / 64) * 64);
      f.data.copy(padded);
      body.push(fh, encrypt(padded, Buffer.alloc(16)));
    } else {
      body.push(fh);
    }
  }
  const sizeOfFiles = body.reduce((n, b) => n + b.length, 0);
  const bk = Buffer.alloc(0x80);
  bk.writeUInt32BE(0x70, 0);
  bk.writeUInt32BE(0x426b0001, 4);
  bk.writeUInt32BE(0x0403ac68, 8);
  bk.writeUInt32BE(files.length, 12);
  bk.writeUInt32BE(sizeOfFiles, 16);
  bk.writeUInt32BE(sizeOfFiles + 0x3c0, 28);
  bk.writeBigUInt64BE(BigInt("0x" + titleId), 0x60);
  return Buffer.concat([encrypt(header, SD_IV), bk, ...body, Buffer.alloc(0x3c0, 0xaa)]);
}

/** [name, size and seed of `pattern`, or null for a folder]. */
type FileSpec = [string, [number, number] | null];
type BinSpec = { titleId: string; banner: [number, number]; files: FileSpec[]; cut: number | null; patches: [number, number][] };
const build = (spec: BinSpec) => {
  let bin = makeDataBin(
    spec.titleId,
    pattern(spec.banner[0], spec.banner[1]),
    spec.files.map(([name, d]) => ({ name, data: d ? pattern(d[0], d[1]) : undefined })),
  );
  bin = Buffer.from(bin);
  for (const [at, v] of spec.patches) bin[at] = v;
  return spec.cut === null ? bin : bin.subarray(0, spec.cut);
};

const TITLES = ["00010000534d4e45", "00010004524d4345", "0001000152534245", "0000000000000001", "ffffffffffffffff"];
const NAMES = ["wiiking2.sav", "sub", "sub/x.bin", "odd:name", "a__b", "..", ".", "../evil", "a//b", "/lead", "trail/", "", "ünï", "x".repeat(64), "a\\b", "a?*", "\x01\x1f", "..."];

async function main() {
  const root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "mods-saves-"));
  const mask = (text: string) => text.split(root).join("<root>");
  const out: Record<string, unknown> = {};

  const bins = [];
  for (let i = 0; i < 90; i++) {
    const banner: [number, number] = [pick(random, [0x72a0, 0x72a0 + 0x1200, 0xf0a0, 0x72a0, 0x60a0, 0xf0a0 + 0x1200, 0x72a1]), i];
    const files: FileSpec[] = Array.from({ length: Math.floor(random() * 4) }, (_, k) => [
      pick(random, NAMES),
      random() < 0.25 ? null : [Math.floor(random() * 300), i * 10 + k],
    ]);
    const spec: BinSpec = { titleId: pick(random, TITLES), banner, files, cut: null, patches: [] };
    if (banner[0] > 0xf0a0) spec.banner = [0xf0a0, i];
    const len = build(spec).length;
    const r = random();
    if (r < 0.15) spec.cut = Math.floor(random() * len);
    else if (r < 0.3) spec.patches = [[Math.floor(random() * len), Math.floor(random() * 256)]];
    else if (r < 0.4) spec.patches = [[0xf0c0 + pick(random, [0, 3, 7, 12, 15, 19, 31]), Math.floor(random() * 256)]];
    else if (r < 0.5 && files.length > 0) spec.patches = [[0xf0c0 + 0x80 + 10, pick(random, [0, 3, 2, 1])]];
    let result: unknown;
    try {
      const save = readDataBin(build(spec));
      result = { titleId: save.titleId, entries: save.entries.map((e) => [e.path, e.data ? sha(e.data) : null]) };
    } catch (err) {
      result = { error: message(err) };
    }
    bins.push({ spec, result });
  }
  out.bins = bins;
  out.smallBins = [0, 100, 0xf0c0, 0xf0c0 + 0x7f].map((n) => {
    try {
      readDataBin(Buffer.alloc(n, 3));
      return null;
    } catch (err) {
      return message(err);
    }
  });

  out.escape = [...NAMES, "__", "____", "_", "a_b", "\x7f", "😀", "a<b>c|d\"e"].map((n) => ({ name: n, escaped: escapeNandName(n) }));
  out.titles = [...TITLES, "00010000534D4E45", "0001000041424344", "000100002f303132", "00010000303132ff", "0001", "zz010000534d4e45", ""].map((t) => {
    const r: Record<string, unknown> = { titleId: t };
    try {
      r.gameId = titleGameId(t);
    } catch (err) {
      r.gameId = { error: message(err) };
    }
    try {
      r.dataDir = titleDataDir("S", t);
    } catch (err) {
      r.dataDir = { error: message(err) };
    }
    return r;
  });
  out.titleIdHex = [281476374285893, 0, 1, 2 ** 53 - 1, 4294967296, 255].map((n) => ({ id: n, hex: titleIdHex(n) }));
  out.storeDirs = ["14E34197D0329E2E" + "0".repeat(48), "abc", "", "日本語のハッシュ値ですよ十六文字超"].map((h) => saveStoreDir("U", h));

  // findNandSave over layouts
  const NSMBW = "00010000534d4e45";
  const layouts = ["User/Wii/title/00010000/534d4e45/data", "Wii/title/00010000/534d4e45/data", "title/00010000/534d4e45/data", "Wii/title/00010004/524d4345/data", "DATA", "x/534D4E45/data", "y/524d4345/Data", "z/zzzzzzzz/data"];
  for (const l of layouts) await fs.promises.mkdir(path.join(root, "nand", l), { recursive: true });
  const picks = ["", "User", "User/Wii", "Wii", "Wii/title/00010000/534d4e45", "Wii/title/00010000/534d4e45/data", "Wii/title/00010004/524d4345/data", "DATA", "x/534D4E45", "x/534D4E45/data", "y/524d4345/Data", "z/zzzzzzzz/data", "missing", "title/00010000"];
  const finds = [];
  for (const p of picks) {
    for (const t of [NSMBW, "00010004524d4345", "000100045a5a4345", "bad"]) {
      const folder = path.join(root, "nand", p);
      finds.push({ pick: p, titleId: t, found: await findNandSave(folder, t).then((f) => mask(f), (e) => ({ error: mask(message(e)) })) });
    }
  }
  out.layouts = layouts;
  out.finds = finds;

  // importSave: a few sources into a store
  const user = path.join(root, "User");
  await fs.promises.mkdir(user, { recursive: true });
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
  const imports = [];
  const sources: { kind: string; spec?: BinSpec; tree?: Record<string, [number, number]> }[] = [
    { kind: "bin", spec: { titleId: NSMBW, banner: [0x72a0, 1], files: [["wiiking2.sav", [2000, 2]], ["sub", null], ["sub/a:b", [5, 3]]], cut: null, patches: [] } },
    { kind: "bin", spec: { titleId: "00010004524d4345", banner: [0x72a0, 1], files: [["rksys.dat", [20, 2]]], cut: null, patches: [] } },
    { kind: "bin", spec: { titleId: NSMBW, banner: [0x72a0, 1], files: [], cut: null, patches: [] } },
    { kind: "tree", tree: { "Wii/title/00010000/534d4e45/data/a.sav": [10, 1], "Wii/title/00010000/534d4e45/data/d/b.sav": [11, 2] } },
    { kind: "tree", tree: { "title/00010000/534d4e45/data/c.sav": [12, 3] } },
    { kind: "tree", tree: { "other/x": [1, 1] } },
    { kind: "missing" },
  ];
  let n = 0;
  for (const src of sources) {
    for (const nowMs of [Date.UTC(2026, 9, 19, 2, 30, 0, 123), Date.UTC(2026, 9, 19, 2, 30, 1, 5)]) {
      const sourcePath = path.join(root, `src${n++}`);
      if (src.kind === "bin") await fs.promises.writeFile(sourcePath, build(src.spec!));
      if (src.kind === "tree") {
        for (const [rel, [size, seed]] of Object.entries(src.tree!)) {
          await fs.promises.mkdir(path.dirname(path.join(sourcePath, rel)), { recursive: true });
          await fs.promises.writeFile(path.join(sourcePath, rel), pattern(size, seed));
        }
      }
      let result: unknown;
      try {
        const r = await importSave({ source: sourcePath, titleId: NSMBW, userFolder: user, buildHash: "ABCDEF0123456789" + "0".repeat(48), now: new Date(nowMs) });
        result = { files: r.save.files, bytes: r.save.bytes, folder: mask(r.save.folder), backup: r.backup ? mask(r.backup) : null };
      } catch (err) {
        result = { error: mask(message(err)) };
      }
      imports.push({ source: src, now: nowMs, result, tree: await listTree(user) });
    }
  }
  out.imports = imports;

  emit(out);
  await fs.promises.rm(root, { recursive: true, force: true });
}

void main();
