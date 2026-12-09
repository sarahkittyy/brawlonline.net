// A built-in game's SD card as the files on it (tools/games/games.py writes the format, `card.files`).
//
// card.index (pack.ts) cuts the card into 64 KiB chunks from its first byte, and two releases of a mod share none
// of them: a card made again starts its files elsewhere. card.files cuts each file of the card into 1 MiB pieces
// from the file's own first byte, wherever the file is; what no file holds (the FAT, folders, free space) is cut
// along the card's 64 KiB boundaries. A piece is named by the hash of its bytes and has its places on the card (runs
// of bytes; a file in clusters here and there is several runs). The places of all pieces cover the card once.
//
// Making a card is one rule, whatever is on the disk: the pieces the file being made already holds right are kept,
// the ones another card here has (the release before, wherever its files are on it) are copied, and the rest are
// fetched (from our store's packs, or from the makers' plain card file), each checked against its hash. Between
// Raturdays 1.1.1 and 1.2.0 BETA an update fetches 1.38 GB instead of the whole 3.99.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { FatImage } from "@brawl_assets/fat32";
import { open } from "fs/promises";
import zlib from "zlib";

import type { RangeFetch } from "./pack";
import { chunkHash, PackError } from "./pack";

const MAGIC = "BOGF";
const VERSION = 1;
const HEAD_BYTES = 32;
const PIECE_BYTES = 40;
const RUN_BYTES = 12;
const HASH_BYTES = 16;
const NO_PACK = 0xffff;
const STORED = 1;
/** The pieces of files are this long (the last of a file shorter). */
export const FILE_PIECE = 1024 * 1024;
/** A card's places are at most this many runs: a card of 64 GiB in 2 KiB clusters, every one apart, is 32 Mi. */
const MAX_RUNS = 40_000_000;
const MAX_LIST_BYTES = 1024 * 1024 * 1024;
const MAX_CARD_BYTES = 64 * 1024 ** 3;
/** Pieces next to each other in a pack (or runs in a plain card) are fetched in one request, up to this much. */
const MAX_REQUEST_BYTES = 4 * 1024 * 1024;
/** Two wanted stretches this close are one request (the bytes between are thrown away). */
const MAX_GAP_BYTES = 16 * 1024;
const PARALLEL = 4;

/** Bytes on the card: `[offset, length]`. */
export type Run = [number, number];

export type Piece = {
  hash: Buffer;
  bytes: number;
  /** Its pack in the catalog's `packs`, or -1: an all-zero piece, in none. */
  pack: number;
  stored: boolean;
  packedLength: number;
  packOffset: number;
  /** Where the card has it; each place's runs hold `bytes` bytes. */
  places: Run[][];
};

export type CardFiles = { cardBytes: number; packs: number; pieces: Piece[] };

export type FilesProgress = { phase: "check" | "download"; done: number; total: number };

const hex = (b: Buffer) => b.toString("hex");

/** A card.files' contents (zlib), checked: every piece in bounds, its places covering the card exactly once. */
export function parseCardFiles(file: Uint8Array): CardFiles {
  let data: Buffer;
  try {
    data = zlib.inflateSync(file, { maxOutputLength: MAX_LIST_BYTES });
  } catch {
    throw new PackError("The game's file list is damaged.");
  }
  if (data.length < HEAD_BYTES || data.toString("latin1", 0, 4) !== MAGIC) {
    throw new PackError("The game's file list is not one this launcher reads.");
  }
  if (data.readUInt32LE(4) !== VERSION) {
    throw new PackError("The game's file list is newer than this launcher. Update the launcher.");
  }
  const damaged = () => new PackError("The game's file list is damaged.");
  const cardBytes = Number(data.readBigUInt64LE(8));
  const packs = data.readUInt32LE(16);
  const count = data.readUInt32LE(20);
  const maxPiece = Math.max(data.readUInt32LE(24), data.readUInt32LE(28));
  if (cardBytes <= 0 || cardBytes > MAX_CARD_BYTES || packs > NO_PACK || maxPiece > 64 * 1024 * 1024) {
    throw damaged();
  }
  const pieces: Piece[] = [];
  const starts: number[] = [];
  const lengths: number[] = [];
  let at = HEAD_BYTES;
  for (let i = 0; i < count; i++) {
    if (at + PIECE_BYTES > data.length) {
      throw damaged();
    }
    const hash = Buffer.from(data.subarray(at, at + HASH_BYTES));
    const bytes = data.readUInt32LE(at + 16);
    const pack = data.readUInt16LE(at + 20);
    const flags = data.readUInt16LE(at + 22);
    const packedLength = data.readUInt32LE(at + 24);
    const packOffset = Number(data.readBigUInt64LE(at + 28));
    const placeCount = data.readUInt32LE(at + 36);
    at += PIECE_BYTES;
    if (bytes === 0 || bytes > maxPiece || (pack !== NO_PACK && (pack >= packs || packedLength === 0))) {
      throw damaged();
    }
    if (pack === NO_PACK && packedLength !== 0) {
      throw damaged();
    }
    const places: Run[][] = [];
    for (let p = 0; p < placeCount; p++) {
      if (at + 4 > data.length) {
        throw damaged();
      }
      const n = data.readUInt32LE(at);
      at += 4;
      if (n === 0 || at + n * RUN_BYTES > data.length || starts.length + n > MAX_RUNS) {
        throw damaged();
      }
      const runs: Run[] = [];
      let sum = 0;
      for (let r = 0; r < n; r++) {
        const offset = Number(data.readBigUInt64LE(at));
        const length = data.readUInt32LE(at + 8);
        at += RUN_BYTES;
        if (length === 0 || offset + length > cardBytes) {
          throw damaged();
        }
        runs.push([offset, length]);
        starts.push(offset);
        lengths.push(length);
        sum += length;
      }
      if (sum !== bytes) {
        throw damaged();
      }
      places.push(runs);
    }
    if (places.length === 0) {
      throw damaged();
    }
    pieces.push({
      hash,
      bytes,
      pack: pack === NO_PACK ? -1 : pack,
      stored: (flags & STORED) !== 0,
      packedLength,
      packOffset,
      places,
    });
  }
  if (at !== data.length) {
    throw damaged();
  }
  // The places cover the card, each byte once.
  const order = Array.from(starts.keys()).sort((a, b) => starts[a] - starts[b]);
  let end = 0;
  for (const i of order) {
    if (starts[i] !== end) {
      throw damaged();
    }
    end += lengths[i];
  }
  if (end !== cardBytes) {
    throw damaged();
  }
  return { cardBytes, packs, pieces };
}

/** A FAT image's files cut into pieces as card.files cuts them: each piece's runs. */
export function filePieceRuns(files: { size: number; runs: Run[] }[]): Run[][] {
  const out: Run[][] = [];
  for (const f of files) {
    let piece: Run[] = [];
    let room = FILE_PIECE;
    for (const [start, length] of f.runs) {
      let offset = start;
      let left = length;
      while (left > 0) {
        const take = Math.min(room, left);
        const last = piece[piece.length - 1];
        if (last && last[0] + last[1] === offset) {
          last[1] += take;
        } else {
          piece.push([offset, take]);
        }
        offset += take;
        left -= take;
        room -= take;
        if (room === 0) {
          out.push(piece);
          piece = [];
          room = FILE_PIECE;
        }
      }
    }
    if (piece.length > 0) {
      out.push(piece);
    }
  }
  return out;
}

type Handle = Awaited<ReturnType<typeof open>>;

async function readRuns(handle: Handle, runs: Run[], total: number): Promise<Buffer> {
  const out = Buffer.alloc(total);
  let at = 0;
  for (const [offset, length] of runs) {
    let done = 0;
    while (done < length) {
      const { bytesRead } = await handle.read(out, at + done, length - done, offset + done);
      if (bytesRead === 0) {
        // Past the file's end: zeros (a card being made that was not as long yet).
        break;
      }
      done += bytesRead;
    }
    at += length;
  }
  return out;
}

async function writeRuns(handle: Handle, runs: Run[], data: Buffer): Promise<void> {
  let at = 0;
  for (const [offset, length] of runs) {
    await handle.write(data, at, length, offset);
    at += length;
  }
}

/**
 * The file pieces of a card on this computer (an older release, the player's own copy): hash -> where they are on
 * it. Reads the whole card; one that is no FAT image has none.
 */
export async function localPieces(
  card: string,
  options: { signal?: AbortSignal; onRead?: (bytes: number) => void } = {},
): Promise<Map<string, Run[]>> {
  const found = new Map<string, Run[]>();
  let fat: FatImage;
  try {
    fat = await FatImage.open(card);
  } catch {
    return found;
  }
  let pieces: Run[][];
  try {
    pieces = filePieceRuns(await fat.files());
  } catch {
    return found;
  } finally {
    await fat.close();
  }
  // In card order, so the card is read front to back.
  pieces.sort((a, b) => a[0][0] - b[0][0]);
  const handle = await open(card, "r");
  try {
    for (const runs of pieces) {
      options.signal?.throwIfAborted();
      const bytes = runs.reduce((n, r) => n + r[1], 0);
      const data = await readRuns(handle, runs, bytes);
      const key = hex(chunkHash(data));
      if (!found.has(key)) {
        found.set(key, runs);
      }
      options.onRead?.(bytes);
    }
  } finally {
    await handle.close();
  }
  return found;
}

/** Where a piece's bytes are to be fetched from: stretches of one file on a web host, packed or as they are. */
type Want = { piece: number; url: string; segments: { offset: number; length: number }[]; packed: boolean };

/** One request: a stretch of a file, and the pieces' segments cut from it. */
type Request = {
  url: string;
  first: number;
  last: number;
  cuts: { want: Want; segment: number; offset: number; length: number }[];
};

function planRequests(wants: Want[]): Request[] {
  const segments: { want: Want; segment: number; offset: number; length: number }[] = [];
  for (const want of wants) {
    want.segments.forEach((s, i) => segments.push({ want, segment: i, offset: s.offset, length: s.length }));
  }
  segments.sort((a, b) => (a.want.url === b.want.url ? a.offset - b.offset : a.want.url < b.want.url ? -1 : 1));
  const requests: Request[] = [];
  for (const s of segments) {
    const r = requests[requests.length - 1];
    const end = s.offset + s.length - 1;
    if (
      r &&
      r.url === s.want.url &&
      s.offset - r.last - 1 <= MAX_GAP_BYTES &&
      s.offset >= r.first &&
      Math.max(end, r.last) - r.first + 1 <= MAX_REQUEST_BYTES
    ) {
      r.last = Math.max(r.last, end);
      r.cuts.push(s);
    } else {
      requests.push({ url: s.want.url, first: s.offset, last: end, cuts: [s] });
    }
  }
  return requests;
}

export type AssembleSource =
  /** Our store's packs: the catalog's `packs`, in its order. */
  | { kind: "packs"; packs: readonly { url: string; bytes: number }[] }
  /** The card itself as a plain file on a web host (a makers' card file): each piece where the card has it. */
  | { kind: "plain"; url: string };

/**
 * Makes `file` the card `list` describes. What the file holds right already is kept (a download that stopped), the
 * pieces the cards at `local` have are copied from them, the rest is fetched from `from` (null: nothing is fetched,
 * and a piece missing is an error). Resolves with what it cost.
 */
export async function assembleFromFiles(options: {
  file: string;
  list: CardFiles;
  local: readonly string[];
  from: AssembleSource | null;
  fetchRange: RangeFetch;
  signal?: AbortSignal;
  onProgress?: (progress: FilesProgress) => void;
}): Promise<{
  fetchedBytes: number;
  copiedBytes: number;
  keptBytes: number;
  missing: number;
  /** How long the check (with the copy from the cards here) took, and the download after it. */
  checkMs: number;
  downloadMs: number;
}> {
  const { file, list, local, from, fetchRange, signal, onProgress } = options;
  const started = Date.now();
  const handle = await open(file, "a+").then(async (created) => {
    await created.close();
    return open(file, "r+");
  });
  try {
    const before = (await handle.stat()).size;
    if (before !== list.cardBytes) {
      await handle.truncate(list.cardBytes);
    }
    // Which pieces are right in the file already. A new file is zeros: its all-zero pieces are.
    const need: number[] = [];
    let keptBytes = 0;
    // Each card here counts twice: once read (its pieces hashed), once for what is copied from it. The copy of a
    // release before is most of an update (8 GB of Cobalt X 1.34 into 1.35) and showed no progress: the check sat at
    // 98% (what its files take of the card) for as long as it ran.
    const checkTotal = (before > 0 ? list.cardBytes : 0) + 2 * local.length * list.cardBytes;
    let checked = 0;
    const tell = (phase: FilesProgress["phase"], done: number, total: number) =>
      onProgress?.({ phase, done: Math.min(done, total), total });
    for (let i = 0; i < list.pieces.length; i++) {
      const piece = list.pieces[i];
      if (before === 0) {
        if (piece.pack < 0) {
          keptBytes += piece.bytes * piece.places.length;
        } else {
          need.push(i);
        }
        continue;
      }
      signal?.throwIfAborted();
      let right = true;
      for (const runs of piece.places) {
        const data = await readRuns(handle, runs, piece.bytes);
        checked += piece.bytes;
        if (!chunkHash(data).equals(piece.hash)) {
          right = false;
          break;
        }
      }
      if (right) {
        keptBytes += piece.bytes * piece.places.length;
      } else {
        need.push(i);
      }
      if (i % 256 === 0) {
        tell("check", checked, checkTotal);
      }
    }
    // All-zero pieces are written, not fetched.
    let left: number[] = [];
    for (const i of need) {
      const piece = list.pieces[i];
      if (piece.pack < 0) {
        const zeros = Buffer.alloc(piece.bytes);
        for (const runs of piece.places) {
          await writeRuns(handle, runs, zeros);
        }
      } else {
        left.push(i);
      }
    }
    // The pieces the cards here have.
    let copiedBytes = 0;
    for (const card of local) {
      if (left.length === 0) {
        break;
      }
      const start = checked;
      const have = await localPieces(card, {
        signal,
        onRead: (bytes) => {
          checked += bytes;
          tell("check", checked, checkTotal);
        },
      });
      checked = start + list.cardBytes;
      const copied = start + 2 * list.cardBytes;
      if (have.size === 0) {
        checked = copied;
        continue;
      }
      const source = await open(card, "r").catch(() => null);
      if (!source) {
        checked = copied;
        continue;
      }
      try {
        // What this card gives, for its share of the progress: the bytes written.
        const toCopy = left.reduce((n, i) => {
          const piece = list.pieces[i];
          return have.has(hex(piece.hash)) ? n + piece.bytes * piece.places.length : n;
        }, 0);
        let written = 0;
        const still: number[] = [];
        for (const i of left) {
          const piece = list.pieces[i];
          const runs = have.get(hex(piece.hash));
          if (!runs) {
            still.push(i);
            continue;
          }
          signal?.throwIfAborted();
          const data = await readRuns(source, runs, piece.bytes);
          written += piece.bytes * piece.places.length;
          if (!chunkHash(data).equals(piece.hash)) {
            still.push(i); // (the card changed while it was read)
            continue;
          }
          for (const place of piece.places) {
            await writeRuns(handle, place, data);
          }
          copiedBytes += piece.bytes;
          checked = start + list.cardBytes + Math.floor((list.cardBytes * written) / toCopy);
          tell("check", checked, checkTotal);
        }
        left = still;
      } finally {
        await source.close();
      }
      checked = copied;
    }
    tell("check", checkTotal, checkTotal);
    const checkMs = Date.now() - started;
    // The rest, fetched.
    if (left.length > 0 && !from) {
      return { fetchedBytes: 0, copiedBytes, keptBytes, missing: left.length, checkMs, downloadMs: 0 };
    }
    const wants: Want[] = left.map((i) => {
      const piece = list.pieces[i];
      if (from!.kind === "packs") {
        const pack = from!.packs[piece.pack];
        if (!pack || piece.packOffset + piece.packedLength > pack.bytes) {
          throw new PackError("The game's file list does not match its files on the download server.");
        }
        return {
          piece: i,
          url: pack.url,
          segments: [{ offset: piece.packOffset, length: piece.packedLength }],
          packed: !piece.stored,
        };
      }
      return {
        piece: i,
        url: from!.url,
        segments: piece.places[0].map(([offset, length]) => ({ offset, length })),
        packed: false,
      };
    });
    const requests = planRequests(wants);
    const total = requests.reduce((n, r) => n + (r.last - r.first + 1), 0);
    let done = 0;
    let next = 0;
    tell("download", 0, total);
    const parts = new Map<Want, Buffer[]>();
    const worker = async () => {
      while (next < requests.length) {
        const request = requests[next++];
        signal?.throwIfAborted();
        const data = await fetchRange(request.url, request.first, request.last, signal);
        if (data.length !== request.last - request.first + 1) {
          throw new PackError("The download server sent less than was asked for.");
        }
        for (const cut of request.cuts) {
          const got = parts.get(cut.want) ?? new Array<Buffer>(cut.want.segments.length);
          got[cut.segment] = Buffer.from(
            data.subarray(cut.offset - request.first, cut.offset - request.first + cut.length),
          );
          parts.set(cut.want, got);
          if (got.filter(Boolean).length < cut.want.segments.length) {
            continue;
          }
          parts.delete(cut.want);
          const piece = list.pieces[cut.want.piece];
          let bytes: Buffer;
          try {
            const joined = got.length === 1 ? got[0] : Buffer.concat(got);
            bytes = cut.want.packed ? zlib.inflateRawSync(joined, { maxOutputLength: piece.bytes }) : joined;
          } catch {
            throw new PackError("A part of the download is damaged.");
          }
          if (bytes.length !== piece.bytes || !chunkHash(bytes).equals(piece.hash)) {
            throw new PackError("A part of the download is not what it should be.");
          }
          for (const place of piece.places) {
            await writeRuns(handle, place, bytes);
          }
        }
        done += request.last - request.first + 1;
        tell("download", done, total);
      }
    };
    await Promise.all(Array.from({ length: Math.min(PARALLEL, requests.length) }, worker));
    await handle.sync();
    return {
      fetchedBytes: total,
      copiedBytes,
      keptBytes,
      missing: 0,
      checkMs,
      downloadMs: Date.now() - started - checkMs,
    };
  } finally {
    await handle.close();
  }
}

/** What a first install of a card fetches from our store's packs: every piece's packed bytes once. */
export function listDownloadBytes(list: CardFiles): number {
  return list.pieces.reduce((n, p) => n + p.packedLength, 0);
}
