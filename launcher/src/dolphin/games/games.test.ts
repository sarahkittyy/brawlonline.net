import type { Node } from "@brawl_assets/testing/fat_image";
import { buildFat, pattern } from "@brawl_assets/testing/fat_image";
import { createHash } from "crypto";
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "fs/promises";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import zlib from "zlib";

import { inflate64Sync } from "../brawlback/inflate64";
import type { ZipSource } from "../brawlback/testing";
import { makeZip } from "../brawlback/testing";
import { knownOf, makeList } from "./card_files_testing";
import { parseCatalog, parseCatalogHome, parseCatalogIcons } from "./catalog";
import { Games, GamesCancelled } from "./games";
import type { RangeFetch } from "./pack";
import { assembleCard, CHUNK_BYTES, chunkHash, parseIndex, planRuns } from "./pack";
import type { InstalledGame } from "./types";
import { gameDownloadBytes } from "./types";

const STORED = 0x8000_0000;

/** A pack as tools/games/games.py writes it: the index, and the pack cut into parts. */
function makePack(card: Buffer, partBytes = 1 << 30): { index: Buffer; parts: Buffer[] } {
  const chunks = Math.ceil(card.length / CHUNK_BYTES);
  const records = Buffer.alloc(chunks * 28);
  const pieces: Buffer[] = [];
  const seen = new Map<string, { offset: number; length: number }>();
  let offset = 0;
  for (let i = 0; i < chunks; i++) {
    const data = card.subarray(i * CHUNK_BYTES, (i + 1) * CHUNK_BYTES);
    const hash = chunkHash(data);
    hash.copy(records, i * 28);
    if (data.every((b) => b === 0)) {
      continue;
    }
    const key = hash.toString("hex");
    let at = seen.get(key);
    if (!at) {
      const deflated = zlib.deflateRawSync(data);
      const stored = deflated.length >= data.length;
      const packed = stored ? Buffer.from(data) : deflated;
      at = { offset, length: (packed.length | (stored ? STORED : 0)) >>> 0 };
      seen.set(key, at);
      pieces.push(packed);
      offset += packed.length;
    }
    records.writeUInt32LE(at.length, i * 28 + 16);
    records.writeBigUInt64LE(BigInt(at.offset), i * 28 + 20);
  }
  const head = Buffer.alloc(24);
  head.write("BOGI", 0, "latin1");
  head.writeUInt32LE(1, 4);
  head.writeUInt32LE(CHUNK_BYTES, 8);
  head.writeBigUInt64LE(BigInt(card.length), 12);
  head.writeUInt32LE(chunks, 20);
  const pack = Buffer.concat(pieces);
  const parts: Buffer[] = [];
  for (let at = 0; at < pack.length; at += partBytes) {
    parts.push(pack.subarray(at, at + partBytes));
  }
  return { index: zlib.deflateSync(Buffer.concat([head, records])), parts: parts.length ? parts : [Buffer.alloc(0)] };
}

/** Bytes a seed gives every time: random-looking (does not deflate), repeating (deflates), or zeros. */
function makeCard(chunks: number, seed: number, tail = 0): Buffer {
  const card = Buffer.alloc(chunks * CHUNK_BYTES + tail);
  let x = seed >>> 0 || 1;
  for (let i = 0; i < chunks; i++) {
    const kind = i % 4;
    const at = i * CHUNK_BYTES;
    if (kind === 0) {
      continue; // zeros
    }
    if (kind === 1) {
      card.fill(`chunk ${seed} ${i % 7} `, at, at + CHUNK_BYTES); // deflates; the same every 28 chunks
      continue;
    }
    for (let k = 0; k < CHUNK_BYTES; k += 4) {
      x ^= x << 13;
      x ^= x >>> 17;
      x ^= x << 5;
      card.writeUInt32LE(x >>> 0, at + k);
    }
  }
  card.fill(7, chunks * CHUNK_BYTES);
  return card;
}

/** The files of a store by address, and how many bytes each was asked for. */
function fakeStore(files: Record<string, Buffer>) {
  const asked: Record<string, number> = {};
  const fetchRange: RangeFetch = async (url, first, last, signal) => {
    signal?.throwIfAborted();
    const file = files[url];
    if (!file || last >= file.length) {
      throw new Error(`no such bytes: ${url} ${first}-${last}`);
    }
    asked[url] = (asked[url] ?? 0) + (last - first + 1);
    return Buffer.from(file.subarray(first, last + 1));
  };
  return { fetchRange, asked };
}

const sha = (data: Buffer) => createHash("sha256").update(data).digest("hex");

describe("a card from a pack", () => {
  let dir: string;
  beforeEach(async () => {
    dir = await mkdtemp(path.join(os.tmpdir(), "games-test-"));
  });
  afterEach(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  it("is made whole from nothing, across parts, with a short last chunk", async () => {
    const card = makeCard(40, 1, 1000);
    const pack = makePack(card, 300_000);
    expect(pack.parts.length).toBeGreaterThan(2);
    const files = Object.fromEntries(pack.parts.map((p, i) => [`s/pack.${i}`, p]));
    const { fetchRange } = fakeStore(files);
    const file = path.join(dir, "sd.raw");
    const result = await assembleCard({
      file,
      index: parseIndex(pack.index),
      parts: pack.parts.map((p, i) => ({ url: `s/pack.${i}`, bytes: p.length })),
      fetchRange,
    });
    expect((await readFile(file)).equals(card)).toBe(true);
    expect(result.writtenChunks).toBeGreaterThan(0);
  });

  it("fetches only what changed when the file is an older release", async () => {
    const old = makeCard(64, 2);
    const next = Buffer.from(old);
    // Three chunks change: one to other bytes, one to zeros, one from zeros to bytes.
    next.fill("new bytes ", 2 * CHUNK_BYTES, 3 * CHUNK_BYTES);
    next.fill(0, 5 * CHUNK_BYTES, 6 * CHUNK_BYTES);
    next.fill("was zeros ", 8 * CHUNK_BYTES, 9 * CHUNK_BYTES);
    const pack = makePack(next);
    const { fetchRange, asked } = fakeStore({ pack: pack.parts[0] });
    const file = path.join(dir, "sd.raw");
    await writeFile(file, old);
    const result = await assembleCard({
      file,
      index: parseIndex(pack.index),
      parts: [{ url: "pack", bytes: pack.parts[0].length }],
      fetchRange,
    });
    expect((await readFile(file)).equals(next)).toBe(true);
    expect(result.keptChunks).toBe(61);
    expect(result.writtenChunks).toBe(3);
    // Two deflated chunks of repeating text: a few hundred bytes, not the pack.
    expect(asked.pack).toBeLessThan(2000);
  });

  it("makes a longer or shorter file the card's size", async () => {
    const card = makeCard(8, 3);
    const pack = makePack(card);
    const parts = [{ url: "pack", bytes: pack.parts[0].length }];
    const { fetchRange } = fakeStore({ pack: pack.parts[0] });
    const file = path.join(dir, "sd.raw");
    await writeFile(file, Buffer.concat([card, Buffer.alloc(3 * CHUNK_BYTES, 9)]));
    await assembleCard({ file, index: parseIndex(pack.index), parts, fetchRange });
    expect((await readFile(file)).equals(card)).toBe(true);
    await writeFile(file, card.subarray(0, 3 * CHUNK_BYTES + 17));
    await assembleCard({ file, index: parseIndex(pack.index), parts, fetchRange });
    expect((await readFile(file)).equals(card)).toBe(true);
  });

  it("refuses bytes that are not the chunk the index names", async () => {
    const card = makeCard(8, 4);
    const pack = makePack(card);
    const bad = Buffer.from(pack.parts[0]);
    bad[bad.length - 5] ^= 0xff;
    const { fetchRange } = fakeStore({ pack: bad });
    await expect(
      assembleCard({
        file: path.join(dir, "sd.raw"),
        index: parseIndex(pack.index),
        parts: [{ url: "pack", bytes: bad.length }],
        fetchRange,
      }),
    ).rejects.toThrow(/download/);
  });

  it("refuses an index that is cut short or of another kind", () => {
    const pack = makePack(makeCard(4, 5));
    expect(() => parseIndex(pack.index.subarray(0, pack.index.length - 9))).toThrow();
    expect(() => parseIndex(zlib.deflateSync(Buffer.from("not an index at all, but long enough")))).toThrow();
  });

  it("copies the chunks another card has right at the same place, and fetches the rest", async () => {
    const card = makeCard(64, 10, 500);
    const pack = makePack(card);
    const { fetchRange, asked } = fakeStore({ pack: pack.parts[0] });
    const other = Buffer.from(card);
    other.fill("other bytes ", 13 * CHUNK_BYTES, 14 * CHUNK_BYTES);
    const otherPath = path.join(dir, "other.raw");
    // Cut short: the last chunks are not on it.
    await writeFile(otherPath, other.subarray(0, 60 * CHUNK_BYTES));
    const file = path.join(dir, "sd.raw");
    const result = await assembleCard({
      file,
      index: parseIndex(pack.index),
      parts: [{ url: "pack", bytes: pack.parts[0].length }],
      fetchRange,
      local: [path.join(dir, "missing.raw"), otherPath, file],
    });
    expect((await readFile(file)).equals(card)).toBe(true);
    expect(result.copiedChunks).toBeGreaterThan(30);
    // Only chunk 13 and the ones past the other card's end (60..64, the short one too) are fetched.
    const fetchedAlone = await (async () => {
      const again = fakeStore({ pack: pack.parts[0] });
      await assembleCard({
        file: path.join(dir, "alone.raw"),
        index: parseIndex(pack.index),
        parts: [{ url: "pack", bytes: pack.parts[0].length }],
        fetchRange: again.fetchRange,
      });
      return again.asked.pack;
    })();
    expect(asked.pack).toBeLessThan(fetchedAlone / 4);
    expect(result.keptChunks + result.writtenChunks).toBe(65);
  });

  it("asks for chunks next to each other in one request", () => {
    const index = parseIndex(makePack(makeCard(16, 6)).index);
    const all = Array.from({ length: 16 }, (_, i) => i).filter((i) => index.lengths[i] !== 0);
    expect(planRuns(index, all).length).toBe(1);
  });
});

describe("the catalog", () => {
  const game = {
    id: "rex",
    name: "REX",
    release: "1",
    disc: "RSBE01",
    launcher: { name: "REX Launcher.elf", file: "rex/1/launcher.bin", bytes: 4, sha256: "a".repeat(64) },
    card: {
      bytes: 65536,
      packedBytes: 10,
      root: "b".repeat(64),
      index: { file: "rex/1/card.index", bytes: 50, sha256: "c".repeat(64) },
      parts: [{ file: "rex/1/card.pack.000", bytes: 10 }],
    },
    art: { file: "art/rex.png", cover: false },
  };
  const read = (games: unknown[]) =>
    parseCatalog(JSON.stringify({ format: 1, games }), "https://host/games/catalog.json");

  it("makes its files' addresses whole, beside the catalog", () => {
    const [rex] = read([game]);
    expect(rex.launcher!.url).toBe("https://host/games/rex/1/launcher.bin");
    expect(rex.card.parts[0].url).toBe("https://host/games/rex/1/card.pack.000");
    expect(rex.art).toEqual({ url: "https://host/games/art/rex.png", cover: false });
  });

  it("reads an `ahead` block of its level before `games`, and none of a higher level", () => {
    const release = (catalog: unknown) =>
      parseCatalog(JSON.stringify(catalog), "https://host/games/catalog.json")[0].release;
    const next = { ...game, release: "2" };
    const later = { ...game, release: "3" };
    expect(release({ format: 1, ahead: [{ level: 1, games: [next] }], games: [game] })).toBe("2");
    expect(release({ format: 1, ahead: [{ level: 2, games: [next] }], games: [game] })).toBe("2");
    // A block for a newer launcher, or one that is not a block, is not read: the game is `games`' entry.
    expect(release({ format: 1, ahead: [{ level: 3, games: [later] }, { games: [next] }, 7], games: [game] })).toBe(
      "1",
    );
    // The highest level read comes first, whatever the order of the blocks.
    const both = {
      format: 1,
      ahead: [
        { level: 1, games: [later] },
        { level: 2, games: [next] },
      ],
      games: [game],
    };
    expect(release(both)).toBe("2");
    // It keeps its game's place in `games`; a game only `ahead` has comes last.
    const other = { ...game, id: "other" };
    const only = { ...game, id: "only" };
    const ordered = { format: 1, ahead: [{ level: 1, games: [only, next] }], games: [other, game] };
    expect(parseCatalog(JSON.stringify(ordered), "https://host/").map((g) => `${g.id} ${g.release}`)).toEqual([
      "other 1",
      "rex 2",
      "only 1",
    ]);
    // An entry there that cannot be read leaves the game's entry in `games`.
    expect(release({ format: 1, ahead: [{ level: 1, games: [{ ...next, disc: "x" }] }], games: [game] })).toBe("1");
  });

  it("reads a game that is only an SD card: its codes on its card, our store its only download", () => {
    const { launcher: _launcher, ...cardOnly } = game;
    const codes = { gct: "/codes/RSBE01.gct", config: "/gameconfig.txt" };
    const official = [
      { kind: "zip", url: "https://x/a.zip", bytes: 9, launcher: "a.elf", card: "sd.raw", downloadBytes: 9 },
    ];
    const [universe] = read([{ ...cardOnly, cardCodes: codes, sources: official }]);
    expect(universe.launcher).toBeUndefined();
    expect(universe.cardCodes).toEqual(codes);
    expect(universe.sources).toBeUndefined();
    expect(universe.card.parts[0].url).toBe("https://host/games/rex/1/card.pack.000");
    expect(read([{ ...cardOnly, cardCodes: { gct: "/codes/RSBE01.gct", config: null } }])[0].cardCodes).toEqual({
      gct: "/codes/RSBE01.gct",
      config: null,
    });
    // Without codes, a path out of the card, or our store's pack: left out.
    expect(read([cardOnly])).toEqual([]);
    expect(read([{ ...cardOnly, cardCodes: { gct: "/../../x.gct", config: null } }])).toEqual([]);
    expect(read([{ ...cardOnly, cardCodes: { gct: "codes/RSBE01.gct", config: null } }])).toEqual([]);
    expect(read([{ ...cardOnly, cardCodes: codes, card: { ...game.card, parts: [], packedBytes: 0 } }])).toEqual([]);
  });

  it("leaves out a game whose id, launcher name, sizes or addresses are not safe", () => {
    expect(read([{ ...game, id: "../up" }])).toEqual([]);
    expect(read([{ ...game, launcher: { ...game.launcher, name: "..\\evil.elf" } }])).toEqual([]);
    expect(read([{ ...game, launcher: { ...game.launcher, name: "run.exe" } }])).toEqual([]);
    expect(read([{ ...game, launcher: { ...game.launcher, file: "file:///c:/x" } }])).toEqual([]);
    expect(read([{ ...game, card: { ...game.card, packedBytes: 11 } }])).toEqual([]);
    expect(read([{ ...game, card: { ...game.card, bytes: 2 ** 60 } }])).toEqual([]);
    expect(read([game, game]).length).toBe(1);
  });

  it("reads a game's official downloads, with or without our store behind them", () => {
    const source = {
      kind: "zip",
      url: "https://github.com/x/y/releases/download/v1/rex.zip",
      bytes: 1000,
      launcher: "rex/user/Launcher/REX Launcher.elf",
      card: "rex/user/Wii/sd.raw",
      downloadBytes: 900,
    };
    const parsed = {
      kind: "zip",
      url: source.url,
      bytes: 1000,
      launcherEntry: source.launcher,
      cardEntry: source.card,
      downloadBytes: 900,
    };
    // Our store as the backup.
    const [backed] = read([{ ...game, sources: [source] }]);
    expect(backed.sources).toEqual([parsed]);
    expect(backed.launcher!.url).toBe("https://host/games/rex/1/launcher.bin");
    expect(gameDownloadBytes(backed)).toBe(900);
    // Not on our store at all: no launcher file, no pack.
    const { file: _file, ...launcher } = game.launcher;
    const { parts: _parts, packedBytes: _packed, ...card } = game.card;
    const [official] = read([{ ...game, launcher, card, sources: [source] }]);
    expect(official.launcher!.url).toBeUndefined();
    expect(official.card.parts).toEqual([]);
    expect(official.sources).toEqual([parsed]);
    // Our store only, as before.
    const [ours] = read([game]);
    expect(ours.sources).toBeUndefined();
    expect(gameDownloadBytes(ours)).toBe(10);
    // Nowhere to get it from, half a store, or a download of a kind this launcher does not read: left out.
    expect(read([{ ...game, launcher, card }])).toEqual([]);
    expect(read([{ ...game, card, sources: [source] }])).toEqual([]);
    expect(read([{ ...game, launcher, card, sources: [{ ...source, kind: "rar" }] }])).toEqual([]);
    expect(read([{ ...game, launcher, card, sources: [{ ...source, url: "file:///c:/x.zip" }] }])).toEqual([]);
    // A kind it does not read beside one it does: the other stays.
    expect(read([{ ...game, sources: [{ ...source, kind: "rar" }, source] }])[0].sources).toEqual([parsed]);
  });

  it("reads a makers' card file, its launcher file from our store", () => {
    const url = "https://github.com/djpvstv/vBrawl/releases/download/v0.0.7/vBrawl_V4.raw";
    const source = { kind: "card", url, bytes: game.card.bytes };
    const parsed = { kind: "card", url, bytes: game.card.bytes, downloadBytes: game.card.bytes };
    // Our store as the backup.
    const [backed] = read([{ ...game, sources: [source] }]);
    expect(backed.sources).toEqual([parsed]);
    expect(gameDownloadBytes(backed)).toBe(game.card.bytes);
    // Our launcher file alone, the card from its makers.
    const { parts: _parts, packedBytes: _packed, ...card } = game.card;
    const [official] = read([{ ...game, card, sources: [source] }]);
    expect(official.launcher!.url).toBe("https://host/games/rex/1/launcher.bin");
    expect(official.card.parts).toEqual([]);
    expect(official.sources).toEqual([parsed]);
    // A card file of another size, or one with no launcher file to go with it: left out (and the game with it when
    // nothing else is left).
    expect(read([{ ...game, card, sources: [{ ...source, bytes: 65535 }] }])).toEqual([]);
    expect(read([{ ...game, sources: [{ ...source, bytes: 65535 }] }])[0].sources).toBeUndefined();
    const { file: _file, ...launcher } = game.launcher;
    expect(read([{ ...game, launcher, card, sources: [source] }])).toEqual([]);
    // Our launcher file alone without a card file: half a store.
    const zip = { kind: "zip", url: "https://x/a.zip", bytes: 9, launcher: "a.elf", card: "sd.raw", downloadBytes: 9 };
    expect(read([{ ...game, card, sources: [zip] }])).toEqual([]);
  });

  it("reads a game's save, and leaves out one whose file names or sizes are not safe (the game stays)", () => {
    const save = {
      file: "rex/save-1.bin",
      bytes: 10,
      sha256: "d".repeat(64),
      files: [
        { name: "autosv0.bin", bytes: 4 },
        { name: "banner.bin", bytes: 6 },
      ],
    };
    expect(read([{ ...game, save }])[0].save).toEqual({
      ...save,
      file: undefined,
      url: "https://host/games/rex/save-1.bin",
    });
    for (const bad of [
      { ...save, files: [...save.files, { name: "../fst.bin", bytes: 1 }] },
      { ...save, files: [...save.files, { name: "Banner.bin", bytes: 1 }] },
      { ...save, files: [save.files[0]] },
      { ...save, files: [...save.files, save.files[0]] },
      { ...save, files: [...save.files, { name: "x.bin", bytes: 2 ** 40 }] },
      { ...save, sha256: "nope" },
    ]) {
      const [rex] = read([{ ...game, save: bad }]);
      expect(rex.id).toBe("rex");
      expect(rex.save).toBeUndefined();
    }
  });

  it("calls vBrawl Brawl, whatever the catalog names it", () => {
    const [vbrawl, rex] = read([
      { ...game, id: "vbrawl", name: "vBrawl" },
      { ...game, id: "rex", name: "REX" },
    ]);
    expect([vbrawl.name, rex.name]).toEqual(["Brawl", "REX"]);
  });

  it("throws on what is no catalog", () => {
    expect(() => parseCatalog("<html>", "https://host/")).toThrow();
    expect(() => parseCatalog("{}", "https://host/")).toThrow();
  });

  it("reads pictures for mods by their launcher file, and none from a catalog without them", () => {
    const icons = (list: unknown) =>
      parseCatalogIcons(JSON.stringify({ format: 1, games: [], icons: list }), "https://host/games/catalog.json");
    const sha = "d".repeat(64);
    expect(icons([{ launcher: sha, file: "art/rex-1a2b3c4d.png", name: "REX" }])).toEqual([
      { launcher: sha, art: { url: "https://host/games/art/rex-1a2b3c4d.png", cover: false } },
    ]);
    // Not a hash, not an address of the web, the same mod twice: left out.
    expect(
      icons([
        { launcher: "rex", file: "art/a.png" },
        { launcher: sha, file: "file:///c:/x.png" },
        { launcher: sha, file: "art/a.png", cover: true },
        { launcher: sha, file: "art/b.png" },
      ]),
    ).toEqual([{ launcher: sha, art: { url: "https://host/games/art/a.png", cover: true } }]);
    // A rule with a card is the card's, whatever launcher it names beside it; the first of each holds.
    const card = "e".repeat(64);
    expect(
      icons([
        { card, launcher: sha, file: "art/vs.png" },
        { launcher: sha, file: "art/rex.png" },
        { card, file: "art/late.png" },
      ]),
    ).toEqual([
      { card, art: { url: "https://host/games/art/vs.png", cover: false } },
      { launcher: sha, art: { url: "https://host/games/art/rex.png", cover: false } },
    ]);
    expect(icons(undefined)).toEqual([]);
    expect(parseCatalogIcons("<html>", "https://host/")).toEqual([]);
  });

  it("reads Home's chips (home), leaving out what is not an id or is there twice", () => {
    const home = (value: unknown) => parseCatalogHome(JSON.stringify({ format: 1, games: [], home: value }));
    expect(home({ featured: ["pplus", "vbrawl", "combo-mode"], more: ["rex-raturdays-te"] })).toEqual({
      featured: ["pplus", "vbrawl", "combo-mode"],
      more: ["rex-raturdays-te"],
    });
    expect(home({ featured: ["rex", "REX", "../x", 3, "rex"], more: ["rex", "cobalt-x"] })).toEqual({
      featured: ["rex"],
      more: ["cobalt-x"],
    });
    expect(home({ featured: ["rex"] })).toEqual({ featured: ["rex"], more: [] });
    // None, or not a list: the launcher's own.
    expect(home(undefined)).toBeNull();
    expect(home({ more: ["rex"] })).toBeNull();
    expect(parseCatalogHome("<html>")).toBeNull();
  });
});

describe("the games on this computer", () => {
  let dir: string;
  let installedSeen: InstalledGame[][];
  beforeEach(async () => {
    dir = await mkdtemp(path.join(os.tmpdir(), "games-test-"));
    installedSeen = [];
  });
  afterEach(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  /** A store with one game, and a Games over it; `save`: the game's save, its files by name. */
  function setUp(
    card: Buffer,
    release: string,
    save?: Record<string, Buffer>,
    cardOnly = false,
    playerCards?: () => Promise<string[]>,
  ) {
    const launcher = Buffer.from(`launcher of ${release}`);
    const pack = makePack(card);
    const base = "https://store.test/";
    const files: Record<string, Buffer> = {
      [`${base}rex/launcher.bin`]: launcher,
      [`${base}rex/card.index`]: pack.index,
      [`${base}rex/card.pack.000`]: pack.parts[0],
    };
    const savePacked = save ? zlib.deflateRawSync(Buffer.concat(Object.values(save))) : null;
    if (savePacked) {
      files[`${base}rex/save.bin`] = savePacked;
    }
    const catalog = {
      format: 1,
      games: [
        {
          id: "rex",
          name: "REX",
          release,
          disc: "RSBE01",
          // A card-only game (docs/design/sd-only-mods.md): its codes on its card instead.
          ...(cardOnly
            ? { cardCodes: { gct: "/codes/RSBE01.gct", config: "/gameconfig.txt" } }
            : {
                launcher: {
                  name: "REX Launcher.elf",
                  file: "rex/launcher.bin",
                  bytes: launcher.length,
                  sha256: sha(launcher),
                },
              }),
          card: {
            bytes: card.length,
            packedBytes: pack.parts[0].length,
            index: { file: "rex/card.index", bytes: pack.index.length, sha256: sha(pack.index) },
            parts: [{ file: "rex/card.pack.000", bytes: pack.parts[0].length }],
          },
          ...(save && savePacked
            ? {
                save: {
                  file: "rex/save.bin",
                  bytes: savePacked.length,
                  sha256: sha(savePacked),
                  files: Object.entries(save).map(([name, data]) => ({ name, bytes: data.length })),
                },
              }
            : {}),
        },
      ],
    };
    const store = fakeStore(files);
    const state = { catalog, files, fail: false };
    const games = new Games({
      root: () => path.join(dir, "games"),
      catalogUrl: `${base}catalog.json`,
      fetch: (async () => {
        if (state.fail) {
          throw new Error("offline");
        }
        return new Response(JSON.stringify(state.catalog), { status: 200 });
      }) as typeof fetch,
      fetchRange: store.fetchRange,
      onInstalled: (list) => {
        installedSeen.push(list);
      },
      ...(playerCards ? { playerCards } : {}),
    });
    return { games, store, state, launcher };
  }

  it("copies what the player's own copy of the game has instead of downloading it (bug #670)", async () => {
    const card = makeCard(64, 9);
    // Theirs, played offline in their own Dolphin: two chunks the game wrote.
    const theirs = Buffer.from(card);
    theirs.fill("their save ", 5 * CHUNK_BYTES, 6 * CHUNK_BYTES);
    theirs.fill("their replay ", 33 * CHUNK_BYTES, 34 * CHUNK_BYTES);
    const theirPath = path.join(dir, "their REX", "sd.raw");
    await mkdir(path.dirname(theirPath), { recursive: true });
    await writeFile(theirPath, theirs);
    const without = setUp(card, "1");
    await without.games.install("rex");
    const whole = without.store.asked["https://store.test/rex/card.pack.000"];
    await rm(path.join(dir, "games"), { recursive: true, force: true });

    const one = setUp(card, "1", undefined, false, async () => [theirPath, path.join(dir, "gone", "sd.raw")]);
    await one.games.install("rex");
    const [installed] = await one.games.installed();
    expect((await readFile(installed.sdPath)).equals(card)).toBe(true);
    // Two chunks of repeating text fetched, not the card.
    expect(one.store.asked["https://store.test/rex/card.pack.000"]).toBeLessThan(2000);
    expect(whole).toBeGreaterThan(10 * CHUNK_BYTES);
    // Their card is only read.
    expect((await readFile(theirPath)).equals(theirs)).toBe(true);
  });

  it("installs a game, lists it, updates it for what changed, and deletes it", async () => {
    const v1 = makeCard(32, 7);
    const one = setUp(v1, "1");
    expect((await one.games.state()).games[0].status).toBe("notInstalled");
    const after = await one.games.install("rex");
    expect(after.games[0].status).toBe("installed");
    const [installed] = await one.games.installed();
    expect(installed.release).toBe("1");
    expect(path.basename(installed.launcherPath!)).toBe("REX Launcher.elf");
    expect((await readFile(installed.sdPath)).equals(v1)).toBe(true);
    expect((await readFile(installed.launcherPath!)).equals(one.launcher)).toBe(true);
    expect(installedSeen[installedSeen.length - 1].map((g) => g.id)).toEqual(["rex"]);

    // A new release in the catalog: the same folder, read by a launcher started again.
    const v2 = Buffer.from(v1);
    v2.fill("release two ", 9 * CHUNK_BYTES, 10 * CHUNK_BYTES);
    const two = setUp(v2, "2");
    const seen = await two.games.state();
    expect(seen.games[0]).toMatchObject({ status: "update", installedRelease: "1" });
    await two.games.install("rex");
    expect((await readFile(installed.sdPath)).equals(v2)).toBe(true);
    expect(two.store.asked["https://store.test/rex/card.pack.000"]).toBeLessThan(2000);
    expect((await two.games.installed())[0].release).toBe("2");

    await two.games.remove("rex");
    expect(await two.games.installed()).toEqual([]);
    expect((await two.games.state()).games[0].status).toBe("notInstalled");
  });

  it("installs a game that is only an SD card: its card, no launcher file, and its codes", async () => {
    const card = makeCard(16, 3);
    const one = setUp(card, "1", undefined, true);
    expect((await one.games.install("rex")).games[0].status).toBe("installed");
    const [installed] = await one.games.installed();
    expect(installed.launcherPath).toBeNull();
    expect(installed.cardCodes).toEqual({ gct: "/codes/RSBE01.gct", config: "/gameconfig.txt" });
    expect(installed.missing).toBeUndefined();
    expect((await readFile(installed.sdPath)).equals(card)).toBe(true);
    expect(one.store.asked["https://store.test/rex/launcher.bin"]).toBeUndefined();
    await one.games.remove("rex");
    expect(await one.games.installed()).toEqual([]);
  });

  it("gets the game's save with it, and a save the catalog gained after the game was installed", async () => {
    const card = makeCard(8, 3);
    const save = { "autosv0.bin": Buffer.from("rules: items off"), "banner.bin": Buffer.alloc(0x72a0, 7) };
    const one = setUp(card, "1", save);
    await one.games.install("rex");
    const [installed] = await one.games.installed();
    expect(installed.saveDir).toBe(path.join(dir, "games", "rex", "save", "data"));
    expect((await readdir(installed.saveDir!)).sort()).toEqual(["autosv0.bin", "banner.bin"]);
    expect((await readFile(path.join(installed.saveDir!, "autosv0.bin"))).equals(save["autosv0.bin"])).toBe(true);
    // Once there, not fetched again.
    const asked = one.store.asked["https://store.test/rex/save.bin"];
    await one.games.fetchSaves();
    expect(one.store.asked["https://store.test/rex/save.bin"]).toBe(asked);

    // Installed by a launcher from before saves: the save comes at the next start, the card is not touched.
    await rm(path.join(dir, "games", "rex", "save"), { recursive: true });
    const record = JSON.parse(await readFile(path.join(dir, "games", "rex", "installed.json"), "utf8"));
    delete record.save;
    await writeFile(path.join(dir, "games", "rex", "installed.json"), JSON.stringify(record));
    expect((await one.games.installed())[0].saveDir).toBeUndefined();
    const newer = { ...save, "autosv0.bin": Buffer.from("rules: stock") };
    const two = setUp(card, "1", newer);
    installedSeen = [];
    await two.games.fetchSaves();
    expect(two.store.asked["https://store.test/rex/card.pack.000"]).toBeUndefined();
    expect(installedSeen[0][0].saveDir).toBe(installed.saveDir);
    expect((await readFile(path.join(installed.saveDir!, "autosv0.bin"))).toString()).toBe("rules: stock");
  });

  it("installs a game whose save is not what the catalog says, without the save", async () => {
    const card = makeCard(8, 4);
    const { games, state } = setUp(card, "1", { "banner.bin": Buffer.alloc(16, 1) });
    state.files["https://store.test/rex/save.bin"] = zlib.deflateRawSync(Buffer.alloc(16, 2));
    await games.install("rex");
    const [installed] = await games.installed();
    expect((await readFile(installed.sdPath)).equals(card)).toBe(true);
    expect(installed.saveDir).toBeUndefined();
  });

  it("does not list a game whose download stopped, and goes on with it the next time", async () => {
    const card = makeCard(48, 8);
    const { games, store } = setUp(card, "1");
    let calls = 0;
    const real = store.fetchRange;
    const stopping: RangeFetch = async (url, first, last, signal) => {
      if (url.endsWith("card.pack.000") && ++calls === 1) {
        games.cancel();
      }
      return real(url, first, last, signal);
    };
    (games as unknown as { options: { fetchRange: RangeFetch } }).options.fetchRange = stopping;
    await expect(games.install("rex")).rejects.toBeInstanceOf(GamesCancelled);
    // Listed as a download that did not finish: no game to play (the games manager leaves it out).
    expect((await games.installed()).map((g) => [g.id, !!g.partial])).toEqual([["rex", true]]);
    expect(installedSeen[installedSeen.length - 1].map((g) => !!g.partial)).toEqual([true]);
    expect((await games.state()).games[0].status).toBe("notInstalled");
    await games.install("rex");
    expect((await readFile((await games.installed())[0].sdPath)).equals(card)).toBe(true);
  });

  it("keeps the installed games listed while the catalog can't be read", async () => {
    const { games, state } = setUp(makeCard(8, 9), "1");
    await games.install("rex");
    state.fail = true;
    const later = await games.state({ refresh: true });
    expect(later.catalog).toBe("unreachable");
    expect(later.games[0].status).toBe("installed");
  });

  /** The player's own copy of the game, in a folder of theirs, given as the games manager would. */
  async function ownCopy(games: Games, launcher: Buffer, card: Buffer) {
    const own = path.join(dir, "own");
    await mkdir(own, { recursive: true });
    const files = { launcherPath: path.join(own, "My REX.elf"), sdPath: path.join(own, "sd.raw") };
    await writeFile(files.launcherPath, launcher);
    await writeFile(files.sdPath, card);
    await writeFile(path.join(own, "Dolphin.exe"), "their Dolphin");
    (games as unknown as { options: { ownCopy: unknown } }).options.ownCopy = async () => files;
    return { own, ...files };
  }

  it("takes the player's own copy of the game where it is: nothing downloaded, nothing copied", async () => {
    const card = makeCard(32, 11);
    const { games, store, launcher } = setUp(card, "1");
    const own = await ownCopy(games, launcher, card);
    await games.adoptOwnCopies();
    const [installed] = await games.installed();
    expect(installed).toMatchObject({
      id: "rex",
      release: "1",
      own: true,
      launcherPath: own.launcherPath,
      sdPath: own.sdPath,
    });
    expect(installed.missing).toBeUndefined();
    expect(installedSeen[installedSeen.length - 1].map((g) => g.id)).toEqual(["rex"]);
    expect(store.asked).toEqual({});
    expect((await games.state()).games[0].status).toBe("installed");
    // Install has nothing to do.
    await games.install("rex");
    expect(store.asked).toEqual({});
  });

  it("does not take a copy whose launcher file or card size is not the catalog's", async () => {
    const card = makeCard(32, 13);
    const { games, launcher } = setUp(card, "1");
    await ownCopy(games, Buffer.concat([launcher, Buffer.from("!")]), card);
    await games.adoptOwnCopies();
    expect(await games.installed()).toEqual([]);
    await ownCopy(games, launcher, card.subarray(0, card.length - CHUNK_BYTES));
    await games.adoptOwnCopies();
    expect(await games.installed()).toEqual([]);
  });

  it("says a game whose files are gone is missing, and downloads it into its own folder again", async () => {
    const card = makeCard(16, 14);
    const { games, store, launcher } = setUp(card, "1");
    const own = await ownCopy(games, launcher, card);
    await games.adoptOwnCopies();
    await rm(own.own, { recursive: true, force: true });
    expect((await games.installed())[0]).toMatchObject({ id: "rex", missing: true });
    expect((await games.state()).games[0]).toMatchObject({ status: "notInstalled", missing: true });
    // The copy is gone: the games manager has none to give.
    (games as unknown as { options: { ownCopy: unknown } }).options.ownCopy = async () => null;
    await games.install("rex");
    const [installed] = await games.installed();
    expect(installed.own).toBeUndefined();
    expect(installed.sdPath.startsWith(path.join(dir, "games"))).toBe(true);
    expect((await readFile(installed.sdPath)).equals(card)).toBe(true);
    expect(store.asked["https://store.test/rex/card.pack.000"]).toBeGreaterThan(0);
  });

  it("updates the player's copy from its card into its own folder, fetching only what changed", async () => {
    const v1 = makeCard(32, 12);
    const one = setUp(v1, "1");
    const own = await ownCopy(one.games, one.launcher, v1);
    await one.games.adoptOwnCopies();
    const v2 = Buffer.from(v1);
    v2.fill("release two ", 6 * CHUNK_BYTES, 7 * CHUNK_BYTES);
    const two = setUp(v2, "2");
    (two.games as unknown as { options: { ownCopy: unknown } }).options.ownCopy = async () => null;
    expect((await two.games.state()).games[0].status).toBe("update");
    await two.games.install("rex");
    const [installed] = await two.games.installed();
    expect(installed).toMatchObject({ release: "2" });
    expect(installed.own).toBeUndefined();
    expect((await readFile(installed.sdPath)).equals(v2)).toBe(true);
    // The one chunk that differs, and no other; the player's files are left as they were.
    expect(two.store.asked["https://store.test/rex/card.pack.000"]).toBeLessThanOrEqual(CHUNK_BYTES);
    expect((await readFile(own.sdPath)).equals(v1)).toBe(true);
  });

  it("deletes a game that was the player's own copy and leaves their files (one card per game: theirs is theirs)", async () => {
    const card = makeCard(8, 15);
    const { games, launcher } = setUp(card, "1");
    const own = await ownCopy(games, launcher, card);
    await games.adoptOwnCopies();
    const before = (await readdir(own.own)).sort();
    await games.remove("rex");
    expect(await games.installed()).toEqual([]);
    expect((await readdir(own.own)).sort()).toEqual(before);
  });

  it("refuses a launcher file that is not the catalog's", async () => {
    const { games, state } = setUp(makeCard(8, 10), "1");
    state.files["https://store.test/rex/launcher.bin"].fill(0);
    await expect(games.install("rex")).rejects.toThrow(/launcher file/);
    expect((await games.installed()).every((g) => g.partial)).toBe(true);
  });
});

describe("a game from its makers' download", () => {
  let dir: string;
  beforeEach(async () => {
    dir = await mkdtemp(path.join(os.tmpdir(), "games-test-"));
  });
  afterEach(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  const ZIP_URL = "https://github.test/rex/releases/download/v1/REX.zip";
  const LAUNCHER_ENTRY = "REX Dolphin/user/Launcher/REX Launcher.elf";
  const CARD_ENTRY = "REX Dolphin/user/Wii/sd.raw";

  /**
   * A game whose makers publish a zip of a whole Dolphin with its two files in it; `store`: our store has it too.
   * `zip` is what the makers' server serves (by default the right one).
   */
  function setUp(card: Buffer, opts: { store: boolean; zip?: Buffer; cardEntry?: ZipSource }) {
    const launcher = Buffer.from("the makers' launcher file");
    const pack = makePack(card);
    const zip =
      opts.zip ??
      makeZip([
        // A Dolphin beside the two files, as big as they are: an install downloads none of it.
        { name: "REX Dolphin/Dolphin.exe", data: makeCard(48, 99) },
        { name: LAUNCHER_ENTRY, data: launcher },
        opts.cardEntry ?? { name: CARD_ENTRY, data: card },
      ]);
    const base = "https://store.test/";
    const files: Record<string, Buffer> = {
      [`${base}rex/card.index`]: pack.index,
      ...(opts.store ? { [`${base}rex/launcher.bin`]: launcher, [`${base}rex/card.pack.000`]: pack.parts[0] } : {}),
    };
    const catalog = {
      format: 1,
      games: [
        {
          id: "rex",
          name: "REX",
          release: "1",
          disc: "RSBE01",
          launcher: {
            name: "REX Launcher.elf",
            bytes: launcher.length,
            sha256: sha(launcher),
            ...(opts.store ? { file: "rex/launcher.bin" } : {}),
          },
          card: {
            bytes: card.length,
            index: { file: "rex/card.index", bytes: pack.index.length, sha256: sha(pack.index) },
            ...(opts.store
              ? {
                  packedBytes: pack.parts[0].length,
                  parts: [{ file: "rex/card.pack.000", bytes: pack.parts[0].length }],
                }
              : {}),
          },
          sources: [
            {
              kind: "zip",
              url: ZIP_URL,
              bytes: zip.length,
              launcher: LAUNCHER_ENTRY,
              card: CARD_ENTRY,
              downloadBytes: zip.length,
            },
          ],
        },
      ],
    };
    const store = fakeStore(files);
    const server = { zip, down: false, asked: 0 };
    const logs: string[] = [];
    const games = new Games({
      root: () => path.join(dir, "games"),
      catalogUrl: `${base}catalog.json`,
      fetch: (async (input: string | URL | Request, init?: RequestInit) => {
        const url = String(input);
        if (url.endsWith("catalog.json")) {
          return new Response(JSON.stringify(catalog), { status: 200 });
        }
        if (url !== ZIP_URL) {
          return new Response("no", { status: 404 });
        }
        if (server.down) {
          // Google Drive's answer when too many have downloaded a file today: a page, not the file.
          return new Response("<html>Quota exceeded</html>", { status: 200, headers: { "Content-Type": "text/html" } });
        }
        const range = /bytes=(\d+)-(\d*)/.exec(new Headers(init?.headers).get("Range") ?? "");
        const first = Number(range?.[1] ?? 0);
        const last = Math.min(server.zip.length - 1, range?.[2] ? Number(range[2]) : server.zip.length - 1);
        server.asked += last - first + 1;
        return new Response(new Uint8Array(server.zip.subarray(first, last + 1)), {
          status: 206,
          headers: { "Content-Range": `bytes ${first}-${last}/${server.zip.length}` },
        });
      }) as typeof fetch,
      fetchRange: store.fetchRange,
      log: (message) => logs.push(message),
    });
    return { games, store, server, launcher, logs, zip };
  }

  const packAsked = (store: { asked: Record<string, number> }) =>
    store.asked["https://store.test/rex/card.pack.000"] ?? 0;

  it("installs from the makers' zip alone: only its two files, checked against our index", async () => {
    const card = makeCard(24, 21, 300);
    const { games, server, store, launcher, zip } = setUp(card, { store: false });
    await games.install("rex");
    const [installed] = await games.installed();
    expect((await readFile(installed.sdPath)).equals(card)).toBe(true);
    expect((await readFile(installed.launcherPath!)).equals(launcher)).toBe(true);
    // The Dolphin beside them is not downloaded; nothing of a pack is (there is none).
    expect(server.asked).toBeLessThan(zip.length);
    expect(packAsked(store)).toBe(0);
    // Nothing is left beside the card.
    expect((await readdir(path.dirname(installed.sdPath))).sort()).toEqual(["installed.json", "launcher", "sd.raw"]);
  });

  it("unpacks a card the makers packed with Deflate64", async () => {
    const fixture = await readFile(path.join(__dirname, "..", "brawlback", "fixtures", "deflate64.bin"));
    const card = inflate64Sync(fixture);
    const { games } = setUp(card, {
      store: false,
      cardEntry: { name: CARD_ENTRY, data: card, packed: fixture, method: 9 },
    });
    await games.install("rex");
    expect((await readFile((await games.installed())[0].sdPath)).equals(card)).toBe(true);
  });

  it("goes on to our store when the makers' download is refused, and nothing reaches the player", async () => {
    const card = makeCard(16, 22);
    const { games, server, logs } = setUp(card, { store: true });
    server.down = true;
    const state = await games.install("rex");
    expect(state.error).toBeNull();
    expect((await readFile((await games.installed())[0].sdPath)).equals(card)).toBe(true);
    expect(logs.some((l) => /github\.test.*failed.*trying our store/.test(l))).toBe(true);
  });

  it("goes on to our store when the makers' card is not the one the catalog names, keeping what is right", async () => {
    const card = makeCard(32, 23);
    const wrong = Buffer.from(card);
    wrong.fill("changed ", 3 * CHUNK_BYTES, 4 * CHUNK_BYTES);
    const { games, store } = setUp(card, { store: true, cardEntry: { name: CARD_ENTRY, data: wrong } });
    await games.install("rex");
    expect((await readFile((await games.installed())[0].sdPath)).equals(card)).toBe(true);
    // One chunk came from the store, not the whole pack.
    expect(packAsked(store)).toBeLessThan(2 * CHUNK_BYTES);
  });

  it("goes on to our store when the makers' zip has changed since the catalog was written", async () => {
    const card = makeCard(8, 24);
    const { games, server, store } = setUp(card, { store: true });
    server.zip = Buffer.concat([server.zip, Buffer.alloc(10)]);
    await games.install("rex");
    expect((await readFile((await games.installed())[0].sdPath)).equals(card)).toBe(true);
    expect(packAsked(store)).toBeGreaterThan(0);
  });

  it("says why when the makers' download fails and there is no store to go on to", async () => {
    const { games, server } = setUp(makeCard(8, 25), { store: false });
    server.down = true;
    await expect(games.install("rex")).rejects.toThrow(/HTTP 200/);
    const state = await games.state();
    expect(state.error?.id).toBe("rex");
    expect((await games.installed()).every((g) => g.partial)).toBe(true);
  });

  it("updates from our store first, which fetches only the chunks that differ, not the makers' whole card", async () => {
    const card = makeCard(32, 26);
    const { games, server, store } = setUp(card, { store: true });
    // An older release here: the same card but one chunk.
    const folder = path.join(dir, "games", "rex");
    await mkdir(folder, { recursive: true });
    const old = Buffer.from(card);
    old.fill("release one ", 5 * CHUNK_BYTES, 6 * CHUNK_BYTES);
    await writeFile(path.join(folder, "sd.raw"), old);
    await writeFile(
      path.join(folder, "installed.json"),
      JSON.stringify({ id: "rex", name: "REX", release: "0", launcherName: "REX Launcher.elf", complete: false }),
    );
    await games.install("rex");
    expect((await readFile((await games.installed())[0].sdPath)).equals(card)).toBe(true);
    expect(server.asked).toBe(0);
    expect(packAsked(store)).toBeLessThanOrEqual(CHUNK_BYTES);
  });
});

describe("a game from its makers' card file", () => {
  let dir: string;
  beforeEach(async () => {
    dir = await mkdtemp(path.join(os.tmpdir(), "games-test-"));
  });
  afterEach(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  const CARD_URL = "https://github.test/vbrawl/releases/download/v0.0.7/vBrawl_V4.raw";

  /** vBrawl: its makers publish the card as a plain file; our store has its launcher file (`pack`: and the card). */
  function setUp(card: Buffer, opts: { pack: boolean; served?: Buffer }) {
    const launcher = Buffer.from("vBrawl Netplay Launcher");
    const pack = makePack(card);
    const base = "https://store.test/";
    const store = fakeStore({
      [`${base}vbrawl/card.index`]: pack.index,
      [`${base}vbrawl/launcher.bin`]: launcher,
      [CARD_URL]: opts.served ?? card,
      ...(opts.pack ? { [`${base}vbrawl/card.pack.000`]: pack.parts[0] } : {}),
    });
    const catalog = {
      format: 1,
      games: [
        {
          id: "vbrawl",
          name: "vBrawl",
          release: "V4 (0.0.7)",
          disc: "RSBE01",
          launcher: {
            name: "vBrawl Netplay Launcher.dol",
            bytes: launcher.length,
            sha256: sha(launcher),
            file: "vbrawl/launcher.bin",
          },
          card: {
            bytes: card.length,
            index: { file: "vbrawl/card.index", bytes: pack.index.length, sha256: sha(pack.index) },
            ...(opts.pack
              ? {
                  packedBytes: pack.parts[0].length,
                  parts: [{ file: "vbrawl/card.pack.000", bytes: pack.parts[0].length }],
                }
              : {}),
          },
          sources: [{ kind: "card", url: CARD_URL, bytes: card.length }],
        },
      ],
    };
    const logs: string[] = [];
    const games = new Games({
      root: () => path.join(dir, "games"),
      catalogUrl: `${base}catalog.json`,
      fetch: (async () => new Response(JSON.stringify(catalog), { status: 200 })) as unknown as typeof fetch,
      fetchRange: store.fetchRange,
      log: (message) => logs.push(message),
    });
    return { games, store, launcher, logs };
  }

  it("installs the card from its makers' file and the launcher file from our store, skipping zero chunks", async () => {
    const card = makeCard(24, 31, 300);
    const { games, store, launcher } = setUp(card, { pack: false });
    await games.install("vbrawl");
    const [installed] = await games.installed();
    expect((await readFile(installed.sdPath)).equals(card)).toBe(true);
    expect((await readFile(installed.launcherPath!)).equals(launcher)).toBe(true);
    // A quarter of makeCard's chunks are zeros: not fetched.
    expect(store.asked[CARD_URL]).toBeLessThan(card.length - 5 * CHUNK_BYTES);
  });

  it("updates from its makers' file first, fetching only the chunks that differ", async () => {
    const card = makeCard(32, 32);
    const { games, store } = setUp(card, { pack: true });
    const folder = path.join(dir, "games", "vbrawl");
    await mkdir(folder, { recursive: true });
    const old = Buffer.from(card);
    old.fill("0.0.6 ", 5 * CHUNK_BYTES, 6 * CHUNK_BYTES);
    await writeFile(path.join(folder, "sd.raw"), old);
    await writeFile(
      path.join(folder, "installed.json"),
      JSON.stringify({
        id: "vbrawl",
        name: "vBrawl",
        release: "V4",
        launcherName: "vBrawl Netplay Launcher.dol",
        complete: true,
      }),
    );
    await games.install("vbrawl");
    expect((await readFile((await games.installed())[0].sdPath)).equals(card)).toBe(true);
    expect(store.asked[CARD_URL]).toBe(CHUNK_BYTES);
    expect((await games.installed())[0].name).toBe("Brawl");
    expect(store.asked["https://store.test/vbrawl/card.pack.000"]).toBeUndefined();
  });

  it("goes on to our store when the makers' file is not the card the catalog names", async () => {
    const card = makeCard(16, 33);
    const served = Buffer.from(card);
    served.fill("camera 2.0 ", 2 * CHUNK_BYTES, 3 * CHUNK_BYTES);
    const { games, logs } = setUp(card, { pack: true, served });
    await games.install("vbrawl");
    expect((await readFile((await games.installed())[0].sdPath)).equals(card)).toBe(true);
    expect(logs.some((l) => /github\.test.*failed.*trying our store/.test(l))).toBe(true);
  });
});

describe("a game listed by its files (card.files)", () => {
  let dir: string;
  beforeEach(async () => {
    dir = await mkdtemp(path.join(os.tmpdir(), "games-files-test-"));
  });
  afterEach(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  const piece = (n: number, seed: number) => pattern(n, seed);
  /** Release 1, and release 2: a file first (every file after it moves), one file changed, one new. */
  const tree1: Node[] = [
    {
      name: "rex_",
      children: [
        { name: "a.pac", data: piece(300_000, 1) },
        { name: "b.pac", data: piece(90_000, 2) },
      ],
    },
    { name: "song.brstm", data: piece(1_500_000, 3) },
  ];
  const tree2: Node[] = [
    { name: "new.brstm", data: piece(200_000, 9) },
    {
      name: "rex_",
      children: [
        { name: "a.pac", data: piece(300_000, 1) },
        { name: "b.pac", data: piece(90_000, 22) },
      ],
    },
    { name: "song.brstm", data: piece(1_500_000, 3) },
  ];

  /** A store whose newest release is `newest` ("1" or "2"); release 2 keeps release 1 in `releases`. */
  async function setUp(newest: "1" | "2", { badList = false } = {}) {
    const card1 = buildFat({ fat: 16, partitioned: false, tree: tree1 });
    const card2 = buildFat({ fat: 16, partitioned: false, tree: tree2 });
    const list1 = await makeList(card1);
    const list2 = await makeList(card2, knownOf(list1.list));
    const card = newest === "1" ? card1 : card2;
    const list = newest === "1" ? list1 : list2;
    const pack = makePack(card);
    const launcher1 = Buffer.from("launcher of 1");
    const launcher2 = Buffer.from("launcher of 2");
    const launcher = newest === "1" ? launcher1 : launcher2;
    const base = "https://store.test/";
    const files: Record<string, Buffer> = {
      [`${base}rex/1/launcher.bin`]: launcher1,
      [`${base}rex/2/launcher.bin`]: launcher2,
      [`${base}rex/${newest}/card.index`]: pack.index,
      [`${base}rex/${newest}/card.pack.000`]: pack.parts[0],
      [`${base}rex/1/card.files`]: list1.list,
      [`${base}rex/2/card.files`]: list2.list,
      [`${base}rex/1/files.pack.000`]: list1.pack,
      [`${base}rex/2/files.pack.000`]: list2.pack,
    };
    // Pack 0 of a list is release 1's, pack 1 its own (makeList).
    const packsOf = (r: "1" | "2") =>
      r === "1"
        ? [
            { file: "rex/1/files.pack.000", bytes: 0 },
            { file: "rex/1/files.pack.000", bytes: list1.pack.length },
          ]
        : [
            { file: "rex/1/files.pack.000", bytes: list1.pack.length },
            { file: "rex/2/files.pack.000", bytes: list2.pack.length },
          ];
    const listFile = (r: "1" | "2", l: Buffer) => ({
      file: `rex/${r}/card.files`,
      bytes: l.length,
      sha256: badList ? "0".repeat(64) : sha(l),
    });
    const catalog = {
      format: 1,
      games: [
        {
          id: "rex",
          name: "REX",
          release: newest,
          disc: "RSBE01",
          launcher: {
            name: "REX Launcher.elf",
            file: `rex/${newest}/launcher.bin`,
            bytes: launcher.length,
            sha256: sha(launcher),
          },
          card: {
            bytes: card.length,
            packedBytes: pack.parts[0].length,
            index: { file: `rex/${newest}/card.index`, bytes: pack.index.length, sha256: sha(pack.index) },
            parts: [{ file: `rex/${newest}/card.pack.000`, bytes: pack.parts[0].length }],
            files: listFile(newest, list.list),
            packs: packsOf(newest),
            download: 1,
          },
          ...(newest === "2"
            ? {
                releases: [
                  {
                    release: "1",
                    launcher: {
                      name: "REX Launcher.elf",
                      file: "rex/1/launcher.bin",
                      bytes: launcher1.length,
                      sha256: sha(launcher1),
                    },
                    card: {
                      bytes: card1.length,
                      files: listFile("1", list1.list),
                      packs: packsOf("1"),
                      download: list1.pack.length,
                    },
                  },
                ],
              }
            : {}),
        },
      ],
    };
    const store = fakeStore(files);
    const games = new Games({
      root: () => path.join(dir, "games"),
      catalogUrl: `${base}catalog.json`,
      fetch: (async () => new Response(JSON.stringify(catalog), { status: 200 })) as typeof fetch,
      fetchRange: store.fetchRange,
    });
    return { games, store, card1, card2, list1, list2, pack };
  }

  it("reads a game's list of files, its packs and its older releases", async () => {
    const { games } = await setUp("2");
    const [entry] = (await games.state()).games;
    expect(entry.game.card.files?.url).toBe("https://store.test/rex/2/card.files");
    expect(entry.game.card.packs).toHaveLength(2);
    expect(entry.game.releases?.map((r) => r.release)).toEqual(["1"]);
    expect(entry.game.releases?.[0].launcher?.url).toBe("https://store.test/rex/1/launcher.bin");
  });

  it("installs from the packs, not the chunks", async () => {
    const { games, store, card2 } = await setUp("2");
    await games.install("rex");
    const [installed] = await games.installed();
    expect((await readFile(installed.sdPath)).equals(card2)).toBe(true);
    expect(store.asked["https://store.test/rex/2/card.pack.000"]).toBeUndefined();
    expect(await readdir(path.dirname(installed.sdPath))).not.toContain("sd.raw.next");
  });

  it("updates from the release before where its files moved, fetching only the files that changed", async () => {
    const one = await setUp("1");
    await one.games.install("rex");
    const two = await setUp("2");
    expect((await two.games.state()).games[0]).toMatchObject({ status: "update", installedRelease: "1" });
    await two.games.install("rex");
    const [installed] = await two.games.installed();
    expect(installed.release).toBe("2");
    expect((await readFile(installed.sdPath)).equals(two.card2)).toBe(true);
    // Nothing of release 1's pack (the moved files came from the card here); release 2's pack is only its new
    // pieces (the new and the changed file, the card's own FAT and folders), all of them fetched.
    expect(two.store.asked["https://store.test/rex/1/files.pack.000"]).toBeUndefined();
    expect(two.store.asked["https://store.test/rex/2/files.pack.000"]).toBe(two.list2.pack.length);
    expect(two.list2.pack.length).toBeLessThan(two.list1.pack.length / 3);
    expect(two.store.asked["https://store.test/rex/2/card.pack.000"]).toBeUndefined();
  });

  it("gets an older release beside the game for its replays, from the game's card and the packs", async () => {
    const { games, store, card1 } = await setUp("2");
    await games.install("rex");
    const before = store.asked["https://store.test/rex/1/files.pack.000"] ?? 0;
    await games.installRelease("rex", "1");
    const kept = await games.releases("rex");
    expect(kept).toHaveLength(1);
    expect(kept[0]).toMatchObject({ id: "rex", release: "1" });
    expect((await readFile(kept[0].sdPath)).equals(card1)).toBe(true);
    expect(path.basename(kept[0].launcherPath!)).toBe("REX Launcher.elf");
    // a.pac and song.brstm came from the game's card: release 1's pack gave its b.pac and its FAT and folders.
    expect((store.asked["https://store.test/rex/1/files.pack.000"] ?? 0) - before).toBeLessThan(150_000);
    // The game is still release 2, and a second ask downloads nothing.
    expect((await games.installed())[0].release).toBe("2");
    const asked = { ...store.asked };
    await games.installRelease("rex", "1");
    expect(store.asked).toEqual(asked);
    await expect(games.installRelease("rex", "0.9")).rejects.toThrow("not in the list of games");
  });

  it("says what each game and kept release takes and why it was got, and deletes a kept release alone", async () => {
    const { games, card1, card2 } = await setUp("2");
    await games.install("rex");
    await games.installRelease("rex", "1", "download");
    expect((await games.releases("rex"))[0]).toMatchObject({ release: "1", reason: "download" });
    expect((await games.releases("rex"))[0].at).toMatch(/^\d{4}-\d\d-\d\dT/);
    const [disk] = await games.onDisk();
    expect(disk).toMatchObject({ id: "rex", release: "2", releases: [{ release: "1", reason: "download" }] });
    // The game's bytes leave its older release out; each release's are its own folder's.
    expect(disk.bytes).toBeGreaterThanOrEqual(card2.length);
    expect(disk.bytes).toBeLessThan(card2.length + card1.length);
    expect(disk.releases[0].bytes).toBeGreaterThanOrEqual(card1.length);
    await games.removeRelease("rex", "1");
    expect(await games.releases("rex")).toEqual([]);
    expect((await games.installed())[0]).toMatchObject({ id: "rex", release: "2" });
    expect((await games.onDisk())[0].releases).toEqual([]);
    // Nothing to delete: nothing happens.
    await games.removeRelease("rex", "1");
    await expect(games.removeRelease("../rex", "1")).rejects.toThrow("Not a game");
  });

  it("installs from the chunks when its list of files is not what the catalog says", async () => {
    const { games, store, card2 } = await setUp("2", { badList: true });
    await games.install("rex");
    const [installed] = await games.installed();
    expect((await readFile(installed.sdPath)).equals(card2)).toBe(true);
    expect(store.asked["https://store.test/rex/2/card.pack.000"]).toBeGreaterThan(0);
  });
});
