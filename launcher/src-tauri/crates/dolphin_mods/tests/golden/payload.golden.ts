/* eslint-disable */
// The mods module's 29 endpoints given payloads of every wrong shape: setup.ts itself
// (`setupModsIpc`) with the stand-ins of endpoints.golden.ts, two games added and checked (REX,
// with its launcher, and Melee, a disc alone) and a room of REX's on the server. Each step invokes
// a channel through utils/ipc.ts's handler with one payload: none, null, a value that is no object,
// {}, an extra field, then each field missing, null, a number, a text, a boolean, a list, an
// object, a BigInt or a Date (and a list's element of each kind); after all channels' steps,
// tools/golden/payload_cases.ts' kinds these lists lack (a RegExp, wrapper objects, an object that
// contains itself, undefined, 0, 0n; NaN, 0n and a Map whole) and mods_join's sdSync of every kind.
// It has the answer as the bridge
// sends it (or the rejection's text), the events sent to the page, the calls made of the managers
// and the log's lines. After each step a Dolphin it started is closed and the settings are put back
// as they were, so every step starts from the same games.
//
// A payload's "<rex>" and "<melee>" are the games' ids, "<dir>" the scratch folder. The output's
// folder is "<dir>", the working folder "<cwd>", a UUID "<uuid>", a file's size:mtime "N:<mtime>", a time "<date>", a duration
// "<n> ms" or "<n> s". Made on Windows:
//
//   cd launcher && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_mods/tests/golden/payload.golden.ts > src-tauri/crates/dolphin_mods/tests/golden/payload.json
import fs from "fs";
import Module from "module";
import path from "path";

// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });
// (A Date's text is in this zone.)
process.env.TZ = "Europe/Stockholm";

const SCRATCH = process.env.PPO_MODS_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\mods_manager";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "payload-"));
const at = (...parts: string[]) => path.join(dir, ...parts);
process.env.USERPROFILE = at("home");
process.env.APPDATA = at("home", "AppData", "Roaming");

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const sent: [string, unknown][] = [];
const logged: string[] = [];
const calls: string[] = [];
// (Nothing reaches the network: the code database's fetch fails as offline, and says so.)
globalThis.fetch = (async (url: unknown) => {
  calls.push(`fetch ${url}`);
  throw new TypeError("fetch failed");
}) as typeof fetch;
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
        openPath: async (p: unknown) => {
          calls.push(`openPath ${p}`);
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
      discIdentity: async (_tool: string, disc: unknown) => {
        calls.push(`discIdentity ${disc}`);
        return typeof disc === "string" && disc.includes("melee") ? MELEE_DISC : BRAWL_DISC;
      },
      readDiscInfo: async (_tool: string, disc: unknown) => {
        calls.push(`readDiscInfo ${disc}`);
        return typeof disc === "string" && disc.includes("melee")
          ? { gameId: "GALE01", title: "Super Smash Bros. Melee", revision: 2, platform: "gamecube", titleId: null }
          : { gameId: "RSBE01", title: "Super Smash Bros. Brawl", revision: 1, platform: "wii", titleId: "0001000052534245" };
      },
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
const user = at("netplay", "User");
write(
  path.join(user, "Cache", "CodeDatabase", "GALE01.txt"),
  ["GALE01", "Super Smash Bros. Melee", "", "Debug Menu [someone]", "04001234 00000001", "Press Z", ""].join("\r\n"),
);

let settings: Record<string, any> = { modBuilds: [], settings: { isoPath: null } };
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
const rooms: Record<string, unknown> = {};
const accountsManager = {
  modRoom: async (uid: unknown, code: string) => {
    calls.push(`modRoom ${uid} ${code}`);
    return rooms[code]
      ? { ok: true, value: rooms[code] }
      : { ok: false, error: { code: "unknown_room", status: 404, message: "No such room." } };
  },
  uploadSdListing: async (uid: unknown, root: string) => {
    calls.push(`uploadSdListing ${uid} ${root}`);
    return { ok: true, value: undefined };
  },
  sdListing: async (uid: unknown, root: unknown) => {
    calls.push(`sdListing ${uid} ${root}`);
    return { ok: false, error: { code: "not_found", status: 404, message: "Not found." } };
  },
  uploadRoomSave: async (uid: unknown, key: string) => {
    calls.push(`uploadRoomSave ${uid} ${key}`);
    return { ok: false, error: { code: "too_big", status: 413, message: "The save is too big." } };
  },
  roomSave: async (uid: unknown, key: string) => {
    calls.push(`roomSave ${uid} ${key}`);
    return { ok: false, error: { code: "not_found", status: 404, message: "Not found." } };
  },
  rooms: async (uid: unknown) => {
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
  // (A relative path is the working folder's.)
  text = text.split(JSON.stringify(process.cwd()).slice(1, -1)).join("<cwd>");
  text = text.replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, "<uuid>");
  text = text.replace(/(\d+):\d{9,}(\.\d+)?/g, "$1:<mtime>");
  text = text.replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z/g, "<date>");
  text = text.replace(/\d+ ms\b/g, "<n> ms");
  text = text.replace(/\d+\.\d s\b/g, "<n> s");
  return JSON.parse(text);
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
let mods: any = null;
async function settle(ms: number): Promise<void> {
  for (let i = 0; i < 600 && mods && Object.keys(mods.getState().hashing).length > 0; i++) {
    await sleep(20);
  }
  await sleep(ms);
}

/** A field's values: a name and a function that makes a new one for each use (`missing`: left out). */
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
  ["true", () => true],
  ["false", () => false],
  ["[]", () => []],
  ['["x"]', () => ["x"]],
  ["{}", () => ({})],
  ["{a: 1}", () => ({ a: 1 })],
  ["1n", () => BigInt(1)],
  ["Date", () => new Date(0)],
];
/** A list's elements of the wrong kind. */
const ELEMENTS: [string, () => unknown][] = [
  ["[5]", () => [5]],
  ["[null]", () => [null]],
  ["[undefined]", () => [undefined]],
  ["[true]", () => [true]],
  ["[[]]", () => [[]]],
  ["[{}]", () => [{}]],
  ["[1n]", () => [BigInt(1)]],
  ["[Date]", () => [new Date(0)]],
  ['["x"]', () => ["x"]],
];
/** Payloads that are not an object of fields. */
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
/** Each channel's matrix, for the shared cases added after all of them. */
const matrices: { channel: string; base: () => any; fields: string[][] }[] = [];

/** `base` with `key` (a path of keys) set to the value `make` makes. */
const withField = (base: () => any, keys: string[], make: () => unknown) => () => {
  const payload = base();
  let into = payload;
  for (const key of keys.slice(0, -1)) {
    into = into[key];
  }
  const value = make();
  if (value === MISSING) {
    delete into[keys[keys.length - 1]];
  } else {
    into[keys[keys.length - 1]] = value;
  }
  return payload;
};

function matrix(channel: string, base: () => any, fields: string[][], lists: string[][] = []) {
  matrices.push({ channel, base, fields });
  for (const [name, make] of WHOLE) {
    steps.push({ channel, name: `payload ${name}`, payload: make });
  }
  steps.push({ channel, name: "payload {}", payload: () => ({}) });
  steps.push({ channel, name: "extra field", payload: () => ({ ...base(), extra: 1 }) });
  steps.push({ channel, name: "extra BigInt", payload: () => ({ ...base(), extra: BigInt(2) }) });
  for (const keys of fields) {
    for (const [name, make] of KINDS) {
      steps.push({ channel, name: `${keys.join(".")} ${name}`, payload: withField(base, keys, make) });
    }
  }
  for (const keys of lists) {
    for (const [name, make] of ELEMENTS) {
      steps.push({ channel, name: `${keys.join(".")} ${name}`, payload: withField(base, keys, make) });
    }
  }
}

const D = "<dir>";
const REX = "<rex>";
const MELEE = "<melee>";
matrix("mods_getState", () => ({}), []);
matrix(
  "mods_addBuild",
  () => ({ input: { name: "N", discPath: `${D}/nowhere.iso`, launcherPath: `${D}/nowhere.dol`, sdPath: null } }),
  [["input"], ["input", "name"], ["input", "discPath"], ["input", "launcherPath"], ["input", "sdPath"]],
);
matrix("mods_updateBuild", () => ({ id: MELEE, input: { name: "M" } }), [
  ["id"],
  ["input"],
  ["input", "name"],
  ["input", "discPath"],
  ["input", "launcherPath"],
]);
matrix("mods_removeBuild", () => ({ id: "nope" }), [["id"]]);
matrix("mods_hashBuild", () => ({ id: REX }), [["id"]]);
matrix("mods_inspectFolder", () => ({ folder: `${D}/REX` }), [["folder"]]);
matrix("mods_host", () => ({ buildId: REX, public: true, uid: "host" }), [["buildId"], ["public"], ["uid"]]);
matrix("mods_playOffline", () => ({ buildId: MELEE }), [["buildId"]]);
matrix("mods_join", () => ({ buildId: REX, code: "BKSD", uid: "u" }), [["buildId"], ["code"], ["uid"], ["trustHost"]]);
matrix("mods_onlineBuildOf", () => ({ id: REX }), [["id"]]);
matrix("mods_playOnline", () => ({ id: REX }), [["id"]]);
matrix("mods_playOnlineGame", () => ({ gameId: "cobalt-1.34" }), [["gameId"]]);
matrix("mods_hasOnlineGame", () => ({ gameId: "cobalt-1.34" }), [["gameId"]]);
matrix("mods_joinByCode", () => ({ uid: "u", code: "ZZZZ" }), [["uid"], ["code"]]);
matrix("mods_setRoomGame", () => ({ roomHash: "h".repeat(64), buildId: REX }), [["roomHash"], ["buildId"]]);
matrix(
  "mods_checkRoomCards",
  () => ({ uid: "u", roomRoot: "r".repeat(64), buildIds: [REX, MELEE] }),
  [["uid"], ["roomRoot"], ["buildIds"]],
  [["buildIds"]],
);
matrix("mods_request", () => ({ request: { op: "kick", slot: 2 } }), [["request"], ["request", "op"]]);
matrix("mods_setController", () => ({ controller: "gc" }), [["controller"]]);
matrix("mods_refreshControllers", () => ({}), []);
matrix("mods_dismissError", () => ({}), []);
matrix("mods_configureControllers", () => ({}), []);
matrix("mods_checkFiles", () => ({ id: REX }), [["id"]]);
matrix("mods_saveInfo", () => ({ id: MELEE }), [["id"]]);
matrix("mods_cardCodesets", () => ({ sdPath: `${D}/no card.raw`, discPath: `${D}/games/brawl.iso` }), [
  ["sdPath"],
  ["discPath"],
]);
matrix("mods_codeLists", () => ({ id: MELEE }), [["id"]]);
matrix(
  "mods_setCodes",
  () => ({ id: MELEE, codes: { on: [], yours: [] } }),
  [["id"], ["codes"], ["codes", "on"], ["codes", "yours"]],
  [["codes", "on"]],
);
matrix("mods_databaseCodes", () => ({ id: MELEE }), [["id"]]);
matrix("mods_importSave", () => ({ id: MELEE, source: `${D}/no save` }), [["id"], ["source"]]);
matrix("mods_openSaveFolder", () => ({ id: MELEE }), [["id"]]);

// Then, for every channel, what tools/golden/payload_cases.ts has and the lists above lack: the whole
// payload NaN, 0n, a Map and each of ODD_KINDS (a RegExp, the wrapper objects, an object that contains
// itself), and each field undefined, 0, 0n and each of ODD_KINDS. (After the steps above, so that the
// golden file only gains steps.)
{
  const shared = require("../../../../tools/golden/payload_cases");
  const has = new Set([...WHOLE.map(([name]) => name), ...KINDS.map(([name]) => name)]);
  const wholeMore = (shared.WHOLE as [string, () => unknown][]).filter(([name]) => !has.has(name));
  const kindsMore = (shared.KINDS as [string, () => unknown][]).filter(([name]) => !has.has(name));
  const odd = shared.ODD_KINDS as [string, () => unknown][];
  for (const { channel, base, fields } of matrices) {
    for (const [name, make] of [...wholeMore, ...odd]) {
      steps.push({ channel, name: `payload ${name}`, payload: make });
    }
    for (const keys of fields) {
      for (const [name, make] of [...kindsMore, ...odd]) {
        steps.push({ channel, name: `${keys.join(".")} ${name}`, payload: withField(base, keys, make) });
      }
    }
  }
  // mods_join's answer to the SD card question (passed on into the room's file as it is), every kind and the two answers.
  const answers: [string, () => unknown][] = [
    ['"yes"', () => "yes"],
    ['"overwrite"', () => "overwrite"],
  ];
  for (const [name, make] of [...KINDS, ...kindsMore, ...odd, ...answers]) {
    steps.push({
      channel: "mods_join",
      name: `sdSync ${name}`,
      payload: withField(() => ({ buildId: REX, code: "BKSD", uid: "u" }), ["sdSync"], make),
    });
  }
}

(async () => {
  mods = setupModsIpc({ settingsManager: settingsManager as any, dolphinManager: dolphin as any, accountsManager: accountsManager as any });
  await settle(300);
  const rex = (await handlers.get("mods_addBuild")!({}, {
    input: { name: "", discPath: brawlIso, launcherPath: rexDol, sdPath: null },
  })).result as any;
  await settle(300);
  const melee = (await handlers.get("mods_addBuild")!({}, {
    input: { name: "Melee", discPath: meleeIso, launcherPath: null, sdPath: null },
  })).result as any;
  await settle(300);
  const ids: Record<string, string> = { [REX]: rex.build.id, [MELEE]: melee.build.id };
  const rexBuild = mods.builds().find((b: any) => b.id === rex.build.id);
  rooms.BKSD = {
    code: "BKSD",
    build: { hash: rexBuild.hash, name: "REX", disc: BRAWL_DISC, discLabel: "RSBE01" },
    hostName: "ANGE",
    players: 1,
    open: 4,
  };
  const saved = JSON.stringify(settings);
  sent.splice(0);
  calls.splice(0);
  logged.splice(0);

  // (A text of a payload: "<dir>" is the folder, with "/" for the separator after it; "<rex>" and
  // "<melee>" the games' ids.)
  // (An object that contains itself is given as one too.)
  const given = (value: unknown, seen = new Map<unknown, unknown>()): unknown => {
    if (typeof value === "string" && value.startsWith(D)) {
      return path.join(dir, ...value.slice(D.length).split("/").filter(Boolean));
    }
    if (typeof value === "string" && ids[value]) {
      return ids[value];
    }
    if (seen.has(value)) {
      return seen.get(value);
    }
    if (Array.isArray(value)) {
      const copy: unknown[] = [];
      seen.set(value, copy);
      for (const item of value) {
        copy.push(given(item, seen));
      }
      return copy;
    }
    if (value && Object.getPrototypeOf(value) === Object.prototype) {
      const copy: Record<string, unknown> = {};
      seen.set(value, copy);
      for (const [k, v] of Object.entries(value)) {
        copy[k] = given(v, seen);
      }
      return copy;
    }
    return value;
  };

  const out: unknown[] = [];
  for (const step of steps) {
    let output: unknown;
    try {
      const answered = await handlers.get(step.channel)!({}, given(step.payload()));
      output = { result: encode(answered.result) };
    } catch (err) {
      output = { error: String(err) };
    }
    await settle(30);
    for (const close of closers.splice(0)) {
      await close();
    }
    await settle(30);
    out.push(
      mask({
        channel: step.channel,
        name: step.name,
        payload: encode(step.payload()),
        ...(output as object),
        events: sent.splice(0),
        calls: calls.splice(0),
        // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
        log: logged.splice(0).filter((line) => !line.startsWith("error (ipc)")),
      }),
    );
    settings = JSON.parse(saved);
    mods.dismissError();
    sent.splice(0);
  }

  process.stdout.write(JSON.stringify({ zone: process.env.TZ, steps: out }, null, 1) + "\n");
  fs.rmSync(dir, { recursive: true, force: true });
  setTimeout(() => process.exit(0), 100);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
