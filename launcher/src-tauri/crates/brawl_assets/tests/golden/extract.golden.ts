/**
 * What the original gives for the launcher's look (catalog.ts, sources.ts, sounds.ts, items.ts, stages.ts,
 * extract.ts): the catalog's tables, the names made from them, the sources over folders, FAT images and a
 * DolphinTool that is a function here, and whole extractions from made-up discs and cards (every file written, the
 * manifest's text, the progress told), followed by manifests changed by hand and filled in again, and by the card's
 * files kept.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawl_assets/tests/golden/extract.golden.ts > src-tauri/crates/brawl_assets/tests/golden/extract.json
 *
 * The scratch folder's path is "<tmp>" in the file, and the time of an extraction is held still.
 */
/* eslint-disable no-bitwise, no-await-in-loop, no-extend-native, no-restricted-syntax, @typescript-eslint/no-explicit-any */
import fs from "fs";
import os from "os";
import path from "path";

import {
  BRSAR_FILE,
  FONT_ROLES,
  parseStockTextureName,
  SOUND_ROLES,
  STOCK_CHARACTERS,
  STOCK_FILES,
  stockTextureName,
  TEXTURE_ROLES,
} from "../../../../../src/brawl_assets/catalog";
import {
  extractBrawlAssets,
  extractMissingSounds,
  keepSdFiles,
  readManifest,
  soundsOutdated,
} from "../../../../../src/brawl_assets/extract";
import { GxFormat, gxImageSize } from "../../../../../src/brawl_assets/formats/gx";
import { sawndPath } from "../../../../../src/brawl_assets/formats/sawnd";
import { extractItemIcons, ITEM_ICON_ARCHIVE, itemIconTexture } from "../../../../../src/brawl_assets/items";
import type { GameFileSource } from "../../../../../src/brawl_assets/sources";
import {
  DiscFolderSource,
  DiscIsoSource,
  PPLUS_ROOT,
  readLayered,
  resolveDiscRoot,
  sdNameVariants,
  SdSource,
} from "../../../../../src/brawl_assets/sources";
import { extractStageIcons, STAGE_ICON_ARCHIVE } from "../../../../../src/brawl_assets/stages";
import type { Node as FatNode } from "../../../../../src/brawl_assets/testing/fat_image";
import { buildFat } from "../../../../../src/brawl_assets/testing/fat_image";
import type { Node } from "./lib";
import { build, damage, emit, rng, sha256, toJson } from "./lib";

const r = rng(20261216);
const cases: any[] = [];
const seed = () => r.next();
const chance = (n: number) => r.below(n) === 0;

// (Written this way for the linter: a byte order mark and a no-break space.)
const BOM = String.fromCharCode(0xfeff);
const NBSP = String.fromCharCode(0xa0);
const FIXED = "2026-12-15T10:30:44.000Z";
Date.prototype.toISOString = () => FIXED;

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "brawl-extract-golden-"));
const at = (rel: string) => path.join(tmp, ...rel.split("/").filter(Boolean));
/** A text with the scratch folder's path taken out, as it is written and as JSON has it. */
const scrub = (s: string) => s.split(JSON.stringify(tmp).slice(1, -1)).join("<tmp>").split(tmp).join("<tmp>");
const message = (e: unknown) => scrub(e instanceof Error ? e.message : String(e));
/** A long text as its SHA-256 (GOLDEN_FULL=1 writes all of them out). */
const long = (text: string) =>
  text.length > 300 && !process.env.GOLDEN_FULL
    ? { sha256: sha256(Buffer.from(text, "utf8")), size: text.length }
    : text;
const bytes = (b: Uint8Array | null) => (b ? { sha256: sha256(b), size: b.length } : null);

async function tried(f: () => unknown): Promise<unknown> {
  try {
    return { ok: await f() };
  } catch (e) {
    return { error: message(e) };
  }
}

function write(file: string, data: Buffer | string) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, data);
}

/** Every file under a folder: [path with slashes, SHA-256, size], in the order of the paths. */
function listing(dir: string): unknown {
  const out: [string, string, number][] = [];
  const walk = (d: string, rel: string) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = rel ? `${rel}/${e.name}` : e.name;
      if (e.isDirectory()) {
        walk(path.join(d, e.name), p);
      } else {
        const b = fs.readFileSync(path.join(d, e.name));
        // (The manifest has the scratch folder's path in it: its text is looked at apart.)
        out.push(p === "manifest.json" ? [p, "", 0] : [p, sha256(b), b.length]);
      }
    }
  };
  if (!fs.existsSync(dir)) {
    return null;
  }
  walk(dir, "");
  return out.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
}

// --- the catalog -------------------------------------------------------------------------------------------------
cases.push({
  fn: "catalog",
  out: toJson({
    textures: TEXTURE_ROLES.map((t) => ({
      ...t,
      optional: !!t.optional,
      slice: t.slice ?? null,
      candidates: t.candidates.map((c) => ({ ...c, width: c.width ?? null, height: c.height ?? null })),
    })),
    fonts: FONT_ROLES.map((f) => ({ ...f, optional: !!f.optional, weightClass: f.weightClass ?? null })),
    sounds: SOUND_ROLES.map((s) => ({ ...s, optional: !!s.optional })),
    stocks: STOCK_CHARACTERS.map((s) => ({ ...s, pplusOnly: !!s.pplusOnly, discOnly: !!s.discOnly })),
    stockFiles: STOCK_FILES,
    brsar: BRSAR_FILE,
    itemArchive: ITEM_ICON_ARCHIVE,
    stageArchive: STAGE_ICON_ARCHIVE,
    pplusRoot: PPLUS_ROOT,
    itemTextures: Array.from({ length: 110 }, (_, i) => itemIconTexture(i)),
  }),
});

// --- names -------------------------------------------------------------------------------------------------------
{
  const made: string[] = [];
  const out: unknown[] = [];
  for (const origin of ["sd", "disc"] as const) {
    for (const id of [0, 1, 5, 9, 19, 20, 45, 66, 99, 100, 199, 200, 1234]) {
      for (const costume of [0, 1, 2, 9, 10, 49, 50, 51, 100]) {
        const name = stockTextureName(origin, id, costume);
        made.push(name);
        out.push([origin, id, costume, name]);
      }
    }
  }
  cases.push({ fn: "stockTextureName", out });
  const names = [...new Set(made)].concat(
    [
      "",
      "InfStc.",
      "InfStc.1",
      "InfStc.12",
      "InfStc.00000",
      "infstc.0011",
      "InfStc.0011 ",
      " InfStc.011",
      "InfStc.01a",
    ],
    ["InfStc.-011", "InfStc.0011\n", "InfStc.٠٠١١", "InfStc.99999999999999999999", "XInfStc.011", "InfStc.1.5"],
  );
  cases.push({
    fn: "parseStockTextureName",
    in: names,
    out: names.map((n) => [toJson(parseStockTextureName("sd", n)), toJson(parseStockTextureName("disc", n))]),
  });
  const rels = [
    "menu2/mu_menumain_en.pac",
    "/menu/common/StockFaceTex_en.brres",
    "system/font/font_latin1.arc",
    "",
    "/",
    "\\\\a\\b_EN.pac",
    "a_en",
    "a_en.",
    "_en.pac",
    "a_en.pac/b",
    "a_en.pac/b_fr.x",
    "a_xx.pac",
    "a_Jp.PAC",
    "a_en.b.c",
    "a_en_us.pac",
    "a.b_de.pac",
    "dir_en.d/file",
    "é_it.päc",
    "a_sp.",
    "a_us.p/c",
    "a__en.pac",
    "a_en..pac",
    "///x_de.y",
    "a_en.pac\n",
    "a_en\n.pac",
  ];
  cases.push({ fn: "sdNameVariants", in: rels, out: rels.map((p) => sdNameVariants(p)) });
}

// --- made-up game files ------------------------------------------------------------------------------------------
const FORMATS = [GxFormat.IA4, GxFormat.IA4, GxFormat.I4, GxFormat.I8, GxFormat.IA8, GxFormat.RGB565];
const COLOUR = [GxFormat.RGB5A3, GxFormat.RGBA8, GxFormat.CMPR, GxFormat.C4, GxFormat.C8];
type Named = { name: string; data: Node };

function brres(list: [string, number, number, number?][]): Node {
  const textures: Named[] = [];
  const palettes: Named[] = [];
  for (const [name, w, h, fixed] of list) {
    const format = fixed ?? r.pick([...FORMATS, ...COLOUR]);
    const kind = format === GxFormat.RGBA8 ? r.pick([3, 5, 1]) : r.pick([3, 1, 7]);
    textures.push({ name, data: { tex0: [format, w, h], pixels: { gen: [kind, gxImageSize(format, w, h), seed()] } } });
    if ((format === GxFormat.C4 || format === GxFormat.C8) && !chance(40)) {
      const count = format === GxFormat.C4 ? 16 : 256;
      palettes.push({ name, data: { plt0: r.below(3), count, entries: { gen: [3, count * 2, seed()] } } });
    }
  }
  return { brres: textures, palettes };
}

const maybeLz = (n: Node): Node => (chance(3) ? { lz: n, ext: chance(4) } : n);
const maybeDamaged = (n: Node): Node => (chance(9) ? damage(r, n, build(n).length, 0x80) : n);
const arc = (name: string, files: [number, Node][], type = 1): Node => ({
  arc: name,
  files: files.map(([fileIndex, data]) => ({ type, fileIndex, data: maybeLz(data) })),
});
/** The texture a role looks for, now and then of another size (which the role does not take). */
const sized = (name: string, w: number, h: number): [string, number, number] =>
  chance(7) ? [name, w / 2, h] : [name, w, h];

function menumain(sd: boolean): Node {
  const files: [number, Node][] = [];
  if (!chance(4)) {
    files.push([0, brres([sized("MenSelmapCursorPly.1", 32, 24), ["other", 8, 8]])]);
  }
  if (!chance(3)) {
    files.push([2, brres([sized("MenSelchrEntryW01", 32, 24)])]);
  }
  if (!chance(3)) {
    files.push([4, brres([sized("MenCmn00", 48, 48)])]);
  }
  if (chance(4)) {
    files.push([7, brres([["MenCmn00", 48, 48]])]);
  }
  if (!chance(3)) {
    files.push([
      13,
      { arc: "inner", files: [{ type: 3, fileIndex: 9, data: brres([["MenSelchrEntryW01b", 40, 32]]) }] },
    ]);
  }
  if (sd && !chance(4)) {
    const icons: [string, number, number, number?][] = [];
    for (let i = 0; i < 56; i++) {
      if (chance(3)) {
        icons.push([itemIconTexture(i), r.pick([8, 16]), r.pick([8, 16]), r.pick([GxFormat.I8, GxFormat.RGB5A3])]);
      }
    }
    files.push([14, brres(icons)]);
  }
  return maybeDamaged(maybeLz(arc("mu_menumain", files)));
}

function selchar(): Node {
  const files: [number, Node][] = [];
  if (!chance(3)) {
    files.push([30, brres([sized("MenSelchrEntryW01", 32, 24)])]);
  }
  if (!chance(3)) {
    files.push([60, brres([sized("MenCmn00", 48, 48)])]);
  }
  return maybeDamaged(maybeLz(arc("sc_selcharacter", files)));
}

function selmap(): Node {
  const files: [number, Node][] = [];
  if (!chance(4)) {
    files.push([
      20,
      brres([
        [chance(5) ? "bg_other" : "bg_gradient", chance(6) ? 8 : 4, 64, GxFormat.RGBA8],
        ["bg_grid", chance(6) ? 16 : 32, 32, GxFormat.I4],
      ]),
    ]);
  }
  if (!chance(4)) {
    const icons: [string, number, number, number?][] = [];
    for (let i = 0; i < 100; i++) {
      if (chance(3)) {
        const size = r.pick([8, 8, 8, 4, 16]);
        icons.push([`MenSelmapIcon.${String(i).padStart(2, "0")}`, size, size, r.pick([GxFormat.I8, GxFormat.CMPR])]);
      }
    }
    files.push([80, brres(icons)]);
  }
  return maybeDamaged(maybeLz(arc("sc_selmap", files)));
}

function font(): Node {
  const glyphs = 1 + r.below(4);
  return {
    rfnt: {
      cellWidth: 6,
      cellHeight: 8,
      baseline: 5 + r.below(3),
      ascent: 7,
      lineFeed: 9,
      sheetFormat: GxFormat.I4,
      sheetRow: 2,
      sheetLine: 2,
      sheetWidth: 16,
      sheetHeight: 24,
      sheets: [{ gen: [r.pick([3, 7, 0]), 192, seed()] }],
      widths: Array.from({ length: glyphs }, () => [r.below(3) - 1, r.below(7), 1 + r.below(8)]),
      maps: [{ method: 0, begin: 0x41, end: 0x41 + glyphs - 1, base: 0 }],
    },
  };
}
const fontFile = (): Node => maybeDamaged(maybeLz(font()));
const fontArc = (indices: number[]): Node =>
  maybeDamaged(
    maybeLz(
      arc(
        "common",
        indices.filter(() => !chance(4)).map((i) => [i, font()]),
      ),
    ),
  );

function stocks(origin: "sd" | "disc"): Node {
  const list: [string, number, number, number?][] = [];
  for (const ch of STOCK_CHARACTERS) {
    if (chance(3)) {
      for (const costume of [1, 2, 3, 7, 0].filter((c) => c === 1 || chance(3))) {
        const size = chance(6) ? 8 : 32;
        list.push([
          stockTextureName(origin, ch.id, costume),
          size,
          size,
          r.pick([GxFormat.C4, GxFormat.RGB5A3, GxFormat.IA4]),
        ]);
      }
    }
  }
  if (chance(2)) {
    list.push(["Other", 32, 32, GxFormat.I4], ["InfStc.9999", 32, 32, GxFormat.I4]);
  }
  return maybeDamaged(brres(list));
}

const int16 = () => r.below(4096) - 2048;
function rwsd() {
  const encoding = r.pick([1, 1, 0, 2]);
  const sampleCount = chance(8) ? 0 : 1 + r.below(300);
  const size = encoding === 0 ? sampleCount : encoding === 1 ? sampleCount * 2 : Math.ceil(sampleCount / 14) * 8;
  return {
    entries: [{ waveIndex: 0, ...(chance(3) ? { pitch: r.pick([1, 2, 0.5, 0]) } : {}) }],
    waves: [
      {
        encoding,
        sampleRate: r.pick([8000, 22050, 32000, 44100]),
        sampleCount,
        channels: Array.from({ length: 1 + r.below(2) }, () => ({
          data: { gen: [3, size, seed()] } as Node,
          ...(encoding === 2 ? { coefs: Array.from({ length: 16 }, int16) } : {}),
        })),
      },
    ],
  };
}
const rwsdFile = (fileId: number) => {
  const spec = rwsd();
  return { fileId, header: { rwsd: spec, part: "header" } as Node, waveData: { rwsd: spec, part: "waveData" } as Node };
};
const SOUND_NAMES = [...new Set(SOUND_ROLES.flatMap((role) => role.candidates.map((c) => c.sound)))];

function brsar(): Node {
  const groups = 1 + r.below(3);
  const names = ["snd_se_common_unrelated", ...SOUND_NAMES.filter(() => !chance(5))];
  return maybeDamaged({
    brsar: {
      sounds: names.map((name) => ({ name, fileId: r.below(groups + (chance(8) ? 1 : 0)), index: chance(10) ? 1 : 0 })),
      groups: Array.from({ length: groups }, (_, g) => ({ name: `snd_group_${g}`, files: [rwsdFile(g)] })),
    },
  });
}
const sawnd = (group: number): Node =>
  maybeDamaged({ sawnd: chance(6) ? group + 1 : group, files: [rwsdFile(chance(6) ? group + 1 : group)] });

type Files = [string, Node][];
type World = { disc: Files; layout: string; sd: Files | null; sdKind: "folder" | "fat16" | "fat32" };

function world(): World {
  const disc: Files = [];
  const put = (list: Files, p: number, rel: string, make: () => Node) => {
    if (r.below(100) < p) {
      list.push([rel, make()]);
    }
  };
  put(disc, 75, "menu2/mu_menumain_en.pac", () => menumain(false));
  put(disc, 50, "menu2/sc_selcharacter_en.pac", selchar);
  put(disc, 60, "system/font/font_latin1.arc", fontFile);
  put(disc, 50, "system/font/font_hira.brfnt", fontFile);
  put(disc, 50, "system/font/font_melee.brfnt", fontFile);
  put(disc, 40, "system/common3_en.pac", () => fontArc([9]));
  put(disc, 40, "system/common2_en.pac", () => fontArc([9, 10]));
  put(disc, 75, STOCK_FILES.disc.file, () => stocks("disc"));
  put(disc, 80, BRSAR_FILE, brsar);
  let sd: Files | null = null;
  if (!chance(3)) {
    sd = [];
    put(sd, 70, "menu2/mu_menumain.pac", () => menumain(true));
    put(sd, 40, "menu2/sc_selcharacter.pac", selchar);
    put(sd, 70, "menu2/sc_selmap.pac", selmap);
    put(sd, 40, "system/common3.pac", () => fontArc([9]));
    put(sd, 40, "system/common2.pac", () => fontArc([9, 10]));
    put(sd, 70, STOCK_FILES.sd.file, () => stocks("sd"));
    put(sd, 15, BRSAR_FILE, brsar);
    for (let g = 0; g < 3; g++) {
      put(sd, 40, sawndPath(g), () => sawnd(g));
    }
  }
  return {
    disc,
    layout: r.pick(["DATA/files", "DATA/files", "files", ""]),
    sd,
    sdKind: r.pick(["folder", "folder", "fat16", "fat16", "fat16", "fat32"]),
  };
}

/** The card's tree for buildFat: folders in the order their first file comes. */
function fatTree(files: Files): FatNode[] {
  const root: FatNode[] = [];
  for (const [rel, node] of files) {
    const parts = [...PPLUS_ROOT.split("/").filter(Boolean), ...rel.split("/")];
    let level = root;
    for (const name of parts.slice(0, -1)) {
      let dir = level.find((n) => n.name === name && n.children);
      if (!dir) {
        dir = { name, children: [] };
        level.push(dir);
      }
      level = dir.children!;
    }
    level.push({ name: parts[parts.length - 1], data: build(node) });
  }
  return root;
}

/** Writes a world under a folder of the scratch one: the disc's folder, and the card's folder or image. */
function materialise(w: World, dir: string) {
  const discPath = at(`${dir}/disc`);
  fs.mkdirSync(path.join(discPath, ...w.layout.split("/").filter(Boolean), "system"), { recursive: true });
  for (const [rel, node] of w.disc) {
    write(path.join(discPath, ...w.layout.split("/").filter(Boolean), ...rel.split("/")), build(node));
  }
  let sdPath: string | undefined;
  if (w.sd && w.sdKind === "folder") {
    sdPath = at(`${dir}/sd`);
    fs.mkdirSync(sdPath, { recursive: true });
    for (const [rel, node] of w.sd) {
      write(path.join(sdPath, ...PPLUS_ROOT.split("/").filter(Boolean), ...rel.split("/")), build(node));
    }
  } else if (w.sd) {
    sdPath = at(`${dir}/sd.raw`);
    write(sdPath, buildFat({ fat: w.sdKind === "fat32" ? 32 : 16, partitioned: chancePart(w), tree: fatTree(w.sd) }));
  }
  return { discPath, sdPath };
}
// Whether the image has a partition table is the world's too: from the count of its files.
const chancePart = (w: World) => (w.disc.length + (w.sd?.length ?? 0)) % 2 === 0;

// --- manifests changed by hand -----------------------------------------------------------------------------------
const ODD = [0, "", null, false, [], "x", 5, {}, true, [1], [null], { "chat-message": 3 }];
function changed(text: string): string {
  if (chance(7)) {
    return r.pick([
      "",
      "[1]",
      "null",
      "{",
      `${BOM}${text}`,
      '{"schemaVersion":1}',
      '{"schemaVersion":1.0,"x":[1.0,-0,1e21,12345678901234567890,0.1,1e-7,-1.5e300,"\\u00e9\\ud83d\\ude00\\u2028\\u0007<"],"schemaVersion":1,"10":1,"9":{"b":1,"2":2,"1":3,"01":4,"4294967295":5,"4294967294":6,"-1":7}}',
      '{"schemaVersion":"1"}',
      '{"schemaVersion":2,"sounds":{}}',
    ]);
  }
  const m = JSON.parse(text);
  const n = 1 + r.below(3);
  for (let i = 0; i < n; i++) {
    const what = r.below(12);
    if (what < 4) {
      delete m[r.pick(["sounds", "sounds", "items", "stages", "missing", "warnings"])];
    } else if (what === 4) {
      m.sounds = r.pick(ODD);
    } else if (what === 5) {
      const role = r.pick(SOUND_ROLES);
      m.sounds = {
        ...m.sounds,
        [role.role]: r.pick([{ sound: "snd_old" }, { sound: role.candidates[1].sound }, 7, "x", null, { sound: 3 }]),
      };
    } else if (what === 6) {
      m.missing = r.pick([
        ...ODD,
        "sound:chat-message sound:invite",
        ["sound:invite", "x", "sound:chat-message"],
        ["sound:invite"],
      ]);
    } else if (what === 7) {
      m.warnings = r.pick([...ODD, ["sound x", "kept", "sound"], ["sounds"]]);
    } else if (what === 8) {
      m[r.pick(["items", "stages"])] = r.pick(ODD);
    } else if (what === 9) {
      m.items = { 10: { file: "a", name: "b" }, 2: 1, b: 1, "01": 2, 4294967295: 3, 4294967294: 4 };
    } else if (what === 10) {
      delete m.sounds?.[r.pick(SOUND_ROLES).role];
      if (chance(2)) {
        m.missing = (m.missing ?? []).filter?.((x: string) => !`${x}`.startsWith("sound:")) ?? m.missing;
      }
    } else {
      m[r.pick(["7", "extra", "-1"])] = r.pick(ODD);
    }
  }
  return JSON.stringify(m);
}

async function main() {
  // --- whole extractions ---------------------------------------------------------------------------------------
  for (let i = 0; i < 70; i++) {
    const w = world();
    const dir = `w${i}`;
    const { discPath, sdPath } = materialise(w, dir);
    const disc = { kind: "folder" as const, path: discPath };
    const cacheDir = at(`${dir}/cache`);
    const allCostumes = chance(3);
    const progress: string[] = [];
    const run: any = { fn: "extract", in: w, allCostumes };
    let text: string | null = null;
    try {
      const manifest = await extractBrawlAssets({
        disc,
        sdRawPath: sdPath,
        cacheDir,
        allCostumes,
        onProgress: (done, total, label) => progress.push(`${done}/${total} ${label}`),
      });
      text = fs.readFileSync(path.join(cacheDir, "manifest.json"), "utf8");
      run.out = {
        manifest: long(scrub(text)),
        returned: JSON.stringify(manifest, null, 2) === text,
        readBack: JSON.stringify(await readManifest(cacheDir), null, 2) === text,
        outdated: soundsOutdated(manifest),
      };
    } catch (e) {
      run.out = { error: message(e) };
    }
    run.out.progress = long(progress.join("\n"));
    run.out.files = listing(cacheDir);
    // The card's files kept, with the disc or without.
    if (sdPath && chance(2)) {
      const withDisc = chance(2);
      const destDir = at(`${dir}/kept`);
      if (chance(3)) {
        write(path.join(destDir, "old", "file.bin"), "old");
      }
      if (chance(3)) {
        write(path.join(`${destDir}.partial`, "left.bin"), "left");
      }
      run.keep = { withDisc, had: listing(destDir), partial: listing(`${destDir}.partial`) };
      run.keep.out = await tried(() => keepSdFiles({ disc: withDisc ? disc : undefined, sdRawPath: sdPath, destDir }));
      run.keep.files = listing(destDir);
      run.keep.left = fs.existsSync(`${destDir}.partial`);
    }
    // The manifest changed by hand, and filled in again.
    run.again = [];
    if (text !== null) {
      const steps = r.below(4);
      for (let s = 0; s < steps; s++) {
        const before = chance(8) ? null : changed(fs.readFileSync(path.join(cacheDir, "manifest.json"), "utf8"));
        const rm = ["sounds", "items", "stages"].filter(() => chance(4));
        const noSd = chance(5);
        if (before === null) {
          fs.rmSync(path.join(cacheDir, "manifest.json"), { force: true });
        } else {
          fs.writeFileSync(path.join(cacheDir, "manifest.json"), before);
        }
        rm.forEach((d) => fs.rmSync(path.join(cacheDir, d), { recursive: true, force: true }));
        const step: any = { text: before === null ? null : scrub(before), rm, noSd };
        // What soundsOutdated says of it, when it is an object at all.
        let parsed: unknown = null;
        try {
          parsed = before === null ? null : JSON.parse(before);
        } catch (e) {
          parsed = null;
        }
        const isObject = typeof parsed === "object" && parsed !== null && !Array.isArray(parsed);
        step.outdated = isObject ? await tried(() => soundsOutdated(parsed as any)) : null;
        const result: any = await tried(() =>
          extractMissingSounds({ disc, sdRawPath: noSd ? undefined : sdPath, cacheDir }),
        );
        step.out =
          "ok" in result ? { ok: result.ok === null ? null : long(scrub(JSON.stringify(result.ok, null, 2))) } : result;
        const file = path.join(cacheDir, "manifest.json");
        step.written = fs.existsSync(file) ? long(scrub(fs.readFileSync(file, "utf8"))) : null;
        step.files = listing(cacheDir);
        run.again.push(step);
        if (!fs.existsSync(file) || (await readManifest(cacheDir)) === null) {
          break;
        }
      }
    }
    cases.push(run);
    fs.rmSync(at(dir), { recursive: true, force: true });
  }

  // --- the icons alone -----------------------------------------------------------------------------------------
  for (let i = 0; i < 40; i++) {
    const files: Files = [];
    if (!chance(6)) {
      files.push([ITEM_ICON_ARCHIVE, menumain(true)]);
    }
    if (!chance(6)) {
      files.push([STAGE_ICON_ARCHIVE, selmap()]);
    }
    const built = new Map(files.map(([rel, node]) => [rel, build(node)]));
    const sd: GameFileSource | null = chance(8)
      ? null
      : { kind: "sd", label: "fake-sd", read: async (p) => built.get(p) ?? null, close: async () => undefined };
    const fails = chance(8);
    const icons = async (extract: typeof extractItemIcons | typeof extractStageIcons) => {
      const written: [string, unknown][] = [];
      const out: any = await tried(async () =>
        extract(sd, async (rel, data) => {
          if (fails && written.length === 2) {
            throw new Error("the disk is full");
          }
          written.push([rel, bytes(data)]);
        }),
      );
      return { out, written };
    };
    cases.push({
      fn: "icons",
      in: files,
      sd: sd !== null,
      fails,
      items: await icons(extractItemIcons),
      stages: await icons(extractStageIcons),
    });
  }
  // Other lists of stages, into other folders (what the other games' stage icons use).
  for (let i = 0; i < 12; i++) {
    const node = selmap();
    const list = Array.from({ length: r.below(12) }, () => ({
      id: r.below(300),
      name: r.pick(["A", "B b", "é"]),
      icon: r.below(110),
    }));
    const dir = r.pick(["stages", "game-stages/x", ""]);
    const written: [string, unknown][] = [];
    const data = build(node);
    const sd: GameFileSource = {
      kind: "sd",
      label: "s",
      read: async (p) => (p === STAGE_ICON_ARCHIVE ? data : null),
      close: async () => undefined,
    };
    const out = await tried(() =>
      extractStageIcons(sd, async (rel, d) => void written.push([rel, bytes(d)]), list, dir),
    );
    cases.push({ fn: "stageList", in: node, list, dir, out, written });
  }

  // --- sources over folders and images -------------------------------------------------------------------------
  {
    const small: Files = [
      ["menu2/a.pac", { gen: [3, 700, 5] }],
      ["menu2/long name of a file.pac", { gen: [3, 1300, 6] }],
      ["x_en.bin", { hex: "0102" }],
      ["empty.bin", { hex: "" }],
    ];
    write(at("s/a/DATA/files/system/x.bin"), "x");
    write(at("s/a/DATA/files/menu2/a_en.pac"), "disc a_en");
    write(at("s/a/DATA/files/menu2/a.pac"), "disc a");
    write(at("s/a/DATA/files/x_en.bin"), "disc x");
    fs.mkdirSync(at("s/a/DATA/files/dir"), { recursive: true });
    write(at("s/b/files/system/x.bin"), "x");
    write(at("s/b/files/menu2/b.pac"), "b");
    write(at("s/c/system/x.bin"), "x");
    write(at("s/c/menu2/a.pac"), "c");
    fs.mkdirSync(at("s/d"), { recursive: true });
    write(at("s/e/system"), "a file");
    write(at("s/e/files/system"), "a file");
    for (const [rel, node] of small) {
      write(at(`s/sd/Project+/pf/${rel}`), build(node));
      write(at(`s/sd/other/${rel}`), build(node));
    }
    write(at("s/sd16.raw"), buildFat({ fat: 16, partitioned: true, tree: fatTree(small) }));
    write(at("s/sd32.raw"), buildFat({ fat: 32, partitioned: false, tree: fatTree(small) }));
    write(at("s/not.raw"), Buffer.alloc(4096, 7));
    const RELS = [
      "menu2/a.pac",
      "/menu2/a.pac",
      "menu2\\a.pac",
      "MENU2/A.PAC",
      "menu2/none",
      "menu2",
      "dir",
      "menu2/a.pac/y",
      "",
      "../files/menu2/a.pac",
      "x_en.bin",
      "empty.bin",
      "menu2/long name of a file.pac",
      "menu2/a_en.pac",
    ];
    const ops: any[] = [];
    for (const p of [
      "s/a",
      "s/a/DATA",
      "s/a/DATA/files",
      "s/b",
      "s/b/files",
      "s/c",
      "s/d",
      "s/e",
      "s/none",
      "s/a/DATA/files/system/x.bin",
    ]) {
      ops.push(["root", p]);
    }
    for (const p of ["s/a", "s/b", "s/c", "s/d"]) {
      ops.push(["disc", p, RELS]);
    }
    for (const [p, root] of [
      ["s/sd", null],
      ["s/sd", "/other/"],
      ["s/sd", "other"],
      ["s/sd", ""],
      ["s/sd16.raw", null],
      ["s/sd32.raw", null],
      ["s/sd16.raw", "/Project+/"],
      ["s/sd16.raw", ""],
      ["s/not.raw", null],
      ["s/none.raw", null],
      ["s/d", null],
    ] as [string, string | null][]) {
      ops.push(["sd", p, root, RELS]);
    }
    for (const sdp of [null, "s/sd", "s/sd16.raw"]) {
      for (const rel of ["menu2/a_en.pac", "/x_en.bin", "menu2\\a.pac", "menu2/none_en.pac", "dir"]) {
        ops.push(["layered", "s/a", sdp, rel]);
      }
    }
    const reads = async (src: GameFileSource, rels: string[]) => {
      const out: unknown[] = [src.kind, scrub(src.label)];
      for (const rel of rels) {
        out.push(await tried(async () => bytes(await src.read(rel))));
      }
      out.push(await tried(async () => (await src.close()) ?? null));
      return out;
    };
    for (const op of ops) {
      let out: unknown;
      if (op[0] === "root") {
        out = await tried(async () => scrub(await resolveDiscRoot(at(op[1]))));
      } else if (op[0] === "disc") {
        out = await tried(async () => reads(await DiscFolderSource.open(at(op[1])), op[2]));
      } else if (op[0] === "sd") {
        out = await tried(async () =>
          reads(op[2] === null ? await SdSource.open(at(op[1])) : await SdSource.open(at(op[1]), op[2]), op[3]),
        );
      } else {
        out = await tried(async () => {
          const disc = await DiscFolderSource.open(at(op[1]));
          const sd = op[2] === null ? null : await SdSource.open(at(op[2]));
          try {
            const hits = await readLayered(disc, sd, op[3]);
            return hits.map((h) => [h.origin, h.path, bytes(h.data)]);
          } finally {
            await sd?.close();
          }
        });
      }
      cases.push({ fn: "source", in: op, out });
    }
  }

  // --- a disc image through DolphinTool ------------------------------------------------------------------------
  {
    write(at("i/game.iso"), "iso");
    write(at("i/DolphinTool.exe"), "");
    fs.mkdirSync(at("i/folder"), { recursive: true });
    const FAILS = [
      {
        message: "exit 1",
        stdout: "",
        stderr: "Error: No file/folder was extracted. Maybe you misspelled your specified partition?",
      },
      { message: "m", stdout: "the file was NOT FOUND\n", stderr: "" },
      { message: "m", stderr: "It Does Not Exist" },
      { message: "No Such thing", stdout: "x" },
      { message: "no such file", stdout: "", stderr: "" },
      { message: "boom", stdout: " out \n", stderr: `\n\tError: unable to open disc image ${NBSP}${BOM}` },
      { message: "only the message" },
      { message: "spaces", stdout: " \n", stderr: "\t" },
      { message: "", stdout: "", stderr: "" },
    ];
    for (let i = 0; i < 30; i++) {
      const plan = Array.from({ length: 1 + r.below(5) }, (_, n) => ({
        rel: r.pick([`menu2/f${n}.pac`, `/a\\b/f${n}.bin`, `f${n}`, `deep/er/still/f${n}.x`]),
        at: r.pick(["DATA/files", "DATA/files", "files", "", null]),
        ...(chance(3) ? { fail: r.pick(FAILS) } : {}),
      }));
      const order = Array.from({ length: 2 + r.below(8) }, () => r.below(plan.length + 1));
      const ownTmp = chance(2);
      const input = {
        iso: r.pick(["i/game.iso", "i/game.iso", "i/none.iso", "i/folder"]),
        tool: r.pick(["i/DolphinTool.exe", "i/DolphinTool.exe", "i/none.exe"]),
        tmpDir: ownTmp ? null : `i/t${i}/deep`,
        plan,
        order,
      };
      const calls: unknown[] = [];
      let outDir = "";
      const out = await tried(async () => {
        const src = await DiscIsoSource.open({
          isoPath: at(input.iso),
          dolphinToolPath: at(input.tool),
          tmpDir: input.tmpDir === null ? undefined : at(input.tmpDir),
          exec: async (file, args) => {
            outDir = args[4];
            const own = /^brawl-assets-.{6}$/.test(path.basename(path.dirname(outDir)));
            calls.push([scrub(file), args.map((a, n) => (n === 4 && ownTmp ? `${own}` : scrub(a)))]);
            const p = plan.find((x) => `/${x.rel.replace(/\\/g, "/").replace(/^\/+/, "")}` === args[8]);
            if (!p) {
              throw Object.assign(new Error("not in the plan"), { stdout: "", stderr: "" });
            }
            if (p.fail) {
              throw Object.assign(new Error(p.fail.message), p.fail);
            }
            if (p.at !== null) {
              write(
                path.join(outDir, ...p.at.split("/").filter(Boolean), ...args[8].split("/").filter(Boolean)),
                `content of ${args[8]}`,
              );
            }
            return { stdout: "", stderr: "" };
          },
        });
        const reads: unknown[] = [src.kind, scrub(src.label)];
        for (const n of order) {
          const rel = n < plan.length ? plan[n].rel : "not/planned.bin";
          reads.push(await tried(async () => bytes(await src.read(rel))));
        }
        const leftBefore = outDir ? listing(outDir) : null;
        await src.close();
        return {
          reads,
          leftBefore,
          outLeft: outDir ? fs.existsSync(outDir) : null,
          tmpLeft: outDir ? fs.existsSync(path.dirname(outDir)) : null,
        };
      });
      cases.push({ fn: "iso", in: input, out, calls });
    }
  }
  emit(cases);
  fs.rmSync(tmp, { recursive: true, force: true });
}

main().catch((e) => {
  // eslint-disable-next-line no-console
  console.error(e);
  process.exit(1);
});
