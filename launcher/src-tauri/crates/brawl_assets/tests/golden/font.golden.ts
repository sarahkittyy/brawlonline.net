/**
 * What the original gives for the fonts and pictures: formats/rfnt (its builder, parser, cells, sheets
 * and the Unicode of every code under every encoding), font/trace, font/ttf, font/convert and png.ts.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawl_assets/tests/golden/font.golden.ts > src-tauri/crates/brawl_assets/tests/golden/font.json
 */
/* eslint-disable no-bitwise */
import { convertRfnt } from "../../../../../src/brawl_assets/font/convert";
import { signedArea, simplify, traceContours } from "../../../../../src/brawl_assets/font/trace";
import { readTtf, ttfChecksum, writeTtf } from "../../../../../src/brawl_assets/font/ttf";
import { gxImageSize } from "../../../../../src/brawl_assets/formats/gx";
import type { RfntFont } from "../../../../../src/brawl_assets/formats/rfnt";
import {
  codeToUnicode,
  decodeSheet,
  glyphCell,
  glyphWidth,
  parseRfnt,
} from "../../../../../src/brawl_assets/formats/rfnt";
import { crc32, decodePng, encodePng } from "../../../../../src/brawl_assets/png";
import type { Node, RfntSpec, TtfSpec } from "./lib";
import { attempt, build, damage, digest, emit, f64s, fixture, rng, sha256, tried, ttfFont } from "./lib";

const r = rng(20261215);
const cases: unknown[] = [];
const seed = () => r.next();

// --- rfnt ------------------------------------------------------------------------------------------------------
function rfntSpec(): RfntSpec {
  const cellWidth = 3 + r.below(9);
  const cellHeight = 4 + r.below(10);
  const sheetRow = 1 + r.below(5);
  const sheetLine = 1 + r.below(4);
  const sheetFormat = r.pick([0, 0, 1, 2, 3, 5, 6]);
  const gutter = r.below(4) !== 0;
  const sheetWidth = sheetRow * (cellWidth + (gutter ? 1 : 0)) + r.below(3);
  const sheetHeight = sheetLine * (cellHeight + (gutter ? 1 : 0)) + r.below(3);
  const size = gxImageSize(sheetFormat, sheetWidth, sheetHeight);
  const sheetCount = 1 + r.below(3);
  const glyphs = 1 + r.below(sheetRow * sheetLine * sheetCount + 3);
  const maps: RfntSpec["maps"] = [];
  const nMaps = r.below(4);
  for (let i = 0; i < nMaps; i++) {
    const begin = r.pick([0x20, 0x41, 0x61, 0x80, 0xa1, 0x8140, 0x889f, 0x3041, 0xff00, 0xd7f8, 0xfff0]) + r.below(8);
    const end = Math.min(0xffff, begin + r.below(12));
    const method = r.below(3);
    if (method === 0) {
      maps.push({ method: 0, begin, end, base: r.below(Math.max(1, glyphs)) });
    } else if (method === 1) {
      const table = Array.from({ length: end - begin + 1 }, () =>
        r.below(5) === 0 ? 0xffff : r.below(Math.max(1, glyphs + 2)),
      );
      maps.push({ method: 1, begin, end, table });
    } else {
      const pairs = Array.from(
        { length: r.below(8) },
        () => [Math.min(0xffff, begin + r.below(40)), r.below(Math.max(1, glyphs + 2))] as [number, number],
      );
      maps.push({ method: 2, pairs });
    }
  }
  return {
    cellWidth,
    cellHeight,
    baseline: r.below(cellHeight + 1),
    ascent: r.below(4) === 0 ? 0 : r.below(cellHeight + 1),
    lineFeed: cellHeight + r.below(4) - 1,
    sheetFormat,
    sheetRow,
    sheetLine,
    sheetWidth,
    sheetHeight,
    sheets: Array.from({ length: sheetCount }, () => ({ gen: [r.pick([3, 7, 7, 2, 0]), size, seed()] } as Node)),
    widths: Array.from(
      { length: glyphs },
      () => [r.below(5) - 2, r.below(cellWidth + 3), r.below(cellWidth + 5) - 1] as [number, number, number],
    ),
    maps,
    ...(r.below(2) === 0 ? { encoding: r.below(4) } : {}),
  };
}
const GLYPHS = [0, 1, 2, 5, 17, 1000];
const parsed = (b: Buffer) => {
  const f = parseRfnt(b);
  return {
    font: f,
    cells: GLYPHS.map((g) => [glyphCell(f, g), glyphWidth(f, g)]),
    sheets: f.sheets.map((_, i) => tried(() => decodeSheet(f, i))),
    codes: [...f.codeToGlyph.keys()].map((c) => codeToUnicode(f, c)),
  };
};
const fonts: Node[] = [];
for (let i = 0; i < 50; i++) {
  const node = fixture({ rfnt: rfntSpec() });
  fonts.push(node);
  const b = build(node);
  cases.push({ fn: "rfnt", in: node, built: digest(b), out: attempt(() => parsed(b)) });
  for (let k = 0; k < 8; k++) {
    const bad = damage(r, node, b.length, 0xa0);
    cases.push({ fn: "rfnt", in: bad, out: attempt(() => parsed(build(bad))) });
  }
}
// The Unicode of every code, under every encoding (2 is Shift-JIS, by the TextDecoder of the launcher's Electron).
const anyFont = parseRfnt(build(fonts[0]));
for (const encoding of [0, 1, 2, 3, 4]) {
  const table = Buffer.alloc(0x10000 * 4);
  let mapped = 0;
  for (let code = 0; code < 0x10000; code++) {
    const u = codeToUnicode({ ...anyFont, encoding } as RfntFont, code);
    table.writeUInt32LE(u === null ? 0xffffffff : u, code * 4);
    mapped += u === null ? 0 : 1;
  }
  cases.push({ fn: "codeToUnicode", encoding, mapped, sha256: sha256(table) });
}

// --- trace -----------------------------------------------------------------------------------------------------
const flat = (c: { x: number; y: number }[]) => c.flatMap((p) => [p.x, p.y]);
for (let i = 0; i < 300; i++) {
  const w = 1 + r.below(14);
  const h = 1 + r.below(14);
  const binary = r.below(3) === 0;
  const short = r.below(25) === 0 ? 1 + r.below(w * h) : 0;
  const data: Node = { gen: [r.pick([3, 3, 7, 7, 2, 0, 5]), w * h - short, seed()] };
  const threshold = r.pick([0.5, 0.5, 0.5, 0.3, 0.75, 0, 1, 0.06]);
  const bytes = build(data);
  const coverage = Float32Array.from(bytes, (v) => (binary ? (v > 127 ? 1 : 0) : v / 255));
  const contours = traceContours(coverage, w, h, threshold);
  cases.push({
    fn: "trace",
    w,
    h,
    binary,
    threshold,
    in: data,
    lengths: contours.map((c) => c.length),
    points: digest(f64s(contours.flatMap(flat))),
    areas: digest(f64s(contours.map(signedArea))),
    simplified: [0.06, 0.5, 0, 2].map((tolerance) => {
      const s = contours.map((c) => simplify(c, tolerance));
      return { lengths: s.map((c) => c.length), points: digest(f64s(s.flatMap(flat))) };
    }),
  });
}

// --- ttf -------------------------------------------------------------------------------------------------------
function ttfSpec(): TtfSpec {
  const coord = () => {
    const k = r.below(12);
    if (k === 0) {
      return r.below(90000) - 45000;
    }
    if (k === 1) {
      return (r.below(4000) - 2000) / 2;
    }
    if (k === 2) {
      return (r.below(4000) - 2000) / 4;
    }
    return k < 6 ? r.below(400) - 200 : r.below(3000) - 1000;
  };
  const glyphs = Array.from({ length: 1 + r.below(12) }, () => ({
    contours: Array.from({ length: r.below(4) }, () => {
      const n = r.below(9);
      const pts: [number, number][] = [];
      let x = coord();
      let y = coord();
      for (let i = 0; i < n; i++) {
        // Often a step along one axis, or none: the short and the repeated forms of a point.
        const step = r.below(5);
        if (step === 0) {
          x = coord();
          y = coord();
        } else if (step === 1) {
          x += r.below(600) - 300;
        } else if (step === 2) {
          y += r.below(600) - 300;
        } else if (step === 3) {
          x += r.below(200) - 100;
          y += r.below(200) - 100;
        }
        pts.push([x, y]);
      }
      return pts;
    }),
    advanceWidth: r.pick([0, 64, 448, 1000, 700.5, -64, 70000, r.below(2000)]),
  }));
  const cmap: [number, number][] = [];
  const n = r.below(30);
  let code = r.pick([0x20, 0x30, 0x41, 0xa0, 0x3041]);
  let glyph = r.below(glyphs.length);
  for (let i = 0; i < n; i++) {
    const step = r.below(6);
    if (step === 0) {
      code = r.pick([0x20, 0x48, 0x78, 0x100, 0x3041, 0xfffe, 0xffff, 0x10000, 0x1f600]) + r.below(4);
      glyph = r.below(glyphs.length + (r.below(10) === 0 ? 3 : 0));
    } else if (step === 1) {
      code += 1 + r.below(5);
      glyph = r.below(glyphs.length);
    } else {
      code += 1;
      glyph += step === 2 ? 0 : 1;
    }
    cmap.push([code, glyph]);
  }
  const unitsPerEm = r.pick([512, 896, 1000, 2048]);
  return {
    familyName: r.pick(["Test", "Brawl Menu", "café font", "名前", ""]),
    ...(r.below(3) === 0 ? { styleName: r.pick(["Bold", "Regular", "It al-ic"]) } : {}),
    ...(r.below(3) === 0 ? { version: "Version 2.5" } : {}),
    unitsPerEm,
    ascender: r.below(unitsPerEm),
    descender: -r.below(unitsPerEm / 2),
    lineGap: r.below(200),
    ...(r.below(2) === 0 ? { weightClass: r.pick([400, 700, 300, 900]) } : {}),
    glyphs,
    cmap,
  };
}
const CODES = [0, 0x20, 0x21, 0x41, 0x48, 0x78, 0x79, 0xa0, 0x100, 0x3041, 0x3042, 0xfffe, 0xffff];
const read = (b: Buffer, glyphs: number, codes: number[]) => {
  const t = readTtf(b);
  return {
    tables: t.tables,
    unitsPerEm: t.unitsPerEm,
    numGlyphs: t.numGlyphs,
    familyName: t.familyName,
    checksum: ttfChecksum(b),
    glyphs: Array.from({ length: glyphs }, (_, g) =>
      tried(() => {
        const contours = t.contours(g);
        return { advance: t.advance(g), lengths: contours.map((c) => c.length), points: f64s(contours.flatMap(flat)) };
      }),
    ),
    codes: codes.map((c) => tried(() => t.glyphFor(c))),
  };
};
for (let i = 0; i < 120; i++) {
  const spec = ttfSpec();
  const node = fixture({ ttf: spec });
  const codes = [...CODES, ...spec.cmap.map(([c]) => c & 0xffff)];
  const written = tried(() => writeTtf(ttfFont(spec)));
  if ("error" in written) {
    cases.push({ fn: "writeTtf", font: spec, out: written });
    continue;
  }
  const b = build(node);
  cases.push({
    fn: "ttf",
    in: node,
    glyphs: spec.glyphs.length + 2,
    codes,
    built: digest(b),
    out: attempt(() => read(b, spec.glyphs.length + 2, codes)),
  });
  for (let k = 0; k < 4; k++) {
    const bad = damage(r, node, b.length, 0x200);
    cases.push({
      fn: "ttf",
      in: bad,
      glyphs: spec.glyphs.length + 2,
      codes: CODES,
      out: attempt(() => read(build(bad), spec.glyphs.length + 2, CODES)),
    });
  }
}
cases.push({
  fn: "writeTtf",
  font: { ...ttfSpec(), glyphs: [] },
  out: tried(() => writeTtf(ttfFont({ ...ttfSpec(), glyphs: [] }))),
});

// --- convert ---------------------------------------------------------------------------------------------------
for (const [i, node] of fonts.entries()) {
  const family = r.pick(["Brawl Menu", "T", "café", 'Font "quoted"']);
  const threshold = r.below(3) === 0 ? r.pick([0.3, 0.75]) : undefined;
  const weightClass = r.below(3) === 0 ? 700 : undefined;
  const named = r.below(3) === 0;
  cases.push({
    fn: "convert",
    in: node,
    family,
    threshold,
    weightClass,
    named,
    out: attempt(() => {
      const c = convertRfnt(parseRfnt(build(node)), {
        family,
        threshold,
        weightClass,
        ...(named ? { sheetFileName: (n: number) => `fonts/f${i}_${n}.png` } : {}),
      });
      const metrics = Buffer.from(JSON.stringify(c.metrics), "utf8");
      return {
        ttf: c.ttf,
        sheets: c.sheets,
        metrics: process.env.GOLDEN_FULL ? metrics.toString("utf8") : digest(metrics),
        glyphCount: c.glyphCount,
      };
    }),
    name: named ? `fonts/f${i}_` : undefined,
  });
}

// --- png -------------------------------------------------------------------------------------------------------
for (let i = 0; i < 40; i++) {
  const data: Node = { gen: [r.below(8), r.below(3000), seed()] };
  const start = r.below(5) === 0 ? r.next() : 0;
  cases.push({ fn: "crc32", in: data, start, out: crc32(build(data), start) });
}
const SIZES: [number, number][] = [
  [0, 0],
  [1, 1],
  [3, 2],
  [16, 16],
  [64, 64],
  [100, 37],
  [256, 256],
  [1024, 64],
  [44, 44],
  [128, 128],
];
for (const [w, h] of SIZES) {
  for (const kind of [0, 2, 3, 4, 5, 7]) {
    const data: Node = { gen: [kind, w * h * 4, seed()] };
    const png = encodePng(w, h, build(data));
    const back = decodePng(png);
    cases.push({
      fn: "encodePng",
      w,
      h,
      in: data,
      out: { ok: digest(png) },
      back: [back.width, back.height, digest(back.rgba)],
    });
  }
}
for (const [w, h, n] of [
  [2, 2, 3],
  [1, 1, 5],
  [0, 4, 1],
  [3, 3, 0],
]) {
  const data: Node = { gen: [3, n, seed()] };
  cases.push({ fn: "encodePng", w, h, in: data, out: tried(() => encodePng(w, h, build(data))) });
}

emit(cases);
