/* eslint-disable no-console, no-bitwise, no-await-in-loop, no-restricted-syntax, @typescript-eslint/no-explicit-any */
/**
 * pack.ts and card_files.ts on cards made here: FAT16 and FAT32 images of two releases (fat_image.ts's
 * buildFat), their card.index and pack (written as tools/games/games.py writes them) and their card.files and
 * packs (card_files_testing.ts' makeList), and made-wrong copies of each. Every step is data: an operation, the
 * blobs it reads (by name) and what it answered (or its error, `String(err)`), the progress calls, the ranges
 * fetched (sorted: four requests run at once), and the card file left (its size and SHA-256).
 *
 * The Rust test reads the blobs from the file and runs the same steps.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_games/tests/golden/cards.golden.ts src-tauri/crates/dolphin_games/tests/golden/cards.json.gz
 */
import type { Node } from "@brawl_assets/testing/fat_image";
import { buildFat, pattern } from "@brawl_assets/testing/fat_image";
import { createHash } from "crypto";
import fs from "fs";
import path from "path";
import zlib from "zlib";

import type { AssembleSource } from "../../../../../src/dolphin/games/card_files";
import {
  assembleFromFiles,
  FILE_PIECE,
  filePieceRuns,
  listDownloadBytes,
  localPieces,
  parseCardFiles,
} from "../../../../../src/dolphin/games/card_files";
import { knownOf, makeList } from "../../../../../src/dolphin/games/card_files_testing";
import type { PackIndex } from "../../../../../src/dolphin/games/pack";
import {
  assembleCard,
  CHUNK_BYTES,
  chunkHash,
  parseIndex,
  plainCardIndex,
  planRuns,
} from "../../../../../src/dolphin/games/pack";

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\dolphin_games\\cards";
fs.rmSync(SCRATCH, { recursive: true, force: true });
fs.mkdirSync(SCRATCH, { recursive: true });

function rng(seed: number) {
  let a = seed >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  return { next, int: (n: number) => Math.floor(next() * n) };
}
const r = rng(1214);

// --- blobs. The cards are built from `trees` (fat_image.ts' buildFat, pattern), the other base blobs from
// patterns; every other blob is written as pieces of those and of the blobs before it (its runs of 64 bytes or more
// that are such a blob's bytes), runs of zeros, and base64.
const blobs: Record<string, Buffer> = {};
const specs: Record<string, unknown> = {};
type DataSpec = { pattern: [number, number] } | { zeros: number };
type TreeSpec = { name: string; children?: TreeSpec[]; data?: DataSpec; fragment?: boolean }[];
const dataOf = (d: DataSpec) => ("pattern" in d ? pattern(d.pattern[0], d.pattern[1]) : Buffer.alloc(d.zeros));
const nodesOf = (tree: TreeSpec): Node[] =>
  tree.map((n) => ({
    name: n.name,
    ...(n.children ? { children: nodesOf(n.children) } : {}),
    ...(n.data ? { data: dataOf(n.data) } : {}),
    ...(n.fragment ? { fragment: true } : {}),
  }));
const baseIndex = new Map<string, [string, number]>();
function base(name: string, b: Buffer, spec: unknown) {
  blobs[name] = b;
  specs[name] = { base: spec, size: b.length, sha256: createHash("sha256").update(b).digest("hex") };
  remember(name, b);
}
function remember(name: string, b: Buffer) {
  for (let q = 0; q + 32 <= b.length; q += 64) {
    const key = b.toString("latin1", q, q + 32);
    if (!/^\0+$/.test(key) && !baseIndex.has(key)) {
      baseIndex.set(key, [name, q]);
    }
  }
}
function encode(b: Buffer) {
  const segments: unknown[] = [];
  const literal = (from: number, to: number) => {
    let at = from;
    while (at < to) {
      let z = at;
      while (z < to && b[z] === 0) {
        z++;
      }
      if (z - at >= 64 || (z === to && z > at)) {
        segments.push({ zeros: z - at });
        at = z;
        continue;
      }
      let e = z;
      while (e < to) {
        let k = e;
        while (k < to && b[k] === 0) {
          k++;
        }
        if (k - e >= 64 || k === to) {
          e = k === to ? k : e;
          break;
        }
        e = k + 1;
      }
      segments.push({ b64: b.toString("base64", at, e) });
      at = e;
    }
  };
  let lit = 0;
  let p = 0;
  while (p + 32 <= b.length) {
    const hit = baseIndex.get(b.toString("latin1", p, p + 32));
    if (hit) {
      const [name, q] = hit;
      const src = blobs[name];
      let n = 32;
      while (p + n < b.length && q + n < src.length && b[p + n] === src[q + n]) {
        n++;
      }
      if (n >= 64) {
        literal(lit, p);
        segments.push({ ref: name, at: q, len: n });
        p += n;
        lit = p;
        continue;
      }
    }
    p++;
  }
  literal(lit, b.length);
  return segments;
}
const blob = (name: string, b: Buffer) => {
  blobs[name] = b;
  specs[name] = { segments: encode(b), size: b.length, sha256: createHash("sha256").update(b).digest("hex") };
  remember(name, b);
  return name;
};

const pat = (n: number, seed: number): DataSpec => ({ pattern: [n, seed] });
const big = (n: number, seed: number) => pattern(n, seed);
const release1: TreeSpec = [
  {
    name: "rex_",
    children: [
      {
        name: "pf",
        children: [
          { name: "a.pac", data: pat(70_000, 1) },
          { name: "b.pac", data: pat(9_000, 2), fragment: true },
        ],
      },
      { name: "song.brstm", data: pat(FILE_PIECE + 300_000, 3) },
      { name: "RSBE01.GCT", data: pat(2_000, 4) },
      { name: "zeros.bin", data: { zeros: 200_000 } },
    ],
  },
  { name: "boot.elf", data: pat(40_000, 5) },
  { name: "same1.bin", data: pat(65_536 * 2, 6) },
  { name: "same2.bin", data: pat(65_536 * 2, 6) },
];
const release2: TreeSpec = [
  { name: "new.brstm", data: pat(150_000, 9) },
  {
    name: "rex_",
    children: [
      {
        name: "pf",
        children: [
          { name: "a.pac", data: pat(70_000, 1) },
          { name: "b.pac", data: pat(9_000, 2), fragment: true },
        ],
      },
      { name: "song.brstm", data: pat(FILE_PIECE + 300_000, 3) },
      { name: "RSBE01.GCT", data: pat(2_000, 44) },
      { name: "zeros.bin", data: { zeros: 200_000 } },
    ],
  },
  { name: "same1.bin", data: pat(65_536 * 2, 6) },
];
/** card.index and the pack as games.py writes them: 64 KiB chunks, each deflated alone (stored when that is not
 * smaller), all-zero chunks in none, the same bytes once. */
function makeIndex(image: Buffer, { level = 6 }: { level?: number } = {}) {
  const chunks = Math.ceil(image.length / CHUNK_BYTES);
  const raw = Buffer.alloc(24 + chunks * 28);
  raw.write("BOGI", 0, "latin1");
  raw.writeUInt32LE(1, 4);
  raw.writeUInt32LE(CHUNK_BYTES, 8);
  raw.writeBigUInt64LE(BigInt(image.length), 12);
  raw.writeUInt32LE(chunks, 20);
  const seen = new Map<string, [number, number]>();
  const pack: Buffer[] = [];
  let packAt = 0;
  for (let i = 0; i < chunks; i++) {
    const data = image.subarray(i * CHUNK_BYTES, Math.min(image.length, (i + 1) * CHUNK_BYTES));
    const hash = chunkHash(data);
    const at = 24 + i * 28;
    hash.copy(raw, at);
    let length = 0;
    let offset = 0;
    if (data.some((x) => x !== 0)) {
      const key = hash.toString("hex");
      const old = seen.get(key);
      if (old) {
        [length, offset] = old;
      } else {
        const packed = zlib.deflateRawSync(data, { level });
        const stored = packed.length >= data.length;
        const bytes = stored ? data : packed;
        length = (bytes.length | (stored ? 0x8000_0000 : 0)) >>> 0;
        offset = packAt;
        pack.push(bytes);
        packAt += bytes.length;
        seen.set(key, [length, offset]);
      }
    }
    raw.writeUInt32LE(length, at + 16);
    raw.writeBigUInt64LE(BigInt(offset), at + 20);
  }
  return { raw, index: zlib.deflateSync(raw), pack: Buffer.concat(pack) };
}

type Step = Record<string, unknown>;
const steps: Step[] = [];
const told = (err: unknown) => String(err);
const sha = (b: Buffer) => createHash("sha256").update(b).digest("hex");
const indexAnswer = (index: PackIndex) => ({
  cardBytes: index.cardBytes,
  chunks: index.chunks,
  hashes: sha(index.hashes),
  lengths: [...index.lengths],
  offsets: [...index.offsets],
});
const filesAnswer = (list: ReturnType<typeof parseCardFiles>) => ({
  cardBytes: list.cardBytes,
  packs: list.packs,
  pieces: list.pieces.map((p) => ({
    hash: p.hash.toString("hex"),
    bytes: p.bytes,
    pack: p.pack,
    stored: p.stored,
    packedLength: p.packedLength,
    packOffset: p.packOffset,
    places: p.places,
  })),
});

/** The fetch stand-in: files by URL; `short`, `fail`, `abortAt`: the n-th call (from 1) sends a byte less, throws,
 * or aborts the controller (and answers). */
function standIn(
  files: Record<string, string>,
  opts: { short?: number; fail?: number; abortAt?: number },
  abort: AbortController,
) {
  const calls: [string, number, number][] = [];
  const fetchRange = async (url: string, first: number, last: number, signal?: AbortSignal) => {
    calls.push([url, first, last]);
    const n = calls.length;
    if (n === opts.fail) {
      throw new Error(`refused ${url}`);
    }
    if (n === opts.abortAt) {
      abort.abort();
    }
    signal?.throwIfAborted();
    const file = blobs[files[url]];
    if (!file || last >= file.length) {
      throw new Error(`no ${url} ${first}-${last}`);
    }
    return Buffer.from(file.subarray(first, n === opts.short ? last : last + 1));
  };
  return { fetchRange, calls };
}
const sortedCalls = (calls: [string, number, number][]) =>
  [...calls].sort((a, b) => (a[0] === b[0] ? a[1] - b[1] : a[0] < b[0] ? -1 : 1));
/** Progress: every check call; of the download calls, how many, the first and the last (their order is the
 * requests' as they finish). */
function progressTold(calls: { phase: string; done: number; total: number }[]) {
  const check = calls.filter((c) => c.phase === "check");
  const download = calls.filter((c) => c.phase === "download");
  return {
    check: check.map((c) => [c.done, c.total]),
    download: download.length === 0 ? null : [download.length, download[0], download[download.length - 1]],
  };
}
const fileTold = (file: string) => {
  if (!fs.existsSync(file)) {
    return null;
  }
  const data = fs.readFileSync(file);
  return { size: data.length, sha256: sha(data) };
};

async function main() {
  const builds: Record<string, { fat: 16 | 32; partitioned: boolean; tree: TreeSpec }> = {
    f16a: { fat: 16, partitioned: false, tree: release1 },
    f16b: { fat: 16, partitioned: false, tree: release2 },
    f32a: { fat: 32, partitioned: false, tree: release1 },
    f32b: { fat: 32, partitioned: true, tree: release2 },
  };
  const images: Record<string, Buffer> = {};
  for (const [name, b] of Object.entries(builds)) {
    images[name] = buildFat({ fat: b.fat, partitioned: b.partitioned, tree: nodesOf(b.tree) });
    base(name, images[name], { fat: b });
  }
  base("notFat", Buffer.concat([big(300_000, 77), Buffer.alloc(100_000)]), [pat(300_000, 77), { zeros: 100_000 }]);
  base("empty", Buffer.alloc(0), []);

  // ---------------------------------------------------------------- pack.ts
  const indexes: Record<string, { raw: Buffer; index: Buffer; pack: Buffer }> = {};
  for (const name of Object.keys(images)) {
    indexes[name] = makeIndex(images[name]);
    blob(`${name}.index`, indexes[name].index);
    blob(`${name}.pack`, indexes[name].pack);
  }
  blob("notFat.index", makeIndex(blobs.notFat).index);
  blob("notFat.pack", makeIndex(blobs.notFat).pack);
  // An odd card: not a whole number of chunks, stored chunks (level 0).
  const odd = Buffer.concat([big(65_536 * 3 + 1234, 31), Buffer.alloc(65_536 * 2), big(5, 32)]);
  base("odd", odd, [pat(65_536 * 3 + 1234, 31), { zeros: 65_536 * 2 }, pat(5, 32)]);
  const oddIndex = makeIndex(odd, { level: 0 });
  blob("odd.index", oddIndex.index);
  blob("odd.pack", oddIndex.pack);

  const damagedIndexes: [string, Buffer][] = [];
  const raw16 = indexes.f16a.raw;
  const edit = (f: (b: Buffer) => void) => {
    const b = Buffer.from(raw16);
    f(b);
    return zlib.deflateSync(b);
  };
  damagedIndexes.push(
    ["not zlib", Buffer.from("not zlib at all")],
    ["empty", Buffer.alloc(0)],
    ["zlib cut", indexes.f16a.index.subarray(0, 40)],
    ["short", zlib.deflateSync(raw16.subarray(0, 23))],
    ["magic", edit((b) => b.write("BOGX", 0, "latin1"))],
    ["version 2", edit((b) => b.writeUInt32LE(2, 4))],
    ["version 0", edit((b) => b.writeUInt32LE(0, 4))],
    ["chunk 32 KiB", edit((b) => b.writeUInt32LE(32768, 8))],
    ["chunks one more", edit((b) => b.writeUInt32LE(b.readUInt32LE(20) + 1, 20))],
    ["card one chunk longer", edit((b) => b.writeBigUInt64LE(b.readBigUInt64LE(12) + 65536n, 12))],
    ["card a byte shorter", edit((b) => b.writeBigUInt64LE(b.readBigUInt64LE(12) - 1n, 12))],
    ["extra byte", zlib.deflateSync(Buffer.concat([raw16, Buffer.alloc(1)]))],
    ["a record short", zlib.deflateSync(raw16.subarray(0, raw16.length - 1))],
    ["raw, not zlib", raw16],
    ["gzip", zlib.gzipSync(raw16)],
    [
      "no chunks",
      (() => {
        const b = Buffer.alloc(24);
        b.write("BOGI", 0, "latin1");
        b.writeUInt32LE(1, 4);
        b.writeUInt32LE(65536, 8);
        return zlib.deflateSync(b);
      })(),
    ],
    ["huge offset", edit((b) => b.writeBigUInt64LE(0xffff_ffff_ffff_fff0n, 24 + 3 * 28 + 20))],
    [
      "unsafe card bytes",
      (() => {
        const b = Buffer.alloc(24);
        b.write("BOGI", 0, "latin1");
        b.writeUInt32LE(1, 4);
        b.writeUInt32LE(65536, 8);
        b.writeBigUInt64LE(2n ** 60n + 1n, 12);
        b.writeUInt32LE(0, 20);
        return zlib.deflateSync(b);
      })(),
    ],
  );
  for (const [name, b] of damagedIndexes) {
    blob(`bad index ${name}`, b);
  }
  for (const name of [...Object.keys(images), "notFat", "odd", ...damagedIndexes.map(([n]) => `bad index ${n}`)]) {
    const blobName = name.startsWith("bad index") ? name : `${name}.index`;
    let answer: unknown;
    try {
      const index = parseIndex(blobs[blobName]);
      answer = { index: indexAnswer(index), plain: indexAnswer(plainCardIndex(index)) };
    } catch (err) {
      answer = { error: told(err) };
    }
    steps.push({ op: "parseIndex", blob: blobName, ...(answer as object) });
  }

  // planRuns over wanted lists.
  for (const name of ["f16a", "f32b", "odd"]) {
    const index = parseIndex(blobs[`${name}.index`]);
    const all = Array.from({ length: index.chunks }, (_, i) => i);
    const nonZero = all.filter((i) => index.lengths[i] !== 0);
    const lists: [string, number[]][] = [
      ["all", all],
      ["non-zero", nonZero],
      ["reversed", [...nonZero].reverse()],
      ["twice", [...nonZero, ...nonZero]],
      ["none", []],
      ["evens", nonZero.filter((i) => i % 2 === 0)],
      ["every fifth", nonZero.filter((i) => i % 5 === 0)],
      ["random", nonZero.filter(() => r.next() < 0.3)],
    ];
    for (const [what, wanted] of lists) {
      for (const plain of [false, true]) {
        const runs = planRuns(plain ? plainCardIndex(index) : index, wanted);
        steps.push({ op: "planRuns", blob: `${name}.index`, list: what, plain, wanted, runs });
      }
    }
  }

  // assembleCard.
  let counter = 0;
  const pack16b = indexes.f16b.pack;
  const splitParts = (name: string, cuts: number[]) => {
    const pack = blobs[`${name}.pack`];
    const parts: { url: string; bytes: number; blob: string }[] = [];
    let at = 0;
    [...cuts, pack.length].forEach((cut, i) => {
      parts.push({
        url: `https://store.test/${name}.pack.${i}`,
        bytes: cut - at,
        blob: blob(`${name}.pack.${i}`, pack.subarray(at, cut)),
      });
      at = cut;
    });
    return parts;
  };
  const damagedPack = Buffer.from(pack16b);
  damagedPack[100] ^= 0xff;
  blob("f16b.pack damaged", damagedPack);
  type CardCase = {
    name: string;
    index: string;
    parts: { url: string; bytes: number; blob: string }[];
    start?: string | null;
    startCut?: number;
    startExtra?: number;
    local?: (string | null)[];
    localSelf?: boolean;
    short?: number;
    fail?: number;
    abortAt?: number;
    abortBefore?: boolean;
    plain?: boolean;
  };
  const whole = (name: string, packBlob = `${name}.pack`) => [
    { url: `https://store.test/${name}.pack`, bytes: blobs[packBlob].length, blob: packBlob },
  ];
  const cardCases: CardCase[] = [
    { name: "new FAT16", index: "f16b.index", parts: whole("f16b") },
    { name: "new FAT32", index: "f32b.index", parts: whole("f32b") },
    { name: "new odd", index: "odd.index", parts: whole("odd") },
    { name: "parts", index: "f16b.index", parts: splitParts("f16b", [1, 70_000, 70_001, 300_000]) },
    { name: "update over release 1", index: "f16b.index", parts: whole("f16b"), start: "f16a" },
    { name: "update FAT32", index: "f32b.index", parts: whole("f32b"), start: "f32a" },
    { name: "already right", index: "f16b.index", parts: whole("f16b"), start: "f16b" },
    { name: "half there", index: "f16b.index", parts: whole("f16b"), start: "f16b", startCut: 1_000_000 },
    { name: "longer file", index: "f16b.index", parts: whole("f16b"), start: "f16b", startExtra: 70_000 },
    { name: "not a card there", index: "f16b.index", parts: whole("f16b"), start: "notFat" },
    { name: "copied from local", index: "f16b.index", parts: whole("f16b"), local: ["f16b"] },
    { name: "copied from two locals", index: "f16b.index", parts: whole("f16b"), local: [null, "f16a", "f16b"] },
    { name: "local is the file", index: "f16b.index", parts: whole("f16b"), local: [], localSelf: true },
    { name: "local of another size", index: "odd.index", parts: whole("odd"), local: ["f16a"] },
    {
      name: "plain card",
      index: "f16b.index",
      parts: [{ url: "https://maker.test/sd.raw", bytes: blobs.f16b.length, blob: "f16b" }],
      plain: true,
    },
    {
      name: "plain card over release 1",
      index: "f16b.index",
      parts: [{ url: "https://maker.test/sd.raw", bytes: blobs.f16b.length, blob: "f16b" }],
      plain: true,
      start: "f16a",
    },
    { name: "damaged pack", index: "f16b.index", parts: whole("f16b", "f16b.pack damaged") },
    {
      name: "pack too short",
      index: "f16b.index",
      parts: [{ url: "https://store.test/p", bytes: pack16b.length - 10, blob: "f16b.pack" }],
    },
    { name: "short answer", index: "f16b.index", parts: whole("f16b"), short: 1 },
    { name: "short answer later", index: "f16b.index", parts: whole("f16b"), short: 3 },
    { name: "refused", index: "f16b.index", parts: whole("f16b"), fail: 1 },
    { name: "aborted before", index: "f16b.index", parts: whole("f16b"), abortBefore: true },
    { name: "aborted while fetching", index: "f16b.index", parts: whole("f16b"), abortAt: 1 },
    { name: "another card's pack", index: "f16b.index", parts: whole("f16a") },
  ];
  for (const c of cardCases) {
    const dir = path.join(SCRATCH, `card-${counter++}`);
    fs.mkdirSync(dir, { recursive: true });
    const file = path.join(dir, "card.raw");
    if (c.start) {
      let data = blobs[c.start];
      if (c.startCut !== undefined) {
        data = data.subarray(0, c.startCut);
      }
      if (c.startExtra !== undefined) {
        data = Buffer.concat([data, big(c.startExtra, 99)]);
      }
      fs.writeFileSync(file, data);
    }
    const local = (c.local ?? []).map((l, i) => {
      const p = path.join(dir, `local-${i}.raw`);
      if (l) {
        fs.writeFileSync(p, blobs[l]);
      }
      return p;
    });
    if (c.localSelf) {
      local.push(path.join(dir, ".", "card.raw"));
    }
    const abort = new AbortController();
    if (c.abortBefore) {
      abort.abort();
    }
    const files = Object.fromEntries(c.parts.map((p) => [p.url, p.blob]));
    const { fetchRange, calls } = standIn(files, c, abort);
    const progress: { phase: string; done: number; total: number }[] = [];
    let answer: unknown;
    try {
      const index = parseIndex(blobs[c.index]);
      answer = {
        answer: await assembleCard({
          file,
          index: c.plain ? plainCardIndex(index) : index,
          parts: c.parts.map(({ url, bytes }) => ({ url, bytes })),
          fetchRange,
          signal: abort.signal,
          onProgress: (p) => progress.push({ ...p }),
          local,
        }),
      };
    } catch (err) {
      answer = { error: told(err) };
    }
    const failed = "error" in (answer as object);
    steps.push({
      op: "assembleCard",
      ...c,
      ...(answer as object),
      progress: failed ? null : progressTold(progress),
      fetched: failed ? calls.length > 0 : sortedCalls(calls),
      file: failed ? null : fileTold(file),
    });
  }

  // ---------------------------------------------------------------- card_files.ts
  const lists: Record<string, { list: Buffer; pack: Buffer }> = {};
  for (const fat of ["16", "32"]) {
    const a = await makeList(images[`f${fat}a`]);
    const b = await makeList(images[`f${fat}b`], knownOf(a.list));
    const bAlone = await makeList(images[`f${fat}b`]);
    lists[`f${fat}a`] = a;
    lists[`f${fat}b`] = b;
    lists[`f${fat}b alone`] = bAlone;
    for (const [n, l] of [
      [`f${fat}a`, a],
      [`f${fat}b`, b],
      [`f${fat}b alone`, bAlone],
    ] as const) {
      blob(`${n}.files`, l.list);
      blob(`${n}.files.pack`, l.pack);
    }
    blob(`f${fat}a overlap.files`, (await makeList(images[`f${fat}a`], undefined, { corrupt: "overlap" })).list);
    blob(`f${fat}a gap.files`, (await makeList(images[`f${fat}a`], undefined, { corrupt: "gap" })).list);
  }
  const rawList = zlib.inflateSync(lists.f16a.list);
  const editList = (f: (b: Buffer) => Buffer | void) => {
    const b = Buffer.from(rawList);
    return zlib.deflateSync(f(b) ?? b);
  };
  const firstPlaces = rawList.readUInt32LE(32 + 36);
  const damagedLists: [string, Buffer][] = [
    ["not zlib", Buffer.from("nope")],
    ["empty", Buffer.alloc(0)],
    ["short", editList((b) => b.subarray(0, 31))],
    ["magic", editList((b) => void b.write("BOGX", 0, "latin1"))],
    ["version 2", editList((b) => void b.writeUInt32LE(2, 4))],
    ["card 0", editList((b) => void b.writeBigUInt64LE(0n, 8))],
    ["card past 64 GiB", editList((b) => void b.writeBigUInt64LE(64n * 1024n ** 3n + 1n, 8))],
    ["packs past 0xffff", editList((b) => void b.writeUInt32LE(0x10000, 16))],
    ["packs 0", editList((b) => void b.writeUInt32LE(0, 16))],
    ["piece size too big", editList((b) => void b.writeUInt32LE(64 * 1024 * 1024 + 1, 24))],
    ["count one more", editList((b) => void b.writeUInt32LE(b.readUInt32LE(20) + 1, 20))],
    ["count one less", editList((b) => void b.writeUInt32LE(b.readUInt32LE(20) - 1, 20))],
    ["count 0", editList((b) => void b.writeUInt32LE(0, 20))],
    ["piece bytes 0", editList((b) => void b.writeUInt32LE(0, 32 + 16))],
    ["piece bytes past max", editList((b) => void b.writeUInt32LE(FILE_PIECE + 1, 32 + 16))],
    ["pack past packs", editList((b) => void b.writeUInt16LE(5, 32 + 20))],
    ["packed length 0", editList((b) => void b.writeUInt32LE(0, 32 + 24))],
    ["no places", editList((b) => void b.writeUInt32LE(0, 32 + 36))],
    ["places one more", editList((b) => void b.writeUInt32LE(firstPlaces + 1, 32 + 36))],
    ["run count 0", editList((b) => void b.writeUInt32LE(0, 32 + 40))],
    ["run length 0", editList((b) => void b.writeUInt32LE(0, 32 + 44 + 8))],
    ["run past card", editList((b) => void b.writeBigUInt64LE(b.readBigUInt64LE(8), 32 + 44))],
    ["trailing byte", editList((b) => Buffer.concat([b, Buffer.alloc(1)]))],
    ["cut", editList((b) => b.subarray(0, b.length - 3))],
  ];
  for (const [name, b] of damagedLists) {
    blob(`bad list ${name}`, b);
  }
  const listNames = [
    ...Object.keys(lists).map((n) => `${n}.files`),
    "f16a overlap.files",
    "f16a gap.files",
    "f32a overlap.files",
    "f32a gap.files",
    ...damagedLists.map(([n]) => `bad list ${n}`),
  ];
  for (const name of listNames) {
    let answer: unknown;
    try {
      const list = parseCardFiles(blobs[name]);
      answer = { list: filesAnswer(list), downloadBytes: listDownloadBytes(list) };
    } catch (err) {
      answer = { error: told(err) };
    }
    steps.push({ op: "parseCardFiles", blob: name, ...(answer as object) });
  }

  // filePieceRuns over files of random runs.
  for (let k = 0; k < 40; k++) {
    const files = Array.from({ length: 1 + r.int(5) }, () => {
      let at = r.int(1 << 20) * 512;
      const runs: [number, number][] = Array.from({ length: r.int(6) }, () => {
        const run: [number, number] = [at, 1 + r.int(3 * FILE_PIECE)];
        at += run[1] + (r.next() < 0.5 ? 0 : r.int(1 << 20));
        return run;
      });
      return { size: runs.reduce((n, x) => n + x[1], 0), runs };
    });
    steps.push({ op: "filePieceRuns", files, answer: filePieceRuns(files) });
  }

  // localPieces.
  for (const name of ["f16a", "f16b", "f32a", "f32b", "notFat", "empty", null]) {
    const file = path.join(SCRATCH, `local-${counter++}.raw`);
    if (name) {
      fs.writeFileSync(file, blobs[name]);
    }
    const reads: number[] = [];
    let answer: unknown;
    try {
      answer = { answer: [...(await localPieces(file, { onRead: (n) => reads.push(n) })).entries()] };
    } catch (err) {
      answer = { error: told(err) };
    }
    steps.push({ op: "localPieces", blob: name, ...(answer as object), reads });
  }
  {
    const abort = new AbortController();
    abort.abort();
    const file = path.join(SCRATCH, `local-${counter++}.raw`);
    fs.writeFileSync(file, blobs.f16a);
    let answer: unknown;
    try {
      answer = { answer: [...(await localPieces(file, { signal: abort.signal })).entries()] };
    } catch (err) {
      answer = { error: told(err) };
    }
    steps.push({ op: "localPieces", blob: "f16a", aborted: true, ...(answer as object), reads: [] });
  }

  // assembleFromFiles.
  type FilesCase = {
    name: string;
    list: string;
    from:
      | { kind: "packs"; packs: { url: string; bytes: number; blob: string }[] }
      | { kind: "plain"; url: string; blob: string }
      | null;
    start?: string | null;
    startCut?: number;
    local?: (string | null)[];
    short?: number;
    fail?: number;
    abortAt?: number;
    abortBefore?: boolean;
  };
  const packsOf = (fat: string, p0: string, p1: string) => ({
    kind: "packs" as const,
    packs: [
      { url: `https://store.test/f${fat}.pack.000`, bytes: blobs[p0].length, blob: p0 },
      { url: `https://store.test/f${fat}.pack.001`, bytes: blobs[p1].length, blob: p1 },
    ],
  });
  const damagedFilesPack = Buffer.from(lists["f16b alone"].pack);
  damagedFilesPack[10] ^= 0xff;
  blob("f16b.files.pack damaged", damagedFilesPack);
  const filesCases: FilesCase[] = [];
  for (const fat of ["16", "32"]) {
    const both = packsOf(fat, `f${fat}a.files.pack`, `f${fat}b.files.pack`);
    const alone = packsOf(fat, "empty", `f${fat}b alone.files.pack`);
    filesCases.push(
      { name: `FAT${fat} new`, list: `f${fat}b alone.files`, from: alone },
      { name: `FAT${fat} new from both packs`, list: `f${fat}b.files`, from: both },
      { name: `FAT${fat} update from release 1`, list: `f${fat}b.files`, from: both, local: [`f${fat}a`] },
      { name: `FAT${fat} update in place`, list: `f${fat}b.files`, from: both, start: `f${fat}a` },
      { name: `FAT${fat} already right`, list: `f${fat}b.files`, from: both, start: `f${fat}b`, local: [`f${fat}a`] },
      { name: `FAT${fat} half there`, list: `f${fat}b.files`, from: both, start: `f${fat}b`, startCut: 700_000 },
      {
        name: `FAT${fat} plain card`,
        list: `f${fat}b.files`,
        from: { kind: "plain", url: "https://maker.test/sd.raw", blob: `f${fat}b` },
      },
      {
        name: `FAT${fat} plain card with a local`,
        list: `f${fat}b.files`,
        from: { kind: "plain", url: "https://maker.test/sd.raw", blob: `f${fat}b` },
        local: [null, "notFat", `f${fat}a`],
      },
      { name: `FAT${fat} nothing to fetch from`, list: `f${fat}b.files`, from: null, local: [`f${fat}a`] },
      { name: `FAT${fat} nothing to fetch from, all here`, list: `f${fat}b.files`, from: null, local: [`f${fat}b`] },
    );
  }
  filesCases.push(
    { name: "damaged pack", list: "f16b alone.files", from: packsOf("16", "empty", "f16b.files.pack damaged") },
    {
      name: "pack missing",
      list: "f16b.files",
      from: { kind: "packs", packs: [{ url: "https://store.test/only", bytes: 5, blob: "empty" }] },
    },
    { name: "pack too short", list: "f16b alone.files", from: packsOf("16", "empty", "f16a.files.pack") },
    { name: "short answer", list: "f16b alone.files", from: packsOf("16", "empty", "f16b alone.files.pack"), short: 1 },
    { name: "refused", list: "f16b alone.files", from: packsOf("16", "empty", "f16b alone.files.pack"), fail: 1 },
    {
      name: "aborted before",
      list: "f16b alone.files",
      from: packsOf("16", "empty", "f16b alone.files.pack"),
      abortBefore: true,
      start: "f16a",
    },
    {
      name: "aborted while fetching",
      list: "f16b alone.files",
      from: packsOf("16", "empty", "f16b alone.files.pack"),
      abortAt: 1,
    },
    {
      name: "wrong plain card",
      list: "f16b.files",
      from: { kind: "plain", url: "https://maker.test/sd.raw", blob: "f16a" },
    },
  );
  for (const c of filesCases) {
    const dir = path.join(SCRATCH, `files-${counter++}`);
    fs.mkdirSync(dir, { recursive: true });
    const file = path.join(dir, "card.raw");
    if (c.start) {
      fs.writeFileSync(file, c.startCut === undefined ? blobs[c.start] : blobs[c.start].subarray(0, c.startCut));
    }
    const local = (c.local ?? []).map((l, i) => {
      const p = path.join(dir, `local-${i}.raw`);
      if (l) {
        fs.writeFileSync(p, blobs[l]);
      }
      return p;
    });
    const abort = new AbortController();
    if (c.abortBefore) {
      abort.abort();
    }
    const files: Record<string, string> =
      c.from === null
        ? {}
        : c.from.kind === "plain"
        ? { [c.from.url]: c.from.blob }
        : Object.fromEntries(c.from.packs.map((p) => [p.url, p.blob]));
    const { fetchRange, calls } = standIn(files, c, abort);
    const from: AssembleSource | null =
      c.from === null
        ? null
        : c.from.kind === "plain"
        ? { kind: "plain", url: c.from.url }
        : { kind: "packs", packs: c.from.packs.map(({ url, bytes }) => ({ url, bytes })) };
    const progress: { phase: string; done: number; total: number }[] = [];
    let answer: unknown;
    try {
      const result = await assembleFromFiles({
        file,
        list: parseCardFiles(blobs[c.list]),
        local,
        from,
        fetchRange,
        signal: abort.signal,
        onProgress: (p) => progress.push({ ...p }),
      });
      answer = { answer: { ...result, checkMs: "N", downloadMs: "N" } };
    } catch (err) {
      answer = { error: told(err) };
    }
    const failed = "error" in (answer as object);
    steps.push({
      op: "assembleFromFiles",
      ...c,
      ...(answer as object),
      progress: failed ? null : progressTold(progress),
      fetched: failed ? calls.length > 0 : sortedCalls(calls),
      file: failed ? null : fileTold(file),
    });
  }

  fs.rmSync(SCRATCH, { recursive: true, force: true });
  const golden = {
    blobs: specs,
    steps,
  };
  const text = JSON.stringify(golden);
  fs.writeFileSync(process.argv[2], zlib.gzipSync(text, { level: 9 }));
  console.log(`${steps.length} steps, ${Object.keys(blobs).length} blobs, ${text.length} characters`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
