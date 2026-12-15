/* eslint-disable no-console, simple-import-sort/imports, import/first, no-await-in-loop, no-restricted-syntax, @typescript-eslint/no-explicit-any */
/**
 * PAYLOAD SWEEP (tools/golden/payload_cases.ts): every channel of setup.ts given payloads of every odd shape, with the
 * stand-ins of endpoints.golden.ts (below). Left out: preparePPlusRelease, getProjectPlus and replaceProjectPlusCard
 * (they get Project+'s files, a download), and texts as moveMainFolder's `folder` (a relative folder would be the
 * working folder's). Per step: the payload as the bridge sends it, the answer or the rejection's text, the events, the
 * folders opened, the log's lines, and the scratch folder's files where they changed since the step before.
 *
 *   cd launcher/src-tauri && cargo build -p ppo-dolphin --bin ppo-dolphin-stand-in
 *   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin/tests/golden/payload.golden.ts | gzip -9 -n > src-tauri/crates/dolphin/tests/golden/payload.json.gz
 *
 * What follows is endpoints.golden.ts's description of the stand-ins.
 *
 * The Dolphin module's endpoints as the page calls them: setup.ts itself (`setupDolphinIpc`) with the real
 * DolphinManager and SettingsManager, Electron and electron-settings stood in for (as manager.golden.ts does), the
 * crate's stand-in program as Dolphin, on a scratch folder. Each step invokes a channel with a payload (the page's,
 * from api.ts, or an odd one) and has the answer as the bridge sends it (or the rejection's text), the events sent to
 * the windows, the folders `shell.openPath` was asked to open, the log's lines and every file under the scratch folder.
 *
 * No step reaches a server: `fetch` answers as offline, and Node's sockets throw (a step that tried would show it).
 * Channels that get Project+'s files (a download from its release) are not invoked: downloadDolphin,
 * softResetDolphin, hardResetDolphin, preparePPlusRelease, getProjectPlus, launchNetplayDolphin,
 * replaceProjectPlusCard, and viewSlpReplay, playHighlights and renderHighlights where they would play or queue
 * (manager.golden.ts proves what of them runs without a download). The manager's installDolphin and
 * bundledDolphinReady, which a move calls, are stand-ins that write a log line.
 *
 * The scratch folder is written "<tmp>", a UUID "<uuid>", a time "<time>". Made on Windows. Needs the stand-in:
 *
 *   cd launcher/src-tauri && cargo build -p ppo-dolphin --bin ppo-dolphin-stand-in
 *   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin/tests/golden/endpoints.golden.ts > src-tauri/crates/dolphin/tests/golden/endpoints.json
 */
import fs from "fs";
import http from "http";
import https from "https";
import Module from "module";
import net from "net";
import path from "path";
import tls from "tls";

import type { PayloadStep } from "../../../../tools/golden/payload_cases";
import { KINDS, ODD_KINDS, payloadMatrix } from "../../../../tools/golden/payload_cases";

Object.defineProperty(process, "type", { value: "browser" });
// (A Date's text is in this zone.)
process.env.TZ = "Europe/Stockholm";

const STAND_IN =
  process.env.PPO_STAND_IN ?? "E:\\brawl-online-testing\\tauri-launcher\\target\\debug\\ppo-dolphin-stand-in.exe";
const SCRATCH = process.env.PPO_DOLPHIN_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\dolphin";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "payload-"));
const at = (...parts: string[]) => path.join(dir, ...parts);

// No server: whatever would reach one fails here.
const noNetwork = () => {
  throw new Error("no network in this golden run");
};
(http as any).request = noNetwork;
(https as any).request = noNetwork;
(net as any).connect = noNetwork;
(tls as any).connect = noNetwork;
(globalThis as any).fetch = async () => {
  throw new TypeError("fetch failed");
};

const logged: string[] = [];
const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => {
      logged.push(`${level} (${scope}): ${args.map((a) => (a instanceof Error ? String(a) : a)).join(" ")}`);
    };
  }
  return log;
};
const fakeLog = { ...logOf(""), scope: (name: string) => logOf(name) };

// AppInfo::for_tests's folders.
const paths: Record<string, string> = {
  userData: at("userData"),
  appData: dir,
  logs: at("userData", "logs"),
  temp: at("temp"),
  home: at("home"),
  desktop: at("home", "Desktop"),
  documents: at("home", "Documents"),
  downloads: at("home", "Downloads"),
  videos: at("home", "Videos"),
  exe: at("app", "Brawl Online.exe"),
};
const app = {
  isPackaged: false,
  getPath: (name: string) => paths[name],
  getVersion: () => "0.1.0",
  getName: () => "Brawl Online-dev",
  getLocale: () => "en-US",
  whenReady: async () => undefined,
  on: () => undefined,
};
const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const sent: [string, unknown][] = [];
const opened: string[] = [];
let encodeForBridge: (value: unknown) => unknown = (v) => v;
let store: Record<string, unknown> = {};

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  // On a Mac the real installRosettaElevated runs osascript, which asks for an administrator's
  // password and then runs softwareupdate: a golden run must never do that. There this answers 0,
  // an install that went through; elsewhere the real function answers 0 without running anything.
  if (process.platform === "darwin" && request.endsWith("rosetta/install_rosetta")) {
    return { __esModule: true, installRosettaElevated: async () => 0 };
  }
  if (request === "electron-log") {
    return { __esModule: true, default: fakeLog };
  }
  if (request === "electron-settings") {
    const setAt = (key: string, value: unknown) => {
      const parts = key.split(".");
      let o: any = store;
      for (const p of parts.slice(0, -1)) {
        o[p] = o[p] ?? {};
        o = o[p];
      }
      o[parts[parts.length - 1]] = value;
    };
    return {
      __esModule: true,
      default: {
        configure: () => undefined,
        getSync: () => structuredClone(store),
        setSync: setAt,
        set: async (key: string, value: unknown) => setAt(key, value),
      },
    };
  }
  if (request === "electron") {
    return {
      app,
      net: {},
      shell: {
        openPath: async (p: string) => {
          opened.push(p);
          return "";
        },
      },
      protocol: { handle: () => undefined },
      ipcMain: {
        handle: (name: string, handler: any) => handlers.set(name, handler),
        on: () => undefined,
        removeHandler: (name: string) => handlers.delete(name),
      },
      ipcRenderer: {},
      BrowserWindow: {
        getFocusedWindow: () => null,
        getAllWindows: () => [
          {
            webContents: {
              send: (channel: string, payload: unknown) => sent.push([channel, encodeForBridge(payload)]),
            },
          },
        ],
      },
      dialog: { showMessageBox: async () => ({ response: 0 }) },
    };
  }
  return originalLoad.call(this, request, ...rest);
};

import { encode } from "../../../../../src/tauri/codec";
import setupDolphinIpc from "@dolphin/setup";
import { DolphinManager } from "@dolphin/manager";
import { SettingsManager } from "@settings/settings_manager";

encodeForBridge = encode;

const escaped = JSON.stringify(dir).slice(1, -1);
const scrub = (s: string) =>
  s
    .split(escaped)
    .join("<tmp>")
    .split(dir)
    .join("<tmp>")
    .replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, "<uuid>")
    .replace(/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z/g, "<time>")
    .replace(/"at":\d{13}/g, '"at":0')
    // (How long a seed took: 0.0 s or 0.1 s, run by run.)
    .replace(/ in \d+\.\d s/g, " in <s> s");
const told = (value: unknown): any => (value === undefined ? null : JSON.parse(scrub(JSON.stringify(value))));

function listing(): unknown {
  const out: unknown[] = [];
  const walk = (d: string, rel: string) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
      const p = rel ? `${rel}/${e.name}` : e.name;
      if (p === "bin" || p === "userData/Settings" || p === "temp") {
        continue;
      }
      if (e.isDirectory()) {
        if (p !== "userData") {
          out.push([`${p}/`]);
        }
        walk(path.join(d, e.name), p);
      } else {
        out.push([
          scrub(p),
          e.name.endsWith(".exe") ? "<binary>" : scrub(fs.readFileSync(path.join(d, e.name), "utf8")),
        ]);
      }
    }
  };
  walk(dir, "");
  return out;
}

function write(p: string, content = "x") {
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, content);
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const steps: unknown[] = [];
let manager: DolphinManager;
// setup.ts's console.log lines ("configuring dolphin..."), kept out of the file this prints (the Rust handlers print
// the same to their stdout, which the test does not read).
const print = console.log;
const printed: string[] = [];
console.log = (...args: unknown[]) => void printed.push(args.join(" "));

let lastTree = "";

async function invoke(step: PayloadStep) {
  let outcome: Record<string, unknown>;
  try {
    const answered = await handlers.get(step.channel)!({}, structuredClone(step.payload()));
    outcome = { result: told(encode(answered.result)) };
  } catch (err: any) {
    outcome = { error: scrub(String(err)) };
  }
  for (let i = 0; i < 400 && manager.isNetplayRunning(); i += 1) {
    await sleep(25);
  }
  const tree = listing();
  const treeText = JSON.stringify(tree);
  steps.push({
    channel: step.channel,
    name: step.name,
    payload: told(encode(step.payload())),
    ...outcome,
    events: told(sent.splice(0)),
    opened: told(opened.splice(0)),
    // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
    log: told(logged.splice(0).filter((line) => !line.startsWith("error (ipc)"))),
    ...(treeText === lastTree ? {} : { tree }),
  });
  lastTree = treeText;
}

const ALL = [...KINDS, ...ODD_KINDS];
const NOT_TEXT = ALL.filter(([name]) => !name.startsWith('"'));

/** A channel's steps: the whole payloads (KINDS' and ODD_KINDS'), then each field given each kind. */
function sweep(channel: string, base: () => any, fields: string[], kinds = ALL): PayloadStep[] {
  return [
    ...payloadMatrix(channel, base, fields, kinds),
    ...ODD_KINDS.map(([name, make]) => ({ channel, name: `payload ${name}`, payload: make })),
  ];
}

(async () => {
  fs.mkdirSync(at("bin"), { recursive: true });
  fs.copyFileSync(STAND_IN, at("bin", "Dolphin.exe"));
  write(at("bin", "template", "Config", "Dolphin.ini"), "[General]\n");
  process.env.PPO_DOLPHIN_PATH = at("bin", "Dolphin.exe");
  process.env.PPO_DOLPHIN_USER_TEMPLATE = at("bin", "template");
  store = {};
  const settings = new SettingsManager();
  manager = new DolphinManager(settings);
  const standIn = fakeLog.scope("stand-in") as any;
  (manager as any).installDolphin = async (type: string) => void standIn.info(`installDolphin ${type}`);
  (manager as any).bundledDolphinReady = async () => void standIn.info("bundledDolphinReady");
  setupDolphinIpc({ dolphinManager: manager });
  logged.splice(0);
  write(at("none.brep"), "not a replay");
  lastTree = JSON.stringify(listing());
  steps.push({ tree: JSON.parse(lastTree) });

  const item = { path: at("none.brep"), startFrame: 10, endFrame: 200 };
  const plan: PayloadStep[] = [
    ...sweep("getDolphinPaths", () => ({ dolphinType: "netplay" }), ["dolphinType"]),
    ...sweep("openDolphinSettingsFolder", () => ({ dolphinType: "netplay" }), ["dolphinType"]),
    ...sweep("findMissingDlls", () => ({ dolphinType: "netplay" }), ["dolphinType"]),
    ...sweep("downloadDolphin", () => ({ dolphinType: "netplay" }), ["dolphinType"]),
    ...sweep("softResetDolphin", () => ({ dolphinType: "playback" }), ["dolphinType"]),
    ...sweep("hardResetDolphin", () => ({ dolphinType: "playback" }), ["dolphinType"]),
    ...sweep("configureDolphin", () => ({ dolphinType: "nonsense" }), ["dolphinType"]),
    ...sweep("storePlayKeyFile", () => ({ key: { uid: "u1", playKey: "k1" } }), ["key"]),
    ...sweep("checkPlayKeyExists", () => ({ key: { uid: "u1", playKey: "k1" } }), ["key"]),
    ...sweep("removePlayKeyFile", () => ({}), []),
    ...sweep("moveMainFolder", () => ({ folder: at("Main") }), ["folder"], NOT_TEXT),
    ...sweep("viewSlpReplay", () => ({ files: [{ path: at("none.brep") }] }), ["files", "choice", "commandId", "nav"]),
    ...sweep("setPlaybackOverlay", () => ({ overlay: { accent: "#12abef", toasts: [] } }), ["overlay"]),
    ...sweep("playHighlights", () => ({ items: [item], commandId: "c2", updateOnly: true }), [
      "items",
      "commandId",
      "choice",
      "list",
      "updateOnly",
    ]),
    ...sweep("renderHighlights", () => ({ request: { items: [], names: [], music: true, combo: false } }), [
      "request",
      "choice",
    ]),
    ...sweep("cancelRender", () => ({ jobId: "nope" }), ["jobId"]),
    ...sweep("getRenderJobs", () => ({}), []),
    ...sweep("getPPlusVersions", () => ({}), []),
    ...sweep("removePPlusRelease", () => ({ release: "2.3" }), ["release"]),
    ...sweep("removeProjectPlus", () => ({}), []),
    ...sweep("launchNetplayDolphin", () => ({ bootGame: true }), ["bootGame"]),
    ...sweep("closeNetplayIfIdle", () => ({}), []),
    ...sweep("prepareSearchGames", () => ({ ids: ["pplus", "nothing"], looks: { pplus: { color: "#fff" } } }), [
      "ids",
      "looks",
    ]),
    ...sweep("gameSwitchRequest", () => ({}), []),
    ...sweep("closeNetplayForSwitch", () => ({}), []),
    ...sweep("joinRoomInGame", () => ({ code: "AB#1" }), ["code", "ruleset", "isPrivate"]),
    ...sweep("prepareRoomLaunch", () => ({ code: "AB#1", ruleset: "BCDFGH", isPrivate: true }), [
      "code",
      "ruleset",
      "isPrivate",
    ]),
    ...sweep("cancelRoomLaunch", () => ({ id: "nope" }), ["id"]),
    ...sweep("getChatKey", () => ({}), []),
    ...sweep("setChatKey", () => ({ press: { code: "KeyT", key: "t" } }), ["press"]),
    ...sweep("installRosetta", () => ({}), []),
  ];
  for (const step of plan) {
    await invoke(step);
  }

  delete process.env.PPO_DOLPHIN_PATH;
  delete process.env.PPO_DOLPHIN_USER_TEMPLATE;
  print(JSON.stringify({ zone: process.env.TZ, steps, printed }, null, 1));
  fs.rmSync(dir, { recursive: true, force: true });
  process.exit(0);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
