/* eslint-disable */
/**
 * Databases made by the Rust launcher (ppo-database), opened by the TypeScript: the other way of
 * the golden files. The Electron launcher's own createDatabase and repositories must take them as
 * their own.
 *
 *   cd launcher
 *   cargo test --manifest-path src-tauri/Cargo.toml -p ppo-database --test golden_schema --test golden_filled
 *   node src-tauri/tools/golden/run.js src-tauri/crates/database/tests/golden/check_rust_db.ts
 *
 * The Rust tests leave their files in <target>/tmp/ppo-database (or in PPO_DATABASE_RUST_DBS, when
 * that is set for both commands):
 *
 *   schema-levels/rust_m<N>.sqlite   an empty database with the first N migrations
 *   rust-made/replays.sqlite         a database made by create_database and filled through the
 *                                    repositories with the rows of queries.win32.json.gz
 *
 * Checked for each: createDatabase opens it without backing it up or making it new, with the log
 * lines it has for a database of its own in that state; the migrations that are missing run; the
 * schema is then the one of a database the TypeScript made; SQLite finds nothing wrong in the file.
 * For the filled one also: its bytes are those of filled.sqlite.gz (but for the times the
 * migrations ran), and every call, search and page walk of queries.win32.json.gz answers through
 * the TypeScript's repositories what it answered on the TypeScript's own database.
 *
 * Prints the number of comparisons, or throws at the first that differs. Windows only (the rows'
 * folders are joined with "\").
 */
import fs from "fs";
import path from "path";
import zlib from "zlib";

import {
  createDatabase,
  FileRepository,
  GameRepository,
  goldenDir,
  kysely,
  launcher,
  migrationNames,
  migrationsFolder,
  PlayerRepository,
  scratch,
  Sqlite,
  takeLog,
} from "./support";

const rustDir =
  process.env.PPO_DATABASE_RUST_DBS ??
  path.join(process.env.CARGO_TARGET_DIR ?? path.join(launcher, "src-tauri", "target"), "tmp", "ppo-database");

let comparisons = 0;
function same(what: string, ours: unknown, theirs: unknown) {
  const a = JSON.stringify(ours);
  const b = JSON.stringify(theirs);
  if (a !== b) {
    throw new Error(`${what}\n  the Rust-made database: ${a.slice(0, 1500)}\n  expected:               ${b.slice(0, 1500)}`);
  }
  comparisons++;
}

const numbers = (value: unknown): unknown =>
  typeof value === "bigint"
    ? Number(value)
    : value instanceof Map
    ? [...value.entries()]
    : Array.isArray(value) && value.length > 0 && typeof value[0]?.numDeletedRows === "bigint"
    ? value.map((r) => ({ numDeletedRows: Number(r.numDeletedRows) }))
    : value === undefined
    ? null
    : value;

function mask(dir: string, lines: string[]): string[] {
  return lines.map((line) => line.split(migrationsFolder).join("<migrations>").split(dir).join("<dir>"));
}

/** The file's bytes with every time of toISOString blanked (when each migration ran). */
function withoutTimes(bytes: Buffer): string {
  return bytes.toString("latin1").replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, "#".repeat(24));
}

function inspect(file: string) {
  const sqlite = new Sqlite(file, { readonly: true });
  try {
    return {
      master: sqlite.prepare("select type, name, tbl_name, sql from sqlite_master").all(),
      migrations: sqlite.prepare("select name from kysely_migration").all().map((r: any) => r.name),
      lock: sqlite.prepare("select * from kysely_migration_lock").all(),
      userVersion: sqlite.pragma("user_version", { simple: true }),
      integrity: sqlite.pragma("integrity_check", { simple: true }),
      foreignKeys: sqlite.pragma("foreign_key_check"),
    };
  } finally {
    sqlite.close();
  }
}

/** The Rust-made file, copied to a profile folder of its own and opened as the launcher opens it. */
async function openAsOwn(name: string, source: string, scenario: any) {
  if (!fs.existsSync(source)) {
    throw new Error(`${source} is not there: run the Rust tests first (see the top of this file)`);
  }
  const dir = scratch(`check-${name}`);
  const file = path.join(dir, "replays.sqlite");
  fs.copyFileSync(source, file);
  takeLog();
  const db = await createDatabase(file);
  const log = mask(dir, takeLog());
  // The log of the TypeScript's own database in this state (schema.json).
  same(`${name}: log`, log, scenario.log);
  same(`${name}: no backup`, fs.existsSync(`${file}.bak`), false);
  return { db, dir, file };
}

async function main() {
  if (path.sep !== "\\") {
    throw new Error("check_rust_db.ts runs on Windows (the rows' folders are the win32 run's)");
  }
  const schema = JSON.parse(fs.readFileSync(path.join(goldenDir, "schema.json"), "utf8"));
  const scenario = (name: string) => schema.createDatabase.find((s: any) => s.name === name);

  // A database the TypeScript makes now: what every one below must come to.
  const freshDir = scratch("check-fresh");
  const freshFile = path.join(freshDir, "replays.sqlite");
  await (await createDatabase(freshFile)).destroy();
  takeLog();
  const fresh = inspect(freshFile);
  same("the TypeScript's own database: migrations", fresh.migrations, migrationNames);

  // Empty databases at each schema version.
  for (let count = 1; count <= migrationNames.length; count++) {
    const name = `rust_m${count}`;
    const { db, file } = await openAsOwn(
      name,
      path.join(rustDir, "schema-levels", `${name}.sqlite`),
      scenario(count === migrationNames.length ? "current" : `partial_m${count}`),
    );
    // It takes rows through the repositories.
    const fileRecord = await FileRepository.insertFile(db, { folder: "C:\\replays", name: "a.brep", size_bytes: 12 });
    const game = await GameRepository.insertGame(db, { file_id: fileRecord._id, game_build: "Project+:abc", pplus_release: "3.1.5" });
    await PlayerRepository.insertPlayer(db, { game_id: game._id, port: 1, connect_code: "TEST#1" });
    const found = await GameRepository.findGameByFolderAndFilename(db, "C:\\replays", "a.brep");
    same(`${name}: a game is found`, [found?.game_build, found?.pplus_release, found?.is_ranked], ["Project+:abc", "3.1.5", 0]);
    same(`${name}: its players`, numbers(await PlayerRepository.findAllPlayersByGame(db, game._id)), [
      [game._id, [{ _id: 1, game_id: game._id, port: 1, type: null, character_id: null, character_color: null, team_id: null, is_winner: null, start_stocks: null, connect_code: "TEST#1", display_name: null, tag: null, user_id: null }]],
    ]);
    await db.destroy();
    const after = inspect(file);
    same(`${name}: schema`, after.master, fresh.master);
    same(`${name}: migrations`, after.migrations, migrationNames);
    same(`${name}: lock`, after.lock, fresh.lock);
    same(`${name}: user_version`, after.userVersion, fresh.userVersion);
    same(`${name}: integrity_check`, after.integrity, "ok");
    same(`${name}: foreign_key_check`, after.foreignKeys, []);
  }

  // The filled one.
  const golden = JSON.parse(zlib.gunzipSync(fs.readFileSync(path.join(goldenDir, "queries.win32.json.gz"))).toString("utf8"));
  const source = path.join(rustDir, "rust-made", "replays.sqlite");
  const { db, file } = await openAsOwn("filled", source, scenario("current"));
  same(
    "filled: the file's bytes",
    withoutTimes(fs.readFileSync(source)) === withoutTimes(zlib.gunzipSync(fs.readFileSync(path.join(goldenDir, "filled.sqlite.gz")))),
    true,
  );
  for (const table of ["file", "game", "player"]) {
    const rows = await db.selectFrom(table).selectAll().orderBy("_id").execute();
    same(`filled: table ${table}`, rows, golden.tables[table]);
  }
  same("filled: highlight_cache", await db.selectFrom("highlight_cache").selectAll().orderBy("path").execute(), [
    { path: `${golden.root}\\g0.brep`, size_bytes: 3000000000, mtime_ms: 1765600000123.4567, detector_version: 7, mode: "all", result: '{"highlights":[]}' },
    { path: `${golden.root}\\g1.brep`, size_bytes: 1234, mtime_ms: 1765600000123, detector_version: 7, mode: "clips", result: "{}" },
  ]);

  const call = async (entry: any) => {
    const [repository, method] = entry.fn.split(".");
    const target: any = { FileRepository, GameRepository, PlayerRepository }[repository];
    const what = `filled: ${entry.fn}(${JSON.stringify(entry.args).slice(0, 300)})`;
    let result: unknown;
    let failed = false;
    try {
      result = numbers(await target[method](db, ...entry.args));
    } catch (err) {
      // (Through createDatabase's worker an error has only its code: the text is not compared.)
      failed = true;
    }
    same(`${what}: fails`, failed, entry.error !== undefined);
    if (!failed) {
      same(what, result, entry.result);
    }
  };
  const search = async (folder: string | null, filters: any[], entry: any, what: string) => {
    let rows: any[] | undefined;
    try {
      rows = await GameRepository.searchGames(db, folder, filters, entry.options);
    } catch (err) {
      rows = undefined;
    }
    same(`${what}: fails`, rows === undefined, entry.error !== undefined);
    if (rows === undefined) {
      return;
    }
    same(`${what}: ids`, rows.map((r) => r._id), entry.ids);
    if (entry.rowsFull) {
      same(`${what}: rows`, rows, entry.rowsFull);
    }
  };

  const firstDelete = golden.calls.findIndex((c: any) => c.fn === "FileRepository.deleteFileById");
  for (const entry of golden.calls.slice(0, firstDelete)) {
    await call(entry);
  }
  for (let i = 0; i < golden.searches.length; i++) {
    const entry = golden.searches[i];
    const what = `filled: search ${i} ${JSON.stringify(entry.filters)} ${JSON.stringify(entry.options)}`;
    await search(entry.folder, entry.filters, entry, what);
    if (entry.count !== undefined) {
      same(`${what}: count`, await GameRepository.countGames(db, entry.folder, entry.filters), entry.count);
      const paths = await GameRepository.getAllFilePaths(db, entry.folder, entry.filters, entry.options.orderBy);
      const idOf = (row: any) => golden.tables.file.find((f: any) => f.folder === row.folder && f.name === row.name)._id;
      same(`${what}: paths`, paths.map(idOf), entry.pathFileIds);
    }
  }
  for (const walk of golden.pages) {
    for (let i = 0; i < walk.pages.length; i++) {
      await search(walk.folder, walk.filters, walk.pages[i], `filled: page ${i} of ${JSON.stringify(walk.filters)} ${JSON.stringify(walk.orderBy)}`);
    }
  }
  for (const entry of golden.calls.slice(firstDelete)) {
    await call(entry);
  }
  for (const table of ["file", "game", "player"]) {
    const rows = await db.selectFrom(table).select("_id").orderBy("_id").execute();
    same(`filled: ${table} after the deletes`, rows.map((r: any) => r._id), golden.after.ids[table]);
  }
  await db.destroy();
  const after = inspect(file);
  same("filled: schema", after.master, fresh.master);
  same("filled: integrity_check", after.integrity, "ok");
  same("filled: foreign_key_check", after.foreignKeys, []);

  void kysely;
  console.log(`check_rust_db: ${comparisons} comparisons, all the same (${rustDir})`);
  process.exit(0);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
