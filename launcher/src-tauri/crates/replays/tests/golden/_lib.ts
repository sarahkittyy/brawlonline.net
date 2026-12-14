/* eslint-disable no-console, no-bitwise */
/**
 * What this crate's golden scripts share (src-tauri/PORTING.md "Golden files"): a replay's parts as
 * Dolphin writes them, numbers from a fixed seed, and the file's writer.
 *
 * An answer is written as the page's bridge writes a value (src/tauri/codec.ts `encode`): a field
 * that is `undefined`, NaN and -0 are tagged, so the Rust side is held to them too.
 */
import { crc32 } from "@replays/replay_format";
import { deflateSync } from "zlib";

import { encode } from "../../../../../src/tauri/codec";

export const MAGIC = Buffer.from([0x89, 0x42, 0x52, 0x50, 0x0d, 0x0a, 0x1a, 0x0a]);

/** mulberry32: the same numbers at every run. */
export function rng(seed: number) {
  let a = seed >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  return {
    next,
    int: (n: number) => Math.floor(next() * n),
    pick: <T>(items: readonly T[]): T => items[Math.floor(next() * items.length)],
    chance: (p: number) => next() < p,
  };
}

export function chunkOf(type: string, flags: number, stored: Buffer, rawLength: number, crc?: number): Buffer {
  const h = Buffer.alloc(20);
  h.write(type, 0, "latin1");
  h.writeUInt32LE(flags >>> 0, 4);
  h.writeUInt32LE(stored.length, 8);
  h.writeUInt32LE(rawLength >>> 0, 12);
  h.writeUInt32LE(crc ?? crc32(stored), 16);
  return Buffer.concat([h, stored]);
}

export function chunk(type: string, raw: Buffer | string, deflate = false): Buffer {
  const bytes = typeof raw === "string" ? Buffer.from(raw) : raw;
  return chunkOf(type, deflate ? 1 : 0, deflate ? deflateSync(bytes) : bytes, bytes.length);
}

export function header(uid = 0xab, major = 1, headerSize = 32, minor = 0): Buffer {
  const h = Buffer.alloc(Math.max(32, Math.min(headerSize, 8192)));
  MAGIC.copy(h, 0);
  h.writeUInt16LE(major, 8);
  h.writeUInt16LE(minor, 10);
  h.writeUInt32LE(headerSize, 12);
  h.fill(uid, 16, 32);
  return h;
}

export function trailer(endgOffset: number, lastFrame = 5000): Buffer {
  const t = Buffer.alloc(16);
  t.write("BRPT", 0, "latin1");
  t.writeUInt32LE(endgOffset >>> 0, 4);
  t.writeUInt32LE(lastFrame >>> 0, 8);
  t.writeUInt32LE(crc32(t.subarray(0, 12)), 12);
  return t;
}

/** What a call gave: its value as the bridge writes it, or what it threw. */
export function answer<T>(run: () => T): unknown {
  try {
    return encode(run());
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) };
  }
}

export async function answerAsync<T>(run: () => Promise<T>): Promise<unknown> {
  try {
    return encode(await run());
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) };
  }
}

export { encode };

/** Writes the file: an object of sections, each a list with a case a line (or a single value). */
export function write(sections: Record<string, unknown>) {
  // (Half a surrogate pair, which a JavaScript string can hold and a Rust one cannot, is written as
  // U+FFFD: PORT_NOTES.md.)
  const text = (value: unknown) =>
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    JSON.stringify(value, (_key, v) => (typeof v === "string" ? (v as any).toWellFormed() : v));
  const parts = Object.entries(sections).map(([name, value]) =>
    Array.isArray(value)
      ? `${JSON.stringify(name)}: [\n${value.map((v) => text(v)).join(",\n")}\n]`
      : `${JSON.stringify(name)}: ${text(value)}`,
  );
  console.log(`{\n${parts.join(",\n")}\n}`);
}
