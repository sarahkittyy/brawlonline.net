/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires */
/**
 * The replays module's endpoints as the page calls them: setup.ts itself (`setupReplaysIpc`) with
 * Electron, the settings manager and the Dolphin manager stood in for, on a folder of replays
 * made here. Each step invokes a channel with a payload and has the answer as the bridge sends it
 * (or the rejection's text), the events sent to the windows and the log's lines; the last steps
 * are what setup.ts gave the Dolphin manager and Electron's `app`.
 *
 * The database is in memory (as in a development run), opened by src/database's own code on this
 * thread; the indexing workers are their own methods without the threads, as in
 * provider.golden.ts; the highlights worker cannot start, so its work is done on this thread.
 *
 * The Rust test makes the same folder and replays the steps. The folder is written "<dir>", a
 * time taken "N".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/endpoints.golden.ts > src-tauri/crates/replays/tests/golden/endpoints.json
 */
// (First: it replaces Electron's modules for src/database.)
import {
  migrateToLatest,
  migrationNames,
  migrationsFolder,
  openLogged,
  providerOf,
} from "../../../database/tests/golden/support";
// (Then the log.)
import { takeLog } from "./_mocks";

import fs from "fs";
import Module from "module";
import os from "os";
import path from "path";

import { encode as encodeForBridge } from "../../../../../src/tauri/codec";

process.env.TZ = "Europe/Stockholm";
// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });

// (kysely warns about `orderBy(array)` on the console: not into the file.)
const consoleLog = console.log;
console.log = (...args: unknown[]) => console.error(...args);

const SCRATCH = process.env.PPO_REPLAYS_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\replays2";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "endpoints-"));

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const events: unknown[] = [];
const quitHandlers: (() => Promise<void>)[] = [];
const trashed: string[] = [];
const databasePaths: unknown[] = [];
let exposed: any = null;
(os as any).cpus = () => new Array(8).fill({});

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: {
        isPackaged: false,
        getAppPath: () => process.cwd(),
        getPath: (name: string) => path.join(dir, name),
        on: (event: string, handler: () => Promise<void>) => {
          if (event === "quit") {
            quitHandlers.push(handler);
          }
        },
      },
      shell: {
        trashItem: async (p: string) => {
          trashed.push(p);
          fs.rmSync(p);
        },
      },
      ipcMain: {
        handle: (name: string, handler: any) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
      },
      ipcRenderer: {},
      BrowserWindow: {
        getAllWindows: () => [
          {
            webContents: {
              send: (channel: string, payload: unknown) => events.push([channel, encodeForBridge(payload)]),
            },
          },
        ],
      },
    };
  }
  if (request === "@database/create_database") {
    return {
      createDatabase: async (databasePath?: string) => {
        databasePaths.push(databasePath ?? null);
        const { db } = openLogged(":memory:", []);
        await migrateToLatest(db, migrationsFolder, { customProvider: providerOf(migrationNames.length) });
        return db;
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
        if (workerName === "highlights") {
          throw new Error("no worker thread in a golden script");
        }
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

import setupReplaysIpc from "@replays/setup";

import { file, info, layout, parts, simulate } from "./_games";
import { chunk, rng, trailer, write } from "./_lib";

/** A game of two fighters with its INFO's fields set (as in service.golden.ts). */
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
/** The folder's files, in the order they are made, with their modification times (seconds). */
const FILES: [string, Buffer, number][] = [
  [
    "replays/a.brep",
    game(
      1,
      1500,
      { startTime: "2026-11-01T10:00:00.000Z", build: BUILD, matchId: "mode.ranked-7", gameIndex: 1 },
      [0, 2],
    ),
    1764583200.5,
  ],
  [
    "replays/b.brep",
    game(
      2,
      1200,
      { startTime: "2026-12-05T10:00:00.000Z", build: {}, matchId: "mode.ranked-7", gameIndex: 2 },
      [0x0e, 0x0f],
    ),
    1764584200.5,
  ],
  [
    "replays/2026-10/c.brep",
    game(
      4,
      900,
      { startTime: "2026-10-05T18:30:00.000Z", build: BUILD, recorder: { port: 2 }, matchId: "88" },
      [0x0f, 1],
    ),
    1764585200.5,
  ],
  ["replays/bad.brep", Buffer.from("not a replay at all, not at all, not in the least"), 1764586200.5],
  ["replays/x.slp", Buffer.from("another game's replay"), 1764587200.5],
  ["replays/notes.txt", Buffer.from("notes"), 1764588200.5],
];

type Step =
  | { op: "invoke"; channel: string; payload: Record<string, unknown>; wait?: number }
  | { op: "rebase"; from: string; to: string }
  | { op: "marks"; paths: string[] }
  | { op: "quit" };

async function main() {
  const real = (rel: string) => path.join(dir, ...rel.split("/"));
  // (A text of a payload: "<dir>" is the folder, with "/" for the separator after it.)
  const given = (value: unknown): unknown =>
    JSON.parse(JSON.stringify(value), (_, v) =>
      typeof v === "string" && v.startsWith("<dir>") ? path.join(dir, ...v.slice(5).split("/").filter(Boolean)) : v,
    );
  // A file that is no replay is listed by its creation time: no two files are made in the same
  // millisecond (see provider.golden.ts), and the time is written "<birth>".
  const births = new Set<string>();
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
  // (A page's token that holds a creation time: "<token <birth>,ID>".)
  const tokenTold = (token: unknown) => {
    if (typeof token !== "string") {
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

  const settings: Record<string, any> = {
    disableHighlightDetection: false,
    clipOnLrz: true,
    clipHotkeys: undefined,
    rootSlpPath: real("replays"),
    extraSlpPaths: [real("missing")],
    manualClips: [],
  };
  const dolphin: Record<string, any> = {
    setReplayPathRebaser: (rebaser: unknown) => {
      dolphin.rebaser = rebaser;
    },
    events: {
      subscribe: (listener: unknown) => {
        dolphin.listener = listener;
      },
    },
    followRoomWatchClips: () => {
      dolphin.followed = (dolphin.followed ?? 0) + 1;
    },
    spectateDir: () => real("Spectate"),
    netplayOnlineDir: () => real("Online"),
  };

  const out: unknown[] = [];
  let last: unknown;
  const run = async (step: Step) => {
    let output: unknown;
    try {
      if (step.op === "invoke") {
        const payload = given(
          JSON.parse(
            JSON.stringify(step.payload)
              .split('"<last>"')
              .join(JSON.stringify(last ?? null)),
          ),
        );
        const answered = await handlers.get(step.channel)!({}, payload);
        if (step.channel === "searchGames") {
          last = (answered.result as any).continuation;
          output = encodeForBridge({ ...(answered.result as any), continuation: tokenTold(last) });
        } else {
          output = encodeForBridge(answered.result);
        }
        // (Events that follow the answer: the Highlights tab's fill.)
        for (let waited = 0; events.length < (step.wait ?? 0) && waited < 5000; waited += 10) {
          await new Promise((resolve) => setTimeout(resolve, 10));
        }
      } else if (step.op === "rebase") {
        output = encodeForBridge(await dolphin.rebaser(given({ from: step.from, to: step.to })));
      } else if (step.op === "marks") {
        output = encodeForBridge(await dolphin.replayMarks(given(step.paths)));
      } else {
        for (const handler of quitHandlers) {
          await handler();
        }
        output = null;
      }
    } catch (err) {
      output = { error: String(err) };
    }
    // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
    const log = takeLog().filter((line) => !line.includes("highlights worker:") && !line.startsWith("error (ipc)"));
    out.push(told({ ...step, output, events: events.splice(0, events.length), log }));
  };
  const invoke = (channel: string, payload: Record<string, unknown> = {}, wait?: number) =>
    run({ op: "invoke", channel, payload, ...(wait === undefined ? {} : { wait }) });

  let setupLog: string[] = [];
  try {
    for (const [rel, bytes, mtime] of FILES) {
      fs.mkdirSync(path.dirname(real(rel)), { recursive: true });
      waitForALaterBirth();
      fs.writeFileSync(real(rel), bytes);
      latestBirth = birthOf(real(rel));
      births.add(fs.statSync(real(rel)).birthtime.toISOString());
      fs.utimesSync(real(rel), mtime, mtime);
    }
    fs.mkdirSync(real("replays/empty"), { recursive: true });
    fs.mkdirSync(real("moved"), { recursive: true });

    setupReplaysIpc({
      settingsManager: {
        get: () => ({ settings }),
        updateSetting: async (key: string, value: unknown) => {
          settings[key] = value;
        },
        getRootSlpPath: () => settings.rootSlpPath,
      } as any,
      dolphinManager: dolphin as any,
    });
    await new Promise((resolve) => setTimeout(resolve, 50));
    setupLog = told(takeLog());

    // The folder tree.
    await invoke("initializeFolderTree", { folders: ["<dir>/replays", "<dir>/missing"] });
    await invoke("selectTreeFolder", { folderPath: "<dir>/replays" });
    await invoke("selectTreeFolder", { folderPath: "<dir>/replays/2026-10" });
    await invoke("selectTreeFolder", { folderPath: "<dir>/elsewhere" });
    await invoke("initializeFolderTree", { folders: [] });

    // The list.
    await invoke("searchGames", { folderPath: "<dir>/replays" });
    await invoke("searchGames", {});
    await invoke("searchGames", { folderPath: "<dir>/replays", limit: 1 });
    await invoke("searchGames", { folderPath: "<dir>/replays", limit: 1, continuation: "<last>" });
    await invoke("searchGames", { folderPath: "<dir>/replays", orderBy: { field: "lastFrame" } });
    await invoke("searchGames", {
      orderBy: { field: "startTime", direction: "asc" },
      filters: [{ type: "ranked", isRanked: true }],
    });
    await invoke("searchGames", { folderPath: "<dir>/missing", limit: 5, filters: [] });
    await invoke("searchGames", { limit: -1 });
    await invoke("searchGames", { limit: 2.5 });
    await invoke("searchGames", { limit: 0, continuation: "bm9wZQ==" });
    await invoke("searchReplayPlayers", { query: "", limit: 0 });
    await invoke("searchReplayPlayers", { query: "", limit: 500 });
    await invoke("searchReplayPlayers", { query: " p", limit: 2.5 });
    await invoke("searchReplayPlayers", { query: "nobody", limit: 5 });
    await invoke("searchReplayPlayers", { query: "" });
    await invoke("getAllFilePaths", { folderPath: "<dir>/replays" });
    await invoke("getAllFilePaths", {});
    await invoke("getAllFilePaths", {
      orderBy: { field: "lastFrame", direction: "asc" },
      filters: [{ type: "ranked", isRanked: true }],
    });
    await invoke("replayVersionCounts");
    await invoke("findReplaysForMatches", {
      matchIds: ["88", "mode.ranked-7", "", "none"],
      folders: ["<dir>/replays"],
    });
    await invoke("findReplaysForMatches", { matchIds: [], folders: [] });

    // One replay: its stats, its highlights.
    await invoke("calculateGameStats", { filePath: "<dir>/replays/a.brep" });
    await invoke("calculateGameStats", { filePath: "<dir>/replays/bad.brep" });
    await invoke("calculateGameStats", { filePath: "<dir>/replays/x.slp" });
    await invoke("calculateGameStats", { filePath: "<dir>/replays/missing.brep" });
    await invoke("calculateStadiumStats", { filePath: "<dir>/replays/b.brep" });
    await invoke("calculateStadiumStats", { filePath: "<dir>/replays/notes.txt" });
    await invoke("getReplayHighlights", { filePath: "<dir>/replays/a.brep" });
    await invoke("getReplayHighlights", { filePath: "<dir>/replays/bad.brep" });
    await invoke("getReplayHighlights", { filePath: "<dir>/replays/missing.brep" });
    await invoke("getAllHighlights", {}, 2);
    await invoke("getAllHighlights");
    await run({ op: "marks", paths: ["<dir>/replays/a.brep", "<dir>/replays/missing.brep"] });
    await invoke("searchGames", {});

    // What setup.ts gave the Dolphin manager and the app.
    await run({ op: "rebase", from: "<dir>/replays", to: "<dir>/moved" });
    await invoke("getAllFilePaths", {});
    await invoke("deleteReplays", { fileIds: [] });
    await invoke("deleteReplays", { fileIds: ["1", "abc", "99"] });
    await run({ op: "rebase", from: "<dir>/moved", to: "<dir>/replays" });
    await invoke("deleteReplays", { fileIds: ["2"] });
    await invoke("getAllFilePaths", {});
    await run({ op: "quit" });
    await run({ op: "quit" });
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }

  console.log = consoleLog;
  write({
    zone: process.env.TZ,
    channels: [...handlers.keys()],
    databasePaths: told(databasePaths),
    followed: dolphin.followed ?? 0,
    subscribed: typeof dolphin.listener === "function",
    trashed: told(trashed),
    setupLog,
    files: FILES.map(([name, bytes, mtime]) => ({ name, bytes: bytes.toString("base64"), mtime })),
    steps: out,
  });
  // (The pool manager's idle timer would keep the script going for five minutes.)
  setTimeout(() => process.exit(0), 200);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
