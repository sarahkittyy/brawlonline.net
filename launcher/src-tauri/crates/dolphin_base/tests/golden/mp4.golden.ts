/* eslint-disable */
// Joining MP4 files (src/dolphin/mp4_concat.ts): small movies as the render Dolphins write them and
// as they do not (other boxes' versions, several sample descriptions, chunks of several samples,
// 64-bit sizes and offsets, no edit list), joined in every order; and the same files damaged, for
// what the joiner says of them. A joined file is compared by its SHA-256.
import { pick, rng } from "./_support";
import { createHash } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";

import { concatMp4, describeMp4 } from "../../../../../src/dolphin/mp4_concat";

const random = rng(4136);
const int = (from: number, to: number) => from + Math.floor(random() * (to - from + 1));
const chance = (p: number) => random() < p;

const be32 = (...xs: number[]) => {
  const b = Buffer.alloc(4 * xs.length);
  xs.forEach((x, i) => b.writeUInt32BE(x >>> 0, 4 * i));
  return b;
};
const be64 = (x: number | bigint) => {
  const b = Buffer.alloc(8);
  b.writeBigInt64BE(BigInt.asIntN(64, BigInt(x)));
  return b;
};
const text = (s: string) => Buffer.from(s, "latin1");
const box = (type: string, ...parts: Buffer[]) => {
  const body = Buffer.concat(parts);
  return Buffer.concat([be32(8 + body.length), text(type), body]);
};
/** A box with a 64-bit size. */
const bigBox = (type: string, ...parts: Buffer[]) => {
  const body = Buffer.concat(parts);
  return Buffer.concat([be32(1), text(type), be64(16 + body.length), body]);
};
const full = (type: string, version: number, ...parts: Buffer[]) => box(type, Buffer.from([version, 0, 0, 0]), ...parts);

type TrackSpec = {
  handler: string;
  timescale: number;
  deltas: number[];
  ctos?: number[];
  /** Edits: shown duration (movie timescale) and media start (-1: an empty one). */
  edits?: [number, number][];
  elstV1?: boolean;
  mdhdV1?: boolean;
  tkhdV1?: boolean;
  /** stsd's entries: a type and what follows it. */
  entries: [string, number][];
  /** The chunks: how many samples each holds and its sample description. */
  chunks: [number, number][];
  /** Each sample's size, or one size for all of them (stsz's own field). */
  sizes: number[];
  fixedSize?: boolean;
  /** stss: the sync samples (1-based). */
  sync?: number[];
  co64?: boolean;
  mhd?: boolean;
  dinf?: boolean;
  tag: number;
};

type MovieSpec = {
  tracks: TrackSpec[];
  timescale: number;
  mvhdV1?: boolean;
  ftyp?: boolean;
  /** Where the samples are: before the index, after it, after it in a box that ends with the file. */
  layout: "mdat first" | "moov first" | "mdat to the end";
  bigMdat?: boolean;
  free?: boolean;
};

function mp4(spec: MovieSpec): Buffer {
  const ftyp = spec.ftyp === false ? Buffer.alloc(0) : box("ftyp", text("isom"), be32(512), text("isomavc1"));
  const free = spec.free ? box("free", Buffer.alloc(8)) : Buffer.alloc(0);
  const build = (offsets: number[][]) =>
    box(
      "moov",
      spec.mvhdV1
        ? full("mvhd", 1, be64(0), be64(0), be32(spec.timescale), be64(1000), Buffer.alloc(80))
        : full("mvhd", 0, be32(0, 0, spec.timescale, 1000), Buffer.alloc(80)),
      ...spec.tracks.map((t, ti) => {
        const length = t.deltas.reduce((a, d) => a + d, 0);
        const runs: number[][] = [];
        t.chunks.forEach(([per, sdi], i) => {
          const last = runs[runs.length - 1];
          if (!last || last[1] !== per || last[2] !== sdi) {
            runs.push([i + 1, per, sdi]);
          }
        });
        const signed = !!t.ctos && t.ctos.some((c) => c < 0);
        return box(
          "trak",
          t.tkhdV1
            ? full("tkhd", 1, be64(0), be64(0), be32(ti + 1, 0), be64(1000), Buffer.alloc(60))
            : full("tkhd", 0, be32(0, 0, ti + 1, 0, 1000), Buffer.alloc(60)),
          ...(t.edits
            ? [
                box(
                  "edts",
                  full(
                    "elst",
                    t.elstV1 ? 1 : 0,
                    be32(t.edits.length),
                    ...t.edits.map(([d, m]) =>
                      t.elstV1 ? Buffer.concat([be64(d), be64(m), be32(0x10000)]) : Buffer.concat([be32(d, m), be32(0x10000)]),
                    ),
                  ),
                ),
              ]
            : []),
          box(
            "mdia",
            t.mdhdV1
              ? full("mdhd", 1, be64(0), be64(0), be32(t.timescale), be64(length), be32(0))
              : full("mdhd", 0, be32(0, 0, t.timescale, length), be32(0)),
            full("hdlr", 0, be32(0), text(t.handler), Buffer.alloc(12), text("ab\0\0")),
            box(
              "minf",
              ...(t.mhd === false ? [] : [t.handler === "soun" ? full("smhd", 0, be32(0)) : full("vmhd", 0, be32(0, 0))]),
              ...(t.dinf ? [box("dinf", full("dref", 0, be32(1), full("url ", 0)))] : []),
              box(
                "stbl",
                full("stsd", 0, be32(t.entries.length), ...t.entries.map(([type, fill]) => box(type, Buffer.alloc(8, fill)))),
                full("stts", 0, be32(t.deltas.length), ...t.deltas.map((d) => be32(1, d))),
                ...(t.ctos ? [full("ctts", signed ? 1 : 0, be32(t.ctos.length), ...t.ctos.map((c) => be32(1, c)))] : []),
                ...(t.sync ? [full("stss", 0, be32(t.sync.length), be32(...t.sync))] : []),
                full("stsc", 0, be32(runs.length), ...runs.map((r) => be32(...r))),
                t.fixedSize
                  ? full("stsz", 0, be32(t.sizes[0], t.sizes.length))
                  : full("stsz", 0, be32(0, t.sizes.length), be32(...t.sizes)),
                t.co64
                  ? full("co64", 0, be32(offsets[ti].length), ...offsets[ti].map((o) => be64(o)))
                  : full("stco", 0, be32(offsets[ti].length), be32(...offsets[ti])),
              ),
            ),
          ),
        );
      }),
    );
  // The samples' bytes: a chunk of each track in turn. A sample's bytes are its number in the
  // track above the track's tag, so a join's order shows.
  const data: Buffer[] = [];
  const places: number[][] = spec.tracks.map(() => []);
  let at = 0;
  const next = spec.tracks.map(() => 0);
  for (let c = 0; spec.tracks.some((t) => c < t.chunks.length); c++) {
    spec.tracks.forEach((t, ti) => {
      if (c >= t.chunks.length) {
        return;
      }
      places[ti].push(at);
      for (let k = 0; k < t.chunks[c][0] && next[ti] < t.sizes.length; k++, next[ti]++) {
        const size = t.fixedSize ? t.sizes[0] : t.sizes[next[ti]];
        data.push(Buffer.alloc(size, (t.tag + next[ti]) & 0xff));
        at += size;
      }
    });
  }
  // (Every box a multiple of four bytes: see the damaged files below.)
  data.push(Buffer.alloc((4 - (at % 4)) % 4, 0xee));
  const header = spec.bigMdat ? 16 : 8;
  const mdat = spec.bigMdat ? bigBox("mdat", ...data) : box("mdat", ...data);
  if (spec.layout === "mdat first") {
    const base = ftyp.length + free.length + header;
    return Buffer.concat([ftyp, free, mdat, build(places.map((p) => p.map((o) => base + o)))]);
  }
  const moovSize = build(places).length;
  const base = ftyp.length + moovSize + free.length + header;
  const moov = build(places.map((p) => p.map((o) => base + o)));
  const whole = Buffer.concat([ftyp, moov, free, mdat]);
  if (spec.layout === "mdat to the end" && !spec.bigMdat) {
    whole.writeUInt32BE(0, ftyp.length + moov.length + free.length);
  }
  return whole;
}

// What pieces of one movie share: their tracks' kinds and timescales.
type Family = { tracks: { handler: string; timescale: number; frame: number }[]; timescale: number };

function family(): Family {
  const shape = pick(random, ["va", "va", "va", "va", "v", "a", "av", "vaa", "vt", ""]);
  return {
    timescale: pick(random, [1000, 1000, 600, 90000, 48000]),
    tracks: [...shape].map((kind) => {
      if (kind === "v") {
        const [timescale, frame] = pick(random, [
          [60, 1],
          [600, 10],
          [60000, 1001],
          [90000, 1500],
        ]);
        return { handler: "vide", timescale, frame };
      }
      if (kind === "a") {
        return { handler: "soun", timescale: pick(random, [48000, 48000, 44100, 32000]), frame: 1024 };
      }
      return { handler: "text", timescale: 1000, frame: 100 };
    }),
  };
}

function piece(f: Family, tag: number): MovieSpec {
  const timescale = chance(0.15) ? pick(random, [1000, 600, 90000]) : f.timescale;
  const tracks = f.tracks.map((ft, ti): TrackSpec => {
    const n = chance(0.05) ? 0 : int(1, 10);
    const d = ft.frame;
    const deltas = Array.from({ length: n }, () => d);
    const entries: [string, number][] = pick(random, [
      [["avc1", 1]],
      [["avc1", 1]],
      [["avc1", 2]],
      [["avc3", 1]],
      [
        ["avc1", 1],
        ["hvc1", 3],
      ],
      [],
    ] as [string, number][][]);
    // Chunks of one sample mostly, as Media Foundation writes them.
    const chunks: [number, number][] = [];
    for (let left = n; left > 0; ) {
      const per = chance(0.7) ? 1 : int(1, 4);
      chunks.push([per, chance(0.85) ? 1 : pick(random, [0, 1, 2, 2, 5])]);
      left -= per;
    }
    if (chance(0.05)) {
      chunks.push([1, 1]);
    }
    const t: TrackSpec = {
      handler: ft.handler,
      timescale: ft.timescale,
      deltas,
      entries,
      chunks,
      sizes: Array.from({ length: n }, () => (chance(0.05) ? 0 : int(1, 6))),
      fixedSize: n > 0 && chance(0.1),
      co64: chance(0.2),
      mdhdV1: chance(0.15),
      tkhdV1: chance(0.15),
      mhd: !chance(0.1),
      dinf: chance(0.7),
      tag: tag + 40 * ti,
    };
    if (ft.handler === "soun") {
      // The encoder's priming and padding, hidden by the edit list.
      const priming = pick(random, [0, 1024, 1024, 2112, 512, 3000, 20000]);
      const padding = int(0, 1500);
      const shown = Math.max(0, n * d - priming - padding);
      if (chance(0.85)) {
        t.edits = [[Math.round((shown * timescale) / ft.timescale), priming]];
        if (chance(0.1)) {
          t.edits.unshift([int(1, 50), -1]);
        }
        if (chance(0.05)) {
          t.edits.push([int(0, 50), -1]);
        }
      }
      if (chance(0.1)) {
        t.ctos = deltas.map(() => 0);
      }
    } else {
      // B-frames: shown in another order than decoded, the first one after the encoder's delay.
      const pattern = pick(random, [null, [2, 4, 2, 2], [2, 5, 1, 1, 3], [1, 1], [0, 2, -1, -1], [0, 0, 0]]);
      if (pattern) {
        t.ctos = deltas.map((_, i) => pattern[i % pattern.length] * d);
      }
      if (n > 0 && chance(0.5)) {
        // The last decode duration short, as FFmpeg writes it.
        deltas[n - 1] = pick(random, [0, 1, d * 3]);
      }
      const start = t.ctos ? Math.min(...t.ctos.map((c, i) => c + i * d), 0x7fffffff) : 0;
      if (chance(0.8)) {
        t.edits = [[Math.round((n * d * timescale) / ft.timescale), Math.max(0, start)]];
        if (chance(0.1)) {
          t.edits.unshift([int(1, 50), -1]);
        }
      }
      if (n > 1 && chance(0.5)) {
        t.sync = deltas.map((_, i) => i + 1).filter((i) => i % int(2, 5) === 1);
      }
    }
    t.elstV1 = chance(0.2);
    return t;
  });
  const layout = pick(random, ["mdat first", "mdat first", "moov first", "mdat to the end"] as const);
  return { tracks, timescale, mvhdV1: chance(0.15), ftyp: !chance(0.15), layout, bigMdat: chance(0.15), free: chance(0.2) };
}

// The test's own piece (mp4_concat.test.ts), first of the pool.
const testPiece = (tag: number, videoEntry = "avc1"): MovieSpec => ({
  timescale: 1000,
  layout: "mdat first",
  tracks: [
    {
      handler: "vide",
      timescale: 60,
      deltas: [1, 1, 1, 0],
      ctos: [2, 4, 2, 2],
      edits: [[4 * (1000 / 60), 2]],
      entries: [[videoEntry, 0]],
      chunks: [
        [1, 1],
        [1, 1],
        [1, 1],
        [1, 1],
      ],
      sizes: [1, 1, 1, 1],
      tag,
    },
    {
      handler: "soun",
      timescale: 48000,
      deltas: [1024, 1024, 1024],
      edits: [[32, 1024]],
      entries: [["mp4a", 0]],
      chunks: [
        [1, 1],
        [1, 1],
        [1, 1],
      ],
      sizes: [1, 1, 1],
      tag: tag + 10,
    },
  ],
});

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "mp4-golden-"));
const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");
const failure = (err: unknown) => ({
  message: (err instanceof Error ? err.message : String(err)).split(dir + path.sep).join("<DIR>/"),
  code: (err as { code?: string }).code ?? null,
});

const files: Buffer[] = [];
const nameOf = (i: number) => path.join(dir, `f${i}.mp4`);
function add(data: Buffer): number {
  fs.writeFileSync(nameOf(files.length), data);
  files.push(data);
  return files.length - 1;
}

async function describe(file: string) {
  try {
    return { tracks: await describeMp4(file) };
  } catch (err) {
    return { error: failure(err) };
  }
}

/** What joining gives: the file (its hash, size and tracks), or the error and what it left behind. */
async function join(parts: string[]) {
  const out = path.join(dir, "out.mp4");
  fs.rmSync(out, { force: true });
  try {
    await concatMp4(parts, out);
    const data = fs.readFileSync(out);
    return { sha256: sha256(data), size: data.length, tracks: await describeMp4(out) };
  } catch (err) {
    const left = fs.existsSync(out) ? fs.readFileSync(out) : null;
    return { error: failure(err), left: left && { sha256: sha256(left), size: left.length } };
  }
}

async function main() {
  const joins: { parts: number[]; out: unknown }[] = [];
  const joined = async (parts: number[]) => joins.push({ parts, out: await join(parts.map(nameOf)) });

  // The test's pieces.
  const a = add(mp4(testPiece(0)));
  const b = add(mp4(testPiece(100)));
  const c = add(mp4(testPiece(100, "avc3")));
  for (const parts of [[a, b], [a, c], [a], [b, a, c, a], []]) {
    await joined(parts);
  }

  // Families of pieces, joined in several orders; and pieces of two families.
  const families: number[][] = [];
  for (let i = 0; i < 28; i++) {
    const f = family();
    const pieces = [0, 1, 2].map((k) => add(mp4(piece(f, 10 + 50 * k))));
    families.push(pieces);
    const [x, y, z] = pieces;
    for (const parts of [[x], [x, y], [y, x], [x, y, z], [z, z], [z, y, x, y]]) {
      await joined(parts);
    }
  }
  for (let i = 0; i < 30; i++) {
    const x = pick(random, pick(random, families));
    const y = pick(random, pick(random, families));
    await joined([x, y]);
  }

  const described: unknown[] = [];
  for (let i = 0; i < files.length; i++) {
    described.push(await describe(nameOf(i)));
  }

  // Damaged files: a few bytes of a piece changed, or the file cut short. (A changed byte is small
  // where a 32-bit number's high bytes are, every box being a multiple of four bytes long: a count
  // of billions would have the joiner list as many samples.)
  const mutations: unknown[] = [];
  const damaged = path.join(dir, "damaged.mp4");
  const mutate = async (base: number, patches: [number, number][], cut: number | null) => {
    const data = Buffer.from(files[base]);
    for (const [at, value] of patches) {
      data[at] = value;
    }
    fs.writeFileSync(damaged, cut == null ? data : data.subarray(0, cut));
    mutations.push({
      base,
      patches,
      cut,
      described: await describe(damaged),
      alone: await join([damaged]),
      after: await join([nameOf(base), damaged]),
      before: await join([damaged, nameOf(base)]),
    });
  };
  const anyByte = (data: Buffer, at: number): number => {
    if (at % 4 === 0) {
      return 0;
    }
    if (at % 4 === 1) {
      return int(0, 1);
    }
    return pick(random, [0, 1, 2, 0xff, (data[at] + 1) & 0xff, (data[at] + 255) & 0xff, int(0, 255), int(0, 255)]);
  };
  for (let i = 0; i < 300; i++) {
    const base = int(0, files.length - 1);
    const data = files[base];
    const patches: [number, number][] = [];
    for (let k = int(1, 3); k > 0; k--) {
      const at = int(0, data.length - 1);
      patches.push([at, anyByte(data, at)]);
    }
    await mutate(base, patches, chance(0.1) ? int(0, data.length) : null);
  }
  for (let i = 0; i < 40; i++) {
    const base = int(0, files.length - 1);
    await mutate(base, [], int(0, files[base].length - 1));
  }
  // One field of a box, whichever piece has it: a version, a timescale of zero, a duration or an
  // offset no double holds, a time past any sample.
  const fields: [string, number[], number[]][] = [
    ["mvhd", [4], [1, 0]],
    ["tkhd", [4], [1, 0]],
    ["mdhd", [4], [1, 0]],
    ["elst", [4], [1, 0]],
    ["ctts", [4], [1, 0]],
    ["mvhd", [17, 18, 19], [0]],
    ["mdhd", [17, 18, 19], [0]],
    ["mvhd", [19], [1]],
    ["co64", [12], [0x40, 0x80, 0xff]],
    ["co64", [13], [0x20, 0x40]],
    ["co64", [20], [0x40]],
    ["elst", [12], [0x7f, 0x80, 0xff]],
    ["elst", [16], [0x7f, 0x80, 0xff]],
    ["elst", [20], [0x7f, 0x80, 0xff]],
    ["elst", [12, 13, 14, 15, 16, 17, 18, 19], [0xff, 0]],
    ["elst", [20, 21, 22, 23, 24, 25, 26, 27], [0xff]],
    ["ctts", [16], [0x7f, 0x80, 0xff]],
    ["stsc", [23], [0, 2, 9]],
    ["stsc", [15], [0, 2, 3]],
    ["stsc", [11], [0]],
    ["stsz", [11], [0, 1, 7]],
    ["stco", [15], [0, 0xff]],
    ["stco", [14], [0xff]],
    ["stts", [19], [0, 0xff]],
    ["stss", [15], [0, 2, 9]],
  ];
  for (const [type, offsets, values] of fields) {
    let done = 0;
    for (let base = 0; base < files.length && done < 4; base++) {
      const data = files[base];
      let at = data.indexOf(type, 0, "latin1");
      if (at < 0 || at + Math.max(...offsets) >= data.length) {
        continue;
      }
      // The second track's as often as the first's.
      const other = data.indexOf(type, at + 4, "latin1");
      if (other >= 0 && done % 2 === 1 && other + Math.max(...offsets) < data.length) {
        at = other;
      }
      for (const value of values) {
        if (offsets.some((o) => data[at + o] !== value)) {
          await mutate(
            base,
            offsets.map((o): [number, number] => [at + o, value]),
            null,
          );
        }
      }
      done++;
    }
  }

  // Long pieces: a piece's samples join the output with `push(...samples)` and the joined track's
  // sizes are written with `be32(...sizes)`, whose arguments the stack limits (Electron 30: a
  // joined track of 124,850 samples was written in every run and context measured, one of
  // 124,883 never; between, it depends on what ran before).
  // One video track of n one-byte samples in one chunk (one stts entry, stsz's one size), built
  // here as `mp4` lists a box's entries as arguments; the files are not listed.
  const long: unknown[] = [];
  const longPiece = (n: number, tag: number) => {
    const file = path.join(dir, `long-${n}-${tag}.mp4`);
    const ftyp = box("ftyp", text("isom"), be32(512), text("isomavc1"));
    const moov = (offset: number) =>
      box(
        "moov",
        full("mvhd", 0, be32(0, 0, 1000, 1000), Buffer.alloc(80)),
        box(
          "trak",
          full("tkhd", 0, be32(0, 0, 1, 0, 1000), Buffer.alloc(60)),
          box(
            "mdia",
            full("mdhd", 0, be32(0, 0, 60, n), be32(0)),
            full("hdlr", 0, be32(0), text("vide"), Buffer.alloc(12), text("ab\0\0")),
            box(
              "minf",
              full("vmhd", 0, be32(0, 0)),
              box(
                "stbl",
                full("stsd", 0, be32(1), box("avc1", Buffer.alloc(8, 0))),
                full("stts", 0, be32(1, n, 1)),
                full("stsc", 0, be32(1, 1, n, 1)),
                full("stsz", 0, be32(1, n)),
                full("stco", 0, be32(1, offset)),
              ),
            ),
          ),
        ),
      );
    const size = moov(0).length;
    const data = Buffer.alloc(n + ((4 - (n % 4)) % 4), tag & 0xff);
    fs.writeFileSync(file, Buffer.concat([ftyp, moov(ftyp.length + size + 8), box("mdat", data)]));
    return file;
  };
  for (const ns of [[124850], [124883], [62000, 62000], [63000, 63000], [125700], [1000, 130000]]) {
    const parts = ns.map((n, k) => longPiece(n, 7 * k));
    // (The joined file by its hash and size: its tracks' lists are long.)
    const out = (await join(parts)) as { tracks?: unknown };
    delete out.tracks;
    long.push({ samples: ns, out });
    parts.forEach((p) => fs.rmSync(p, { force: true }));
  }

  // Samples whose times are NaN: a track whose timescale is 0 has its first sample at 0 / 0 and
  // the rest at Infinity (Infinity - Infinity is NaN too), so the mdat's order is whatever V8's sort
  // makes of `a.time - b.time || a.track - b.track`, which is no order: past 63 samples its merges
  // decide it. Tracks of one-byte samples (each its own byte), one chunk a track.
  const nanTimes: unknown[] = [];
  const nanPiece = (name: string, tracks: [string, number, number][]) => {
    const file = path.join(dir, `${name}.mp4`);
    const ftyp = box("ftyp", text("isom"), be32(512), text("isomavc1"));
    const moov = (offset: number) => {
      let at = offset;
      return box(
        "moov",
        full("mvhd", 0, be32(0, 0, 1000, 1000), Buffer.alloc(80)),
        ...tracks.map(([handler, timescale, n], k) => {
          const chunk = at;
          at += n;
          return box(
            "trak",
            full("tkhd", 0, be32(0, 0, k + 1, 0, 1000), Buffer.alloc(60)),
            box(
              "mdia",
              full("mdhd", 0, be32(0, 0, timescale, n), be32(0)),
              full("hdlr", 0, be32(0), text(handler), Buffer.alloc(12), text("ab\0\0")),
              box(
                "minf",
                full(handler === "soun" ? "smhd" : "vmhd", 0, be32(0, 0)),
                box(
                  "stbl",
                  full("stsd", 0, be32(1), box(handler === "soun" ? "mp4a" : "avc1", Buffer.alloc(8, 0))),
                  full("stts", 0, be32(1, n, 1)),
                  full("stsc", 0, be32(1, 1, n, 1)),
                  full("stsz", 0, be32(0, n), ...Array.from({ length: n }, () => be32(1))),
                  full("stco", 0, be32(1, chunk)),
                ),
              ),
            ),
          );
        }),
      );
    };
    const size = moov(0).length;
    const total = tracks.reduce((a, [, , n]) => a + n, 0);
    const data = Buffer.alloc(total + ((4 - (total % 4)) % 4));
    let b = 0;
    tracks.forEach(([, , n], k) => {
      for (let j = 0; j < n; j++) {
        data[b++] = (k * 97 + j * 7 + name.length) & 0xff;
      }
    });
    fs.writeFileSync(file, Buffer.concat([ftyp, moov(ftyp.length + size + 8), box("mdat", data)]));
    return file;
  };
  const nanSpecs: [string, number, number][][][] = [
    [[["vide", 60, 40], ["vide", 0, 40]]],
    [[["vide", 0, 30], ["vide", 60, 100]]],
    [[["vide", 60, 200], ["vide", 0, 300]]],
    [[["vide", 60, 64], ["vide", 0, 1]]],
    [[["vide", 0, 5], ["vide", 60, 90]]],
    [[["vide", 60, 50], ["vide", 0, 50], ["vide", 30, 50]]],
    [
      [["vide", 60, 70], ["vide", 0, 20]],
      [["vide", 60, 30], ["vide", 0, 60]],
    ],
    [
      [["vide", 0, 33], ["vide", 0, 33]],
      [["vide", 0, 33], ["vide", 0, 33]],
    ],
  ];
  for (const [s, spec] of nanSpecs.entries()) {
    const parts = spec.map((tracks, k) => nanPiece(`nan-${s}-${k}`, tracks));
    const hex = parts.map((p) => fs.readFileSync(p).toString("hex"));
    nanTimes.push({ pieces: spec, files: hex, out: await join(parts) });
    parts.forEach((p) => fs.rmSync(p, { force: true }));
  }

  fs.rmSync(dir, { recursive: true, force: true });
  // (One line a file and a case: the shared `emit` writes a line a number.)
  const line = (value: unknown) =>
    JSON.stringify(value, (_key, v) => (typeof v === "number" && !Number.isFinite(v) ? String(v) : v === undefined ? null : v));
  const list = (name: string, items: unknown[]) => `"${name}": [\n${items.map(line).join(",\n")}\n]`;
  process.stdout.write(
    `{\n${[
      list(
        "files",
        files.map((f) => f.toString("hex")),
      ),
      list("described", described),
      list("joins", joins),
      list("mutations", mutations),
      list("long", long),
      list("nanTimes", nanTimes),
    ].join(",\n")}\n}\n`,
  );
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
