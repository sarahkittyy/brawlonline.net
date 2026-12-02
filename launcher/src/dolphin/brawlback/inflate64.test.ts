import { createHash } from "crypto";
import fs from "fs";
import path from "path";
import { Readable, Writable } from "stream";
import { pipeline } from "stream/promises";
import { describe, expect, it } from "vitest";
import zlib from "zlib";

import { createInflate64, Inflate64, Inflate64Error, inflate64Sync } from "./inflate64";

// fixtures/deflate64.bin: a zip entry 7-Zip packed with Deflate64 (`7z a -tzip -mm=Deflate64 -mx=9`) out of 545,954
// bytes made to need what Deflate64 adds: 20,000 random bytes again 35,000 bytes on (a distance past 32 KiB),
// 300,000 zero bytes and 70,000 "x" (lengths past 258), and text.
const FIXTURE = fs.readFileSync(path.join(__dirname, "fixtures", "deflate64.bin"));
const SIZE = 545_954;
const SHA256 = "4ffe6070427561cb5bc8aaeeb4d2241c83835e2ef054524c2bd1ac0f27aed0a2";

const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");

describe("inflate64", () => {
  it("unpacks what 7-Zip packed with Deflate64", () => {
    const out = inflate64Sync(FIXTURE);
    expect(out.length).toBe(SIZE);
    expect(sha256(out)).toBe(SHA256);
  });

  it("unpacks the same whatever pieces the stream comes in", () => {
    for (const size of [1, 3, 7, 1000, 65537]) {
      const inflater = new Inflate64();
      const out: Buffer[] = [];
      for (let at = 0; at < FIXTURE.length; at += size) {
        out.push(...inflater.push(FIXTURE.subarray(at, at + size)));
      }
      out.push(...inflater.push(null));
      expect(inflater.ended).toBe(true);
      expect(sha256(Buffer.concat(out))).toBe(SHA256);
    }
  });

  it("reads stored and fixed-code blocks (plain deflate without length 258 is Deflate64 too)", () => {
    const data = Buffer.from(Array.from({ length: 140_000 }, (_, i) => (i * 31 + (i >> 8)) & 255));
    const stored = zlib.deflateRawSync(data, { level: 0 });
    expect(inflate64Sync(stored).equals(data)).toBe(true);
    // Words in a random order: no match comes near 258 bytes.
    let seed = 1120;
    const next = () => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0) >>> 16;
    const words = Buffer.from(Array.from({ length: 5000 }, () => ["ab", "cd", "efg", "hij"][next() & 3]).join(" "));
    const fixed = zlib.deflateRawSync(words, { strategy: zlib.constants.Z_FIXED });
    expect(inflate64Sync(fixed).equals(words)).toBe(true);
  });

  it("refuses a stream that ends early or is damaged", () => {
    expect(() => inflate64Sync(FIXTURE.subarray(0, FIXTURE.length - 100))).toThrow(Inflate64Error);
    const damaged = Buffer.from(FIXTURE);
    damaged[0] |= 6; // a block of type 3
    expect(() => inflate64Sync(damaged)).toThrow(Inflate64Error);
  });

  it("is a stream too", async () => {
    const out: Buffer[] = [];
    await pipeline(
      Readable.from([FIXTURE.subarray(0, 10_000), FIXTURE.subarray(10_000)]),
      createInflate64(),
      new Writable({
        write(chunk: Buffer, _encoding, callback) {
          out.push(chunk);
          callback();
        },
      }),
    );
    expect(sha256(Buffer.concat(out))).toBe(SHA256);
  });
});
