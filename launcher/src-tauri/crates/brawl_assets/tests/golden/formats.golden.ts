/**
 * What the original gives for the archive and texture formats (formats/lz77, gx, arc, u8, brres,
 * container): what its builders write, what its parsers read from that and from damaged copies of it
 * (the result, or the message of what was thrown). Each case names a function, its input as a fixture
 * (lib.ts `Node`) and the answer.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawl_assets/tests/golden/formats.golden.ts > src-tauri/crates/brawl_assets/tests/golden/formats.json
 */
/* eslint-disable no-bitwise */
import { parseArc } from "../../../../../src/brawl_assets/formats/arc";
import { decodeTex0, listBrresTextures, parseBrres } from "../../../../../src/brawl_assets/formats/brres";
import { findFonts, findTextures, kindOf, walk } from "../../../../../src/brawl_assets/formats/container";
import { decodeGx, decodePalette, gxImageSize, isPaletted } from "../../../../../src/brawl_assets/formats/gx";
import { decompress, detectCompression } from "../../../../../src/brawl_assets/formats/lz77";
import { parseU8 } from "../../../../../src/brawl_assets/formats/u8";
import type { Node } from "./lib";
import { attempt, build, damage, digest, emit, fixture, rng, tried } from "./lib";

const r = rng(20261213);
const cases: unknown[] = [];
const seed = () => r.next();

// --- lz77 ------------------------------------------------------------------------------------------------------
for (const n of [0, 1, 2, 3, 4, 17, 18, 19, 20, 100, 273, 274, 1000, 4095, 4096, 4097, 4200, 9000]) {
  for (const kind of [0, 2, 3, 6, 7]) {
    const data: Node = { gen: [kind, n, seed()] };
    for (const ext of [false, true]) {
      const node = fixture({ lz: data, ext });
      const c = build(node);
      cases.push({ fn: "compress", in: node, out: digest(c), kind: detectCompression(c), back: digest(decompress(c)) });
      for (let i = 0; i < 3; i++) {
        const bad = damage(r, node, c.length, 12);
        cases.push({ fn: "decompress", in: bad, out: attempt(() => decompress(build(bad))) });
      }
    }
  }
}
// Long runs: the extended format's 3- and 4-byte lengths.
for (const [kind, n] of [
  [2, 70000],
  [7, 40000],
  [0, 30000],
]) {
  const node: Node = { lz: { gen: [kind, n, seed()] }, ext: true };
  const c = build(node);
  cases.push({ fn: "compress", in: node, out: digest(c), kind: detectCompression(c), back: digest(decompress(c)) });
}
// Streams of any bytes under each of the three headers (and under none).
for (let i = 0; i < 400; i++) {
  const n = 4 + r.below(40);
  const size = r.below(4) === 0 ? 0 : r.below(80);
  const node: Node = {
    mut: { gen: [r.pick([0, 3, 4]), n, seed()] },
    muts: [
      [0, r.pick([0x10, 0x11, 0x30, 0x30, 0x00, 0x40])],
      [1, size],
      [2, 0],
      [3, 0],
      ...(size === 0
        ? ([
            [4, r.below(60)],
            [5, 0],
            [6, 0],
            [7, 0],
          ] as [number, number][])
        : []),
    ],
  };
  const b = build(node);
  cases.push({ fn: "decompress", in: node, kind: detectCompression(b), out: attempt(() => decompress(b)) });
}

// --- gx --------------------------------------------------------------------------------------------------------
const DIMS: [number, number][] = [
  [0, 0],
  [1, 1],
  [4, 4],
  [5, 3],
  [8, 8],
  [9, 8],
  [13, 21],
  [64, 32],
  [100, 37],
];
for (let format = 0; format < 16; format++) {
  cases.push({
    fn: "gxImageSize",
    format,
    paletted: isPaletted(format),
    out: DIMS.map(([w, h]) => tried(() => gxImageSize(format, w, h))),
  });
}
for (let format = 0; format < 4; format++) {
  for (const count of [0, 1, 2, 16, 300]) {
    for (const delta of [0, -1, 5]) {
      const data: Node = { gen: [3, Math.max(0, count * 2 + delta), seed()] };
      cases.push({
        fn: "decodePalette",
        format,
        count,
        in: data,
        out: attempt(() => decodePalette(build(data), format, count)),
      });
    }
  }
}
for (let format = 0; format < 16; format++) {
  for (const [w, h] of DIMS) {
    let size = 64;
    try {
      size = gxImageSize(format, w, h);
    } catch {
      // an unknown format: any data
    }
    for (const delta of [0, -1, 7]) {
      const data: Node = { gen: [r.pick([3, 3, 4, 5]), Math.max(0, size + delta), seed()] };
      const palettes: (null | { format: number; count: number; in: Node })[] = [null];
      if (isPaletted(format)) {
        for (const count of [3, format === 8 ? 16 : format === 9 ? 256 : 16384]) {
          palettes.push({ format: r.below(3), count, in: { gen: [3, count * 2, seed()] } });
        }
      }
      for (const palette of palettes) {
        cases.push({
          fn: "decodeGx",
          format,
          w,
          h,
          in: data,
          palette,
          out: attempt(() =>
            decodeGx(
              format,
              build(data),
              w,
              h,
              palette ? decodePalette(build(palette.in), palette.format, palette.count) : undefined,
            ),
          ),
        });
      }
    }
  }
}

// --- arc, u8, brres --------------------------------------------------------------------------------------------
const NAMES = ["a", "Tex", "MenSelmapIcon.01", "x.y", "café", "name with spaces", "N".repeat(60), ""];
const anyBytes = (max: number): Node => ({ gen: [r.pick([0, 3, 6]), r.below(max), seed()] });

function arcSpec(files: Node[]): Node {
  return {
    arc: r.pick(NAMES),
    files: files.map((data) => ({ type: r.below(12) - 1, fileIndex: r.below(8) === 0 ? -1 : r.below(40), data })),
  };
}

function u8Spec(files: Node[]): Node {
  const dirs = ["", "", "dir/", "dir/sub/", "other/", "dir/sub/deep/"];
  return { u8: files.map((data, i) => ({ path: `${r.pick(dirs)}${r.pick(["f", "tex", "b.bin"])}${i}`, data })) };
}

function brresSpec(): Node {
  const textures: { name: string; data: Node }[] = [];
  const palettes: { name: string; data: Node }[] = [];
  const n = r.below(5);
  for (let i = 0; i < n; i++) {
    const format = r.pick([0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 14, 7]);
    const [w, h] = r.pick(DIMS.slice(1, 8));
    let size = 32;
    try {
      size = gxImageSize(format, w, h);
    } catch {
      // unknown format
    }
    const name = `${r.pick(NAMES.slice(0, 6))}${i}`;
    textures.push({
      name,
      data: { tex0: [format, w, h], pixels: { gen: [3, r.below(6) === 0 ? r.below(size + 1) : size, seed()] } },
    });
    if (isPaletted(format) && r.below(4) !== 0) {
      const count = r.pick([2, 16, 256]);
      palettes.push({
        name,
        data: { plt0: r.below(3), count, entries: { gen: [3, count * 2, seed()] } },
      });
    }
  }
  if (r.below(4) === 0) {
    palettes.push({ name: "unused", data: { plt0: 1, count: 3, entries: { hex: "000100020003" } } });
  }
  return { brres: textures, palettes };
}

for (let i = 0; i < 40; i++) {
  const node = fixture(arcSpec(Array.from({ length: r.below(6) }, () => anyBytes(200))));
  const b = build(node);
  cases.push({ fn: "parseArc", in: node, built: digest(b), out: attempt(() => parseArc(b)) });
  for (let k = 0; k < 6; k++) {
    const bad = damage(r, node, b.length);
    cases.push({ fn: "parseArc", in: bad, out: attempt(() => parseArc(build(bad))) });
  }
}
for (let i = 0; i < 40; i++) {
  const node = fixture(u8Spec(Array.from({ length: r.below(7) }, () => anyBytes(120))));
  const b = build(node);
  cases.push({ fn: "parseU8", in: node, built: digest(b), out: attempt(() => parseU8(b)) });
  for (let k = 0; k < 6; k++) {
    const bad = damage(r, node, b.length);
    cases.push({ fn: "parseU8", in: bad, out: attempt(() => parseU8(build(bad))) });
  }
}
const textures = (b: Buffer) =>
  listBrresTextures(parseBrres(b)).map((t) => ({ ...t, decoded: tried(() => decodeTex0(t.tex, t.palette)) }));
for (let i = 0; i < 50; i++) {
  const node = fixture(brresSpec());
  const b = build(node);
  cases.push({ fn: "parseBrres", in: node, built: digest(b), out: attempt(() => parseBrres(b)) });
  cases.push({ fn: "textures", in: node, out: attempt(() => textures(b)) });
  for (let k = 0; k < 6; k++) {
    const bad = damage(r, node, b.length, 0x100);
    cases.push({ fn: "parseBrres", in: bad, out: attempt(() => parseBrres(build(bad))) });
    cases.push({ fn: "textures", in: bad, out: attempt(() => textures(build(bad))) });
  }
}

// --- container -------------------------------------------------------------------------------------------------
const font: Node = {
  mut: { gen: [3, 64, 5] },
  muts: [
    [0, 0x52],
    [1, 0x46],
    [2, 0x4e],
    [3, 0x54],
    [4, 0xfe],
    [5, 0xff],
  ],
};
function tree(depth: number): Node {
  const leaves: Node[] = [];
  const n = 1 + r.below(4);
  for (let i = 0; i < n; i++) {
    const kind = r.below(depth > 2 ? 4 : 7);
    let leaf: Node;
    if (kind === 0) {
      leaf = anyBytes(60);
    } else if (kind === 1) {
      leaf = font;
    } else if (kind <= 3) {
      leaf = brresSpec();
    } else {
      leaf = tree(depth + 1);
    }
    leaves.push(r.below(3) === 0 ? { lz: leaf, ext: r.below(2) === 0 } : leaf);
  }
  return r.below(2) === 0 ? arcSpec(leaves) : u8Spec(leaves);
}
const walked = (b: Buffer) => ({
  kind: kindOf(b),
  nodes: [...walk(b)],
  based: [...walk(b, "base")].map((n) => n.path),
  textures: findTextures(b).map((t) => ({ path: t.path, brresPath: t.brresPath, tex: t.tex, palette: t.palette })),
  fonts: findFonts(b),
});
for (let i = 0; i < 30; i++) {
  const inner = tree(0);
  const node = fixture(r.below(2) === 0 ? { lz: inner, ext: r.below(2) === 0 } : inner);
  const b = build(node);
  cases.push({ fn: "walk", in: node, built: digest(b), out: attempt(() => walked(b)) });
  for (let k = 0; k < 4; k++) {
    const bad = damage(r, node, b.length, 0x200);
    cases.push({ fn: "walk", in: bad, out: attempt(() => walked(build(bad))) });
  }
}

emit(cases);
