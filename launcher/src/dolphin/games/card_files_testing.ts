// Test helpers for card_files.ts: a card.files and its pack as tools/games/games.py writes them.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { BufferReader, FatImage } from "@brawl_assets/fat32";
import zlib from "zlib";

import type { Run } from "./card_files";
import { FILE_PIECE, filePieceRuns, parseCardFiles } from "./card_files";
import { chunkHash } from "./pack";

const REST = 64 * 1024;

/**
 * A card.files and its pack, as tools/games/games.py writes them (its `card_layout` and `pack_files`): the image's
 * files in FILE_PIECE pieces from their own starts, the rest along 64 KiB boundaries. `known`: pieces in the packs
 * before this one (pack 0); this one's new pieces go in pack 1.
 */
export async function makeList(
  image: Buffer,
  known = new Map<string, { offset: number; length: number; stored: boolean }>(),
  { corrupt }: { corrupt?: "overlap" | "gap" } = {},
): Promise<{ list: Buffer; pack: Buffer }> {
  const fat = await FatImage.fromReader(new BufferReader(image));
  const files = await fat.files();
  const layout: Run[][] = filePieceRuns(files);
  const covered = files.flatMap((f) => f.runs).sort((a, b) => a[0] - b[0]);
  let at = 0;
  const gaps: Run[] = [];
  for (const [o, n] of covered) {
    if (o > at) {
      gaps.push([at, o - at]);
    }
    at = Math.max(at, o + n);
  }
  if (at < image.length) {
    gaps.push([at, image.length - at]);
  }
  let window = -1;
  let rest: Run[] = [];
  for (let [o, n] of gaps) {
    while (n > 0) {
      const w = Math.floor(o / REST);
      const take = Math.min(n, (w + 1) * REST - o);
      if (w !== window) {
        window = w;
        rest = [];
        layout.push(rest);
      }
      rest.push([o, take]);
      o += take;
      n -= take;
    }
  }
  if (corrupt === "overlap") {
    layout[0] = [[layout[0][0][0], layout[0][0][1]]];
    layout.push([[layout[0][0][0], 1]]);
  }
  if (corrupt === "gap") {
    layout.pop();
  }
  const pieces = new Map<string, { hash: Buffer; bytes: number; zero: boolean; places: Run[][] }>();
  for (const runs of layout) {
    const data = Buffer.concat(runs.map(([o, n]) => image.subarray(o, o + n)));
    const hash = chunkHash(data);
    const key = hash.toString("hex");
    const p = pieces.get(key) ?? { hash, bytes: data.length, zero: !data.some((b) => b !== 0), places: [] };
    p.places.push(runs);
    pieces.set(key, p);
  }
  const packParts: Buffer[] = [];
  let packAt = 0;
  const head = Buffer.alloc(32);
  head.write("BOGF", 0, "latin1");
  head.writeUInt32LE(1, 4);
  head.writeBigUInt64LE(BigInt(image.length), 8);
  head.writeUInt32LE(2, 16);
  head.writeUInt32LE(pieces.size, 20);
  head.writeUInt32LE(FILE_PIECE, 24);
  head.writeUInt32LE(REST, 28);
  const out: Buffer[] = [head];
  for (const [key, p] of pieces) {
    const rec = Buffer.alloc(40);
    p.hash.copy(rec, 0);
    rec.writeUInt32LE(p.bytes, 16);
    let pack = 0xffff;
    let offset = 0;
    let length = 0;
    let stored = false;
    if (!p.zero) {
      const old = known.get(key);
      if (old) {
        pack = 0;
        ({ offset, length, stored } = old);
      } else {
        const data = Buffer.concat(p.places[0].map(([o, n]) => image.subarray(o, o + n)));
        const packed = zlib.deflateRawSync(data);
        stored = packed.length >= data.length;
        const bytes = stored ? data : packed;
        pack = 1;
        offset = packAt;
        length = bytes.length;
        packParts.push(bytes);
        packAt += bytes.length;
      }
    }
    rec.writeUInt16LE(pack, 20);
    rec.writeUInt16LE(stored ? 1 : 0, 22);
    rec.writeUInt32LE(length, 24);
    rec.writeBigUInt64LE(BigInt(offset), 28);
    rec.writeUInt32LE(p.places.length, 36);
    out.push(rec);
    for (const runs of p.places) {
      const n = Buffer.alloc(4);
      n.writeUInt32LE(runs.length);
      out.push(n);
      for (const [o, len] of runs) {
        const r = Buffer.alloc(12);
        r.writeBigUInt64LE(BigInt(o), 0);
        r.writeUInt32LE(len, 8);
        out.push(r);
      }
    }
  }
  return { list: zlib.deflateSync(Buffer.concat(out)), pack: Buffer.concat(packParts) };
}

/** Every piece of a list and where it is in pack 1 (the release's own), for the next release's `known`. */
export function knownOf(list: Buffer): Map<string, { offset: number; length: number; stored: boolean }> {
  const known = new Map<string, { offset: number; length: number; stored: boolean }>();
  for (const p of parseCardFiles(list).pieces) {
    if (p.pack === 1) {
      known.set(p.hash.toString("hex"), { offset: p.packOffset, length: p.packedLength, stored: p.stored });
    }
  }
  return known;
}
