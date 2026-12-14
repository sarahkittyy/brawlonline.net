/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires */
/**
 * The replays module's 12 endpoints given payloads of every wrong shape, as the Electron launcher's
 * main process got them (a structured clone of what the page sent): no payload, null, a value that
 * is no object, an extra field, and each field missing, null, a number where text is expected and
 * the reverse, a list, an object, a BigInt, a Date, true, NaN, and lists with such elements.
 *
 * setup.ts itself (`setupReplaysIpc`) runs with the handlers registered through the real
 * utils/ipc.ts (so a BigInt in a payload fails its hash after the handler, as in the launcher), on
 * a folder of three replays and a text file, with the database as the launcher makes it
 * (createDatabase: kysely-sqlite-worker, better-sqlite3 in a worker thread, in memory); the
 * indexing workers are their own methods without the threads (as in endpoints.golden.ts); the
 * highlights worker cannot start, so its work is done on this thread.
 *
 * Each step has the payload as the bridge sends it, the answer as the bridge sends it or the
 * rejection's text, the events and the log's lines. The folder is written "<dir>", a time "N".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/payload.golden.ts > src-tauri/crates/replays/tests/golden/payload.json
 */
// (First: it replaces Electron's modules for src/database.)
import "../../../database/tests/golden/support";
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

const SCRATCH = process.env.PPO_PAYLOADS_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\payloads";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "replays-"));

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const events: unknown[] = [];
const trashed: string[] = [];
let exposed: any = null;
(os as any).cpus = () => new Array(8).fill({});

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: {
        isPackaged: false,
        getAppPath: () => path.join(process.cwd(), "release", "app"),
        getPath: (name: string) => path.join(dir, name),
        on: () => {},
      },
      shell: {
        // (Only a file of the script's folder goes: a file id can name the working folder itself.)
        trashItem: async (p: string) => {
          trashed.push(p);
          if (!p.startsWith(dir + path.sep) || !fs.statSync(p).isFile()) {
            throw new Error("not a file of the folder");
          }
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
  if (request === "threads/worker") {
    return {
      expose: (methods: unknown) => {
        exposed = methods;
      },
    };
  }
  if (request === "utils/register_worker") {
    return {
      registerWorker: async (workerName: string) => {
        if (workerName === "highlights") {
          throw new Error("no worker thread in a golden script");
        }
        await Promise.resolve();
        if (!exposed) {
          require("@replays/replay_indexing_pool/replay_indexing.worker");
        }
        return {
          parseReplayFile: (folder: string, filename: string) => exposed.parseReplayFile(folder, filename),
          parseReplayFileBatch: (folder: string, filenames: string[]) =>
            exposed.parseReplayFileBatch(folder, filenames),
          terminate: async () => {},
        };
      },
    };
  }
  return originalLoad.call(this, request, ...rest);
};

import setupReplaysIpc from "@replays/setup";

import { file, info, layout, parts, simulate } from "./_games";
import { chunk, rng, trailer, write } from "./_lib";

/** A game of two fighters with its INFO's fields set (as in endpoints.golden.ts). */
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
/** The folder's files, with their modification times (seconds). */
const FILES: [string, Buffer, number][] = [
  [
    "replays/a.brep",
    game(
      1,
      600,
      { startTime: "2026-11-01T10:00:00.000Z", build: BUILD, matchId: "mode.ranked-7", gameIndex: 1 },
      [0, 2],
    ),
    1764583200.5,
  ],
  [
    "replays/2026-10/c.brep",
    game(
      4,
      400,
      { startTime: "2026-10-05T18:30:00.000Z", build: BUILD, recorder: { port: 2 }, matchId: "88" },
      [0x0f, 1],
    ),
    1764585200.5,
  ],
  ["replays/bad.brep", Buffer.from("not a replay at all, not at all, not in the least"), 1764586200.5],
  ["replays/notes.txt", Buffer.from("notes"), 1764588200.5],
];

/** A field's values: a name and a function that makes a new one for each use (`missing`: left out). */
const MISSING = Symbol("missing");
const KINDS: [string, () => unknown][] = [
  ["missing", () => MISSING],
  ["null", () => null],
  ["5", () => 5],
  ["-1.5", () => -1.5],
  ["NaN", () => NaN],
  ['"x"', () => "x"],
  ['""', () => ""],
  ['"5"', () => "5"],
  ["true", () => true],
  ["false", () => false],
  ["[]", () => []],
  ['["x"]', () => ["x"]],
  ["{}", () => ({})],
  ["{a: 1}", () => ({ a: 1 })],
  ["1n", () => BigInt(1)],
  ["Date", () => new Date(0)],
];
/** A list's elements of the wrong kind (a list of texts expected). */
const ELEMENTS: [string, () => unknown][] = [
  ["[5]", () => [5]],
  ["[null]", () => [null]],
  ["[undefined]", () => [undefined]],
  ["[true]", () => [true]],
  ["[[]]", () => [[]]],
  ["[{}]", () => [{}]],
  ["[1n]", () => [BigInt(1)]],
  ["[Date]", () => [new Date(0)]],
  ["[NaN]", () => [NaN]],
];
/** Payloads that are not an object of fields. */
const WHOLE: [string, () => unknown][] = [
  ["no payload", () => undefined],
  ["null", () => null],
  ["5", () => 5],
  ['"x"', () => "x"],
  ["[]", () => []],
  ["true", () => true],
  ["1n", () => BigInt(1)],
  ["Date", () => new Date(0)],
];

type Step = { channel: string; name: string; payload: () => unknown };
const steps: Step[] = [];

/** `base` with `key` (a path of keys) set to the value `make` makes. */
const withField = (base: () => any, keys: string[], make: () => unknown) => () => {
  const payload = base();
  let at = payload;
  for (const key of keys.slice(0, -1)) {
    at = at[key];
  }
  const value = make();
  if (value === MISSING) {
    delete at[keys[keys.length - 1]];
  } else {
    at[keys[keys.length - 1]] = value;
  }
  return payload;
};

function matrix(channel: string, base: () => any, fields: string[][], lists: string[][] = []) {
  for (const [name, make] of WHOLE) {
    steps.push({ channel, name: `payload ${name}`, payload: make });
  }
  steps.push({ channel, name: "payload {}", payload: () => ({}) });
  steps.push({ channel, name: "extra field", payload: () => ({ ...base(), extra: 1 }) });
  steps.push({ channel, name: "extra BigInt", payload: () => ({ ...base(), extra: BigInt(2) }) });
  for (const keys of fields) {
    for (const [name, make] of KINDS) {
      steps.push({ channel, name: `${keys.join(".")} ${name}`, payload: withField(base, keys, make) });
    }
  }
  for (const keys of lists) {
    for (const [name, make] of ELEMENTS) {
      steps.push({ channel, name: `${keys.join(".")} ${name}`, payload: withField(base, keys, make) });
    }
  }
}

const D = "<dir>";
matrix("getAllHighlights", () => ({}), []);
matrix("replayVersionCounts", () => ({}), []);
matrix("initializeFolderTree", () => ({ folders: [`${D}/replays`] }), [["folders"]], [["folders"]]);
// (A tree to look in.)
steps.push({ channel: "initializeFolderTree", name: "a tree", payload: () => ({ folders: [`${D}/replays`] }) });
matrix("selectTreeFolder", () => ({ folderPath: `${D}/replays` }), [["folderPath"]]);
matrix("getReplayHighlights", () => ({ filePath: `${D}/replays/a.brep` }), [["filePath"]]);
matrix("calculateGameStats", () => ({ filePath: `${D}/replays/a.brep` }), [["filePath"]]);
matrix("calculateStadiumStats", () => ({ filePath: `${D}/replays/a.brep` }), [["filePath"]]);
matrix(
  "searchGames",
  () => ({ folderPath: `${D}/replays`, limit: 2, orderBy: { field: "startTime", direction: "desc" }, filters: [] }),
  [
    ["folderPath"],
    ["limit"],
    ["continuation"],
    ["orderBy"],
    ["orderBy", "field"],
    ["orderBy", "direction"],
    ["filters"],
  ],
  [["filters"]],
);
matrix("searchReplayPlayers", () => ({ query: "", limit: 5 }), [["query"], ["limit"]]);
matrix(
  "getAllFilePaths",
  () => ({ folderPath: `${D}/replays`, orderBy: { field: "startTime", direction: "asc" }, filters: [] }),
  [["folderPath"], ["orderBy"], ["orderBy", "field"], ["orderBy", "direction"], ["filters"]],
  [["filters"]],
);
matrix(
  "findReplaysForMatches",
  () => ({ matchIds: ["88", "mode.ranked-7"], folders: [`${D}/replays`] }),
  [["matchIds"], ["folders"]],
  [["matchIds"], ["folders"]],
);
// (Last: a file id that is a number finds a file, and the file goes to the bin.)
matrix("deleteReplays", () => ({ fileIds: ["999"] }), [["fileIds"]], [["fileIds"]]);

async function main() {
  const real = (rel: string) => path.join(dir, ...rel.split("/"));
  // (A text of a payload: "<dir>" is the folder, with "/" for the separator after it.)
  const given = (value: unknown): unknown => {
    if (typeof value === "string" && value.startsWith(D)) {
      return path.join(dir, ...value.slice(D.length).split("/").filter(Boolean));
    }
    if (Array.isArray(value)) {
      return value.map(given);
    }
    if (value && Object.getPrototypeOf(value) === Object.prototype) {
      return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, given(v)]));
    }
    return value;
  };
  // A file that is no replay is dated by its creation time, written "<birth>"; a page's token that
  // holds one, "<token <birth>,ID>".
  const births = new Set<string>();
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
    // (A relative path is the working folder's: "<cwd>".)
    const text = JSON.stringify(value)
      .split(JSON.stringify(dir).slice(1, -1))
      .join("<dir>")
      .split(JSON.stringify(process.cwd()).slice(1, -1))
      .join("<cwd>");
    return JSON.parse(
      [...births]
        .reduce((t, birth) => t.split(birth).join("<birth>"), text)
        .replace(/\b\d+ ?ms\b/g, "Nms")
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
    extraSlpPaths: [],
    manualClips: [],
  };
  const dolphin: Record<string, any> = {
    setReplayPathRebaser: () => {},
    events: { subscribe: () => {} },
    followRoomWatchClips: () => {},
    spectateDir: () => real("Spectate"),
    netplayOnlineDir: () => real("Online"),
  };

  const out: unknown[] = [];
  try {
    for (const [rel, bytes, mtime] of FILES) {
      fs.mkdirSync(path.dirname(real(rel)), { recursive: true });
      fs.writeFileSync(real(rel), bytes);
      fs.utimesSync(real(rel), mtime, mtime);
      births.add(fs.statSync(real(rel)).birthtime.toISOString());
    }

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
    // (The list is indexed once and the Highlights tab filled before the steps.)
    await handlers.get("searchGames")!({}, { folderPath: real("replays") });
    await handlers.get("getAllHighlights")!({}, {});
    for (let waited = 0; events.length < 2 && waited < 10000; waited += 10) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    await new Promise((resolve) => setTimeout(resolve, 200));
    events.splice(0, events.length);
    takeLog();

    for (const step of steps) {
      const payload = given(step.payload());
      let output: unknown;
      try {
        const answered = await handlers.get(step.channel)!({}, structuredClone(payload));
        const result: any = answered.result;
        output = {
          result: encodeForBridge(
            step.channel === "searchGames" ? { ...result, continuation: tokenTold(result.continuation) } : result,
          ),
        };
      } catch (err) {
        output = { error: String(err) };
      }
      // (The Highlights tab's fill sends its events after the answer.)
      await new Promise((resolve) => setTimeout(resolve, step.channel === "getAllHighlights" ? 100 : 5));
      // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
      const log = takeLog().filter((line) => !line.includes("highlights worker:") && !line.startsWith("error (ipc)"));
      out.push(
        told({
          channel: step.channel,
          name: step.name,
          payload: encodeForBridge(step.payload()),
          ...(output as object),
          events: events.splice(0, events.length),
          log,
        }),
      );
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }

  console.log = consoleLog;
  write({
    zone: process.env.TZ,
    trashed: told(trashed),
    files: FILES.map(([name, bytes, mtime]) => ({ name, bytes: bytes.toString("base64"), mtime })),
    steps: out,
  });
  // (The pool manager's idle timer and the database's worker would keep the script going.)
  setTimeout(() => process.exit(0), 200);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
