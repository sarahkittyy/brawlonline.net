/* eslint-disable no-console, simple-import-sort/imports, import/first, no-await-in-loop, no-restricted-syntax, @typescript-eslint/no-explicit-any */
/**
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

Object.defineProperty(process, "type", { value: "browser" });

const STAND_IN =
  process.env.PPO_STAND_IN ?? "E:\\brawl-online-testing\\tauri-launcher\\target\\debug\\ppo-dolphin-stand-in.exe";
const SCRATCH = process.env.PPO_DOLPHIN_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\dolphin";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "endpoints-"));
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

async function invoke(channel: string, payload: unknown = {}, settle: () => boolean = () => true) {
  let outcome: Record<string, unknown>;
  try {
    const answered = await handlers.get(channel)!({}, payload);
    outcome = { result: told(encode(answered.result)) };
  } catch (err: any) {
    outcome = { error: scrub(String(err)) };
  }
  for (let i = 0; i < 400 && !settle(); i += 1) {
    await sleep(25);
  }
  steps.push({
    channel,
    payload: told(payload),
    ...outcome,
    events: told(sent.splice(0)),
    opened: told(opened.splice(0)),
    // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
    log: told(logged.splice(0).filter((line) => !line.startsWith("error (ipc)"))),
    tree: listing(),
  });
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
  // A move sets the Dolphins up again in the new folder, which gets Project+'s files (a download): these two
  // stand in, as in manager.golden.ts, and say in the log that they were called.
  const standIn = fakeLog.scope("stand-in") as any;
  (manager as any).installDolphin = async (type: string) => void standIn.info(`installDolphin ${type}`);
  (manager as any).bundledDolphinReady = async () => void standIn.info("bundledDolphinReady");
  const answer = setupDolphinIpc({ dolphinManager: manager });
  steps.push({ channels: [...handlers.keys()], returned: Object.keys(answer) });
  logged.splice(0);

  for (const dolphinType of ["netplay", "playback"]) {
    await invoke("getDolphinPaths", { dolphinType });
  }
  await invoke("openDolphinSettingsFolder", { dolphinType: "netplay" });
  await invoke("openDolphinSettingsFolder", { dolphinType: "playback" });
  // A dolphinType that is neither, or none: setup.ts passes it on, and the manager takes it as not netplay.
  await invoke("getDolphinPaths", { dolphinType: "nonsense" });
  await invoke("getDolphinPaths", {});
  await invoke("getDolphinPaths", { dolphinType: 5 });
  await invoke("openDolphinSettingsFolder", { dolphinType: "nonsense" });

  const key = { uid: "u1", playKey: "k1", connectCode: "AB#1", displayName: "Ab" };
  await invoke("checkPlayKeyExists", { key });
  await invoke("storePlayKeyFile", { key });
  await invoke("checkPlayKeyExists", { key });
  await invoke("checkPlayKeyExists", { key: { displayName: "Ab", connectCode: "AB#1", playKey: "k1", uid: "u1" } });
  await invoke("checkPlayKeyExists", { key: { ...key, playKey: "k2" } });
  await invoke("checkPlayKeyExists", { key: [1, 2] });
  await invoke("removePlayKeyFile", {});
  await invoke("checkPlayKeyExists", { key });
  await invoke("removePlayKeyFile", {});
  // A play key file that is no JSON: V8's SyntaxError in the log.
  for (const text of ['{"uid": "u1",', "", "﻿{}", '{"uid": 1e999}']) {
    write(path.join(manager.netplayOnlineDir(), "user.json"), text);
    await invoke("checkPlayKeyExists", { key });
  }
  await invoke("removePlayKeyFile", {});

  await invoke("moveMainFolder", { folder: at("Main") });
  await invoke("moveMainFolder", { folder: at("Main") });
  write(at("a file"), "x");
  await invoke("moveMainFolder", { folder: at("a file") });

  write(at("none.brep"), "not a replay");
  // (viewSlpReplay, and playHighlights or renderHighlights that play or queue: the playback or render Dolphin gets
  // Project+'s files first, a download.)
  await invoke("playHighlights", { items: [], commandId: "c2", updateOnly: true });
  const item = { path: at("none.brep"), startFrame: 10, endFrame: 200 };
  await invoke("playHighlights", { items: [item], commandId: "c3", updateOnly: true });
  await invoke("renderHighlights", { request: { items: [], names: [], music: true, combo: false } });
  await invoke("renderHighlights", {
    request: { items: [item], names: ["clip"], music: false, combo: false, wholeMatch: true },
    choice: "current",
  });
  // No names: the render queue's safeFileName of undefined throws, before anything is queued or played.
  await invoke("renderHighlights", {
    request: { items: [item], names: [], music: false, combo: false },
    choice: "current",
  });
  await invoke("renderHighlights", {
    request: { items: [item], names: [], music: true, combo: true },
    choice: "current",
  });
  await invoke("setPlaybackOverlay", { overlay: { accent: "#12abef", clip: "#ef5412", toasts: [] } });
  await invoke("setPlaybackOverlay", { overlay: null });
  await invoke("setPlaybackOverlay", { overlay: { accent: "#12abef" } });
  await invoke("setPlaybackOverlay", { overlay: { toasts: [], mine: 1 } });
  await invoke("setPlaybackOverlay", {});
  await invoke("getRenderJobs", {});
  await invoke("cancelRender", { jobId: "nope" });
  await invoke("findMissingDlls", { dolphinType: "netplay" });
  await invoke("findMissingDlls", { dolphinType: "nonsense" });

  await invoke("getPPlusVersions", {});
  await invoke("removePPlusRelease", { release: "2.3" });
  await invoke("removeProjectPlus", {});
  await invoke("closeNetplayIfIdle", {});
  await invoke("prepareSearchGames", { ids: [] });
  await invoke("prepareSearchGames", { ids: ["pplus", "nothing"], looks: { pplus: { color: "#fff" } } });
  await invoke("gameSwitchRequest", {});
  await invoke("closeNetplayForSwitch", {});

  await invoke("joinRoomInGame", { code: "not a code" });
  await invoke("joinRoomInGame", { code: "AB#1" });
  await invoke("prepareRoomLaunch", { code: "AB#1", ruleset: "BCDFGH", isPrivate: true });
  const requestFile = path.join(manager.netplayOnlineDir(), "join-room.json");
  const id = fs.existsSync(requestFile) ? JSON.parse(fs.readFileSync(requestFile, "utf8")).id : "none";
  await invoke("prepareRoomLaunch", { code: "bad" });
  await invoke("cancelRoomLaunch", { id: "someone else's" });
  await invoke("cancelRoomLaunch", { id });
  await invoke("prepareRoomLaunch", { code: "AB#12" });
  await invoke("cancelRoomLaunch", { id: "" });

  await invoke("getChatKey", {});
  await invoke("setChatKey", { press: { code: "KeyT", key: "t" } });
  await invoke("getChatKey", {});
  await invoke("setChatKey", { press: { code: "Enter", key: "Enter", shiftKey: true } });
  await invoke("setChatKey", { press: { code: "", key: "" } });
  await invoke("installRosetta", {});

  // Configure: the stand-in as the netplay Dolphin, until it closes.
  await invoke("configureDolphin", { dolphinType: "netplay" }, () => !manager.isNetplayRunning());
  await invoke("closeNetplayIfIdle", {});
  // Neither Dolphin: the checks and the playback folder's settings, and nothing starts.
  await invoke("configureDolphin", { dolphinType: "nonsense" });
  await invoke("configureDolphin", {});

  // The set-up channels (installDolphin is the stand-in above) and the two that play: both need Project+'s files,
  // whose download is refused here.
  await invoke("downloadDolphin", { dolphinType: "netplay" });
  await invoke("softResetDolphin", { dolphinType: "playback" });
  await invoke("hardResetDolphin", { dolphinType: "playback" });
  // A dolphinType that is neither, or none: passed on to the manager, and carried by its events.
  await invoke("downloadDolphin", { dolphinType: "nonsense" });
  await invoke("downloadDolphin", {});
  await invoke("softResetDolphin", { dolphinType: "nonsense" });
  await invoke("hardResetDolphin", { dolphinType: 5 });
  await invoke("softResetDolphin", {});
  await invoke("hardResetDolphin", { dolphinType: [1, null] });
  await invoke("viewSlpReplay", { files: [{ path: at("none.brep") }] });
  await invoke("launchNetplayDolphin", { bootGame: true });

  // The Brawl Online folder moved with Project+ in it (its card, launcher DOLs, release marker and save store, as an
  // install leaves them; the card a stand-in file): all of it goes, and the Dolphins are set up again there.
  const netplay: string = (manager as any).netplayFolder();
  write(path.join(netplay, "User", "Wii", "sd.raw"), "the card");
  write(path.join(netplay, "User", "Launcher", "Project+ Netplay Launcher.dol"), "netplay dol");
  write(path.join(netplay, "User", "Launcher", "Project+ Offline Launcher.dol"), "offline dol");
  write(path.join(netplay, "pplus", "pplus.json"), JSON.stringify({ version: "v3.2.1" }));
  write(path.join(netplay, "pplus", "NetplaySave", "title", "00010000", "52534245", "data", "autosv0.bin"), "save");
  await invoke("moveMainFolder", { folder: at("With P+") });
  await invoke("getDolphinPaths", { dolphinType: "netplay" });

  delete process.env.PPO_DOLPHIN_PATH;
  delete process.env.PPO_DOLPHIN_USER_TEMPLATE;
  print(JSON.stringify({ steps, printed }, null, 1));
  fs.rmSync(dir, { recursive: true, force: true });
  process.exit(0);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
