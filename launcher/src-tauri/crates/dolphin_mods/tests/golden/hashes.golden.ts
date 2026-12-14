/* eslint-disable */
// build_hash_text.ts, build_hash.ts, code_keys.ts, sd_hash.ts (its progress lines) and wad.ts: the
// texts both players' launchers hash, and what they hash them to. WADs are made by makeWad of
// wad.test.ts (copied here) from one of OPTIONS, cut short and patched as each case says; the Rust
// test makes them the same way.
import { emit, pick, rng } from "./_support";
import { createHash } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";

import { buildHashKey, computeBuildParts, sdHashKey, shortHash } from "../../../../../src/dolphin/mods/build_hash";
import { cardCodesPart, combineBuildHash } from "../../../../../src/dolphin/mods/build_hash_text";
import { codeKey, roomCodesFromLists } from "../../../../../src/dolphin/mods/code_keys";
import { parseSdHashProgress } from "../../../../../src/dolphin/mods/sd_hash";
import { isWadPath, readWadTmd, wadIdentity, wadIdentityOfTmd } from "../../../../../src/dolphin/mods/wad";

const random = rng(11);
const hex = (n: number) => Array.from({ length: n }, () => "0123456789abcdef"[Math.floor(random() * 16)]).join("");
const message = (err: unknown) => (err instanceof Error ? err.message : String(err));

type Content = { id: number; index: number; type: number; data: Buffer };
type WadOptions = {
  titleId?: bigint;
  titleVersion?: number;
  ios?: bigint;
  contents?: Content[];
  certFill?: number;
  ticketFill?: number;
  tmdSignatureFill?: number;
  tmdPadding?: number;
  footer?: Buffer;
};
const align = (n: number) => Math.ceil(n / 0x40) * 0x40;
function makeWad(o: WadOptions = {}): Buffer {
  const contents = o.contents ?? [
    { id: 0, index: 0, type: 1, data: Buffer.from("the boot DOL") },
    { id: 5, index: 1, type: 1, data: Buffer.alloc(100, 7) },
  ];
  const cert = Buffer.alloc(0xa00, o.certFill ?? 1);
  const ticket = Buffer.alloc(0x2a4, o.ticketFill ?? 2);
  const tmd = Buffer.alloc(0x1e4 + contents.length * 0x24);
  tmd.writeUInt32BE(0x00010001, 0);
  tmd.fill(o.tmdSignatureFill ?? 3, 4, 0x104);
  tmd.write("Root-CA00000001-CP00000004", 0x140, "latin1");
  tmd.writeBigUInt64BE(o.ios ?? 0x000000010000003an, 0x184);
  tmd.writeBigUInt64BE(o.titleId ?? 0x000100014e414c45n, 0x18c);
  tmd.writeUInt32BE(1, 0x194);
  tmd.write("01", 0x198, "latin1");
  tmd.writeUInt16BE(o.tmdPadding ?? 0, 0x1e2);
  tmd.writeUInt16BE(o.titleVersion ?? 2, 0x1dc);
  tmd.writeUInt16BE(contents.length, 0x1de);
  contents.forEach((c, i) => {
    const at = 0x1e4 + i * 0x24;
    tmd.writeUInt32BE(c.id, at);
    tmd.writeUInt16BE(c.index, at + 4);
    tmd.writeUInt16BE(c.type, at + 6);
    tmd.writeBigUInt64BE(BigInt(c.data.length), at + 8);
    createHash("sha1").update(c.data).digest().copy(tmd, at + 16);
  });
  const data = Buffer.concat(contents.map((c) => Buffer.concat([c.data, Buffer.alloc(align(c.data.length) - c.data.length)])));
  const footer = o.footer ?? Buffer.alloc(0);
  const header = Buffer.alloc(0x20);
  header.writeUInt32BE(0x20, 0);
  header.write("Is", 4, "latin1");
  header.writeUInt32BE(cert.length, 0x08);
  header.writeUInt32BE(ticket.length, 0x10);
  header.writeUInt32BE(tmd.length, 0x14);
  header.writeUInt32BE(data.length, 0x18);
  header.writeUInt32BE(footer.length, 0x1c);
  const parts = [header, cert, ticket, tmd, data, footer].map((p) => Buffer.concat([p, Buffer.alloc(align(p.length) - p.length)]));
  return Buffer.concat(parts);
}

/** The option sets the WAD cases start from (the Rust test has the same list). */
const OPTIONS: WadOptions[] = [
  {},
  { certFill: 9, ticketFill: 8, tmdSignatureFill: 0, tmdPadding: 0x1234, footer: Buffer.alloc(0x40, 5) },
  { titleVersion: 3 },
  { ios: 0x0000000100000038n },
  { titleId: 0x000100014e414c4an },
  { contents: [] },
  {
    contents: Array.from({ length: 5 }, (_, i) => ({ id: i * 3, index: i, type: i === 0 ? 1 : 0x4001, data: Buffer.alloc(10 + i * 70, i + 1) })),
  },
];

async function main() {
  const root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "mods-hashes-"));
  const mask = (text: string) => text.split(root).join("<root>");
  const out: Record<string, unknown> = {};

  // combineBuildHash, cardCodesPart
  const discs = ["", "sha1-of-brawl.iso", hex(40), hex(64), "日本語", "a\nb"];
  const parts = [];
  for (let i = 0; i < 120; i++) {
    const p: Record<string, unknown> = { disc: pick(random, discs), launcher: random() < 0.5 ? null : pick(random, [hex(64), "", "x"]), sd: random() < 0.5 };
    const r = random();
    if (r < 0.2) p.codes = null;
    else if (r < 0.3) p.codes = "";
    else if (r < 0.7) p.codes = pick(random, ["/codes/RSBE01.gct|/codes/gc.txt", "/x.gct|-", "日本|-"]);
    if (random() < 0.3) p.sdCard = random() < 0.5 ? null : hex(64);
    parts.push({ parts: p, hash: combineBuildHash(p as never) });
  }
  out.combineBuildHash = parts;
  out.cardCodesPart = [
    { gct: "/codes/RSBE01.gct", config: null },
    { gct: "/codes/RSBE01.gct", config: "/codes/gc.txt" },
    { gct: "", config: "" },
    { gct: "日本.gct", config: "über.txt" },
  ].map((c) => ({ codes: c, part: cardCodesPart(c) }));
  out.shortHash = [hex(64), "", "abc", "日本語のテキスト", "😀😀😀😀😀"].map((h) => ({ hash: h, short: shortHash(h) }));

  // codeKey, roomCodesFromLists
  const lineChoices = ["04001234 00000001", "04001238 00000002", "ABCD-EFGH-IJKLM", "", " ", "日本", "C2000000 00000001", "\t", "über"];
  const codes = Array.from({ length: 40 }, () => ({
    kind: random() < 0.6 ? ("gecko" as const) : ("ar" as const),
    lines: Array.from({ length: Math.floor(random() * 4) }, () => pick(random, lineChoices)),
  }));
  out.codeKey = codes.map((c) => ({ code: c, key: codeKey(c) }));
  const rooms = [];
  for (let i = 0; i < 60; i++) {
    const lists = Array.from({ length: Math.floor(random() * 6) }, () => pick(random, codes));
    const count = Math.floor(random() * 4);
    const names = random() < 0.1 ? undefined : Array.from({ length: count }, (_, j) => pick(random, ["A", "B", "日本", ""]) + j);
    let keys: string[] | undefined = Array.from({ length: count }, () => (random() < 0.8 ? codeKey(pick(random, codes)) : hex(64)));
    if (random() < 0.1) keys = undefined;
    else if (random() < 0.1) keys = keys.slice(1);
    rooms.push({ names: names ?? null, keys: keys ?? null, lists, codes: roomCodesFromLists(names, keys, lists) });
  }
  out.roomCodes = rooms;

  // parseSdHashProgress
  const lines = [
    "progress 1 2", "progress 0 0", " progress 5 10 ", "progress 5 10\r", "progress  5 10", "progress 5", "progress -1 2", "progress 1.5 2",
    "Progress 1 2", "progress 99999999999999999999 1", "progress ١ 2", "progress 1 2 3", "xprogress 1 2", "", "progress 01 002", "progress 1\t2",
    "\u00a0progress 1 2\ufeff",
  ];
  out.sdHashProgress = lines.map((line) => ({ line, progress: parseSdHashProgress(line) }));

  // WADs
  const wadCases: { options: number; cut: number | null; patches: [number, number][]; tmd: string | null; identity: string | null; error: string | null }[] = [];
  for (let o = 0; o < OPTIONS.length; o++) {
    const base = makeWad(OPTIONS[o]);
    const variants: { cut: number | null; patches: [number, number][] }[] = [{ cut: null, patches: [] }];
    for (let v = 0; v < 25; v++) {
      const r = random();
      if (r < 0.3) variants.push({ cut: Math.floor(random() * base.length), patches: [] });
      else if (r < 0.5) variants.push({ cut: null, patches: [[pick(random, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 0x10, 0x13, 0x14, 0x15, 0x16, 0x17]), Math.floor(random() * 256)]] });
      else if (r < 0.7) {
        // the TMD's content count
        const tmdAt = 0x40 + 0xa00 + 0x2c0;
        variants.push({ cut: null, patches: [[tmdAt + 0x1de, Math.floor(random() * 3)], [tmdAt + 0x1df, Math.floor(random() * 12)]] });
      } else if (r < 0.8) variants.push({ cut: null, patches: [[5, "b".charCodeAt(0)]] });
      else variants.push({ cut: null, patches: Array.from({ length: 4 }, () => [Math.floor(random() * base.length), Math.floor(random() * 256)] as [number, number]) });
    }
    for (const variant of variants) {
      let wad = Buffer.from(base);
      for (const [at, value] of variant.patches) wad[at] = value;
      if (variant.cut !== null) wad = wad.subarray(0, variant.cut);
      const file = path.join(root, `w${wadCases.length}.wad`);
      await fs.promises.writeFile(file, wad);
      let tmd: string | null = null;
      let identity: string | null = null;
      let error: string | null = null;
      try {
        const t = await readWadTmd(file);
        tmd = createHash("sha256").update(t).digest("hex");
        identity = await wadIdentity(file);
      } catch (err) {
        error = message(err);
      }
      wadCases.push({ options: o, ...variant, tmd, identity, error });
    }
  }
  out.wads = wadCases;
  out.wadMissing = await wadIdentity(path.join(root, "missing.wad")).catch((e) => mask(message(e)));
  out.wadFolder = await wadIdentity(root).catch((e) => mask(message(e)));
  // wadIdentityOfTmd of TMDs of any length
  out.tmdIdentity = [0, 1, 2, 0x1df, 0x1e0, 0x1e4, 0x200, 0x300].map((n) => {
    const t = Buffer.alloc(n);
    for (let i = 0; i < n; i++) t[i] = (i * 7 + 3) & 0xff;
    if (n >= 0x1e0) t.writeUInt16BE(3, 0x1de);
    try {
      return { length: n, identity: wadIdentityOfTmd(t), error: null };
    } catch (err) {
      return { length: n, identity: null, error: message(err) };
    }
  });
  out.isWadPath = ["a.wad", "a.WAD", "a.Wad", "a.wad ", "a.wad\n", ".wad", "wad", "a.wadx", "a.wa", "日本.wad", "a.ẃad", "C:\\x\\Virtual Console.WAD"].map((p) => ({ path: p, wad: isWadPath(p) }));

  // buildHashKey, sdHashKey, computeBuildParts
  const files = [
    { name: "disc.iso", size: 10, mtime: 1_700_000_000 },
    { name: "launcher.dol", size: 0, mtime: 1_600_000_000.1234 },
    { name: "sd.raw", size: 1234, mtime: 999.9999 },
    { name: "日本.elf", size: 77, mtime: 1_700_000_000.5 },
    { name: "big.rvz", size: 600, mtime: 1 },
  ];
  for (const f of files) {
    const p = path.join(root, f.name);
    await fs.promises.writeFile(p, Buffer.alloc(f.size, 0x61));
    await fs.promises.utimes(p, f.mtime, f.mtime);
  }
  out.files = files;
  const names = [...files.map((f) => f.name), "missing.iso"];
  const keyCases = [];
  for (const disc of names) {
    for (const launcher of [null, "", ...names]) {
      for (const sd of [null, "", "sd.raw", "missing.raw"]) {
        const build = { discPath: path.join(root, disc), launcherPath: launcher ? path.join(root, launcher) : launcher, sdPath: sd ? path.join(root, sd) : sd };
        let key: string | null = null;
        let sdKey: string | null = null;
        try {
          key = await buildHashKey(build);
        } catch (err) {
          key = "error: " + mask(message(err));
        }
        try {
          sdKey = await sdHashKey(build);
        } catch (err) {
          sdKey = "error: " + mask(message(err));
        }
        keyCases.push({ disc, launcher, sd, key, sdKey });
      }
    }
  }
  out.hashKeys = keyCases;
  const partCases = [];
  const reports: [number, number][][] = [[], [[500, 1000], [1000, 1000]], [[0, 0], [5, 0]], [[3, 7]], [[100, 33], [2000, 1000]], [[1, 3], [2, 3]]];
  for (const disc of ["disc.iso", "big.rvz", "missing.iso"]) {
    for (const launcher of [null, "launcher.dol", "日本.elf", "missing.dol"]) {
      for (let r = 0; r < reports.length; r++) {
        const seen: [number, number][] = [];
        const digest = async (p: string, onProgress?: (done: number, of: number) => void) => {
          for (const [done, of] of reports[r]) onProgress?.(done, of);
          return `digest-of-${path.basename(p)}`;
        };
        let result: unknown;
        try {
          result = await computeBuildParts(
            { discPath: path.join(root, disc), launcherPath: launcher ? path.join(root, launcher) : null, sdPath: r % 2 ? "x" : null },
            digest,
            (done, total) => seen.push([done, total]),
          );
        } catch (err) {
          result = { error: mask(message(err)) };
        }
        partCases.push({ disc, launcher, report: r, sd: r % 2 === 1, result, seen });
      }
    }
  }
  out.reports = reports;
  out.computeBuildParts = partCases;

  emit(out);
  await fs.promises.rm(root, { recursive: true, force: true });
}

void main();
