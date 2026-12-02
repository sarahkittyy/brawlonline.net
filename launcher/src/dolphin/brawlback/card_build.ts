// Brawlback's SD card built on this computer instead of downloaded whole (Sarah's board,
// 2026-12-01, watching "SD card · Downloading 1.2 GB / 1.8 GB": "why am i downloading an sd card?
// can't i build it locally?").
//
// Brawlback wants Project+'s sd.raw byte for byte. The player has that card already, as the
// launcher's own Project+ card, but the launcher and the game have written to theirs since: a card
// that was played on differs from the unchanged one in about 80 MB of its 2 GB (the file tables,
// and the files that were added or replaced). So the unchanged card is the player's own with those
// places put back: the player's card is copied block by block, each block checked against a list
// of the unchanged card's block hashes (pplus_card_blocks.ts, 64 KB), and only the blocks that
// differ are fetched, out of the plain sd.raw of Project+'s own release, which GitHub serves in
// parts. The result is checked whole (its SHA-256) by the caller, as every card is.

import { createHash } from "crypto";
import fs from "fs";

type Fetch = typeof fetch;

/** The unchanged card as blocks: the first `hashBytes` of each block's SHA-256, one after another. */
export type CardBlocks = {
  /** The whole card's SHA-256 and size: which card this list is of. */
  sha256: string;
  bytes: number;
  blockBytes: number;
  hashBytes: number;
  /** The card as a plain file that answers byte ranges. */
  url: string;
  hashes: Buffer;
};

export type CardBuildProgress = (phase: "copy" | "download", current: number, total: number) => void;

/** A card that differs in more than this share is not built from: the whole download is as quick. */
const MAX_DIFFERENT = 0.5;
/** One request asks for at most this much, so a broken one costs little. */
const MAX_REQUEST_BYTES = 8 * 1024 * 1024;
const REQUESTS_AT_ONCE = 4;
const TRIES = 3;

const blockHash = (blocks: CardBlocks, data: Uint8Array) =>
  createHash("sha256").update(data).digest().subarray(0, blocks.hashBytes);

const isBlock = (blocks: CardBlocks, index: number, data: Uint8Array) =>
  blockHash(blocks, data).equals(blocks.hashes.subarray(index * blocks.hashBytes, (index + 1) * blocks.hashBytes));

/** Runs of blocks next to each other, none longer than one request. */
export function blockRuns(indexes: number[], blockBytes: number): { first: number; count: number }[] {
  const most = Math.max(1, Math.floor(MAX_REQUEST_BYTES / blockBytes));
  const runs: { first: number; count: number }[] = [];
  for (const index of indexes) {
    const last = runs[runs.length - 1];
    if (last && last.first + last.count === index && last.count < most) {
      last.count++;
    } else {
      runs.push({ first: index, count: 1 });
    }
  }
  return runs;
}

/**
 * Writes the unchanged card to `out` from `local` (the player's own card of the same size) and the
 * blocks of `blocks.url` that `local` has differently. Returns how many bytes were fetched, or null
 * when the card can't be built this way (no such local card, one that is mostly different, or a
 * download that is not the listed card): `out` is deleted then, and the caller downloads the card.
 * Throws what `signal` throws when cancelled.
 */
export async function buildCardFromLocal(
  local: string,
  out: string,
  blocks: CardBlocks,
  opts: { fetch?: Fetch; signal?: AbortSignal; onProgress?: CardBuildProgress; log?: (message: string) => void } = {},
): Promise<number | null> {
  const fetchFn = opts.fetch ?? fetch;
  const { bytes, blockBytes } = blocks;
  const count = Math.ceil(bytes / blockBytes);
  const stat = await fs.promises.stat(local).catch(() => null);
  if (!stat?.isFile() || stat.size !== bytes || blocks.hashes.length !== count * blocks.hashBytes) {
    return null;
  }
  const blockSize = (index: number) => Math.min(blockBytes, bytes - index * blockBytes);
  let built = false;
  const source = await fs.promises.open(local, "r");
  const target = await fs.promises.open(out, "w");
  try {
    // 1. The player's card, block by block: copied, and each block compared with the unchanged one.
    const different: number[] = [];
    const buffer = Buffer.alloc(blockBytes);
    for (let index = 0; index < count; index++) {
      opts.signal?.throwIfAborted();
      const size = blockSize(index);
      const { bytesRead } = await source.read(buffer, 0, size, index * blockBytes);
      const block = buffer.subarray(0, size);
      if (bytesRead !== size || !isBlock(blocks, index, block)) {
        different.push(index);
      }
      await target.write(block, 0, size, index * blockBytes);
      if (index % 16 === 0 || index === count - 1) {
        opts.onProgress?.("copy", Math.min(bytes, (index + 1) * blockBytes), bytes);
      }
    }
    if (different.length > count * MAX_DIFFERENT) {
      opts.log?.(
        `The card here differs from the unchanged one in ${different.length} of ${count} blocks: not built from`,
      );
      return null;
    }

    // 2. The blocks that differ, from the unchanged card's own download.
    const total = different.reduce((sum, index) => sum + blockSize(index), 0);
    let fetched = 0;
    opts.onProgress?.("download", 0, total);
    const runs = blockRuns(different, blockBytes);
    let wrong = false;
    const fetchRun = async (run: { first: number; count: number }) => {
      const start = run.first * blockBytes;
      const end = Math.min(bytes, (run.first + run.count) * blockBytes) - 1;
      for (let tries = 1; ; tries++) {
        opts.signal?.throwIfAborted();
        try {
          const response = await fetchFn(blocks.url, {
            headers: { Range: `bytes=${start}-${end}` },
            signal: opts.signal,
          });
          if (response.status !== 206) {
            await response.body?.cancel().catch(() => undefined);
            throw new Error(`HTTP ${response.status}`);
          }
          const data = Buffer.from(await response.arrayBuffer());
          if (data.length !== end - start + 1) {
            throw new Error(`${data.length} bytes for ${end - start + 1}`);
          }
          for (let i = 0; i < run.count; i++) {
            const index = run.first + i;
            const block = data.subarray(i * blockBytes, i * blockBytes + blockSize(index));
            if (!isBlock(blocks, index, block)) {
              // Not the listed card (Project+ replaced the file): nothing a second try changes.
              wrong = true;
              return;
            }
          }
          await target.write(data, 0, data.length, start);
          fetched += data.length;
          opts.onProgress?.("download", fetched, total);
          return;
        } catch (err) {
          opts.signal?.throwIfAborted();
          if (tries >= TRIES) {
            throw err;
          }
          await new Promise((resolve) => setTimeout(resolve, 500 * tries));
        }
      }
    };
    let next = 0;
    const worker = async () => {
      while (next < runs.length && !wrong) {
        await fetchRun(runs[next++]);
      }
    };
    await Promise.all(Array.from({ length: Math.min(REQUESTS_AT_ONCE, runs.length) }, worker));
    if (wrong) {
      opts.log?.(`${blocks.url} is not the card it was when its blocks were listed: not built from`);
      return null;
    }
    built = true;
    return total;
  } finally {
    await source.close().catch(() => undefined);
    await target.close().catch(() => undefined);
    if (!built) {
      await fs.promises.rm(out, { force: true }).catch(() => undefined);
    }
  }
}
