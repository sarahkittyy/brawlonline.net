/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, no-await-in-loop, no-restricted-syntax, no-bitwise */
/**
 * Project Punch as the page uses it: the real setup.ts (`setupProjectPunchIpc`) with Electron and the Dolphin
 * manager stood in for, GitHub stood in for by the global `fetch` (the store setup.ts makes uses it), on a scratch
 * folder with P+'s plain card made here; and project_punch.ts' own helpers over many inputs.
 *
 * Helpers: `parseRelease` of GitHub answers (every field wrong in turn), `cardPathOf` of zip entry names,
 * `patchBootToTraining` and `addMenuPadCodes` of codesets (the boot case at every alignment, patched already,
 * cut short, codesets' ends and not), MENU_PAD_CODES.
 *
 * Steps: each invokes a channel (or changes a stand-in: GitHub's answers, the release, P+'s card or release, the
 * environment) and has the answer as the bridge sends it (or the rejection's text), the states sent, the calls
 * of the Dolphin manager, the requests GitHub got, the log's lines, the folder (manifest.json as text) and the
 * files on Project Punch's card. The zips (zips of every kind, damaged ones too) and the cards' contents are in
 * the file; the cards are made by fat_image's makeEmptyFat32Image and fat32_writer, which the Rust test does the
 * same way. The folder is written "<dir>", a time "<time>".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/project_punch/tests/golden/project_punch.golden.ts src-tauri/crates/project_punch/tests/golden/project_punch.json.gz
 */
import { createHash } from "crypto";
import fs from "fs";
import Module from "module";
import path from "path";
import zlib from "zlib";

Object.defineProperty(process, "type", { value: "browser" });

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\dolphin_games\\punch";
fs.rmSync(SCRATCH, { recursive: true, force: true });
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = SCRATCH;

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const sent: [string, unknown][] = [];
const logged: string[] = [];
let packaged = true;
const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => logged.push(`${level} (${scope}): ${args.join(" ")}`);
  }
  return log;
};
let encodeForBridge: (value: unknown) => unknown = (v) => v;
const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: {
        get isPackaged() {
          return packaged;
        },
      },
      ipcMain: {
        handle: (name: string, handler: any) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
      },
      ipcRenderer: {},
      BrowserWindow: {
        getAllWindows: () => [
          {
            webContents: {
              send: (channel: string, payload: unknown) => sent.push([channel, encodeForBridge(payload)]),
            },
          },
        ],
      },
    };
  }
  if (request === "electron-log") {
    return { __esModule: true, default: { ...logOf(""), scope: (name: string) => logOf(name) } };
  }
  return originalLoad.call(this, request, ...rest);
};

import { encode } from "../../../../../src/tauri/codec";
import setupProjectPunchIpc from "../../../../../src/dolphin/project_punch/setup";
import {
  addMenuPadCodes,
  cardPathOf,
  MENU_PAD_CODES,
  parseRelease,
  patchBootToTraining,
} from "../../../../../src/dolphin/project_punch/project_punch";
import { PLUGIN_SD_PATH } from "../../../../../src/dolphin/install/paths";
import { FatImage } from "@brawl_assets/fat32";
import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image, pattern } from "@brawl_assets/testing/fat_image";

encodeForBridge = encode;
const sha = (b: Buffer) => createHash("sha256").update(b).digest("hex");
const API = "https://api.github.com/repos/WispSSBM/ProjectPunch/releases";
const DL = "https://github.com/WispSSBM/ProjectPunch/releases/download/";

// --- the helpers.
const BOOT = [0x41a0ff84, 0x38951b54, 0x38a00000, 0x48000038, 0x38951c94, 0x38a00014];
const GCT_END = Buffer.from("f000000000000000", "hex");
/** `size` bytes of pattern with the boot case at `at` (or none) and a codeset's end (or not). */
function codeset(size: number, seed: number, at: number | null, end = true, second = BOOT[1]): Buffer {
  const b = pattern(size, seed);
  if (at !== null) {
    BOOT.forEach((w, i) => b.writeUInt32BE(i === 1 ? second : w, at + i * 4));
  }
  if (end) {
    GCT_END.copy(b, b.length - 8);
  }
  return b;
}

function helpers() {
  const asset = {
    name: "ProjectPunch-1.3.1.zip",
    size: 37697,
    digest: `sha256:${"a".repeat(64)}`,
    browser_download_url: `${DL}v1.3.1/ProjectPunch-1.3.1.zip`,
  };
  const releases: unknown[] = [
    null,
    5,
    "text",
    [],
    {},
    { message: "Not Found" },
    { tag_name: "v1.3.1", assets: [asset] },
    { tag_name: "v1.3.1", assets: [] },
    { tag_name: "v1.3.1", assets: {} },
    { tag_name: "v1.3.1" },
    { tag_name: 131, assets: [asset] },
    { tag_name: "", assets: [asset] },
    { tag_name: "a".repeat(40), assets: [asset] },
    { tag_name: "a".repeat(41), assets: [asset] },
    { tag_name: "v1.3.1 beta", assets: [asset] },
    { tag_name: "v1_3+1-rc.2", assets: [asset] },
    { tag_name: "v1.3.1\n", assets: [asset] },
    { tag_name: "vé", assets: [asset] },
    { tag_name: "../x", assets: [asset] },
    { tag_name: "v1", assets: [null, 5, { name: 3 }, asset] },
    { tag_name: "v1", assets: [{ ...asset, name: "notes.txt" }, asset] },
    { tag_name: "v1", assets: [{ ...asset, name: "BIG.ZIP" }] },
    { tag_name: "v1", assets: [{ ...asset, name: "x.zip.sig" }] },
    { tag_name: "v1", assets: [{ ...asset, name: ".zip" }] },
    { tag_name: "v1", assets: [{ ...asset, browser_download_url: "https://evil.example/x.zip" }] },
    { tag_name: "v1", assets: [{ ...asset, browser_download_url: `${DL}` }] },
    { tag_name: "v1", assets: [{ ...asset, browser_download_url: DL.toUpperCase() + "x.zip" }] },
    { tag_name: "v1", assets: [{ ...asset, browser_download_url: 5 }] },
    { tag_name: "v1", assets: [{ ...asset, size: 0 }] },
    { tag_name: "v1", assets: [{ ...asset, size: -1 }] },
    { tag_name: "v1", assets: [{ ...asset, size: 1.5 }] },
    { tag_name: "v1", assets: [{ ...asset, size: 16 * 1024 * 1024 }] },
    { tag_name: "v1", assets: [{ ...asset, size: 16 * 1024 * 1024 + 1 }] },
    { tag_name: "v1", assets: [{ ...asset, size: "37697" }] },
    { tag_name: "v1", assets: [{ ...asset, size: 1e-300 }] },
    { tag_name: "v1", assets: [{ ...asset, digest: undefined }] },
    { tag_name: "v1", assets: [{ ...asset, digest: null }] },
    { tag_name: "v1", assets: [{ ...asset, digest: `SHA256:${"A".repeat(64)}` }] },
    { tag_name: "v1", assets: [{ ...asset, digest: `sha256:${"a".repeat(63)}` }] },
    { tag_name: "v1", assets: [{ ...asset, digest: `sha256:${"a".repeat(65)}` }] },
    { tag_name: "v1", assets: [{ ...asset, digest: `sha512:${"a".repeat(64)}` }] },
    { tag_name: "v1", assets: [{ ...asset, digest: `sha256:${"g".repeat(64)}` }] },
    { tag_name: "v1", assets: [{ ...asset, digest: ` sha256:${"a".repeat(64)}` }] },
    { tag_name: "v1", assets: [{ ...asset, digest: `sha256:${"a".repeat(64)}\n` }] },
    { tag_name: "v1", assets: [{ ...asset, extra: [1, 2] }], body: "notes" },
  ];
  const parsed = releases.map((r) => {
    const json = JSON.stringify(r);
    try {
      return { json, release: parseRelease(JSON.parse(json)) };
    } catch (err) {
      return { json, error: String(err) };
    }
  });
  const names = [
    "Project+/pf/plugins/ProjectPunch.rel",
    "ProjectPunch-1.3.1/Project+/ppunch/actions.bin",
    "README.md",
    "Project+/../evil.rel",
    "Project+/",
    "Project+",
    "project+/pf/x.rel",
    "PROJECT+/a",
    "a/b/Project+/c/Project+/d",
    "Project+\\pf\\plugins\\w.rel",
    "./Project+/./a//b",
    "Project+/a/../b",
    "Project+/a/..x",
    "Project+/C:/x",
    "Project+/a:b",
    "x:/Project+/a",
    "/Project+/a",
    "Project+ /a",
    "Projectplus/a",
    "Project+/ /a",
    "Project+/.",
    "Project+/./",
    "",
    "/",
    "Project+/é/ü.bin",
    "Project+/pf/plugins/PPOnline.rel",
    "Project+/pf/plugins/ppOnline.REL",
  ];
  const paths = names.map((name) => ({ name, path: cardPathOf(name) }));
  const buffers: { name: string; data: Buffer }[] = [];
  for (const at of [0, 4, 8, 0x400, 0x401, 0x402, 0x403, 4096 - 32, 4096 - 28, 4096 - 24]) {
    buffers.push({ name: `boot at ${at}`, data: codeset(4096, at + 7, at, false) });
  }
  buffers.push({ name: "boot then end", data: codeset(4096, 1, 0x400) });
  buffers.push({ name: "patched", data: codeset(4096, 1, 0x400, true, 0x38951870) });
  buffers.push({ name: "other second word", data: codeset(4096, 1, 0x400, true, 0x38951b55) });
  buffers.push({
    name: "two boot cases",
    data: (() => {
      const b = codeset(4096, 2, 0x100);
      BOOT.forEach((w, i) => b.writeUInt32BE(w, 0x800 + i * 4));
      return b;
    })(),
  });
  buffers.push({ name: "no boot", data: codeset(4096, 3, null) });
  buffers.push({ name: "empty", data: Buffer.alloc(0) });
  buffers.push({ name: "only end", data: Buffer.from(GCT_END) });
  buffers.push({ name: "16 bytes ending", data: Buffer.concat([Buffer.alloc(8, 1), GCT_END]) });
  buffers.push({ name: "odd length ending", data: Buffer.concat([Buffer.alloc(9, 1), GCT_END]) });
  buffers.push({
    name: "ending f0 01",
    data: Buffer.concat([Buffer.alloc(8, 1), Buffer.from("f000000000000001", "hex")]),
  });
  buffers.push({ name: "with codes", data: addMenuPadCodes(codeset(256, 4, 0x20))! });
  buffers.push({ name: "codes inside", data: Buffer.concat([MENU_PAD_CODES, Buffer.alloc(3)]) });
  buffers.push({ name: "boot cut short", data: codeset(4096, 5, 4096 - 24, false).subarray(0, 4096 - 4) });
  const codesets = buffers.map(({ name, data }) => {
    const training = patchBootToTraining(data);
    const codes = addMenuPadCodes(data);
    return {
      name,
      data: data.toString("base64"),
      training: training && { size: training.length, sha256: sha(training) },
      codes: codes && { size: codes.length, sha256: sha(codes), same: codes === data },
    };
  });
  return { parsed, paths, codesets, menuPadCodes: MENU_PAD_CODES.toString("hex") };
}

// --- zips.
function crc32(b: Buffer): number {
  let c = ~0;
  for (const x of b) {
    c ^= x;
    for (let k = 0; k < 8; k++) {
      c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
    }
  }
  return ~c >>> 0;
}
type ZipEntry = { name: string; data: Buffer; method?: number; flags?: number; crc?: number; size?: number };
function makeZip(entries: ZipEntry[]): Buffer {
  const parts: Buffer[] = [];
  const central: Buffer[] = [];
  let at = 0;
  for (const e of entries) {
    const method = e.method ?? 8;
    const packed = method === 8 ? zlib.deflateRawSync(e.data) : e.data;
    const crc = e.crc ?? crc32(e.data);
    const size = e.size ?? e.data.length;
    const name = Buffer.from(e.name);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(e.flags ?? 0, 6);
    local.writeUInt16LE(method, 8);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(packed.length, 18);
    local.writeUInt32LE(size, 22);
    local.writeUInt16LE(name.length, 26);
    const head = Buffer.alloc(46);
    head.writeUInt32LE(0x02014b50, 0);
    head.writeUInt16LE(20, 4);
    head.writeUInt16LE(20, 6);
    head.writeUInt16LE(e.flags ?? 0, 8);
    head.writeUInt16LE(method, 10);
    head.writeUInt32LE(crc, 16);
    head.writeUInt32LE(packed.length, 20);
    head.writeUInt32LE(size, 24);
    head.writeUInt16LE(name.length, 28);
    head.writeUInt32LE(at, 42);
    central.push(head, name);
    parts.push(local, name, packed);
    at += 30 + name.length + packed.length;
  }
  const cd = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(cd.length, 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...parts, cd, end]);
}
const REL = "Project+/pf/plugins/ProjectPunch.rel";
const v1Entries: ZipEntry[] = [
  { name: "ProjectPunch-1.3.0/", data: Buffer.alloc(0), method: 0 },
  { name: REL, data: pattern(5000, 11) },
  { name: "Project+/ppunch/actions.bin", data: pattern(300, 12) },
  { name: "ProjectPunch.map", data: pattern(100, 13) },
  { name: "README.md", data: Buffer.from("readme") },
  { name: "Project+/pf/plugins/PPOnline.rel", data: pattern(50, 14) },
];
const zips: Record<string, Buffer> = {
  v1: makeZip(v1Entries),
  v2: makeZip([
    { name: REL, data: pattern(5200, 21) },
    { name: "Project+/ppunch/new.bin", data: pattern(10, 22), method: 0 },
  ]),
  "no plugin": makeZip([{ name: "Project+/ppunch/actions.bin", data: pattern(300, 12) }]),
  "plugin deeper": makeZip([{ name: "Project+/pf/plugins/sub/x.rel", data: pattern(30, 1) }]),
  "plugin named .rel": makeZip([{ name: "Project+/pf/plugins/.rel", data: pattern(30, 1) }]),
  "not a zip": Buffer.from("PK this is not a zip at all, not at all"),
  "cut short": makeZip(v1Entries).subarray(0, 4000),
  "bad local header": (() => {
    const z = makeZip([{ name: REL, data: pattern(500, 2) }]);
    z.writeUInt32LE(0x11111111, 0);
    return z;
  })(),
  "bad crc": makeZip([{ name: REL, data: pattern(500, 2), crc: 1234 }]),
  "bad crc no check": makeZip([{ name: REL, data: pattern(500, 2), crc: 1234, flags: 8 }]),
  "bad size": makeZip([{ name: REL, data: pattern(500, 2), size: 499 }]),
  "bad deflate": (() => {
    const data = pattern(500, 3);
    const z = makeZip([{ name: REL, data }]);
    z.fill(0xff, 30 + REL.length, 30 + REL.length + 8);
    return z;
  })(),
  "method 12": makeZip([{ name: REL, data: pattern(500, 2), method: 12 }]),
  encrypted: makeZip([{ name: REL, data: pattern(500, 2), flags: 1 }]),
  "malicious name": makeZip([{ name: "../Project+/pf/plugins/x.rel", data: pattern(5, 2) }]),
  "backslash name": makeZip([{ name: "Project+\\pf\\plugins\\x.rel", data: pattern(5, 2) }]),
  duplicates: makeZip([
    { name: REL, data: pattern(400, 31) },
    { name: "Project+/a.bin", data: pattern(40, 32) },
    { name: REL, data: pattern(410, 33) },
  ]),
  "index names": makeZip([
    { name: "7", data: pattern(4, 1) },
    { name: "Project+/b.bin", data: pattern(4, 2) },
    { name: "0", data: pattern(4, 3) },
    { name: REL, data: pattern(4, 4) },
  ]),
  "too many": makeZip(
    Array.from({ length: 201 }, (_, i) => ({ name: `Project+/f/${i}.bin`, data: pattern(2, i) })).concat([
      { name: REL, data: pattern(4, 4) },
    ]),
  ),
  "file too large": makeZip([{ name: REL, data: pattern(4, 4), size: 16 * 1024 * 1024 + 1, method: 0 }]),
  stored: makeZip([
    { name: REL, data: pattern(700, 41), method: 0 },
    { name: "Project+/BOOST.GCT", data: pattern(64, 42), method: 0 },
  ]),
};

async function main() {
  const out = helpers();

  // --- P+'s cards.
  const cardFiles: Record<string, [string, Buffer][]> = {
    plain: [
      ["/Project+/BOOST.GCT", codeset(4096, 3, 0x400)],
      ["/Project+/NETBOOST.GCT", codeset(4096, 4, 0x400)],
      ["/Project+/pf/plugins/AsyncRSP.rel", pattern(700, 5)],
      [PLUGIN_SD_PATH, pattern(900, 6)],
    ],
    odd: [
      ["/Project+/BOOST.GCT", codeset(2048, 7, null)],
      ["/Project+/NETBOOST.GCT", codeset(2048, 8, 0x200, false)],
    ],
  };
  const cardSha: Record<string, string> = {};
  const makeCard = async (name: string, file: string) => {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.rmSync(file, { force: true });
    await makeEmptyFat32Image(file, { clusters: 70000 });
    const vol = await Fat32Volume.open(file, { writable: true });
    for (const [p, data] of cardFiles[name]) {
      await vol.writeFile(p, data);
    }
    await vol.close();
    cardSha[name] = sha(fs.readFileSync(file));
  };

  // --- the stand-ins.
  type GitHub = "ok" | "404" | "text" | "empty" | "not found" | "throws" | "bom";
  let github: GitHub = "ok";
  let release = { tag: "v1.3.0", zip: "v1", digest: null as string | null, size: null as number | null };
  let download: "ok" | "500" | "throws" = "ok";
  let cancelOnDownload = false;
  const requests: unknown[] = [];
  (globalThis as any).fetch = async (input: unknown, init: any = {}) => {
    const url = String(input);
    const headers = Object.entries((init.headers ?? {}) as Record<string, string>);
    requests.push({ url, headers, signal: !!init.signal });
    const zip = zips[release.zip];
    const name = `ProjectPunch-${release.tag.replace(/^v/, "")}.zip`;
    if (url.startsWith(API)) {
      if (github === "throws") {
        throw new Error("getaddrinfo ENOTFOUND api.github.com");
      }
      if (github === "404") {
        return new Response("{}", { status: 404 });
      }
      if (github === "text") {
        return new Response("<html>rate limited</html>", { status: 200 });
      }
      if (github === "empty") {
        return new Response("", { status: 200 });
      }
      if (github === "not found") {
        return new Response(JSON.stringify({ message: "Not Found" }), { status: 200 });
      }
      const body = JSON.stringify({
        tag_name: release.tag,
        assets: [
          {
            name,
            size: release.size ?? zip.length,
            digest: release.digest ?? `sha256:${sha(zip)}`,
            browser_download_url: `${DL}${release.tag}/${name}`,
          },
        ],
      });
      return new Response(github === "bom" ? `\ufeff${body}` : body, { status: 200 });
    }
    if (url === `${DL}${release.tag}/${name}`) {
      if (cancelOnDownload) {
        cancelOnDownload = false;
        await handlers.get("projectPunch_cancel")!({}, {});
      }
      if (download === "throws") {
        throw new Error("socket hang up");
      }
      if (download === "500") {
        return new Response("no", { status: 500 });
      }
      return new Response(new Uint8Array(zip), { status: 200 });
    }
    return new Response("", { status: 404 });
  };
  const calls: unknown[] = [];
  let netplay = path.join(dir, "netplay");
  let source = path.join(dir, "pplus", "sd.raw");
  let pplus = "v3.2.1";
  let launch: "ok" | "fallback" | "throws" = "ok";
  let onClosed: (() => void) | null = null;
  const dolphin = {
    netplayFolder: () => netplay,
    plainSdCardImage: () => source,
    pplusReleaseVersion: () => pplus,
    removeCardWithEmissaryLinks: async (card: string, remove: () => Promise<void>) => {
      calls.push(["removeCardWithEmissaryLinks", card]);
      await remove();
    },
    launchProjectPunch: async (card: string, closed: () => void) => {
      calls.push(["launchProjectPunch", card]);
      onClosed = closed;
      if (launch === "throws") {
        throw new Error("Dolphin could not start");
      }
      return launch === "fallback" ? { emissaryFallback: { reason: "missing" } } : {};
    },
  };

  const told = (value: unknown) =>
    JSON.parse(
      JSON.stringify(value)
        .split(JSON.stringify(dir).slice(1, -1))
        .join("<dir>")
        .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, "<time>"),
    );
  async function cardOf(image: string): Promise<unknown> {
    if (!fs.existsSync(image)) {
      return null;
    }
    const fat = await FatImage.open(image);
    const files: unknown[] = [];
    const walk = async (at: string) => {
      for (const e of await fat.readdir(at)) {
        if (e.name === "." || e.name === "..") {
          continue;
        }
        const p = `${at === "/" ? "" : at}/${e.name}`;
        if (e.isDirectory) {
          files.push({ path: p });
          await walk(p);
        } else {
          const data = await fat.readFile(p);
          files.push({ path: p, size: data.length, sha256: sha(data) });
        }
      }
    };
    try {
      await walk("/");
    } finally {
      await fat.close();
    }
    return files;
  }
  function tree(at: string, rel = ""): unknown[] {
    if (!fs.existsSync(at)) {
      return [];
    }
    const list: unknown[] = [];
    for (const name of fs.readdirSync(at).sort()) {
      const p = path.join(at, name);
      const r = rel ? `${rel}/${name}` : name;
      // (A file being deleted, a handle to it still open: not there.)
      let stat: fs.Stats;
      try {
        stat = fs.statSync(p);
      } catch {
        continue;
      }
      if (stat.isDirectory()) {
        list.push({ path: r });
        list.push(...tree(p, r));
      } else if (name === "manifest.json") {
        list.push({ path: r, text: fs.readFileSync(p, "utf8") });
      } else {
        list.push({ path: r, size: stat.size });
      }
    }
    return list;
  }

  const steps: unknown[] = [];
  const run = async (step: Record<string, any>) => {
    let output: unknown = null;
    try {
      if (step.op === "invoke") {
        const answered = await handlers.get(step.channel)!({}, step.payload ?? {});
        output = encode(answered.result);
      } else if (step.op === "closed") {
        onClosed?.();
      } else if (step.op === "card") {
        await makeCard(step.name, path.join(dir, step.at));
      } else if (step.op === "set") {
        github = step.github ?? github;
        download = step.download ?? download;
        release = step.release ? { digest: null, size: null, ...step.release } : release;
        cancelOnDownload = step.cancelOnDownload ?? cancelOnDownload;
        netplay = step.netplay ? path.join(dir, step.netplay) : netplay;
        source = step.source ? path.join(dir, step.source) : source;
        pplus = step.pplus ?? pplus;
        launch = step.launch ?? launch;
      } else if (step.op === "write") {
        const vol = await Fat32Volume.open(path.join(dir, step.image), { writable: true });
        await vol.writeFile(step.path, Buffer.from(step.data, "base64"));
        await vol.close();
      } else if (step.op === "rm") {
        fs.rmSync(path.join(dir, step.path), { recursive: true, force: true });
      } else if (step.op === "setup") {
        for (const key of ["PPO_TEST_MODE", "PPO_PROJECT_PUNCH_TAG"]) {
          delete process.env[key];
        }
        Object.assign(process.env, step.env);
        packaged = step.isPackaged;
        setupProjectPunchIpc({ dolphinManager: dolphin as any });
        output = [...handlers.keys()];
      }
    } catch (err) {
      output = { error: String(err) };
    }
    await new Promise((resolve) => setTimeout(resolve, 50));
    steps.push(
      told({
        ...step,
        output,
        events: sent.splice(0, sent.length),
        calls: calls.splice(0, calls.length),
        requests: requests.splice(0, requests.length),
        log: logged.splice(0, logged.length).filter((line) => !line.startsWith("error (ipc)")),
        tree: tree(path.join(netplay, "project-punch")),
        card: await cardOf(path.join(netplay, "project-punch", "sd.raw")),
      }),
    );
  };
  const invoke = (channel: string, payload?: Record<string, unknown>) =>
    run({ op: "invoke", channel, ...(payload ? { payload } : {}) });

  await run({ op: "card", name: "plain", at: "pplus/sd.raw" });
  await run({ op: "setup", env: {}, isPackaged: true });
  await invoke("projectPunch_getState", { refresh: false });
  await invoke("projectPunch_play");
  for (const g of ["404", "text", "empty", "not found", "throws", "bom", "ok"]) {
    await run({ op: "set", github: g });
    await invoke("projectPunch_getState", { refresh: true });
  }
  await invoke("projectPunch_getState", {});
  await invoke("projectPunch_install");
  await invoke("projectPunch_getState", { refresh: false });
  await invoke("projectPunch_install");
  await invoke("projectPunch_play");
  await invoke("projectPunch_install");
  await invoke("projectPunch_remove");
  await invoke("projectPunch_play");
  await run({ op: "closed" });
  await invoke("projectPunch_getState", { refresh: false });
  // An update: files written, the release's dropped files deleted, what the game wrote kept.
  await run({
    op: "write",
    image: "netplay/project-punch/sd.raw",
    path: "/Project+/ppunch/settings.bin",
    data: pattern(64, 20).toString("base64"),
  });
  await run({ op: "set", release: { tag: "v1.3.1", zip: "v2" } });
  await invoke("projectPunch_getState", { refresh: true });
  await invoke("projectPunch_install");
  // A card from an older launcher: Training boot only; Play adds the controller codes.
  await run({
    op: "write",
    image: "netplay/project-punch/sd.raw",
    path: "/Project+/BOOST.GCT",
    data: patchBootToTraining(codeset(4096, 3, 0x400))!.toString("base64"),
  });
  await run({ op: "set", launch: "fallback" });
  await invoke("projectPunch_play");
  await run({ op: "closed" });
  await run({ op: "set", launch: "throws" });
  await invoke("projectPunch_play");
  await run({ op: "set", launch: "ok" });
  // Every kind of zip.
  // (In a folder of their own, each with its own tag: node-stream-zip keeps a zip it cannot open open, so its
  // file cannot be deleted while the launcher runs, nor the download folder, nor the folder.)
  await run({ op: "set", netplay: "netplay3" });
  for (const [i, zip] of Object.keys(zips)
    .filter((z) => z !== "v1" && z !== "v2")
    .entries()) {
    await run({ op: "set", release: { tag: `v2.0.${i + 10}`, zip } });
    await invoke("projectPunch_install");
  }
  await run({ op: "set", netplay: "netplay" });
  await run({ op: "set", release: { tag: "v2.0.1", zip: "v1", digest: `sha256:${"0".repeat(64)}` } });
  await invoke("projectPunch_install");
  await run({ op: "set", release: { tag: "v2.0.1", zip: "v1", size: 100 } });
  await invoke("projectPunch_install");
  await run({ op: "set", release: { tag: "v2.0.1", zip: "v1" }, download: "500" });
  await invoke("projectPunch_install");
  await run({ op: "set", download: "throws" });
  await invoke("projectPunch_install");
  await run({ op: "set", download: "ok", cancelOnDownload: true });
  await invoke("projectPunch_install");
  await invoke("projectPunch_cancel");
  await run({ op: "set", github: "404" });
  await invoke("projectPunch_install");
  await run({ op: "set", github: "ok" });
  // A new P+ release: the card is made again.
  await run({ op: "set", pplus: "v3.2.2" });
  await invoke("projectPunch_getState", { refresh: false });
  await invoke("projectPunch_play");
  await invoke("projectPunch_install");
  // P+'s card gone, then P+'s card with codesets Project Punch cannot change.
  await run({ op: "set", source: "pplus/missing.raw", pplus: "v3.2.3" });
  await invoke("projectPunch_install");
  await run({ op: "card", name: "odd", at: "pplus/odd.raw" });
  await run({ op: "set", source: "pplus/odd.raw" });
  await invoke("projectPunch_install");
  await invoke("projectPunch_play");
  await run({ op: "closed" });
  // The netplay folder moves: a store of the new folder.
  await run({ op: "set", netplay: "netplay2" });
  await invoke("projectPunch_getState", { refresh: false });
  await invoke("projectPunch_remove");
  await run({ op: "set", netplay: "netplay" });
  await invoke("projectPunch_remove");
  await invoke("projectPunch_getState", { refresh: false });
  // A pinned tag (test mode, or unpackaged), and where it does not apply.
  await run({ op: "setup", env: { PPO_TEST_MODE: "1", PPO_PROJECT_PUNCH_TAG: " v1.3.0/x y " }, isPackaged: true });
  await invoke("projectPunch_getState", { refresh: true });
  await run({ op: "setup", env: { PPO_PROJECT_PUNCH_TAG: "v1.3.0" }, isPackaged: false });
  await invoke("projectPunch_getState", { refresh: true });
  await run({ op: "setup", env: { PPO_PROJECT_PUNCH_TAG: "v1.3.0" }, isPackaged: true });
  await invoke("projectPunch_getState", { refresh: true });
  await run({ op: "setup", env: { PPO_PROJECT_PUNCH_TAG: "   " }, isPackaged: false });
  await invoke("projectPunch_getState", { refresh: true });

  const leaked = tree(SCRATCH).filter((e: any) => e.size !== undefined && e.path.includes("/download/"));
  console.error("left open:", JSON.stringify(leaked));
  try {
    fs.rmSync(SCRATCH, { recursive: true, force: true });
  } catch (err) {
    console.error(String(err));
  }
  const zipText = Object.fromEntries(Object.entries(zips).map(([k, v]) => [k, v.toString("base64")]));
  const cards = Object.fromEntries(
    Object.entries(cardFiles).map(([k, files]) => [
      k,
      { sha256: cardSha[k], files: files.map(([p, d]) => [p, d.toString("base64")]) },
    ]),
  );
  const text = JSON.stringify({ ...out, zips: zipText, cards, steps });
  fs.writeFileSync(process.argv[2], zlib.gzipSync(text, { level: 9 }));
  console.log(`${steps.length} steps, ${text.length} characters`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
