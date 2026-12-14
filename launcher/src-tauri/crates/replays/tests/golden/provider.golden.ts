/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any */
/**
 * The replay list on folders of replays made here, step by step: DatabaseReplayProvider (with and
 * without its pool of indexing workers) indexes a tree, lists it in pages and orders, finds a
 * match's replays, loads single files, notices files and folders that came and went, and deletes.
 * Each step has its answer, the statements kysely ran, the progress events, the log, and where
 * asked every row of the three tables.
 *
 * The Rust test makes the same tree and replays the steps. The tree's folder is written "<dir>", a
 * file's creation time "<birth>", a time taken "N".
 *
 * The worker threads are not threads here: `registerWorker` gives the worker's own methods
 * (replay_indexing.worker.ts, taken from its `expose`), so the pool and its manager run as they
 * are. The lines register_worker.ts logs are written by this script's stand-in for it.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/provider.golden.ts > src-tauri/crates/replays/tests/golden/provider.json
 */
// (First: it replaces Electron's modules for src/database.)
import {
  migrateToLatest,
  migrationNames,
  migrationsFolder,
  openLogged,
  providerOf,
  type Statement,
} from "../../../database/tests/golden/support";
// (Then the log.)
import { takeLog } from "./_mocks";

import fs from "fs";
import Module from "module";
import os from "os";
import path from "path";

process.env.TZ = "Europe/Stockholm";

// (kysely warns about `orderBy(array)` on the console: not into the file.)
const consoleLog = console.log;
console.log = (...args: unknown[]) => console.error(...args);

/** shell.trashItem: the paths it was given; a file named "keep" is refused, the others are removed. */
const trashed: string[] = [];
let exposed: any = null;
let cpuCount = 8;
(os as any).cpus = () => new Array(cpuCount).fill({});

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: { isPackaged: false, getAppPath: () => process.cwd() },
      shell: {
        trashItem: async (p: string) => {
          trashed.push(p);
          if (p.includes("keep")) {
            throw new Error("Failed to move item to trash");
          }
          fs.rmSync(p);
        },
      },
    };
  }
  if (request === "threads/worker") {
    return {
      expose: (methods: unknown) => {
        exposed = methods;
      },
    };
  }
  if (request === "utils/register_worker") {
    // (register_worker.ts, without the thread.)
    const log = require("electron-log").default;
    return {
      registerWorker: async (workerName: string) => {
        log.debug(`Spawning worker [${workerName}]...`);
        await Promise.resolve();
        if (!exposed) {
          require("@replays/replay_indexing_pool/replay_indexing.worker");
        }
        let isTerminated = false;
        const worker = {
          parseReplayFile: (folder: string, filename: string) => exposed.parseReplayFile(folder, filename),
          parseReplayFileBatch: (folder: string, filenames: string[]) =>
            exposed.parseReplayFileBatch(folder, filenames),
          terminate: async () => {
            if (isTerminated) {
              return;
            }
            isTerminated = true;
            log.debug(`Disposing worker [${workerName}]...`);
            await exposed.dispose();
            log.debug(`Terminating worker thread [${workerName}]...`);
            await Promise.resolve();
          },
        };
        log.debug(`Worker [${workerName}] spawned successfully`);
        return worker;
      },
    };
  }
  return originalLoad.call(this, request, ...rest);
};

import { DatabaseReplayProvider } from "@replays/database_replay_provider/database_replay_provider";
import { createManagedReplayIndexingPool } from "@replays/replay_indexing_pool/replay_indexing_pool_manager";

import { chunk, encode, header, trailer, write } from "./_lib";

const SCRATCH = process.env.PPO_REPLAYS_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\replays2";

type Player = {
  port: number;
  name?: string;
  code?: string;
  character?: number;
  costume?: number;
  team?: number | null;
};
type Game = {
  players?: Player[];
  startTime?: string;
  mode?: string;
  matchId?: string;
  gameIndex?: number;
  isTeams?: boolean;
  stageId?: number;
  stocks?: number;
  minutes?: number;
  build?: Record<string, unknown>;
  end?: Record<string, unknown> | null;
};

function replay(g: Game): Buffer {
  const meta = {
    players: (g.players ?? []).map((p) => ({
      port: p.port,
      uid: `uid-${p.port}`,
      displayName: p.name ?? `Player ${p.port}`,
      connectCode: p.code ?? `P${p.port}#${100 + p.port}`,
      characterId: p.character ?? 10 + p.port,
      costume: p.costume ?? p.port,
      teamId: p.team,
    })),
    startTime: g.startTime,
    mode: g.mode,
    matchId: g.matchId,
    gameIndex: g.gameIndex,
    isTeams: g.isTeams,
    stageId: g.stageId,
    rules: { stocks: g.stocks, timeMinutes: g.minutes },
    build: g.build ?? {
      sim: 4,
      pplus: "3.1.5",
      dolphin: "0.2.44",
      gameBuild: `Project+:${"0123456789abcdef".repeat(2)}`,
    },
    recorder: { port: 1 },
  };
  const before = Buffer.concat([header(), chunk("INFO", JSON.stringify(meta), true)]);
  if (g.end === null) {
    return before;
  }
  const end = {
    endMethod: "game",
    firstFrame: 0,
    lastFrame: 5000,
    finalFrame: 5000,
    winnerPort: 1,
    players: [],
    ...g.end,
  };
  return Buffer.concat([before, chunk("ENDG", JSON.stringify(end)), trailer(before.length, 5000)]);
}

const two = (a: Partial<Player> = {}, b: Partial<Player> = {}): Player[] => [
  { port: 1, ...a },
  { port: 2, ...b },
];
const GARBAGE = Buffer.from("not a replay at all, not at all, not in the least");
const MANY = 7;

/** The tree at the start: a path under the root and its bytes (null: a folder). */
function tree(): [string, Buffer | null][] {
  const files: [string, Buffer | null][] = [
    [
      "root.brep",
      replay({
        players: two({ name: "Alice" }, { name: "Bob" }),
        startTime: "2026-09-30T18:00:00.000Z",
        mode: "direct",
      }),
    ],
    [
      "2026-10/2026-10-12 2314 Ranked G1 - A (Zelda) vs B (Lucas).brep",
      replay({
        players: two({ name: "Alice", character: 14 }, { name: "Bob", character: 27 }),
        startTime: "2026-10-12T21:14:00.000Z",
        mode: "ranked",
        matchId: "mode.ranked-77",
        gameIndex: 1,
        stageId: 2,
        stocks: 3,
        minutes: 8,
      }),
    ],
    [
      "2026-10/G2.brep",
      replay({
        players: two({ name: "Alice", character: 14 }, { name: "Bob", character: 27 }),
        startTime: "2026-10-12T21:20:00.000Z",
        mode: "ranked",
        matchId: "mode.ranked-77",
        gameIndex: 2,
        stageId: 33,
        stocks: 3,
        minutes: 0,
        end: { endMethod: "quit", winnerPort: null, lastFrame: 900 },
      }),
    ],
    [
      "2026-10/G3.brep",
      replay({
        players: two({ name: "Alice", character: 15 }, { name: "Bobby", character: 27 }),
        startTime: "2026-10-12T21:25:00+02:00",
        mode: "ranked",
        matchId: "mode.ranked-77",
        gameIndex: 3,
        end: { winnerPort: "draw", lastFrame: 28800 },
      }),
    ],
    [
      "2026-10/teams.brep",
      replay({
        players: [
          { port: 1, team: 0, name: "Alice" },
          { port: 2, team: 1, name: "Bob" },
          { port: 3, team: null, name: "Çağla" },
          { port: 4, team: 1, name: "デデデ \u{1F3AE}", code: "" },
        ],
        startTime: "2026-10-20T10:00:00",
        mode: "teams",
        matchId: "room-5",
        isTeams: true,
        stageId: 0,
        end: { winnerPort: 2, lastFrame: 7000 },
      }),
    ],
    ["2026-10/unfinished.brep", replay({ players: two(), mode: "unranked", matchId: "88", end: null })],
    ["2026-10/Game_20261012T211400.brep", GARBAGE],
    ["2026-10/Game_20261301T000000.brep", GARBAGE],
    ["2026-10/empty.brep", Buffer.alloc(0)],
    ["2026-10/notes.txt", Buffer.from("notes")],
    ["2026-10/UPPER.BREP", replay({ players: [], startTime: "2026-10-01T00:00:00Z" })],
    ["2026-10/folder.brep", null],
    [
      "2026-11/desync.brep",
      replay({
        players: two({ name: "Carol", code: "CAR#1" }, { name: "Alice" }),
        startTime: "2026-11-02T10:00:00.000Z",
        mode: "unranked",
        matchId: "88",
        gameIndex: 1,
        build: { sim: 4, pplus: "3.1.5", dolphin: "0.2.44" },
        end: { endMethod: "desync", winnerPort: null, lastFrame: 100 },
      }),
    ],
    [
      "2026-11/other.brep",
      replay({
        players: two({ name: "Carol", code: "CAR#1" }, { name: "Dave", code: "DAVE#9" }),
        startTime: "2026-11-02T10:05:00.000Z",
        mode: "unranked",
        matchId: "88",
        gameIndex: 2,
        build: { sim: 4, gameBuild: `Legacy TE:${"ab".repeat(16)}` },
        end: { endMethod: "disconnect", winnerPort: null, lastFrame: -1 },
      }),
    ],
    ["deep/a/b/c/x.brep", replay({ players: two(), startTime: "2026-08-01T00:00:00Z", matchId: "9" })],
    ["deep/a/b/c/d/y.brep", replay({ players: two(), startTime: "2026-08-02T00:00:00Z" })],
    ["empty", null],
    [
      "\u00dcn\u00ef \u{1F3AE}/\u00e9 \u{1F3AE}.brep",
      replay({ players: two({ name: "\u00c9 \u{1F3AE}" }), startTime: "2026-07-01T00:00:00Z" }),
    ],
  ];
  for (let i = 0; i < MANY; i++) {
    files.push([
      `zz-many/g${i}.brep`,
      replay({
        players: two({ name: `M${i % 3}`, code: `M#${i % 3}`, character: i % 2 }, { name: "Zed", code: "ZED#0" }),
        startTime: i === 3 ? undefined : `2026-12-0${1 + (i % 4)}T12:00:00.000Z`,
        matchId: `many-${i >> 1}`,
        gameIndex: 1 + (i & 1),
        end: i === 5 ? null : { winnerPort: 1 + (i & 1), lastFrame: [300, 100, 300, 200, 100, 0, 900][i] },
      }),
    ]);
  }
  return files;
}

type Order = { field: "startTime" | "lastFrame"; direction?: "asc" | "desc" };
type Step =
  | { op: "newDb"; pool: number | null }
  | { op: "put"; file: string; bytes: string | null }
  | { op: "remove" | "touch"; file: string }
  | { op: "rename"; file: string; to: string }
  | {
      op: "search";
      folder?: string;
      limit: number;
      continuation?: string | "<last>";
      orderBy?: Order;
      filters?: unknown[];
    }
  | { op: "walk"; folder?: string; limit: number; orderBy?: Order; filters?: unknown[] }
  | { op: "paths"; folder?: string; orderBy?: Order; filters?: unknown[] }
  | { op: "matches"; matchIds: string[]; folders: string[] }
  | { op: "players"; query: string; limit: number }
  | { op: "versions" | "rows" | "terminate" | "poolSize" }
  | { op: "load"; files: string[] }
  | { op: "delete"; names: string[]; more: string[] }
  | { op: "stats" | "stadium"; file: string }
  | { op: "race"; folders: string[] };

async function main() {
  fs.mkdirSync(SCRATCH, { recursive: true });
  const dir = fs.mkdtempSync(path.join(SCRATCH, "provider-"));
  // (The tree is in <dir>/tree; a step's path is one under it, or beside it with "../".)
  const real = (rel: string) => path.join(dir, "tree", ...rel.split("/"));
  const births = new Set<string>();
  // A replay without a start time of its own is listed by its file's creation time: no two files
  // are made in the same millisecond, so the lists' order is the order the files were made in at
  // every run. (The file system's clock is coarser than Date.now(): a file made beside the tree says
  // when it has moved on.)
  let latestBirth = 0;
  let probes = 0;
  const birthOf = (p: string) => Math.round(fs.statSync(p).birthtimeMs);
  const waitForALaterBirth = () => {
    for (;;) {
      const probe = path.join(dir, `probe-${probes++}`);
      fs.writeFileSync(probe, "");
      const birth = birthOf(probe);
      fs.rmSync(probe);
      if (birth > latestBirth) {
        return;
      }
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 1);
    }
  };
  const put = (rel: string, bytes: Buffer | null) => {
    if (bytes === null) {
      fs.mkdirSync(real(rel), { recursive: true });
      return;
    }
    fs.mkdirSync(path.dirname(real(rel)), { recursive: true });
    waitForALaterBirth();
    fs.writeFileSync(real(rel), bytes);
    latestBirth = Math.max(latestBirth, birthOf(real(rel)));
    births.add(fs.statSync(real(rel)).birthtime.toISOString());
  };
  // (The folder, which is another at each run, is written <dir>; a file's creation time, <birth>;
  // a time taken, N.)
  const told = (value: unknown) => {
    let text = JSON.stringify(value).split(JSON.stringify(dir).slice(1, -1)).join("<dir>");
    for (const birth of births) {
      text = text.split(birth).join("<birth>");
    }
    return JSON.parse(
      text
        .replace(/\b\d+ms\b/g, "Nms")
        .replace(/\((?:avg )?(?:\d+|Infinity|NaN) files\/sec/g, (m) =>
          m.replace(/(\d+|Infinity|NaN) files/, "N files"),
        ),
    );
  };

  // (A page's token holds the last game's start time, which is the file's creation time when
  // nothing else says it: written "<token <birth>,ID>".)
  const tokenTold = (token: string | undefined) => {
    if (token === undefined) {
      return token;
    }
    const text = Buffer.from(token, "base64").toString();
    for (const birth of births) {
      if (text.startsWith(`${birth},`)) {
        return `<token <birth>${text.slice(birth.length)}>`;
      }
    }
    return token;
  };

  let sqlite: any;
  let db: any;
  let manager: ReturnType<typeof createManagedReplayIndexingPool> | undefined;
  let provider!: DatabaseReplayProvider;
  const statements: Statement[] = [];
  const out: unknown[] = [];
  let last: string | undefined;

  const rows = () => ({
    file: sqlite.prepare('select * from "file" order by "_id"').all(),
    game: sqlite.prepare('select * from "game" order by "_id"').all(),
    player: sqlite.prepare('select * from "player" order by "_id"').all(),
  });
  const idOf = (rel: string): string => {
    const p = real(rel);
    const row = sqlite
      .prepare('select "_id" from "file" where "folder" = ? and "name" = ?')
      .get(path.dirname(p), path.basename(p));
    return row ? String(row._id) : "-1";
  };
  const folderOf = (folder?: string) => (folder === undefined ? undefined : real(folder));

  const run = async (step: Step) => {
    const events: unknown[] = [];
    const onProgress = (progress: unknown) => events.push(progress);
    let output: unknown = null;
    try {
      if (step.op === "newDb") {
        await manager?.terminate();
        await db?.destroy();
        ({ sqlite, db } = openLogged(":memory:", statements));
        await migrateToLatest(db, migrationsFolder, { customProvider: providerOf(migrationNames.length) });
        statements.length = 0;
        takeLog();
        manager = undefined;
        if (step.pool !== null) {
          cpuCount = step.pool;
          manager = createManagedReplayIndexingPool();
        }
        provider = new DatabaseReplayProvider(db, manager);
      } else if (step.op === "put") {
        put(step.file, step.bytes === null ? null : Buffer.from(step.bytes, "base64"));
      } else if (step.op === "remove") {
        fs.rmSync(real(step.file), { recursive: true });
      } else if (step.op === "rename") {
        fs.renameSync(real(step.file), real(step.to));
      } else if (step.op === "touch") {
        fs.utimesSync(real(step.file), 1764583200.5, 1764583200.5);
      } else if (step.op === "search") {
        const continuation = step.continuation === "<last>" ? last : step.continuation;
        const result = await provider.searchReplays(
          folderOf(step.folder),
          step.limit,
          continuation,
          step.orderBy,
          step.filters as never,
          onProgress as never,
        );
        last = result.continuation;
        output = encode({ ...result, continuation: tokenTold(result.continuation) });
      } else if (step.op === "walk") {
        // Every page to the end: the names, and each page's token.
        const pages: unknown[] = [];
        let continuation: string | undefined;
        for (let n = 0; n < 50; n++) {
          const result = await provider.searchReplays(
            folderOf(step.folder),
            step.limit,
            continuation,
            step.orderBy,
            step.filters as never,
            onProgress as never,
          );
          pages.push({
            names: result.files.map((f) => f.fileName),
            continuation: encode(tokenTold(result.continuation)),
            totalCount: encode(result.totalCount),
            gameBuilds: encode((result as any).gameBuilds),
          });
          continuation = result.continuation;
          if (!continuation) {
            break;
          }
        }
        output = pages;
      } else if (step.op === "paths") {
        output = await provider.getAllFilePaths(folderOf(step.folder), step.orderBy, step.filters as never);
      } else if (step.op === "matches") {
        const found = await provider.findReplaysForMatches(step.matchIds, step.folders.map(real));
        // (The keys' order is part of the answer.)
        output = { keys: Object.keys(found), found };
      } else if (step.op === "players") {
        output = await provider.searchPlayers(step.query, step.limit);
      } else if (step.op === "versions") {
        output = await provider.versionCounts();
      } else if (step.op === "rows") {
        output = rows();
      } else if (step.op === "load") {
        for (const f of step.files) {
          // (A folder given as a file has a creation time too.)
          if (fs.existsSync(real(f))) {
            births.add(fs.statSync(real(f)).birthtime.toISOString());
          }
        }
        const settled = await Promise.allSettled(step.files.map((f) => provider.loadFile(real(f))));
        output = settled.map((s) => (s.status === "fulfilled" ? encode(s.value) : { error: String(s.reason) }));
      } else if (step.op === "delete") {
        trashed.length = 0;
        await provider.deleteReplays([...step.names.map(idOf), ...step.more]);
        output = { trashed: [...trashed] };
      } else if (step.op === "stats") {
        output = encode(await provider.calculateGameStats(real(step.file)));
      } else if (step.op === "stadium") {
        output = encode(await provider.calculateStadiumStats(real(step.file)));
      } else if (step.op === "terminate") {
        await manager?.terminate();
      } else if (step.op === "poolSize") {
        output = { size: manager?.getPoolSize() ?? null, active: manager?.isPoolActive() ?? null };
      } else {
        // Two searches at once: the first is superseded by the second.
        const settled = await Promise.allSettled(
          step.folders.map((f) =>
            provider.searchReplays(real(f), 3, undefined, undefined, undefined, onProgress as never),
          ),
        );
        output = settled.map((s) =>
          s.status === "fulfilled"
            ? { names: s.value.files.map((f) => f.fileName), totalCount: encode(s.value.totalCount) }
            : { error: String(s.reason) },
        );
      }
    } catch (err) {
      output = { error: String(err) };
    }
    out.push(told({ ...step, output, statements: statements.splice(0, statements.length), events, log: takeLog() }));
  };

  const first = tree();
  const b64 = (bytes: Buffer | null) => (bytes === null ? null : bytes.toString("base64"));
  const ranked = [{ type: "ranked", isRanked: true }];
  const scenario = async (pool: number | null) => {
    await run({ op: "newDb", pool });
    await run({ op: "poolSize" });
    await run({ op: "search", folder: "", limit: 5 });
    await run({ op: "poolSize" });
    await run({ op: "rows" });
    await run({ op: "search", folder: "", limit: 5 });
    await run({ op: "search", folder: "", limit: 5, continuation: "<last>" });
    await run({ op: "search", limit: 4, orderBy: { field: "lastFrame" } });
    await run({ op: "search", limit: 4, orderBy: { field: "lastFrame" }, continuation: "<last>" });
    await run({ op: "search", folder: "missing", limit: 5 });
    await run({ op: "search", folder: "2026-10/notes.txt", limit: 5 });
    await run({ op: "search", folder: "zz-many", limit: 20, filters: ranked });
    await run({
      op: "search",
      folder: "",
      limit: 3,
      filters: ranked,
      orderBy: { field: "startTime", direction: "asc" },
    });
    await run({ op: "search", folder: "", limit: 5, continuation: "bm9wZQ==" });
    await run({ op: "search", folder: "", limit: 5, continuation: Buffer.from("null,1").toString("base64") });
    await run({
      op: "search",
      folder: "",
      limit: 5,
      orderBy: { field: "lastFrame", direction: "asc" },
      continuation: Buffer.from("abc,1").toString("base64"),
    });
    await run({ op: "search", folder: "", limit: 0 });
    await run({ op: "search", folder: "", limit: -1 });
    await run({ op: "search", folder: "", limit: -1, orderBy: { field: "lastFrame" } });
    await run({ op: "search", folder: "", limit: 2.5 });
    for (const orderBy of [
      undefined,
      { field: "startTime", direction: "asc" },
      { field: "lastFrame" },
      { field: "lastFrame", direction: "asc" },
    ] as (Order | undefined)[]) {
      await run({ op: "walk", folder: "", limit: 4, orderBy });
      await run({ op: "walk", limit: 7, orderBy });
    }
    await run({ op: "walk", folder: "zz-many", limit: 1 });
    await run({ op: "walk", folder: "", limit: 2, filters: [{ type: "textSearch", query: "alice" }] });
    await run({ op: "paths", folder: "" });
    await run({ op: "paths", orderBy: { field: "lastFrame", direction: "asc" } });
    await run({ op: "paths", folder: "2026-10", orderBy: { field: "startTime" }, filters: ranked });
    await run({ op: "paths", folder: "missing" });
    await run({ op: "versions" });
    for (const [query, limit] of [
      ["a", 5],
      ["  P1#  ", 20],
      ["", 3],
      ["zed", 1],
      ["100%_", 20],
      ["\u00c7A\u011eLA", 20],
    ] as [string, number][]) {
      await run({ op: "players", query, limit });
    }
    const matchIds = ["mode.ranked-77", "88", "", "nope", "9", "many-1", "88", "room-5", "__proto__"];
    await run({ op: "matches", matchIds, folders: ["", "missing", "2026-10"] });
    await run({ op: "matches", matchIds, folders: [] });
    await run({ op: "touch", file: "2026-11/desync.brep" });
    await run({ op: "put", file: "2026-10/G2.brep", bytes: b64(GARBAGE) });
    await run({ op: "remove", file: "2026-10/G3.brep" });
    await run({ op: "matches", matchIds: ["88", "mode.ranked-77"], folders: [] });
    await run({ op: "matches", matchIds: ["88", "mode.ranked-77"], folders: ["2026-10"] });
    await run({
      op: "put",
      file: "2026-10/G2.brep",
      bytes: b64(first.find(([name]) => name === "2026-10/G2.brep")![1]),
    });
    await run({
      op: "put",
      file: "2026-10/G3.brep",
      bytes: b64(first.find(([name]) => name === "2026-10/G3.brep")![1]),
    });

    // Single files: in the index, not in it (twice at once), not a replay, not there, a folder.
    await run({
      op: "put",
      file: "../loose/new.brep",
      bytes: b64(replay({ players: two(), startTime: "2026-06-01T00:00:00Z" })),
    });
    await run({ op: "put", file: "../loose/Game_20261301T000000.brep", bytes: b64(GARBAGE) });
    await run({ op: "put", file: "../loose/notes.txt", bytes: b64(GARBAGE) });
    await run({ op: "put", file: "../loose/noplayers.brep", bytes: b64(replay({ players: [] })) });
    await run({ op: "load", files: ["root.brep"] });
    await run({ op: "load", files: ["../loose/new.brep", "../loose/new.brep"] });
    await run({ op: "load", files: ["../loose/new.brep"] });
    await run({ op: "load", files: ["../loose/Game_20261301T000000.brep"] });
    await run({ op: "load", files: ["../loose/notes.txt"] });
    await run({ op: "load", files: ["../loose/noplayers.brep"] });
    await run({ op: "load", files: ["../loose/missing.brep"] });
    await run({ op: "load", files: ["../loose"] });
    await run({ op: "load", files: ["2026-10/Game_20261301T000000.brep", "2026-10/UPPER.BREP", "2026-10/empty.brep"] });
    await run({ op: "stats", file: "root.brep" });
    await run({ op: "stadium", file: "root.brep" });
    await run({ op: "rows" });

    // Files and folders that came and went.
    await run({ op: "remove", file: "2026-10/G2.brep" });
    await run({ op: "remove", file: "2026-10/empty.brep" });
    await run({
      op: "put",
      file: "2026-10/new.brep",
      bytes: b64(replay({ players: two(), startTime: "2026-10-30T00:00:00Z" })),
    });
    await run({ op: "rename", file: "2026-11", to: "2026-12" });
    await run({ op: "remove", file: "deep" });
    await run({
      op: "put",
      file: "zz-many/sub/s.brep",
      bytes: b64(replay({ players: two(), startTime: "2026-05-01T00:00:00Z" })),
    });
    await run({ op: "search", folder: "zz-many", limit: 2 });
    await run({ op: "search", folder: "", limit: 30 });
    await run({ op: "rows" });
    await run({ op: "paths", folder: "" });
    await run({ op: "race", folders: ["2026-10", ""] });

    // Deleting: by the ids of the page's list, ids of no file, text that is no id.
    await run({
      op: "put",
      file: "zz-many/keep.brep",
      bytes: b64(replay({ players: two(), startTime: "2026-04-01T00:00:00Z" })),
    });
    await run({ op: "search", folder: "zz-many", limit: 1 });
    await run({ op: "delete", names: [], more: ["12345", "abc"] });
    await run({ op: "delete", names: [], more: [] });
    await run({
      op: "delete",
      names: ["zz-many/g0.brep", "zz-many/keep.brep", "zz-many/g1.brep"],
      more: ["99999", "x", " 7junk"],
    });
    await run({ op: "rows" });
    await run({ op: "search", folder: "zz-many", limit: 20 });
    await run({ op: "poolSize" });
    await run({ op: "terminate" });
    await run({ op: "poolSize" });
    await run({ op: "terminate" });
  };

  try {
    for (const pool of [null, 8, 2, 3]) {
      fs.rmSync(dir, { recursive: true, force: true });
      fs.mkdirSync(dir, { recursive: true });
      for (const [rel, bytes] of first) {
        put(rel, bytes);
      }
      await scenario(pool);
    }
    await db.destroy();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
  console.log = consoleLog;
  write({
    zone: process.env.TZ,
    tree: first.map(([name, bytes]) => ({ name, bytes: b64(bytes) })),
    steps: out,
  });
  // (The pool manager's idle timer would keep the script going for five minutes.)
  setTimeout(() => process.exit(0), 200);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
