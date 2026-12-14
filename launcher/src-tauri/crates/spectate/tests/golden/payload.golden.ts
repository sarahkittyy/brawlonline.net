/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires, no-await-in-loop */
/**
 * The spectate module's 6 endpoints given payloads of every odd shape (tools/golden/payload_cases.ts): setup.ts itself
 * (`setupSpectateIpc`) with the accounts manager signed out (no session for any uid, so no request is made), the
 * Dolphin manager and the settings manager stood in for. Each step has the answer as the bridge sends it (or the
 * rejection's text), the events, the calls of the stand-ins (a uid asked for as its `String`) and the log's lines.
 * The folder is written "<dir>". For crates/spectate (tests/golden_payload.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/spectate/tests/golden/payload.golden.ts > src-tauri/crates/spectate/tests/golden/payload.json
 */
import { takeLog } from "../../../replays/tests/golden/_mocks";

import fs from "fs";
import Module from "module";
import path from "path";

import { callHandler, KINDS, payloadMatrix } from "../../../../tools/golden/payload_cases";

Object.defineProperty(process, "type", { value: "browser" });
// (A Date's text is in this zone.)
process.env.TZ = "Europe/Stockholm";

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\spectate";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "payload-"));

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<unknown>>();
const events: [string, unknown][] = [];
const calls: unknown[] = [];
let encodeForBridge: (value: unknown) => unknown = (v) => v;

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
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

const uidOf = (c: string) => `${c.repeat(8)}-${c.repeat(4)}-4${c.repeat(3)}-8${c.repeat(3)}-${c.repeat(12)}`;
const ME = uidOf("a");
const STREAM = "3fa9c0d1e2b4";

const norm = (v: unknown): unknown =>
  JSON.parse(JSON.stringify(v).split(JSON.stringify(dir).slice(1, -1)).join("<dir>"));

async function main() {
  const { encode } = require("../../../../../src/tauri/codec");
  encodeForBridge = encode;
  const accountsManager = {
    sessionToken: async (uid: unknown) => {
      calls.push(["sessionToken", String(uid)]);
      return undefined;
    },
  };
  const dolphinManager = {
    spectateDir: () => path.join(dir, "Spectate"),
    netplayOnlineDir: () => path.join(dir, "Online"),
    writePlaybackChat: async () => false,
    writePlaybackSpectators: async () => false,
    launchPlaybackDolphin: async (...args: unknown[]) => {
      calls.push(["launchPlaybackDolphin", ...args]);
    },
    playbackStatus: async () => null,
    isPlaybackOpen: () => false,
    closePlaybackDolphin: (id: string) => calls.push(["closePlaybackDolphin", id]),
  };
  const settingsManager = {
    getDisableChat: () => false,
    getCloseDolphinAfterSpectating: () => false,
    onSettingChange: () => {},
  };
  const setupSpectateIpc = require("@spectate/setup").default;
  setupSpectateIpc({ accountsManager, accountsApi: "http://127.0.0.1:9/", dolphinManager, settingsManager });
  await new Promise((resolve) => setTimeout(resolve, 300));
  events.splice(0);
  calls.splice(0);
  takeLog();

  const streams: [string, () => unknown][] = [
    ...KINDS,
    ['["3fa9c0d1e2b4"]', () => [STREAM]],
    ["123456789012", () => 123456789012],
    ['"3FA9C0D1E2B4"', () => STREAM.toUpperCase()],
  ];
  const games: [string, () => unknown][] = [
    ...KINDS,
    ['["brawl", "pplus"]', () => ["brawl", "pplus"]],
    ["Set", () => new Set(["brawl"])],
    ["Map", () => new Map([["brawl", 1]])],
    ["Uint8Array", () => new Uint8Array([1])],
  ];
  const steps = [
    ...payloadMatrix("spectate_list", () => ({ uid: ME }), ["uid"]),
    ...payloadMatrix("spectate_watch", () => ({ uid: ME, stream: STREAM }), ["uid"]),
    ...payloadMatrix("spectate_watch", () => ({ uid: ME, stream: STREAM }), ["stream"], streams).filter((s) =>
      s.name.startsWith("stream"),
    ),
    ...payloadMatrix("spectate_stop", () => ({}), []),
    ...payloadMatrix("spectate_getState", () => ({}), []),
    ...payloadMatrix("spectate_setAutoPlay", () => ({ on: true }), ["on"]).flatMap((s) => [
      s,
      { channel: "spectate_getState", name: `after setAutoPlay ${s.name}`, payload: () => ({}) },
    ]),
    ...payloadMatrix("spectate_setAutoPlayGames", () => ({ games: ["brawl"] }), ["games"], games),
  ];
  const out: unknown[] = [];
  for (const step of steps) {
    const output = await callHandler(handlers, step, encode);
    await new Promise((resolve) => setTimeout(resolve, 50));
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
