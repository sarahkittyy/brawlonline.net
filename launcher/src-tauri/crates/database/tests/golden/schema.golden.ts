/* eslint-disable */
/**
 * The replay database as the TypeScript makes it: its schema after each migration, the statements
 * kysely runs to get there, and what `createDatabase` does (log lines, files, PRAGMAs) for a new
 * file, a current one, an old one, a broken one and one with migrations this launcher does not have.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/database/tests/golden/schema.golden.ts
 *
 * Writes schema.json and empty_m<N>.sqlite.gz (an empty database with the first N migrations) here.
 * The log lines and file names hold "<dir>" for the scratch folder and "<migrations>" for the
 * migrations folder. Made on Windows: the last two scenarios end differently elsewhere (a file that
 * is open can be renamed there).
 */
import fs from "fs";
import path from "path";

import {
  createDatabase,
  dumpMaster,
  goldenDir,
  kysely,
  listFiles,
  migrateToLatest,
  migrationNames,
  migrationsFolder,
  openLogged,
  providerOf,
  scratch,
  Sqlite,
  type Statement,
  takeLog,
  writeGz,
} from "./support";

const { sql } = kysely;

function isWrite(statement: Statement): boolean {
  return !/^\s*(select|pragma)/i.test(statement.sql) && !statement.sql.includes("sqlite_master");
}

/** A database file with the first `count` migrations, made as backupAndRecreateDatabase and then createDatabase do. */
async function makeFile(file: string, count: number, userVersion: number) {
  const fresh = new Sqlite(file);
  fresh.pragma(`user_version = ${userVersion}`);
  fresh.close();
  const statements: Statement[] = [];
  const { db } = openLogged(file, statements);
  await sql`PRAGMA journal_mode = WAL`.execute(db);
  await sql`PRAGMA synchronous = NORMAL`.execute(db);
  await sql`PRAGMA cache_size = -32000`.execute(db);
  await sql`PRAGMA temp_store = MEMORY`.execute(db);
  await sql`PRAGMA page_size = 8192`.execute(db);
  statements.length = 0;
  const results = await migrateToLatest(db, migrationsFolder, { customProvider: providerOf(count) });
  await db.destroy();
  return { statements, results };
}

function mask(dir: string, lines: string[]): string[] {
  return lines.map((line) => line.split(migrationsFolder).join("<migrations>").split(dir).join("<dir>"));
}

async function main() {
  const out: any = {};
  const memory = new Sqlite(":memory:");
  out.sqliteVersion = memory.prepare("select sqlite_version() as v").get().v;
  out.compileOptions = memory.pragma("compile_options").map((row: any) => row.compile_options);
  memory.close();
  out.migrationNames = migrationNames;

  // 1. Each level: what kysely runs, and the schema it leaves.
  const levelsDir = scratch("schema-levels");
  out.levels = [];
  for (let count = 1; count <= migrationNames.length; count++) {
    const file = path.join(levelsDir, `empty_m${count}.sqlite`);
    const { statements, results } = await makeFile(file, count, 2);
    const sqlite = new Sqlite(file);
    out.levels.push({
      migrations: count,
      results,
      writes: statements.filter(isWrite).map((s) => ({
        sql: s.sql,
        // The time a migration ran is the only parameter that changes.
        parameters: s.sql.includes('"kysely_migration"') && s.parameters.length === 2 ? [s.parameters[0], "<now>"] : s.parameters,
      })),
      master: dumpMaster(sqlite),
      migrationRows: sqlite.prepare("select name from kysely_migration").all().map((r: any) => r.name),
      lockRows: sqlite.prepare("select * from kysely_migration_lock").all(),
      userVersion: sqlite.pragma("user_version", { simple: true }),
      journalMode: sqlite.pragma("journal_mode", { simple: true }),
      pageSize: sqlite.pragma("page_size", { simple: true }),
      size: fs.statSync(file).size,
    });
    sqlite.close();
    writeGz(path.join(goldenDir, `empty_m${count}.sqlite.gz`), file);
  }

  // 2. createDatabase, by what it finds.
  out.createDatabase = [];
  const pragmasOf = async (db: any) => {
    const pragmas: Record<string, unknown> = {};
    for (const name of ["journal_mode", "synchronous", "cache_size", "temp_store", "page_size", "foreign_keys", "user_version", "auto_vacuum", "encoding", "busy_timeout", "wal_autocheckpoint"]) {
      const row = (await sql.raw(`PRAGMA ${name}`).execute(db)).rows[0] as any;
      pragmas[name] = Object.values(row)[0];
    }
    return pragmas;
  };
  const scenario = async (name: string, prepare: (file: string, dir: string) => Promise<void> | void, inMemory = false) => {
    const dir = scratch(`schema-${name}`);
    const file = path.join(dir, "replays.sqlite");
    await prepare(file, dir);
    const before = fs.existsSync(dir) ? listFiles(dir) : null;
    takeLog();
    const entry: any = { name, before };
    try {
      const db = await createDatabase(inMemory ? undefined : file);
      entry.log = mask(dir, takeLog());
      entry.open = listFiles(dir).map(([n]) => n);
      entry.pragmas = await pragmasOf(db);
      const master = (await sql.raw("select type, name, tbl_name, sql from sqlite_master").execute(db)).rows;
      // "latest": the same as the last level's.
      entry.master = JSON.stringify(master) === JSON.stringify(out.levels[out.levels.length - 1].master) ? "latest" : master;
      entry.migrationRows = (await sql.raw("select name from kysely_migration").execute(db)).rows.map((r: any) => r.name);
      entry.fileRows = (await sql.raw("select count(*) as n from file").execute(db)).rows[0].n;
      await db.destroy();
      entry.closed = listFiles(dir).map(([n, size]) => [n, n.endsWith(".bak") ? size : size > 0 ? "some" : 0]);
    } catch (err) {
      entry.log = mask(dir, takeLog());
      entry.error = mask(dir, [String(err)])[0];
      entry.open = fs.existsSync(dir) ? listFiles(dir).map(([n]) => n) : null;
    }
    out.createDatabase.push(entry);
  };

  await scenario("new", () => {});
  await scenario("current", async (file) => {
    await makeFile(file, migrationNames.length, 2);
    const sqlite = new Sqlite(file);
    sqlite.prepare("insert into file (folder, name) values ('f', 'kept.brep')").run();
    sqlite.close();
  });
  await scenario("old_user_version", async (file) => {
    await makeFile(file, 3, 1);
    const sqlite = new Sqlite(file);
    sqlite.prepare("insert into file (folder, name) values ('f', 'old.brep')").run();
    sqlite.close();
    fs.writeFileSync(`${file}.bak`, "an older backup");
  });
  await scenario("newer_user_version", async (file) => {
    await makeFile(file, migrationNames.length, 3);
  });
  await scenario("not_a_database", (file) => {
    fs.writeFileSync(file, "this is not a database, but it is longer than a hundred bytes so that SQLite reads a header from it.....");
  });
  await scenario("empty_file", (file) => {
    fs.writeFileSync(file, "");
  });
  for (let count = 1; count < migrationNames.length; count++) {
    await scenario(`partial_m${count}`, async (file) => {
      await makeFile(file, count, 2);
      const sqlite = new Sqlite(file);
      sqlite.prepare("insert into file (folder, name) values ('f', 'kept.brep')").run();
      sqlite.close();
    });
  }
  await scenario("memory", () => {}, true);
  await scenario("missing_directory", (_file, dir) => {
    fs.rmSync(dir, { recursive: true });
  });
  // These two leave the first try's database open (kysely's worker is never told to stop), so they come last.
  await scenario("future_migration", async (file) => {
    await makeFile(file, migrationNames.length, 2);
    const sqlite = new Sqlite(file);
    sqlite.prepare("insert into kysely_migration values ('20990101T0000_future', '2099-01-01T00:00:00.000Z')").run();
    sqlite.close();
  });
  await scenario("migrations_out_of_order", async (file) => {
    await makeFile(file, migrationNames.length, 2);
    const sqlite = new Sqlite(file);
    sqlite.prepare("delete from kysely_migration where name = ?").run(migrationNames[0]);
    sqlite.close();
  });

  fs.writeFileSync(path.join(goldenDir, "schema.json"), `${JSON.stringify(out, null, 1)}\n`);
  console.log(`schema.json: ${out.levels.length} levels, ${out.createDatabase.length} createDatabase scenarios`);
  process.exit(0);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
