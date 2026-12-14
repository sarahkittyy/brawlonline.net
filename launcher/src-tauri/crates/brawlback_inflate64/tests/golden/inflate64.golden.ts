/**
 * What brawlback/inflate64.ts makes of many inputs: the test fixture handed over in pieces of several sizes (the
 * pieces it hands back each time), streams Node's zlib wrote (stored, fixed, dynamic, several levels), and damaged
 * and cut ones, with the error's text.
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawlback_inflate64/tests/golden/inflate64.golden.ts > src-tauri/crates/brawlback_inflate64/tests/golden/inflate64.json
 */
import { createHash } from "crypto";
import fs from "fs";
import path from "path";
import zlib from "zlib";

import { Inflate64, inflate64Sync } from "../../../../../src/dolphin/brawlback/inflate64";

const FIXTURE = fs.readFileSync(path.join(__dirname, "../../../../../src/dolphin/brawlback/fixtures/deflate64.bin"));
const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");

let seed = 20261214;
const next = () => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0) >>> 8;

/** A run of pushes: per push, the lengths of the pieces handed back; then the end, the sha of all of it. */
function pieces(stream: Buffer, size: number) {
  const inflater = new Inflate64();
  const handed: number[][] = [];
  const all: Buffer[] = [];
  let error: string | null = null;
  try {
    for (let at = 0; at < stream.length; at += size) {
      const out = inflater.push(stream.subarray(at, at + size));
      handed.push(out.map((b) => b.length));
      all.push(...out);
    }
    const out = inflater.push(null);
    handed.push(out.map((b) => b.length));
    all.push(...out);
  } catch (err) {
    error = (err as Error).message;
  }
  // Only the pushes that handed something back, with their index, to keep the file small.
  const nonEmpty = handed.map((h, i) => [i, h] as const).filter(([, h]) => h.length > 0);
  return {
    size,
    pushes: handed.length,
    handed: nonEmpty,
    ended: inflater.ended,
    error,
    sha256: sha256(Buffer.concat(all)),
  };
}

function whole(stream: Buffer) {
  try {
    const out = inflate64Sync(stream);
    return { length: out.length, sha256: sha256(out) };
  } catch (err) {
    return { error: (err as Error).message, name: (err as Error).constructor.name };
  }
}

const text = Buffer.from(
  Array.from(
    { length: 3000 },
    (_, i) => ["the", "quick", "brawl", "online", "rollback", String(i % 97)][next() % 6],
  ).join(" "),
);
const random = Buffer.from(Array.from({ length: 5000 }, () => next() & 255));
const streams: Record<string, Buffer> = {
  stored: zlib.deflateRawSync(text, { level: 0 }),
  fixed: zlib.deflateRawSync(text, { strategy: zlib.constants.Z_FIXED }),
  level1: zlib.deflateRawSync(text, { level: 1 }),
  level9: zlib.deflateRawSync(text, { level: 9 }),
  huffmanOnly: zlib.deflateRawSync(text, { strategy: zlib.constants.Z_HUFFMAN_ONLY }),
  random: zlib.deflateRawSync(random, { level: 6 }),
  empty: zlib.deflateRawSync(Buffer.alloc(0)),
  fixtureHead: FIXTURE.subarray(0, 4000),
};

const cases: { name: string; input: string; result: unknown }[] = [];
for (const [name, stream] of Object.entries(streams)) {
  cases.push({ name, input: stream.toString("base64"), result: whole(stream) });
}
// Damaged: one byte changed. Only streams whose damage cannot leave the decoder making zeros' literals forever
// are kept (a cut dynamic block can: the original never returns then, as the port).
for (const name of ["stored", "fixed", "level9", "huffmanOnly"]) {
  const stream = streams[name];
  for (let k = 0; k < 40; k++) {
    const damaged = Buffer.from(stream);
    const at = next() % damaged.length;
    damaged[at] ^= 1 << next() % 8;
    cases.push({ name: `${name} damaged at ${at}`, input: damaged.toString("base64"), result: whole(damaged) });
  }
}
// Cut short.
for (const name of ["stored", "fixed", "level9"]) {
  const stream = streams[name];
  for (const cut of [0, 1, 2, 3, 5, 10, Math.floor(stream.length / 2), stream.length - 1]) {
    const input = stream.subarray(0, cut);
    // A dynamic block cut in the middle: the zero bytes put in past its end decode as literals forever, until
    // memory runs out (in the original as in the port). Not a case to compare.
    if (name === "level9" && cut > 10) {
      continue;
    }
    cases.push({ name: `${name} cut to ${cut}`, input: input.toString("base64"), result: whole(input) });
  }
}
// Hand-made blocks.
for (const [name, bytes] of Object.entries({
  "type 3": [0x07],
  "stored with a wrong NLEN": [0x01, 0x02, 0x00, 0x00, 0x00, 0x61, 0x62],
  "stored, empty, final": [0x01, 0x00, 0x00, 0xff, 0xff],
  "stored, not final, then nothing": [0x00, 0x00, 0x00, 0xff, 0xff],
  "fixed, end of block only": [0x03, 0x00],
  "dynamic, too many length codes": [0x05, 0xff, 0xff],
  "dynamic, all zero": [0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
  "a distance too far back (fixed)": [0x63, 0x00, 0x02, 0x00],
})) {
  const input = Buffer.from(bytes);
  cases.push({ name, input: input.toString("base64"), result: whole(input) });
}

const fixturePieces = [1, 7, 1000, 4096, 65536, 65537, 1 << 20, FIXTURE.length].map((size) => pieces(FIXTURE, size));
// More than the 4 MiB between two hand-overs: the output buffer wraps.
const big = zlib.deflateRawSync(Buffer.from(Array.from({ length: 9_000_000 }, (_, i) => i % 251 ^ (i >> 16))), {
  level: 9,
});
const bigPieces = [100, 5000, big.length].map((size) => pieces(big, size));
const cutPieces = [100, 1000].map((size) => pieces(FIXTURE.subarray(0, FIXTURE.length - 100), size));

// eslint-disable-next-line no-console
console.log(JSON.stringify({ cases, fixturePieces, cutPieces, big: big.toString("base64"), bigPieces }, null, 1));
