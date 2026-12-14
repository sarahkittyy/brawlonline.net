/* eslint-disable */
/**
 * Shared by this folder's golden scripts: loads the launcher's database code (src/database) with
 * Electron's `app` and electron-log replaced, so `createDatabase` runs outside the launcher and
 * its log lines can be kept.
 *
 * Import this file first: it must be loaded before src/database is.
 */
import fs from "fs";
import Module from "module";
import path from "path";
import zlib from "zlib";

export const launcher = process.cwd();
export const goldenDir = __dirname;

/** What the code logged since the last `takeLog()`, as "<level>: <text>". */
const logged: string[] = [];
const fakeLog: Record<string, (...args: unknown[]) => void> = {};
for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
  fakeLog[level] = (...args: unknown[]) => logged.push(`${level}: ${args.join(" ")}`);
}
export function takeLog(): string[] {
  return logged.splice(0, logged.length);
}

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return { app: { isPackaged: false, getAppPath: () => path.join(launcher, "release", "app") } };
  }
  if (request === "electron-log") {
    return { __esModule: true, default: fakeLog };
  }
  return originalLoad.call(this, request, ...rest);
};

/** `require` as a file of src/database has it (better-sqlite3 and kysely are in src/node_modules). */
export const req = Module.createRequire(path.join(launcher, "src", "database", "index.js"));

export const Sqlite = req("better-sqlite3");
export const kysely = req("kysely");
export const { createDatabase } = req("./create_database");
export const { migrateToLatest } = req("./migrate_to_latest");
export const { FileRepository } = req("./repositories/file_repository");
export const { GameRepository } = req("./repositories/game_repository");
export const { PlayerRepository } = req("./repositories/player_repository");
export const { applyFilters } = req("./filters/apply");

export const migrationsFolder = path.join(launcher, "src", "database", "migrations");
export const migrationNames = fs
  .readdirSync(migrationsFolder)
  .filter((name) => name.endsWith(".ts"))
  .map((name) => name.slice(0, -3))
  .sort();

/** The first `count` migrations, as kysely's provider gives them. */
export function providerOf(count: number) {
  return {
    async getMigrations() {
      const migrations: Record<string, unknown> = {};
      for (const name of migrationNames.slice(0, count)) {
        migrations[name] = req(`./migrations/${name}`);
      }
      return migrations;
    },
  };
}

export type Statement = { sql: string; parameters: unknown[] };

/** A database as the tests' initTestDb makes it (better-sqlite3 in this thread), with every statement kept. */
export function openLogged(source: string, statements: Statement[]) {
  const sqlite = new Sqlite(source);
  const db = new kysely.Kysely({
    dialect: new kysely.SqliteDialect({ database: sqlite }),
    log: (event: any) => {
      if (event.level === "query") {
        statements.push({ sql: event.query.sql, parameters: [...event.query.parameters] });
      }
    },
  });
  return { sqlite, db };
}

export function dumpMaster(sqlite: any) {
  return sqlite.prepare("select type, name, tbl_name, sql from sqlite_master").all();
}

export function writeGz(file: string, source: string) {
  fs.writeFileSync(file, zlib.gzipSync(fs.readFileSync(source), { level: 9 }));
}

export function listFiles(dir: string): [string, number][] {
  return fs
    .readdirSync(dir)
    .sort()
    .map((name) => [name, fs.statSync(path.join(dir, name)).size]);
}

/** A scratch folder under E:\brawl-online-testing\tauri-launcher\database (or PPO_DATABASE_SCRATCH), emptied. */
export function scratch(name: string): string {
  const root = process.env.PPO_DATABASE_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\database";
  const dir = path.join(root, name);
  fs.rmSync(dir, { recursive: true, force: true });
  fs.mkdirSync(dir, { recursive: true });
  return dir;
}

export function mulberry32(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
