/**
 * JavaScript's own number and string behaviour, for src/js.rs (crates/common):
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/js.golden.ts > src-tauri/crates/common/tests/golden/js.json
 */
import { printGolden, seededRandom } from "./_lines";

const random = seededRandom(0x2f6e2b1);

function bits(n: number): string {
  const view = new DataView(new ArrayBuffer(8));
  view.setFloat64(0, n);
  return view.getBigUint64(0).toString(16).padStart(16, "0");
}

const numbers: number[] = [
  0,
  -0,
  1,
  -1,
  0.5,
  1.5,
  2.5,
  -0.5,
  -1.5,
  -2.5,
  0.1,
  0.2,
  0.30000000000000004,
  1e21,
  1e-7,
  123456789012345680000,
  1.2345e-5,
  0.000001,
  1e-6,
  1.5e-6,
  9.999999e-7,
  123.456,
  1e20,
  999999999999999900000,
  5e-324,
  1.7976931348623157e308,
  NaN,
  Infinity,
  -Infinity,
  0.125,
  0.375,
  1.005,
  1.045,
  8.345,
  10.235,
  2 ** 53,
  2 ** 53 + 2,
  4.35,
  0.045,
  1.45,
  59.999,
  99.5,
  99.95,
  0.05,
  0.15,
  0.25,
  0.35,
  1234.5678,
  1e15,
  1e16,
  1.1e17,
  100,
  1000000,
  16.6666666667,
  33.333333333333336,
];
for (let i = 0; i < 400; i++) {
  const kind = i % 5;
  if (kind === 0) {
    numbers.push((random() - 0.5) * 2000);
  } else if (kind === 1) {
    numbers.push(Math.round(random() * 1e6) / 1000);
  } else if (kind === 2) {
    numbers.push(Math.round(random() * 4000 - 2000) / 8);
  } else if (kind === 3) {
    numbers.push(random() * 10 ** Math.round(random() * 60 - 30));
  } else {
    numbers.push(Math.round((random() - 0.5) * 1e9));
  }
}

const strings = [
  "",
  "abc",
  "  padded  ",
  "\t\r\n tab and lines \n",
  "\ufeffBOM\ufeff",
  "\u00a0nbsp\u00a0",
  "\u0085nel\u0085",
  "\u200bzero width\u200b",
  "\u3000ideographic\u3000",
  "\u2028ls ps\u2029",
  "ÉCOLE Straße",
  "İstanbul ΣΑΣ ΟΔΟΣ",
  "ǅ ǆ ß ﬁ ŉ",
  "😀 emoji 😀",
  "a😀b",
  "\uff5e fullwidth",
  "\uff5e",
  "Zebra",
  "apple",
  "Äpfel",
  'quote " backslash \\ slash /',
  "control \u0001\u001f\u007f del",
  "line\u2028sep",
  "日本語 テキスト",
  "한국어",
  "mIxEd CaSe 123",
  "e\u0301 combining",
  "_underscore",
  "[bracket]",
  "0digit",
  "~tilde",
];

printGolden({
  numberToString: numbers.map((n) => ({ bits: bits(n), text: String(n) })),
  toFixed: numbers.flatMap((n) =>
    [0, 1, 2, 3, 6].map((digits) => ({ bits: bits(n), digits, text: n.toFixed(digits) })),
  ),
  round: numbers.map((n) => ({ bits: bits(n), rounded: bits(Math.round(n)) })),
  strings: strings.map((s) => ({
    s,
    length: s.length,
    trim: s.trim(),
    lower: s.toLowerCase(),
    upper: s.toUpperCase(),
    json: JSON.stringify(s),
    // A surrogate pair cut in half reads as U+FFFD in Rust.
    slice: (s.slice(1, -1) as any).toWellFormed(),
  })),
  sorted: [...strings].sort(),
});
