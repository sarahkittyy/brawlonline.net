/* eslint-disable */
/**
 * lodash's `set` and `merge` as the launcher has them (node_modules/lodash), for the Rust port's
 * test `lodash_golden` (crates/settings/src/lodash.rs): `set(object, path, value)` is how a change
 * gets into the stored settings, `merge({}, defaults, stored)` is `SettingsManager.get()`.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/settings/tests/golden/lodash.golden.ts | gzip -9 -n > src-tauri/crates/settings/tests/golden/lodash.json.gz
 *
 * Left out, because the port's values cannot show them or the original breaks on them: a path
 * through a member of Object.prototype (`toString.x` sets a property on the built-in function), an
 * index past a million, an array's `length` set to something that is not a length.
 */
import merge from "lodash/merge";
import set from "lodash/set";

import { dec, enc, random } from "./support";

const rng = random(20261214);

const parse = (text: string) => JSON.parse(text);

// ---- set ----

const bases: string[] = [
  "{}",
  '{"settings":{"isoPath":null,"potatoMode":false,"quickChat":["a","b"],"inputDisplay":{"enabled":false,"x":20}},"accounts":{"activeId":null,"list":[]},"lastRunVersion":"0.2.48"}',
  '{"settings":5,"accounts":"text","a":null,"b":true,"list":[1,2,3],"a.b":1,"x":{"y.z":2,"":3},"":{"":4}}',
  '{"settings":[],"a":[[1],{"b":[]}],"0":"zero","b":{"0":"x","c":{"d":{"e":1}}}}',
  "[]",
  '[1,{"a":2},[3]]',
  "5",
  '"text"',
  "null",
  '{"a":{"b":0},"c":-0,"d":[0,-0]}',
];

const paths: string[] = [
  "settings.isoPath",
  "settings.potatoMode",
  "settings.quickChat",
  "settings.inputDisplay.x",
  "settings.new.deep.er",
  "settings",
  "accounts",
  "lastRunVersion",
  "modRoomGames",
  "a",
  "a.b",
  "a.b.c",
  "a..b",
  ".a",
  "a.",
  ".",
  "..",
  "",
  "a[0]",
  "a[0].b",
  "a[1].b[2]",
  "a.0",
  "a.01",
  "a.-1",
  "a[-1]",
  "a[1.5]",
  "a[]",
  "a[].b",
  "a[x]",
  'a["b.c"]',
  "a['b.c'].d",
  'a["b\\"c"]',
  "a['b\\\\c']",
  'a["unclosed',
  "a[0",
  "a]b",
  "a b",
  "a-b",
  "caf\u00e9",
  "caf\u00e9.\ud83d\ude00",
  "list.1",
  "list[5]",
  "list.x",
  "list.length",
  "0",
  "1",
  "[1]",
  "[1].a",
  "[2][0]",
  "0.a",
  "b.0",
  "b[1]",
  "b.c.d.e.f",
  "x.y.z",
  "x[y.z]",
  "x['y.z']",
  "__proto__",
  "__proto__.x",
  "constructor",
  "constructor.x",
  "a.constructor",
  "a.prototype.x",
  "prototype",
  "settings.__proto__",
  "settings.toString",
  "toString",
  "hasOwnProperty",
  "c",
  "d[1]",
  "a.b.10",
  "10",
  "2",
];

const setValues: unknown[] = [true, null, undefined, "text", 0, -0, NaN, 1.5, [], {}, [1, [2]], { a: { b: 1 }, c: undefined }, new Date(1765630800000)];

const setCases: unknown[] = [];
for (const base of bases) {
  for (const path of paths) {
    for (const value of [setValues[rng.int(setValues.length)]]) {
      if (path === "list.length" && !(typeof value === "number" && Number.isInteger(value) && value >= 0)) {
        continue;
      }
      const object = parse(base);
      const before = enc(object);
      const result = set(object, path, value);
      const pretty = JSON.stringify(result, null, 2);
      setCases.push({ object: before, path, value: enc(value), result: enc(result), pretty: pretty ?? null });
    }
  }
}
setCases.push(
  ...[2, 0, 5].map((length) => {
    const object = parse('{"list":[1,2,3]}');
    const result = set(object, "list.length", length);
    return { object: enc(parse('{"list":[1,2,3]}')), path: "list.length", value: length, result: enc(result), pretty: JSON.stringify(result, null, 2) };
  }),
);
if ((Object.prototype as any).x !== undefined || (Object.prototype.toString as any).x !== undefined) {
  throw new Error("a case changed Object.prototype");
}

// ---- merge ----

const defaults = {
  accounts: { activeId: null, list: [] },
  settings: {
    isoPath: null,
    rootSlpPath: "C:\\Users\\p\\Documents\\Brawl Online",
    enableMusic: true,
    extraSlpPaths: [],
    inputDelay: 0,
    lastOnlineInputDelay: null,
    quickChat: ["ggs", "brb", "good luck", "one more"],
    inputDisplay: { enabled: false, x: 20, y: 760, width: 220 },
    clipHotkeys: [],
    themeColor: null,
  },
};

const stored: string[] = [
  "{}",
  '{"settings":{}}',
  '{"settings":{"matchOfflineSplit":true,"isoPath":"D:\\\\Brawl.iso","enableMusic":false,"unknown":1},"lastRunVersion":"0.2.48","accounts":{"activeId":"u1","list":[{"id":"u1","lastActive":"2026-12-01T10:00:00.000Z"}]}}',
  '{"lastRunVersion":"0.2.48","settings":{"themeColor":"#ff0000","inputDelay":-4},"modRoomGames":{"abc":"pplus","12345678":"cobalt","99":"x"},"modBuilds":[{"hash":"a","parts":{"sdCard":null}}]}',
  '{"settings":{"quickChat":["x"]}}',
  '{"settings":{"quickChat":["x",null,"",5,"e","f"]}}',
  '{"settings":{"quickChat":[]}}',
  '{"settings":{"quickChat":{"0":"zero","1":"one","x":"named"}}}',
  '{"settings":{"quickChat":{"length":2}}}',
  '{"settings":{"quickChat":{"length":6,"5":"six"}}}',
  '{"settings":{"quickChat":"text"}}',
  '{"settings":{"quickChat":null,"inputDisplay":null,"rootSlpPath":null,"enableMusic":null}}',
  '{"settings":{"inputDisplay":{"enabled":true}}}',
  '{"settings":{"inputDisplay":{"width":300,"extra":{"a":1},"x":null}}}',
  '{"settings":{"inputDisplay":[1,2]}}',
  '{"settings":{"inputDisplay":5,"isoPath":{"a":1},"themeColor":["x"],"extraSlpPaths":{"a":1},"clipHotkeys":[{"buttons":112,"since":0},{"buttons":16,"since":1765630800000}]}}',
  '{"settings":[]}',
  '{"settings":[1,2]}',
  '{"settings":"text"}',
  '{"settings":null}',
  '{"settings":5,"accounts":true}',
  '{"accounts":{"list":[{"id":"u1"},{"id":"u2"}]}}',
  '{"accounts":[]}',
  '{"accounts":{"activeId":"u1","list":{"0":{"id":"u1"}}}}',
  '{"__proto__":1,"settings":{"__proto__":"x"}}',
  '{"__proto__":{"polluted":true},"settings":{"__proto__":{"polluted":true},"a":1}}',
  '{"constructor":1,"toString":{"a":1},"valueOf":[1],"settings":{"constructor":{"a":1},"hasOwnProperty":null}}',
  '{"2":"two","settings":{"10":"ten","2":"two","b":1,"1":"one"},"1":"one","a":0}',
  '{"settings":{"inputDelay":-0,"lastOnlineInputDelay":0}}',
  '{"$ppo":"x","settings":{"$ppo":"undefined"}}',
];

const mergeCases: unknown[] = [];
const addMerge = (sources: unknown[]) => {
  const before = sources.map(enc);
  const result = merge({}, ...sources);
  if ((Object.prototype as any).polluted !== undefined) {
    throw new Error("a case changed Object.prototype");
  }
  mergeCases.push({ sources: before, result: enc(result), pretty: JSON.stringify(result, null, 2) });
};
for (const text of stored) {
  addMerge([defaults, parse(text)]);
}
// What only the running launcher's copy can hold: undefined, a Date, NaN.
addMerge([defaults, { settings: { themeColor: undefined, isoPath: undefined, added: undefined }, pendingUpdateVersion: undefined }]);
addMerge([defaults, { accounts: { activeId: "u1", list: [{ id: "u1", lastActive: new Date(1765630800000) }] } }]);
addMerge([defaults, { settings: { inputDelay: NaN, lastOnlineInputDelay: -0, quickChat: [undefined, "b", undefined, undefined, undefined, "f"] } }]);
addMerge([defaults, { settings: { clipHotkeys: [undefined, { buttons: 16, since: undefined }], extraSlpPaths: [undefined] } }]);
addMerge([defaults, { settings: { themeColor: new Date(5), inputDisplay: new Date(6), quickChat: new Date(7) } }]);
addMerge([defaults]);
addMerge([]);
// (A text as a source is not there: lodash takes its characters as properties, and the stored
// settings the manager merges are always an object.)
addMerge([defaults, 5, null, undefined, true, [1, 2]]);
addMerge([[1, { a: 1 }], [undefined, { b: 2 }, 3]]);

// Any two (or three) values over each other, from a seed.
const keys = ["a", "b", "c", "0", "1", "2", "10", "x y"];
function anyValue(depth: number): unknown {
  const kind = rng.int(depth > 2 ? 7 : 11);
  switch (kind) {
    case 0:
      return null;
    case 1:
      return rng.next() < 0.5;
    case 2:
      return rng.pick([0, 1, -1, 1.5, -0, 1e21]);
    case 3:
      return rng.pick(["", "a", "text"]);
    case 4:
      return undefined;
    case 5:
      return rng.next() < 0.3 ? new Date(rng.int(2000000000) * 1000) : rng.pick(["x", 2]);
    case 6:
      return rng.pick([[], {}]);
    case 7:
    case 8: {
      const list: unknown[] = [];
      const length = rng.int(4);
      for (let i = 0; i < length; i++) {
        list.push(anyValue(depth + 1));
      }
      return list;
    }
    default: {
      const object: Record<string, unknown> = {};
      const length = rng.int(5);
      for (let i = 0; i < length; i++) {
        object[rng.pick(keys)] = anyValue(depth + 1);
      }
      return object;
    }
  }
}
function anyObject(): Record<string, unknown> {
  const object: Record<string, unknown> = {};
  const length = 1 + rng.int(5);
  for (let i = 0; i < length; i++) {
    object[rng.pick(keys)] = anyValue(0);
  }
  return object;
}
for (let i = 0; i < 500; i++) {
  addMerge(i % 5 === 0 ? [anyObject(), anyObject(), anyObject()] : [anyObject(), anyObject()]);
}

// Each case must survive the trip the Rust test makes it take.
for (const c of mergeCases as any[]) {
  const again = JSON.stringify(merge({}, ...c.sources.map(dec)), null, 2);
  if (again !== c.pretty) {
    throw new Error(`the bridge's form loses something of ${JSON.stringify(c.sources)}`);
  }
}

console.log(`{"set":[\n${setCases.map((c) => JSON.stringify(c)).join(",\n")}\n],"merge":[\n${mergeCases.map((c) => JSON.stringify(c)).join(",\n")}\n]}`);
