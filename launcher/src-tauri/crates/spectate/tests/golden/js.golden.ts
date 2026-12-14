/**
 * What the launcher's Node answers where src/spectate leans on it (path.join, Buffer.from(text, "base64"),
 * encodeURIComponent, Number.prototype.toString(36), Array.prototype.sort with a comparator that is not consistent,
 * writeUInt32LE's range error), for crates/spectate (src/js.rs, tests/golden.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/spectate/tests/golden/js.golden.ts > src-tauri/crates/spectate/tests/golden/js.json
 */
import path from "path";

/** mulberry32 */
function rng(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const random = rng(13122026);

const joins: string[][] = [
  ["C:\\Users\\a\\AppData\\Roaming\\Brawl Online\\playback\\User\\Spectate", "3fa9c0d1e2b4"],
  ["C:\\Users\\a\\AppData\\Roaming\\Brawl Online\\playback\\User\\Spectate\\3fa9c0d1e2b4", "1.brep"],
  ["C:/Users/a/Spectate", "3fa9c0d1e2b4"],
  ["C:/Users/a/Spectate/", "3fa9c0d1e2b4"],
  ["C:\\Users\\a\\Spectate\\\\", "1.brep"],
  ["/home/a/.config/Brawl Online/playback/User/Spectate", "3fa9c0d1e2b4"],
  ["/home/a/Spectate/3fa9c0d1e2b4", "12.brep"],
  ["/home/a/Spectate/", "1e+21.brep"],
  ["Spectate", "3fa9c0d1e2b4"],
  ["", "3fa9c0d1e2b4"],
  ["", ""],
  [".", "1.brep"],
  ["..", "1.brep"],
  ["a/b/../c", "1.brep"],
  ["a/b/../../..", "1.brep"],
  ["C:\\a\\..\\..", "1.brep"],
  ["C:\\a", "..\\..\\x.brep"],
  ["C:\\a", "../../etc1.brep"],
  ["C:", "1.brep"],
  ["C:a", "1.brep"],
  ["c:\\", "1.brep"],
  ["\\\\server\\share", "1.brep"],
  ["\\\\server\\share\\", "1.brep"],
  ["\\\\server", "share"],
  ["\\\\", "x"],
  ["\\\\\\a", "x"],
  ["//server/share/dir", "x"],
  ["\\\\?\\C:\\a", "1.brep"],
  ["/a//b/./c/", "1.brep"],
  ["a", "b:c.brep"],
  ["a", "C:.brep"],
  ["a:", "1.brep"],
  ["dir", "C:\\x.brep"],
  ["dir", "[object Object]1.brep"],
  ["dir", "true.brep"],
  ["Spéctate\u{1f600}", "ゲーム.brep"],
  ["C:\\Üsers\\ä\\..\\Spectate", "1.brep"],
  ["a ", " b"],
  ["a.", "b."],
  ["...", "1.brep"],
  ["a/...", "../1.brep"],
  ["/", "1.brep"],
  ["\\", "1.brep"],
  ["/", ".."],
  ["./a", "./b"],
];

const base64: string[] = [
  "",
  "QQ==",
  "QUI=",
  "QUJD",
  "QUJDRA==",
  "QQ",
  "QUI",
  "Q",
  "QUJDR",
  "QUJD\nRA==",
  "QUJD RA==",
  " Q U J D ",
  "QUJD*RA==",
  "QUJD=RA==",
  "QUJD==RA",
  "=QUJD",
  "Q=UJD",
  "QU=JD",
  "QUJ=D",
  "-_-_",
  "+/+/",
  "-_+/",
  "////",
  "AAAA",
  "!!!!",
  "QUJDŁŁŁŁ",
  "QUJD\u013d\u013dRA",
  "QUJDé",
  "ｑＵＪＤ",
  "\u{1f600}QUJD",
  "QUJD\u0000RA==",
  "QUJDRA=",
  "QUJDRA===",
  "QUJDRA==QUJD",
  "QUJDRA\r\n==",
  "A",
  "AA",
  "AAA",
  "A===",
  "AA==",
  "AAA=",
  "/w==",
  "//8=",
  "////",
  "_w",
  "__8",
];
const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/-_= \n*é";
for (let i = 0; i < 200; i++) {
  const n = (random() * 40) | 0;
  let s = "";
  for (let k = 0; k < n; k++) {
    // Mostly the alphabet's own letters.
    const at = random() < 0.9 ? (random() * 64) | 0 : (random() * alphabet.length) | 0;
    s += alphabet[at];
  }
  base64.push(s);
}
for (let i = 0; i < 40; i++) {
  const bytes = Buffer.from(Array.from({ length: (random() * 50) | 0 }, () => (random() * 256) | 0));
  base64.push(bytes.toString("base64"));
  base64.push(bytes.toString("base64url"));
}

const uris = [
  "",
  "200",
  "a b",
  "a&b=c",
  "-_.!~*'()",
  "#$&+,/:;=?@[]",
  '"<>\\^`{|}%',
  "é",
  "ねこ",
  "\u{1f600}",
  "\u0000\u007f\u0080",
  "abcXYZ019",
];

const radix = [0, 1, 35, 36, 1295, 1_765_000_000_000, 1_700_000_000_123, 9_007_199_254_740_991, 4_102_444_800_000];

const ranges = [-1, -4294967297, 4294967296, 4294967297, 4295032829, 1e21, -5_000_000_000, 123_456_789_012_345];

/** A comparator from a table: `table[a][b]` is "-", "0", "+" or "n" (NaN). */
const sorts: { n: number; table: string[] }[] = [];
for (let i = 0; i < 300; i++) {
  const n = i < 20 ? 2 + (i % 5) : 2 + ((random() * (i < 250 ? 20 : 62)) | 0);
  const nanShare = [0, 0.1, 0.5][i % 3];
  const table: string[] = [];
  for (let a = 0; a < n; a++) {
    let row = "";
    for (let b = 0; b < n; b++) {
      const r = random();
      row += r < nanShare ? "n" : "-0+"[(random() * 3) | 0];
    }
    table.push(row);
  }
  sorts.push({ n, table });
}
// A consistent comparator on many items (with equal ones): any stable sort.
for (const n of [64, 65, 100, 300]) {
  const keys = Array.from({ length: n }, () => (random() * 12) | 0);
  const table = keys.map((a) => keys.map((b) => (a < b ? "-" : a > b ? "+" : "0")).join(""));
  sorts.push({ n, table });
}
const value = (c: string) => (c === "-" ? -1 : c === "+" ? 1 : c === "0" ? 0 : NaN);

const out = {
  platform: process.platform,
  joins: joins.map((parts) => ({ parts, win32: path.win32.join(...parts), posix: path.posix.join(...parts) })),
  base64: base64.map((text) => ({ text, hex: Buffer.from(text, "base64").toString("hex") })),
  uris: uris.map((text) => ({ text, encoded: encodeURIComponent(text) })),
  radix: radix.map((n) => ({ n, text: n.toString(36) })),
  ranges: ranges.map((n) => {
    try {
      Buffer.alloc(4).writeUInt32LE(n, 0);
      return { n, error: null };
    } catch (err) {
      return { n, error: `${(err as Error).name}: ${(err as Error).message}` };
    }
  }),
  sorts: sorts.map(({ n, table }) => ({
    n,
    table,
    order: Array.from({ length: n }, (_, i) => i).sort((a, b) => value(table[a][b])),
  })),
};
process.stdout.write(`${JSON.stringify(out, null, 1)}\n`);
