/* eslint-disable no-bitwise */
/**
 * What this folder's golden scripts share: the blobs a script writes into its golden file (see below; the Rust
 * side is blobs.rs), and card.index and its pack as tools/games/games.py writes them.
 */
import type { Node } from "@brawl_assets/testing/fat_image";
import { pattern } from "@brawl_assets/testing/fat_image";
import { createHash } from "crypto";
import zlib from "zlib";

import { CHUNK_BYTES, chunkHash } from "../../../../../src/dolphin/games/pack";

export type DataSpec = { pattern: [number, number] } | { zeros: number };
export type TreeSpec = { name: string; children?: TreeSpec[]; data?: DataSpec; fragment?: boolean }[];
export const pat = (n: number, seed: number): DataSpec => ({ pattern: [n, seed] });

export function makeBlobs() {
  // --- blobs. The cards are built from `trees` (fat_image.ts' buildFat, pattern), the other base blobs from
  // patterns; every other blob is written as pieces of those and of the blobs before it (its runs of 64 bytes or more
  // that are such a blob's bytes), runs of zeros, and base64.
  const blobs: Record<string, Buffer> = {};
  const specs: Record<string, unknown> = {};
  const dataOf = (d: DataSpec) => ("pattern" in d ? pattern(d.pattern[0], d.pattern[1]) : Buffer.alloc(d.zeros));
  const nodesOf = (tree: TreeSpec): Node[] =>
    tree.map((n) => ({
      name: n.name,
      ...(n.children ? { children: nodesOf(n.children) } : {}),
      ...(n.data ? { data: dataOf(n.data) } : {}),
      ...(n.fragment ? { fragment: true } : {}),
    }));
  const baseIndex = new Map<string, [string, number]>();
  function base(name: string, b: Buffer, spec: unknown) {
    blobs[name] = b;
    specs[name] = { base: spec, size: b.length, sha256: createHash("sha256").update(b).digest("hex") };
    remember(name, b);
  }
  function remember(name: string, b: Buffer) {
    for (let q = 0; q + 32 <= b.length; q += 64) {
      const key = b.toString("latin1", q, q + 32);
      if (!/^\0+$/.test(key) && !baseIndex.has(key)) {
        baseIndex.set(key, [name, q]);
      }
    }
  }
  function encode(b: Buffer) {
    const segments: unknown[] = [];
    const literal = (from: number, to: number) => {
      let at = from;
      while (at < to) {
        let z = at;
        while (z < to && b[z] === 0) {
          z++;
        }
        if (z - at >= 64 || (z === to && z > at)) {
          segments.push({ zeros: z - at });
          at = z;
          continue;
        }
        let e = z;
        while (e < to) {
          let k = e;
          while (k < to && b[k] === 0) {
            k++;
          }
          if (k - e >= 64 || k === to) {
            e = k === to ? k : e;
            break;
          }
          e = k + 1;
        }
        segments.push({ b64: b.toString("base64", at, e) });
        at = e;
      }
    };
    let lit = 0;
    let p = 0;
    while (p + 32 <= b.length) {
      const hit = baseIndex.get(b.toString("latin1", p, p + 32));
      if (hit) {
        const [name, q] = hit;
        const src = blobs[name];
        let n = 32;
        while (p + n < b.length && q + n < src.length && b[p + n] === src[q + n]) {
          n++;
        }
        if (n >= 64) {
          literal(lit, p);
          segments.push({ ref: name, at: q, len: n });
          p += n;
          lit = p;
          continue;
        }
      }
      p++;
    }
    literal(lit, b.length);
    return segments;
  }
  const blob = (name: string, b: Buffer) => {
    blobs[name] = b;
    specs[name] = { segments: encode(b), size: b.length, sha256: createHash("sha256").update(b).digest("hex") };
    remember(name, b);
    return name;
  };
  return { blobs, specs, base, blob, nodesOf, dataOf };
}

export /** card.index and the pack as games.py writes them: 64 KiB chunks, each deflated alone (stored when that is not
 * smaller), all-zero chunks in none, the same bytes once. */
function makeIndex(image: Buffer, { level = 6 }: { level?: number } = {}) {
  const chunks = Math.ceil(image.length / CHUNK_BYTES);
  const raw = Buffer.alloc(24 + chunks * 28);
  raw.write("BOGI", 0, "latin1");
  raw.writeUInt32LE(1, 4);
  raw.writeUInt32LE(CHUNK_BYTES, 8);
  raw.writeBigUInt64LE(BigInt(image.length), 12);
  raw.writeUInt32LE(chunks, 20);
  const seen = new Map<string, [number, number]>();
  const pack: Buffer[] = [];
  let packAt = 0;
  for (let i = 0; i < chunks; i++) {
    const data = image.subarray(i * CHUNK_BYTES, Math.min(image.length, (i + 1) * CHUNK_BYTES));
    const hash = chunkHash(data);
    const at = 24 + i * 28;
    hash.copy(raw, at);
    let length = 0;
    let offset = 0;
    if (data.some((x) => x !== 0)) {
      const key = hash.toString("hex");
      const old = seen.get(key);
      if (old) {
        [length, offset] = old;
      } else {
        const packed = zlib.deflateRawSync(data, { level });
        const stored = packed.length >= data.length;
        const bytes = stored ? data : packed;
        length = (bytes.length | (stored ? 0x8000_0000 : 0)) >>> 0;
        offset = packAt;
        pack.push(bytes);
        packAt += bytes.length;
        seen.set(key, [length, offset]);
      }
    }
    raw.writeUInt32LE(length, at + 16);
    raw.writeBigUInt64LE(BigInt(offset), at + 20);
  }
  return { raw, index: zlib.deflateSync(raw), pack: Buffer.concat(pack) };
}
