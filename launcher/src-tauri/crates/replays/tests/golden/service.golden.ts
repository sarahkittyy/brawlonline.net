/* eslint-disable no-console, simple-import-sort/imports, import/first */
/**
 * highlight_service.ts on replays made here, step by step: what `cached`, `getHighlights` and
 * `getStats` answer, the cache's row after each, and the log, under five settings (highlights and
 * clips on and off, clip hotkeys set before and after a game's time) and for rows as an older
 * launcher or anything else could have left them (an older detector, no recorder or build in the
 * result, another file size, time or mode, a result that is no JSON).
 *
 * The Rust test replays the steps. The folder of the replays is written "<dir>".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/service.golden.ts > src-tauri/crates/replays/tests/golden/service.json
 */
// (First: it replaces Electron's modules for src/database.)
import {
  migrateToLatest,
  migrationNames,
  migrationsFolder,
  openLogged,
  providerOf,
} from "../../../database/tests/golden/support";
// (Then the log and the worker.)
import { takeLog } from "./_mocks";

import { HighlightService, type HighlightSettings } from "@replays/highlights/highlight_service";
import { mkdtempSync, rmSync, statSync, utimesSync, writeFileSync } from "fs";
import os from "os";
import path from "path";

import { file, info, layout, parts, simulate } from "./_games";
import { chunk, encode, header, rng, trailer, write } from "./_lib";

type Row = { size_bytes: number; mtime_ms: number; detector_version: number; mode: string; result: string };
type Step =
  | { op: "newDb" }
  | { op: "settings"; value: HighlightSettings }
  | { op: "cached" | "get" | "stats" | "row"; file: number }
  | { op: "setRow"; file: number; row: Row }
  | { op: "deleteRow"; file: number };

/** A game of two fighters with its INFO's fields set. */
function game(seed: number, frames: number, more: Record<string, unknown>, characters: number[]): Buffer {
  const r = rng(seed);
  const g = simulate(r, 2, frames, { scripts: true });
  const l = layout(r);
  const meta = { ...(info(r, 0x3, { characters }) as object), recorder: { port: 1 }, ...more };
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

const BUILD = { gameBuild: "pplus:0123456789abcdef0123456789abcdef" };
const FILES: (Buffer | null)[] = [
  game(1, 1500, { startTime: "2026-11-01T10:00:00.000Z", build: BUILD }, [0, 2]),
  game(2, 1200, { startTime: "2026-12-05T10:00:00.000Z", build: {} }, [0x0e, 0x0f]), // Zelda and Sheik
  Buffer.concat([header(), chunk("INFO", "{}")]), // no fighter memory
  Buffer.from("not a replay at all, not at all, not in the least"),
  null, // missing
  game(3, 900, { startTime: "the other day", recorder: undefined }, [7, 9]), // dated by its file
  game(4, 900, { build: BUILD, recorder: { port: 2 } }, [0x0f, 1]),
];
/** The files' modification times (seconds): 2026-12-01 10:00:00.5004 UTC and on. */
const mtimeOf = (i: number) => 1764583200.5004 + i * 1000;

const SETTINGS: HighlightSettings[] = [
  { detectHighlights: true, clipOnLrz: true, clipHotkeys: [] },
  { detectHighlights: true, clipOnLrz: false, clipHotkeys: [{ buttons: 0x300, since: 0 }] },
  { detectHighlights: false, clipOnLrz: true, clipHotkeys: [] },
  { detectHighlights: false, clipOnLrz: false, clipHotkeys: [] },
  {
    detectHighlights: true,
    clipOnLrz: true,
    clipHotkeys: [
      { buttons: 0x300, since: Date.parse("2026-01-01T00:00:00Z") },
      "junk" as never,
      { buttons: 0x1100, since: Date.parse("2026-12-01T00:00:00Z") },
    ],
  },
];

async function main() {
  const dir = mkdtempSync(path.join(os.tmpdir(), "golden-service-"));
  const pathOf = (i: number) => path.join(dir, `${i}.brep`);
  FILES.forEach((bytes, i) => {
    if (bytes) {
      writeFileSync(pathOf(i), bytes);
      utimesSync(pathOf(i), mtimeOf(i), mtimeOf(i));
    }
  });
  // (The folder, which is another at each run, is written as <dir>; a time taken, as N.)
  const told = (value: unknown) =>
    JSON.parse(
      JSON.stringify(value)
        .split(JSON.stringify(dir).slice(1, -1))
        .join("<dir>")
        .replace(/ in \d+ ms: /g, " in N ms: "),
    );

  let settings = SETTINGS[0];
  let sqlite: any;
  let db: any;
  let service!: HighlightService;
  const out: unknown[] = [];
  const rowOf = (i: number): Row | null =>
    sqlite
      .prepare(
        'select "size_bytes", "mtime_ms", "detector_version", "mode", "result" from "highlight_cache" where "path" = ?',
      )
      .get(pathOf(i)) ?? null;
  const run = async (step: Step) => {
    let output: unknown = null;
    try {
      if (step.op === "newDb") {
        await db?.destroy();
        ({ sqlite, db } = openLogged(":memory:", []));
        await migrateToLatest(db, migrationsFolder, { customProvider: providerOf(migrationNames.length) });
        service = new HighlightService(Promise.resolve(db), () => settings);
      } else if (step.op === "settings") {
        settings = step.value;
      } else if (step.op === "cached") {
        output = encode(await service.cached(pathOf(step.file)));
      } else if (step.op === "get") {
        output = encode(await service.getHighlights(pathOf(step.file)));
      } else if (step.op === "stats") {
        output = encode(await service.getStats(pathOf(step.file)));
      } else if (step.op === "row") {
        output = rowOf(step.file);
      } else if (step.op === "deleteRow") {
        sqlite.prepare('delete from "highlight_cache" where "path" = ?').run(pathOf(step.file));
      } else {
        const { row } = step;
        sqlite
          .prepare(
            'insert or replace into "highlight_cache" ("path", "size_bytes", "mtime_ms", "detector_version", "mode", "result") values (?, ?, ?, ?, ?, ?)',
          )
          .run(pathOf(step.file), row.size_bytes, row.mtime_ms, row.detector_version, row.mode, row.result);
      }
    } catch (err) {
      output = { error: String(err) };
    }
    // (The worker that cannot start here is the script's doing.)
    const log = takeLog().filter((line) => !line.includes("highlights worker:"));
    out.push(told({ ...step, output, log }));
    return output;
  };

  try {
    // Every file under every settings, in one database: a row is replaced as the settings change.
    await run({ op: "newDb" });
    for (const value of SETTINGS) {
      await run({ op: "settings", value });
      for (let i = 0; i < FILES.length; i++) {
        await run({ op: "cached", file: i });
        await run({ op: "get", file: i });
        await run({ op: "row", file: i });
        await run({ op: "cached", file: i });
      }
    }
    // The same again in the last settings: all from the cache.
    for (let i = 0; i < FILES.length; i++) {
      await run({ op: "get", file: i });
    }
    for (let i = 0; i < FILES.length; i++) {
      await run({ op: "stats", file: i });
    }

    // Rows as they could have been left.
    await run({ op: "newDb" });
    await run({ op: "settings", value: SETTINGS[0] });
    for (const i of [0, 1, 2, 6]) {
      await run({ op: "get", file: i });
      const fresh = (await run({ op: "row", file: i })) as Row;
      const result = JSON.parse(fresh.result);
      const without = (...keys: string[]) => {
        const copy = { ...result };
        for (const key of keys) {
          delete copy[key];
        }
        return JSON.stringify(copy);
      };
      const rows: Row[] = [
        { ...fresh, detector_version: 6 },
        { ...fresh, detector_version: 5 },
        { ...fresh, detector_version: 8 },
        { ...fresh, result: without("recorderPort") },
        { ...fresh, result: without("gameBuild") },
        { ...fresh, result: without("recorderPort", "gameBuild") },
        { ...fresh, detector_version: 6, result: without("gameBuild", "stocks", "stageId") },
        { ...fresh, result: JSON.stringify({ ...JSON.parse(without("recorderPort")), error: "could not be read" }) },
        { ...fresh, result: JSON.stringify({ ...JSON.parse(without("recorderPort")), error: "" }) },
        { ...fresh, result: JSON.stringify({ future: [1, { a: null }], ...result, later: 1.5 }) },
        { ...fresh, result: JSON.stringify({ later: "x", ...JSON.parse(without("recorderPort", "gameBuild")) }) },
        { ...fresh, mode: "h" },
        { ...fresh, mode: "hc-local-300" },
        { ...fresh, size_bytes: fresh.size_bytes + 1 },
        { ...fresh, mtime_ms: fresh.mtime_ms + 1 },
        { ...fresh, mtime_ms: fresh.mtime_ms + 0.5 },
        { ...fresh, result: "null" },
        { ...fresh, result: "not json" },
        { ...fresh, result: "" },
        // What the original throws on, with V8's text: version 6 without players, a null player,
        // a result that is a number, a text or true (its recorder cannot be set), JSON cut short.
        { ...fresh, detector_version: 6, result: without("players") },
        { ...fresh, detector_version: 6, result: JSON.stringify({ ...result, players: null }) },
        { ...fresh, detector_version: 6, result: JSON.stringify({ ...result, players: [null] }) },
        { ...fresh, result: "5" },
        { ...fresh, result: "1.5e300" },
        { ...fresh, result: '"abc"' },
        { ...fresh, result: "true" },
        { ...fresh, result: '{"players":' },
      ];
      for (const row of rows) {
        await run({ op: "setRow", file: i, row });
        await run({ op: "cached", file: i });
        await run({ op: "row", file: i });
        await run({ op: "get", file: i });
        await run({ op: "row", file: i });
      }
    }
    await db.destroy();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  write({
    files: FILES.map((bytes, i) => ({ bytes: bytes ? bytes.toString("base64") : null, mtime: mtimeOf(i) })),
    steps: out,
  });
  // (The service's idle timer would keep the script going for two minutes.)
  setTimeout(() => process.exit(0), 200);
}

void statSync;
main().catch((err) => {
  console.error(err);
  process.exit(1);
});
