// Golden file for sd_card.ts and sd_card_in_place.ts: the TypeScript run on cards this script
// builds (an empty FAT32 card with files written on it, FAT32 cards with long, lower case and
// non-ASCII names, a nearly full card with P+'s replays, a FAT16 card, a partitioned card with 8
// sectors a cluster), with the clock fixed. Each step keeps the answer or the error, the log lines,
// the progress calls and every file left (the card's bytes by their SHA-256), so the Rust port can
// do the same steps and compare.
//
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_install/tests/golden/sd_cards.golden.ts <scratch> > sd_cards.json
//
// Paths under the scratch folder are written as <root>.

/* eslint-disable @typescript-eslint/no-var-requires */
import { createHash } from "crypto";
import fs from "fs";
import path from "path";

// The clock, fixed before the modules load: the manifests' updatedAt, the FAT entries' times, the
// "in 0.0 s" of the log lines.
const FIXED_MS = Date.UTC(2026, 9, 1, 12, 34, 56, 789);
const RealDate = Date;
class FixedDate extends RealDate {
  constructor(...args: unknown[]) {
    if (args.length === 0) {
      super(FIXED_MS);
    } else {
      super(...(args as [number]));
    }
  }
  static now() {
    return FIXED_MS;
  }
}
(globalThis as unknown as { Date: DateConstructor }).Date = FixedDate as unknown as DateConstructor;

const { Fat32Volume } = require("../../../../../src/brawl_assets/fat32_writer");
const { buildFat, makeEmptyFat32Image, pattern } = require("../../../../../src/brawl_assets/testing/fat_image");
const sdCard = require("../../../../../src/dolphin/install/sd_card");
const inPlace = require("../../../../../src/dolphin/install/sd_card_in_place");
/* eslint-enable @typescript-eslint/no-var-requires */

const scratch = path.resolve(process.argv[2]);
fs.rmSync(scratch, { recursive: true, force: true });
fs.mkdirSync(scratch, { recursive: true });

const masked = (text: string) =>
  text
    .split(scratch)
    .join("<root>")
    .split(scratch.toUpperCase())
    .join("<ROOT>")
    .split(JSON.stringify(scratch).slice(1, -1))
    .join("<root>");
/** A value as JSON has it, with every text masked. */
const maskedValue = (v: unknown): unknown =>
  typeof v === "string"
    ? masked(v)
    : Array.isArray(v)
    ? v.map(maskedValue)
    : v && typeof v === "object"
    ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, maskedValue(x)]))
    : v ?? null;
const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");
const at = (...parts: string[]) => path.join(scratch, ...parts);

type TreeEntry = { path: string; kind: string; size?: number; sha256?: string; text?: string };

/** Every entry under `dir`, sorted, with what it holds. */
function tree(dir: string): TreeEntry[] | null {
  if (!fs.existsSync(dir)) {
    return null;
  }
  const out: TreeEntry[] = [];
  const walk = (where: string, rel: string) => {
    for (const name of fs.readdirSync(where).sort()) {
      const p = path.join(where, name);
      const r = rel ? `${rel}/${name}` : name;
      if (fs.statSync(p).isDirectory()) {
        out.push({ path: r, kind: "dir" });
        walk(p, r);
      } else {
        const data = fs.readFileSync(p);
        // A JSON file names the scratch folder: its text is kept, masked, in place of its hash.
        out.push(
          name.endsWith(".json")
            ? { path: r, kind: "file", text: masked(data.toString("utf8")) }
            : { path: r, kind: "file", size: data.length, sha256: sha256(data) },
        );
      }
    }
  };
  walk(dir, "");
  return out;
}

const textOf = (file: string) => (fs.existsSync(file) ? masked(fs.readFileSync(file, "utf8")) : null);

const errorOf = (err: unknown) => {
  const e = err as NodeJS.ErrnoException;
  const drive = path.parse(scratch).root.slice(0, 2);
  const message = masked(String(e.message)).split(` ${drive}`).join(" <drive>");
  return { class: e.constructor?.name ?? "Error", message, code: e.code ?? null };
};

const steps: unknown[] = [];

/** Runs `fn`, then keeps its answer or error, its log lines and progress calls, and what `look` says is left. */
async function step(
  name: string,
  fn: (log: (m: string) => void, progress: (done: number, total: number) => void) => Promise<unknown>,
  look: () => Record<string, unknown> = () => ({}),
) {
  const logs: string[] = [];
  const progress: number[][] = [];
  const s: Record<string, unknown> = { name };
  try {
    s.result = maskedValue(
      await fn(
        (m) => logs.push(m),
        (d, t) => progress.push([d, t]),
      ),
    );
  } catch (err) {
    s.error = errorOf(err);
  }
  s.logs = logs.map(masked);
  s.progress = progress;
  Object.assign(s, look());
  steps.push(s);
}

async function writeOnCard(image: string, sdPath: string, data: Buffer) {
  const vol = await Fat32Volume.open(image, { writable: true });
  try {
    await vol.writeFile(sdPath, data);
    await vol.flush();
  } finally {
    await vol.close();
  }
}

const plugin = (seed: number, size = 18_000) => {
  const data = pattern(size, seed);
  return { data, sha256: sha256(data), source: `plugin-${seed}.rel` };
};

const SOURCE_TIME = 1_790_000_000;
const REPLAYS = ["rp_260101_1200_00.bin", "rp_251231_2359_58.bin", "RP_260102_0000_02.BIN", "rp_260101_1200_0.bin"];

/** The cards the steps start from. */
async function makeCards() {
  const cards = at("cards");
  fs.mkdirSync(cards, { recursive: true });
  // An empty card like Dolphin's, with what P+'s card has (other plugins, codes, replays).
  const plain = path.join(cards, "plain.raw");
  await makeEmptyFat32Image(plain);
  await writeOnCard(plain, "/Project+/pf/plugins/other.rel", pattern(5000, 7));
  await writeOnCard(plain, "/Project+/codes/netplay.gct", pattern(1200, 8));
  await writeOnCard(plain, "/Project+/pf/fighter/mario/FitMario.pac", pattern(700, 9));
  await writeOnCard(plain, "/Project+/pf/fighter/empty/.keep", Buffer.alloc(0));
  for (const [i, r] of REPLAYS.entries()) {
    await writeOnCard(plain, `/Project+/rp/${r}`, pattern(3000, 20 + i));
  }
  // Long, lower case and non-ASCII names, a fragmented file and a deleted entry.
  const names = path.join(cards, "names.raw");
  fs.writeFileSync(
    names,
    buildFat({
      fat: 32,
      partitioned: false,
      tree: [
        {
          name: "Project+",
          children: [
            {
              name: "pf",
              children: [
                { name: "plugins", children: [{ name: "Pokémon Trainer.rel", data: pattern(900, 3) }] },
                {
                  name: "fighter",
                  children: [
                    {
                      name: "pikachu",
                      children: [{ name: "FitPikachu00.pac", data: pattern(2000, 4), fragment: true }],
                    },
                    { name: "日本語", children: [{ name: "ファイル.txt", data: pattern(100, 5) }] },
                  ],
                },
              ],
            },
            { name: "codes", children: [{ name: "netplay.gct", data: pattern(800, 6), lowerCase: true }] },
            { name: "rp", children: [{ name: "rp_250101_0101_01.bin", data: pattern(1500, 10) }] },
          ],
        },
        { name: "a file with a rather long name.bin", data: pattern(1300, 11) },
        { name: "GONE.TXT", data: pattern(10, 12), deleted: true },
      ],
    }),
  );
  // Nearly full: 66000 clusters of 512 bytes, most of them one file, the rest P+'s replays.
  const full = path.join(cards, "full.raw");
  fs.writeFileSync(
    full,
    buildFat({
      fat: 32,
      partitioned: true,
      tree: [
        { name: "big.bin", data: pattern(512 * 60000, 13) },
        {
          name: "Project+",
          children: [
            { name: "rp", children: REPLAYS.map((r, i) => ({ name: r, data: pattern(512 * 1000, 30 + i) })) },
            { name: "pf", children: [{ name: "plugins", children: [{ name: "other.rel", data: pattern(600, 14) }] }] },
          ],
        },
      ],
    }),
  );
  const fat16 = path.join(cards, "fat16.raw");
  fs.writeFileSync(fat16, buildFat({ fat: 16, partitioned: false, tree: [{ name: "Project+", children: [] }] }));
  const wide = path.join(cards, "wide.raw");
  await makeEmptyFat32Image(wide, { partitioned: true, clusters: 70000, sectorsPerCluster: 8 });
  await writeOnCard(wide, "/Project+/codes/netplay.gct", pattern(4100, 15));
  const garbage = path.join(cards, "garbage.raw");
  fs.writeFileSync(garbage, pattern(4096, 16));
  for (const c of [plain, names, full, fat16, wide, garbage]) {
    fs.utimesSync(c, SOURCE_TIME, SOURCE_TIME);
  }
  return { plain, names, full, fat16, wide, garbage };
}

async function main() {
  const cards = await makeCards();
  steps.push({ name: "cards", cards: tree(at("cards")) });

  // ---------------------------------------------------------------- sd_card.ts

  const p1 = plugin(1);
  const p2 = plugin(2, 40_000);
  const roomy = async () => 100 * 1024 * 1024 * 1024;

  /** A case: the user's card (a copy of `card`), its template, and the copy's folder. */
  const makeCase = (id: string, card: string) => {
    const dir = at("install", id);
    const source = path.join(dir, "User", "Wii", "sd.raw");
    const template = path.join(dir, "template-user");
    const out = path.join(dir, "userData", "netplay", "pponline-sd");
    fs.mkdirSync(path.dirname(source), { recursive: true });
    fs.mkdirSync(template, { recursive: true });
    fs.copyFileSync(card, source);
    fs.utimesSync(source, SOURCE_TIME, SOURCE_TIME);
    const look = () => ({ tree: tree(out), manifestText: textOf(path.join(out, "manifest.json")) });
    const run = (name: string, extra: Record<string, unknown> = {}) =>
      step(
        name,
        (log, progress) =>
          sdCard.installPluginOnSdCard({
            sourceImage: source,
            outputDir: out,
            plugin: p1,
            protectedPaths: [template],
            freeBytes: roomy,
            log,
            onProgress: progress,
            ...extra,
          }),
        look,
      );
    return { dir, source, template, out, look, run, image: path.join(out, "sd.raw") };
  };

  const a = makeCase("a", cards.plain);
  await a.run("install: fresh copy");
  await a.run("install: unchanged");
  await a.run("install: another plugin", { plugin: p2 });
  await writeOnCard(a.image, "/Project+/pf/plugins/PPOnline.rel", pattern(100, 99));
  await a.run("install: the plugin on the copy changed", { plugin: p2 });
  const netplay = { sdPath: "/Project+/codes/netplay.gct", data: pattern(2222, 50) };
  const extra = { sdPath: "/Project+/codes/Ünïcode extra file.gct", data: pattern(333, 51) };
  await a.run("install: with files", { plugin: p2, files: [netplay, extra] });
  await a.run("install: files unchanged", { plugin: p2, files: [netplay, extra] });
  await writeOnCard(a.image, extra.sdPath, pattern(10, 52));
  await a.run("install: a file on the copy changed", { plugin: p2, files: [netplay, extra] });
  await a.run("install: files dropped", { plugin: p2 });
  await a.run("install: another plugin path", { plugin: p2, sdPath: "/Project+/pf/plugins/Other Name.rel" });
  await a.run("in use: up to date", { plugin: p2, sdPath: "/Project+/pf/plugins/Other Name.rel", inUse: true });
  await a.run("in use: plugin changed", { inUse: true });
  await a.run("in use: files changed", {
    plugin: p2,
    sdPath: "/Project+/pf/plugins/Other Name.rel",
    files: [netplay],
    inUse: true,
  });
  fs.utimesSync(a.source, SOURCE_TIME + 60, SOURCE_TIME + 60);
  await a.run("in use: the source card changed", { inUse: true });
  await a.run("install: the source card changed");
  fs.truncateSync(a.image, fs.statSync(a.image).size - 512);
  await a.run("install: the copy is short");
  await a.run("install: a variant", {
    variant: { id: "pplus-2.29", apply: (img: string) => writeOnCard(img, "/Project+/variant.txt", pattern(77, 53)) },
  });
  await a.run("install: the variant again", {
    variant: { id: "pplus-2.29", apply: () => Promise.reject(new Error("not called")) },
  });
  await a.run("install: a variant that fails", {
    variant: { id: "pplus-3.0", apply: () => Promise.reject(new Error("the variant failed")) },
  });
  fs.writeFileSync(path.join(a.out, "manifest.json"), "{ not json");
  await a.run("install: an unreadable manifest");
  await a.run("install: in use, no copy", { inUse: true, outputDir: path.join(a.dir, "elsewhere") });
  await a.run("install: no room", {
    outputDir: path.join(a.dir, "small"),
    freeBytes: async () => 1024 * 1024,
  });
  await a.run("install: a clone", {
    outputDir: path.join(a.dir, "cloned"),
    clone: async (src: string, dst: string) => fs.copyFileSync(src, dst),
  });
  await a.run("install: inside the template", { outputDir: path.join(a.template, "copy") });
  await a.run("install: the copy is the source", { outputDir: path.dirname(a.source) });
  await a.run("install: no source card", { sourceImage: path.join(a.dir, "missing.raw") });

  const b = makeCase("b", cards.names);
  await b.run("names: fresh copy");
  await b.run("names: with files", {
    files: [{ sdPath: "/Project+/pf/fighter/日本語/ファイル.txt", data: pattern(4321, 54) }],
  });
  await b.run("names: files dropped");

  const f = makeCase("f", cards.full);
  await f.run("full: fresh copy, replays pruned", { prune: { lowFreeBytes: 2_000_000, targetFreeBytes: 1_100_000 } });
  await f.run("full: a plugin too large", { plugin: plugin(3, 3_000_000) });
  await f.run("full: pruned to nothing", {
    plugin: plugin(4, 600_000),
    prune: { lowFreeBytes: 10_000_000, targetFreeBytes: 20_000_000 },
  });

  const s16 = makeCase("s16", cards.fat16);
  await s16.run("fat16: not FAT32");
  const w = makeCase("w", cards.wide);
  await w.run("wide: fresh copy", { files: [netplay] });
  const g = makeCase("g", cards.garbage);
  await g.run("garbage: not a card");

  // loadPlugin
  const loc = at("plugin");
  fs.mkdirSync(loc, { recursive: true });
  fs.writeFileSync(path.join(loc, "PPOnline.rel"), p1.data);
  const manifests: [string, string | null][] = [
    ["no manifest", null],
    ["good", JSON.stringify({ sha256: p1.sha256.toUpperCase(), size: p1.data.length })],
    ["wrong size", JSON.stringify({ sha256: p1.sha256, size: 5 })],
    ["wrong hash", JSON.stringify({ sha256: p2.sha256 })],
    ["hash not text", JSON.stringify({ sha256: 5 })],
    ["not json", "{"],
  ];
  for (const [what, text] of manifests) {
    const m = path.join(loc, `${what}.json`);
    if (text !== null) {
      fs.writeFileSync(m, text);
    }
    await step(`loadPlugin: ${what}`, async () => {
      const r = await sdCard.loadPlugin({
        binary: path.join(loc, "PPOnline.rel"),
        manifest: text === null ? undefined : m,
      });
      return { sha256: r.sha256, size: r.data.length, source: r.source };
    });
  }
  await step("loadPlugin: no binary, packaged", () =>
    sdCard.loadPlugin({ binary: path.join(loc, "none.rel"), manifest: path.join(loc, "good.json") }),
  );
  await step("loadPlugin: no binary, development", () => sdCard.loadPlugin({ binary: path.join(loc, "none.rel") }));
  await step("loadPlugin: manifest missing", () =>
    sdCard.loadPlugin({ binary: path.join(loc, "PPOnline.rel"), manifest: path.join(loc, "none.json") }),
  );

  // The smaller functions, on copies of the cards.
  const lone = at("lone");
  fs.mkdirSync(lone, { recursive: true });
  const cardTree = (file: string) => () => ({ tree: tree(path.dirname(file)) });
  const pruneCard = path.join(lone, "prune", "sd.raw");
  fs.mkdirSync(path.dirname(pruneCard), { recursive: true });
  fs.copyFileSync(cards.full, pruneCard);
  await step(
    "pruneGameReplays: enough room",
    () => sdCard.pruneGameReplays(pruneCard, { lowFreeBytes: 1000 }),
    cardTree(pruneCard),
  );
  await step(
    "pruneGameReplays: two go",
    (log) => sdCard.pruneGameReplays(pruneCard, { lowFreeBytes: 2_000_000, targetFreeBytes: 1_500_000, log }),
    cardTree(pruneCard),
  );
  await step(
    "pruneGameReplays: protected",
    (log) =>
      sdCard.pruneGameReplays(pruneCard, { lowFreeBytes: 9_000_000, protectedPaths: [path.dirname(pruneCard)], log }),
    cardTree(pruneCard),
  );
  await step(
    "pruneGameReplays: all go",
    (log) => sdCard.pruneGameReplays(pruneCard, { lowFreeBytes: 9_000_000, targetFreeBytes: 9_000_000, log }),
    cardTree(pruneCard),
  );
  await step("pruneGameReplays: FAT16", (log) => sdCard.pruneGameReplays(cards.fat16, { log }));

  const patchCard = path.join(lone, "patch", "sd.raw");
  fs.mkdirSync(path.dirname(patchCard), { recursive: true });
  fs.copyFileSync(cards.names, patchCard);
  await step(
    "patchImage: a new file",
    (log) => sdCard.patchImage(patchCard, pattern(5000, 60), "/Project+/pf/plugins/New Plugin.rel", { log }),
    cardTree(patchCard),
  );
  await step(
    "patchImage: removing and replacing",
    (log) =>
      sdCard.patchImage(patchCard, pattern(6000, 61), "/a file with a rather long name.bin", {
        removePaths: ["/Project+/pf/plugins/Pokémon Trainer.rel", "/none.bin"],
        log,
      }),
    cardTree(patchCard),
  );
  await step("patchImage: protected", () =>
    sdCard.patchImage(patchCard, pattern(10, 62), "/x.bin", { protectedPaths: [patchCard.toUpperCase()] }),
  );
  await step(
    "patchImage: a bad name",
    () => sdCard.patchImage(patchCard, pattern(10, 63), "/bad*name.bin"),
    cardTree(patchCard),
  );
  await step(
    "patchImage: too large",
    () => sdCard.patchImage(patchCard, pattern(40_000_000, 64), "/huge.bin"),
    cardTree(patchCard),
  );
  for (const [card, sdPath] of [
    [patchCard, "/Project+/pf/plugins/New Plugin.rel"],
    [patchCard, "/project+/PF/plugins/new plugin.REL"],
    [patchCard, "/Project+/pf"],
    [patchCard, "/none"],
    [cards.names, "/Project+/pf/fighter/日本語/ファイル.txt"],
    [cards.fat16, "/Project+"],
    [cards.garbage, "/x"],
    [at("none.raw"), "/x"],
  ]) {
    await step(`readFileHashFromImage: ${path.basename(card)} ${sdPath}`, () =>
      sdCard.readFileHashFromImage(card, sdPath),
    );
  }
  for (const card of [cards.plain, cards.names, cards.full, cards.fat16, cards.garbage, at("none.raw")]) {
    await step(`describeSdCard: ${path.basename(card)}`, () => sdCard.describeSdCard(card));
  }
  await step("statSdSource", () => sdCard.statSdSource(cards.plain));
  await step("statSdSource: none", () => sdCard.statSdSource(at("none.raw")));
  await step("assertNotProtected: inside", () =>
    sdCard.assertNotProtected(path.join(lone, "x", "y"), [path.join(lone, "X")]),
  );
  await step("assertNotProtected: same file", () => sdCard.assertNotProtected(patchCard, [patchCard]));
  await step("assertNotProtected: beside", () =>
    sdCard.assertNotProtected(path.join(lone, "xy"), [path.join(lone, "x")]),
  );

  // relocatePatchedSdSource: the copy of case w moved with its card.
  const before = await sdCard.statSdSource(w.source);
  const moved = path.join(w.dir, "Moved", "sd.raw");
  fs.mkdirSync(path.dirname(moved), { recursive: true });
  fs.copyFileSync(w.source, moved);
  fs.utimesSync(moved, SOURCE_TIME + 5, SOURCE_TIME + 5);
  await step("relocatePatchedSdSource: not from it", () =>
    sdCard.relocatePatchedSdSource(w.out, { ...before, mtimeMs: 1 }, moved),
  );
  await step("relocatePatchedSdSource: moved", () => sdCard.relocatePatchedSdSource(w.out, before, moved), w.look);
  await step("relocatePatchedSdSource: no manifest", () =>
    sdCard.relocatePatchedSdSource(at("nowhere"), before, moved),
  );

  // ---------------------------------------------------------------- sd_card_in_place.ts

  const place = (id: string, card: string) => {
    const dir = at("inplace", id);
    fs.mkdirSync(dir, { recursive: true });
    const image = path.join(dir, "sd.raw");
    fs.copyFileSync(card, image);
    const look = () => ({ tree: tree(dir), stateText: textOf(path.join(dir, "sd.raw.online", "state.json")) });
    const prepare = (name: string, files: { sdPath: string; data: Buffer }[], extra: Record<string, unknown> = {}) =>
      step(name, (log) => inPlace.prepareCardInPlace({ image, files, log, ...extra }), look);
    return { dir, image, look, prepare };
  };

  const ours = { sdPath: "/Project+/pf/plugins/PPOnline.rel", data: p1.data };
  const own = { sdPath: "/Project+/codes/netplay.gct", data: pattern(1700, 70) };
  const fresh = { sdPath: "/Project+/Nouveau dossier/données.bin", data: pattern(900, 71) };
  const i = place("i", cards.plain);
  await i.prepare("in place: written", [ours, own, fresh]);
  await i.prepare("in place: unchanged", [ours, own, fresh]);
  await i.prepare("in place: in use, unchanged", [ours, own, fresh], { inUse: true });
  await i.prepare("in place: in use, a change", [ours], { inUse: true });
  await i.prepare("in place: one dropped", [ours, { ...fresh, sdPath: "/PROJECT+/nouveau dossier/DONNÉES.BIN" }]);
  await writeOnCard(i.image, ours.sdPath, pattern(50, 72));
  await i.prepare("in place: the card changed under us", [own]);
  await i.prepare("in place: restored", []);
  await i.prepare("in place: restored again", []);
  await step("in place: forget", () => inPlace.forgetCardInPlace(i.image), i.look);
  await step("readInPlaceState: none", () => inPlace.readInPlaceState(i.image));
  fs.mkdirSync(inPlace.inPlaceStateDir(i.image), { recursive: true });
  fs.writeFileSync(
    path.join(inPlace.inPlaceStateDir(i.image), "state.json"),
    '{"version":2,"written":[],"originals":[]}',
  );
  await i.prepare("in place: a state of another version", [ours]);

  const n = place("n", cards.names);
  await n.prepare("in place, names: written", [
    { sdPath: "/Project+/pf/fighter/日本語/ファイル.txt", data: pattern(2500, 73) },
    { sdPath: "/a file with a rather long name.bin", data: pattern(10, 74) },
  ]);
  await step("readInPlaceState: names", () => inPlace.readInPlaceState(n.image));
  await n.prepare("in place, names: restored", []);

  const fl = place("full", cards.full);
  await fl.prepare("in place, full: replays pruned", [ours], {
    prune: { lowFreeBytes: 2_000_000, targetFreeBytes: 1_100_000 },
  });
  await fl.prepare("in place, full: too large", [ours, { sdPath: "/huge.bin", data: pattern(3_000_000, 75) }], {
    prune: false,
  });

  const x = place("fat16", cards.fat16);
  await x.prepare("in place: FAT16", [ours]);
  await step("in place: no card", (log) =>
    inPlace.prepareCardInPlace({ image: at("inplace", "none.raw"), files: [], log }),
  );
  await step("in place: a folder", (log) => inPlace.prepareCardInPlace({ image: at("inplace"), files: [], log }));
  await step("waitForCard: no card", (log) => inPlace.waitForCard(at("inplace", "none.raw"), { log }));

  const r = place("record", cards.plain);
  await writeOnCard(r.image, ours.sdPath, ours.data);
  await writeOnCard(r.image, own.sdPath, own.data);
  await step(
    "recordCardInPlace",
    () =>
      inPlace.recordCardInPlace(r.image, cards.plain, [
        { sdPath: ours.sdPath, sha256: sha256(ours.data) },
        { sdPath: own.sdPath, sha256: sha256(own.data) },
      ]),
    r.look,
  );
  await r.prepare("recordCardInPlace, then restored", []);

  const o = place("online", cards.plain);
  let made = 0;
  const make = async () => {
    made++;
    return [
      { sdPath: own.sdPath, data: pattern(1000, 80 + made) },
      { sdPath: "/Project+/extra.bin", data: pattern(10, 90 + made) },
    ];
  };
  const online = (name: string, key: string, extra: Record<string, unknown> = {}) =>
    step(
      name,
      async (log) =>
        (await inPlace.cardOnlineFiles(o.image, key, make, { log, ...extra })).map(
          (f: { sdPath: string; data: Buffer }) => ({ sdPath: f.sdPath, sha256: sha256(f.data) }),
        ),
      () => ({ ...o.look(), made, recordText: textOf(path.join(o.dir, "sd.raw.online", "files.json")) }),
    );
  await online("cardOnlineFiles: made", "k1");
  await online("cardOnlineFiles: kept", "k1");
  await step(
    "cardOnlineFiles: written",
    (log) => inPlace.prepareCardInPlace({ image: o.image, files: [ours, own], log }),
    o.look,
  );
  await online("cardOnlineFiles: another key, in use", "k2", { inUse: true });
  await online("cardOnlineFiles: another key", "k2");
  fs.writeFileSync(path.join(o.dir, "sd.raw.online", "files", "1.bin"), "changed");
  await online("cardOnlineFiles: a kept file changed", "k2");

  process.stdout.write(JSON.stringify({ clock: FIXED_MS, sourceTime: SOURCE_TIME, steps }, null, 1) + "\n");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
