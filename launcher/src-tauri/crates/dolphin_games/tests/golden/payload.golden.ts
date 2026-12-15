/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, no-await-in-loop */
/**
 * The games module's 8 endpoints given payloads of every wrong shape: setup.ts itself (`setupGamesIpc`) with the
 * stand-ins of endpoints.golden.ts, the store's catalog down (every fetch answers 500) and no game on disk. Each step
 * invokes a channel through utils/ipc.ts's handler with one payload: none, null, a value that is no object, {}, an
 * extra field, then each field missing, null, a number, a text, a boolean, a list, an object, a BigInt or a Date;
 * after all channels' steps, tools/golden/payload_cases.ts' kinds these lists lack (a RegExp, the wrapper objects, an
 * object that contains itself, undefined, 0, 0n; NaN, 0n and a Map whole). It
 * has the answer as the bridge sends it (or the rejection's text), the events, the calls made of the managers, the
 * URLs fetched, the folders opened and the log's lines.
 *
 * The scratch folder is written "<dir>", a time "<time>".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_games/tests/golden/payload.golden.ts > src-tauri/crates/dolphin_games/tests/golden/payload.json
 */
import fs from "fs";
import Module from "module";
import path from "path";

// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });
// (A Date's text is in this zone.)
process.env.TZ = "Europe/Stockholm";

const SCRATCH = process.env.PPO_GOLDEN_SCRATCH
  ? path.join(process.env.PPO_GOLDEN_SCRATCH, "dolphin_games", "payload")
  : "E:\\brawl-online-testing\\tauri-launcher\\dolphin_games\\payload";
fs.rmSync(SCRATCH, { recursive: true, force: true });
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = SCRATCH;

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const sent: [string, unknown][] = [];
const logged: string[] = [];
const opened: unknown[] = [];
let encodeForBridge: (value: unknown) => unknown = (v) => v;

const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => logged.push(`${level} (${scope}): ${args.join(" ")}`);
  }
  return log;
};

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: { isPackaged: true, whenReady: () => new Promise<void>(() => {}) },
      shell: {
        openPath: async (p: unknown) => {
          opened.push(p);
          return "";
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
              send: (channel: string, payload: unknown) => sent.push([channel, encodeForBridge(payload)]),
            },
          },
        ],
      },
    };
  }
  if (request === "electron-log") {
    return { __esModule: true, default: { ...logOf(""), scope: (name: string) => logOf(name) } };
  }
  if (request.endsWith("install/disk_space")) {
    return { freeDiskBytes: async () => 100 * 1024 ** 3 };
  }
  return originalLoad.call(this, request, ...rest);
};

import { encode } from "../../../../../src/tauri/codec";
import setupGamesIpc from "../../../../../src/dolphin/games/setup";

encodeForBridge = encode;

const SITE = "https://store.test/";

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
  ['"Alpha"', () => "Alpha"],
  ["true", () => true],
  ["false", () => false],
  ["[]", () => []],
  ['["x"]', () => ["x"]],
  ["{}", () => ({})],
  ["{a: 1}", () => ({ a: 1 })],
  ["1n", () => BigInt(1)],
  ["Date", () => new Date(0)],
];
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
const withField = (base: () => any, key: string, make: () => unknown) => () => {
  const payload = base();
  const value = make();
  if (value === MISSING) {
    delete payload[key];
  } else {
    payload[key] = value;
  }
  return payload;
};
/** Each channel's matrix, for the shared cases added after all of them. */
const matrices: { channel: string; base: () => any; fields: string[] }[] = [];
function matrix(channel: string, base: () => any, fields: string[]) {
  matrices.push({ channel, base, fields });
  for (const [name, make] of WHOLE) {
    steps.push({ channel, name: `payload ${name}`, payload: make });
  }
  steps.push({ channel, name: "payload {}", payload: () => ({}) });
  steps.push({ channel, name: "extra field", payload: () => ({ ...base(), extra: 1 }) });
  steps.push({ channel, name: "extra BigInt", payload: () => ({ ...base(), extra: BigInt(2) }) });
  for (const key of fields) {
    for (const [name, make] of KINDS) {
      steps.push({ channel, name: `${key} ${name}`, payload: withField(base, key, make) });
    }
  }
}
matrix("games_getState", () => ({ refresh: false }), ["refresh"]);
matrix("games_install", () => ({ id: "alpha" }), ["id"]);
matrix("games_installRelease", () => ({ id: "alpha", release: "1.0", reason: "download" }), [
  "id",
  "release",
  "reason",
]);
matrix("games_cancel", () => ({}), []);
matrix("games_remove", () => ({ id: "alpha" }), ["id"]);
matrix("games_removeRelease", () => ({ id: "alpha", release: "1.0" }), ["id", "release"]);
matrix("games_onDisk", () => ({}), []);
matrix("games_openFolder", () => ({ id: "alpha" }), ["id"]);

// Then, for every channel, what tools/golden/payload_cases.ts has and the lists above lack: the whole payload NaN,
// 0n, a Map and each of ODD_KINDS (a RegExp, the wrapper objects, an object that contains itself), and each field
// undefined, 0, 0n and each of ODD_KINDS. (After the steps above, so that the golden file only gains steps.)
{
  // eslint-disable-next-line @typescript-eslint/no-var-requires, global-require
  const shared = require("../../../../tools/golden/payload_cases");
  const has = new Set([...WHOLE.map(([name]) => name), ...KINDS.map(([name]) => name)]);
  const wholeMore = (shared.WHOLE as [string, () => unknown][]).filter(([name]) => !has.has(name));
  const kindsMore = (shared.KINDS as [string, () => unknown][]).filter(([name]) => !has.has(name));
  const odd = shared.ODD_KINDS as [string, () => unknown][];
  for (const { channel, base, fields } of matrices) {
    for (const [name, make] of [...wholeMore, ...odd]) {
      steps.push({ channel, name: `payload ${name}`, payload: make });
    }
    for (const key of fields) {
      for (const [name, make] of [...kindsMore, ...odd]) {
        steps.push({ channel, name: `${key} ${name}`, payload: withField(base, key, make) });
      }
    }
  }
}

async function main() {
  const fetched: string[] = [];
  (globalThis as any).fetch = async (input: unknown) => {
    fetched.push(String(input));
    return new Response("no", { status: 500 });
  };
  const calls: unknown[] = [];
  const netplay = path.join(dir, "netplay");
  const dolphin: Record<string, any> = {
    netplayFolder: () => netplay,
    runningCatalogId: () => {
      calls.push(["dolphin.runningCatalogId"]);
      return null;
    },
    startCardMigration: async () => {
      calls.push(["startCardMigration"]);
    },
  };
  const mods: Record<string, any> = {
    setCatalogGames: async (list: unknown, removed?: unknown) => {
      calls.push(["setCatalogGames", encode(list), ...(removed === undefined ? [] : [encode(removed)])]);
    },
    playerCardsOf: async (arg: unknown) => {
      calls.push(["playerCardsOf", encode(arg)]);
      return [];
    },
    runningCatalogId: () => {
      calls.push(["mods.runningCatalogId"]);
      return null;
    },
  };
  const told = (value: unknown) =>
    JSON.parse(
      JSON.stringify(value)
        .split(JSON.stringify(dir).slice(1, -1))
        .join("<dir>")
        .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, "<time>"),
    );

  setupGamesIpc({ dolphinManager: dolphin as any, mods: mods as any, site: SITE });
  await new Promise((resolve) => setTimeout(resolve, 50));
  sent.splice(0);
  calls.splice(0);
  fetched.splice(0);
  logged.splice(0);

  const out: unknown[] = [];
  for (const step of steps) {
    let output: unknown;
    try {
      const answered = await handlers.get(step.channel)!({}, step.payload());
      output = { result: encode(answered.result) };
    } catch (err) {
      output = { error: String(err) };
    }
    // (What setup.ts starts without waiting: the list told to the mods manager.)
    await new Promise((resolve) => setTimeout(resolve, 200));
    // (A refresh tells the mods manager the list once the games are read: its call is waited for.)
    const payload: any = step.payload();
    if (step.channel === "games_getState" && payload != null && payload.refresh) {
      for (let i = 0; i < 300 && !calls.some((c: any) => c[0] === "setCatalogGames"); i++) {
        await new Promise((resolve) => setTimeout(resolve, 10));
      }
    }
    out.push(
      told({
        channel: step.channel,
        name: step.name,
        payload: encode(step.payload()),
        ...(output as object),
        events: sent.splice(0),
        calls: calls.splice(0),
        fetched: fetched.splice(0).sort(),
        opened: opened.splice(0),
        // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
        log: logged.splice(0).filter((line) => !line.startsWith("error (ipc)")),
      }),
    );
  }
  fs.rmSync(dir, { recursive: true, force: true });
  process.stdout.write(JSON.stringify({ zone: process.env.TZ, site: SITE, steps: out }, null, 1) + "\n");
  setTimeout(() => process.exit(0), 100);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
