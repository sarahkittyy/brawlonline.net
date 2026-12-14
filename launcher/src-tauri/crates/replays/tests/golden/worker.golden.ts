/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any */
/**
 * The highlights worker's life as highlight_service.ts and utils/register_worker.ts lead it: made at
 * the first call, kept while calls come, ended by the two-minute idle timer and at the quit, and
 * what is logged when it cannot start ("finding them on the main thread"). Only the thread itself
 * is stood in for (threads' `spawn` answers an object that runs the worker's functions here, or
 * fails); register_worker.ts and the service are the real ones. The idle timer (a setTimeout of two
 * minutes) is kept and fired by the script.
 *
 * The Rust test replays the steps with the service's own thread. The folder is written "<dir>".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/worker.golden.ts > src-tauri/crates/replays/tests/golden/worker.json
 */
// (First: it replaces Electron's modules for src/database.)
import {
  migrateToLatest,
  migrationNames,
  migrationsFolder,
  openLogged,
  providerOf,
} from "../../../database/tests/golden/support";

import { EventEmitter } from "events";
import fs from "fs";
import Module from "module";
import os from "os";
import path from "path";

/** What was logged since the last take: "<level> (<scope>): <text>". */
const logged: string[] = [];
const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => logged.push(`${level} (${scope}): ${args.join(" ")}`);
  }
  return log;
};
const fakeLog = { ...logOf(""), scope: (name: string) => logOf(name) };
const app = Object.assign(new EventEmitter(), { isPackaged: false, getAppPath: () => process.cwd() });
let spawnError: string | null = null;
let spawned = 0;
const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron-log") {
    return { __esModule: true, default: fakeLog };
  }
  if (request === "electron") {
    return { app };
  }
  if (request === "threads") {
    return {
      Worker: class {},
      // The worker's functions, run here.
      spawn: async () => {
        if (spawnError !== null) {
          throw new Error(spawnError);
        }
        spawned += 1;
        const { analyzeReplay } = require("@replays/highlights/analyze_replay");
        const { readStats } = require("@replays/stats/brawl_stats");
        return {
          dispose: async () => undefined,
          analyzeReplay: (p: string, o: unknown) => analyzeReplay(p, o),
          calculateStats: (p: string) => readStats(p),
        };
      },
      Thread: { terminate: async () => undefined },
    };
  }
  return originalLoad.call(this, request, ...rest);
};

// The idle timer: kept, and fired by the script.
const IDLE_MS = 2 * 60_000;
let idleTimers: { fn: () => void; cleared: boolean }[] = [];
const realSetTimeout = global.setTimeout;
const realClearTimeout = global.clearTimeout;
(global as any).setTimeout = (fn: () => void, ms: number, ...args: unknown[]) => {
  if (ms === IDLE_MS) {
    const timer = { fn, cleared: false };
    idleTimers.push(timer);
    return timer;
  }
  return realSetTimeout(fn, ms, ...args);
};
(global as any).clearTimeout = (timer: any) => {
  if (timer && typeof timer === "object" && "cleared" in timer) {
    timer.cleared = true;
    return;
  }
  realClearTimeout(timer);
};

import { HighlightService } from "@replays/highlights/highlight_service";

import { file, info, layout, parts, simulate } from "./_games";
import { chunk, rng, trailer, write } from "./_lib";

function game(seed: number, frames: number): Buffer {
  const r = rng(seed);
  const g = simulate(r, 2, frames, { scripts: true });
  const l = layout(r);
  const meta = { ...(info(r, 0x3, { characters: [0, 2] }) as object), recorder: { port: 1 } };
  const before = file(parts(g, { layout: l, info: meta, fighterPorts: 0x3, firstFrame: 0 }));
  const endg = {
    endMethod: "game",
    firstFrame: 0,
    lastFrame: frames - 1,
    finalFrame: frames - 1,
    winnerPort: 1,
    players: [],
  };
  return Buffer.concat([before, chunk("ENDG", JSON.stringify(endg)), trailer(before.length, frames - 1)]);
}

const FILES = [game(1, 600), game(2, 700), game(3, 500), Buffer.from("not a replay")];

type Step =
  | { op: "stats" | "get"; file: number }
  | { op: "idle" }
  | { op: "quit" }
  | { op: "spawnFails"; message: string | null };

async function main() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "highlights-worker-"));
  const out: unknown[] = [];
  try {
    FILES.forEach((bytes, i) => fs.writeFileSync(path.join(dir, `${i}.brep`), bytes));
    const { db } = openLogged(":memory:", []);
    await migrateToLatest(db, migrationsFolder, { customProvider: providerOf(migrationNames.length) });
    const settings = { detectHighlights: true, clipOnLrz: true, clipHotkeys: [] };
    const service = new HighlightService(Promise.resolve(db), () => settings);
    logged.splice(0, logged.length);
    const run = async (step: Step) => {
      let answer: unknown = null;
      if (step.op === "stats" || step.op === "get") {
        const p = path.join(dir, `${step.file}.brep`);
        try {
          const result: any = step.op === "stats" ? await service.getStats(p) : await service.getHighlights(p);
          answer = step.op === "stats" ? { ok: true } : { ok: true, error: result.error ?? null };
        } catch (err) {
          answer = { error: String(err) };
        }
      } else if (step.op === "idle") {
        // The idle timers set and not cleared fire, as two minutes would make them.
        const due = idleTimers.filter((t) => !t.cleared);
        idleTimers = [];
        for (const t of due) {
          t.fn();
        }
        answer = due.length;
      } else if (step.op === "quit") {
        app.emit("quit");
      } else {
        spawnError = step.message;
      }
      // (What a fired timer or the quit started.)
      for (let i = 0; i < 20; i++) {
        await new Promise((resolve) => setImmediate(resolve));
      }
      const log = logged.splice(0, logged.length).map((line) =>
        line
          .split(dir)
          .join("<dir>")
          .replace(/ in \d+ ms: /, " in N ms: "),
      );
      out.push({ ...step, answer, log });
    };

    await run({ op: "stats", file: 0 });
    await run({ op: "get", file: 0 });
    await run({ op: "get", file: 3 });
    await run({ op: "stats", file: 3 });
    await run({ op: "idle" });
    await run({ op: "idle" });
    await run({ op: "get", file: 1 });
    await run({ op: "quit" });
    await run({ op: "idle" });
    await run({ op: "spawnFails", message: "Timeout: the worker did not start" });
    await run({ op: "stats", file: 1 });
    await run({ op: "get", file: 2 });
    await run({ op: "spawnFails", message: null });
    await run({ op: "stats", file: 2 });
    await run({ op: "idle" });
    await run({ op: "stats", file: 0 });
    await run({ op: "quit" });
    await db.destroy();
    write({
      files: FILES.map((bytes) => bytes.toString("base64")),
      spawned,
      steps: out,
    });
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

main().then(
  () => process.exit(0),
  (err) => {
    console.error(err);
    process.exit(1);
  },
);
