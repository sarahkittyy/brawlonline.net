/* eslint-disable no-console, simple-import-sort/imports, import/first */
/**
 * manual_clips.ts and all_highlights.ts on what is made here: a kept spectated game's name for
 * seeded metadata (start times of every kind, modes, names with characters no file name has, long
 * names) and a replay's date from its name, both in four time zones; how much of seeded replay
 * files is whole (cut anywhere, with and without a trailer, with sizes that lie); a replay's date
 * from its file's time; the replays found in a tree of folders.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/clips.golden.ts > src-tauri/crates/replays/tests/golden/clips.json
 */
// (First: manual_clips.ts logs.)
import "./_mocks";

import { findReplayFiles, replayDate } from "@replays/highlights/all_highlights";
import { spectatedName, wholeLength } from "@replays/highlights/manual_clips";
import { parseReplayHeader } from "@replays/replay_format";
import { mkdirSync, mkdtempSync, rmSync, utimesSync, writeFileSync } from "fs";
import os from "os";
import path from "path";

import { chunk, chunkOf, header, rng, trailer, write } from "./_lib";

const ZONES = ["UTC", "America/New_York", "Europe/Stockholm", "Asia/Kolkata"];

const START_TIMES = [
  "2026-10-24T15:30:00.000Z",
  "2026-03-29T01:30:00.000Z",
  "2026-12-31T23:59:59.999Z",
  "2026-10-24 15:30",
  "Oct 24 2026 03:04",
  "0099-01-01T00:00:00.000Z",
  "+275760-09-13T00:00:00.000Z",
  "-000001-06-01T00:00:00.000Z",
  "the other day",
  "",
  null,
  undefined,
  12,
];
const MODES = [
  "ranked",
  "unranked",
  "direct",
  "teams",
  "room",
  "twos",
  "Ranked",
  "?",
  "",
  "constructor",
  "__proto__",
  "toString",
  "valueOf",
  "hasOwnProperty",
  "__defineGetter__",
];
const NAMES = [
  "Alice",
  "Bob",
  "",
  'a/b:"c"',
  "<>|?*\\",
  "tab\there",
  "  two  spaces  ",
  "nbsp\u00a0\u3000wide",
  "line\u2028break",
  "dots...",
  "Çağla",
  "デデデ",
  "\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}\u{1F3AE}",
  "A very long name of more than thirty-two letters",
  ". .",
];

function names() {
  const out: unknown[] = [];
  for (let seed = 1; seed <= 160; seed++) {
    const r = rng(seed);
    const players = Array.from({ length: r.int(5) }, (_, i) => ({
      port: i + 1,
      displayName: r.pick(NAMES),
      connectCode: r.chance(0.3) ? "" : `P${i}#${100 + i}`,
      characterId: 1,
      costume: 0,
      teamId: null,
    }));
    const info = {
      startTime: r.pick(START_TIMES),
      mode: r.pick(MODES),
      gameIndex: r.pick([0, 1, 2, 5, -3, 99999, 1.5, undefined]),
      players,
    };
    const file = Buffer.concat([header(), chunk("INFO", JSON.stringify(info))]);
    const { meta } = parseReplayHeader(file, Buffer.alloc(0), file.length);
    const now = r.pick([1764583200500, 0, 1774747800000, 4102444800000 + r.int(1e9)]);
    const zone = ZONES[seed % ZONES.length];
    process.env.TZ = zone;
    out.push({ name: `seed ${seed}`, zone, info, now, output: spectatedName(meta, new Date(now)) });
  }
  // Names cut at 150: in the middle of a character outside the BMP, and before dots and spaces.
  for (let k = 0; k < 14; k++) {
    // (A name is 32 characters at most: three of them, then the one the cut falls in.)
    const last =
      k < 8 ? "x".repeat(k) + "\u{1F3AE}".repeat(20) : ["b. .", "b...", ". . .", "bbb ", "b  .b", "...."][k - 8];
    const player = (port: number, displayName: string) => ({
      port,
      displayName,
      connectCode: "",
      characterId: 1,
      costume: 0,
      teamId: null,
    });
    const info = {
      startTime: "2026-10-24T15:30:00.000Z",
      mode: "ranked",
      gameIndex: 1,
      players: [player(1, "a".repeat(32)), player(2, "b".repeat(32)), player(3, "c".repeat(32)), player(4, last)],
    };
    const file = Buffer.concat([header(), chunk("INFO", JSON.stringify(info))]);
    const { meta } = parseReplayHeader(file, Buffer.alloc(0), file.length);
    process.env.TZ = "UTC";
    out.push({ name: `long ${k}`, zone: "UTC", info, now: 0, output: spectatedName(meta, new Date(0)) });
  }
  return out;
}

function lengths() {
  const out: unknown[] = [];
  const add = (name: string, bytes: Buffer) =>
    out.push({ name, bytes: bytes.toString("base64"), output: wholeLength(bytes) });
  const r = rng(7);
  const body = Buffer.concat([
    header(),
    chunk("INFO", "{}"),
    chunk("SETP", "{}"),
    chunk("FRMS", Buffer.alloc(120, 1), true),
    chunk("FRMS", Buffer.alloc(0)),
    chunk("FRMS", Buffer.alloc(77, 2)),
  ]);
  const whole = Buffer.concat([body, chunk("ENDG", "{}"), trailer(body.length)]);
  add("whole", whole);
  add("in progress", body);
  for (let n = 0; n <= 60; n++) {
    add(`the first ${n}`, whole.subarray(0, n));
  }
  for (let i = 0; i < 60; i++) {
    const n = r.int(whole.length + 1);
    add(`cut at ${n}`, whole.subarray(0, n));
  }
  const badTrailer = Buffer.from(whole);
  badTrailer[badTrailer.length - 1] ^= 1;
  add("a trailer with another CRC", badTrailer);
  add("a trailer alone", trailer(0));
  add("a trailer after anything", Buffer.concat([Buffer.from("anything at all"), trailer(3)]));
  for (const size of [0, 16, 31, 33, 4096, body.length, body.length + 1, 0xffffffff]) {
    add(`a header of ${size}`, Buffer.concat([header(0xab, 1, size).subarray(0, 32), body.subarray(32)]));
  }
  for (const stored of [0xffffffff, 0x7fffffff, 78, 76]) {
    const lying = Buffer.concat([body.subarray(0, body.length - 97), chunkOf("FRMS", 0, Buffer.alloc(77, 2), 77)]);
    lying.writeUInt32LE(stored, lying.length - 97 + 8);
    add(`a chunk that says ${stored}`, lying);
  }
  return out;
}

const DATED = [
  "2026-10-20 1635 Room G1 - a (Mario) vs b (Link).brep",
  "2026-10-20 1635",
  "2026-03-29 0230 x.brep",
  "2026-03-08 0230 x.brep",
  "2026-10-25 0230 x.brep",
  "2026-11-01 0130 x.brep",
  "2026-13-45 2575 x.brep",
  "2026-00-00 0000 x.brep",
  "2026-99-99 9999 x.brep",
  "0000-01-01 0000 x.brep",
  "0099-12-31 2359 x.brep",
  "0100-01-01 0000 x.brep",
  "1969-12-31 2359 x.brep",
  "1883-11-18 1200 x.brep",
  "2100-06-15 1200 x.brep",
  "9999-12-31 2359 x.brep",
  "9999-99-99 9999 x.brep",
  "2026-10-20 163 x.brep",
  "2026-10-20_1635 x.brep",
  " 2026-10-20 1635 x.brep",
  "x 2026-10-20 1635.brep",
  "2026-1\u0660-20 1635 x.brep",
  "game.brep",
  "",
];

async function dates() {
  const out: unknown[] = [];
  for (const zone of ZONES) {
    process.env.TZ = zone;
    for (const name of DATED) {
      for (const file of [`/none/${name}`, name]) {
        out.push({ zone, file, output: await replayDate(file) });
      }
    }
  }
  return out;
}

const MTIMES = [1764583200.5004, 0.9996, 1000000000.0015, 4102444800, 1774747800.25];
const TREE = [
  "a.brep",
  "b.Brep",
  "c.brep.txt",
  "notes.txt",
  "d/e.brep",
  "d/f.txt",
  "d/2026-10-20 1635 Room G1 - a vs b.BREP",
  "1/2/3/4/four down.brep",
  "1/2/3/4/5/five down.brep",
  "1/2/two down.brep",
  "z.brep/in a folder named as one.brep",
  "empty/",
];
const FOLDERS = [
  ["<tree>"],
  ["<tree>", "<tree>"],
  ["<tree>/d", "<tree>"],
  ["<tree>", "<tree>/d"],
  ["", "<tree>/missing", "<tree>/a.brep"],
  ["<tree>/1"],
  ["<tree>/1/2/3/4"],
  ["<tree>/empty", "<tree>/z.brep"],
  [],
];

async function onDisk() {
  const dir = mkdtempSync(path.join(os.tmpdir(), "golden-clips-"));
  try {
    process.env.TZ = "UTC";
    const mtimes: unknown[] = [];
    for (const [i, mtime] of MTIMES.entries()) {
      const file = `${i}.brep`;
      writeFileSync(path.join(dir, file), "x");
      utimesSync(path.join(dir, file), mtime, mtime);
      mtimes.push({ file, mtime, output: await replayDate(path.join(dir, file)) });
    }
    const root = path.join(dir, "tree");
    for (const file of TREE) {
      const full = path.join(root, ...file.split("/"));
      if (file.endsWith("/")) {
        mkdirSync(full, { recursive: true });
      } else {
        mkdirSync(path.dirname(full), { recursive: true });
        writeFileSync(full, "x");
      }
    }
    const cases: unknown[] = [];
    for (const folders of FOLDERS) {
      const found = await findReplayFiles(
        folders.map((f) => (f ? f.replace("<tree>", root).split("/").join(path.sep) : f)),
      );
      // (The order within a folder is the file system's.)
      cases.push({
        folders,
        output: found.map((f) => `<tree>${f.slice(root.length)}`.split(path.sep).join("/")).sort(),
      });
    }
    return { mtimes, found: { files: TREE, cases } };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

async function main() {
  const { mtimes, found } = await onDisk();
  write({ names: names(), lengths: lengths(), dates: await dates(), mtimes, found });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
