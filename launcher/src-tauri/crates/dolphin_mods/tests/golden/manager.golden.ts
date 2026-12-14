/* eslint-disable */
// The real ModsManager (mods_manager.ts) through a session of the Other Games tab, with stand-ins for
// the settings, the Dolphin manager (it records each launch and closes when told), DolphinTool (not
// there: every step that would run it fails as it does then), the disc checks (disc_info's
// discIdentity and readDiscInfo), the room lookup, the SD card root, the accounts server's stores
// and the code database. Each step does one thing and has what came of it: the answer or the error
// (String(err)), the manager's events in order, its log lines, and the Dolphins launched.
//
// Steps: the first state; a mod folder looked into, added and hashed; a game whose disc is not there;
// a GameCube game; a second copy of the mod (the duplicate leaves); a rename and an unknown id; P+
// installed and the Brawl disc set (the built-in Project+ and Brawl come); the files check; codes
// listed, from the database, set; a public room hosted with its save, a second host refused, a
// request, Dolphin closed; join by code (no code, no room, a room of the mod); a room with another SD
// card (the question, then yes with the listing); offline play; saves; the Joins with cards; the
// room game picked; the controller; removals.
//
// The scratch folder is written "<tmp>", a UUID "<uuid>", a file's size:mtime "N:<mtime>", a time
// "<date>", a duration "<n> ms" or "<n> s". Made on Windows:
//
//   cd launcher && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_mods/tests/golden/manager.golden.ts > src-tauri/crates/dolphin_mods/tests/golden/manager.json
import fs from "fs";
import Module from "module";
import path from "path";
import { createHash } from "crypto";

const SCRATCH = process.env.PPO_MODS_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\mods_manager";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "golden-"));
const at = (...parts: string[]) => path.join(dir, ...parts);

const logged: string[] = [];
const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) =>
      logged.push(`${level} (${scope}): ${args.map((a) => (a instanceof Error ? String(a) : a)).join(" ")}`);
  }
  return log;
};
const fakeLog = { ...logOf(""), scope: (name: string) => logOf(name) };

const BRAWL_DISC = "a56ffa9437ddf80f4e4fa9c9bfddc7094d216483";
const MELEE_DISC = "aa".repeat(20);

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, parent: any, ...rest: unknown[]) {
  if (request === "electron-log") {
    return { __esModule: true, default: fakeLog };
  }
  if (request === "electron") {
    return { app: { getPath: (name: string) => at("electron", name), getName: () => "Brawl Online-golden", getVersion: () => "0.0.0", isPackaged: false } };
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

import { ModsManager } from "../../../../../src/dolphin/mods/mods_manager";
import { encode } from "../../../../../src/tauri/codec";

const write = (file: string, text: string) => {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
};

// The files: two discs, Brawl Online's P+ (installed later), a mod's Dolphin folder with its save.
const brawlIso = at("games", "brawl.iso");
const meleeIso = at("games", "melee.iso");
write(brawlIso, "brawl");
write(meleeIso, "melee");
const rexDol = at("REX", "User", "Launcher", "REX Launcher.dol");
const rexCard = at("REX", "User", "Wii", "sd.raw");
write(rexDol, "rex");
write(rexCard, "rex card");
write(at("REX", "User", "Wii", "title", "00010000", "52534245", "data", "autosv0.bin"), "rex rules");
const user = at("netplay", "User");

const settings: Record<string, any> = { modBuilds: [], settings: { isoPath: null } };
const settingsManager = {
  get: () => settings,
  updateSetting: async (key: string, value: unknown) => {
    settings[key] = value;
  },
};
const launches: unknown[] = [];
const closers: Array<() => void | Promise<void>> = [];
const dolphin = {
  netplayUserFolder: () => user,
  netplayOnlineDir: () => path.join(user, "Online"),
  isNetplayRunning: () => false,
  launchModsDolphin: async (build: any, arg: unknown, onClose: () => void | Promise<void>, saves?: unknown) => {
    launches.push({ build: build.id, room: arg ?? null, saves: saves ?? null });
    closers.push(onClose);
  },
};
const rooms: Record<string, unknown> = {};
const listings = new Map<string, Uint8Array>();
const saves = new Map<string, Uint8Array>();
const DATABASE = ["GALE01", "Super Smash Bros. Melee", "", "Debug Menu [someone]", "04001234 00000001", "Press Z", ""].join("\r\n");

const mods = new ModsManager(
  settingsManager as any,
  dolphin as any,
  async () => at("DolphinTool.exe"),
  async (_uid, code) => (rooms[code] as any) ?? null,
  async (_tool, sd) => `root of ${fs.readFileSync(sd, "utf8")}`,
  {
    upload: async (_uid, root, listing) => void listings.set(root, listing),
    fetch: async (_uid, root) => listings.get(root) ?? null,
  },
  () => [at("own Dolphin")],
  async (gameId) => (gameId === "GALE01" ? DATABASE : null),
  {
    upload: async (_uid, key, pack) => void saves.set(key, pack),
    fetch: async (_uid, key) => saves.get(key) ?? null,
  },
  async () => null,
);
const events: unknown[] = [];
mods.onEvent((event) => events.push(event));

function mask(value: unknown): unknown {
  let text = JSON.stringify(value, (_k, v) => (v === undefined ? null : v)) ?? "null";
  const escaped = JSON.stringify(dir).slice(1, -1);
  text = text.split(escaped).join("<tmp>");
  text = text.replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, "<uuid>");
  text = text.replace(/(\d+):\d{9,}(\.\d+)?/g, "$1:<mtime>");
  text = text.replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z/g, "<date>");
  text = text.replace(/\d+ ms\b/g, "<n> ms");
  text = text.replace(/\d+\.\d s\b/g, "<n> s");
  return JSON.parse(text);
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
/** Waits until no game is being hashed, then a little longer for the tasks a step left running. */
async function settle(): Promise<void> {
  for (let i = 0; i < 600 && Object.keys(mods.getState().hashing).length > 0; i++) {
    await sleep(50);
  }
  await sleep(300);
}

const steps: unknown[] = [];
async function step(name: string, fn: () => unknown): Promise<any> {
  const out: Record<string, unknown> = { step: name };
  let answer: unknown;
  try {
    answer = await fn();
    // (The answer and the events in the bridge's form, codec.ts encode: the page gets a key whose value is
    // undefined, which the replacer below would write as null.)
    out.answer = answer === undefined ? "<undefined>" : encode(answer);
  } catch (err) {
    out.error = String(err);
  }
  await settle();
  out.events = encode(events.splice(0));
  out.log = logged.splice(0);
  out.launches = launches.splice(0);
  steps.push(mask(out));
  return answer;
}
async function closeDolphin(): Promise<void> {
  for (const close of closers.splice(0)) {
    await close();
  }
}

(async () => {
  await step("the first state", () => mods.getState());
  await step("inspectFolder of the mod's folder", () => mods.inspectFolder(at("REX")));
  const rex = await step("addBuild of the mod", () =>
    mods.addBuild({ name: "", discPath: brawlIso, launcherPath: rexDol, sdPath: rexCard }),
  );
  await step("hashBuild of the mod", () => mods.hashBuild(rex.id));
  await step("addBuild of a disc that is not there", () =>
    mods.addBuild({ name: "Gone", discPath: at("nowhere.iso"), launcherPath: null, sdPath: null }),
  );
  const melee = await step("addBuild of a GameCube game", () =>
    mods.addBuild({ name: "Melee", discPath: meleeIso, launcherPath: null, sdPath: null }),
  );
  await step("addBuild of the mod again", () =>
    mods.addBuild({ name: "REX again", discPath: brawlIso, launcherPath: rexDol, sdPath: rexCard }),
  );
  await step("updateBuild renames the mod", () => mods.updateBuild(rex.id, { name: "REX Mine" }));
  await step("updateBuild of an unknown game", () => mods.updateBuild("nope", { name: "x" }));

  write(path.join(user, "Launcher", "Project+ Netplay Launcher.dol"), "launcher");
  write(path.join(user, "Wii", "sd.raw"), "pplus card");
  settings.settings.isoPath = brawlIso;
  await step("refreshBuiltIn with P+ installed and the Brawl disc set", () => mods.refreshBuiltIn());
  const builtIn = mods.builds().filter((b) => b.builtIn);
  for (const b of builtIn) {
    await step(`hashBuild of ${b.name}`, () => mods.hashBuild(b.id));
  }
  await step("the builds", () => mods.builds());
  await step("checkFiles of the mod", () => mods.checkFiles(rex.id));
  await step("checkFiles of an unknown game", () => mods.checkFiles("nope"));
  await step("codeLists of the GameCube game", () => mods.codeLists(melee.id));
  await step("databaseCodes of the GameCube game", () => mods.databaseCodes(melee.id));
  const mine = { name: "Mine", kind: "gecko", lines: ["04001234 00000001"] };
  await step("setCodes of the GameCube game", () =>
    mods.setCodes(melee.id, { on: [{ ...mine, source: "yours" }], yours: [mine] } as any),
  );

  await step("host of the mod", () => mods.host({ buildId: rex.id, public: true, uid: "host" }));
  await step("host again while Dolphin is open", () => mods.host({ buildId: rex.id, public: true, uid: "host" }));
  await step("the state with a room open", () => mods.getState());
  await step("request of a kick", async () => {
    fs.mkdirSync(path.join(user, "Online"), { recursive: true });
    await mods.request({ op: "kick", slot: 2 });
    return JSON.parse(fs.readFileSync(path.join(user, "Online", "mods-request.json"), "utf8"));
  });
  await step("Dolphin closes", () => closeDolphin());

  await step("joinByCode with no code", () => mods.joinByCode({ uid: "u", code: "" }));
  await step("joinByCode of no room", () => mods.joinByCode({ uid: "u", code: "ZZZZ" }));
  const rexBuild = mods.builds().find((b) => b.id === rex.id)!;
  rooms.BKSD = {
    code: "BKSD",
    build: { hash: rexBuild.hash, name: "REX", disc: BRAWL_DISC, discLabel: "RSBE01", sd: rexBuild.parts?.sdCard },
    hostName: "ANGE",
    players: 1,
    open: 4,
    started: false,
  };
  await step("joinByCode of a room of the mod", () => mods.joinByCode({ uid: "u", code: "bksd" }));
  await step("Dolphin closes after the join", () => closeDolphin());

  rooms.CARD = {
    code: "CARD",
    build: { hash: rexBuild.hash, name: "REX", disc: BRAWL_DISC, discLabel: "RSBE01", sd: "other root" },
    hostName: "NEST",
    players: 2,
    open: 2,
  };
  listings.set("other root", new Uint8Array([4, 0, 0, 0, 1, 2, 3, 4]));
  await step("join of a room with another SD card", () => mods.join({ buildId: rex.id, code: "CARD", uid: "u" }));
  await step("join of it, yes to the SD card", () =>
    mods.join({ buildId: rex.id, code: "CARD", uid: "u", sdSync: "yes" }),
  );
  await step("Dolphin closes after the SD card join", () => closeDolphin());

  await step("playOffline of the GameCube game", () => mods.playOffline(melee.id));
  await step("Dolphin closes after offline play", () => closeDolphin());
  await step("saveInfo of the mod", () => mods.saveInfo(rex.id));
  await step("saveInfo of the GameCube game", () => mods.saveInfo(melee.id));
  await step("saveFolder of the mod", () => mods.saveFolder(rex.id));
  await step("importSave from a folder that is not there", () => mods.importSave(rex.id, at("no save")));
  await step("checkRoomCards", () =>
    mods.checkRoomCards({ uid: "u", roomRoot: "other root", buildIds: [rex.id, melee.id, "nope"] }),
  );
  await step("setRoomGame of an unknown game", () => mods.setRoomGame("h".repeat(64), "nope"));
  await step("setRoomGame of the mod", () => mods.setRoomGame(rexBuild.hash!, rex.id));
  await step("setController", () => mods.setController("wiimote"));
  await step("controller", () => mods.controller());
  await step("removeBuild of the built-in Project+", () => mods.removeBuild(builtIn[0].id));
  await step("removeBuild of the mod", () => mods.removeBuild(rex.id));
  await step("removeBuild of an unknown game", () => mods.removeBuild("nope"));
  await step("the last state", () => mods.getState());

  process.stdout.write(JSON.stringify(steps, null, 1) + "\n");
  fs.rmSync(dir, { recursive: true, force: true });
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
