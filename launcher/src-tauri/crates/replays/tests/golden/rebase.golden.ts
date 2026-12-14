/* eslint-disable no-console */
/**
 * rebase_replay_paths.ts on databases made here: the statements it ran and the rows of both tables
 * afterwards, for moves between folders beside, inside and above each other, with rows at, under
 * and next to both.
 *
 * A path is written with "/" between its parts and "<R>" for the root (`path.resolve(path.sep)`
 * without its separator: a drive on Windows, nothing elsewhere), so the file reads the same on
 * every system; each side makes the system's own paths of them and writes its answer back this way.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/rebase.golden.ts > src-tauri/crates/replays/tests/golden/rebase.json
 */
// (First: it replaces Electron's modules for src/database.)
// eslint-disable-next-line simple-import-sort/imports
import {
  migrateToLatest,
  migrationNames,
  migrationsFolder,
  openLogged,
  providerOf,
  type Statement,
} from "../../../database/tests/golden/support";

import { rebaseReplayPaths } from "@replays/rebase_replay_paths";
import path from "path";

import { rng, write } from "./_lib";

const ROOT = path.resolve(path.sep).replace(/[\\/]+$/, "");

/** The system's path of a written one. */
const real = (written: string) => written.split("/").join(path.sep).replace("<R>", ROOT);

/** A path of the system as it is written here. */
const written = (p: string) => {
  const rooted = ROOT === "" ? p.startsWith(path.sep) : p.startsWith(ROOT);
  return ((rooted ? "<R>" : "") + (rooted ? p.slice(ROOT.length) : p)).split(path.sep).join("/");
};

const NAMES = [
  "a",
  "b",
  "A",
  "Brawl Online",
  "Brawl Online \u{1F3AE}",
  "Replays",
  "2026-10",
  "é",
  "\u{1D4B3}y",
  "a (2)",
  "a%",
  "_",
];
const FILES = ["a.brep", "b.brep", "\u{1F3AE}.brep"];

type Case = { name: string; from: string; to: string; files: [string, string][]; cached: string[] };

function someCase(seed: number): Case {
  const r = rng(seed);
  const folder = (depth: number) => `<R>/${Array.from({ length: depth }, () => r.pick(NAMES)).join("/")}`;
  const from = folder(1 + r.int(3));
  let to = folder(1 + r.int(3));
  const how = r.int(10);
  if (how === 0) {
    to = `${from}/${r.pick(NAMES)}`; // into itself
  } else if (how === 1) {
    to = from.split("/").slice(0, -1).join("/") || from; // to its parent
  } else if (how === 2) {
    to = from;
  } else if (how === 3) {
    to = `${from} (2)`;
  }
  const folders = new Set<string>();
  for (const base of [from, to]) {
    folders.add(base);
    folders.add(`${base}/${r.pick(NAMES)}`);
    folders.add(`${base}/${r.pick(NAMES)}/${r.pick(NAMES)}`);
    folders.add(`${base} (2)`);
    folders.add(`${base}/`); // a folder written with its separator
    folders.add(base.slice(0, -1)); // a name that is the start of this one
    folders.add(base.replace("<R>/", "")); // not a whole path
  }
  for (let i = 0; i < 6; i++) {
    folders.add(folder(1 + r.int(4)));
  }
  folders.add("");
  const files: [string, string][] = [];
  const cached: string[] = [];
  for (const f of folders) {
    for (const name of FILES) {
      if (r.chance(0.6)) {
        files.push([f, name]);
      }
      if (r.chance(0.5)) {
        cached.push(f === "" ? name : `${f}/${name}`); // (not "/name": the root's, where the root has no name)
      }
    }
    if (r.chance(0.2)) {
      cached.push(f); // a path that is a folder's
    }
  }
  // The move as it is given: also with a separator at its end, or by a longer way.
  const given = (p: string) => {
    const way = r.int(6);
    return way === 0 ? `${p}/` : way === 1 ? `${p}/x/..` : way === 2 ? `${p}/./` : p;
  };
  return { name: `seed ${seed}`, from: given(from), to: given(to), files, cached: [...new Set(cached)] };
}

async function run(c: Case) {
  const statements: Statement[] = [];
  const { sqlite, db } = openLogged(":memory:", statements);
  await migrateToLatest(db, migrationsFolder, { customProvider: providerOf(migrationNames.length) });
  for (const [folder, name] of c.files) {
    await db
      .insertInto("file")
      .values({ folder: real(folder), name, size_bytes: 123 })
      .execute();
  }
  for (const p of c.cached) {
    await db
      .insertInto("highlight_cache")
      .values({ path: real(p), size_bytes: 1, mtime_ms: 2, detector_version: 3, mode: "m", result: "{}" })
      .execute();
  }
  statements.length = 0;
  let failed = false;
  try {
    await rebaseReplayPaths(db, { from: real(c.from), to: real(c.to) });
  } catch (err) {
    failed = true;
  }
  const ran = statements.map((s) => ({
    sql: s.sql,
    parameters: s.parameters.map((p) => (typeof p === "string" ? written(p) : p)),
  }));
  const files = sqlite
    .prepare('select "folder", "name" from "file" order by "_id"')
    .all()
    .map((row: { folder: string; name: string }) => [written(row.folder), row.name]);
  const cached = sqlite
    .prepare('select "path" from "highlight_cache" order by rowid')
    .all()
    .map((row: { path: string }) => written(row.path));
  await db.destroy();
  return { ...c, after: { failed, statements: ran, files, cached } };
}

async function main() {
  const cases: unknown[] = [];
  for (let seed = 1; seed <= 100; seed++) {
    cases.push(await run(someCase(seed)));
  }
  write({ cases });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
