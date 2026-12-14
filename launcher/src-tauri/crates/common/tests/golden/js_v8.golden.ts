/* eslint-disable no-console, no-bitwise */
/**
 * JavaScript's and Node's own answers for src/js.rs, js_date.rs, node_path.rs (crates/common; made
 * for ppo-replays, whose tests/golden/js.golden.ts this is with its two helpers inlined): Date.parse and local time, path.*, JSON.parse, numbers
 * as text, Math.hypot, Array.prototype.sort with a function that answers NaN.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/js_v8.golden.ts > src-tauri/crates/common/tests/golden/js_v8.json
 */
import path from "path";

function rng(seed: number) {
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

function write(sections: Record<string, unknown>) {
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

const r = rng(77);

// ---- Date ----
const ZONES = ["America/New_York", "Europe/Stockholm", "Australia/Lord_Howe", "Asia/Kolkata", "UTC", "Pacific/Apia"];

const DATE_STRINGS = [
  "2026-10-12T18:03:12.345Z",
  "2026-10-12T18:03:12Z",
  "2026-10-12T18:03Z",
  "2026-10-12T18:03",
  "2026-10-12T18:03:12",
  "2026-10-12T18:03:12.1",
  "2026-10-12T18:03:12.12",
  "2026-10-12T18:03:12.1234",
  "2026-10-12T18:03:12.123456789012Z",
  "2026-10-12T18:03:12.000000000999Z",
  "2026-10-12T18:03:12.Z",
  "2026-10-12T18:03:12,5Z",
  "2026-10-12",
  "2026-10",
  "2026",
  "2026-1-2",
  "2026-10-12T",
  "2026-10-12T18",
  "2026-10-12T18:3",
  "2026-10-12T1:03",
  "2026-10-12t18:03:12z",
  "2026-10-12T18:03:12+02:00",
  "2026-10-12T18:03:12-0930",
  "2026-10-12T18:03:12+02",
  "2026-10-12T18:03:12+2",
  "2026-10-12T18:03:12+24:00",
  "2026-10-12T18:03:12+23:59",
  "2026-10-12T18:03:12+02:60",
  "2026-10-12T18:03:12 Z",
  "2026-10-12T18:03:12Zx",
  "2026-10-12T24:00",
  "2026-10-12T24:00:00.000Z",
  "2026-10-12T24:00:00.001Z",
  "2026-10-12T24:01",
  "2026-10-12T25:00",
  "2026-10-12T23:60",
  "2026-10-12T23:59:60",
  "2026-00-12",
  "2026-13-12",
  "2026-10-00",
  "2026-10-32",
  "2026-02-29",
  "2026-02-31T12:00:00Z",
  "2024-02-29",
  "+002026-10-12",
  "-002026-10-12",
  "+275760-09-13T00:00:00.000Z",
  "+275760-09-13T00:00:00.001Z",
  "-271821-04-20T00:00:00.000Z",
  "-271821-04-19T23:59:59.999Z",
  "+2026-10-12",
  "-000000-01-01",
  "+000000-01-01",
  "0000-01-01",
  "0001-01-01T00:00:00Z",
  "0099-12-31",
  "9999-12-31T23:59:59.999Z",
  "20261012",
  "2026-10-12 18:03:12",
  "2026-10-12 18:03:12.345",
  "2026-10-12 18:03:12Z",
  "2026-10-12 18:03:12 +0200",
  "2026-10-12 18:03:12 GMT+2",
  "2026-10-12 18:03:12 UTC-03:30",
  "2026/10/12",
  "2026/10/12 18:03",
  "10/12/2026",
  "10/12/26",
  "10/12/49",
  "10/12/50",
  "10/12/99",
  "10/12/100",
  "13/12/2026",
  "10/32/2026",
  "10-12-2026",
  "12.10.2026",
  "10/12",
  "Oct 12",
  "Oct 12 2026",
  "Oct 12, 2026",
  "12 Oct 2026",
  "12 October 2026 18:03:12",
  "October 12, 2026 6:03 PM",
  "October 12, 2026 6:03 AM",
  "October 12, 2026 12:00 AM",
  "October 12, 2026 12:00 PM",
  "October 12, 2026 13:00 PM",
  "Mon, 12 Oct 2026 18:03:12 GMT",
  "Mon Oct 12 2026 18:03:12 GMT+0200 (Central European Summer Time)",
  "Mon Oct 12 2026 18:03:12 GMT-0400 (Eastern Daylight Time)",
  "Monday, October 12, 2026",
  "Tue Oct 12 2026",
  "Octopus 12 2026",
  "2026 Oct 12",
  "2026 12 Oct",
  "Oct 2026",
  "Oct",
  "12 Oct",
  "Oct-12-2026",
  "12-Oct-2026",
  "Sept 12 2026",
  "Jan 1 1970 00:00:00 UTC",
  "Jan 1 1970 00:00:00 EST",
  "Jan 1 1970 00:00:00 PDT",
  "Jan 1 1970 00:00:00 Z",
  "Jan 1 1970 00:00:00 UT",
  "Jan 1 1970 00:00:00 CET",
  "Jan 1 1970 00:00:00 GMT+1",
  "Jan 1 1970 00:00:00 GMT+0130",
  "Jan 1 1970 00:00:00 GMT+12345",
  "Jan 1 1970 00:00:00 GMT+1:30",
  "Jan 1 1970 00:00:00 +0100",
  "Jan 1 1970 00:00:00 -1",
  "Jan 1 1970 00:00:00 -",
  "Jan 1 1970 1:2:3.4",
  "Jan 1 1970 1:2:3.45678",
  "Jan 1 1970 1::2",
  "Jan 1 1970 1:2:3:4",
  "Jan 1 1970 24:00:00",
  "Jan 1 1970 24:00:01",
  "Jan 1 1970 12:60",
  "Jan 32 1970",
  "Feb 30 2026",
  "1 2 3",
  "1 2 3 4",
  "1/2/3",
  "32/1/2026",
  "2026 1 2",
  "0",
  "1",
  "12",
  "13",
  "31",
  "32",
  "49",
  "50",
  "99",
  "100",
  "999",
  "1000",
  "9999",
  "10000",
  "99999",
  "100000",
  "999999",
  "1000000",
  "1234567890",
  "12345678901234",
  "12:30",
  "12:30:15",
  "12:30 PM",
  "T12:30",
  "tomorrow",
  "today 12:30",
  "x",
  "x1",
  "x 1",
  "(comment) Oct 12 2026",
  "Oct (comment) 12 (another (nested)) 2026",
  "Oct 12 2026 (unclosed",
  "Oct 12 2026)",
  "Oct 12 2026 +",
  "Oct 12 2026 12:00 +",
  "Oct 12 2026 12:00 -0",
  "Oct 12 2026 12:00 z",
  "Oct 12 2026 12:00Z",
  "Oct 12 2026 12:00x",
  "Oct 12 2026 12:00 x",
  "Oct 12 2026 12:00.5",
  "Oct 12 2026 12.30",
  "Oct 12 2026 12:00:00.5.5",
  "am 12 Oct 2026",
  "12 am Oct 2026",
  "Oct 12 2026 am",
  "Oct 12 2026 5 am",
  "Oct 12 2026 5: am",
  "Oct 12 2026 5:00 am pm",
  "utc Oct 12 2026",
  "Oct 12 2026 utc",
  "Oct 12 2026 utc+5",
  "Oct 12 2026 utc-",
  "Oct 12 2026 ut+0530",
  "éé 12 2026",
  "Oct\u00a012\u20282026",
  "Oct\t12\n2026",
  "2026-10-12T18:03:12.345Z\u0000garbage",
  "",
  " ",
  "-",
  "+",
  ":",
  ".",
  "T",
  "Z",
  "-1",
  "+1",
  "-000001",
  "- 2026",
  "2026-",
  "2026--10",
  "2026-10-",
  "2026-10-12-",
  "2026-10-12-13",
  "2026-10-12T18:03:12+",
  "2026-10-12T18:03:12-",
];

const TOKENS = [
  ..."0123456789".split(""),
  "12",
  "2026",
  "31",
  "59",
  "60",
  "24",
  "00",
  "1970",
  "99",
  "100",
  "0200",
  "345",
  ":",
  ":",
  "-",
  "-",
  "+",
  ".",
  "/",
  ",",
  " ",
  " ",
  " ",
  "T",
  "Z",
  "(",
  ")",
  "Jan",
  "oct",
  "December",
  "am",
  "PM",
  "GMT",
  "UTC",
  "est",
  "pdt",
  "x",
  "Mon",
];

function randomDateString(): string {
  // Half of them start as a date that parses, so the parser gets past its first step.
  let s = r.chance(0.5)
    ? r.pick(["2026-10-12", "2026-10-12T18:03", "Oct 12 2026", "10/12/2026 18:03:12", "12 Oct 2026 18:03"])
    : "";
  const n = 1 + r.int(7);
  for (let i = 0; i < n; i++) {
    s += r.pick(TOKENS);
  }
  return s;
}

const randomStrings = Array.from({ length: 4000 }, randomDateString);

const LOCAL_DATES: number[][] = [
  [2026, 9, 24, 15, 30],
  [2026, 9, 20, 16, 35],
  [2026, 2, 8, 2, 30], // New York: never comes
  [2026, 2, 8, 1, 59],
  [2026, 2, 8, 3, 0],
  [2026, 10, 1, 1, 30], // New York: comes twice
  [2026, 10, 1, 0, 59],
  [2026, 10, 1, 2, 0],
  [2026, 2, 29, 2, 30], // Stockholm: never comes
  [2026, 9, 25, 2, 30], // Stockholm: comes twice
  [2026, 9, 4, 2, 15], // Lord Howe: half an hour
  [2026, 3, 5, 1, 45],
  [2011, 11, 30, 12, 0], // Apia: the day that never came
  [2011, 11, 29, 23, 59],
  [2011, 11, 31, 0, 0],
  [0, 0, 1, 0, 0],
  [26, 9, 20, 16, 35],
  [99, 11, 31, 23, 59],
  [100, 0, 1, 0, 0],
  [1969, 11, 31, 23, 59],
  [1970, 0, 1, 0, 0],
  [2026, -1, 20, 16, 35],
  [2026, 12, 20, 16, 35],
  [2026, 98, 99, 99, 99],
  [2026, 1, 0, 0, 0],
  [2026, 1, 30, 24, 60],
  [9999, 11, 31, 23, 59],
  [1900, 0, 1, 0, 0],
  [1883, 10, 18, 12, 0],
  [1600, 5, 15, 12, 0],
];
for (let i = 0; i < 200; i++) {
  LOCAL_DATES.push([1950 + r.int(120), r.int(12), 1 + r.int(28), r.int(24), r.int(60)]);
}

const TIMES = [
  0,
  -1,
  1,
  1791828192345,
  1791828192345.9,
  -1791828192345.9,
  8.64e15,
  -8.64e15,
  8.64e15 + 1,
  253402300799999,
  253402300800000,
  -62167219200000,
  -62167219200001,
  -62198755200000,
  951782400000,
  1e12,
  1.5,
  -0.5,
  NaN,
  Infinity,
  ...Array.from({ length: 150 }, () => Math.floor((r.next() - 0.3) * 4e12)),
];

function inZone<T>(zone: string, run: () => T): T {
  process.env.TZ = zone;
  return run();
}

const iso = (t: number) => {
  try {
    return new Date(t).toISOString();
  } catch {
    return null;
  }
};

const dates = ZONES.map((zone) =>
  inZone(zone, () => ({
    zone,
    // (Only the curated strings in every zone; the random ones in the first two.)
    parse: (zone === ZONES[0] || zone === ZONES[1] ? [...DATE_STRINGS, ...randomStrings] : DATE_STRINGS).map((s) => [
      s,
      String(Date.parse(s)),
    ]),
    local: LOCAL_DATES.map((d) => [d, String(new Date(d[0], d[1], d[2], d[3], d[4]).getTime())]),
    fields: TIMES.map((t) => {
      const d = new Date(t);
      return [
        String(t),
        Number.isNaN(d.getTime()) ? null : [d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(), d.getMinutes()],
      ];
    }),
  })),
);

// ---- path ----
const PATHS = [
  "",
  ".",
  "..",
  "/",
  "\\",
  "//",
  "\\\\",
  "a",
  "a/b",
  "a\\b",
  "a/b/",
  "a//b",
  "./a",
  "../a",
  "a/..",
  "a/../..",
  "a/./b/../c",
  "/a/b",
  "/a/../..",
  "\\a\\b",
  "C:",
  "c:",
  "C:\\",
  "C:/",
  "C:a",
  "C:..",
  "C:\\a\\b",
  "C:/a/b/",
  "C:\\a\\..\\..\\b",
  "c:\\A\\B",
  "D:\\x",
  "D:x",
  "\\\\server\\share",
  "\\\\server\\share\\",
  "\\\\server\\share\\a\\b",
  "//server/share/a",
  "\\\\server",
  "\\\\server\\",
  "\\\\\\server\\share",
  "\\\\.\\C:\\a",
  "\\\\?\\C:\\a",
  "a:b",
  "a:b/c",
  "./C:",
  "x/C:/y",
  "C:\\Users\\player\\Documents\\Brawl Online",
  "C:\\Users\\player\\Documents\\Brawl Online\\",
  "C:\\Users\\player\\Documents\\Brawl Online\\2026-10",
  "C:\\Users\\player\\Documents\\Brawl Online (2)",
  "C:\\USERS\\PLAYER\\documents\\brawl online\\2026-10\\a.brep",
  "C:\\Users\\Ä\\İstanbul\\ΣΑΣ",
  "c:\\users\\ä\\i̇stanbul\\σας\\x",
  "/Documents/Brawl Online 🎮",
  "/Games/Brawl Online/Replays",
  "/home/p/.config/Brawl Online/User/Replays",
  "/home/p/.config/Brawl Online/User",
  "a.brep",
  "a.BREP",
  ".brep",
  "a.",
  "a..",
  "a.b.c",
  "dir.x/file",
  "dir.x\\file",
  "dir/.hidden",
  "dir/..",
  "dir/a.brep/",
  "dir\\a.brep\\\\",
  "C:a.brep",
  "C:.brep",
  "2026-10-20 1635 Room G1 - a (Mario) vs b (Link).brep",
  "C:\\r\\2026-10-20 1635 Room G1.brep",
  "/r/2026-10-20 1635 Room G1.brep",
];
const pathPairs: [string, string][] = [];
for (let i = 0; i < 400; i++) {
  pathPairs.push([r.pick(PATHS), r.pick(PATHS)]);
}
const pathLists: string[][] = [];
for (let i = 0; i < 400; i++) {
  pathLists.push(Array.from({ length: 1 + r.int(4) }, () => r.pick(PATHS)));
}
const drives: Record<string, string | null> = {};
for (const letter of "CDEcd") {
  drives[`${letter}:`] = process.env[`=${letter}:`] ?? null;
}
const flavors = (["win32", "posix"] as const).map((name) => {
  const p = path[name];
  return {
    flavor: name,
    cwd: p.resolve(""),
    drives,
    one: PATHS.map((x) => [x, p.normalize(x), p.isAbsolute(x), p.extname(x), p.basename(x), p.resolve(x)]),
    pairs: pathPairs.map(([a, b]) => [a, b, p.relative(a, b)]),
    lists: pathLists.map((list) => [list, p.join(...list), p.resolve(...list)]),
  };
});

// ---- JSON.parse ----
const JSON_TEXTS = [
  "1",
  "-1",
  "0",
  "-0",
  "1.5",
  "1e5",
  "1E+5",
  "1e-5",
  "1e400",
  "-1e400",
  "123456789012345678901234567890",
  "0.1",
  "5e-324",
  "1e-400",
  "01",
  "1.",
  ".1",
  "+1",
  "0x1",
  "1e",
  "1e+",
  "--1",
  "- 1",
  "Infinity",
  "NaN",
  "undefined",
  "true",
  "false",
  "null",
  "tru",
  "nulll",
  "True",
  '""',
  '"a"',
  '"\\n\\t\\r\\b\\f\\/\\\\\\""',
  '"\\u00e9\\u202E\\uD83D\\uDE00"',
  '"\\ud83d"',
  '"\\ude00\\ud83d"',
  '"\\ud83dx"',
  '"\\ud83d\\u0041"',
  '"\\ud83d\\ud83d\\ude00"',
  '"\\x41"',
  '"\\u12"',
  '"\\u12G4"',
  '"a',
  "'a'",
  '"\t"',
  '"\n"',
  '"\u007f"',
  '"\u2028"',
  '"\u0000"',
  "[]",
  "[1]",
  "[1,2]",
  "[1,]",
  "[,1]",
  "[1 2]",
  "[",
  "]",
  "[[]]",
  "[[[[[[[[[[[[1]]]]]]]]]]]]",
  "{}",
  '{"a":1}',
  '{"a":1,"b":[true,{"c":null}]}',
  '{"a":1,}',
  "{a:1}",
  '{"a"}',
  '{"a":}',
  '{"a":1 "b":2}',
  '{"a":1,"a":2}',
  '{"__proto__":1,"a":2}',
  " 1 ",
  "\t\r\n1\n",
  "\u00a01",
  "\ufeff1",
  "1\u000b",
  "1 2",
  "1,",
  "",
  " ",
  `${"[".repeat(3000)}${"]".repeat(3000)}`,
  `${"[".repeat(3000)}${"]".repeat(2999)}`,
  `${'{"k":'.repeat(3000)}{}${"}".repeat(3000)}`,
  `${'[{"k":'.repeat(2000)}1${"}]".repeat(2000)}`,
  `${'[{"k":'.repeat(2000)}${"}]".repeat(2000)}`,
  `{"a":${"[".repeat(20)}"deep"${"]".repeat(20)},"b":2}`,
];
// Depth is kept only so far on the Rust side: an answer says what is at up to 6 levels.
const shallow = (v: unknown, depth = 0): unknown => {
  if (Array.isArray(v)) {
    return depth >= 6 ? "[...]" : v.map((x) => shallow(x, depth + 1));
  }
  if (v !== null && typeof v === "object") {
    return depth >= 6 ? "{...}" : Object.fromEntries(Object.entries(v).map(([k, x]) => [k, shallow(x, depth + 1)]));
  }
  if (typeof v === "number") {
    return { n: Object.is(v, -0) ? "-0" : String(v) };
  }
  return v;
};
const json = JSON_TEXTS.map((text) => {
  let output: unknown;
  try {
    output = { value: shallow(JSON.parse(text)) };
  } catch {
    output = { error: true };
  }
  return [text, output];
});

// ---- numbers ----
const NUMBERS = [
  0,
  -0,
  1,
  -1,
  0.5,
  40.5,
  12.345,
  1e21,
  1e20,
  1.2345678901234568e20,
  1.5e-7,
  1e-7,
  0.000001,
  0.1 + 0.2,
  1 / 3,
  2 / 3,
  100 / 3,
  5e-324,
  1.7976931348623157e308,
  2 ** 53 + 2,
  2 ** 53,
  0.1 * 3,
  29.000000000000004,
  16.666666666666668,
  Math.fround(0.1),
  Math.fround(12.3),
  Math.fround(99.99),
  4294967295,
  1e-6,
  1.234e-6,
  123e-20,
  1e300,
  -1e-300,
  ...Array.from({ length: 300 }, () => (r.next() - 0.5) * 10 ** (r.int(40) - 20)),
  ...Array.from({ length: 200 }, () => Math.fround(r.next() * 300)),
];
const ROUND = [
  0.5,
  -0.5,
  1.5,
  -1.5,
  2.5,
  -2.5,
  0.5 - 2 ** -54,
  -(0.5 - 2 ** -54),
  0.4,
  -0.4,
  -0,
  2 ** 52 - 0.5,
  2 ** 52 + 1,
  1e20,
  -1e20,
  123.456 * 100,
  1.005 * 100,
  2.675 * 100,
  ...Array.from({ length: 200 }, () => (r.next() - 0.5) * 2000),
];
const hypot: [number, number, string][] = [];
for (let x = -128; x <= 127; x += 1) {
  for (const y of [
    -128, -127, -100, -64, -41, -40, -37, -36, -29, -1, 0, 1, 24, 26, 28, 32, 36, 37, 40, 41, 80, 99, 127,
  ]) {
    hypot.push([x, y, String(Math.hypot(x, y))]);
  }
}

// ---- sort ----
const sorts: { items: number[]; order: number[] }[] = [];
for (let i = 0; i < 300; i++) {
  // Scores, some of them NaN or infinite, sorted best first as the highlights are.
  const n = i < 250 ? r.int(63) : 64 + r.int(200);
  const items = Array.from({ length: n }, () =>
    i < 250 && r.chance(0.15) ? r.pick([NaN, Infinity, -Infinity]) : Math.round(r.next() * 20) / 2,
  );
  const order = items.map((score, index) => ({ score, index })).sort((a, b) => b.score - a.score);
  sorts.push({
    items,
    order: order.map((x) => x.index),
  });
}

write({
  dates,
  iso: TIMES.map((t) => [String(t), iso(t)]),
  paths: flavors,
  json,
  numbers: NUMBERS.map((n) => [
    Buffer.from(new Float64Array([n]).buffer).toString("hex"),
    String(n),
    JSON.stringify(n),
  ]),
  round: ROUND.map((n) => [
    Buffer.from(new Float64Array([n]).buffer).toString("hex"),
    Object.is(Math.round(n), -0) ? "-0" : String(Math.round(n)),
  ]),
  hypot,
  sorts: sorts.map((s) => ({
    // (Infinity is written as a string: JSON has no word for it.)
    items: s.items.map((x) => (Number.isFinite(x) ? x : String(x))),
    order: s.order,
  })),
});
