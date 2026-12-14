/**
 * JavaScript's text of many doubles, for src/js.rs (crates/common): `String(n)` of 150,000 and
 * `toFixed` of 30,000, from a fixed seed. One case a line, gzipped (the file is large):
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/js_numbers.golden.ts > src-tauri/crates/common/tests/golden/js_numbers.txt.gz
 *
 * A line of the first part is the number's text alone: the double is what the text reads back as
 * (the shortest text that does is what `String(n)` is). The part's heading has the sum of the
 * doubles' bits, so the reader knows it has the same doubles.
 */
import { gzipSync } from "zlib";

import { seededRandom } from "./_lines";

const random = seededRandom(0x51ab1e5);
const view = new DataView(new ArrayBuffer(8));

function bitsOf(n: number): bigint {
  view.setFloat64(0, n);
  return view.getBigUint64(0);
}
function fromBits(bits: bigint): number {
  view.setBigUint64(0, bits);
  return view.getFloat64(0);
}
function int(below: number): number {
  return Math.floor(random() * below);
}
function randomBits(): bigint {
  return (BigInt(int(2 ** 32)) << 32n) | BigInt(int(2 ** 32));
}
/** The double `steps` doubles above (below, when negative) a positive one. */
function next(n: number, steps: number): number {
  return fromBits(bitsOf(n) + BigInt(steps));
}

const numbers: number[] = [];
const push = (n: number) => {
  if (Number.isFinite(n) && n !== 0) {
    numbers.push(n);
  }
};

// Any bit pattern.
while (numbers.length < 40000) {
  push(fromBits(randomBits()));
}
// Decimals as a person or a file writes them: 1 to 17 digits and a power of ten.
for (let i = 0; i < 25000; i++) {
  let digits = String(1 + int(9));
  const count = int(17);
  for (let d = 0; d < count; d++) {
    digits += String(int(10));
  }
  push(Number(`${random() < 0.3 ? "-" : ""}${digits}e${int(61) - 30 - count}`));
}
// Single-precision values (what a replay file holds): where two shortest texts are equally near.
for (let i = 0; i < 30000; i++) {
  const scale = 10 ** (int(13) - 4);
  push(Math.fround((random() - 0.5) * scale));
}
// Halves: whole numbers of a few bits over a power of two.
for (let i = 0; i < 20000; i++) {
  const mantissa = 1 + int(2 ** (1 + int(30)));
  push((random() < 0.5 ? -1 : 1) * mantissa * 2 ** -(1 + int(60)));
}
// Every power of two and its neighbours.
for (let e = -1074; e <= 1023; e++) {
  const p = 2 ** e;
  push(p);
  push(next(p, 1));
  if (e > -1074) {
    push(next(p, -1));
  }
}
// Every power of ten and its neighbours.
for (let e = -323; e <= 308; e++) {
  const p = Number(`1e${e}`);
  for (let s = -2; s <= 2; s++) {
    push(next(p, s));
  }
}
// Subnormals.
for (let i = 0; i < 8000; i++) {
  push(fromBits(randomBits() & 0xfffffffffffffn) * (random() < 0.2 ? -1 : 1));
}
for (let i = 1; i <= 300; i++) {
  push(fromBits(BigInt(i)));
}
// Where the notation changes: 1e21, 1e-6 and 1e-7, and whole numbers at 2^53.
for (const edge of [1e21, 1e-6, 1e-7, 1e20, 1e22, 2 ** 53, 1e15, 1e16, 1e17, 0.1, 1, 10]) {
  for (let s = -150; s <= 150; s++) {
    push(next(edge, s));
    push(-next(edge, s));
  }
}
// Whole numbers.
for (let i = 0; i < 8000; i++) {
  push(Math.floor(random() * 10 ** (1 + int(22))) * (random() < 0.3 ? -1 : 1));
}
// Money, times, percentages: a few decimals.
while (numbers.length < 150000) {
  const decimals = int(7);
  push(Math.round((random() - 0.3) * 10 ** (decimals + int(6))) / 10 ** decimals);
}

let sum = 0n;
const lines: string[] = [];
for (const n of numbers) {
  sum = (sum + bitsOf(n)) & 0xffffffffffffffffn;
}
lines.push(`# String ${numbers.length} ${sum.toString(16).padStart(16, "0")}`);
for (const n of numbers) {
  lines.push(String(n));
}

// toFixed: the number's text, the digits, the answer.
const fixed: string[] = [];
for (let i = 0; i < 30000; i++) {
  const n = numbers[int(numbers.length)];
  const kind = int(10);
  const digits = kind < 7 ? int(7) : kind < 9 ? int(21) : int(101);
  fixed.push(`${String(n)} ${digits} ${n.toFixed(digits)}`);
}
lines.push(`# toFixed ${fixed.length}`);
lines.push(...fixed);

process.stdout.write(gzipSync(Buffer.from(`${lines.join("\n")}\n`), { level: 9 }));
