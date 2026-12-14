/* eslint-disable no-console, no-bitwise, @typescript-eslint/no-explicit-any */
/**
 * catalog.ts over many catalogs: the published one (catalog_real.json, as the site served it on
 * 2026-12-14), cards-only games and older releases made from it, and catalogs made wrong one field
 * at a time (missing, null, the wrong type, numbers as text, out of bounds, blank, padded with
 * JavaScript's white space, odd unicode), duplicate and odd ids, huge lists, and texts that are
 * not JSON. Each case has the text given, the base, and what parseCatalog (its games or its
 * error's message), parseCatalogIcons and parseCatalogHome answered, as JSON.stringify writes
 * them (key order kept); then catalogGameName and the two constants.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_games/tests/golden/catalog.golden.ts src-tauri/crates/dolphin_games/tests/golden/catalog.json.gz
 */
import fs from "fs";
import path from "path";
import zlib from "zlib";

import {
  CATALOG_AHEAD_LEVEL,
  CATALOG_FORMAT,
  catalogGameName,
  parseCatalog,
  parseCatalogHome,
  parseCatalogIcons,
} from "../../../../../src/dolphin/games/catalog";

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
  };
}

const r = rng(20261214);
const realText = fs.readFileSync(path.join(__dirname, "catalog_real.json"), "utf8");
const real = JSON.parse(realText);
const clone = <T>(v: T): T => JSON.parse(JSON.stringify(v));

const SITE = "https://brawlonline.net/downloads/games/catalog.json";
const BASES = [
  SITE,
  "http://127.0.0.1:8787/catalog.json",
  "https://brawlonline.net/downloads/games/",
  "https://brawlonline.net",
  "file:///C:/store/catalog.json",
  "not a url",
  "https://xn--brwl-0qa.example/a/b/c.json?x=1#y",
];

type Case = { name: string; json: string; base: string };
const cases: Case[] = [];
const add = (name: string, json: string, base = SITE) => cases.push({ name, json, base });
const addValue = (name: string, value: unknown, base = SITE) => add(name, JSON.stringify(value), base);
const one = (game: unknown, more: Record<string, unknown> = {}) => ({ format: 1, games: [game], ...more });

// --- the published catalog, as it is, from every base.
for (const base of BASES) {
  add(`real from ${base}`, realText, base);
}

// --- games to make wrong: the published ones, a cards-only game and a game of each kind of download.
const templates: Record<string, any> = {};
for (const game of real.games) {
  templates[`${game.id}@${game.release}`] = game;
}
for (const block of real.ahead ?? []) {
  for (const game of block.games ?? []) {
    templates[`ahead${block.level}:${game.id}@${game.release}`] = game;
  }
}
const cobalt = real.games.find((g: any) => g.id === "cobalt-x" && g.releases);
const cardOnly = {
  id: "card-only-mod",
  name: "Card Only",
  release: "2.0",
  disc: "RSBE01",
  tagline: "Only an SD card",
  cardCodes: { gct: "/Project+/codes/RSBE01.gct", config: "/Project+/config.txt" },
  card: {
    bytes: 2147483648,
    root: "a".repeat(64),
    index: { file: "card-only-mod/2.0/card.index", bytes: 1234, sha256: "b".repeat(64) },
    files: { file: "card-only-mod/2.0/card.files", bytes: 4321, sha256: "c".repeat(64) },
    packs: [
      { file: "card-only-mod/2.0/files.pack.000", bytes: 1000 },
      { url: "https://cdn.example/files.pack.001", bytes: 2000 },
    ],
  },
  sources: [{ kind: "card", url: "https://example.org/sd.raw", bytes: 2147483648 }],
  releases: [
    {
      release: "1.0",
      cardCodes: { gct: "/Project+/codes/RSBE01.gct" },
      card: {
        bytes: 2147483648,
        files: { file: "card-only-mod/1.0/card.files", bytes: 99, sha256: "d".repeat(64) },
        packs: [{ file: "card-only-mod/1.0/files.pack.000", bytes: 5 }],
        download: 3,
      },
    },
    {
      release: "0.9",
      launcher: { name: "Old.elf", file: "card-only-mod/0.9/launcher.bin", bytes: 77, sha256: "e".repeat(64) },
      card: {
        bytes: 1073741824,
        root: "f".repeat(64),
        files: { file: "card-only-mod/0.9/card.files", bytes: 98, sha256: "0".repeat(64) },
        packs: [],
      },
    },
  ],
};
templates.cardOnly = cardOnly;
const zipOnly = {
  id: "zip-only",
  name: "Zip Only",
  release: "1",
  disc: "RSBE01",
  art: { url: "https://example.org/art.png", cover: true },
  launcher: { name: "Launcher.ELF", bytes: 10, sha256: "1".repeat(64) },
  card: { bytes: 100, index: { file: "zip-only/1/card.index", bytes: 0, sha256: "2".repeat(64) } },
  sources: [
    {
      kind: "zip",
      url: "https://example.org/game.zip",
      bytes: 0,
      launcher: "dir/Launcher.ELF",
      card: "dir/sd.raw",
      downloadBytes: 0,
    },
    { kind: "card", url: "https://example.org/sd.raw", bytes: 100 },
    { kind: "tar", url: "https://example.org/game.tar", bytes: 5 },
  ],
};
templates.zipOnly = zipOnly;
const launcherAndCardFile = {
  id: "launcher-card-file",
  name: "Launcher And Card File",
  release: "3",
  disc: "R4QE01",
  launcher: { name: "x.dol", url: "https://store.example/x.dol", bytes: 64 * 1024 ** 2, sha256: "3".repeat(64) },
  card: {
    bytes: 4096,
    packedBytes: 0,
    parts: [],
    index: { url: "https://store.example/card.index", bytes: 64 * 1024 ** 2, sha256: "4".repeat(64) },
  },
  sources: [{ kind: "card", url: "https://example.org/sd.raw", bytes: 4096 }],
  save: {
    url: "https://store.example/save.bin",
    bytes: 64 * 1024 ** 2,
    sha256: "5".repeat(64),
    files: [
      { name: "banner.bin", bytes: 32 * 1024 ** 2 },
      { name: "rsbe-01_x.dat", bytes: 32 * 1024 ** 2 },
    ],
  },
};
templates.launcherAndCardFile = launcherAndCardFile;
const templateNames = Object.keys(templates);
for (const name of templateNames) {
  addValue(`template ${name}`, one(templates[name]));
}

/** Every path in `v` (keys and array indexes) under `at`. */
function paths(v: any, at: (string | number)[] = []): (string | number)[][] {
  const out: (string | number)[][] = [];
  if (Array.isArray(v)) {
    v.forEach((item, i) => {
      out.push([...at, i]);
      out.push(...paths(item, [...at, i]));
    });
  } else if (v && typeof v === "object") {
    for (const key of Object.keys(v)) {
      out.push([...at, key]);
      out.push(...paths(v[key], [...at, key]));
    }
  }
  return out;
}

const getAt = (v: any, p: (string | number)[]) => p.reduce((o, k) => o?.[k], v);
/** `v` with the value at `p` replaced (or deleted, `value` undefined); the text "<raw:...>" is written raw. */
function setAt(v: any, p: (string | number)[], value: unknown, del = false) {
  const copy = clone(v);
  const parent = getAt(copy, p.slice(0, -1));
  const key = p[p.length - 1];
  if (del) {
    if (Array.isArray(parent)) {
      parent.splice(key as number, 1);
    } else {
      delete parent[key];
    }
  } else {
    parent[key] = value;
  }
  return copy;
}
const rawText = (value: unknown) =>
  JSON.stringify(value).replace(/"<raw:([^>]*)>"/g, (_, raw) => raw.replace(/\\\\/g, "\\"));

const WS = ["\u00a0", "\ufeff", "\u2028", "\u3000", "\t", "\n", "\u180e", "\u200b", "\u0085"];
function variants(value: unknown): [string, unknown][] {
  const out: [string, unknown][] = [
    ["null", null],
    ["true", true],
    ["zero", 0],
    ["minus one", -1],
    ["empty text", ""],
    ["array", []],
    ["object", {}],
  ];
  if (typeof value === "string") {
    out.push(
      ["blank", "   "],
      ["padded", `  ${value}  `],
      ["padded ws", `${r.pick(WS)}${value}${r.pick(WS)}`],
      ["upper", value.toUpperCase()],
      ["accent", `${value}é`],
      ["emoji", `${value}\u{1f4a5}`],
      ["long", value.padEnd(2100, "x")],
      ["number", Number(value.length)],
      ["slash", `${value}/..`],
      ["colon", `a:${value}`],
    );
  } else if (typeof value === "number") {
    out.push(
      ["as text", String(value)],
      ["plus one", value + 1],
      ["fraction", value + 0.5],
      ["huge", value * 1024 ** 3 + 1],
      ["minus zero", "<raw:-0>"],
      ["exponent", "<raw:1e3>"],
      ["infinity", "<raw:1e999>"],
      ["unsafe", "<raw:9007199254740993>"],
      ["max card", 64 * 1024 ** 3],
      ["max card plus one", 64 * 1024 ** 3 + 1],
      ["max launcher plus one", 64 * 1024 ** 2 + 1],
    );
  } else if (Array.isArray(value)) {
    out.push(
      ["doubled", [...value, ...value]],
      ["first only", value.slice(0, 1)],
      ["reversed", [...value].reverse()],
      ["with null", [...value, null]],
      ["with text", ["x", ...value]],
    );
  } else if (value && typeof value === "object") {
    out.push(["text", "x"], ["one key", { x: 1 }]);
  } else if (typeof value === "boolean") {
    out.push(["false", false], ["text true", "true"], ["one", 1]);
  }
  return out;
}

// --- one field at a time, for every path of a template of each kind (of a list, its first and last entries).
const kinds = new Set<string>();
for (const name of templateNames) {
  const game = templates[name];
  const kind = JSON.stringify([
    !!game.launcher,
    !!game.sources,
    !!game.releases,
    !!game.card?.parts,
    !!game.card?.packs,
    !!game.save,
  ]);
  if (kinds.has(kind) && !["cardOnly", "zipOnly", "launcherAndCardFile"].includes(name)) {
    continue;
  }
  kinds.add(kind);
  const firstOrLast = (p: (string | number)[]) =>
    p.every((k, i) => typeof k !== "number" || k === 0 || k === getAt(game, p.slice(0, i)).length - 1);
  for (const p of paths(game).filter(firstOrLast)) {
    const label = `${name} ${p.join(".")}`;
    addValue(`${label} deleted`, one(setAt(game, p, undefined, true)));
    for (const [what, value] of variants(getAt(game, p))) {
      add(`${label} ${what}`, rawText(one(setAt(game, p, value))));
    }
  }
}

// --- ids and names.
const idBase = clone(templates.zipOnly);
for (const id of [
  "vbrawl",
  "rex-raturdays-te",
  "a",
  "0",
  "-a",
  "a-",
  "a_b",
  "a.b",
  "A",
  " spaced ",
  "with space",
  "x".repeat(40),
  "x".repeat(41),
  "é",
  "ａ",
  "\u{1d41a}",
  "a\u0000",
  "pplus",
  "constructor",
  "__proto__",
  "hasOwnProperty",
  "1e3",
  "１",
]) {
  addValue(`id ${JSON.stringify(id)}`, one({ ...idBase, id }));
  addValue(`id ${JSON.stringify(id)} name vBrawl`, one({ ...idBase, id, name: "vBrawl" }));
}
for (const name of ["x".repeat(80), "x".repeat(81), " n ", "\u{1f600}".repeat(40), "\u{1f600}".repeat(41), "\ufeffN"]) {
  addValue(`name ${name.length}`, one({ ...idBase, name }));
}
for (const disc of ["RSBE01", "rsbe01", "RSBE0", "RSBE011", " RSBE01 ", "RSBE-1", "ＲSBE01"]) {
  addValue(`disc ${disc}`, one({ ...idBase, disc }));
}
for (const name of [
  "a.elf",
  "a.dol",
  "a.ELF",
  "a.Dol",
  "a.elfx",
  "a.exe",
  "a/b.elf",
  "a\\b.elf",
  "a:b.elf",
  "a*.elf",
  "a?.elf",
  'a".elf',
  "a<.elf",
  "a>.elf",
  "a|.elf",
  ".elf",
  "x".repeat(116) + ".elf",
  "x".repeat(117) + ".elf",
]) {
  addValue(`launcher name ${name}`, one({ ...idBase, launcher: { ...idBase.launcher, name } }));
}

// --- addresses.
const urls = [
  "https://example.org/a",
  "http://example.org/a",
  "HTTPS://EXAMPLE.ORG/A",
  "ftp://example.org/a",
  "file:///C:/a",
  "javascript:alert(1)",
  "data:text/plain,x",
  "//cdn.example/a",
  "/abs/path",
  "rel/path",
  "../up/../../up",
  "./a b c",
  "a%20b",
  "?q=1",
  "#frag",
  "https://example.org:443/a",
  "http://example.org:80/a",
  "https://example.org:8080/a",
  "https://user:pass@example.org/a",
  "https://example.org/a?x=é&y=1",
  "https://ÉXAMPLE.org/ä",
  "https://xn--mnchen-3ya.de/",
  "https://münchen.de/",
  "https://[::1]/a",
  "https://127.1/a",
  "https://0x7f.0.0.1/a",
  "https://exa mple.org/a",
  "https:/example.org/a",
  "https:example.org/a",
  "https://example.org/\\back\\slash",
  "  https://example.org/padded  ",
  "https://example.org/a\tb",
  "https://example.org/\u{1f4a5}",
  "https://ex%41mple.org/",
  "https://example.org/%zz",
  "http://",
  "https://a..b/",
  "https://example.org/" + "x".repeat(1990),
  "https://example.org/" + "x".repeat(1981),
  "C:\\store\\a.bin",
  "\\\\server\\share\\a",
  "blob:https://example.org/x",
  "https://example.org/a#",
  "https://example.org?",
  "https://EXAMPLE.org./a",
  "https://example.org/%2e%2e/a",
  "https://example.org/./b/../c",
  "https://\u3002example.org/",
  "https://example.org:65536/",
  "https://example.org:0/",
];
for (const url of urls) {
  for (const base of [SITE, "file:///C:/store/catalog.json"]) {
    const game = clone(templates.launcherAndCardFile);
    game.launcher.url = url;
    game.card.index = { file: url, bytes: 1, sha256: "4".repeat(64) };
    game.sources = [{ kind: "card", url, bytes: 4096 }];
    game.art = { file: url };
    game.save.file = url;
    delete game.save.url;
    addValue(`url ${JSON.stringify(url)} from ${base}`, one(game, { icons: [{ card: "9".repeat(64), url }] }), base);
  }
  const both = clone(templates.zipOnly);
  both.card.index = { url: "  ", file: url, bytes: 1, sha256: "4".repeat(64) };
  addValue(`url blank then file ${JSON.stringify(url)}`, one(both));
}

// --- duplicates and order.
const z = templates.zipOnly;
addValue("same id twice, second release", { format: 1, games: [z, { ...z, release: "2" }] });
addValue("same id twice, first unreadable", {
  format: 1,
  games: [
    { ...z, disc: "bad" },
    { ...z, release: "2" },
  ],
});
addValue("ids spaced", {
  format: 1,
  games: [
    { ...z, id: " zip-only " },
    { ...z, id: "b-game" },
    { ...z, id: "a-game" },
  ],
});
addValue("ids spaced twice", {
  format: 1,
  games: [
    { ...z, id: "a-game", release: "1" },
    { ...z, id: " a-game", release: "2" },
    { ...z, id: "a-game ", release: "3" },
  ],
});
addValue("listed ids not readable, numbers", {
  format: 1,
  games: [{ ...z, id: 5 }, null, 3, "zip-only", [], { ...z, id: "c" }, { ...z, id: "b" }],
});
addValue("vbrawl and rex names", {
  format: 1,
  games: [
    { ...z, id: "vbrawl", name: "vBrawl" },
    { ...z, id: "rex-raturdays-te", name: "REX Raturdays TE" },
    { ...z, id: "rex", name: "REX" },
  ],
});

// --- ahead blocks.
const aheadGame = (id: string, release: string) => ({ ...z, id, release });
const aheadCases: [string, unknown][] = [
  ["none", undefined],
  ["null", null],
  ["object", { level: 1, games: [] }],
  ["text", "x"],
  ["levels 0 1 2 3", [0, 1, 2, 3].map((level) => ({ level, games: [aheadGame("zip-only", `ahead${level}`)] }))],
  ["levels 3 2 1 0", [3, 2, 1, 0].map((level) => ({ level, games: [aheadGame("zip-only", `ahead${level}`)] }))],
  [
    "same level twice",
    [
      { level: 1, games: [aheadGame("zip-only", "first")] },
      { level: 1, games: [aheadGame("zip-only", "second")] },
    ],
  ],
  [
    "odd levels",
    [
      { level: 2.5, games: [aheadGame("zip-only", "2.5")] },
      { level: "1", games: [aheadGame("zip-only", "text")] },
      { level: -1, games: [aheadGame("zip-only", "minus")] },
      { level: 1000001, games: [aheadGame("zip-only", "big")] },
      { level: null, games: [aheadGame("zip-only", "null")] },
      { games: [aheadGame("zip-only", "none")] },
      { level: 1, games: "x" },
      { level: 1, games: { 0: aheadGame("zip-only", "object") } },
      null,
      [],
      { level: 1, games: [null, 5, aheadGame("ahead-only", "1"), aheadGame("zip-only", "kept")] },
    ],
  ],
  ["nine blocks", Array.from({ length: 9 }, (_, i) => ({ level: 0, games: [aheadGame(`ahead-${i}`, `${i}`)] }))],
  ["unreadable ahead entry falls to games", [{ level: 2, games: [{ ...z, disc: "x" }] }]],
  ["ahead only games", [{ level: 2, games: [aheadGame("new-b", "1"), aheadGame("new-a", "1")] }]],
];
for (const [name, ahead] of aheadCases) {
  addValue(`ahead ${name}`, {
    format: 1,
    games: [z, { ...z, id: "other" }],
    ...(ahead === undefined ? {} : { ahead }),
  });
}

// --- the top level.
const topCases: [string, string][] = [
  ["empty games", '{"format":1,"games":[]}'],
  ["format text", '{"format":"1","games":[]}'],
  ["format 2", `{"format":2,"games":[${JSON.stringify(z)}]}`],
  ["format fraction", '{"format":1.5,"games":[]}'],
  ["format null", '{"format":null,"games":[]}'],
  ["format missing", '{"games":[]}'],
  ["format infinity", '{"format":1e999,"games":[]}'],
  ["format minus zero", '{"format":-0,"games":[]}'],
  ["games object", '{"format":1,"games":{}}'],
  ["games missing", '{"format":1}'],
  ["games null", '{"format":1,"games":null}'],
  ["array", "[]"],
  ["array of catalog", '[{"format":1,"games":[]}]'],
  ["text", '"catalog"'],
  ["number", "1"],
  ["null", "null"],
  ["true", "true"],
  ["empty", ""],
  ["spaces", "   "],
  ["open brace", "{"],
  ["trailing comma", '{"format":1,"games":[],}'],
  ["comment", '{"format":1,"games":[]} // x'],
  ["bom", '\ufeff{"format":1,"games":[]}'],
  ["leading ws", ' \n\t\r{"format":1,"games":[]}\n'],
  ["single quotes", "{'format':1,'games':[]}"],
  ["nan", '{"format":NaN,"games":[]}'],
  ["duplicate keys", `{"format":1,"games":[],"games":[${JSON.stringify(z)}]}`],
  ["duplicate keys back", `{"format":1,"games":[${JSON.stringify(z)}],"games":"x"}`],
  ["proto key", `{"__proto__":{"format":1},"format":1,"games":[${JSON.stringify(z)}]}`],
  ["deep", `{"format":1,"games":[],"x":${"[".repeat(5000)}${"]".repeat(5000)}}`],
  ["lone surrogate in an unread field", `{"format":1,"games":[],"x":"\\ud800"}`],
  [
    "lone surrogate in an id",
    `{"format":1,"games":[${JSON.stringify({ ...z, id: "a" }).replace('"a"', '"\\udc00"')}]}`,
  ],
  [
    "escapes",
    `{"format":1,"games":[${JSON.stringify({ ...z, name: "\u00e9\\u00e9\u{1f4a5}" }).replace(/\\\\/g, "\\")}]}`,
  ],
  ["control char", '{"format":1,"games":["\u0001"]}'],
  ["number forms", '{"format":1.0e0,"games":[]}'],
  ["leading zero", '{"format":01,"games":[]}'],
  ["unicode escape key", `{"form\\u0061t":1,"g\\u0061mes":[${JSON.stringify(z)}]}`],
  ["second value", '{"format":1,"games":[]} {}'],
];
for (const [name, json] of topCases) {
  add(`top ${name}`, json);
}

// --- huge lists.
const many = (n: number, f: (i: number) => unknown) => Array.from({ length: n }, (_, i) => f(i));
addValue("199 bad then one", { format: 1, games: [...many(199, () => ({})), z] });
addValue("200 bad then one", { format: 1, games: [...many(200, () => ({})), z] });
addValue("ahead pushes games past 200", {
  format: 1,
  games: [z],
  ahead: [{ level: 1, games: many(200, (i) => ({ ...z, id: `g${i}` })) }],
});
addValue("250 games", { format: 1, games: many(250, (i) => ({ ...z, id: `g-${(i * 7919) % 250}` })) });
for (const n of [0, 1, 255, 256, 257]) {
  const parts = many(n, (i) => ({ file: `p.${i}`, bytes: i }));
  const game = {
    ...templates.launcherAndCardFile,
    card: { ...templates.launcherAndCardFile.card, parts, packedBytes: (n * (n - 1)) / 2 },
  };
  addValue(`${n} parts`, one(game));
  const packs = many(n, (i) => ({ file: `k.${i}`, bytes: i }));
  addValue(`${n} packs`, one({ ...cardOnly, card: { ...cardOnly.card, packs } }));
}
for (const n of [8, 9, 20]) {
  addValue(
    `${n} sources`,
    one({
      ...zipOnly,
      sources: many(n, (i) => ({
        kind: i % 3 === 2 ? "card" : "zip",
        url: `https://e.example/${i}`,
        bytes: i % 3 === 2 ? 100 : i,
        launcher: `l${i}`,
        card: `c${i}`,
        downloadBytes: i,
      })),
    }),
  );
}
for (const n of [63, 64, 65, 70]) {
  addValue(
    `${n} releases`,
    one({
      ...cobalt,
      releases: many(n, (i) => ({
        ...cobalt.releases[0],
        release: i === 3 ? cobalt.release : `r${n - i}`,
      })),
    }),
  );
}
addValue(
  "releases repeated",
  one({ ...cobalt, releases: [cobalt.releases[0], cobalt.releases[0], { ...cobalt.releases[0], release: " 1.34 " }] }),
);
for (const n of [1, 63, 64, 65]) {
  const files = many(n, (i) => ({ name: i === 0 ? "banner.bin" : `f${i}.dat`, bytes: 1000 }));
  addValue(`${n} save files`, one({ ...launcherAndCardFile, save: { ...launcherAndCardFile.save, files } }));
}
for (const [what, files] of [
  ["no banner", [{ name: "a.bin", bytes: 1 }]],
  [
    "banner twice",
    [
      { name: "banner.bin", bytes: 1 },
      { name: "banner.bin", bytes: 1 },
    ],
  ],
  [
    "upper name",
    [
      { name: "banner.bin", bytes: 1 },
      { name: "A.bin", bytes: 1 },
    ],
  ],
  [
    "path",
    [
      { name: "banner.bin", bytes: 1 },
      { name: "a/b", bytes: 1 },
    ],
  ],
  [
    "dot first",
    [
      { name: "banner.bin", bytes: 1 },
      { name: ".a", bytes: 1 },
    ],
  ],
  [
    "65 chars",
    [
      { name: "banner.bin", bytes: 1 },
      { name: "a".repeat(65), bytes: 1 },
    ],
  ],
  [
    "64 chars",
    [
      { name: "banner.bin", bytes: 1 },
      { name: "a".repeat(64), bytes: 1 },
    ],
  ],
  ["padded", [{ name: " banner.bin ", bytes: 1 }]],
  [
    "total too big",
    [
      { name: "banner.bin", bytes: 64 * 1024 ** 2 },
      { name: "b", bytes: 1 },
    ],
  ],
  ["zero bytes", [{ name: "banner.bin", bytes: 0 }]],
] as [string, unknown][]) {
  addValue(`save ${what}`, one({ ...launcherAndCardFile, save: { ...launcherAndCardFile.save, files } }));
}
addValue("save undefined vs null", {
  format: 1,
  games: [
    { ...launcherAndCardFile, save: null },
    { ...zipOnly, save: undefined },
  ],
});

// --- cards-only games.
for (const [what, cardCodes] of [
  ["config null", { gct: "/a.gct", config: null }],
  ["config missing", { gct: "/a.gct" }],
  ["config bad", { gct: "/a.gct", config: "a.txt" }],
  ["config blank", { gct: "/a.gct", config: " " }],
  ["config number", { gct: "/a.gct", config: 5 }],
  ["gct relative", { gct: "a.gct" }],
  ["gct dotdot", { gct: "/a/../b.gct" }],
  ["gct dotdot name", { gct: "/a/..b/c.gct" }],
  ["gct padded", { gct: "  /a.gct  " }],
  ["gct long", { gct: `/${"a".repeat(199)}` }],
  ["gct too long", { gct: `/${"a".repeat(200)}` }],
  ["gct backslash", { gct: "\\a.gct" }],
  ["array", ["/a.gct"]],
  ["text", "/a.gct"],
] as [string, unknown][]) {
  addValue(`cardCodes ${what}`, one({ ...cardOnly, cardCodes }));
  addValue(`release cardCodes ${what}`, one({ ...cardOnly, releases: [{ ...cardOnly.releases[0], cardCodes }] }));
}
addValue("card only without packs", one({ ...cardOnly, card: { ...cardOnly.card, packs: [] } }));
addValue(
  "card only with parts",
  one({ ...cardOnly, card: { ...cardOnly.card, packs: undefined, parts: [{ file: "p", bytes: 5 }], packedBytes: 5 } }),
);
addValue("card only launcher null", one({ ...cardOnly, launcher: null }));
addValue("card only with an own launcher field order", one({ launcher: undefined, ...cardOnly }));

// --- icons and home.
const hex64 = (c: string) => c.repeat(64);
const iconCases: [string, unknown][] = [
  ["none", undefined],
  ["object", {}],
  [
    "mixed",
    [
      { card: hex64("a"), launcher: hex64("b"), file: "art/a.png", cover: true },
      { launcher: hex64("b"), url: "https://e.example/b.png" },
      { launcher: hex64("b"), url: "https://e.example/b2.png" },
      { card: hex64("a"), file: "art/a2.png" },
      { card: hex64("A"), file: "art/upper.png" },
      { card: hex64("c"), launcher: hex64("b"), cover: "true", file: "c.png" },
      { card: hex64("d") },
      { card: hex64("e"), file: "javascript:x" },
      { file: "art/none.png" },
      null,
      "x",
      [],
      { card: "a".repeat(63), launcher: hex64("f"), file: "f.png", cover: 1 },
    ],
  ],
  ["501", many(501, (i) => ({ launcher: i.toString(16).padStart(64, "0"), file: `i${i}.png` }))],
];
for (const [name, icons] of iconCases) {
  for (const base of [SITE, "not a url"]) {
    addValue(`icons ${name} from ${base}`, { format: 1, games: [], ...(icons === undefined ? {} : { icons }) }, base);
  }
}
const homeCases: [string, unknown][] = [
  ["none", undefined],
  ["null", null],
  ["array", ["a"]],
  ["featured missing", { more: ["a"] }],
  ["featured text", { featured: "a" }],
  ["plain", { featured: ["rex", "pplus"], more: ["vbrawl", "cobalt-x"] }],
  ["no more", { featured: ["rex"] }],
  ["more text", { featured: ["rex"], more: "x" }],
  ["both lists", { featured: ["a", "b"], more: ["b", "c", "a", "c"] }],
  [
    "odd ids",
    { featured: ["A", "a b", "", "-a", "a.b_c-d", 5, null, "x".repeat(64), "x".repeat(65), "é"], more: [[], {}, "ok"] },
  ],
  ["65", { featured: many(65, (i) => `g${i}`), more: many(70, (i) => `m${i}`) }],
];
for (const [name, home] of homeCases) {
  addValue(`home ${name}`, { format: 1, games: [], ...(home === undefined ? {} : { home }) });
}
add(
  "home in a text that is no catalog",
  '{"home":{"featured":["a"]},"icons":[{"card":"' + hex64("a") + '","file":"a"}]}',
);
add("home and icons in an array", '[{"home":{"featured":["a"]}}]');

// --- random damage to the published catalog: a field of a random game changed, several at once.
for (let i = 0; i < 300; i++) {
  let catalog: any = {
    format: 1,
    games: [r.pick(real.games), r.pick(real.games), r.pick(templateNames.map((n) => templates[n]))],
    ...(r.next() < 0.3 ? { ahead: real.ahead } : {}),
    ...(r.next() < 0.3 ? { icons: real.icons.slice(0, 3) } : {}),
  };
  const all = paths(catalog);
  for (let k = 1 + r.int(3); k > 0; k--) {
    const p = r.pick(all);
    const parent = getAt(catalog, p.slice(0, -1));
    if (!parent || typeof parent !== "object") {
      continue;
    }
    const options = variants(getAt(catalog, p));
    catalog = r.next() < 0.2 ? setAt(catalog, p, undefined, true) : setAt(catalog, p, r.pick(options)[1]);
  }
  add(`random ${i}`, rawText(catalog));
}

// (catalogGameName("constructor", ...) is Object, a function: written "<function Object>".)
const stringify = (v: unknown) =>
  JSON.parse(JSON.stringify(v, (_, x) => (typeof x === "function" ? `<function ${x.name}>` : x)) ?? "null");
const out = cases.map(({ name, json, base }) => {
  let games: unknown;
  try {
    games = { games: stringify(parseCatalog(json, base)) };
  } catch (err) {
    games = { error: (err as Error).message };
  }
  return {
    name,
    json,
    base,
    ...(games as object),
    icons: stringify(parseCatalogIcons(json, base)),
    home: stringify(parseCatalogHome(json)),
  };
});

const names = [
  "vbrawl",
  "rex-raturdays-te",
  "rex",
  "VBRAWL",
  "",
  "constructor",
  "__proto__",
  "toString",
  "hasOwnProperty",
  "valueOf",
];
const golden = {
  CATALOG_FORMAT,
  CATALOG_AHEAD_LEVEL,
  names: names.map((id) => ({ id, shown: stringify(catalogGameName(id, "Its Name")) })),
  cases: out,
};
const text = JSON.stringify(golden);
fs.writeFileSync(process.argv[2], zlib.gzipSync(text, { level: 9 }));
console.log(`${out.length} cases, ${text.length} characters`);
