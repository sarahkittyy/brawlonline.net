/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires, no-await-in-loop */
/**
 * The add-on's 4 endpoints given payloads of every odd shape (tools/golden/payload_cases.ts): setup.ts itself
 * (`setupEmissaryIpc`) with the stand-ins of endpoints.golden.ts, its releases from an empty folder
 * (PPO_EMISSARY_RELEASES), so an install finds no release and nothing is downloaded. Each step has the answer as the
 * bridge sends it (or the rejection's text), the emissary_state events, the log's lines and what setup.ts asked of
 * the settings manager. The folder is written "<dir>", a time "<time>".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/emissary/tests/golden/payload.golden.ts > src-tauri/crates/emissary/tests/golden/payload.json
 */
import { takeLog } from "../../../replays/tests/golden/_mocks";

import fs from "fs";
import Module from "module";
import path from "path";

import { callHandler, payloadMatrix } from "../../../../tools/golden/payload_cases";

Object.defineProperty(process, "type", { value: "browser" });
// (A Date's text is in this zone.)
process.env.TZ = "Europe/Stockholm";

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\emissary";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "payload-"));

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<unknown>>();
const events: [string, unknown][] = [];
const asked: string[] = [];
let encodeForBridge: (value: unknown) => unknown = (v) => v;

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: { isPackaged: false, runningUnderARM64Translation: false },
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
  return originalLoad.call(this, request, ...rest);
};

const norm = (v: unknown): unknown =>
  JSON.parse(
    JSON.stringify(v)
      .split(JSON.stringify(dir).slice(1, -1))
      .join("<dir>")
      .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, "<time>"),
  );

async function main() {
  const { encode } = require("../../../../../src/tauri/codec");
  encodeForBridge = encode;
  fs.mkdirSync(path.join(dir, "releases"), { recursive: true });
  fs.writeFileSync(path.join(dir, "brawl.iso"), "disc");
  process.env.PPO_EMISSARY_RELEASES = path.join(dir, "releases");
  delete process.env.PPO_EMISSARY_TAG;

  const settings = { isoPath: path.join(dir, "brawl.iso"), playProjectPlusWith: "emissary", emissaryAutoUpdate: true };
  const settingsManager = {
    get: () => ({ settings }),
    onSettingChange: (key: string) => asked.push(`onSettingChange(${key})`),
    updateSetting: async (key: string, value: unknown) => {
      asked.push(`updateSetting(${key}, ${JSON.stringify(value)})`);
    },
  };
  const dolphinManager = {
    netplayFolder: () => path.join(dir, "netplay"),
    dolphinToolPath: () => path.join(dir, "DolphinTool.exe"),
    isEmissaryRunning: () => false,
    netplayOnlineDir: () => path.join(dir, "netplay", "Online"),
    closeEmissaryForUpdate: async () => false,
  };
  const checkIso = async () => "VALID";

  const setup = require("../../../../../src/dolphin/emissary/setup").default;
  setup({ dolphinManager, settingsManager, checkIso });
  await new Promise((resolve) => setTimeout(resolve, 500));
  events.splice(0);
  takeLog();
  asked.splice(0);

  const steps = [
    ...payloadMatrix("emissary_getState", () => ({ refresh: false }), ["refresh"]),
    ...payloadMatrix("emissary_install", () => ({}), []),
    ...payloadMatrix("emissary_cancel", () => ({}), []),
    ...payloadMatrix("emissary_remove", () => ({}), []),
  ];
  const out: unknown[] = [];
  for (const step of steps) {
    const output = await callHandler(handlers, step, encode);
    await new Promise((resolve) => setTimeout(resolve, 100));
    const states = events.splice(0).filter(([c]) => c === "emissary_state");
    out.push(
      norm({
        channel: step.channel,
        name: step.name,
        payload: encode(step.payload()),
        ...output,
        states: states.map(([, state]) => state),
        // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
        log: takeLog().filter((line: string) => !line.startsWith("error (ipc)")),
        asked: asked.splice(0),
      }),
    );
  }
  console.log(JSON.stringify({ zone: process.env.TZ, steps: out }, null, 1));
  fs.rmSync(dir, { recursive: true, force: true });
  process.exit(0);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
