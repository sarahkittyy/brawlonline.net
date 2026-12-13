// A built-in game's SD card, made from the store's pack (docs/design/play-anything.md section 6.2;
// tools/games/games.py writes the format).
//
// The card is cut into 64 KiB chunks. The index names each chunk by a hash and says where its bytes are in the
// pack (each chunk deflated on its own; an all-zero chunk has none; the same bytes twice are in the pack once).
// Making the card is one rule, whatever is there before: hash the chunks of the file the launcher has, fetch the
// ones that differ by Range requests, check each against its hash, write it in place. So a first install, an update
// and a download that was stopped halfway are the same code, and an update costs what changed.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { createHash } from "crypto";
import { type FileHandle, open } from "fs/promises";
import path from "path";
import zlib from "zlib";

export const CHUNK_BYTES = 64 * 1024;
const INDEX_MAGIC = "BOGI";
const INDEX_VERSION = 1;
const HEAD_BYTES = 24;
const RECORD_BYTES = 28;
const HASH_BYTES = 16;
/** In a record's length: the chunk is in the pack as it is, not deflated. */
const STORED = 0x8000_0000;
/** Chunks next to each other in the pack are fetched in one request, up to this much. */
const MAX_RUN_BYTES = 4 * 1024 * 1024;
/** Two wanted chunks this close in the pack are one request (the bytes between are thrown away). */
const MAX_GAP_BYTES = 16 * 1024;
const PARALLEL = 4;

export type PackIndex = {
  cardBytes: number;
  chunks: number;
  /** Every chunk's hash, one after another (16 bytes each). */
  hashes: Buffer;
  /** Every chunk's packed length (0: an all-zero chunk) with STORED. */
  lengths: Uint32Array;
  /** Every chunk's offset in the pack. */
  offsets: Float64Array;
};

/** `first`..`last` (inclusive) of the file at `url`. */
export type RangeFetch = (url: string, first: number, last: number, signal?: AbortSignal) => Promise<Buffer>;

export type PackProgress = { phase: "check" | "download"; done: number; total: number };

export class PackError extends Error {}

export function chunkHash(data: Uint8Array): Buffer {
  return createHash("sha256").update(data).digest().subarray(0, HASH_BYTES);
}

/** The index file's contents (zlib), read into arrays. Throws on anything it does not know. */
export function parseIndex(file: Uint8Array): PackIndex {
  let data: Buffer;
  try {
    data = zlib.inflateSync(file);
  } catch {
    throw new PackError("The game's file list is damaged.");
  }
  if (data.length < HEAD_BYTES || data.toString("latin1", 0, 4) !== INDEX_MAGIC) {
    throw new PackError("The game's file list is not one this launcher reads.");
  }
  const version = data.readUInt32LE(4);
  const chunkBytes = data.readUInt32LE(8);
  const cardBytes = Number(data.readBigUInt64LE(12));
  const chunks = data.readUInt32LE(20);
  if (version !== INDEX_VERSION || chunkBytes !== CHUNK_BYTES) {
    throw new PackError("The game's file list is newer than this launcher. Update the launcher.");
  }
  if (chunks !== Math.ceil(cardBytes / CHUNK_BYTES) || data.length !== HEAD_BYTES + chunks * RECORD_BYTES) {
    throw new PackError("The game's file list is damaged.");
  }
  const hashes = Buffer.alloc(chunks * HASH_BYTES);
  const lengths = new Uint32Array(chunks);
  const offsets = new Float64Array(chunks);
  for (let i = 0; i < chunks; i++) {
    const at = HEAD_BYTES + i * RECORD_BYTES;
    data.copy(hashes, i * HASH_BYTES, at, at + HASH_BYTES);
    lengths[i] = data.readUInt32LE(at + HASH_BYTES);
    offsets[i] = Number(data.readBigUInt64LE(at + HASH_BYTES + 4));
  }
  return { cardBytes, chunks, hashes, lengths, offsets };
}

const chunkSize = (index: PackIndex, i: number) => Math.min(CHUNK_BYTES, index.cardBytes - i * CHUNK_BYTES);
const hashAt = (index: PackIndex, i: number) => index.hashes.subarray(i * HASH_BYTES, (i + 1) * HASH_BYTES);

/**
 * The index of the card itself as the "pack": each chunk where it is on the card, as it is (not deflated). With it,
 * `assembleCard` makes the card from a plain copy of it on a web host (a makers' card file, `CatalogSource` kind
 * `card`) the way it does from our pack: the chunks the file here lacks only, each checked against its hash.
 */
export function plainCardIndex(index: PackIndex): PackIndex {
  const lengths = new Uint32Array(index.chunks);
  const offsets = new Float64Array(index.chunks);
  for (let i = 0; i < index.chunks; i++) {
    // An all-zero chunk is written here, not fetched.
    lengths[i] = index.lengths[i] === 0 ? 0 : (chunkSize(index, i) | STORED) >>> 0;
    offsets[i] = i * CHUNK_BYTES;
  }
  return { ...index, lengths, offsets };
}

/** One request: a stretch of the pack, and the chunks cut from it (each with the card's chunks it fills). */
type Run = {
  first: number;
  last: number;
  pieces: { offset: number; length: number; stored: boolean; targets: number[] }[];
};

/** The requests that fetch `wanted` (card chunk numbers): one per stretch of the pack, in pack order. */
export function planRuns(index: PackIndex, wanted: number[]): Run[] {
  const byOffset = new Map<number, Run["pieces"][number]>();
  for (const i of wanted) {
    const length = index.lengths[i] & ~STORED;
    const piece = byOffset.get(index.offsets[i]);
    if (piece) {
      piece.targets.push(i);
    } else {
      byOffset.set(index.offsets[i], {
        offset: index.offsets[i],
        length,
        stored: (index.lengths[i] & STORED) !== 0,
        targets: [i],
      });
    }
  }
  const pieces = [...byOffset.values()].sort((a, b) => a.offset - b.offset);
  const runs: Run[] = [];
  for (const piece of pieces) {
    const run = runs[runs.length - 1];
    const end = piece.offset + piece.length - 1;
    if (run && piece.offset - run.last - 1 <= MAX_GAP_BYTES && end - run.first + 1 <= MAX_RUN_BYTES) {
      run.last = end;
      run.pieces.push(piece);
    } else {
      runs.push({ first: piece.offset, last: end, pieces: [piece] });
    }
  }
  return runs;
}

/** Bytes `first`..`last` of the pack, which is its parts one after another. */
async function fetchPack(
  parts: readonly { url: string; bytes: number }[],
  first: number,
  last: number,
  fetchRange: RangeFetch,
  signal?: AbortSignal,
): Promise<Buffer> {
  const out: Buffer[] = [];
  let start = 0;
  for (const part of parts) {
    const end = start + part.bytes - 1;
    if (first <= end && last >= start) {
      out.push(await fetchRange(part.url, Math.max(first, start) - start, Math.min(last, end) - start, signal));
    }
    start += part.bytes;
  }
  const data = out.length === 1 ? out[0] : Buffer.concat(out);
  if (data.length !== last - first + 1) {
    throw new PackError("The download server sent less than was asked for.");
  }
  return data;
}

/**
 * Makes `file` the card the index describes. What the file already holds right is kept (an older release, a
 * download that stopped); the rest is fetched from the pack. Resolves with what it cost.
 */
export async function assembleCard(options: {
  file: string;
  index: PackIndex;
  parts: readonly { url: string; bytes: number }[];
  fetchRange: RangeFetch;
  signal?: AbortSignal;
  onProgress?: (progress: PackProgress) => void;
  /**
   * Other cards on this computer (the player's own copy of the game): a chunk one of them has right at the same
   * place is copied from it, not fetched. One that can't be read is passed over.
   */
  local?: readonly string[];
}): Promise<{ fetchedBytes: number; keptChunks: number; writtenChunks: number; copiedChunks: number }> {
  const { file, index, parts, fetchRange, signal, onProgress } = options;
  const local = (options.local ?? []).filter((c) => path.resolve(c) !== path.resolve(file));
  const packBytes = parts.reduce((n, p) => n + p.bytes, 0);
  const handle = await open(file, "a+").then(async (created) => {
    await created.close();
    return open(file, "r+");
  });
  try {
    const before = (await handle.stat()).size;
    if (before !== index.cardBytes) {
      await handle.truncate(index.cardBytes);
    }
    // What the file holds now, chunk by chunk. With other cards to copy from, each counts once more in the check.
    const checkTotal = index.cardBytes * (1 + local.length);
    let wanted: number[] = [];
    const zeros: number[] = [];
    let kept = 0;
    const buffer = Buffer.alloc(64 * CHUNK_BYTES);
    for (let i = 0; i < index.chunks; i += 64) {
      signal?.throwIfAborted();
      const count = Math.min(64, index.chunks - i);
      const want = Math.min(buffer.length, index.cardBytes - i * CHUNK_BYTES);
      // Past the file's old end there is nothing to read: those chunks are zeros (the truncate made them).
      const { bytesRead } = await handle.read(buffer, 0, want, i * CHUNK_BYTES);
      if (bytesRead < want) {
        buffer.fill(0, bytesRead, want);
      }
      for (let k = 0; k < count; k++) {
        const size = chunkSize(index, i + k);
        const have = chunkHash(buffer.subarray(k * CHUNK_BYTES, k * CHUNK_BYTES + size));
        if (have.equals(hashAt(index, i + k))) {
          kept++;
        } else if (index.lengths[i + k] === 0) {
          zeros.push(i + k);
        } else {
          wanted.push(i + k);
        }
      }
      onProgress?.({
        phase: "check",
        done: Math.min(index.cardBytes, (i + count) * CHUNK_BYTES),
        total: checkTotal,
      });
    }
    for (const i of zeros) {
      await handle.write(Buffer.alloc(chunkSize(index, i)), 0, chunkSize(index, i), i * CHUNK_BYTES);
    }
    let copied = 0;
    for (const [n, card] of local.entries()) {
      if (wanted.length === 0) {
        break;
      }
      const result = await copyChunks(card, handle, index, wanted, signal, (fraction) =>
        onProgress?.({
          phase: "check",
          done: Math.round(index.cardBytes * (1 + n + fraction)),
          total: checkTotal,
        }),
      );
      copied += result.copied;
      wanted = result.left;
    }
    const runs = planRuns(index, wanted);
    const total = runs.reduce((n, r) => n + (r.last - r.first + 1), 0);
    let done = 0;
    let next = 0;
    onProgress?.({ phase: "download", done, total });
    const worker = async () => {
      while (next < runs.length) {
        const run = runs[next++];
        signal?.throwIfAborted();
        if (run.last >= packBytes) {
          throw new PackError("The game's file list does not match its files on the download server.");
        }
        const data = await fetchPack(parts, run.first, run.last, fetchRange, signal);
        for (const piece of run.pieces) {
          const packed = data.subarray(piece.offset - run.first, piece.offset - run.first + piece.length);
          let chunk: Buffer;
          try {
            chunk = piece.stored ? packed : zlib.inflateRawSync(packed);
          } catch {
            throw new PackError("A part of the download is damaged.");
          }
          for (const target of piece.targets) {
            if (chunk.length !== chunkSize(index, target) || !chunkHash(chunk).equals(hashAt(index, target))) {
              throw new PackError("A part of the download is not what it should be.");
            }
            await handle.write(chunk, 0, chunk.length, target * CHUNK_BYTES);
          }
        }
        done += run.last - run.first + 1;
        onProgress?.({ phase: "download", done, total });
      }
    };
    await Promise.all(Array.from({ length: Math.min(PARALLEL, runs.length) }, worker));
    await handle.sync();
    return {
      fetchedBytes: total,
      keptChunks: kept,
      writtenChunks: wanted.length + zeros.length + copied,
      copiedChunks: copied,
    };
  } finally {
    await handle.close();
  }
}

/**
 * The `wanted` chunks `card` has right at the same place, written into `target`: read a run of neighbours at a time.
 * Resolves with how many it copied and the chunks still wanted. A card that can't be opened or read (gone, or open
 * in a program that does not share it) copies none.
 */
async function copyChunks(
  card: string,
  target: FileHandle,
  index: PackIndex,
  wanted: readonly number[],
  signal: AbortSignal | undefined,
  onFraction: (fraction: number) => void,
): Promise<{ copied: number; left: number[] }> {
  let source: FileHandle;
  try {
    source = await open(card, "r");
  } catch {
    return { copied: 0, left: [...wanted] };
  }
  const left: number[] = [];
  let copied = 0;
  const buffer = Buffer.alloc(64 * CHUNK_BYTES);
  try {
    for (let w = 0; w < wanted.length; ) {
      signal?.throwIfAborted();
      // Neighbouring chunks, up to 64, in one read.
      let end = w + 1;
      while (end < wanted.length && end - w < 64 && wanted[end] === wanted[end - 1] + 1) {
        end++;
      }
      const first = wanted[w];
      const last = wanted[end - 1];
      const want = (last - first) * CHUNK_BYTES + chunkSize(index, last);
      let bytesRead = 0;
      try {
        ({ bytesRead } = await source.read(buffer, 0, want, first * CHUNK_BYTES));
      } catch {
        left.push(...wanted.slice(w));
        break;
      }
      for (let k = w; k < end; k++) {
        const at = (wanted[k] - first) * CHUNK_BYTES;
        const size = chunkSize(index, wanted[k]);
        const chunk = buffer.subarray(at, at + size);
        if (at + size <= bytesRead && chunkHash(chunk).equals(hashAt(index, wanted[k]))) {
          await target.write(chunk, 0, size, wanted[k] * CHUNK_BYTES);
          copied++;
        } else {
          left.push(wanted[k]);
        }
      }
      w = end;
      onFraction(w / wanted.length);
    }
  } finally {
    await source.close();
  }
  return { copied, left };
}

/**
 * A request that gets no byte for this long is dropped and asked again on a new connection. A connection that died
 * under a request (the player's internet gone for a moment) sends nothing and says nothing: Node's fetch waits 300 s
 * for it, and the download sat at 0% all that time with its four requests on dead connections (bug #545).
 */
export const STALL_MS = 20_000;

/** The response's body, `onBytes` called at each piece that arrives. */
async function readBody(response: Response, onBytes: () => void): Promise<Buffer> {
  if (!response.body) {
    return Buffer.alloc(0);
  }
  const reader = response.body.getReader();
  const pieces: Uint8Array[] = [];
  for (;;) {
    const { done, value } = await reader.read();
    if (done) {
      break;
    }
    pieces.push(value);
    onBytes();
  }
  return Buffer.concat(pieces);
}

/** A RangeFetch over HTTP: a 206 with exactly the bytes asked for (a 200 only when that is the whole file). */
export function httpRangeFetch(fetchFn: typeof fetch = fetch, userAgent?: string, stallMs = STALL_MS): RangeFetch {
  return async (url, first, last, signal) => {
    let lastError: unknown = null;
    // A request that fails is asked again, more slowly each time: a card is thousands of requests, and one lost
    // connection must not cost the download (it would go on from where it was, but the player would have to ask).
    for (let attempt = 0; attempt < 8; attempt++) {
      signal?.throwIfAborted();
      const request = new AbortController();
      const cancel = () => request.abort(signal?.reason);
      signal?.addEventListener("abort", cancel, { once: true });
      const stalled = new PackError(`The download server sent nothing for ${Math.round(stallMs / 1000)} s.`);
      let timer: ReturnType<typeof setTimeout> | undefined;
      const wait = () => {
        clearTimeout(timer);
        timer = setTimeout(() => request.abort(stalled), stallMs);
      };
      try {
        wait();
        const response = await fetchFn(url, {
          headers: { Range: `bytes=${first}-${last}`, ...(userAgent ? { "User-Agent": userAgent } : {}) },
          signal: request.signal,
        });
        if (response.status !== 206 && response.status !== 200) {
          await response.body?.cancel().catch(() => undefined);
          throw new PackError(`The download server answered ${response.status}.`);
        }
        const data = await readBody(response, wait);
        if (response.status === 200 && (first !== 0 || data.length !== last + 1)) {
          throw new PackError("The download server does not answer partial requests.");
        }
        if (data.length !== last - first + 1) {
          throw new PackError("The download server sent less than was asked for.");
        }
        return data;
      } catch (err) {
        if (signal?.aborted) {
          throw err;
        }
        lastError = request.signal.aborted ? stalled : err;
      } finally {
        clearTimeout(timer);
        signal?.removeEventListener("abort", cancel);
      }
      await new Promise((resolve) => setTimeout(resolve, Math.min(15_000, 500 * 2 ** attempt)));
    }
    throw lastError instanceof Error ? lastError : new PackError(String(lastError));
  };
}
