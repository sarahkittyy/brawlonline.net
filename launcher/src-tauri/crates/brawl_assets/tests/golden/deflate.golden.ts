/**
 * What Node's zlib gives for `zlib.deflateSync(data, { level: 9 })`, the call png.ts makes: the size
 * and SHA-256 of the output for inputs made from a fixed seed (and the whole output of the small ones).
 * src/deflate.rs must give the same bytes.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawl_assets/tests/golden/deflate.golden.ts > src-tauri/crates/brawl_assets/tests/golden/deflate.json
 */
import crypto from "crypto";
import zlib from "zlib";

import { gen } from "./lib";

const cases: [number, number, number][] = [];
// The edges: nothing, a few bytes, around the window (32768), its slide (65274) and the first read (65536).
for (const n of [0, 1, 2, 3, 4, 5, 8, 100, 257, 258, 259, 262, 1000, 32767, 32768, 32769, 65273, 65274, 65275]) {
  cases.push([0, n, 1], [3, n, 2], [7, n, 3]);
}
for (const n of [65535, 65536, 65537, 65798, 98042, 98304, 131072, 200000]) {
  for (let kind = 0; kind < 8; kind++) {
    cases.push([kind, n, 100 + kind]);
  }
}
// Large ones: long hash chains, blocks whose start has left the window, stored blocks.
cases.push([0, 2000000, 12345], [1, 4000000, 12346], [2, 1000000, 12347], [3, 300000, 12348]);
cases.push([4, 3000000, 12349], [5, 4194304 + 1024, 12350], [6, 1500000, 12351], [7, 2500000, 12352]);
// Many small ones.
let s = 777;
const next = () => (s = (Math.imul(s, 1103515245) + 12345) >>> 0) >>> 8;
for (let i = 0; i < 400; i++) {
  cases.push([next() % 8, next() % 6000, next()]);
}

const out = cases.map(([kind, n, seed]) => {
  const z = zlib.deflateSync(gen(kind, n, seed), { level: 9 });
  return {
    kind,
    n,
    seed,
    size: z.length,
    sha256: crypto.createHash("sha256").update(z).digest("hex"),
    ...(z.length <= 64 ? { hex: z.toString("hex") } : {}),
  };
});
// eslint-disable-next-line no-console
console.log(JSON.stringify({ zlib: process.versions.zlib, cases: out }, null, 1));
