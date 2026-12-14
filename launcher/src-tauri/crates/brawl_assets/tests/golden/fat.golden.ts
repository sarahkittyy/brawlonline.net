/**
 * What the original gives for FAT images (fat32.ts, fat32_writer.ts, testing/fat_image.ts): the images its
 * builders write, what the reader and the volume find on them and on damaged copies, and the images the
 * writer leaves after runs of writes, folders and deletions (with the clock held still).
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawl_assets/tests/golden/fat.golden.ts > src-tauri/crates/brawl_assets/tests/golden/fat.json
 *
 * An image is written down as its size, how much of it there is up to the last byte that is not zero, and
 * the SHA-256 of that much: the whole of it, without hashing megabytes of zeros.
 */
/* eslint-disable no-bitwise, no-await-in-loop, no-extend-native, @typescript-eslint/no-explicit-any */
import fs from "fs";
import os from "os";
import path from "path";

import { BufferReader, FatImage } from "../../../../../src/brawl_assets/fat32";
import { Fat32Volume, FatError } from "../../../../../src/brawl_assets/fat32_writer";
import type { Node as FatNode } from "../../../../../src/brawl_assets/testing/fat_image";
import { buildFat, makeEmptyFat32Image, pattern } from "../../../../../src/brawl_assets/testing/fat_image";
import { digest, emit, gen, rng, sha256, toJson } from "./lib";

const r = rng(20261215);
const cases: any[] = [];
const seed = () => r.next();

// A name with half of a surrogate pair is not a string Rust has: a case that met one is not kept.
let illFormed = false;
const seen = (name: string) => {
  if (!(name as any).isWellFormed()) {
    illFormed = true;
  }
};

type Tried = { ok: unknown } | { error: string; fat: boolean };
async function tried(f: () => unknown): Promise<Tried> {
  try {
    return { ok: toJson(await f()) };
  } catch (e) {
    return { error: e instanceof Error ? e.message : String(e), fat: e instanceof FatError };
  }
}

/** A long answer as the SHA-256 of its JSON text (GOLDEN_FULL=1 writes all of them out). */
function shrink(value: unknown): unknown {
  // Keys in sorted order, as the Rust test writes its own answer down.
  const sorted = toJson(value);
  const text = JSON.stringify(sorted);
  if (text.length > 400 && !process.env.GOLDEN_FULL) {
    return { okSha: sha256(Buffer.from(text, "utf8")) };
  }
  return { ok: sorted };
}

function imageDigest(b: Buffer) {
  let used = b.length;
  while (used > 0 && b[used - 1] === 0) {
    used--;
  }
  return { sha256: sha256(b.subarray(0, used)), size: b.length, used };
}

// --- the clock ---------------------------------------------------------------------------------------------------
let clock = [2026, 12, 15, 10, 30, 44];
Date.prototype.getFullYear = () => clock[0];
Date.prototype.getMonth = () => clock[1] - 1;
Date.prototype.getDate = () => clock[2];
Date.prototype.getHours = () => clock[3];
Date.prototype.getMinutes = () => clock[4];
Date.prototype.getSeconds = () => clock[5];
const randomClock = () => [
  r.pick([2026, 2026, 1980, 1979, 1601, 2107, 2108, 2500, 1999, 2038]),
  1 + r.below(12),
  1 + r.below(31),
  r.below(24),
  r.below(60),
  r.below(60),
];

// --- what is on an image -----------------------------------------------------------------------------------------
const depth = (p: string) => p.split("/").length - 1;

/** All the reader gives for an image: its folders (60 at most, 5 deep), its files' bytes, and where they lie. */
async function readerView(open: () => Promise<FatImage>) {
  let image: FatImage;
  try {
    image = await open();
  } catch (e) {
    return { error: e instanceof Error ? e.message : String(e), fat: e instanceof FatError };
  }
  const dirs: unknown[] = [];
  const files: unknown[] = [];
  const queue = [""];
  let fileCount = 0;
  while (queue.length > 0 && dirs.length < 60) {
    const p = queue.shift()!;
    const listing = await tried(() => image.readdir(p));
    dirs.push([p, listing]);
    if ("ok" in listing) {
      for (const e of await image.readdir(p)) {
        seen(e.name);
        const child = `${p}/${e.name}`;
        if (e.isDirectory) {
          if (depth(child) <= 5) {
            queue.push(child);
          }
        } else if (fileCount < 80) {
          fileCount++;
          const row: unknown[] = [child, await tried(() => image.readFile(child))];
          if (fileCount <= 6) {
            // By the 8.3 name, in the other case, with backslashes; and what stat and exists say.
            const short = `${p}/${e.shortName}`;
            row.push(
              await tried(() => image.readFile(short.toLowerCase().replace(/\//g, "\\"))),
              await tried(() => image.stat(child.toUpperCase())),
              await tried(() => image.exists(`${child}/x`)),
            );
          }
          files.push(row);
        }
      }
    }
  }
  const view = {
    fatType: image.fatType,
    partStart: image.partStart,
    clusterSize: image.clusterSize,
    dirs,
    files,
    runs: await tried(() => image.files()),
    missing: [
      await tried(() => image.readFile("/no such file.bin")),
      await tried(() => image.readdir("/no/such/folder")),
      await tried(() => image.stat("")),
      await tried(() => image.exists("\\")),
    ],
  };
  await image.close();
  return view;
}

/** All the volume gives for an image: its numbers, check(), its folders by cluster, the files' chains and bytes. */
async function volumeView(vol: Fat32Volume) {
  const dirs: unknown[] = [];
  const files: unknown[] = [];
  const queue: [string, number][] = [["", vol.rootCluster]];
  const visited = new Set<number>([vol.rootCluster]);
  let fileCount = 0;
  while (queue.length > 0 && dirs.length < 60) {
    const [p, cluster] = queue.shift()!;
    const listing = await tried(() => vol.listDir(cluster));
    dirs.push([p, cluster, listing]);
    if ("ok" in listing) {
      for (const e of await vol.listDir(cluster)) {
        seen(e.name);
        const child = `${p}/${e.name}`;
        const chain = await tried(() => vol.chain(e.firstCluster).length);
        if (e.isDirectory) {
          if (depth(child) <= 5 && !visited.has(e.firstCluster)) {
            visited.add(e.firstCluster);
            queue.push([child, e.firstCluster]);
          }
          files.push([child, chain]);
        } else if (fileCount < 80) {
          fileCount++;
          files.push([child, chain, await tried(() => vol.readFile(child))]);
        }
      }
    }
  }
  return {
    writable: vol.writable,
    base: vol.base,
    bytesPerSector: vol.bytesPerSector,
    sectorsPerCluster: vol.sectorsPerCluster,
    rootCluster: vol.rootCluster,
    clusterCount: vol.clusterCount,
    clusterSize: vol.clusterSize,
    free: vol.freeClusters(),
    check: await tried(() => vol.check()),
    dirs,
    files,
    lookups: [
      await tried(() => vol.lookup("/")),
      await tried(() => vol.lookup("")),
      await tried(() => vol.lookup("/no such/thing")),
      await tried(() => vol.readFile("/")),
    ],
  };
}

// --- trees for buildFat ------------------------------------------------------------------------------------------
type Tree = {
  name: string;
  children?: Tree[];
  data?: [number, number, number];
  fragment?: boolean;
  lowerCase?: boolean;
  deleted?: boolean;
};
const toNode = (t: Tree): FatNode => ({
  name: t.name,
  ...(t.children ? { children: t.children.map(toNode) } : {}),
  ...(t.data ? { data: gen(...t.data) } : {}),
  fragment: t.fragment,
  lowerCase: t.lowerCase,
  deleted: t.deleted,
});

const SHORT_NAMES = ["A.BIN", "README.TXT", "FILE_1", "X", "ABCDEFGH.IJK", "DATA.D", "N0_1.A_B", "SD.RAW", "CODES.GCT"];
const LOWER_NAMES = ["readme.txt", "boot.elf", "info.pac", "a", "sound.brs", "x_y.z"];
const LONG_NAMES = [
  "mu_menumain.pac",
  "A long file name with spaces (and more).bin",
  "Mixed.Txt",
  "thirteen_char",
  "twenty-six characters.binx",
  "Unicodé ÿ.txt",
  "日本語の名前.dat",
  "smile 😀 file.bin",
  ".hidden",
  "trailing.",
  "a.b.c.tar.gz",
  "two  spaces.x",
  "Project+",
  "st_final.pac",
  "RSBE01.gct",
  "sc_selcharacter.pac",
  "this name is rather long, longer than most names anyone would give a file on a card.extension",
  "UPPER lower.MiX",
  "ßµÿ.é",
  "~tilde~.~",
];
let unique = 0;
function treeName(dir: boolean): [string, boolean] {
  const k = r.below(10);
  if (k < 3) {
    const n = r.pick(SHORT_NAMES);
    return [r.below(3) === 0 ? `${unique++}${n}`.slice(0, 8) : n, false];
  }
  if (k < 5) {
    return [r.pick(LOWER_NAMES), r.below(4) !== 0];
  }
  if (k < 6) {
    return [`file number ${unique++}${dir ? "" : ".dat"}`, false];
  }
  return [r.pick(LONG_NAMES), false];
}
function dataSpec(): [number, number, number] {
  const n = r.pick([0, 1, 5, 511, 512, 513, 1024, 1300, 1536, 2000, 4096, 5000, r.below(3000)]);
  return [r.pick([3, 3, 6, 1]), n, seed()];
}
function randomTree(level: number, max: number): Tree[] {
  const out: Tree[] = [];
  const used = new Set<string>();
  const n = r.below(max + 1);
  for (let i = 0; i < n; i++) {
    const dir = level < 3 && r.below(4) === 0;
    const [name, lower] = treeName(dir);
    if (used.has(name.toLowerCase())) {
      continue;
    }
    used.add(name.toLowerCase());
    const node: Tree = { name };
    if (lower) {
      node.lowerCase = true;
    }
    if (dir) {
      node.children = randomTree(level + 1, r.pick([0, 2, 5, 9]));
    } else if (r.below(12) !== 0) {
      node.data = dataSpec();
      if (r.below(3) === 0) {
        node.fragment = true;
      }
    }
    if (r.below(9) === 0) {
      node.deleted = true;
    }
    out.push(node);
  }
  return out;
}
/** The tree of fat32.test.ts. */
function testTree(): Tree[] {
  return [
    {
      name: "Project+",
      children: [
        {
          name: "pf",
          children: [
            {
              name: "menu2",
              children: [
                { name: "old_file.pac", data: [6, 7, 1], deleted: true },
                { name: "mu_menumain.pac", data: [3, 1300, 7], fragment: true },
                { name: "A.BIN", data: [6, 10, 2] },
                { name: "empty.dat", data: [3, 0, 0] },
              ],
            },
          ],
        },
      ],
    },
    { name: "readme.txt", data: [6, 5, 3], lowerCase: true },
    ...Array.from({ length: 20 }, (_, i) => ({ name: `file number ${i}.dat`, data: [6, 2 + (i % 3), i] as any })),
  ];
}
/** A folder with more entries than the clusters it was given hold. */
function wideTree(): Tree[] {
  return [
    {
      name: "wide",
      children: Array.from({ length: 30 }, (_, i) => ({
        name: `an entry with a long name so that it takes four slots, number ${i}.rep`,
        data: [6, 20 + i, i] as [number, number, number],
      })),
    },
    { name: "after.txt", data: [6, 9, 9], lowerCase: true },
  ];
}

// --- names and paths for the writer ------------------------------------------------------------------------------
const DIRS = ["Project+", "pf", "plugins", "menu2", "A", "a long directory name", "x.y", "rp", "Déjà"];
const WRITE_NAMES = [
  ...SHORT_NAMES,
  ...LOWER_NAMES,
  ...LONG_NAMES,
  "PPOnline.rel",
  "SHORT.TXT",
  "A$%'-_@~.`!(",
  "{}^#&.A",
  "name with + and , and ; and = and [ ].txt",
  " leading space.txt",
  "trailing space .txt ",
  "UPPER.lower",
  "lower.UPPER",
  "12345678.123",
  "123456789.123",
  "12345678.1234",
  "noext",
  "NOEXT",
  "..double",
  "é combining.txt",
];
const BAD_NAMES = [
  "bad:name.txt",
  "bad\u0001.txt",
  "what?.bin",
  'quote".x',
  "a*b",
  "<in>",
  "pipe|x",
  "del\u007f.x",
  "tab\t.x",
];
let fileNo = 0;
function writeName(): string {
  const k = r.below(20);
  if (k < 9) {
    return r.pick(WRITE_NAMES);
  }
  if (k < 14) {
    // Many names of one 8.3 stem: ~1, ~2, ... past ~9.
    return `collision file ${fileNo++}.dat`;
  }
  if (k < 15) {
    return r.pick(BAD_NAMES);
  }
  if (k < 16) {
    // 13 UTF-16 units a slot: at the edges, and past the 255 a name may have.
    return "n".repeat(r.pick([12, 13, 14, 25, 26, 27, 39, 64, 65, 66, 254, 255, 256, 300]));
  }
  if (k < 17) {
    return r.pick([".", "..", " ", "...", ". ."]);
  }
  return `${r.pick(["replay", "Stage", "x"])} ${r.below(12)}${r.pick([".rep", ".pac", "", ".BIN"])}`;
}
function writePath(): string {
  const parts: string[] = [];
  const n = r.pick([0, 0, 1, 1, 2, 3]);
  for (let i = 0; i < n; i++) {
    parts.push(r.below(8) === 0 ? r.pick(DIRS).toUpperCase() : r.pick(DIRS));
  }
  parts.push(writeName());
  const sep = r.below(6) === 0 ? "\\" : "/";
  const lead = r.pick(["/", "/", "/", "", "//"]);
  return lead + parts.join(r.below(15) === 0 ? sep + sep : sep);
}

type Op = [string, ...unknown[]];
function randomOps(count: number): Op[] {
  const ops: Op[] = [];
  const written: string[] = [];
  for (let i = 0; i < count; i++) {
    const k = r.below(40);
    if (k < 22 || written.length === 0) {
      const p = writePath();
      written.push(p);
      const n = r.pick([0, 0, 1, 10, 511, 512, 513, 2047, 2048, 2049, 4096, 7000, 18500, r.below(40000)]);
      ops.push(["writeFile", p, [r.pick([3, 6, 1]), n, seed()]]);
    } else if (k < 26) {
      // Again, over what is there.
      ops.push(["writeFile", r.pick(written), [3, r.below(3000), seed()]]);
    } else if (k < 30) {
      const p = r.pick(written);
      ops.push(["delete", r.below(3) === 0 ? p.toUpperCase() : p]);
    } else if (k < 31) {
      ops.push(["delete", writePath()]);
    } else if (k < 34) {
      ops.push(["mkdir", r.below(3) === 0 ? r.pick(written) : path.posix.dirname(writePath()) || "/"]);
    } else if (k < 35) {
      ops.push(["flush"]);
    } else if (k < 36) {
      ops.push(["reopen"]);
    } else if (k < 38) {
      ops.push(["readFile", r.pick(written)]);
    } else if (k < 39) {
      ops.push(["lookup", r.pick(written).toLowerCase()]);
    } else {
      ops.push(["check"]);
    }
  }
  return ops;
}

/** "opened" for what opened (closed again), or what opening it threw. */
async function opens(opening: Promise<{ close(): Promise<void> }>) {
  await (await opening).close();
  return "opened";
}

type Mut = [number, number];
async function patch(file: string, muts: Mut[]) {
  const fh = await fs.promises.open(file, "r+");
  try {
    const { size } = await fh.stat();
    for (const [pos, value] of muts) {
      if (pos < size) {
        await fh.write(Buffer.from([value]), 0, 1, pos);
      }
    }
  } finally {
    await fh.close();
  }
}
function mutate(b: Buffer, muts: Mut[]) {
  for (const [pos, value] of muts) {
    if (pos < b.length) {
      b[pos] = value;
    }
  }
}
const VALUES = [0, 1, 2, 3, 4, 8, 0x10, 0x20, 0x40, 0x7f, 0x80, 0xe5, 0xff, 0x0f, 0x05, 0x2e];
/** A few changed bytes in one part of an image: its boot sector, its partition table, its FAT, or its folders and files. */
function damageOf(img: Buffer, fat: 16 | 32, partitioned: boolean): Mut[] {
  const base = partitioned ? 8 * 512 : 0;
  const reserved = fat === 32 ? 32 : 1;
  const fatSz = Math.ceil((((fat === 32 ? 66000 : 5000) + 2) * (fat === 32 ? 4 : 2)) / 512);
  const fatOff = base + reserved * 512;
  const fatBytes = fatSz * 512;
  const dataOff = fatOff + 2 * fatBytes;
  let fatUsed = 0;
  for (let i = 0; i < fatBytes; i++) {
    if (img[fatOff + i] !== 0) {
      fatUsed = i + 1;
    }
  }
  let dataUsed = img.length - dataOff;
  while (dataUsed > 0 && img[dataOff + dataUsed - 1] === 0) {
    dataUsed--;
  }
  const part = r.pick(["bpb", "bpb", "fat", "fat", "data", "data", "data", ...(partitioned ? ["mbr"] : [])]);
  const muts: Mut[] = [];
  const n = 1 + r.below(3);
  for (let i = 0; i < n; i++) {
    const value = r.below(4) === 0 ? r.below(256) : r.pick(VALUES);
    if (part === "bpb") {
      const at = [0, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 22, 23, 32, 33, 34, 35, 36, 37, 38, 39, 44, 45, 46, 47];
      muts.push([base + r.pick([...at, 48, 49, 510, 511]), value]);
    } else if (part === "mbr") {
      muts.push([r.pick([0, 0x1be + r.below(64), 0x1be + 4, 0x1be + 8, 0x1be + 9, 510, 511]), value]);
    } else if (part === "fat") {
      muts.push([fatOff + r.below(fatUsed + 8), value]);
    } else {
      muts.push([dataOff + r.below(Math.max(64, dataUsed)), value]);
    }
  }
  return muts;
}

async function main() {
  const tmp = await fs.promises.mkdtemp(path.join(os.tmpdir(), "fat-golden-"));
  const scrub = (v: unknown) => JSON.parse(JSON.stringify(v).split(JSON.stringify(tmp).slice(1, -1)).join("<tmp>"));
  let fileCount = 0;
  const nextFile = () => path.join(tmp, `img-${fileCount++}.raw`);
  const keep = (c: any) => {
    if (!illFormed) {
      cases.push(c);
    }
    illFormed = false;
  };

  // --- pattern ---------------------------------------------------------------------------------------------------
  for (const [n, s] of [
    [0, 0],
    [1, 1],
    [1300, 7],
    [18500, 3],
    [700, 9],
    [3000, 11],
    [5000, 4294967295],
    [4096, 2147483648],
    [100, 123456789],
  ]) {
    cases.push({ fn: "pattern", n, seed: s, out: { ok: digest(pattern(n, s)) } });
  }

  // --- buildFat, and the reader and the volume on what it built and on damaged copies ------------------------------
  const builds: { fat: 16 | 32; partitioned: boolean; tree: Tree[] }[] = [
    { fat: 32, partitioned: true, tree: testTree() },
    { fat: 32, partitioned: false, tree: testTree() },
    { fat: 16, partitioned: true, tree: testTree() },
    { fat: 16, partitioned: false, tree: testTree() },
    { fat: 32, partitioned: false, tree: [] },
    { fat: 16, partitioned: false, tree: [] },
    { fat: 32, partitioned: false, tree: wideTree() },
    { fat: 16, partitioned: true, tree: wideTree() },
  ];
  for (let i = 0; i < 34; i++) {
    builds.push({
      fat: i % 3 === 0 ? 32 : 16,
      partitioned: r.below(2) === 0,
      tree: randomTree(0, r.pick([3, 8, 14, 30])),
    });
  }
  for (let b = 0; b < builds.length; b++) {
    const spec = builds[b];
    const img = buildFat({ fat: spec.fat, partitioned: spec.partitioned, tree: spec.tree.map(toNode) });
    const file = nextFile();
    cases.push({
      fn: "buildFat",
      ...spec,
      out: shrink({
        image: imageDigest(img),
        reader: await readerView(() => FatImage.fromReader(new BufferReader(img))),
      }),
    });
    await fs.promises.writeFile(file, img);
    const damaged: Mut[][] = [[]];
    for (let i = 0; i < (spec.fat === 32 ? 7 : 9); i++) {
      damaged.push(damageOf(img, spec.fat, spec.partitioned));
    }
    for (const muts of damaged) {
      const copy = Buffer.from(img);
      mutate(copy, muts);
      if (muts.length > 0) {
        keep({
          fn: "reader",
          of: b,
          muts,
          out: shrink(await readerView(() => FatImage.fromReader(new BufferReader(copy)))),
        });
      }
      if (spec.fat === 32 || muts.length === 0) {
        await patch(file, muts);
        let vol: Fat32Volume | null = null;
        const opened = await tried(async () => {
          vol = await Fat32Volume.open(file);
          return null;
        });
        const view = vol ? await volumeView(vol) : opened;
        if (vol) {
          await (vol as Fat32Volume).close();
        }
        // The same image through the reader's file reader.
        const reader = muts.length === 0 ? await readerView(() => FatImage.open(file)) : null;
        keep({ fn: "volume", of: b, muts, out: shrink({ view, reader }) });
        await patch(
          file,
          muts.map(([pos]) => [pos, img[pos]]),
        );
      }
    }
    await fs.promises.rm(file, { force: true });
  }

  // --- makeEmptyFat32Image -----------------------------------------------------------------------------------------
  const empties: { partitioned?: boolean; clusters?: number; sectorsPerCluster?: number }[] = [
    {},
    { partitioned: true },
    { sectorsPerCluster: 4 },
    { clusters: 65530 },
    { clusters: 65525, sectorsPerCluster: 2, partitioned: true },
    { clusters: 70001, sectorsPerCluster: 8 },
    { clusters: 65524 },
    { clusters: 4000 },
  ];
  for (const opts of empties) {
    const file = nextFile();
    await makeEmptyFat32Image(file, opts);
    const image = imageDigest(await fs.promises.readFile(file));
    let vol: Fat32Volume | null = null;
    const opened = await tried(async () => {
      vol = await Fat32Volume.open(file);
      return null;
    });
    const view = vol ? await volumeView(vol) : opened;
    if (vol) {
      await (vol as Fat32Volume).close();
    }
    cases.push({
      fn: "empty",
      opts,
      out: shrink({ image, view, reader: await readerView(() => FatImage.open(file)) }),
    });
    await fs.promises.rm(file, { force: true });
  }

  // --- the writer --------------------------------------------------------------------------------------------------
  type Start = { empty: (typeof empties)[number] } | { of: number; muts: Mut[] };
  const runWrites = async (start: Start, writable: boolean, now: number[], ops: Op[]) => {
    const file = nextFile();
    if ("empty" in start) {
      await makeEmptyFat32Image(file, start.empty);
    } else {
      const spec = builds[start.of];
      const img = buildFat({ fat: spec.fat, partitioned: spec.partitioned, tree: spec.tree.map(toNode) });
      mutate(img, start.muts);
      await fs.promises.writeFile(file, img);
    }
    clock = now;
    const results: unknown[] = [];
    let vol: Fat32Volume | null = null;
    const opened = await tried(async () => {
      vol = await Fat32Volume.open(file, { writable });
      return null;
    });
    if (vol) {
      let v: Fat32Volume = vol;
      for (const op of ops) {
        const [what, p, data] = op as [string, string, [number, number, number]];
        if (what === "writeFile") {
          results.push(await tried(() => v.writeFile(p, gen(...data))));
        } else if (what === "delete") {
          results.push(await tried(() => v.delete(p)));
        } else if (what === "mkdir") {
          results.push(await tried(() => v.mkdir(p)));
        } else if (what === "flush") {
          results.push(await tried(() => v.flush()));
        } else if (what === "reopen") {
          results.push(await tried(() => v.close()));
          v = await Fat32Volume.open(file, { writable });
          clock = now;
        } else if (what === "readFile") {
          results.push(await tried(() => v.readFile(p)));
        } else if (what === "lookup") {
          results.push(
            await tried(async () => {
              const e = await v.lookup(p);
              if (e) {
                seen(e.name);
              }
              return e;
            }),
          );
        } else {
          results.push([await tried(() => v.check()), v.freeClusters()]);
        }
      }
      const before = await volumeView(v);
      const closed = await tried(() => v.close());
      const image = imageDigest(await fs.promises.readFile(file));
      const after = await tried(async () => {
        const again = await Fat32Volume.open(file);
        const found = { check: await again.check(), free: again.freeClusters() };
        await again.close();
        return found;
      });
      const reader = await readerView(() => FatImage.open(file));
      keep({ fn: "write", start, writable, now, ops, out: shrink({ results, before, closed, image, after, reader }) });
    } else {
      keep({ fn: "write", start, writable, now, ops, out: shrink({ opened }) });
    }
    await fs.promises.rm(file, { force: true });
  };

  // The cases of fat32_writer.test.ts.
  for (const empty of [{}, { partitioned: true }, { sectorsPerCluster: 4 }]) {
    await runWrites(
      { empty },
      true,
      [2026, 12, 15, 10, 30, 44],
      [
        ["writeFile", "/Project+/pf/plugins/PPOnline.rel", [3, 18500, 3]],
        ["writeFile", "/Project+/pf/plugins/A long file name with spaces (and more).bin", [6, 4, 1]],
        ["writeFile", "/SHORT.TXT", [6, 5, 2]],
        ["writeFile", "/empty.dat", [3, 0, 0]],
        ["writeFile", "/thirteen_char", [6, 2, 3]],
        ["writeFile", "/twenty-six characters.binx", [6, 2, 4]],
        ["writeFile", "/Unicodé ÿ.txt", [6, 1, 5]],
        ["flush"],
        ["check"],
        ["reopen"],
        ["writeFile", "/Project+/pf/plugins/PPOnline.rel", [3, 700, 9]],
        ["flush"],
        ["check"],
      ],
    );
    await runWrites(
      { empty },
      true,
      [2026, 1, 2, 3, 4, 5],
      Array.from({ length: 60 }, (_, i) => ["writeFile", `/Project+/rp/replay file number ${i}.rep`, [6, 25, i]] as Op),
    );
  }
  for (const of of [0, 1]) {
    await runWrites(
      { of, muts: [] },
      true,
      [2026, 12, 15, 23, 59, 59],
      [
        ["check"],
        ["writeFile", "/Project+/pf/menu2/mu_menumain.pac", [3, 3000, 11]],
        ["writeFile", "/Project+/pf/plugins/PPOnline.rel", [3, 18500, 3]],
        ["delete", "/file number 3.dat"],
        ["delete", "/missing.dat"],
        ["flush"],
        ["check"],
      ],
    );
  }
  // A full card, a read-only one, one that is not FAT32.
  await runWrites(
    { empty: { clusters: 65530 } },
    true,
    [2026, 6, 6, 6, 6, 6],
    [
      ["writeFile", "/bad:name.txt", [6, 1, 1]],
      ["writeFile", "/dir/bad\u0001.txt", [6, 1, 1]],
      ["writeFile", "/huge.bin", [2, 65530 * 512, 1]],
      ["writeFile", "/almost.bin", [2, 65000 * 512, 2]],
      ["writeFile", "/more/than/fits.bin", [3, 600 * 512, 3]],
      ["check"],
      ["delete", "/almost.bin"],
      ["writeFile", "/fits now.bin", [3, 600 * 512, 3]],
      ["check"],
    ],
  );
  await runWrites(
    { of: 0, muts: [] },
    false,
    [2026, 6, 6, 6, 6, 6],
    [
      ["writeFile", "/x.bin", [6, 1, 1]],
      ["writeFile", "/readme.txt", [6, 1, 1]],
      ["check"],
      ["delete", "/file number 3.dat"],
      ["mkdir", "/Project+/pf"],
      ["mkdir", "/new"],
      ["flush"],
      ["check"],
    ],
  );
  await runWrites({ of: 2, muts: [] }, true, [2026, 6, 6, 6, 6, 6], [["writeFile", "/x.bin", [6, 1, 1]]]);
  // Runs of writes, folders and deletions.
  for (let i = 0; i < 70; i++) {
    const empty = r.pick([
      {},
      {},
      { partitioned: true },
      { sectorsPerCluster: 4 },
      { sectorsPerCluster: 2, partitioned: true },
      { clusters: 65525 },
      { clusters: 65600, sectorsPerCluster: 8 },
    ]);
    await runWrites({ empty }, true, randomClock(), randomOps(r.pick([6, 15, 30, 60])));
  }
  for (let i = 0; i < 40; i++) {
    const of = r.pick(builds.map((b, k) => (b.fat === 32 ? k : -1)).filter((k) => k >= 0));
    const spec = builds[of];
    let muts: Mut[] = [];
    if (i % 2 === 1) {
      // A damaged card written to.
      muts = damageOf(
        buildFat({ fat: 32, partitioned: spec.partitioned, tree: spec.tree.map(toNode) }),
        32,
        spec.partitioned,
      );
    }
    await runWrites({ of, muts }, r.below(10) !== 0, randomClock(), randomOps(r.pick([6, 15, 30])));
  }
  // Files written into a folder whose entry names no cluster (0, 1 or an end mark): the folder's chain is empty.
  for (const of of [0, 1]) {
    const spec = builds[of];
    const img = buildFat({ fat: spec.fat, partitioned: spec.partitioned, tree: spec.tree.map(toNode) });
    const probe = nextFile();
    await fs.promises.writeFile(probe, img);
    const probed = await Fat32Volume.open(probe);
    const slot = (await probed.lookup("/Project+"))!.slotOffsets.slice(-1)[0];
    await probed.close();
    await fs.promises.rm(probe, { force: true });
    for (const cluster of [0, 1, 0x0fffffff]) {
      const muts: Mut[] = [
        [slot + 20, (cluster >>> 16) & 0xff],
        [slot + 21, (cluster >>> 24) & 0xff],
        [slot + 26, cluster & 0xff],
        [slot + 27, (cluster >>> 8) & 0xff],
      ];
      await runWrites(
        { of, muts },
        true,
        [2026, 6, 6, 6, 6, 6],
        [
          ["writeFile", "/Project+/x.txt", [6, 1, 1]],
          ["flush"],
          ["writeFile", "/Project+/a long name.txt", [3, 700, 2]],
          ["writeFile", "/Project+/y.txt", [6, 2, 3]],
          ["flush"],
          ["check"],
          ["lookup", "/Project+/x.txt"],
          ["writeFile", "/Project+/z.txt", [6, 3, 4]],
        ],
      );
    }
  }

  // --- what is not an image ----------------------------------------------------------------------------------------
  const others: [string, Buffer | null][] = [
    ["missing", null],
    ["zeros-4096", Buffer.alloc(4096)],
    ["zeros-100", Buffer.alloc(100)],
    ["empty", Buffer.alloc(0)],
    ["noise", gen(3, 4096, 5)],
    ["signature", Buffer.concat([Buffer.alloc(510), Buffer.from([0x55, 0xaa]), Buffer.alloc(512)])],
  ];
  for (const [name, bytes] of others) {
    const file = path.join(tmp, name);
    if (bytes) {
      await fs.promises.writeFile(file, bytes);
    }
    cases.push({
      fn: "other",
      name,
      bytes: bytes ? bytes.toString("hex").replace(/(00){32,}/g, (m) => `[${m.length / 2}]`) : null,
      out: scrub({
        reader: await tried(() => opens(FatImage.open(file))),
        memory: bytes ? await tried(() => opens(FatImage.fromReader(new BufferReader(bytes)))) : null,
        volume: await tried(() => opens(Fat32Volume.open(file))),
        writable: await tried(() => opens(Fat32Volume.open(file, { writable: true }))),
      }),
    });
  }
  cases.push({
    fn: "other",
    name: "folder",
    bytes: null,
    out: scrub({
      reader: await tried(() => opens(FatImage.open(tmp))),
      memory: null,
      volume: await tried(() => opens(Fat32Volume.open(tmp))),
      writable: await tried(() => opens(Fat32Volume.open(tmp, { writable: true }))),
    }),
  });
  await fs.promises.rm(tmp, { recursive: true, force: true });
  emit(cases);
}

main().catch((e) => {
  // eslint-disable-next-line no-console
  console.error(e);
  process.exit(1);
});
