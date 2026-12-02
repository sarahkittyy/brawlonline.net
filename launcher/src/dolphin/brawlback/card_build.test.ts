import { createHash } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";
import { pathToFileURL } from "url";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import type { CardBlocks } from "./card_build";
import { blockRuns, buildCardFromLocal } from "./card_build";
import { BrawlbackFiles, ensureCard } from "./install";
import { withLocalFiles } from "./local_fetch";
import { PPLUS_CARD_BLOCKS } from "./pplus_card_blocks";
import { BRAWLBACK_PPLUS_CARD } from "./protocol";

const BLOCK = 1024;

/** A small stand-in for the unchanged card: 40 blocks and a last one that is not whole. */
function unchangedCard(): Buffer {
  const card = Buffer.alloc(40 * BLOCK + 300);
  for (let i = 0; i < card.length; i++) {
    card[i] = (i * 31 + (i >> 8) * 7) & 0xff;
  }
  return card;
}

function blocksOf(card: Buffer, url: string): CardBlocks {
  const hashes: Buffer[] = [];
  for (let at = 0; at < card.length; at += BLOCK) {
    hashes.push(
      createHash("sha256")
        .update(card.subarray(at, at + BLOCK))
        .digest()
        .subarray(0, 8),
    );
  }
  return {
    sha256: createHash("sha256").update(card).digest("hex"),
    bytes: card.length,
    blockBytes: BLOCK,
    hashBytes: 8,
    url,
    hashes: Buffer.concat(hashes),
  };
}

describe("Brawlback's card built from the player's own", () => {
  let dir: string;
  let card: Buffer;
  let blocks: CardBlocks;
  let requests: string[];
  let fetchFn: typeof fetch;
  const local = () => path.join(dir, "local.raw");
  const out = () => path.join(dir, "out.raw");

  beforeEach(async () => {
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "bb-card-"));
    card = unchangedCard();
    await fs.promises.writeFile(path.join(dir, "release.raw"), card);
    blocks = blocksOf(card, pathToFileURL(path.join(dir, "release.raw")).toString());
    requests = [];
    const files = withLocalFiles(fetch);
    fetchFn = ((input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
      requests.push(new Headers(init?.headers).get("range") ?? "");
      return files(input, init);
    }) as typeof fetch;
  });
  afterEach(async () => {
    await fs.promises.rm(dir, { recursive: true, force: true });
  });

  /** The player's card: the unchanged one with these blocks written over. */
  const played = async (changed: number[]) => {
    const mine = Buffer.from(card);
    for (const index of changed) {
      mine.fill(0xee, index * BLOCK, Math.min(mine.length, (index + 1) * BLOCK));
    }
    await fs.promises.writeFile(local(), mine);
  };

  it("fetches only the blocks the player's card has differently", async () => {
    await played([0, 1, 2, 7, 19, 20, 40]);
    const phases: string[] = [];
    const fetched = await buildCardFromLocal(local(), out(), blocks, {
      fetch: fetchFn,
      onProgress: (phase, current, total) => phases.push(`${phase} ${current}/${total}`),
    });
    expect((await fs.promises.readFile(out())).equals(card)).toBe(true);
    // Six whole blocks and the short last one, in four requests by their offsets.
    expect(fetched).toBe(6 * BLOCK + 300);
    expect([...requests].sort()).toEqual(
      ["bytes=0-3071", "bytes=7168-8191", "bytes=19456-21503", "bytes=40960-41259"].sort(),
    );
    expect(phases[0]).toMatch(/^copy /);
    expect(phases).toContain(`copy ${card.length}/${card.length}`);
    expect(phases[phases.length - 1]).toBe(`download ${fetched}/${fetched}`);
    // The player's own card is only read.
    expect((await fs.promises.readFile(local())).equals(card)).toBe(false);
  });

  it("fetches nothing for a card that was never played on", async () => {
    await played([]);
    expect(await buildCardFromLocal(local(), out(), blocks, { fetch: fetchFn })).toBe(0);
    expect(requests).toEqual([]);
    expect((await fs.promises.readFile(out())).equals(card)).toBe(true);
  });

  it("is not tried with a card of another size, one that is mostly different, or none", async () => {
    expect(await buildCardFromLocal(local(), out(), blocks, { fetch: fetchFn })).toBeNull();
    await fs.promises.writeFile(local(), card.subarray(0, 4096));
    expect(await buildCardFromLocal(local(), out(), blocks, { fetch: fetchFn })).toBeNull();
    await played(Array.from({ length: 30 }, (_, i) => i));
    const said: string[] = [];
    expect(await buildCardFromLocal(local(), out(), blocks, { fetch: fetchFn, log: (m) => said.push(m) })).toBeNull();
    expect(said[0]).toMatch(/differs from the unchanged one in 30 of 41 blocks/);
    expect(requests).toEqual([]);
    expect(fs.existsSync(out())).toBe(false);
  });

  it("gives up when the download is no longer the listed card", async () => {
    await played([3]);
    const other = Buffer.from(card);
    other.fill(1, 3 * BLOCK, 4 * BLOCK);
    await fs.promises.writeFile(path.join(dir, "release.raw"), other);
    const said: string[] = [];
    expect(await buildCardFromLocal(local(), out(), blocks, { fetch: fetchFn, log: (m) => said.push(m) })).toBeNull();
    expect(said[0]).toMatch(/is not the card it was/);
    expect(fs.existsSync(out())).toBe(false);
  });

  it("stops when cancelled", async () => {
    await played([3]);
    const abort = new AbortController();
    abort.abort();
    await expect(
      buildCardFromLocal(local(), out(), blocks, { fetch: fetchFn, signal: abort.signal }),
    ).rejects.toThrow();
    expect(fs.existsSync(out())).toBe(false);
  });

  it("asks for runs of blocks, none longer than one request", () => {
    expect(blockRuns([1, 2, 3, 9, 11, 12], BLOCK)).toEqual([
      { first: 1, count: 3 },
      { first: 9, count: 1 },
      { first: 11, count: 2 },
    ]);
    // 8 MB at most at once: 32 blocks of 256 KiB.
    const long = blockRuns(
      Array.from({ length: 70 }, (_, i) => i),
      256 * 1024,
    );
    expect(long.map((run) => run.count)).toEqual([32, 32, 6]);
  });

  it("is how the set-up gets the card when the player has one: no whole download", async () => {
    await played([5, 6]);
    const files = new BrawlbackFiles(path.join(dir, "brawlback"), "Dolphin.exe");
    const said: string[] = [];
    const jobs = new Set<string>();
    await ensureCard(files, local(), {
      fetch: fetchFn,
      card: { bytes: blocks.bytes, sha256: blocks.sha256 },
      blocks,
      // Nothing else to fall back to here: a whole download would fail the test.
      pplusZipUrl: pathToFileURL(path.join(dir, "no-such.zip")).toString(),
      latestCardUrl: pathToFileURL(path.join(dir, "no-such.raw")).toString(),
      onProgress: (phase) => jobs.add(phase),
      log: (m) => said.push(m),
    });
    expect((await fs.promises.readFile(files.card)).equals(card)).toBe(true);
    expect(requests).toEqual(["bytes=5120-7167"]);
    expect(said).toEqual(["Brawlback's SD card was built from the one here: 0 MB fetched"]);
    expect([...jobs].sort()).toEqual(["copy", "download", "verify"]);
    expect((await files.readState()).card?.sha256).toBe(blocks.sha256);
  });

  it("falls back to the whole download when the card here can't be built from", async () => {
    await played(Array.from({ length: 35 }, (_, i) => i));
    const files = new BrawlbackFiles(path.join(dir, "brawlback"), "Dolphin.exe");
    await ensureCard(files, local(), {
      fetch: fetchFn,
      card: { bytes: blocks.bytes, sha256: blocks.sha256 },
      blocks,
      pplusZipUrl: pathToFileURL(path.join(dir, "no-such.zip")).toString(),
      latestCardUrl: blocks.url,
    });
    expect((await fs.promises.readFile(files.card)).equals(card)).toBe(true);
  });

  it("has the block list of the card Brawlback requires", () => {
    expect(PPLUS_CARD_BLOCKS.sha256).toBe(BRAWLBACK_PPLUS_CARD.sha256);
    expect(PPLUS_CARD_BLOCKS.bytes).toBe(BRAWLBACK_PPLUS_CARD.bytes);
    expect(PPLUS_CARD_BLOCKS.hashes.length).toBe(
      Math.ceil(PPLUS_CARD_BLOCKS.bytes / PPLUS_CARD_BLOCKS.blockBytes) * PPLUS_CARD_BLOCKS.hashBytes,
    );
    expect(PPLUS_CARD_BLOCKS.url).toMatch(/^https:\/\/github\.com\/Project-Plus-Development-Team\/PPlusReleases\//);
  });
});
