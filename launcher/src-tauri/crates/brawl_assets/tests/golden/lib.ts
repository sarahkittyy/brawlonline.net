/**
 * What the golden scripts of this crate share: bytes from a seed, a description of a fixture (a tree
 * of the original's own builders) that tests/common/mod.rs builds the same way in Rust, and how a
 * result is written down (sizes and SHA-256 of bytes, numbers that are not whole as their bits).
 */
/* eslint-disable no-bitwise */
import crypto from "crypto";

import { writeTtf } from "../../../../../src/brawl_assets/font/ttf";
import { buildArc } from "../../../../../src/brawl_assets/formats/arc";
import { buildBrres, buildPlt0, buildTex0 } from "../../../../../src/brawl_assets/formats/brres";
import { buildBrsar } from "../../../../../src/brawl_assets/formats/brsar";
import { compressLz77 } from "../../../../../src/brawl_assets/formats/lz77";
import { buildRfnt } from "../../../../../src/brawl_assets/formats/rfnt";
import { buildRwsd } from "../../../../../src/brawl_assets/formats/rwsd";
import { buildSawnd } from "../../../../../src/brawl_assets/formats/sawnd";
import { buildU8 } from "../../../../../src/brawl_assets/formats/u8";
import { encodePng } from "../../../../../src/brawl_assets/png";
import { encodeWav } from "../../../../../src/brawl_assets/wav";

/** Bytes of one of eight kinds from a seed (tests/common/mod.rs `gen` is the same). */
export function gen(kind: number, n: number, seed: number): Buffer {
  const b = Buffer.alloc(n);
  let x = seed >>> 0;
  const r = () => (x = (Math.imul(x, 1664525) + 1013904223) >>> 0) >>> 8;
  let run = 0;
  for (let i = 0; i < n; i++) {
    if (kind === 0) {
      b[i] = [0, 1, 0x20][r() % 3];
    } else if (kind === 1) {
      b[i] = (((i >> 2) % 256) + (r() % 4)) & 255;
    } else if (kind === 2) {
      b[i] = r() % 1000 === 0 ? r() & 255 : 0;
    } else if (kind === 3) {
      b[i] = r() & 255;
    } else if (kind === 4) {
      b[i] = [0, 1, 0x20, 0x21, 0x40, 0x41, 2, 0x22][r() % 8];
    } else if (kind === 5) {
      b[i] = i % 4 === 3 ? 255 : (r() % 5) * 51;
    } else if (kind === 6) {
      b[i] = 97 + (r() % 26 < 20 ? (i * 7 + (i >> 5)) % 13 : r() % 26);
    } else {
      if (r() % 50 === 0) {
        run = r() & 255;
      }
      b[i] = run;
    }
  }
  return b;
}

/** A source of whole numbers for a script's own choices (which are written into the golden file). */
export function rng(seed: number) {
  let s = seed >>> 0;
  const next = () => (s = (Math.imul(s, 1103515245) + 12345) >>> 0) >>> 8;
  const below = (n: number) => next() % n;
  const pick = <T>(list: readonly T[]): T => list[below(list.length)];
  return { next, below, pick };
}

export function sha256(b: Uint8Array): string {
  return crypto.createHash("sha256").update(b).digest("hex");
}

/** Bytes as the golden files hold them: size and SHA-256, and the bytes themselves when few. */
export function digest(b: Uint8Array) {
  return { ...(b.length <= 32 ? { hex: Buffer.from(b).toString("hex") } : {}), sha256: sha256(b), size: b.length };
}

/** A number: itself when whole, otherwise the bits of the double. */
export function num(v: number): unknown {
  if (Number.isInteger(v) && Math.abs(v) <= 2 ** 53) {
    return v === 0 ? 0 : v;
  }
  if (Number.isNaN(v)) {
    return { f64: "nan" };
  }
  const b = Buffer.alloc(8);
  b.writeDoubleBE(v);
  return { f64: b.toString("hex") };
}

/** The doubles' bits, NaN as one fixed pattern. */
export function f64s(values: number[]): Buffer {
  const b = Buffer.alloc(values.length * 8);
  values.forEach((v, i) => {
    if (Number.isNaN(v)) {
      b.writeUInt32BE(0x7ff80000, i * 8);
    } else {
      b.writeDoubleBE(v, i * 8);
    }
  });
  return b;
}

/** A result as JSON: bytes as digests, a Map as its entries in order, absent fields left out. */
export function toJson(v: unknown): unknown {
  if (v === null || v === undefined) {
    return null;
  }
  if (typeof v === "number") {
    return num(v);
  }
  if (typeof v === "string" || typeof v === "boolean") {
    return v;
  }
  if (v instanceof Int16Array) {
    return { i16: digest(Buffer.from(v.buffer, v.byteOffset, v.byteLength)) };
  }
  if (v instanceof Uint8Array) {
    return digest(v);
  }
  if (v instanceof Map) {
    return [...v].map(([k, x]) => [toJson(k), toJson(x)]);
  }
  if (Array.isArray(v)) {
    return v.map(toJson);
  }
  // Keys in sorted order, so that the text of a result does not depend on how an object was put together.
  return Object.fromEntries(
    Object.entries(v as Record<string, unknown>)
      .filter(([, x]) => x !== undefined && typeof x !== "function")
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
      .map(([k, x]) => [k, toJson(x)]),
  );
}

/** What a call gave: `{ ok }`, or `{ error }` with the message of what it threw. */
export function tried(f: () => unknown): { ok: unknown } | { error: string } {
  try {
    return { ok: toJson(f()) };
  } catch (e) {
    return { error: e instanceof Error ? e.message : String(e) };
  }
}

/**
 * The answer of a case: as `tried`, but a long result is held as the SHA-256 of its JSON text
 * (`{ okSha }`); GOLDEN_FULL=1 writes all of them out.
 */
export function attempt(f: () => unknown): unknown {
  const result = tried(f);
  if ("ok" in result) {
    const text = JSON.stringify(result.ok);
    if (text.length > 400 && !process.env.GOLDEN_FULL) {
      return { okSha: sha256(Buffer.from(text, "utf8")) };
    }
  }
  return result;
}

/* A fixture: bytes from a seed or written out, or one of the original's builders over fixtures. */
export type Node =
  | { gen: [number, number, number] }
  | { hex: string }
  | { fx: number }
  | { mut: Node; muts: [number, number][]; len?: number }
  | { concat: Node[] }
  | { lz: Node; ext: boolean }
  | { arc: string; files: { type: number; fileIndex: number; data: Node }[] }
  | { u8: { path: string; data: Node }[] }
  | { tex0: [number, number, number]; pixels: Node }
  | { plt0: number; count: number; entries: Node }
  | { brres: { name: string; data: Node }[]; palettes: { name: string; data: Node }[] }
  | { rfnt: RfntSpec }
  | { rwsd: RwsdSpec; part: "header" | "waveData" }
  | { brsar: BrsarSpec }
  | { sawnd: number; files: { fileId: number; header: Node; waveData: Node }[] }
  | { ttf: TtfSpec }
  | { png: [number, number]; rgba: Node }
  | { wav: number; channels: number[][] };

export type RfntSpec = {
  cellWidth: number;
  cellHeight: number;
  baseline: number;
  ascent: number;
  lineFeed: number;
  sheetFormat: number;
  sheetRow: number;
  sheetLine: number;
  sheetWidth: number;
  sheetHeight: number;
  sheets: Node[];
  /** left, glyphWidth, charWidth */
  widths: [number, number, number][];
  maps: (
    | { method: 0; begin: number; end: number; base: number }
    | { method: 1; begin: number; end: number; table: number[] }
    | { method: 2; pairs: [number, number][] }
  )[];
  encoding?: number;
};

export type TtfSpec = {
  familyName: string;
  styleName?: string;
  version?: string;
  unitsPerEm: number;
  ascender: number;
  descender: number;
  lineGap: number;
  weightClass?: number;
  /** Each contour a list of [x, y]. */
  glyphs: { contours: [number, number][][]; advanceWidth: number }[];
  /** [code, glyph] */
  cmap: [number, number][];
};

export function ttfFont(f: TtfSpec) {
  return {
    ...f,
    glyphs: f.glyphs.map((g) => ({
      contours: g.contours.map((c) => c.map(([x, y]) => ({ x, y }))),
      advanceWidth: g.advanceWidth,
    })),
    cmap: new Map(f.cmap),
  };
}

export type RwsdSpec = {
  entries: { waveIndex: number; pitch?: number; notePitch?: number }[];
  waves: {
    encoding: number;
    sampleRate: number;
    sampleCount: number;
    channels: { data: Node; coefs?: number[]; hist1?: number; hist2?: number }[];
    looped?: boolean;
    loopStart?: number;
  }[];
};

export type BrsarSpec = {
  sounds: { name: string; fileId: number; index: number; soundType?: number; volume?: number }[];
  groups: { name: string; files: { fileId: number; header: Node; waveData: Node }[] }[];
};

/** Fixtures a golden file names by number (`{ fx }`), so that the damaged copies of one do not repeat it. */
export const fixtures: Node[] = [];

export function fixture(node: Node): Node {
  fixtures.push(node);
  return { fx: fixtures.length - 1 };
}

export function build(node: Node): Buffer {
  if ("gen" in node) {
    return gen(...node.gen);
  }
  if ("fx" in node) {
    return build(fixtures[node.fx]);
  }
  if ("hex" in node) {
    return Buffer.from(node.hex, "hex");
  }
  if ("mut" in node) {
    const b = Buffer.from(build(node.mut));
    for (const [pos, val] of node.muts) {
      if (pos < b.length) {
        b[pos] = val;
      }
    }
    return node.len === undefined ? b : b.subarray(0, node.len);
  }
  if ("concat" in node) {
    return Buffer.concat(node.concat.map(build));
  }
  if ("lz" in node) {
    return compressLz77(build(node.lz), node.ext);
  }
  if ("arc" in node) {
    return buildArc(
      node.arc,
      node.files.map((f) => ({ type: f.type, fileIndex: f.fileIndex, data: build(f.data) })),
    );
  }
  if ("u8" in node) {
    return buildU8(node.u8.map((f) => ({ path: f.path, data: build(f.data) })));
  }
  if ("tex0" in node) {
    return buildTex0(node.tex0[0], node.tex0[1], node.tex0[2], build(node.pixels));
  }
  if ("plt0" in node) {
    // The entries are the 16-bit numbers of the bytes.
    const bytes = build(node.entries);
    return buildPlt0(
      node.plt0,
      Array.from({ length: node.count }, (_, i) => bytes.readUInt16BE(i * 2)),
    );
  }
  if ("brres" in node) {
    return buildBrres(
      node.brres.map((t) => ({ name: t.name, tex0: build(t.data) })),
      node.palettes.map((p) => ({ name: p.name, plt0: build(p.data) })),
    );
  }
  if ("rfnt" in node) {
    const f = node.rfnt;
    return buildRfnt({
      ...f,
      sheets: f.sheets.map(build),
      widths: f.widths.map(([left, glyphWidth, charWidth]) => ({ left, glyphWidth, charWidth })),
    });
  }
  if ("rwsd" in node) {
    const built = buildRwsd(
      node.rwsd.entries,
      node.rwsd.waves.map((w) => ({ ...w, channels: w.channels.map((c) => ({ ...c, data: build(c.data) })) })),
    );
    return node.part === "header" ? built.header : built.waveData;
  }
  if ("brsar" in node) {
    return buildBrsar(
      node.brsar.sounds,
      node.brsar.groups.map((g) => ({
        name: g.name,
        files: g.files.map((f) => ({ fileId: f.fileId, header: build(f.header), waveData: build(f.waveData) })),
      })),
    );
  }
  if ("sawnd" in node) {
    return buildSawnd(
      node.sawnd,
      node.files.map((f) => ({ fileId: f.fileId, header: build(f.header), waveData: build(f.waveData) })),
    );
  }
  if ("ttf" in node) {
    return writeTtf(ttfFont(node.ttf));
  }
  if ("png" in node) {
    return encodePng(node.png[0], node.png[1], build(node.rgba));
  }
  return encodeWav(
    node.wav,
    node.channels.map((c) => Int16Array.from(c)),
  );
}

/** A few changed bytes and, one time in three, a cut: what a damaged file looks like. */
export function damage(r: ReturnType<typeof rng>, node: Node, length: number, headBytes = 0x60): Node {
  const muts: [number, number][] = [];
  const n = 1 + r.below(3);
  for (let i = 0; i < n; i++) {
    const pos = r.below(3) === 0 ? r.below(Math.max(1, length)) : r.below(Math.max(1, Math.min(length, headBytes)));
    muts.push([pos, r.pick([0, 1, 2, 4, 8, 0x10, 0x20, 0x40, 0x7f, 0x80, 0xff, r.below(256)])]);
  }
  return r.below(3) === 0 ? { mut: node, muts, len: r.below(length + 1) } : { mut: node, muts };
}

/** Writes the golden file: the fixtures, then one case a line. */
export function emit(all: unknown[]) {
  // Not kept: what ended in the machine having no memory for a buffer of the size a damaged header names
  // (gigabytes), which is no answer of the code's.
  const cases = all.filter((c) => !JSON.stringify(c).includes("Array buffer allocation failed"));
  const lines = [
    `{"fixtures":[`,
    fixtures.map((f) => JSON.stringify(f)).join(",\n"),
    `],"cases":[`,
    cases.map((c) => JSON.stringify(c)).join(",\n"),
    `]}`,
  ];
  // eslint-disable-next-line no-console
  console.log(lines.join("\n"));
}
