/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires, no-await-in-loop */
/**
 * The game assets module's 3 endpoints given payloads of every odd shape (tools/golden/payload_cases.ts): setup.ts
 * itself (`setupGameAssetsIpc`) with the stand-ins of service.golden.ts, no disc set and the cache in a scratch folder
 * (PPO_ASSET_CACHE), so nothing is extracted. Each step has the answer as the bridge sends it (or the rejection's
 * text), the events, the calls of the stand-ins (findGameCard with the game's `String`) and the log's lines. The
 * folder is written "<dir>". For crates/game_assets (tests/golden_payload.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/game_assets/tests/golden/payload.golden.ts > src-tauri/crates/game_assets/tests/golden/payload.json
 */
import { takeLog } from "../../../replays/tests/golden/_mocks";

import fs from "fs";
import Module from "module";
import path from "path";

import { callHandler, KINDS, ODD_KINDS, payloadMatrix } from "../../../../tools/golden/payload_cases";

Object.defineProperty(process, "type", { value: "browser" });
// (A Date's text is in this zone.)
process.env.TZ = "Europe/Stockholm";

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\game_assets";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "payload-"));

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<unknown>>();
const events: [string, unknown][] = [];
const calls: string[] = [];
let encodeForBridge: (value: unknown) => unknown = (v) => v;

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: { isPackaged: true, getPath: (name: string) => path.join(dir, name), whenReady: async () => undefined },
      net: {},
      protocol: { handle: () => {} },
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
  JSON.parse(JSON.stringify(v).split(JSON.stringify(dir).slice(1, -1)).join("<dir>"));

async function main() {
  const { encode } = require("../../../../../src/tauri/codec");
  encodeForBridge = encode;
  for (const name of ["PPO_ASSET_CACHE", "PPO_USER_DATA_DIR", "PPO_DISC_FOLDER"]) {
    delete process.env[name];
  }
  process.env.PPO_ASSET_CACHE = path.join(dir, "cache");
  const dolphinManager: any = {
    getInstallation: () => ({
      sdCardImage: path.join(dir, "User", "Wii", "sd.raw"),
      ensureUserFolder: async () => {
        calls.push("ensureUserFolder");
      },
    }),
    bundledDolphinReady: async () => {
      calls.push("bundledDolphinReady");
    },
    dolphinToolPath: () => path.join(dir, "Dolphin", "DolphinTool.exe"),
    events: { subscribe: () => {} },
  };
  const settingsManager: any = {
    get: () => ({ settings: { isoPath: null } }),
    onSettingChange: () => {},
  };
  const setupGameAssetsIpc = require("@game_assets/setup").default;
  const { gameAssetsManager } = setupGameAssetsIpc({
    settingsManager,
    dolphinManager,
    checkIso: async (isoPath: string) => {
      calls.push(`checkIso ${isoPath}`);
      return "VALID";
    },
    findGameCard: async (game: unknown) => {
      calls.push(`findGameCard ${String(game)}`);
      return null;
    },
  });
  await new Promise((resolve) => setTimeout(resolve, 100));
  await gameAssetsManager.idle();
  await new Promise((resolve) => setTimeout(resolve, 50));
  events.splice(0);
  calls.splice(0);
  takeLog();

  const games: [string, () => unknown][] = [
    ...KINDS,
    ['"pplus"', () => "pplus"],
    ['"constructor"', () => "constructor"],
    ['"toString"', () => "toString"],
    ...ODD_KINDS,
    // eslint-disable-next-line no-new-wrappers
    ['new String("pplus")', () => new String("pplus")],
  ];
  const steps = [
    ...payloadMatrix("gameAssets_getState", () => ({}), []),
    ...payloadMatrix("gameAssets_getGameStageIcons", () => ({ game: "cobalt" }), ["game"], games),
    ...payloadMatrix("gameAssets_extract", () => ({}), []),
  ];
  const out: unknown[] = [];
  for (const step of steps) {
    const output = await callHandler(handlers, step, encode);
    await new Promise((resolve) => setTimeout(resolve, 30));
    await gameAssetsManager.idle();
    out.push(
      norm({
        channel: step.channel,
        name: step.name,
        payload: encode(step.payload()),
        ...output,
        events: events.splice(0),
        calls: calls.splice(0),
        // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
        log: takeLog().filter((line: string) => !line.startsWith("error (ipc)")),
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
