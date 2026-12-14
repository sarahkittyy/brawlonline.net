/* eslint-disable no-console, simple-import-sort/imports, import/first, no-bitwise, no-await-in-loop, no-extend-native, no-restricted-syntax, @typescript-eslint/no-explicit-any */
/**
 * The game assets module as the launcher runs it: setup.ts itself (`setupGameAssetsIpc`) with Electron, the
 * settings manager and the Dolphin manager stood in for, over a made-up disc folder and SD card images (the
 * builders of src/brawl_assets and of the brawl_assets crate's golden scripts). Each step does one thing (the page
 * invokes a channel, the disc setting changes, a Dolphin event comes, a file of the cache is changed by hand) and
 * has what came of it: the answer as the bridge sends it or the rejection's text, the events sent to the windows in
 * order, the log's lines, what was asked of the managers, and the cache folder's files when they changed.
 *
 * Then the manager by itself (`GameAssetsManager`) with an extraction that is a description here: the stamp of an
 * ISO, manifests of every odd shape, what the fill gives back, calls that overlap.
 *
 * The Rust test makes the same files and replays the steps. The scratch folder is written "<tmp>", a time taken
 * "N", and a manifest as the SHA-256 of its text (the texts are in `manifests`). Made on Windows.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/game_assets/tests/golden/service.golden.ts > src-tauri/crates/game_assets/tests/golden/service.json
 */
import crypto from "crypto";
import fs from "fs";
import Module from "module";
import path from "path";

// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });

const FIXED = "2026-12-15T10:30:44.000Z";
Date.prototype.toISOString = () => FIXED;

const SCRATCH = process.env.PPO_GAME_ASSETS_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\game_assets";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "service-"));
const real = (rel: string) => path.join(dir, ...rel.split("/").filter(Boolean));

/** What the code logged since the last `takeLog()`: "<level> (<scope>): <text>". */
const logged: string[] = [];
const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => logged.push(`${level} (${scope}): ${args.join(" ")}`);
  }
  return log;
};
const fakeLog = { ...logOf(""), scope: (name: string) => logOf(name) };
// (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
const takeLog = () => logged.splice(0, logged.length).filter((line) => !line.startsWith("error (ipc)"));

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const events: [string, unknown][] = [];
const app = { isPackaged: false, getPath: (name: string) => real(name), whenReady: async () => undefined };
const schemes: string[] = [];

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron-log") {
    return { __esModule: true, default: fakeLog };
  }
  if (request === "electron") {
    return {
      app,
      net: {},
      protocol: { handle: (scheme: string) => schemes.push(scheme) },
      ipcMain: {
        handle: (name: string, handler: any) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
      },
      ipcRenderer: {},
      BrowserWindow: {
        getAllWindows: () => [
          {
            webContents: {
              send: (channel: string, payload: unknown) => events.push([channel, encodeForBridge(payload)]),
            },
          },
        ],
      },
    };
  }
  return originalLoad.call(this, request, ...rest);
};

import { BRSAR_FILE, SOUND_ROLES, STOCK_CHARACTERS, STOCK_FILES, stockTextureName } from "@brawl_assets/catalog";
import { GxFormat, gxImageSize } from "@brawl_assets/formats/gx";
import { itemIconTexture } from "@brawl_assets/items";
import type { Node as FatNode } from "@brawl_assets/testing/fat_image";
import { buildFat } from "@brawl_assets/testing/fat_image";
import { GameAssetsManager } from "@game_assets/game_assets_manager";
import setupGameAssetsIpc from "@game_assets/setup";

import { encode as encodeForBridge } from "../../../../../src/tauri/codec";
import type { Node } from "../../../brawl_assets/tests/golden/lib";
import { build, rng } from "../../../brawl_assets/tests/golden/lib";

// (The enums' values, as common/types.ts and dolphin/types.ts have them.)
const IsoValidity = { VALID: "VALID", UNKNOWN: "UNKNOWN", INVALID: "INVALID" };
const DolphinEventType = { DOWNLOAD_START: "DOWNLOAD_START", DOWNLOAD_COMPLETE: "DOWNLOAD_COMPLETE" };
const DolphinLaunchType = { NETPLAY: "netplay", PLAYBACK: "playback" };

const sha256 = (b: Uint8Array | string) => crypto.createHash("sha256").update(b).digest("hex");

// --- what is told ------------------------------------------------------------------------------------------------
const escaped = JSON.stringify(dir).slice(1, -1);
/** A text with the scratch folder's path taken out, as it is written and as JSON has it. */
const scrub = (s: string) => s.split(escaped).join("<tmp>").split(dir).join("<tmp>");
/** The manifests told, by the SHA-256 of their text. */
const manifests: Record<string, unknown> = {};
function manifestRef(manifest: unknown): unknown {
  if (manifest === null || typeof manifest !== "object" || Array.isArray(manifest)) {
    return manifest;
  }
  const text = scrub(JSON.stringify(manifest));
  if (text.length < 200) {
    return JSON.parse(text);
  }
  const hash = sha256(text);
  manifests[hash] = JSON.parse(text);
  return { "<manifest>": hash };
}
/** A state with its manifest as a reference. */
const stateTold = (value: any): unknown =>
  value && typeof value === "object" && value.state && "manifest" in value.state
    ? { ...value, state: { ...value.state, manifest: manifestRef(value.state.manifest) } }
    : value;
const told = (value: unknown): any =>
  JSON.parse(
    scrub(JSON.stringify(value))
      .replace(/\b\d+(\.\d)? s\b/g, "N s")
      .replace(/\b\d+ ms\b/g, "N ms"),
  );

/** Every file under a folder: [path, SHA-256, size]; a .json file as its text (a manifest as its reference). */
function listing(folder: string): unknown {
  const out: unknown[][] = [];
  const walk = (d: string, rel: string) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = rel ? `${rel}/${e.name}` : e.name;
      if (e.isDirectory()) {
        walk(path.join(d, e.name), p);
      } else {
        const b = fs.readFileSync(path.join(d, e.name));
        if (e.name === "manifest.json") {
          let parsed: unknown;
          try {
            parsed = manifestRef(JSON.parse(b.toString("utf8")));
          } catch {
            parsed = { "no JSON": scrub(b.toString("utf8")) };
          }
          out.push([p, "manifest", parsed]);
        } else if (e.name.endsWith(".json")) {
          out.push([p, "text", scrub(b.toString("utf8"))]);
        } else {
          out.push([p, sha256(b), b.length]);
        }
      }
    }
  };
  if (!fs.existsSync(folder)) {
    return null;
  }
  walk(folder, "");
  return out.sort((a, b) => (String(a[0]) < String(b[0]) ? -1 : String(a[0]) > String(b[0]) ? 1 : 0));
}

// --- made-up game files (as extract.golden.ts of the brawl_assets crate makes them, none damaged) ----------------
const r = rng(20261214);
const seed = () => r.next();
const chance = (n: number) => r.below(n) === 0;
const FORMATS = [GxFormat.IA4, GxFormat.I4, GxFormat.I8, GxFormat.IA8, GxFormat.RGB565, GxFormat.RGB5A3, GxFormat.CMPR];

function brres(list: [string, number, number, number?][]): Node {
  const textures: { name: string; data: Node }[] = [];
  const palettes: { name: string; data: Node }[] = [];
  for (const [name, w, h, fixed] of list) {
    const format = fixed ?? r.pick(FORMATS);
    textures.push({ name, data: { tex0: [format, w, h], pixels: { gen: [3, gxImageSize(format, w, h), seed()] } } });
    if (format === GxFormat.C4) {
      palettes.push({ name, data: { plt0: r.below(3), count: 16, entries: { gen: [3, 32, seed()] } } });
    }
  }
  return { brres: textures, palettes };
}
const arc = (name: string, files: [number, Node][]): Node => ({
  arc: name,
  files: files.map(([fileIndex, data]) => ({ type: 1, fileIndex, data })),
});
function font(): Node {
  return {
    rfnt: {
      cellWidth: 6,
      cellHeight: 8,
      baseline: 6,
      ascent: 7,
      lineFeed: 9,
      sheetFormat: GxFormat.I4,
      sheetRow: 2,
      sheetLine: 2,
      sheetWidth: 16,
      sheetHeight: 24,
      sheets: [{ gen: [3, 192, seed()] }],
      widths: [
        [0, 5, 6],
        [1, 4, 6],
        [0, 6, 7],
      ],
      maps: [{ method: 0, begin: 0x41, end: 0x43, base: 0 }],
    },
  };
}
function stocks(origin: "sd" | "disc"): Node {
  const list: [string, number, number, number?][] = [];
  for (const ch of STOCK_CHARACTERS) {
    if (chance(5)) {
      for (const costume of [1, 2].filter((c) => c === 1 || chance(2))) {
        list.push([stockTextureName(origin, ch.id, costume), 32, 32, r.pick([GxFormat.C4, GxFormat.IA4])]);
      }
    }
  }
  return brres(list);
}
function rwsdFile(fileId: number) {
  const sampleCount = 40 + r.below(100);
  const spec = {
    entries: [{ waveIndex: 0 }],
    waves: [
      {
        encoding: 1,
        sampleRate: r.pick([22050, 32000]),
        sampleCount,
        channels: [{ data: { gen: [3, sampleCount * 2, seed()] } as Node }],
      },
    ],
  };
  return { fileId, header: { rwsd: spec, part: "header" } as Node, waveData: { rwsd: spec, part: "waveData" } as Node };
}
const SOUND_NAMES = [...new Set(SOUND_ROLES.flatMap((role) => role.candidates.map((c) => c.sound)))];
function brsar(): Node {
  // (One of the sounds is not on the disc: "Assets not found".)
  const names = ["snd_se_common_unrelated", ...SOUND_NAMES.slice(1)];
  return {
    brsar: {
      sounds: names.map((name) => ({ name, fileId: r.below(2), index: 0 })),
      groups: [0, 1].map((g) => ({ name: `snd_group_${g}`, files: [rwsdFile(g)] })),
    },
  } as Node;
}
function selmap(every: number): Node {
  const icons: [string, number, number, number?][] = [];
  for (let i = 0; i < 100; i++) {
    if (i % every !== 1) {
      icons.push([`MenSelmapIcon.${String(i).padStart(2, "0")}`, 8, 8, GxFormat.I8]);
    }
  }
  return arc("sc_selmap", [
    [
      20,
      brres([
        ["bg_gradient", 4, 64, GxFormat.RGBA8],
        ["bg_grid", 32, 32, GxFormat.I4],
      ]),
    ],
    [80, brres(icons)],
  ]);
}
function itemIcons(): Node {
  const icons: [string, number, number, number?][] = [];
  for (let i = 0; i < 56; i += 2) {
    icons.push([itemIconTexture(i), 8, 8, GxFormat.I8]);
  }
  return brres(icons);
}

type Files = [string, Buffer][];
const DISC: Files = [
  [
    "menu2/mu_menumain_en.pac",
    build(
      arc("mu_menumain", [
        [
          0,
          brres([
            ["MenSelmapCursorPly.1", 32, 24],
            ["other", 8, 8],
          ]),
        ],
        [2, brres([["MenSelchrEntryW01", 32, 24]])],
        [4, brres([["MenCmn00", 48, 48]])],
      ]),
    ),
  ],
  ["system/font/font_hira.brfnt", build(font())],
  [STOCK_FILES.disc.file, build(stocks("disc"))],
  [BRSAR_FILE, build(brsar())],
];
const SD: Files = [
  ["Project+/pf/menu2/mu_menumain.pac", build(arc("mu_menumain", [[14, itemIcons()]]))],
  ["Project+/pf/menu2/sc_selmap.pac", build(selmap(4))],
  [`Project+/pf/${STOCK_FILES.sd.file}`, build(stocks("sd"))],
];
const REX_CARD: Files = [["rex/pf/menu2/sc_selmap.pac", build(selmap(3))]];

/** A card's tree for buildFat: folders in the order their first file comes. */
function fatTree(files: Files): FatNode[] {
  const root: FatNode[] = [];
  for (const [rel, data] of files) {
    const parts = rel.split("/");
    let level = root;
    for (const name of parts.slice(0, -1)) {
      let folder = level.find((n) => n.name === name && n.children);
      if (!folder) {
        folder = { name, children: [] };
        level.push(folder);
      }
      level = folder.children!;
    }
    level.push({ name: parts[parts.length - 1], data });
  }
  return root;
}

/** The files the steps start from. A time is the file's own, in nanoseconds since 1970 (a text: past 2^53). */
type WorldFile = { rel: string; base64: string; mtimeNs: string };
type WorldImage = { rel: string; fat: 16 | 32; partitioned: boolean; files: [string, string][]; mtimeNs: string };
const world: { files: WorldFile[]; images: WorldImage[] } = { files: [], images: [] };
const mtimeNs = (file: string) => String(fs.statSync(file, { bigint: true }).mtimeNs);
function putFile(rel: string, data: Buffer, seconds: number) {
  fs.mkdirSync(path.dirname(real(rel)), { recursive: true });
  fs.writeFileSync(real(rel), data);
  fs.utimesSync(real(rel), seconds, seconds);
  world.files.push({ rel, base64: data.toString("base64"), mtimeNs: mtimeNs(real(rel)) });
}
function putImage(rel: string, fat: 16 | 32, partitioned: boolean, files: Files, seconds: number) {
  fs.mkdirSync(path.dirname(real(rel)), { recursive: true });
  fs.writeFileSync(real(rel), buildFat({ fat, partitioned, tree: fatTree(files) }));
  fs.utimesSync(real(rel), seconds, seconds);
  const told64 = files.map(([p, data]) => [p, data.toString("base64")] as [string, string]);
  world.images.push({ rel, fat, partitioned, files: told64, mtimeNs: mtimeNs(real(rel)) });
}

// --- the stand-ins -----------------------------------------------------------------------------------------------
const calls: string[] = [];
const fake = {
  isoPath: null as string | null,
  validity: IsoValidity.VALID,
  sdCardImage: real("User/Wii/sd.raw"),
  ensureFails: false,
  readyFails: false,
  cards: {} as Record<string, { sdPath: string; folder: string } | null>,
  onIsoPath: null as null | (() => Promise<void>),
  onDolphinEvent: null as null | ((event: unknown) => void),
};
const dolphinManager: any = {
  getInstallation: (launchType: string) => ({
    sdCardImage: fake.sdCardImage,
    ensureUserFolder: async () => {
      calls.push(`ensureUserFolder ${launchType}`);
      if (fake.ensureFails) {
        throw new Error("no User folder");
      }
    },
  }),
  bundledDolphinReady: async () => {
    calls.push("bundledDolphinReady");
    if (fake.readyFails) {
      throw new Error("the bundled Dolphin is not installed");
    }
  },
  dolphinToolPath: () => real("Dolphin/DolphinTool.exe"),
  events: {
    subscribe: (listener: (event: unknown) => void) => {
      fake.onDolphinEvent = listener;
    },
  },
};
const settingsManager: any = {
  get: () => ({ settings: { isoPath: fake.isoPath } }),
  onSettingChange: (key: string, listener: () => Promise<void>) => {
    if (key !== "isoPath") {
      throw new Error(`onSettingChange ${key}`);
    }
    fake.onIsoPath = listener;
  },
};

type Config = { packaged: boolean; env: Record<string, string>; isoPath?: string | null; ensureFails?: boolean };
const ENV = ["PPO_ASSET_CACHE", "PPO_USER_DATA_DIR", "PPO_DISC_FOLDER"];
const given = (text: string) => text.split("<tmp>").join(dir);
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** setup.ts under a configuration; resolves when its first look at the cache is over. */
async function setUp(config: Config) {
  for (const name of ENV) {
    delete process.env[name];
  }
  for (const [name, value] of Object.entries(config.env)) {
    process.env[name] = given(value);
  }
  app.isPackaged = config.packaged;
  fake.isoPath = config.isoPath ? given(config.isoPath) : null;
  fake.ensureFails = !!config.ensureFails;
  const { gameAssetsManager } = setupGameAssetsIpc({
    settingsManager,
    dolphinManager,
    checkIso: async (isoPath: string) => {
      calls.push(`checkIso ${isoPath}`);
      return fake.validity;
    },
    findGameCard: async (game: string) => {
      calls.push(`findGameCard ${game}`);
      return fake.cards[game] ?? null;
    },
  });
  await sleep(30);
  await gameAssetsManager.idle();
  await sleep(5);
  return gameAssetsManager;
}

type Step =
  | { op: "invoke"; channel: string; payload?: unknown }
  | { op: "iso"; path: string | null; validity?: string }
  | { op: "dolphinEvent"; event: Record<string, unknown> }
  | { op: "keep"; card: string }
  | { op: "lookRefresh" }
  | { op: "write"; rel: string; text: string }
  | { op: "edit"; rel: string; remove?: string[]; set?: Record<string, unknown> }
  | { op: "touch"; rel: string; seconds: number; mtimeNs?: string }
  | { op: "rename"; from: string; to: string }
  | { op: "copy"; from: string; to: string }
  | { op: "card"; game: string; card: { sdPath: string; folder: string } | null }
  | { op: "fail"; what: "ready"; fails: boolean };

async function runSteps(manager: GameAssetsManager, cacheRoot: string, steps: Step[]) {
  const out: unknown[] = [];
  let before = JSON.stringify(listing(cacheRoot));
  for (const step of steps) {
    let output: unknown = null;
    try {
      if (step.op === "invoke") {
        const answered = await handlers.get(step.channel)!({}, step.payload);
        output = stateTold(encodeForBridge(answered.result));
      } else if (step.op === "iso") {
        fake.isoPath = step.path === null ? null : given(step.path);
        if (step.validity) {
          fake.validity = step.validity;
        }
        await fake.onIsoPath!();
      } else if (step.op === "dolphinEvent") {
        fake.onDolphinEvent!(step.event);
        await sleep(20);
        await manager.idle();
        await sleep(5);
      } else if (step.op === "keep") {
        await dolphinManager.projectPlusLook.keep(given(step.card));
      } else if (step.op === "lookRefresh") {
        await dolphinManager.projectPlusLook.refresh();
      } else if (step.op === "write") {
        fs.mkdirSync(path.dirname(real(step.rel)), { recursive: true });
        fs.writeFileSync(real(step.rel), step.text.split("<tmp>").join(escaped));
      } else if (step.op === "edit") {
        const value = JSON.parse(fs.readFileSync(real(step.rel), "utf8"));
        for (const key of step.remove ?? []) {
          delete value[key];
        }
        Object.assign(value, step.set ?? {});
        fs.writeFileSync(real(step.rel), JSON.stringify(value, null, 2));
      } else if (step.op === "touch") {
        // (The time the file has after it is the step's `mtimeNs`: what the Rust test sets.)
        fs.utimesSync(real(step.rel), step.seconds, step.seconds);
        step.mtimeNs = mtimeNs(real(step.rel));
      } else if (step.op === "rename") {
        fs.renameSync(real(step.from), real(step.to));
      } else if (step.op === "copy") {
        fs.copyFileSync(real(step.from), real(step.to));
        const { atime, mtime } = fs.statSync(real(step.from));
        fs.utimesSync(real(step.to), atime, mtime);
      } else if (step.op === "card") {
        fake.cards[step.game] = step.card && { ...step.card, sdPath: given(step.card.sdPath) };
      } else {
        fake.readyFails = step.fails;
      }
    } catch (err) {
      output = { error: String(err) };
    }
    const after = JSON.stringify(listing(cacheRoot));
    out.push(
      told({
        ...step,
        output,
        events: events.splice(0, events.length).map(([channel, payload]) => [channel, stateTold(payload)]),
        log: takeLog(),
        calls: calls.splice(0, calls.length),
        files: after === before ? "same" : JSON.parse(after),
      }),
    );
    before = after;
  }
  return out;
}

const invoke = (channel: string, payload: unknown = {}): Step => ({ op: "invoke", channel, payload });
const NETPLAY_DONE = { type: DolphinEventType.DOWNLOAD_COMPLETE, dolphinType: DolphinLaunchType.NETPLAY };
const MANIFEST = "cache/theme/manifest.json";
const SOURCES = "cache/theme/sources.json";
const REX = "rex-0.5";
const REX_JSON = `cache/theme/games/${REX}/card.json`;

async function setupRuns() {
  const runs: unknown[] = [];

  // Where the cache is.
  const places: Config[] = [
    { packaged: false, env: {} },
    { packaged: false, env: { PPO_USER_DATA_DIR: "<tmp>/elsewhere" } },
    { packaged: false, env: { PPO_USER_DATA_DIR: "  " } },
    { packaged: true, env: {} },
    { packaged: true, env: { PPO_ASSET_CACHE: "  <tmp>/own cache \t" } },
    { packaged: true, env: { PPO_ASSET_CACHE: " \t " } },
    { packaged: false, env: { PPO_ASSET_CACHE: "relative/cache" } },
    { packaged: true, env: { PPO_ASSET_CACHE: "<tmp>/own/" }, ensureFails: true },
  ];
  for (const config of places) {
    await setUp(config);
    runs.push(
      told({
        config,
        setup: {
          events: events.splice(0, events.length).map(([channel, payload]) => [channel, stateTold(payload)]),
          log: takeLog(),
          calls: calls.splice(0, calls.length),
        },
        steps: [],
      }),
    );
  }

  // The service over the made-up disc folder and SD card.
  {
    const config: Config = { packaged: true, env: { PPO_ASSET_CACHE: "<tmp>/cache", PPO_DISC_FOLDER: "<tmp>/disc" } };
    const manager = await setUp(config);
    const setup = {
      events: events.splice(0, events.length).map(([channel, payload]) => [channel, stateTold(payload)]),
      log: takeLog(),
      calls: calls.splice(0, calls.length),
    };
    const steps: Step[] = [
      invoke("gameAssets_getState"),
      invoke("gameAssets_extract"),
      { op: "dolphinEvent", event: NETPLAY_DONE },
      { op: "iso", path: "<tmp>/missing.iso" },
      { op: "iso", path: "<tmp>/game.iso", validity: IsoValidity.INVALID },
      { op: "iso", path: "<tmp>/game.iso", validity: IsoValidity.UNKNOWN },
      // The first extraction, and the cache taken as it is after it.
      { op: "iso", path: "<tmp>/game.iso", validity: IsoValidity.VALID },
      invoke("gameAssets_getState"),
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "lookRefresh" },
      { op: "dolphinEvent", event: NETPLAY_DONE },
      invoke("gameAssets_extract"),
      // A cache of an older launcher, and manifests changed by hand.
      { op: "edit", rel: MANIFEST, remove: ["sounds"] },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "edit", rel: MANIFEST, remove: ["items", "stages"] },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "edit", rel: MANIFEST, set: { sounds: {} } },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "edit", rel: MANIFEST, set: { sounds: 5, missing: "sound:x" } },
      { op: "iso", path: "<tmp>/game.iso" },
      invoke("gameAssets_extract"),
      { op: "edit", rel: MANIFEST, set: { stages: 0, missing: null } },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "write", rel: MANIFEST, text: "{}" },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "write", rel: MANIFEST, text: "[]" },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "write", rel: MANIFEST, text: '"words"' },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "write", rel: MANIFEST, text: "7" },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "write", rel: MANIFEST, text: "null" },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "write", rel: MANIFEST, text: "{ not JSON" },
      { op: "iso", path: "<tmp>/game.iso" },
      // The stamp: the same values in another order, another version, a card with another time.
      {
        op: "write",
        rel: SOURCES,
        text: JSON.stringify(
          {
            disc: { path: "<tmp>/disc", kind: "folder" },
            version: 1,
            sd: JSON.parse(fs.readFileSync(real("stamp-sd.json"), "utf8")),
          },
          null,
          2,
        ),
      },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "edit", rel: SOURCES, set: { version: 0 } },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "edit", rel: SOURCES, set: { more: true } },
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "touch", rel: "User/Wii/sd.raw", seconds: 1765000000.1234567 },
      { op: "iso", path: "<tmp>/game.iso" },
      // Project+ removed: its card's part of the look is kept, and the look is made from it.
      { op: "keep", card: "<tmp>/User/Wii/sd.raw" },
      { op: "rename", from: "User/Wii/sd.raw", to: "User/Wii/sd.away" },
      { op: "touch", rel: "cache/pplus-card", seconds: 1765000001.5 },
      { op: "lookRefresh" },
      { op: "dolphinEvent", event: NETPLAY_DONE },
      // The card comes (back): the Dolphin set-up's last event makes the look again.
      { op: "rename", from: "User/Wii/sd.away", to: "User/Wii/sd.raw" },
      {
        op: "dolphinEvent",
        event: { type: DolphinEventType.DOWNLOAD_COMPLETE, dolphinType: DolphinLaunchType.PLAYBACK },
      },
      { op: "dolphinEvent", event: { type: DolphinEventType.DOWNLOAD_START, dolphinType: DolphinLaunchType.NETPLAY } },
      { op: "dolphinEvent", event: NETPLAY_DONE },
      { op: "dolphinEvent", event: NETPLAY_DONE },
      // Another game's stage icons.
      invoke("gameAssets_getGameStageIcons", { game: "pplus" }),
      invoke("gameAssets_getGameStageIcons", { game: "no such game" }),
      invoke("gameAssets_getGameStageIcons", { game: "" }),
      invoke("gameAssets_getGameStageIcons", { game: null }),
      invoke("gameAssets_getGameStageIcons", { game: 5 }),
      invoke("gameAssets_getGameStageIcons", { game: ["rex-0.5"] }),
      invoke("gameAssets_getGameStageIcons", {}),
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "card", game: REX, card: { sdPath: "<tmp>/cards/missing.raw", folder: "rex" } },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "card", game: REX, card: { sdPath: "<tmp>/cards/rex.raw", folder: "rex" } },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "touch", rel: "cards/rex.raw", seconds: 1765000002 },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "edit", rel: REX_JSON, set: { stages: {} } },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "edit", rel: REX_JSON, set: { stages: "abc" } },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "edit", rel: REX_JSON, set: { stages: null } },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "edit", rel: REX_JSON, remove: ["stages"] },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "edit", rel: REX_JSON, set: { stages: { "5": "x", b: 1, "1": "y" }, size: "big" } },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "write", rel: REX_JSON, text: "null" },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "card", game: REX, card: { sdPath: "<tmp>/cards/rex.raw", folder: "other" } },
      { op: "touch", rel: "cards/rex.raw", seconds: 1765000003 },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "card", game: REX, card: { sdPath: "<tmp>/game.iso", folder: "rex" } },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      { op: "card", game: REX, card: { sdPath: "<tmp>/cards/rex.raw", folder: "rex" } },
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      // A new extraction empties the folder: the icons are read again after it.
      invoke("gameAssets_extract"),
      invoke("gameAssets_getGameStageIcons", { game: REX }),
      // An extraction that fails, and the next one.
      { op: "rename", from: "disc", to: "disc-away" },
      invoke("gameAssets_extract"),
      invoke("gameAssets_getState"),
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "rename", from: "disc-away", to: "disc" },
      { op: "lookRefresh" },
      // No disc any more: the plain look, the cache stays.
      { op: "iso", path: null },
      { op: "dolphinEvent", event: NETPLAY_DONE },
      invoke("gameAssets_getState"),
      { op: "iso", path: "" },
      { op: "iso", path: "<tmp>/game.iso", validity: IsoValidity.INVALID },
    ];
    runs.push(told({ config, setup, steps: await runSteps(manager, real("cache"), steps) }));
  }

  // The disc as an image: DolphinTool is asked for (it is not there), once the bundled Dolphin is ready.
  {
    const config: Config = { packaged: true, env: { PPO_ASSET_CACHE: "<tmp>/cache-iso" }, isoPath: "<tmp>/game.iso" };
    fake.validity = IsoValidity.VALID;
    const manager = await setUp(config);
    const setup = {
      events: events.splice(0, events.length).map(([channel, payload]) => [channel, stateTold(payload)]),
      log: takeLog(),
      calls: calls.splice(0, calls.length),
    };
    const steps: Step[] = [
      invoke("gameAssets_getState"),
      { op: "fail", what: "ready", fails: true },
      invoke("gameAssets_extract"),
      { op: "iso", path: "<tmp>/game.iso" },
      { op: "lookRefresh" },
      { op: "dolphinEvent", event: NETPLAY_DONE },
      { op: "keep", card: "<tmp>/User/Wii/sd.raw" },
      { op: "fail", what: "ready", fails: false },
      { op: "keep", card: "<tmp>/User/Wii/sd.raw" },
      { op: "keep", card: "<tmp>/User/Wii/none.raw" },
      { op: "keep", card: "<tmp>/game.iso" },
      invoke("gameAssets_getState"),
    ];
    runs.push(told({ config, setup, steps: await runSteps(manager, real("cache-iso"), steps) }));
  }

  // In development the disc's files are read from the repository's extracted copy when it is there.
  {
    fs.mkdirSync(real("game/rev1-extract/DATA/files"), { recursive: true });
    const config: Config = { packaged: false, env: { PPO_ASSET_CACHE: "<tmp>/cache-dev" }, isoPath: "<tmp>/game.iso" };
    const manager = await setUp(config);
    const setup = {
      events: events.splice(0, events.length).map(([channel, payload]) => [channel, stateTold(payload)]),
      log: takeLog(),
      calls: calls.splice(0, calls.length),
    };
    const steps: Step[] = [invoke("gameAssets_getState"), { op: "keep", card: "<tmp>/User/Wii/sd.raw" }];
    runs.push(told({ config, setup, steps: await runSteps(manager, real("cache-dev"), steps) }));
    fs.rmSync(real("game"), { recursive: true });
  }
  return runs;
}

// --- the manager by itself ---------------------------------------------------------------------------------------
/** What a stand-in for the extraction does: tells its progress, then gives a manifest or throws. */
type Extraction = { progress?: [number, number, string][]; manifest?: unknown; throws?: string; writes?: boolean };
type Fill = { manifest?: unknown; throws?: string } | null;
type ManagerCase = {
  name: string;
  disc: { kind: "folder" | "iso"; path: string };
  sd?: string;
  /** No disc is set. */
  none?: boolean;
  /** The stand-ins, one for each call in turn (the last one again after it). */
  extractions?: Extraction[];
  fills?: Fill[];
  /** Whether the manager is given a `needsFill` (the launcher's) or its own. */
  needsFill?: "default" | "always" | "never";
  /** The calls: a refresh, a forced one, two at once, a file changed by hand. */
  steps: (
    | { op: "refresh"; force?: boolean }
    | { op: "both"; force: [boolean, boolean] }
    | { op: "write"; rel: string; text: string }
    | { op: "touch"; rel: string; seconds: number; mtimeNs?: string }
    | { op: "state" }
  )[];
};

async function managerCases() {
  const full = {
    schemaVersion: 1,
    sounds: { a: "a.wav" },
    items: { "0": "i.png" },
    stages: { "1": "s.png" },
    missing: [],
  };
  const cases: ManagerCase[] = [
    {
      name: "an image's stamp has its size and time, the card's too",
      disc: { kind: "iso", path: "<tmp>/game.iso" },
      sd: "<tmp>/User/Wii/sd.raw",
      extractions: [
        {
          manifest: full,
          writes: true,
          progress: [
            [0, 3, "starting"],
            [1, 3, "one"],
            [3, 3, ""],
          ],
        },
      ],
      steps: [{ op: "refresh" }, { op: "refresh" }, { op: "state" }],
    },
    {
      name: "an image and no card",
      disc: { kind: "iso", path: "<tmp>/game.iso" },
      extractions: [{ manifest: full, writes: true }],
      steps: [{ op: "refresh" }, { op: "touch", rel: "game.iso", seconds: 1765000009.75 }, { op: "refresh" }],
    },
    {
      name: "a card that is not there is not in the stamp",
      disc: { kind: "folder", path: "<tmp>/disc" },
      sd: "<tmp>/User/Wii/none.raw",
      extractions: [{ manifest: full, writes: true }],
      steps: [{ op: "refresh" }, { op: "refresh" }],
    },
    {
      name: "an image that is not there",
      disc: { kind: "iso", path: "<tmp>/none.iso" },
      sd: "<tmp>/User/Wii/sd.raw",
      extractions: [{ manifest: full }],
      steps: [{ op: "refresh" }, { op: "refresh", force: true }, { op: "state" }],
    },
    {
      name: "a card folder's stamp",
      disc: { kind: "folder", path: "<tmp>/disc" },
      sd: "<tmp>/cards",
      extractions: [{ manifest: full, writes: true }],
      steps: [{ op: "touch", rel: "cards", seconds: 1765000004.25 }, { op: "refresh" }],
    },
    {
      name: "no disc",
      disc: { kind: "folder", path: "" },
      none: true,
      steps: [{ op: "refresh" }, { op: "refresh", force: true }],
    },
    {
      name: "what is missing is logged",
      disc: { kind: "folder", path: "<tmp>/disc" },
      extractions: [
        { manifest: { missing: ["texture:a", "sound:b"] } },
        { manifest: { missing: [null, 1, "s", [2, [3]], {}, true] } },
        { manifest: { missing: "words" } },
        { manifest: { missing: "" } },
        { manifest: { missing: { length: 2 } } },
        { manifest: { missing: 0 } },
        { manifest: { missing: null } },
        { manifest: {} },
        { manifest: [] },
        {
          manifest: { missing: [] },
          progress: [
            [5, 2, "past the end"],
            [0, 0, ""],
          ],
        },
      ],
      steps: Array.from({ length: 10 }, () => ({ op: "refresh" as const, force: true })),
    },
    {
      name: "an extraction that throws",
      disc: { kind: "folder", path: "<tmp>/disc" },
      extractions: [
        { throws: "the disc is no Brawl", progress: [[1, 9, "before it"]] },
        { manifest: full, writes: true },
        { throws: "" },
      ],
      steps: [{ op: "refresh" }, { op: "state" }, { op: "refresh" }, { op: "refresh", force: true }, { op: "refresh" }],
    },
    {
      name: "a cache from before the sounds is filled, with the launcher's rule",
      disc: { kind: "folder", path: "<tmp>/disc" },
      extractions: [{ manifest: { schemaVersion: 1, missing: [] }, writes: true }],
      fills: [
        { manifest: { ...full, missing: ["sound:a", "texture:x", "sound:b"] } },
        null,
        { throws: "no sound archive" },
        { manifest: { missing: null } },
        { manifest: {} },
        { manifest: { missing: "sound:" } },
        { manifest: { missing: ["x", 5] } },
        { manifest: { missing: ["sound:a", null] } },
        { manifest: { missing: [null] } },
        { manifest: { missing: [] } },
      ],
      needsFill: "default",
      steps: [{ op: "refresh" }, ...Array.from({ length: 10 }, () => ({ op: "refresh" as const }))],
    },
    {
      name: "the manager's own rule: sounds, items and stages",
      disc: { kind: "folder", path: "<tmp>/disc" },
      extractions: [{ manifest: full, writes: true }],
      fills: [{ manifest: full }],
      needsFill: "default",
      steps: [
        { op: "refresh" },
        { op: "refresh" },
        { op: "write", rel: "manifest.json", text: JSON.stringify({ ...full, stages: null }) },
        { op: "refresh" },
        { op: "write", rel: "manifest.json", text: JSON.stringify({ ...full, items: "" }) },
        { op: "refresh" },
        { op: "write", rel: "manifest.json", text: JSON.stringify({ ...full, sounds: 0 }) },
        { op: "refresh" },
        { op: "write", rel: "manifest.json", text: JSON.stringify({ ...full, sounds: [], items: {}, stages: "x" }) },
        { op: "refresh" },
        { op: "write", rel: "manifest.json", text: "[1]" },
        { op: "refresh" },
        { op: "write", rel: "manifest.json", text: "0" },
        { op: "refresh" },
      ],
    },
    {
      name: "no fill is given",
      disc: { kind: "folder", path: "<tmp>/disc" },
      extractions: [{ manifest: { missing: [] }, writes: true }],
      needsFill: "always",
      steps: [{ op: "refresh" }, { op: "refresh" }],
    },
    {
      name: "calls that overlap get the one answer",
      disc: { kind: "folder", path: "<tmp>/disc" },
      extractions: [{ manifest: full, writes: true, progress: [[1, 2, "a"]] }],
      steps: [
        { op: "both", force: [false, false] },
        { op: "both", force: [false, true] },
        { op: "both", force: [true, false] },
        { op: "both", force: [true, true] },
      ],
    },
    {
      name: "a stamp or a manifest that does not read",
      disc: { kind: "folder", path: "<tmp>/disc" },
      extractions: [{ manifest: full, writes: true }],
      steps: [
        { op: "refresh" },
        { op: "write", rel: "sources.json", text: "" },
        { op: "refresh" },
        { op: "write", rel: "sources.json", text: '{"version":1,"disc":{"kind":"folder","path":"<tmp>/disc"}}' },
        { op: "refresh" },
        { op: "write", rel: "sources.json", text: '{"version":1.0,"disc":{"path":"<tmp>/disc","kind":"folder"}}' },
        { op: "refresh" },
        { op: "write", rel: "sources.json", text: ' {"version":1e0,"disc":{"kind":"folder","path":"<tmp>\\/disc"}}\n' },
        { op: "refresh" },
        { op: "write", rel: "sources.json", text: '{"version":"1","disc":{"kind":"folder","path":"<tmp>/disc"}}' },
        { op: "refresh" },
        { op: "write", rel: "sources.json", text: '{"version":1,"disc":{"kind":"folder","path":"<tmp>\\\\disc"}}' },
        { op: "refresh" },
        {
          op: "write",
          rel: "sources.json",
          text: '{"version":1,"disc":{"kind":"folder","path":"<tmp>/disc"},"sd":null}',
        },
        { op: "refresh" },
        { op: "write", rel: "sources.json", text: '{"disc":{"kind":"folder","path":"<tmp>/disc"},"1":2,"version":1}' },
        { op: "refresh" },
        { op: "write", rel: "sources.json", text: '\ufeff{"version":1,"disc":{"kind":"folder","path":"<tmp>/disc"}}' },
        { op: "refresh" },
      ],
    },
  ];

  const out: unknown[] = [];
  for (const [index, c] of cases.entries()) {
    const cacheDir = real(`manager/${index}`);
    let extractions = 0;
    let fills = 0;
    const seen: unknown[] = [];
    const extract = async (opts: any) => {
      const how = c.extractions![Math.min(extractions++, c.extractions!.length - 1)];
      seen.push(told({ extract: { ...opts, onProgress: typeof opts.onProgress } }));
      for (const [done, total, label] of how.progress ?? []) {
        opts.onProgress(done, total, label);
      }
      if (how.throws !== undefined) {
        throw new Error(how.throws);
      }
      if (how.writes) {
        fs.writeFileSync(path.join(cacheDir, "manifest.json"), JSON.stringify(how.manifest, null, 2));
      }
      return how.manifest as any;
    };
    const fill = c.fills
      ? async (opts: any) => {
          const how = c.fills![Math.min(fills++, c.fills!.length - 1)];
          seen.push(told({ fill: opts }));
          if (how === null) {
            return null;
          }
          if (how.throws !== undefined) {
            throw new Error(how.throws);
          }
          return how.manifest as any;
        }
      : undefined;
    const needsFill = c.needsFill === "always" ? () => true : c.needsFill === "never" ? () => false : undefined;
    const manager = new GameAssetsManager(
      cacheDir,
      async () =>
        c.none
          ? null
          : {
              disc: {
                ...c.disc,
                path: given(c.disc.path),
                ...(c.disc.kind === "iso" ? { dolphinToolPath: "tool" } : {}),
              } as any,
              ...(c.sd === undefined ? {} : { sdRawPath: given(c.sd) }),
            },
      extract,
      fill,
      ...(needsFill ? [needsFill] : []),
    );
    const states: unknown[] = [];
    manager.onStateChange((state) => states.push(JSON.parse(JSON.stringify(state))));
    const steps: unknown[] = [];
    for (const step of c.steps) {
      let output: unknown = null;
      try {
        if (step.op === "refresh") {
          output = await manager.refresh(step.force === undefined ? undefined : { force: step.force });
        } else if (step.op === "both") {
          const [a, b] = [manager.refresh({ force: step.force[0] }), manager.refresh({ force: step.force[1] })];
          output = { same: (await a) === (await b), state: await a };
        } else if (step.op === "write") {
          fs.writeFileSync(path.join(cacheDir, step.rel), step.text.split("<tmp>").join(escaped));
        } else if (step.op === "touch") {
          fs.utimesSync(real(step.rel), step.seconds, step.seconds);
          step.mtimeNs = mtimeNs(real(step.rel));
        } else {
          output = manager.getState();
        }
      } catch (err) {
        output = { error: String(err) };
      }
      steps.push(
        told({
          ...step,
          output: output === undefined ? null : output,
          states: states.splice(0, states.length),
          log: takeLog(),
          seen: seen.splice(0, seen.length),
          files: listing(cacheDir),
        }),
      );
    }
    out.push({ ...c, steps });
  }
  return out;
}

async function main() {
  // (Nothing of a run can land in the repository: the current folder is one of the scratch folder's.)
  fs.mkdirSync(real("cwd"), { recursive: true });
  process.cwd = () => real("cwd");

  for (const [rel, data] of DISC) {
    putFile(`disc/DATA/files/${rel}`, data, 1764000000);
  }
  putFile("game.iso", Buffer.from("not a disc image, only a file that is there"), 1764000001.5);
  putImage("User/Wii/sd.raw", 16, false, SD, 1764000002.25);
  putImage("cards/rex.raw", 16, true, REX_CARD, 1764000003);
  // (The card's part of the stamp, for the step that writes the stamp's values in another order.)
  const sd = fs.statSync(real("User/Wii/sd.raw"));
  fs.writeFileSync(
    real("stamp-sd.json"),
    JSON.stringify({ mtimeMs: sd.mtimeMs, size: sd.size, path: "<tmp>\\User\\Wii\\sd.raw" }),
  );

  const runs = await setupRuns();
  const manager = await managerCases();
  const out = { fixed: FIXED, schemes, world, runs, manager, manifests };
  fs.rmSync(dir, { recursive: true, force: true });
  console.log(JSON.stringify(out, null, 1));
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
