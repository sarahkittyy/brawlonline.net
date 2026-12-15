/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires, no-await-in-loop */
/**
 * The main module's endpoints given payloads of every odd shape (tools/golden/payload_cases.ts): setup.ts itself
 * (`setupMainIpc`) with Electron, the managers, the updater and the network check stood in for (network_diagnostics
 * answers at once with nothing found: nothing leaves the PC; the save dialog is cancelled). For crates/main
 * (tests/golden_payload.rs):
 *
 * - checkValidIso, sendBugReport and clearTempFolder: the answer as the bridge sends it (or the rejection's text),
 *   what the accounts manager was asked (the uid's and the request's values as the bridge sends them), the
 *   userData/temp folder's being there and the log's lines;
 * - downloadLogs, installUpdate, checkForUpdate, requiredLauncherUpdate, runNetworkDiagnostics and
 *   listNetplayNetworks, whose answers come from the stand-ins and this PC, not the payload: whether the call
 *   answered or the rejection's text.
 *
 * The folder is written "<dir>".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/main/tests/golden/payload.golden.ts > src-tauri/crates/main/tests/golden/payload.json
 */
import { takeLog } from "../../../replays/tests/golden/_mocks";

import fs from "fs";
import Module from "module";
import path from "path";

import type { PayloadStep } from "../../../../tools/golden/payload_cases";
import { callHandler, KINDS, payloadMatrix } from "../../../../tools/golden/payload_cases";

Object.defineProperty(process, "type", { value: "browser" });
// (A Date's text is in this zone.)
process.env.TZ = "Europe/Stockholm";

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\main";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "payload-"));

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<unknown>>();
const asked: unknown[] = [];
let encodeForBridge: (value: unknown) => unknown = (v) => v;

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: {
        isPackaged: false,
        getVersion: () => "0.2.46",
        getPath: (name: string) => path.join(dir, name),
      },
      dialog: { showSaveDialog: async () => ({ canceled: true }), showOpenDialog: async () => ({ canceled: true }) },
      shell: { showItemInFolder: () => {} },
      nativeImage: {},
      screen: {},
      BrowserWindow: { getAllWindows: () => [] },
      ipcMain: {
        on: () => {},
        handle: (name: string, handler: any) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
      },
      ipcRenderer: {},
    };
  }
  if (request === "electron-updater") {
    return { autoUpdater: { on: () => {} } };
  }
  if (request === "./network_diagnostics") {
    return { getNetworkDiagnostics: async () => ({}) };
  }
  if (request === "./bootstrap") {
    return { getAppBootstrap: () => ({ operatingSystem: "Windows 11" }) };
  }
  return originalLoad.call(this, request, ...rest);
};

const norm = (v: unknown): unknown =>
  JSON.parse(JSON.stringify(v).split(JSON.stringify(dir).slice(1, -1)).join("<dir>"));

async function main() {
  const { encode } = require("../../../../../src/tauri/codec");
  encodeForBridge = encode;
  const setupMainIpc = require("../../../../../src/main/setup").default;
  setupMainIpc({
    dolphinManager: {},
    settingsManager: { get: () => ({ settings: {} }), updateSetting: async () => {} },
    flags: {},
    browserWindowManager: { openInNewBrowserWindow: async () => {} },
    appUpdater: {
      getUpdateState: () => ({}),
      quitAndInstall: async () => {},
      checkForUpdates: async () => ({ updateAvailable: false }),
      requiredUpdate: async () => null,
    },
    accountsManager: {
      sendBugReport: async (uid: unknown, req: unknown) => {
        asked.push(["sendBugReport", encodeForBridge(uid), encodeForBridge(req)]);
        return { ok: true, value: { id: 12, logsSent: true } };
      },
    },
  });
  takeLog();

  const answerOnly = new Set([
    "downloadLogs",
    "installUpdate",
    "checkForUpdate",
    "requiredLauncherUpdate",
    "runNetworkDiagnostics",
    "listNetplayNetworks",
  ]);
  const steps: PayloadStep[] = [
    ...payloadMatrix("checkValidIso", () => ({ path: path.join(dir, "none.iso") }), ["path"]),
    ...payloadMatrix("sendBugReport", () => ({ uid: "u1", description: "it broke" }), ["uid", "description"], KINDS),
    ...payloadMatrix("clearTempFolder", () => ({}), []),
    ...[...answerOnly].flatMap((channel) => payloadMatrix(channel, () => ({}), [])),
  ];
  const temp = path.join(dir, "userData", "temp");
  const out: unknown[] = [];
  for (const step of steps) {
    fs.rmSync(temp, { recursive: true, force: true });
    const output: any = await callHandler(handlers, step, encode);
    await new Promise((resolve) => setTimeout(resolve, 20));
    const told = answerOnly.has(step.channel)
      ? { answered: "result" in output, ...("error" in output ? { error: output.error } : {}) }
      : { ...output, asked: asked.splice(0), temp: fs.existsSync(temp) };
    asked.splice(0);
    out.push(
      norm({
        channel: step.channel,
        name: step.name,
        payload: encode(step.payload()),
        ...told,
        // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
        log: answerOnly.has(step.channel) ? [] : takeLog().filter((line: string) => !line.startsWith("error (ipc)")),
      }),
    );
    takeLog();
  }
  console.log(JSON.stringify({ zone: process.env.TZ, steps: out }, null, 1));
  fs.rmSync(dir, { recursive: true, force: true });
  process.exit(0);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
