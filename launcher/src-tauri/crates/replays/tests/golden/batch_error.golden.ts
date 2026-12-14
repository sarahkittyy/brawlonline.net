/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any */
/**
 * What the launcher's log says when a batch of new replays has files SQLite refuses: the database
 * as the launcher makes it (createDatabase: kysely-sqlite-worker, better-sqlite3 in a worker thread,
 * whose errors reach the main thread as structured clones), and the log lines formatted as
 * electron-log formats a call's arguments (its `toString` transform: the pass through JSON, then
 * util.format). A file that is no replay and a replay without players make the players' insert
 * fail ("Failed to add N replay(s): ", err).
 *
 * The Rust test writes the same files and searches the folder with the Rust provider. The folder is
 * written "<dir>"; lines with a duration are left out.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/batch_error.golden.ts > src-tauri/crates/replays/tests/golden/batch_error.json
 */
// (First: it replaces Electron's modules for src/database.)
import "../../../database/tests/golden/support";

import fs from "fs";
import Module from "module";
import os from "os";
import path from "path";

// electron-log, its arguments formatted as its file transport formats them.
const { toString } = require(path.join(process.cwd(), "node_modules/electron-log/src/node/transforms/object.js"));
const logged: string[] = [];
const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...data: unknown[]) => logged.push(`${level} (${scope}): ${toString({ data, transport: {} })}`);
  }
  return log;
};
const fakeLog = { ...logOf(""), scope: (name: string) => logOf(name) };
const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron-log") {
    return { __esModule: true, default: fakeLog };
  }
  return originalLoad.call(this, request, ...rest);
};

import { createDatabase } from "@database/create_database";
import { DatabaseReplayProvider } from "@replays/database_replay_provider/database_replay_provider";

import { chunk, header, write } from "./_lib";

// (kysely warns about `orderBy(array)` on the console: not into the file.)
const consoleLog = console.log;
console.log = (...args: unknown[]) => console.error(...args);

function replay(players: unknown[]): Buffer {
  const meta = { players, startTime: "2026-11-01T10:00:00.000Z", mode: "ranked", recorder: { port: 1 } };
  return Buffer.concat([header(), chunk("INFO", JSON.stringify(meta), true)]);
}

const FILES: [string, Buffer][] = [
  [
    "a_good.brep",
    replay([{ port: 1, uid: "u1", displayName: "One", connectCode: "ONE#1", characterId: 3, costume: 0 }]),
  ],
  ["b_no_players.brep", replay([])],
  ["c_not_a_replay.brep", Buffer.from("not a replay")],
];

async function main() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "batch-error-"));
  try {
    for (const [name, bytes] of FILES) {
      fs.writeFileSync(path.join(dir, name), bytes);
    }
    const db = await createDatabase(undefined);
    logged.splice(0, logged.length);
    const provider = new DatabaseReplayProvider(db);
    const result = await provider.searchReplays(dir, 20, undefined, undefined, undefined, undefined);
    const lines = logged.splice(0, logged.length);
    await db.destroy();
    console.log = consoleLog;
    write({
      files: FILES.map(([name, bytes]) => ({ name, base64: bytes.toString("base64") })),
      listed: result.files.map((f: any) => f.fileName),
      // The lines that carry no time.
      log: lines.filter((line) => !/\d+ ?ms\b|files\/sec/.test(line)).map((line) => line.split(dir).join("<dir>")),
    });
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
