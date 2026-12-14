/* eslint-disable */
// room_save.ts and room_files.ts: save folders packed (the pack's key: its bytes, the raw deflate
// included), packs unpacked (damaged, cut short, hand-made headers), start saves written, the empty
// collect.vff found; room requests written, statuses read and their freshness.
process.env.TZ = "America/New_York";
import { emit, pick, rng } from "./_support";
import { createHash } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";
import zlib from "zlib";

import { pattern } from "../../../../../src/brawl_assets/testing/fat_image";
import {
  clearStartSaves,
  emptyCollectVff,
  isBrawlTitle,
  packRoomSave,
  unpackRoomSave,
  writeStartSave,
} from "../../../../../src/dolphin/mods/room_save";
import {
  clearModRoomFiles,
  isFreshStatus,
  MODS_REQUEST_FILE,
  MODS_STATUS_FILE,
  readModRoomStatus,
  writeModRoomRequest,
} from "../../../../../src/dolphin/mods/room_files";

const random = rng(17);
const message = (err: unknown) => (err instanceof Error ? `${err.constructor.name}: ${err.message}` : String(err));
const sha = (b: Buffer) => createHash("sha256").update(b).digest("hex");

/** A file's bytes: [size, seed, kind] (0: pattern, 1: repeated text, 2: pattern runs). */
type Bytes = [number, number, number];
function bytes([size, seed, kind]: Bytes): Buffer {
  if (kind === 0) return pattern(size, seed);
  if (kind === 1) return Buffer.from(`save ${seed} `.repeat(Math.ceil(size / 8) + 1)).subarray(0, size);
  const out = Buffer.alloc(size);
  const p = pattern(64, seed);
  for (let i = 0; i < size; i++) out[i] = (i >> 9) % 3 === 0 ? p[i % 64] : i % 7;
  return out;
}
/** A folder: path -> bytes, or null for an empty folder. */
type Tree = Record<string, Bytes | null>;
async function makeTree(dir: string, tree: Tree) {
  await fs.promises.mkdir(dir, { recursive: true });
  for (const [rel, b] of Object.entries(tree)) {
    const p = path.join(dir, rel);
    if (b === null) await fs.promises.mkdir(p, { recursive: true });
    else {
      await fs.promises.mkdir(path.dirname(p), { recursive: true });
      await fs.promises.writeFile(p, bytes(b));
    }
  }
}
const listTree = async (dir: string): Promise<string[]> => {
  const res: string[] = [];
  const walk = async (d: string, rel: string) => {
    for (const e of await fs.promises.readdir(d, { withFileTypes: true }).catch(() => [] as fs.Dirent[])) {
      const r = rel ? `${rel}/${e.name}` : e.name;
      if (e.isDirectory()) {
        res.push(`${r}/`);
        await walk(path.join(d, e.name), r);
      } else res.push(`${r} ${sha(await fs.promises.readFile(path.join(d, e.name)))}`);
    }
  };
  await walk(dir, "");
  return res.sort();
};

const NAMES = ["autosv0.bin", "banner.bin", "collect.vff", "GameData.bin", "__3a__x", "b0", "rksys.dat", "x.gci", "01-GALE-a.GCI", "comx", "com", "café.bin", "a b", " lead", "abcdefghijklm", "abcdefghijkl", "A.bin", "a.bin", "UPPER", "x".repeat(81), "y".repeat(80), "notes.txt", "MC_SYSTEM_AREA"];
// (No reserved names, nor names ending in a space or a dot, on the disk: Windows does not make them as named. The
// unpacking cases have them.)
const DIRS = ["sub", "Sub", "deep/er", "a/b/c/d/e/f/g", "a/b/c/d/e/f/g/h", "x".repeat(81)];

/** Adds a path unless it is a folder of another path, or another path is in it (the disk ignores case). */
function add(tree: Tree, p: string, b: Bytes | null) {
  const l = p.toLowerCase();
  if (Object.keys(tree).some((k) => k.toLowerCase().startsWith(`${l}/`) || l.startsWith(`${k.toLowerCase()}/`))) return;
  tree[p] = b;
}

async function main() {
  const root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "mods-room-save-"));
  const mask = (text: string) => text.split(root).join("<root>");
  const out: Record<string, unknown> = {};

  const packs = [];
  const goodPacks: { pack: Buffer; key: string }[] = [];
  for (let i = 0; i < 70; i++) {
    const tree: Tree = {};
    const n = pick(random, [0, 1, 2, 3, 5, 8, 12]);
    for (let k = 0; k < n; k++) {
      const name = pick(random, NAMES);
      const inDir = random() < 0.25 ? `${pick(random, DIRS)}/` : "";
      const size = pick(random, [0, 1, 10, 100, 1000, 5000, 40000, 70000, 200000]);
      add(tree, inDir + name, [size, i * 100 + k, Math.floor(random() * 3)]);
    }
    if (random() < 0.2) add(tree, pick(random, DIRS), null);
    const kind = random() < 0.2 ? "gamecube" : "wii";
    const dir = path.join(root, `save${i}`);
    await makeTree(dir, tree);
    let result: unknown;
    try {
      const p = await packRoomSave(dir, kind);
      result = p ? { key: p.key, length: p.pack.length, version: p.pack[4] } : null;
      if (p) goodPacks.push(p);
    } catch (err) {
      result = { error: message(err) };
    }
    packs.push({ tree, kind, result });
  }
  // Many files, the 4 MB pack limit, a missing folder.
  const many: Tree = {};
  for (let k = 0; k < 129; k++) many[`File${k}.bin`] = [1, k, 0];
  const v1max: Tree = {};
  for (let k = 0; k < 33; k++) v1max[`f${k}.bin`] = [3, k, 1];
  const v2max: Tree = {};
  for (let k = 0; k < 128; k++) v2max[`F${k}.bin`] = [3, k, 1];
  for (const [label, tree] of [["many", many], ["v1max", v1max], ["v2max", v2max], ["big", { "big.bin": [4300000, 1, 0] as Bytes }]] as [string, Tree][]) {
    const dir = path.join(root, label);
    await makeTree(dir, tree);
    let result: unknown;
    try {
      const p = await packRoomSave(dir);
      result = p ? { key: p.key, length: p.pack.length, version: p.pack[4] } : null;
      if (p && label !== "big") goodPacks.push(p);
    } catch (err) {
      result = { error: message(err) };
    }
    packs.push({ tree, kind: "wii", result });
  }
  out.packs = packs;
  out.missing = await packRoomSave(path.join(root, "nothing"));

  // Unpacking: good packs, damaged ones, hand-made headers.
  const unpackResult = (buf: Buffer, key?: string) => {
    try {
      return unpackRoomSave(buf, key ?? sha(buf)).map((f) => [f.name, sha(f.bytes), !!f.dir]);
    } catch (err) {
      return { error: message(err) };
    }
  };
  const unpacks = [];
  for (const p of goodPacks.slice(0, 20)) {
    unpacks.push({ pack: p.pack.toString("hex").length < 20000 ? p.pack.toString("hex") : null, key: p.key, result: unpackResult(p.pack, p.key) });
  }
  const damaged = [];
  for (let i = 0; i < 60; i++) {
    const p = pick(random, goodPacks);
    if (p.pack.length > 6000) continue;
    const b = Buffer.from(p.pack);
    const r = random();
    let edit: unknown;
    if (r < 0.3) {
      const cut = Math.floor(random() * b.length);
      edit = { cut };
      damaged.push({ pack: b.subarray(0, cut).toString("hex"), edit, result: unpackResult(b.subarray(0, cut)) });
      continue;
    }
    const at = r < 0.7 ? Math.floor(random() * Math.min(b.length, 40)) : Math.floor(random() * b.length);
    b[at] = Math.floor(random() * 256);
    damaged.push({ pack: b.toString("hex"), edit: { at }, result: unpackResult(b) });
  }
  const header = (version: number, entries: [string, number][], body: Buffer) =>
    Buffer.concat([
      Buffer.from([0x42, 0x4f, 0x53, 0x56, version, entries.length]),
      ...entries.map(([name, size]) => {
        const s = Buffer.alloc(4);
        s.writeUInt32LE(size);
        return Buffer.concat([Buffer.from([Buffer.byteLength(name, "latin1")]), Buffer.from(name, "latin1"), s]);
      }),
      body,
    ]);
  const deflate = (b: Buffer) => zlib.deflateRawSync(b);
  const made: [number, [string, number][], Buffer][] = [
    [1, [["a.bin", 3]], deflate(Buffer.from("abc"))],
    [1, [["a.bin", 3]], deflate(Buffer.from("abcd"))],
    [1, [["a.bin", 4]], deflate(Buffer.from("abc"))],
    [1, [["a.bin", 3]], Buffer.concat([deflate(Buffer.from("abc")), Buffer.from("trailing")])],
    [1, [["a.bin", 0]], deflate(Buffer.alloc(0))],
    [1, [["A.bin", 1]], deflate(Buffer.from("a"))],
    [1, [["nul", 1]], deflate(Buffer.from("a"))],
    [1, [["abcdefghijklm", 1]], deflate(Buffer.from("a"))],
    [2, [["sub/", 0], ["sub/a", 2]], deflate(Buffer.from("hi"))],
    [2, [["sub/", 1], ["a", 1]], deflate(Buffer.from("hi"))],
    [2, [["Sub/a", 1], ["sub/b", 1]], deflate(Buffer.from("hi"))],
    [2, [["x", 1], ["x", 1]], deflate(Buffer.from("hi"))],
    [2, [["café", 1]], deflate(Buffer.from("h"))],
    [2, [["a/b/c/d/e/f/g/h", 1]], deflate(Buffer.from("h"))],
    [2, [["a/b/c/d/e/f/g/h/i", 1]], deflate(Buffer.from("h"))],
    [2, [["collect.vff", 1]], deflate(Buffer.from("h"))],
    [2, [["sub/collect.vff", 1]], deflate(Buffer.from("h"))],
    [2, [["collect.vff/", 0], ["b", 1]], deflate(Buffer.from("h"))],
    [2, [["a", 1]], Buffer.alloc(0)],
    [2, [["a", 2]], Buffer.from([0x03, 0x00])],
    [2, [["a", 33554433]], deflate(Buffer.from("h"))],
    [3, [["a", 1]], deflate(Buffer.from("h"))],
    [2, [], deflate(Buffer.from("h"))],
    [2, [["a ", 1]], deflate(Buffer.from("h"))],
    [2, [["COM9.x", 1]], deflate(Buffer.from("h"))],
    [2, [["com10", 1]], deflate(Buffer.from("h"))],
  ];
  const headers = made.map(([v, e, body]) => {
    const b = header(v, e, body);
    return { pack: b.toString("hex"), result: unpackResult(b) };
  });
  headers.push({ pack: "424f5356", result: unpackResult(Buffer.from("424f5356", "hex")) });
  out.unpacks = unpacks;
  out.damaged = damaged;
  out.headers = headers;

  // writeStartSave / clearStartSaves.
  const user = path.join(root, "User");
  const vff = path.join(root, "empty.vff");
  await fs.promises.writeFile(vff, "empty");
  const starts = [];
  for (const p of goodPacks.slice(0, 6)) {
    for (const v of [vff, null]) {
      let result: unknown;
      try {
        result = mask(await writeStartSave(user, p.pack, p.key, v));
      } catch (err) {
        result = { error: message(err) };
      }
      starts.push({ key: p.key, vff: v !== null, result, tree: await listTree(path.join(user, "Online")) });
    }
  }
  await clearStartSaves(user, path.join(user, "Online", "room-saves", goodPacks[0].key.slice(0, 16)));
  out.starts = starts;
  out.afterClear = await listTree(path.join(user, "Online"));
  await clearStartSaves(user, null);
  out.afterClearAll = await listTree(path.join(user, "Online"));
  out.wrongKey = await writeStartSave(user, goodPacks[0].pack, "0".repeat(64), null).then(String, message);

  // emptyCollectVff.
  const vffDir = path.join(root, "vffUser", "NetplaySave", "title", "00010000", "52534245", "data");
  const vffs = [];
  vffs.push(await emptyCollectVff(path.join(root, "vffUser"), sha(Buffer.from("x"))));
  await fs.promises.mkdir(path.join(vffDir, "collect.vff"), { recursive: true });
  vffs.push(await emptyCollectVff(path.join(root, "vffUser"), sha(Buffer.from("x"))));
  await fs.promises.rm(path.join(vffDir, "collect.vff"), { recursive: true });
  await fs.promises.writeFile(path.join(vffDir, "collect.vff"), "x");
  vffs.push(await emptyCollectVff(path.join(root, "vffUser"), sha(Buffer.from("x"))));
  vffs.push(await emptyCollectVff(path.join(root, "vffUser"), sha(Buffer.from("x"))));
  vffs.push(await emptyCollectVff(path.join(root, "vffUser")));
  vffs.push(await emptyCollectVff(path.join(root, "vffUser"), sha(Buffer.from("y"))));
  out.vffs = vffs.map((v) => (v ? mask(v) : v));

  out.brawlTitles = ["0001000052534245", "0001000052534250", "000100005253424A", "0001000052534", "0001000053544b45", "00010000525342zz", "00010000525342451", "", null, undefined].map((t) => [t ?? null, isBrawlTitle(t)]);

  // room_files: requests, statuses, freshness.
  const online = path.join(root, "Online");
  await fs.promises.mkdir(online, { recursive: true });
  const requests = [
    { op: "leave" },
    { op: "kick", slot: 3 },
    { op: "slot", slot: 2, open: false },
    { op: "public", public: true },
    { op: "move", from: 1, to: 4 },
    { op: "controller", controller: "wiimote" },
    { op: "configure" },
    { op: "sd-sync", choice: "overwrite" },
    { op: "start" },
  ];
  const written = [];
  for (const r of requests) {
    const id = await writeModRoomRequest(online, r as never);
    const text = await fs.promises.readFile(path.join(online, MODS_REQUEST_FILE), "utf8");
    const createdAt = JSON.parse(text).createdAt;
    written.push({ request: r, text: text.replace(id, "<id>").replace(createdAt, "<createdAt>"), files: await fs.promises.readdir(online) });
  }
  out.requests = written;
  const statusTexts = [
    '{"version":1,"kind":"host","pid":7,"updatedAt":"x","room":{"slots":[{"slot":2},{"slot":1}]}}',
    '{"version":1.0}',
    '{"version":"1"}',
    '{"version":2}',
    "[1]",
    "null",
    "1",
    '"x"',
    "﻿{\"version\":1}",
    '{"version":1,"version":2}',
    '{"version":2,"version":1}',
    '{"b":1,"a":2,"version":1,"2":3,"1":4}',
    "{not json",
    "",
    ' {"version":1} \n',
    '{"version":1,"x":"\\u00e9\\ud83d\\ude00"}',
  ];
  const statuses = [];
  for (const t of statusTexts) {
    await fs.promises.writeFile(path.join(online, MODS_STATUS_FILE), t);
    statuses.push({ text: t, status: await readModRoomStatus(online) });
  }
  await fs.promises.writeFile(path.join(online, MODS_STATUS_FILE), Buffer.from([0x7b, 0x22, 0x76, 0xff, 0x22, 0x3a, 0x31, 0x7d]));
  statuses.push({ bytes: "7b2276ff223a317d", status: await readModRoomStatus(online) });
  out.statuses = statuses;
  await clearModRoomFiles(online);
  out.cleared = await fs.promises.readdir(online);
  await clearModRoomFiles(path.join(root, "no-such"));

  const now = Date.parse("2026-10-12T20:00:20Z");
  const dates = ["2026-10-12T20:00:10Z", "2026-10-12T20:00:05.001Z", "2026-10-12T20:00:05Z", "2026-10-12T20:00:00Z", "2026-10-12T20:00:30Z", "not a date", "", "2026-10-12T16:00:10", "2026-10-12 16:00:10", "Oct 12 2026 16:00:10", "Mon, 12 Oct 2026 20:00:10 GMT", "2026-10-12", "2026-10-12T20:00:10+00:00", "2026-10-12T21:00:10+01:00"];
  out.fresh = dates.map((d) => ({ date: d, fresh: isFreshStatus({ updatedAt: d } as never, now) }));
  out.freshNow = now;

  emit(out);
  await fs.promises.rm(root, { recursive: true, force: true });
}

void main();
