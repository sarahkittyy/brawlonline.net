/* eslint-disable */
/**
 * `JSON.parse` and `JSON.stringify(value, null, 2)` of the launcher's JavaScript engine, for the
 * Rust port's test `js_json_golden` (crates/settings/src/js_json.rs): what electron-settings reads
 * the Settings file with and writes it with.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/settings/tests/golden/js_json.golden.ts | gzip -9 -n > src-tauri/crates/settings/tests/golden/js_json.json.gz
 *
 * (No text here has half a surrogate pair: the port's strings cannot hold one.)
 */
import { dec, enc, random } from "./support";

const settingsFile = JSON.stringify(
  {
    settings: {
      isoPath: "D:\\Games\\Brawl (USA).iso",
      matchOfflineSplit: true,
      inputDelay: -4,
      quickChat: ["ggs", "", "caf\u00e9 \ud83d\ude00"],
      inputDisplay: { enabled: true, x: 20.5, y: 760, width: 220 },
      themeColor: null,
    },
    accounts: { activeId: "u1", list: [{ id: "u1", lastActive: "2026-12-01T10:00:00.000Z" }] },
    modRoomGames: { "12345678": "pplus", abcdef01: "cobalt-1.35" },
    lastRunVersion: "0.2.48",
  },
  null,
  2,
);

const texts: string[] = [
  // What parses.
  "{}",
  "[]",
  " \t\r\n{ } \n",
  "null",
  "true",
  "false",
  "0",
  "-0",
  "-0.0",
  "0.0",
  "1",
  "-1",
  "1.5",
  "1e3",
  "1E3",
  "1e+3",
  "1e-3",
  "1.25e2",
  "123456789",
  "1234567890",
  "12345678901234567890",
  "9007199254740993",
  "0.1",
  "0.30000000000000004",
  "1e21",
  "1e-7",
  "123456789012345680000",
  "1e999",
  "-1e999",
  "1e-999",
  "5e-324",
  "1.7976931348623157e308",
  "4.35",
  "0.000001",
  "100",
  '""',
  '"a"',
  '"\\"\\\\\\/\\b\\f\\n\\r\\t"',
  '"\\u0041\\u00e9\\u20ac"',
  '"\\ud83d\\ude00"',
  '"caf\u00e9 \ud83d\ude00 \u2028\u2029"',
  '"\\u0000\\u001f\\u007f"',
  '"\u007f"',
  '{"a":1,"a":2}',
  '{"b":1,"a":2,"b":3}',
  '{"b":1,"10":2,"2":3,"a":4,"01":5,"4294967294":6,"4294967295":7,"-1":8,"1.5":9,"0":10}',
  '{"__proto__":1}',
  '{"__proto__":{"a":1},"b":2}',
  '{"constructor":1,"toString":2,"hasOwnProperty":3}',
  '{"$ppo":"undefined"}',
  '{"a":{"$ppo":"date","v":5}}',
  '{"":1," ":2}',
  "[1,2,[3,[4,[]]],{}]",
  '[null,true,false,"x",1.5,{"a":[]}]',
  '{"a":[{"b":{"c":[1,{"d":null}]}}]}',
  "[-0,0,1e999,-1e999]",
  "\ufeff{}",
  "{}\ufeff",
  "\u00a0{}",
  // What does not.
  "",
  " ",
  "\n",
  "NaN",
  "Infinity",
  "-Infinity",
  "undefined",
  "[object Object]",
  " NaN",
  "NaN ",
  "[object Object] ",
  "nan",
  "{",
  "}",
  "[",
  "]",
  ":",
  ",",
  '"',
  "'a'",
  "{'a':1}",
  "{a:1}",
  '{"a"}',
  '{"a":}',
  '{"a":1,}',
  '{"a":1,,}',
  '{"a":1',
  '{"a":1 "b":2}',
  '{"a" 1}',
  '{"a":1}}',
  '{,"a":1}',
  "{1:2}",
  "{null:1}",
  "[1,]",
  "[,1]",
  "[1 2]",
  "[1",
  "[1,",
  "[1}",
  '{"a":[}',
  "[[]",
  "[]]",
  "{}{}",
  "{} x",
  "1 2",
  "1,",
  "tru",
  "true1",
  "truE",
  "trux",
  "t",
  "tr ue",
  "fals",
  "falsy",
  "nul",
  "nul1",
  'nul"',
  "nulL",
  "n\u00e9",
  "\u00e9",
  "\u20ac",
  "\ud83d\ude00",
  "-",
  "-a",
  "- 1",
  "--1",
  "+1",
  "01",
  "00",
  "-01",
  "0x10",
  "1.",
  "1.e3",
  ".5",
  "1e",
  "1e+",
  "1e-",
  "1ee",
  "1.5.5",
  "1-",
  "1+",
  "0-",
  "0e",
  "0.",
  "-0.",
  "1a",
  "1 a",
  "12345678901234567890x",
  '"abc',
  '"abc\\',
  '"abc\\x"',
  '"abc\\u12"',
  '"abc\\u12G4"',
  '"abc\\u"',
  '"a\nb"',
  '"a\tb"',
  '"a\u0000b"',
  '"\\\u00e9"',
  '"\\\u20ac"',
  '["a\nb"]',
  '{"a\nb":1}',
  "\n\n  {\n  \"a\": x\n}",
  "\r\n\r\n  [1,\r\n  x]",
  "\r\r\n\n[\rx]",
  "[1,\n2,\n3,\n4,\n5,\n6,\n7,\n8,\n9,\n10 11]",
  "012345678901234567890",
  "[0,1,2,3,4,5,6,7,8,9,x,1,2,3,4,5,6,7,8,9]",
  "[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,x]",
  "x[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15]",
  "[0,1,2,x,4,5,6,7,8,9,10,11,12,13,14,15]",
  "[0,1,2,3,4,5,6,7,8,x]",
  "[0,1,2,3,4,5,6,7,8,9x]",
  "[0,1,2,3,4,5,6,7,8,9,x]",
  "[0,1,2,3,4,5,6,7,8,9,1x]",
  "[\"caf\u00e9 \ud83d\ude00 caf\u00e9 \ud83d\ude00\", \u00e9, 1, 2, 3, 4, 5, 6]",
  "<html><body>502 Bad Gateway</body></html>",
  "\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000\u0000",
  "\u0000",
];

// A Settings file cut short at every length (a write that did not finish), and with one character
// replaced at places chosen with a seed.
texts.push(settingsFile);
for (let length = 1; length < settingsFile.length; length += 4) {
  texts.push(settingsFile.slice(0, length));
}
const rng = random(20261214);
const replacements = ["x", '"', "{", "}", "[", "]", ",", ":", " ", "\n", "\\", "0", "-", ".", "e", "\u0000", "\u00e9", "t", "n"];
for (let i = 0; i < 200; i++) {
  const at = rng.int(settingsFile.length);
  texts.push(settingsFile.slice(0, at) + rng.pick(replacements) + settingsFile.slice(at + 1));
}
for (let i = 0; i < 60; i++) {
  const at = rng.int(settingsFile.length);
  texts.push(settingsFile.slice(0, at) + rng.pick(replacements) + settingsFile.slice(at));
}

const halfPair = /[\ud800-\udbff](?![\udc00-\udfff])|(?<![\ud800-\udbff])[\udc00-\udfff]/;
const parse = [...new Set(texts)]
  .filter((text) => !halfPair.test(text))
  .map((text) => {
    try {
      const value = JSON.parse(text);
      return { text, value: enc(value), pretty: JSON.stringify(value, null, 2) };
    } catch (err) {
      if (!(err instanceof SyntaxError)) {
        throw err;
      }
      return { text, error: err.message };
    }
  })
  // (A message can show a piece of the text that ends inside a pair.)
  .filter((c) => !("error" in c) || !halfPair.test(c.error as string));

const values: unknown[] = [
  undefined,
  null,
  true,
  0,
  -0,
  NaN,
  Infinity,
  -Infinity,
  1e21,
  1e-7,
  0.000001,
  123456789012345680000,
  5e-324,
  -1.5,
  4294967296,
  2 ** 53,
  "",
  "a\"b\\c/d\b\f\n\r\t\u0000\u001f\u007f\u00e9\u2028\u2029\ud83d\ude00",
  new Date(0),
  new Date(1765630800123),
  new Date(-1),
  new Date(NaN),
  new Date(8.64e15),
  new Date(-62198755200000),
  new Date(253402300800000),
  new Date(951782400000),
  new Date(1709251199999),
  [],
  {},
  [undefined],
  [undefined, null, NaN, new Date(5)],
  { a: undefined },
  { a: undefined, b: undefined },
  { a: undefined, b: 1, c: undefined },
  { a: [], b: {}, c: [[]], d: [{}], e: { f: {} } },
  { a: { b: { c: { d: [1, [2, [3, { e: null }]]] } } } },
  { b: 1, 10: 2, 2: 3, a: 4 },
  { "": 1, "a b": 2, 'q"': 3, "\n": 4 },
  { lastActive: new Date(1765630800000), list: [{ lastActive: new Date(1765630800001) }] },
  { v: -0, w: [-0, 1.0, 100, 1e3, 1.5e300] },
  { $ppo: "mine", a: 1 },
  { a: { $ppo: "undefined", b: 2 } },
  [[1, 2], [3], [], [[], [4]]],
  { a: "x".repeat(200) },
];

const stringify = values.map((value) => {
  const pretty = JSON.stringify(value, null, 2);
  return { value: enc(value), pretty: pretty === undefined ? null : pretty, again: JSON.stringify(dec(enc(value)), null, 2) ?? null };
});
for (const s of stringify) {
  if (s.pretty !== s.again) {
    throw new Error(`the bridge's form loses something of ${s.pretty}`);
  }
}

const lines = (list: unknown[]) => list.map((c) => JSON.stringify(c)).join(",\n");
console.log(
  `{"parse":[\n${lines(parse)}\n],"stringify":[\n${lines(stringify.map(({ value, pretty }) => ({ value, pretty })))}\n]}`,
);
