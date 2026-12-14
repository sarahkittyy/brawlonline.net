/* eslint-disable */
/**
 * The order kysely's Migrator gives the migrations a database has had (`#getExecutedMigrations`):
 * by their times, and by `a.localeCompare(b)` where two have the same time text. That order shows
 * in the "corrupted migrations" errors, which name the first executed migration the launcher does
 * not know, or the first one out of place.
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/database/tests/golden/migration_order.golden.ts
 *
 * Writes migration_order.json beside this file:
 * - `compare`: `a.localeCompare(b)` of names (fixed ones and random ones from a seed, of characters
 *   from many scripts, marks, symbols and unassigned code points; no lone surrogate, which no name
 *   read from SQLite can have);
 * - `scenarios`: rows put into kysely_migration of an in-memory database, then migrateToLatest with
 *   the launcher's four migrations, again and again, each time without the row the error named:
 *   the errors in turn and the last answer.
 */
import { goldenDir, kysely, migrateToLatest, migrationNames, mulberry32, providerOf, Sqlite } from "./support";
import fs from "fs";
import path from "path";

const random = mulberry32(20261214);

// Characters names are made of: what a migration name has, and what a hand-edited or damaged row
// could have.
const pool: number[] = [];
const add = (...codes: number[]) => pool.push(...codes);
for (let c = 0x20; c < 0x7f; c++) add(c); // printable ASCII
add(0x00, 0x09, 0x0a, 0x1f, 0x7f, 0x85, 0xa0, 0xad); // controls, spaces, soft hyphen
for (let c = 0xc0; c <= 0xff; c++) add(c); // Latin-1 letters
add(0x100, 0x101, 0x131, 0x130, 0x141, 0x142, 0x152, 0x153, 0x17f, 0x1c4, 0x1c5, 0x1c6, 0x1e9e); // more Latin
add(0x300, 0x301, 0x308, 0x30a, 0x327, 0x34f, 0x200b, 0x200c, 0x200d, 0x2060, 0xfeff); // marks, ignorables
add(0x391, 0x3b1, 0x3c2, 0x3c3, 0x410, 0x430, 0x401, 0x451, 0x5d0, 0x627, 0x660, 0x669, 0x6f0, 0x966); // Greek, Cyrillic, Hebrew, Arabic, digits
add(0xe01, 0xe40, 0xe44, 0xe2d, 0x1100, 0x1161, 0x11a8, 0xac00, 0xd7a3, 0x3042, 0x30a2, 0x30fc, 0x3005); // Thai, Hangul, kana
add(0x4e00, 0x4e01, 0x9fa5, 0x3400, 0xf900, 0x2f00, 0x3000, 0xff10, 0xff21, 0xff41); // Han, fullwidth
add(0x2160, 0x2170, 0x2460, 0x2070, 0x2080, 0xb2, 0xb9, 0xbd, 0x2153, 0x221e, 0x20ac, 0x24, 0xa3); // numbers, symbols
add(0x2018, 0x2019, 0x201c, 0x2013, 0x2014, 0x2026, 0x2028, 0x3001, 0xfe50); // punctuation
add(0x378, 0x5ff, 0xe000, 0xfff0, 0xfffd, 0xfffe, 0xffff); // unassigned, private use, specials
add(0x1f600, 0x1f44d, 0x1f3fb, 0x10400, 0x10428, 0x1d400, 0x20000, 0x2a6d6, 0xe0001, 0x10ffff, 0xf0000); // astral
// Unicode 16 (after Node's 15.1): unassigned in ICU 74, letters in later data.
add(0x1c89, 0x1c8a, 0xa7cb, 0xa7dc, 0x10d40, 0x10d50, 0x11bc0, 0x16d40, 0x1cc00, 0x1e5d0, 0x105c0, 0x2fffe);

const pick = () => String.fromCodePoint(pool[Math.floor(random() * pool.length)]!);
const randomName = () => {
  const length = Math.floor(random() * 7);
  let s = "";
  for (let i = 0; i < length; i++) s += pick();
  return s;
};

const fixed = [
  ...migrationNames,
  "20231030T2041_Initial",
  "20231030T2041_initial ",
  "20231030T2041-initial",
  "20231030t2041_initial",
  "20261207T0400_game_build_2",
  "20261207T0400_game-build",
  "20261207T0400_gameBuild",
  "20261207T0400_game_buïld",
  "20271207T0400_x",
  "2026-12-07T04:00_x",
  "",
  " ",
  "_",
  "-",
  "a",
  "A",
  "b",
  "B",
  "ä",
  "Ä",
  "ä",
  "z",
  "Z",
  "æ",
  "ae",
  "AE",
  "ß",
  "ss",
  "ẞ",
  "1",
  "10",
  "2",
  "①",
  "١",
  "Ⅰ",
  "i",
  "I",
  "ı",
  "İ",
  "ch",
  "co",
  "cz",
  "ll",
  "ñ",
  "o",
  "ö",
  "ø",
  "œ",
  "v",
  "w",
  "y",
  "ü",
  "­",
  "a­b",
  "ab",
  "a b",
  "a-b",
  "a_b",
  "a​b",
  "😀",
  "Ᲊ",
  "͸",
  "￾",
  "￿",
  "\u{10ffff}",
];
const names: string[] = [...fixed];
for (let i = 0; i < 700; i++) names.push(randomName());

// Names as their UTF-16 units.
const units = (s: string) => Array.from({ length: s.length }, (_, i) => s.charCodeAt(i));
const compare: [number[], number[], number][] = [];
for (let i = 0; i < fixed.length; i++) {
  for (let j = 0; j < fixed.length; j++) compare.push([units(fixed[i]!), units(fixed[j]!), fixed[i]!.localeCompare(fixed[j]!)]);
}
for (let i = 0; i < 30000; i++) {
  const a = names[Math.floor(random() * names.length)]!;
  // Often a near name, so the later levels (accents, case) decide.
  let b = names[Math.floor(random() * names.length)]!;
  if (random() < 0.5 && a.length > 0) {
    // By code points, so no surrogate pair is cut.
    const points = Array.from(a);
    const at = Math.floor(random() * points.length);
    b = points.slice(0, at).join("") + pick() + points.slice(at + (random() < 0.5 ? 1 : 0)).join("");
  }
  compare.push([units(a), units(b), a.localeCompare(b)]);
}

type Row = [string, string];
const T = "2026-12-14T10:00:00.000Z";

const scenarioRows: Record<string, Row[]> = {
  known_then_unknown_same_time: [
    ...migrationNames.map((name): Row => [name, T]),
    ...["zeta", "Zeta", "ä", "a", "A", "b", "_x", "-x", "1", "①", "ß", "ss", "Ᲊ", "͸", "😀"].map((name): Row => [name, T]),
  ],
  unknown_dates_same_time: [
    "20271207T0400_next",
    "20271207T0400_Next",
    "20271207t0400_next",
    "20271207T0400-next",
    "20271207T0400_néxt",
    "20271207T0400_next2",
    "2027-12-07T04:00_next",
  ].map((name): Row => [name, T]),
  known_out_of_place_same_time: [
    [migrationNames[1]!, T],
    [migrationNames[0]!, T],
    [migrationNames[2]!, T],
  ],
  known_and_unknown_mixed_times: [
    [migrationNames[0]!, "2023-10-30T20:41:00.000Z"],
    ["b", "2026-01-01T00:00:00.000Z"],
    ["B", "2026-01-01T00:00:00.000Z"],
    ["a", "2025-01-01T00:00:00.000Z"],
    [migrationNames[1]!, "2026-01-01T00:00:00.000Z"],
    ["c", "2026-01-01T00:00:00.000Z"],
  ],
  // Text that is not UTF-8 (a hand-edited database): V8 reads each bad sequence as U+FFFD.
  not_utf8: [
    ["x'eda080'", T],
    ["x'ff61'", T],
    ["x'61c3'", T],
    ["x'f0908d'", T],
  ],
  times_not_dates: [
    ["q", "not a time"],
    ["p", T],
    ["o", "also not"],
    ["n", "2020-01-01T00:00:00.000Z"],
    ["m", T],
    ["l", "not a time"],
    ["k", "2019-01-01T00:00:00.000Z"],
    ["j", ""],
  ],
};
for (let s = 0; s < 6; s++) {
  const rows: Row[] = [];
  const used = new Set<string>();
  const count = 3 + Math.floor(random() * 10);
  while (rows.length < count) {
    const name = randomName();
    if (used.has(name) || !name.isWellFormed()) continue;
    used.add(name);
    rows.push([name, T]);
  }
  scenarioRows[`random_${s}`] = rows;
}

async function run(rows: Row[]) {
  const sqlite = new Sqlite(":memory:");
  const db = new kysely.Kysely({ dialect: new kysely.SqliteDialect({ database: sqlite }) });
  sqlite.exec(
    `create table "kysely_migration" ("name" varchar(255) not null primary key, "timestamp" varchar(255) not null)`,
  );
  const insert = sqlite.prepare(`insert into "kysely_migration" ("name", "timestamp") values (?, ?)`);
  for (const row of rows) {
    if (row[0].startsWith("x'")) {
      sqlite.prepare(`insert into "kysely_migration" ("name", "timestamp") values (cast(${row[0]} as text), ?)`).run(row[1]);
    } else {
      insert.run(row[0], row[1]);
    }
  }
  const steps: string[] = [];
  let answer: unknown = null;
  for (;;) {
    try {
      const results = await migrateToLatest(db, "unused", { customProvider: providerOf(4) });
      answer = results.map((r: any) => r.migrationName);
      break;
    } catch (error) {
      const text = String(error);
      steps.push(text);
      const missing = /previously executed migration (.*) is missing$/s.exec(text);
      if (!missing) break;
      // By what the name reads as (a name that is not UTF-8 reads otherwise than its bytes).
      const rows = sqlite.prepare(`select rowid as id, "name" from "kysely_migration"`).all() as any[];
      const row = rows.find((r) => r.name === missing[1]);
      if (!row) throw new Error(`no row reads as ${missing[1]}`);
      sqlite.prepare(`delete from "kysely_migration" where rowid = ?`).run(row.id);
    }
  }
  await db.destroy();
  return { steps, answer };
}

async function main() {
  const scenarios: Record<string, unknown> = {};
  for (const [name, rows] of Object.entries(scenarioRows)) {
    scenarios[name] = { rows, ...(await run(rows)) };
  }
  fs.writeFileSync(path.join(goldenDir, "migration_order.json"), JSON.stringify({ compare, scenarios }) + "\n");
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
