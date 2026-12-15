/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, no-await-in-loop */
/**
 * Project Punch's 5 endpoints given payloads of every wrong shape: setup.ts itself (`setupProjectPunchIpc`) with the
 * stand-ins of project_punch.golden.ts, GitHub answering 404 and no P+ card to copy. Each step invokes a channel
 * through utils/ipc.ts's handler with one payload: none, null, a value that is no object, {}, an extra field, then
 * `refresh` missing, null, a number, a text, a boolean, a list, an object, a BigInt or a Date. It has the answer as
 * the bridge sends it (or the rejection's text), the events, the calls made of the Dolphin manager, the requests
 * to GitHub and the log's lines.
 *
 * The scratch folder is written "<dir>", a time "<time>".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/project_punch/tests/golden/payload.golden.ts > src-tauri/crates/project_punch/tests/golden/payload.json
 */
import fs from "fs";
import Module from "module";
import path from "path";

// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });
// (A Date's text is in this zone.)
process.env.TZ = "Europe/Stockholm";

const SCRATCH = process.env.PPO_GOLDEN_SCRATCH
  ? path.join(process.env.PPO_GOLDEN_SCRATCH, "project_punch", "payload")
  : "E:\\brawl-online-testing\\tauri-launcher\\project_punch\\payload";
fs.rmSync(SCRATCH, { recursive: true, force: true });
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = SCRATCH;

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const sent: [string, unknown][] = [];
const logged: string[] = [];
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
      app: { isPackaged: true, getPath: (name: string) => path.join(dir, "electron", name) },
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
  return originalLoad.call(this, request, ...rest);
};

import { encode } from "../../../../../src/tauri/codec";
import setupProjectPunchIpc from "../../../../../src/dolphin/project_punch/setup";

encodeForBridge = encode;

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
function matrix(channel: string, base: () => any, fields: string[]) {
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
matrix("projectPunch_getState", () => ({ refresh: false }), ["refresh"]);
matrix("projectPunch_install", () => ({}), []);
matrix("projectPunch_cancel", () => ({}), []);
matrix("projectPunch_remove", () => ({}), []);
matrix("projectPunch_play", () => ({}), []);

async function main() {
  const fetched: string[] = [];
  (globalThis as any).fetch = async (input: unknown) => {
    fetched.push(String(input));
    return new Response("{}", { status: 404 });
  };
  const calls: unknown[] = [];
  const netplay = path.join(dir, "netplay");
  const dolphin = {
    netplayFolder: () => netplay,
    plainSdCardImage: () => path.join(dir, "no card.raw"),
    pplusReleaseVersion: () => "3.1.5",
    removeCardWithEmissaryLinks: async (card: string, remove: () => Promise<void>) => {
      calls.push(["removeCardWithEmissaryLinks", card]);
      await remove();
    },
    launchProjectPunch: async (card: string) => {
      calls.push(["launchProjectPunch", card]);
      return {};
    },
  };
  const told = (value: unknown) =>
    JSON.parse(
      JSON.stringify(value)
        .split(JSON.stringify(dir).slice(1, -1))
        .join("<dir>")
        .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, "<time>"),
    );

  setupProjectPunchIpc({ dolphinManager: dolphin as any });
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
    // (What the store starts without waiting.)
    await new Promise((resolve) => setTimeout(resolve, 200));
    out.push(
      told({
        channel: step.channel,
        name: step.name,
        payload: encode(step.payload()),
        ...(output as object),
        events: sent.splice(0),
        calls: calls.splice(0),
        fetched: fetched.splice(0).sort(),
        // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
        log: logged.splice(0).filter((line) => !line.startsWith("error (ipc)")),
      }),
    );
  }
  fs.rmSync(dir, { recursive: true, force: true });
  process.stdout.write(JSON.stringify({ zone: process.env.TZ, steps: out }, null, 1) + "\n");
  setTimeout(() => process.exit(0), 100);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
