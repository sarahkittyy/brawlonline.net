/* eslint-disable no-console, no-extend-native, func-names, @typescript-eslint/no-explicit-any */
/**
 * The Replays page's folder tree and the folder scans: streaming_folder_service.ts
 * (`listSubFoldersAsync`, `streamSubFoldersChunked`, `streamSlpFiles`) and FolderTreeService on a
 * tree of folders made here, and the order of names (`localeCompare` with `numeric` and
 * `sensitivity: "base"`) in the launcher's languages.
 *
 * The order is the default locale's (`undefined`), which in the launcher is the app's: for a step
 * with a `locale`, `localeCompare` is given that one where it was given none.
 *
 * The Rust test makes the same tree and replays the steps. The tree's folder is written "<dir>".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/folder_services.golden.ts > src-tauri/crates/replays/tests/golden/folder_services.json
 */
import { FolderTreeService, generateSubFolderTree } from "@replays/folder_tree_service";
import { listSubFoldersAsync, streamSlpFiles, streamSubFoldersChunked } from "@replays/streaming_folder_service";
import fs from "fs";
import path from "path";

import { encode, rng, write } from "./_lib";

const SCRATCH = process.env.PPO_REPLAYS_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\replays2";

// (The scans warn on the console about a folder they cannot read: not into the file.)
const consoleLog = console.log;
console.log = (...args: unknown[]) => console.error(...args);

let locale: string | undefined;
const localeCompare = String.prototype.localeCompare;
String.prototype.localeCompare = function (this: string, that: string, locales?: any, options?: any) {
  return localeCompare.call(this, that, locales ?? locale, options);
};

/** The launcher's languages (Chromium's), and some whose alphabets differ. */
const LOCALES = [
  "en-US",
  "en-GB",
  "sv",
  "de",
  "da",
  "nb",
  "fi",
  "nl",
  "fr",
  "fr-CA",
  "es",
  "es-419",
  "pt-BR",
  "it",
  "pl",
  "cs",
  "hu",
  "tr",
  "el",
  "ru",
  "uk",
  "he",
  "ar",
  "th",
  "vi",
  "ko",
  "ja",
  "zh-CN",
  "zh-TW",
  "lt",
];

/** Names of folders that can be made on Windows (no two are one name there). */
const FOLDER_NAMES = [
  "apple",
  "Zebra",
  "\u00c5ngstr\u00f6m",
  "\u00e9clair",
  "Eclair2",
  "\u00f1and\u00fa",
  "nandu",
  "\u00d6sterreich",
  "ost",
  "\u00e4pple",
  "aepple",
  "zzz",
  "\u00e5\u00e4\u00f6",
  "ch",
  "cz",
  "c",
  "d",
  "\u00df",
  "ss",
  "st",
  "\u0130stanbul",
  "istanbul",
  "\u65e5\u672c\u8a9e",
  "\u306b\u307b\u3093\u3054",
  "\u30cb\u30db\u30f3\u30b4",
  "\u4e2d\u6587",
  "\u4e00",
  "\u4e8c",
  "\u4e09",
  "\ud55c\uad6d\uc5b4",
  "\u0e44\u0e17\u0e22",
  "\u0e01\u0e02",
  "\u{1F3AE}",
  "\u{1F3AE}2",
  "\u{1F3AE}10",
  "x\u00b2",
  "x2",
  "x10",
  "x02",
  "\u2460",
  "1",
  "\u0663",
  "file1",
  "file01",
  "file001",
  "file2",
  "file10",
  "File3",
  "\uff46\uff49\uff4c\uff45\uff11",
  "a-b",
  "a b",
  "a_b",
  "ab",
  "a.b",
  "a,b",
  "2026-10",
  "2026-9",
  "2026-11",
  "2025-12",
  "10",
  "9",
  "009",
  "1e3",
  "0x10",
  "1.5",
  "1.10",
  "v1.2.10",
  "v1.2.9",
  "\u0416\u0443\u043a",
  "\u0436\u0430\u0431\u0430",
  "\u0401\u0436",
  "\u0415\u043b\u044c",
  "\u03b1\u03b2\u03b3",
  "\u0391\u03b8\u03ae\u03bd\u03b1",
  "\u05e9\u05dc\u05d5\u05dd",
  "\u0633\u0644\u0627\u0645",
  "\u0142\u00f3d\u017a",
  "lodz",
  "\u010desko",
  "cesko",
  "\u0151r",
  "or",
  "\u01b0\u01a1",
  "uo",
  "llama",
  "luz",
  "\u00e6ble",
  "aeble",
  "\u00f8l",
  "ol",
  "\u00fcber",
  "uber",
  "y",
  "\u00fe",
];

/** More names, for the order alone: the other case of a name, and what no folder can be called. */
const MORE_NAMES = [
  "Apple",
  "APPLE",
  "zebra",
  "\u00c9clair",
  "eclair2",
  "\u00c5\u00c4\u00d6",
  "SS",
  "\u0131stanbul",
  "Istanbul",
  "",
  " ",
  "a",
  "A",
  "\u00e1",
  "\u00c0",
  "a\u0301",
  "a:b",
  "a/b",
  "a\\b",
  "a?b",
  "a*b",
  "a\tb",
  "file1.",
  "file1 ",
  "0",
  "00",
  "-1",
  "+1",
  "1 000",
  "1,000",
  "12345678901234567890123",
  "12345678901234567890124",
  "\u0661\u0660",
  "\uff11\uff10",
  "\u{1D7D9}",
  "\ufffd",
  "\u200b",
  "a\u200bb",
  "\u00ad",
  "co-op",
  "coop",
  "co\u00f6p",
  "r\u00e9sum\u00e9",
  "resume",
  "Resume",
  "RESUME\u0301",
  // Letters of Unicode 16, which ICU 74 (Unicode 15.1) does not know: ordered by code point after the scripts it knows.
  "\u{16D40}",
  "\u{1E5D0}",
  "\u{10D50}",
  "\u{11BC0}",
  "\u{105C0}",
  "\u{11380}",
  "\u{16100}",
  "a\u{16D43}",
  "\u{1CC00}",
];

function compareCases() {
  const r = rng(404);
  const all = [...FOLDER_NAMES, ...MORE_NAMES];
  const cases: unknown[] = [];
  for (const l of LOCALES) {
    locale = l;
    // (As sortFolders compares: stable, so names that are equal keep their places.)
    const sorted = [...all].sort((a, b) => a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" }));
    const pairs: unknown[] = [];
    for (let i = 0; i < 150; i++) {
      const a = r.pick(all);
      const b = r.pick(all);
      pairs.push([a, b, Math.sign(a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" }))]);
    }
    cases.push({ locale: l, sorted: sorted.map((s) => s.toWellFormed()), pairs });
  }
  locale = undefined;
  return { names: all.map((s) => s.toWellFormed()), cases };
}

type Step =
  | { op: "list" | "generate"; folder: string; locale?: string }
  | { op: "folders" | "files"; folder: string; chunk?: number; locale?: string }
  | { op: "newService"; locale?: string }
  | { op: "init"; roots: string[] }
  | { op: "select"; folder: string; raw?: boolean };

/** The tree, in the order it is made: folders (a name ending in "/") and files. */
function tree(): string[] {
  const entries = [
    // A replay folder: month folders, replays of every spelling, what is no replay.
    "replays/",
    "replays/2026-9/",
    "replays/2026-10/",
    "replays/2026-11/",
    "replays/Clips/",
    "replays/clips 2/",
    "replays/clips 10/",
    "replays/x.brep/",
    "replays/a.brep",
    "replays/B.BREP",
    "replays/c.brep.tmp",
    "replays/d.Brep",
    "replays/e.slp",
    "replays/f.brep",
    "replays/notes.txt",
    "replays/brep",
    "replays/2026-10/Game_20261012T211400.brep",
    "replays/2026-10/deep/",
    "replays/2026-10/deep/er/",
    "replays/2026-10/deep/er/est/",
    "replays/2026-10/deep/er/x.brep",
    "replays/2026-10/also/",
    // Another, beside it, whose name starts with the first one's.
    "replays 2/",
    "replays 2/sub/",
    "empty/",
    "names/",
  ];
  for (const name of FOLDER_NAMES) {
    entries.push(`names/${name}/`);
  }
  // Many entries, for the chunks: 23 folders and 17 replays among 60.
  for (let i = 0; i < 60; i++) {
    const n = String(i).padStart(2, "0");
    if (i % 3 === 0 || i === 59 || i === 58 || i === 1) {
      entries.push(`many/d${n}/`);
    } else if (i % 7 < 2) {
      entries.push(`many/e${n}.txt`);
    } else {
      entries.push(`many/e${n}.brep`);
    }
  }
  return entries;
}

async function main() {
  fs.mkdirSync(SCRATCH, { recursive: true });
  const dir = fs.mkdtempSync(path.join(SCRATCH, "folders-"));
  const real = (rel: string) => (rel === "" ? dir : path.join(dir, ...rel.split("/")));
  const told = (value: unknown) =>
    JSON.parse(JSON.stringify(value).split(JSON.stringify(dir).slice(1, -1)).join("<dir>"));
  const entries = tree();
  const out: unknown[] = [];
  let service = new FolderTreeService();
  // (A launcher has one language: a service's steps are all in its own.)
  let serviceLocale: string | undefined;

  const all = async <T>(stream: AsyncGenerator<T>) => {
    const yields: T[] = [];
    for await (const progress of stream) {
      // (The last yield's list is the one the generator goes on filling: as it is now.)
      yields.push(JSON.parse(JSON.stringify(progress)));
    }
    return yields;
  };

  const run = async (step: Step) => {
    let output: unknown;
    locale = step.op === "select" || step.op === "init" ? serviceLocale : "locale" in step ? step.locale : undefined;
    try {
      if (step.op === "list") {
        output = await listSubFoldersAsync(real(step.folder));
      } else if (step.op === "generate") {
        output = await generateSubFolderTree(real(step.folder));
      } else if (step.op === "folders") {
        output = await all(
          step.chunk === undefined
            ? streamSubFoldersChunked(real(step.folder))
            : streamSubFoldersChunked(real(step.folder), step.chunk),
        );
      } else if (step.op === "files") {
        output = await all(
          step.chunk === undefined ? streamSlpFiles(real(step.folder)) : streamSlpFiles(real(step.folder), step.chunk),
        );
      } else if (step.op === "newService") {
        service = new FolderTreeService();
        serviceLocale = step.locale;
        output = null;
      } else if (step.op === "init") {
        output = service.init(step.roots.map(real));
      } else {
        output = await service.select(step.raw ? step.folder.split("<dir>").join(dir) : real(step.folder));
      }
      // (As the page is sent it: now, not as the tree is after later steps; in the bridge's form, codec.ts encode, which
      // keeps a key whose value is undefined as Electron's clone does.)
      output = output === undefined ? output : JSON.parse(JSON.stringify(encode(output)));
    } catch (err) {
      output = { error: String(err) };
    }
    locale = undefined;
    out.push(told({ ...step, output }));
  };

  try {
    for (const entry of entries) {
      if (entry.endsWith("/")) {
        fs.mkdirSync(real(entry.slice(0, -1)), { recursive: true });
      } else {
        fs.mkdirSync(path.dirname(real(entry)), { recursive: true });
        fs.writeFileSync(real(entry), "x");
      }
    }

    // The scans.
    for (const folder of ["replays", "replays/2026-10", "empty", "missing", "replays/a.brep", "many", ""]) {
      await run({ op: "list", folder });
      await run({ op: "folders", folder });
      await run({ op: "files", folder });
    }
    for (const chunk of [1, 2, 3, 5, 23, 24, 50, 0]) {
      await run({ op: "folders", folder: "many", chunk });
    }
    for (const chunk of [1, 2, 7, 20, 59, 60, 61, 200, 0]) {
      await run({ op: "files", folder: "many", chunk });
    }
    await run({ op: "folders", folder: "missing", chunk: 1 });
    await run({ op: "files", folder: "missing", chunk: 1 });
    await run({ op: "generate", folder: "replays" });
    for (const l of LOCALES) {
      await run({ op: "list", folder: "names", locale: l });
    }
    await run({ op: "folders", folder: "names", chunk: 40, locale: "sv" });

    // The tree.
    await run({ op: "select", folder: "replays" });
    await run({ op: "init", roots: [] });
    await run({ op: "select", folder: "replays" });
    await run({ op: "init", roots: ["replays", "replays 2", "missing", "empty"] });
    await run({ op: "select", folder: "replays" });
    await run({ op: "select", folder: "replays/2026-10" });
    await run({ op: "select", folder: "replays/2026-10/deep/er" });
    await run({ op: "select", folder: "replays 2" });
    await run({ op: "select", folder: "replays 2/sub" });
    await run({ op: "select", folder: "replays 2/nothing" });
    await run({ op: "select", folder: "missing" });
    await run({ op: "select", folder: "missing/below" });
    await run({ op: "select", folder: "empty" });
    await run({ op: "select", folder: "elsewhere" });
    await run({ op: "select", folder: "" });
    await run({ op: "select", folder: "replays/a.brep" });
    await run({ op: "select", folder: "replays/Clips" });
    // (Another spelling of a folder of the tree: Windows' paths have no case.)
    await run({ op: "select", folder: "<dir>\\REPLAYS\\CLIPS 2", raw: true });
    await run({ op: "select", folder: "<dir>/replays/2026-11", raw: true });
    await run({ op: "select", folder: "<dir>\\replays\\", raw: true });
    await run({ op: "select", folder: "<dir>\\replays\\2026-10\\..\\2026-9", raw: true });
    await run({ op: "select", folder: "replays" });

    // Opened from deep down first; a root given twice; a root inside another.
    await run({ op: "newService" });
    await run({ op: "init", roots: ["replays", "replays", "replays/2026-10", "names"] });
    await run({ op: "select", folder: "replays/2026-10/deep/er/est" });
    await run({ op: "select", folder: "replays/2026-10" });
    for (const l of ["sv", "de", "ja", "tr"]) {
      await run({ op: "newService", locale: l });
      await run({ op: "init", roots: ["names", "replays"] });
      await run({ op: "select", folder: "names/apple" });
      await run({ op: "select", folder: "names" });
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }

  const compare = compareCases();
  console.log = consoleLog;
  write({
    defaultLocale: new Intl.Collator().resolvedOptions().locale,
    sep: path.sep,
    tree: entries,
    steps: out,
    compare,
  });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
