/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires */
/**
 * The add-on's endpoints as the page calls them: setup.ts itself (`setupEmissaryIpc`) with Electron,
 * the settings manager, the Dolphin manager and checkIso stood in for. Its releases come from a
 * folder (PPO_EMISSARY_RELEASES, read as the launcher is not packaged) holding one release made
 * here, whose bytes are in the file for the Rust test to write the same. DolphinTool is a program
 * that is not there, so the install downloads and installs the program, then fails to extract the
 * disc with Node's spawn error.
 *
 * Each step invokes a channel with a payload and has its answer (JSON, as the page reads it), how
 * many emissary_state events were sent and the last of them, the log's lines and what setup.ts
 * asked of the settings manager. The folder is written "<dir>", a time "<time>".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/emissary/tests/golden/endpoints.golden.ts > src-tauri/crates/emissary/tests/golden/endpoints.json
 */
import { takeLog } from "../../../replays/tests/golden/_mocks";

import fs from "fs";
import Module from "module";
import path from "path";
import { ZipFile } from "yazl";

import { encode } from "../../../../../src/tauri/codec";

Object.defineProperty(process, "type", { value: "browser" });

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\emissary";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "endpoints-"));

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<unknown>>();
const events: [string, unknown][] = [];
const asked: string[] = [];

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
          { webContents: { send: (channel: string, payload: unknown) => events.push([channel, payload]) } },
        ],
      },
    };
  }
  return originalLoad.call(this, request, ...rest);
};

async function zipOf(files: [string, string][]): Promise<Buffer> {
  const zip = new ZipFile();
  for (const [name, data] of files) {
    zip.addBuffer(Buffer.from(data), name, { mtime: new Date(2026, 0, 1), compress: false });
  }
  zip.end();
  const chunks: Buffer[] = [];
  for await (const c of zip.outputStream as AsyncIterable<Buffer>) {
    chunks.push(c);
  }
  return Buffer.concat(chunks);
}

const norm = (v: unknown): unknown =>
  v === undefined
    ? "<undefined>"
    : JSON.parse(
        JSON.stringify(v)
          .split(JSON.stringify(dir).slice(1, -1))
          .join("<dir>")
          .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, "<time>"),
      );
const normText = (t: string) => norm(t) as string;
// What reaches the page (an answer, an event's payload) in the bridge's form (codec.ts encode), which keeps a key whose
// value is undefined as Electron's clone does (JSON.stringify drops it).
const normPage = (v: unknown): unknown => (v === undefined ? norm(v) : norm(encode(v)));

async function main() {
  const tag = "v0.7.0";
  const zip = await zipOf([
    ["EmissaryRecomp/WiiCompiled.exe", "exe BRAWL_SD_VOLATILE_WRITES BRAWL_ONLINE_CORE BRAWL_ONLINE_REPLAY_COMM"],
    ["EmissaryRecomp/SDL3.dll", "sdl"],
    ["EmissaryRecomp/Sys/files.txt", "sys"],
    ["EmissaryRecomp/portable.txt", "theirs"],
  ]);
  const releases = path.join(dir, "releases", tag);
  fs.mkdirSync(releases, { recursive: true });
  fs.writeFileSync(path.join(releases, `EmissaryRecomp-${tag}-Windows.zip`), zip);
  fs.writeFileSync(
    path.join(releases, "manifest.json"),
    JSON.stringify({ version: tag, brawlOnline: "0.2.40", protocol: 1 }),
  );
  fs.writeFileSync(path.join(dir, "brawl.iso"), "disc");
  process.env.PPO_EMISSARY_RELEASES = ` ${path.join(dir, "releases")} `;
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
  const checkIso = async (iso: string) => {
    asked.push(`checkIso(${normText(iso)})`);
    return "VALID";
  };

  const setup = require("../../../../../src/dolphin/emissary/setup").default;
  setup({ dolphinManager, settingsManager, checkIso });
  const settle = () => new Promise((resolve) => setTimeout(resolve, 500));
  const steps: unknown[] = [];
  const currentJson = path.join(dir, "netplay", "emissary-recomp", "current.json");
  const record = (name: string, answer: unknown) => {
    const states = events.splice(0, events.length).filter(([c]) => c === "emissary_state");
    steps.push({
      name,
      answer: normPage(answer),
      stateEvents: states.length > 0,
      lastState: states.length ? normPage(states[states.length - 1][1]) : null,
      log: takeLog().map(normText),
      asked: asked.splice(0, asked.length),
      // The record written as it is on disk (its time as "<time>").
      currentJson: fs.existsSync(currentJson)
        ? fs.readFileSync(currentJson, "utf8").replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, "<time>")
        : null,
    });
  };
  await settle();
  record("setup", null);
  const call = async (channel: string, payload: unknown) => {
    const handler = handlers.get(channel);
    const answer = ((await handler!({}, payload)) as { result: unknown }).result;
    await settle();
    record(`${channel} ${JSON.stringify(payload)}`, answer);
  };
  await call("emissary_getState", { refresh: false });
  await call("emissary_getState", { refresh: true });
  await call("emissary_install", {});
  await call("emissary_getState", { refresh: false });
  await call("emissary_cancel", {});
  await call("emissary_remove", {});
  await call("emissary_getState", {});

  console.log(JSON.stringify({ zip: zip.toString("base64"), channels: [...handlers.keys()].sort(), steps }, null, 1));
  fs.rmSync(dir, { recursive: true, force: true });
  process.exit(0);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
