/* eslint-disable */
// The mods module's endpoints as the page calls them: setup.ts itself (`setupModsIpc`) with Electron,
// the settings, the Dolphin manager and the accounts manager stood in for, and the disc checks
// (disc_info's discIdentity and readDiscInfo) answering for two discs. DolphinTool is not there; the
// code database is read from its cache; the player's own Dolphin folders are under the scratch
// folder (USERPROFILE and APPDATA point there). Each step invokes a channel with a payload (or
// closes the Dolphin launched, changes a stand-in, or calls the hook setup.ts gave the Dolphin
// manager) and has the answer as the bridge sends it (or the rejection's text), the events sent to
// the page, the calls made of the managers and the log's lines.
//
// The scratch folder is written "<dir>", a UUID "<uuid>", a file's size:mtime "N:<mtime>", a time
// "<date>", a duration "<n> ms" or "<n> s". Made on Windows:
//
//   cd launcher && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_mods/tests/golden/endpoints.golden.ts > src-tauri/crates/dolphin_mods/tests/golden/endpoints.json
import fs from "fs";
import Module from "module";
import path from "path";

// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });

const SCRATCH = process.env.PPO_MODS_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\mods_manager";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "endpoints-"));
const at = (...parts: string[]) => path.join(dir, ...parts);
process.env.USERPROFILE = at("home");
process.env.APPDATA = at("home", "AppData", "Roaming");

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const sent: [string, unknown][] = [];
const logged: string[] = [];
const calls: string[] = [];
let openPathAnswer = "";
let encodeForBridge: (value: unknown) => unknown = (v) => v;

const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) =>
      logged.push(`${level} (${scope}): ${args.map((a) => (a instanceof Error ? String(a) : a)).join(" ")}`);
  }
  return log;
};

const BRAWL_DISC = "a56ffa9437ddf80f4e4fa9c9bfddc7094d216483";
const MELEE_DISC = "aa".repeat(20);

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, parent: any, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: { getPath: (name: string) => at("electron", name), getName: () => "Brawl Online-golden", getVersion: () => "0.0.0", isPackaged: false },
      shell: {
        openPath: async (p: string) => {
          calls.push(`openPath ${p}`);
          return openPathAnswer;
        },
      },
      ipcMain: {
        handle: (name: string, handler: any) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
      },
      ipcRenderer: {},
      BrowserWindow: {
        getAllWindows: () => [
          { webContents: { send: (channel: string, payload: unknown) => sent.push([channel, encodeForBridge(payload)]) } },
        ],
      },
    };
  }
  if (request === "electron-log") {
    return { __esModule: true, default: { ...logOf(""), scope: (name: string) => logOf(name) } };
  }
  const real = originalLoad.call(this, request, parent, ...rest);
  if (request === "./disc_info" && String(parent?.filename ?? "").endsWith("mods_manager.ts")) {
    return {
      ...real,
      discIdentity: async (_tool: string, disc: string) => (disc.includes("melee") ? MELEE_DISC : BRAWL_DISC),
      readDiscInfo: async (_tool: string, disc: string) =>
        disc.includes("melee")
          ? { gameId: "GALE01", title: "Super Smash Bros. Melee", revision: 2, platform: "gamecube", titleId: null }
          : { gameId: "RSBE01", title: "Super Smash Bros. Brawl", revision: 1, platform: "wii", titleId: "0001000052534245" },
    };
  }
  return real;
};

import { encode } from "../../../../../src/tauri/codec";
import setupModsIpc from "../../../../../src/dolphin/mods/setup";

encodeForBridge = encode;

const write = (file: string, text: string) => {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
};
const brawlIso = at("games", "brawl.iso");
const meleeIso = at("games", "melee.iso");
write(brawlIso, "brawl");
write(meleeIso, "melee");
const rexDol = at("REX", "User", "Launcher", "REX Launcher.dol");
write(rexDol, "rex");
write(at("REX", "User", "Wii", "title", "00010000", "52534245", "data", "autosv0.bin"), "rex rules");
const user = at("netplay", "User");
write(
  path.join(user, "Cache", "CodeDatabase", "GALE01.txt"),
  ["GALE01", "Super Smash Bros. Melee", "", "Debug Menu [someone]", "04001234 00000001", "Press Z", ""].join("\r\n"),
);

const settings: Record<string, any> = { modBuilds: [], settings: { isoPath: null } };
const settingsManager = {
  get: () => settings,
  updateSetting: async (key: string, value: unknown) => {
    settings[key] = value;
  },
};
const closers: Array<() => void | Promise<void>> = [];
const dolphin: Record<string, any> = {
  modBuilds: null,
  netplayUserFolder: () => user,
  netplayOnlineDir: () => path.join(user, "Online"),
  isNetplayRunning: () => false,
  bundledDolphinReady: async () => void calls.push("bundledDolphinReady"),
  dolphinToolPath: () => {
    calls.push("dolphinToolPath");
    return at("DolphinTool.exe");
  },
  isDownloadedCard: (sdPath: string | null | undefined) => {
    calls.push(`isDownloadedCard ${sdPath ?? "-"}`);
    return false;
  },
  netplayLauncherDol: () => path.join(user, "Launcher", "Project+ Netplay Launcher.dol"),
  launchModsDolphin: async (build: any, arg: unknown, onClose: () => void | Promise<void>, saves?: unknown) => {
    calls.push(`launchModsDolphin ${build.id} ${JSON.stringify(arg ?? null)} ${JSON.stringify(saves ?? null)}`);
    closers.push(onClose);
  },
  configureDolphin: async (type: string, options: { extraArgs?: string[] }) => {
    calls.push(`configureDolphin ${type} ${JSON.stringify(options.extraArgs ?? null)}`);
  },
  launchPlusFamilyDolphin: async (build: any) => {
    calls.push(`launchPlusFamilyDolphin ${build.id}`);
    return { status: "unsupported" };
  },
};
let roomError: { code: string; status: number; message: string } | null = null;
const rooms: Record<string, unknown> = {};
const accountsManager = {
  modRoom: async (uid: string, code: string) => {
    calls.push(`modRoom ${uid} ${code}`);
    if (roomError) {
      return { ok: false, error: roomError };
    }
    return rooms[code]
      ? { ok: true, value: rooms[code] }
      : { ok: false, error: { code: "unknown_room", status: 404, message: "No such room." } };
  },
  uploadSdListing: async (uid: string, root: string) => {
    calls.push(`uploadSdListing ${uid} ${root}`);
    return { ok: true, value: undefined };
  },
  sdListing: async (uid: string, root: string) => {
    calls.push(`sdListing ${uid} ${root}`);
    return { ok: false, error: { code: "not_found", status: 404, message: "Not found." } };
  },
  uploadRoomSave: async (uid: string, key: string) => {
    calls.push(`uploadRoomSave ${uid} ${key}`);
    return { ok: false, error: { code: "too_big", status: 413, message: "The save is too big." } };
  },
  roomSave: async (uid: string, key: string) => {
    calls.push(`roomSave ${uid} ${key}`);
    return { ok: false, error: { code: "not_found", status: 404, message: "Not found." } };
  },
  rooms: async (uid: string) => {
    calls.push(`rooms ${uid}`);
    return { ok: true, value: { modRooms: [] } };
  },
};

function mask(value: unknown): unknown {
  let text = JSON.stringify(value) ?? "null";
  const escaped = JSON.stringify(dir).slice(1, -1);
  // (a call's text with JSON in it has the folder escaped twice)
  text = text.split(JSON.stringify(escaped).slice(1, -1)).join("<dir>");
  text = text.split(escaped).join("<dir>");
  text = text.replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, "<uuid>");
  text = text.replace(/(\d+):\d{9,}(\.\d+)?/g, "$1:<mtime>");
  text = text.replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z/g, "<date>");
  text = text.replace(/\d+ ms\b/g, "<n> ms");
  text = text.replace(/\d+\.\d s\b/g, "<n> s");
  return JSON.parse(text);
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
let mods: any = null;
async function settle(): Promise<void> {
  for (let i = 0; i < 600 && mods && Object.keys(mods.getState().hashing).length > 0; i++) {
    await sleep(50);
  }
  await sleep(300);
}

const steps: unknown[] = [];
async function run(step: Record<string, any>): Promise<any> {
  let output: unknown = null;
  try {
    if (step.op === "invoke") {
      const answered = await handlers.get(step.channel)!({}, step.payload);
      output = encode(answered.result);
    } else if (step.op === "close") {
      for (const close of closers.splice(0)) {
        await close();
      }
    } else if (step.op === "modBuilds") {
      output = encode(dolphin.modBuilds());
    } else if (step.op === "set") {
      roomError = step.roomError === undefined ? roomError : step.roomError;
      openPathAnswer = step.openPath ?? openPathAnswer;
      if (step.room) {
        rooms[step.room.code] = step.room;
      }
    } else if (step.op === "setup") {
      mods = setupModsIpc({ settingsManager: settingsManager as any, dolphinManager: dolphin as any, accountsManager: accountsManager as any });
      output = [...handlers.keys()].sort();
    }
  } catch (err) {
    output = { error: String(err) };
  }
  await settle();
  steps.push(
    mask({
      ...step,
      output,
      events: sent.splice(0),
      calls: calls.splice(0),
      // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
      log: logged.splice(0).filter((line) => !line.startsWith("error (ipc)")),
    }),
  );
  return output;
}
const invoke = (channel: string, payload: Record<string, unknown> = {}) => run({ op: "invoke", channel, payload });

(async () => {
  await run({ op: "setup" });
  await invoke("mods_getState");
  await invoke("mods_inspectFolder", { folder: at("REX") });
  const added: any = await invoke("mods_addBuild", { input: { name: "", discPath: brawlIso, launcherPath: rexDol, sdPath: null } });
  const rex = added.build.id as string;
  await invoke("mods_hashBuild", { id: rex });
  const addedMelee: any = await invoke("mods_addBuild", { input: { name: "Melee", discPath: meleeIso, launcherPath: null, sdPath: null } });
  const melee = addedMelee.build.id as string;
  await invoke("mods_addBuild", { input: { name: "Gone", discPath: at("nowhere.iso"), launcherPath: null, sdPath: null } });
  await invoke("mods_updateBuild", { id: rex, input: { name: "REX Mine" } });
  await invoke("mods_updateBuild", { id: "nope", input: { name: "x" } });
  await invoke("mods_hashBuild", { id: "nope" });
  await invoke("mods_checkFiles", { id: rex });
  await invoke("mods_cardCodesets", { sdPath: at("no card.raw"), discPath: brawlIso });
  await invoke("mods_codeLists", { id: melee });
  const mine = { name: "Mine", kind: "gecko", lines: ["04001234 00000001"] };
  await invoke("mods_setCodes", { id: melee, codes: { on: [{ ...mine, source: "yours" }], yours: [mine] } });
  await invoke("mods_databaseCodes", { id: melee });
  await invoke("mods_saveInfo", { id: rex });
  await invoke("mods_saveInfo", { id: melee });
  await invoke("mods_importSave", { id: rex, source: at("no save") });
  await invoke("mods_openSaveFolder", { id: rex });
  await run({ op: "set", openPath: "There is no application for this folder." });
  await invoke("mods_openSaveFolder", { id: rex });
  await invoke("mods_setController", { controller: "wiimote" });
  await invoke("mods_refreshControllers");
  await invoke("mods_dismissError");
  await invoke("mods_configureControllers");

  await invoke("mods_host", { buildId: rex, public: true, uid: "host" });
  await invoke("mods_host", { buildId: rex, public: true, uid: "host" });
  await invoke("mods_request", { request: { op: "kick", slot: 2 } });
  await invoke("mods_setController", { controller: "gc" });
  await invoke("mods_configureControllers");
  await run({ op: "close" });

  await invoke("mods_joinByCode", { uid: "u", code: "ZZZZ" });
  await run({ op: "set", roomError: { code: "server_error", status: 500, message: "The server is down." } });
  await invoke("mods_joinByCode", { uid: "u", code: "ZZZZ" });
  await run({ op: "set", roomError: null });
  const state: any = await invoke("mods_getState");
  const rexBuild = state.builds.find((b: any) => b.id === rex);
  await run({
    op: "set",
    room: {
      code: "BKSD",
      build: { hash: rexBuild.hash, name: "REX", disc: BRAWL_DISC, discLabel: "RSBE01" },
      hostName: "ANGE",
      players: 1,
      open: 4,
    },
  });
  await invoke("mods_joinByCode", { uid: "u", code: "bksd" });
  await run({ op: "close" });
  await invoke("mods_join", { buildId: rex, code: "BKSD", uid: "u" });
  await invoke("mods_join", { buildId: rex, code: "BKSD", uid: "u", trustHost: true });
  await run({ op: "close" });
  await invoke("mods_checkRoomCards", { uid: "u", roomRoot: "r".repeat(64), buildIds: [rex, melee] });
  await invoke("mods_setRoomGame", { roomHash: rexBuild.hash, buildId: rex });
  await invoke("mods_setRoomGame", { roomHash: rexBuild.hash, buildId: null });
  await invoke("mods_setRoomGame", { roomHash: rexBuild.hash, buildId: "nope" });
  await invoke("mods_playOffline", { buildId: melee });
  await invoke("mods_playOffline", { buildId: rex });
  await run({ op: "close" });
  await invoke("mods_onlineBuildOf", { id: rex });
  await invoke("mods_onlineBuildOf", { id: "nope" });
  await invoke("mods_playOnline", { id: rex });
  await invoke("mods_playOnline", { id: "nope" });
  await invoke("mods_playOnlineGame", { gameId: "cobalt-1.34" });
  await invoke("mods_hasOnlineGame", { gameId: "cobalt-1.34" });
  await run({ op: "modBuilds" });
  await invoke("mods_removeBuild", { id: melee });
  await invoke("mods_removeBuild", { id: "nope" });
  await invoke("mods_getState");

  process.stdout.write(JSON.stringify(steps, null, 1) + "\n");
  fs.rmSync(dir, { recursive: true, force: true });
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
