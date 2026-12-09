import type { Node } from "@brawl_assets/testing/fat_image";
import { buildFat, pattern } from "@brawl_assets/testing/fat_image";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { assembleFromFiles, FILE_PIECE, listDownloadBytes, localPieces, parseCardFiles } from "./card_files";
import { knownOf, makeList } from "./card_files_testing";

const big = (n: number, seed: number) => pattern(n, seed);

/** Release 1: a few folders of files, one fragmented, one over a piece long. */
const release1: Node[] = [
  {
    name: "rex_",
    children: [
      {
        name: "pf",
        children: [
          { name: "a.pac", data: big(70_000, 1) },
          { name: "b.pac", data: big(9_000, 2), fragment: true },
        ],
      },
      { name: "song.brstm", data: big(FILE_PIECE + 300_000, 3) },
      { name: "RSBE01.GCT", data: big(2_000, 4) },
    ],
  },
  { name: "boot.elf", data: big(40_000, 5) },
];
/** Release 2: a file first (everything after it moves), one file changed, one new, one gone. */
const release2: Node[] = [
  { name: "new.brstm", data: big(150_000, 9) },
  {
    name: "rex_",
    children: [
      {
        name: "pf",
        children: [
          { name: "a.pac", data: big(70_000, 1) },
          { name: "b.pac", data: big(9_000, 2), fragment: true },
        ],
      },
      { name: "song.brstm", data: big(FILE_PIECE + 300_000, 3) },
      { name: "RSBE01.GCT", data: big(2_000, 44) },
    ],
  },
];

let tmp: string;
beforeAll(async () => {
  tmp = await fs.promises.mkdtemp(path.join(os.tmpdir(), "card-files-"));
});
afterAll(async () => {
  await fs.promises.rm(tmp, { recursive: true, force: true });
});
let counter = 0;
const nextFile = () => path.join(tmp, `card-${counter++}.raw`);

/** A RangeFetch over files in memory, counting what it serves. */
function memoryFetch(files: Record<string, Buffer>) {
  const served = { bytes: 0, requests: 0 };
  const fetchRange = async (url: string, first: number, last: number) => {
    const file = files[url];
    if (!file || last >= file.length) {
      throw new Error(`no ${url} ${first}-${last}`);
    }
    served.bytes += last - first + 1;
    served.requests++;
    return Buffer.from(file.subarray(first, last + 1));
  };
  return { fetchRange, served };
}

describe.each([16, 32] as const)("card.files on FAT%i", (fatType) => {
  const one = () => buildFat({ fat: fatType, partitioned: false, tree: release1 });
  const two = () => buildFat({ fat: fatType, partitioned: fatType === 32, tree: release2 });

  it("reads a list whose places cover the card once", async () => {
    const image = one();
    const { list } = await makeList(image);
    const parsed = parseCardFiles(list);
    expect(parsed.cardBytes).toBe(image.length);
    expect(parsed.packs).toBe(2);
    // The long file is two pieces, its first FILE_PIECE long.
    expect(parsed.pieces.some((p) => p.bytes === FILE_PIECE)).toBe(true);
    await expect(
      makeList(image, undefined, { corrupt: "overlap" }).then((l) => parseCardFiles(l.list)),
    ).rejects.toThrow("damaged");
    await expect(makeList(image, undefined, { corrupt: "gap" }).then((l) => parseCardFiles(l.list))).rejects.toThrow(
      "damaged",
    );
    expect(() => parseCardFiles(Buffer.from("not zlib"))).toThrow("damaged");
  });

  it("makes a card from nothing, from the pack", async () => {
    const image = two();
    const { list, pack } = await makeList(image);
    const parsed = parseCardFiles(list);
    const { fetchRange, served } = memoryFetch({ p0: Buffer.alloc(0), p1: pack });
    const file = nextFile();
    const result = await assembleFromFiles({
      file,
      list: parsed,
      local: [],
      from: {
        kind: "packs",
        packs: [
          { url: "p0", bytes: 0 },
          { url: "p1", bytes: pack.length },
        ],
      },
      fetchRange,
    });
    expect((await fs.promises.readFile(file)).equals(image)).toBe(true);
    expect(result.copiedBytes).toBe(0);
    expect(served.bytes).toBe(listDownloadBytes(parsed));
  });

  it("updates from the older release where its files moved, fetching only what changed", async () => {
    const old = one();
    const image = two();
    const first = await makeList(old);
    const { list, pack } = await makeList(image, knownOf(first.list));
    const parsed = parseCardFiles(list);
    const oldFile = nextFile();
    await fs.promises.writeFile(oldFile, old);
    const { fetchRange, served } = memoryFetch({ p0: first.pack, p1: pack });
    const file = nextFile();
    const result = await assembleFromFiles({
      file,
      list: parsed,
      local: [oldFile],
      from: {
        kind: "packs",
        packs: [
          { url: "p0", bytes: first.pack.length },
          { url: "p1", bytes: pack.length },
        ],
      },
      fetchRange,
    });
    expect((await fs.promises.readFile(file)).equals(image)).toBe(true);
    // The moved files (song, a.pac, the fragmented b.pac) came from the old card.
    expect(result.copiedBytes).toBeGreaterThanOrEqual(FILE_PIECE + 300_000 + 79_000);
    // Fetched: the new and the changed file, and the card's own FAT and folders; nothing of the moved ones.
    expect(served.bytes).toBeLessThan(150_000 + 2_000 + 64 * 1024);
    expect(served.bytes).toBeGreaterThan(0);
  });

  it("counts the copy from the older release in the check's progress", async () => {
    const old = one();
    const first = await makeList(old);
    const { list, pack } = await makeList(two(), knownOf(first.list));
    const parsed = parseCardFiles(list);
    const oldFile = nextFile();
    await fs.promises.writeFile(oldFile, old);
    const { fetchRange } = memoryFetch({ p0: first.pack, p1: pack });
    const checks: { done: number; total: number }[] = [];
    await assembleFromFiles({
      file: nextFile(),
      list: parsed,
      local: [oldFile],
      from: {
        kind: "packs",
        packs: [
          { url: "p0", bytes: first.pack.length },
          { url: "p1", bytes: pack.length },
        ],
      },
      fetchRange,
      onProgress: (p) => p.phase === "check" && checks.push(p),
    });
    const total = checks[0].total;
    expect(checks.every((p) => p.total === total)).toBe(true);
    expect(checks.every((p, i) => i === 0 || p.done >= checks[i - 1].done)).toBe(true);
    // Reading the old card is the first card's worth; the copy from it moves the bar on before the end.
    expect(total).toBe(2 * parsed.cardBytes);
    expect(checks.some((p) => p.done > parsed.cardBytes && p.done < total)).toBe(true);
    expect(checks[checks.length - 1].done).toBe(total);
  });

  it("goes on with a card half made, keeping what is right", async () => {
    const image = two();
    const { list, pack } = await makeList(image);
    const parsed = parseCardFiles(list);
    const file = nextFile();
    const half = Buffer.from(image);
    half.fill(0x55, Math.floor(half.length / 2));
    await fs.promises.writeFile(file, half);
    const { fetchRange, served } = memoryFetch({ p0: Buffer.alloc(0), p1: pack });
    const result = await assembleFromFiles({
      file,
      list: parsed,
      local: [],
      from: {
        kind: "packs",
        packs: [
          { url: "p0", bytes: 0 },
          { url: "p1", bytes: pack.length },
        ],
      },
      fetchRange,
    });
    expect((await fs.promises.readFile(file)).equals(image)).toBe(true);
    expect(result.keptBytes).toBeGreaterThan(0);
    expect(served.bytes).toBeLessThan(listDownloadBytes(parsed));
  });

  it("fetches from a plain card file, piece by piece where the card has it", async () => {
    const old = one();
    const image = two();
    const { list } = await makeList(image);
    const parsed = parseCardFiles(list);
    const oldFile = nextFile();
    await fs.promises.writeFile(oldFile, old);
    const { fetchRange, served } = memoryFetch({ plain: image });
    const file = nextFile();
    await assembleFromFiles({
      file,
      list: parsed,
      local: [oldFile],
      from: { kind: "plain", url: "plain" },
      fetchRange,
    });
    expect((await fs.promises.readFile(file)).equals(image)).toBe(true);
    expect(served.bytes).toBeLessThan(image.length / 2);
  });

  it("says what is missing when nothing may be fetched, and checks what it copies", async () => {
    const old = one();
    const image = two();
    const { list } = await makeList(image);
    const oldFile = nextFile();
    await fs.promises.writeFile(oldFile, old);
    const result = await assembleFromFiles({
      file: nextFile(),
      list: parseCardFiles(list),
      local: [oldFile],
      from: null,
      fetchRange: () => Promise.reject(new Error("nothing is fetched")),
    });
    expect(result.missing).toBeGreaterThan(0);
    // The card's own pieces of the old release, by hash.
    const have = await localPieces(oldFile);
    expect(have.size).toBeGreaterThan(3);
  });

  it("refuses a pack that is not what the list says", async () => {
    const image = two();
    const { list, pack } = await makeList(image);
    const bad = Buffer.from(pack);
    bad[10] ^= 0xff;
    const { fetchRange } = memoryFetch({ p0: Buffer.alloc(0), p1: bad });
    await expect(
      assembleFromFiles({
        file: nextFile(),
        list: parseCardFiles(list),
        local: [],
        from: {
          kind: "packs",
          packs: [
            { url: "p0", bytes: 0 },
            { url: "p1", bytes: bad.length },
          ],
        },
        fetchRange,
      }),
    ).rejects.toThrow(/damaged|not what it should be/);
  });
});
