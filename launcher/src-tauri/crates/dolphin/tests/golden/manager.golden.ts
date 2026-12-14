/* eslint-disable no-console, simple-import-sort/imports, import/first, no-await-in-loop, no-restricted-syntax, @typescript-eslint/no-explicit-any */
/**
 * The real DolphinManager (manager.ts) with the real SettingsManager, Electron and electron-settings stood in for,
 * on folders made here, and the crate's stand-in program as Dolphin. Each step does one thing and has what came of
 * it: the answer or the error, the events the manager sent in order, the log's lines, the message boxes asked, the
 * stand-ins called (installDolphin, bundledDolphinReady in the moves), some settings, and every file under the
 * scratch folder (text files with their text, `.exe` files as "<binary>").
 *
 * Sections: moving the Brawl Online folder and the game files (every refusal the folders can give, cancelled and
 * taken copies, the install folder of a packaged launcher); closing the netplay Dolphin in every state (nothing open,
 * a game that answers it is closing, one in its game, one that does not answer, one that crashes, Configure's
 * playback Dolphin) and the settings sent to a running game; the bundled Dolphin's install (fresh, done, its
 * executable gone, a newer bundle, a bundle without its manifest); the launching half (replays without a header,
 * the search's game list, the game switch request, a mod of Project+ refused, Project Punch and a replay without a
 * disc, another Dolphin's settings imported, an Other Games game offline in the stand-in with the moves and Remove
 * on Project+ refused while it runs, then Remove on Project+). Nothing in it downloads: a step that would get
 * Project+'s files is not one.
 *
 * The scratch folder is written "<tmp>", a UUID "<uuid>", a time "N ms" or "N s", a kept crash log's date "<date>".
 * Made on Windows. Needs the stand-in built first:
 *
 *   cd launcher/src-tauri && cargo build -p ppo-dolphin --bin ppo-dolphin-stand-in
 *   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin/tests/golden/manager.golden.ts > src-tauri/crates/dolphin/tests/golden/manager.json
 */
import fs from "fs";
import Module from "module";
import path from "path";

Object.defineProperty(process, "type", { value: "browser" });

const STAND_IN =
  process.env.PPO_STAND_IN ?? "E:\\brawl-online-testing\\tauri-launcher\\target\\debug\\ppo-dolphin-stand-in.exe";
const SCRATCH = process.env.PPO_DOLPHIN_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\dolphin";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "manager-"));
const at = (...parts: string[]) => path.join(dir, ...parts);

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
const dialogs: unknown[] = [];
const answers: number[] = [];
let store: Record<string, unknown> = {};

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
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
      shell: {},
      protocol: { handle: () => undefined },
      ipcMain: { handle: () => undefined, on: () => undefined, removeHandler: () => undefined },
      ipcRenderer: {},
      BrowserWindow: { getFocusedWindow: () => null, getAllWindows: () => [] },
      dialog: {
        showMessageBox: async (options: unknown) => {
          dialogs.push(options);
          return { response: answers.shift() ?? 0 };
        },
      },
    };
  }
  return originalLoad.call(this, request, ...rest);
};

import { DolphinManager } from "@dolphin/manager";
import { SettingsManager } from "@settings/settings_manager";
import { encode } from "../../../../../src/tauri/codec";

const NETPLAY = "netplay" as any;
const PLAYBACK = "playback" as any;

// --- what is told ------------------------------------------------------------------------------------------------
const escaped = JSON.stringify(dir).slice(1, -1);
const scrub = (s: string) =>
  s
    .split(escaped)
    .join("<tmp>")
    .split(dir)
    .join("<tmp>")
    .replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, "<uuid>")
    .replace(/\b\d+ ms\b/g, "N ms")
    .replace(/\b\d+\.\d s\b/g, "N s")
    .replace(/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z/g, "<time>")
    .replace(/\d{4}-\d{2}-\d{2}-\d{6}/g, "<date>")
    .replace(/playback-comms-[0-9a-f]{24}/g, "playback-comms-<id>");
const told = (value: unknown): any => (value === undefined ? null : JSON.parse(scrub(JSON.stringify(value))));
// What reaches the page (an answer, an event) in the bridge's form, which keeps a key whose value is undefined
// (JSON.stringify drops it; Electron's clone keeps it). An answer of undefined itself is told as null, as before.
const forPage = (value: unknown): unknown => (value === undefined ? undefined : encode(value));

function listing(): unknown {
  const out: unknown[] = [];
  const walk = (d: string, rel: string) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
      const p = rel ? `${rel}/${e.name}` : e.name;
      if (p === "bin" || p === "userData/Settings" || p === "temp") {
        continue;
      }
      if (e.isDirectory()) {
        // (userData itself: the Rust SettingsManager keeps its Settings file there, this script's in memory.)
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

const SETTING_KEYS = [
  "mainFolder",
  "gameFilesFolder",
  "rootSlpPath",
  "favoriteHighlights",
  "clipsFolder",
  "netplayDolphinPath",
  "playbackDolphinPath",
  "enableMusic",
  "disableChat",
  "potatoMode",
  "enableNetplayReplays",
  "useMonthlySubfolders",
  "enableStreamGames",
];

let settings: SettingsManager;
let manager: DolphinManager;
const events: unknown[] = [];
const calls: string[] = [];
const steps: unknown[] = [];

async function step(name: string, run: () => Promise<unknown>) {
  let outcome: Record<string, unknown>;
  try {
    outcome = { result: told(forPage(await run())) };
  } catch (err: any) {
    outcome = { error: { name: err?.name ?? null, message: scrub(String(err?.message ?? err)) } };
  }
  const s = settings.get().settings as any;
  steps.push({
    step: name,
    ...outcome,
    events: told(encode(events.splice(0))),
    log: told(logged.splice(0)),
    dialogs: told(dialogs.splice(0)),
    calls: calls.splice(0),
    settings: told(Object.fromEntries(SETTING_KEYS.map((k) => [k, s[k] ?? null]))),
    tree: listing(),
  });
}

function write(p: string, content = "x") {
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, content);
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
async function until(check: () => boolean) {
  for (let i = 0; i < 400 && !check(); i += 1) {
    await sleep(25);
  }
}

/** A fresh scratch folder (but the stand-in), Settings and manager. */
function fresh({ packaged = false, stubs = false } = {}) {
  for (const name of fs.readdirSync(dir)) {
    if (name !== "bin") {
      fs.rmSync(path.join(dir, name), { recursive: true, force: true });
    }
  }
  store = {};
  app.isPackaged = packaged;
  settings = new SettingsManager();
  manager = new DolphinManager(settings);
  manager.events.subscribe((event: unknown) => events.push(event));
  if (stubs) {
    (manager as any).installDolphin = async (type: string) => void calls.push(`installDolphin ${type}`);
    (manager as any).bundledDolphinReady = async () => void calls.push("bundledDolphinReady");
  }
  manager.setReplayPathRebaser(async (move) => void calls.push(`rebase ${scrub(move.from)} -> ${scrub(move.to)}`));
  logged.splice(0);
  events.splice(0);
}

/** The game files where the launcher leaves them, and replays with a clip and a spectated game. */
async function legacyLayout() {
  const netplay = at("userData", "netplay");
  write(path.join(netplay, "User", "Config", "Dolphin.ini"), "[General]\n");
  write(path.join(netplay, "User", "Wii", "sd.raw"), "card");
  write(path.join(netplay, "pplus", "pplus.json"), "{}");
  write(path.join(netplay, "Dolphin.exe"), "exe");
  write(
    path.join(netplay, "dolphin.json"),
    JSON.stringify({ version: "1", executable: "Dolphin.exe", entries: ["Dolphin.exe"], files: 1, size: 3 }),
  );
  const replays = settings.getRootSlpPath();
  const replay = path.join(replays, "2026-10", "Game_1.brep");
  write(replay, "replay");
  write(path.join(replays, "Highlights", "combo.mp4"), "video");
  write(path.join(replays, "Spectated", "s.brep"), "spectated");
  await settings.updateSetting("favoriteHighlights", [`${replay}|combo|10`]);
}

/** The stand-in as the netplay Dolphin, with its own arguments for the next start. */
function standIn(...args: string[]) {
  write(at("bin", "stand-in.args"), args.join("\n"));
}

async function moves() {
  fresh({ stubs: true });
  await legacyLayout();
  await step("main folder: moves the game files and the replays", () => manager.moveMainFolder(at("D", "Brawl")));
  await step("main folder: already there", () => manager.moveMainFolder(at("D", "Brawl")));
  await step("main folder: moves everything again", () => manager.moveMainFolder(at("second")));

  fresh({ stubs: true });
  await legacyLayout();
  write(at("Games", "other.txt"));
  await step("main folder: a folder with other things gets a Brawl Online folder", () =>
    manager.moveMainFolder(at("Games")),
  );

  fresh({ stubs: true });
  await legacyLayout();
  write(at("My Replays", "a.brep"));
  await settings.updateSetting("rootSlpPath", at("My Replays"));
  await step("main folder: the player's replay folder stays", () => manager.moveMainFolder(at("D", "Brawl")));

  fresh({ stubs: true });
  await legacyLayout();
  write(at("D", "Brawl", "Replays", "someone else's.brep"));
  await step("main folder: its Replays folder has things", () => manager.moveMainFolder(at("D", "Brawl")));

  fresh({ stubs: true });
  await legacyLayout();
  await step("main folder: inside the replay folder", () =>
    manager.moveMainFolder(path.join(settings.getRootSlpPath(), "BO")),
  );

  fresh({ stubs: true });
  await legacyLayout();
  write(at("X", "Game Files", "User", "Config", "Dolphin.ini"), "[Core]\n");
  answers.push(1);
  await step("main folder: game files there, not taken", () => manager.moveMainFolder(at("X")));
  answers.push(0);
  await step("main folder: game files there, taken", () => manager.moveMainFolder(at("X")));

  fresh({ stubs: true });
  write(at("My Replays", "a.brep"));
  write(at("Y", "Game Files", "User", "Wii", "sd.raw"), "card");
  await settings.updateSetting("rootSlpPath", at("My Replays"));
  await settings.updateSetting("gameFilesFolder", at("Y", "Game Files"));
  await step("main folder: nothing to move", () => manager.moveMainFolder(at("Y")));
  await step("main folder: nothing to move again", () => manager.moveMainFolder(at("Y")));

  fresh({ stubs: true });
  await legacyLayout();
  await settings.updateSetting("netplayDolphinPath", at("userData", "netplay", "Dolphin.exe"));
  await step("game files: moved", () => manager.moveGameFiles(at("E", "Games")));
  await step("game files: already there", () => manager.moveGameFiles(at("E", "Games")));
  await step("game files: inside them", () => manager.moveGameFiles(at("E", "Games", "sub")));
  await step("game files: back to the default", () => manager.moveGameFiles(null));
  await step("game files: the default again", () => manager.moveGameFiles(null));
  write(at("F", "x.txt"));
  await step("game files: a folder with other things", () => manager.moveGameFiles(at("F")));
  write(at("userData", "netplay", "User", "Config", "Dolphin.ini"), "[Core]\n");
  answers.push(1);
  await step("game files: a copy in the default, not taken", () => manager.moveGameFiles(null));
  answers.push(0);
  await step("game files: a copy in the default, taken", () => manager.moveGameFiles(null));

  fresh({ packaged: true, stubs: true });
  await legacyLayout();
  await step("main folder: inside the install folder", () => manager.moveMainFolder(at("app", "sub")));
  await step("game files: inside the install folder", () => manager.moveGameFiles(at("app", "g")));
}

async function closing() {
  fresh();
  fs.mkdirSync(at("bin"), { recursive: true });
  fs.copyFileSync(STAND_IN, at("bin", "Dolphin.exe"));
  write(at("bin", "template", "Config", "Dolphin.ini"), "[General]\n");
  process.env.PPO_DOLPHIN_PATH = at("bin", "Dolphin.exe");
  process.env.PPO_DOLPHIN_USER_TEMPLATE = at("bin", "template");
  fresh();
  const online = manager.netplayOnlineDir();
  const user = manager.netplayUserFolder();
  const running = () => manager.isNetplayRunning();
  const state = () => ({
    running: manager.isNetplayRunning(),
    busy: manager.isBusy(),
    message: manager.netplayOpenMessage(),
    refusedBy: manager.handOffRefusedBy(),
  });

  await step("nothing open", async () => ({
    ifIdle: await manager.closeNetplayIfIdle(),
    otherGame: await manager.closeNetplayForOtherGame(),
    quit: (await manager.closeNetplayForQuit()) ?? null,
    switch: (await manager.closeNetplayForSwitch()) ?? null,
    brawlback: (await manager.closeNetplayForBrawlback()) ?? null,
    emissaryUpdate: await manager.closeEmissaryForUpdate(),
    inputDelay: (await manager.sendInputDelayToGame({ inputDelay: 3 })) ?? null,
    rank: (await manager.sendRankDisplayToGame(true)) ?? null,
    hotkey: (await manager.sendClipHotkeyToGame(5)) ?? null,
    display: (await manager.sendInputDisplayToGame({ enabled: true, x: 1, y: 2, width: 3 })) ?? null,
    ...state(),
  }));

  standIn("--online", online, "--answer", "closing");
  await step("configure: the netplay Dolphin starts", async () => {
    await manager.configureDolphin(NETPLAY);
    return state();
  });
  await step("settings sent to the running game", async () => {
    await manager.sendInputDelayToGame({ inputDelay: 4, offlineDelay: 2 });
    await manager.sendInputDisplayToGame({ enabled: true, x: 10, y: 20, width: 300 });
    await manager.sendRankDisplayToGame(false);
    await manager.sendClipHotkeyToGame(96);
    await manager.sendChatSettingsToGame(true);
    await manager.writeQuickChat();
    return null;
  });
  await step("close if idle: it closes", async () => {
    const closed = await manager.closeNetplayIfIdle();
    await until(() => !running());
    return { closed, ...state() };
  });

  standIn("--online", online, "--answer", "in-game");
  await manager.configureDolphin(NETPLAY);
  await step("close if idle: in its game", async () => ({
    ifIdle: await manager.closeNetplayIfIdle(),
    otherGame: await manager.closeNetplayForOtherGame(),
    ...state(),
  }));
  await step("quit: closed though in its game", async () => {
    await manager.closeNetplayForQuit();
    await until(() => !running());
    return state();
  });

  standIn("--online", online, "--answer", "none", "--linger", at("bin", "go"));
  await manager.configureDolphin(NETPLAY);
  await step("switch: no answer, ended", async () => {
    await manager.closeNetplayForSwitch();
    await until(() => !running());
    return state();
  });

  standIn("--online", online, "--answer", "closing");
  await manager.configureDolphin(NETPLAY);
  await step("brawlback: it closes", async () => {
    await manager.closeNetplayForBrawlback();
    await until(() => !running());
    return state();
  });

  standIn("--linger", at("bin", "go2"));
  await manager.configureDolphin(NETPLAY, { extraArgs: ["--extra"] });
  await step("reset while open", async () => {
    await manager.reinstallDolphin(NETPLAY, true);
    await manager.configureDolphin(NETPLAY);
    write(at("bin", "go2"));
    await until(() => !running());
    return state();
  });

  write(path.join(user, "Logs", "dolphin.log"), "the crashed run");
  // (It saves other settings than the launcher's, and the launcher takes them when it closes.)
  standIn(
    "--exit",
    "3",
    "--edit",
    path.join(user, "Config", "Dolphin.ini"),
    ...["Music", "DisableChat", "PotatoMode", "SaveReplays"].flatMap((key) => {
      const on = key === "DisableChat" || key === "PotatoMode";
      return ["--from", `${key} = ${on ? "False" : "True"}`, "--to", `${key} = ${on ? "True" : "False"}`];
    }),
  );
  await step("a crash", async () => {
    await manager.configureDolphin(NETPLAY);
    await until(() => !running());
    // (The kept log is the close handler's last act.)
    await until(() => fs.readdirSync(path.join(user, "Logs")).some((name) => name.startsWith("crash-")));
    return state();
  });

  standIn("--exit", "0");
  await step("configure: the playback Dolphin", async () => {
    await manager.configureDolphin(PLAYBACK);
    await until(() => !manager.isBusy());
    return state();
  });
  delete process.env.PPO_DOLPHIN_PATH;
  delete process.env.PPO_DOLPHIN_USER_TEMPLATE;
}

async function bundled() {
  const bundle = (version: string, exe: string, manifest = true) => {
    fs.rmSync(at("bundle"), { recursive: true, force: true });
    write(at("bundle", "Dolphin.exe"), exe);
    if (manifest) {
      write(
        at("bundle", "dolphin.json"),
        JSON.stringify({ version, executable: "Dolphin.exe", entries: ["Dolphin.exe"], files: 1, size: exe.length }),
      );
    }
  };
  process.env.PPO_BUNDLED_DOLPHIN = at("bundle");
  fresh({ packaged: true });
  bundle("1.0.0", "exe1");
  await step("bundled: installed", () => manager.bundledDolphinReady());
  await step("bundled: done already", () => manager.bundledDolphinReady());
  fs.rmSync(at("userData", "netplay", "Dolphin.exe"));
  await step("bundled: its executable gone", () => manager.bundledDolphinReady());
  const kept = fs.readFileSync(at("userData", "netplay", "dolphin.json"));
  fresh({ packaged: true });
  write(at("userData", "netplay", "dolphin.json"), kept.toString());
  write(at("userData", "netplay", "Dolphin.exe"), "exe1");
  bundle("1.0.1", "exe22");
  await step("bundled: a newer bundle", () => manager.bundledDolphinReady());
  fresh({ packaged: true });
  bundle("1.0.2", "exe333", false);
  await step("bundled: no manifest", async () => {
    await manager.bundledDolphinReady();
    return manager.isBusy();
  });
  await step("bundled: no manifest, tried again", () => manager.bundledDolphinReady());
  await step("set-up: the bundle has no manifest", () => manager.installDolphin(NETPLAY));

  // The set-up as a whole, switched to a mod whose share of Project+'s files is in place (nothing is
  // downloaded), with the stand-in as the configured Dolphin answering --version.
  process.env.PPO_DOLPHIN_USER_TEMPLATE = at("bin", "template");
  fresh();
  bundle("1.0.3", "exe4444");
  await settings.updateSetting("netplayDolphinPath", at("bin", "Dolphin.exe"));
  await settings.updateSetting("playbackDolphinPath", at("bin", "Dolphin.exe"));
  await settings.updateSetting("onlineGame", "cobalt-1.35");
  standIn("--version", "0.1.0");
  write(at("userData", "netplay", "User", "Launcher", "Project+ Netplay Launcher.dol"), "dol");
  write(at("userData", "netplay", "User", "Launcher", "Project+ Offline Launcher.dol"), "dol");
  write(at("userData", "netplay", "pplus", "pplus.json"), JSON.stringify({ version: "v3.2.1" }));
  write(at("userData", "netplay", "pplus", "NetplaySave", "save.bin"), "save");
  const completes = () => events.filter((e: any) => e.type === "DOWNLOAD_COMPLETE").length;
  await step("set-up: switched to a mod, its files in place", async () => {
    await manager.installDolphin(NETPLAY);
    await until(() => completes() >= 2);
    return manager.cachedDolphinVersion(NETPLAY) ?? null;
  });
  await step("set-up: the playback Dolphin", async () => {
    await manager.installDolphin(PLAYBACK);
    await until(() => completes() >= 1);
    return manager.cachedDolphinVersion(PLAYBACK) ?? null;
  });
  // A dolphinType that is neither (setup.ts passes the page's value on): getInstallation's other branch, the
  // default executable (the stand-in, its version cached), and the value in the events.
  process.env.PPO_DOLPHIN_PATH = at("bin", "Dolphin.exe");
  await step("set-up: a dolphinType that is neither", async () => {
    await manager.installDolphin("nonsense" as any);
    await until(() => completes() >= 1);
    return null;
  });
  await step("reset: a dolphinType that is neither", async () => {
    await manager.reinstallDolphin(5 as any, true);
    await until(() => completes() >= 1);
    return null;
  });
  delete process.env.PPO_DOLPHIN_PATH;
  delete process.env.PPO_DOLPHIN_USER_TEMPLATE;
  delete process.env.PPO_BUNDLED_DOLPHIN;
}

async function launching() {
  process.env.PPO_DOLPHIN_PATH = at("bin", "Dolphin.exe");
  process.env.PPO_DOLPHIN_USER_TEMPLATE = at("bin", "template");
  fresh();
  const running = () => manager.isNetplayRunning();
  const state = () => ({
    running: manager.isNetplayRunning(),
    busy: manager.isBusy(),
    message: manager.netplayOpenMessage(),
    otherGame: manager.runningOtherGame() ?? null,
  });

  await step("replays: files without a header", async () => ({
    play: await manager.decideReplayRelease([at("none.brep"), at("other.brep")], "auto"),
    render: await manager.decideRenderReleases([at("none.brep"), at("other.brep")], "auto"),
    current: await manager.decideRenderReleases([at("none.brep")], "current"),
  }));
  await step("search: no games", () => manager.prepareSearchGames([]));
  await step("search: games not set up", () =>
    manager.prepareSearchGames(["pplus", "cobalt-1.35", "nothing"], { pplus: { color: "#12abEF" } }),
  );
  await step("game switch: nothing open", () => manager.gameSwitchRequest());
  await step("release: what Play is on", async () => ({
    version: manager.pplusReleaseVersion(),
    launcher: manager.netplayLauncherDol(),
    card: manager.plainSdCardImage(),
  }));
  await step("plus family: its files missing", () =>
    manager.launchPlusFamilyDolphin({
      id: "cobalt-1.35",
      name: "Cobalt",
      discPath: at("disc.iso"),
      missing: true,
    } as any),
  );
  write(at("userData", "netplay", "User", "Launcher", "Project+ Netplay Launcher.dol"), "dol");
  standIn("--version", "0.1.0");
  await step("plus family: not a supported card", () =>
    manager.launchPlusFamilyDolphin({
      id: "cobalt-1.35",
      name: "Cobalt",
      discPath: at("disc.iso"),
      sdPath: at("their", "sd.raw"),
    } as any),
  );
  await step("project punch: no disc", () => manager.launchProjectPunch(at("punch.raw")));

  write(at("other", "Dolphin.exe"), "exe");
  write(at("other", "portable.txt"), "");
  write(at("other", "User", "Config", "Dolphin.ini"), "[Core]\nSaveReplays = False\n[Netplay]\nMusic = False\n");
  await step("import config: another Dolphin's settings", () =>
    manager.importConfig(NETPLAY, at("other", "Dolphin.exe")),
  );

  write(at("disc.iso"), "disc");
  standIn("--linger", at("bin", "go3"));
  await step("mods: an Other Games game offline", async () => {
    await manager.launchModsDolphin(
      { id: "m1", name: "Some Mod", discPath: at("disc.iso") } as any,
      null,
      async () => void calls.push("onClose"),
      { wiiNand: at("saves") },
    );
    return state();
  });
  await step("mods: refused while it runs", () =>
    manager.launchModsDolphin({ id: "m1", name: "Some Mod", discPath: at("disc.iso") } as any, null),
  );
  await step("main folder: refused while a Dolphin is open", () => manager.moveMainFolder(at("Z")));
  await step("game files: refused while a Dolphin is open", () => manager.moveGameFiles(at("Z")));
  await step("remove Project+: refused while a Dolphin is open", () => manager.removeProjectPlus());
  await step("game switch: open, no status", () => manager.gameSwitchRequest());
  await step("mods: it closes", async () => {
    write(at("bin", "go3"));
    await until(() => !running());
    await until(() => calls.includes("onClose"));
    return state();
  });

  await step("playback: no disc", () =>
    manager.launchPlaybackDolphin("p0", { mode: "normal", replay: at("r.brep"), commandId: "c0" } as any, {}),
  );
  // (With a disc, the playback Dolphin gets Project+'s files first, which is a download here: not a step.)
  await step("playback: nothing to close", async () => {
    await manager.closePlaybackDolphin("p0");
    return { open: manager.isPlaybackOpen("p0"), busy: manager.isBusy() };
  });

  write(at("userData", "netplay", "User", "Wii", "sd.raw"), "card");
  await step("remove Project+", async () => {
    await manager.removeProjectPlus();
    return manager.projectPlusRemoved();
  });
  delete process.env.PPO_DOLPHIN_PATH;
  delete process.env.PPO_DOLPHIN_USER_TEMPLATE;
}

/** The start's card migration on copies that need no FAT card read (those are one_card_migration.test.ts's). */
async function migration() {
  fresh();
  const netplay = at("userData", "netplay");
  const recomp = path.join(netplay, "emissary-recomp");
  manager.setEmissary(
    () =>
      ({
        userData: path.join(recomp, "UserData"),
        playbackUserData: path.join(recomp, "playback", "UserData"),
        makerUserData: path.join(recomp, "snapshot-maker", "UserData"),
      } as any),
  );
  const manifest = (source: unknown, extra: Record<string, unknown> = {}) =>
    JSON.stringify({ version: 1, source, plugin: { sdPath: "/a/PPOnline.rel", sha256: "ab" }, ...extra });
  // No manifest: not a finished copy; EmissaryRecomp's playback link to it goes with it.
  write(path.join(netplay, "pponline-sd-a", "sd.raw"), "copy a");
  fs.mkdirSync(path.join(recomp, "playback", "UserData"), { recursive: true });
  fs.linkSync(path.join(netplay, "pponline-sd-a", "sd.raw"), path.join(recomp, "playback", "UserData", "sd.raw"));
  // Its card is gone.
  write(path.join(netplay, "pponline-sd-b", "sd.raw"), "copy b");
  write(path.join(netplay, "pponline-sd-b", "manifest.json"), manifest({ path: at("gone", "sd.raw"), size: 1 }));
  // Its card changed since.
  write(at("theirs", "sd.raw"), "their card");
  write(path.join(netplay, "pponline-sd-c", "sd.raw"), "copy c");
  write(path.join(netplay, "pponline-sd-c", "manifest.json"), manifest({ path: at("theirs", "sd.raw"), size: 3 }));
  // A copy's folder that is a file: not one.
  write(path.join(netplay, "pponline-sd-d"), "a file");
  // P+'s copy without a manifest.
  write(path.join(netplay, "pponline-sd", "sd.raw"), "P+ copy");
  // A game that was the player's own copy, no copy of it: not whole.
  write(
    path.join(netplay, "games", "rex", "installed.json"),
    JSON.stringify({ id: "rex", complete: true, own: { sdPath: at("REX", "sd.raw") } }),
  );
  write(path.join(netplay, "games", "pm", "installed.json"), JSON.stringify({ id: "pm", complete: false, own: {} }));
  // EmissaryRecomp's link that is its card's last name.
  write(path.join(recomp, "UserData", "sd.raw"), "an old card");
  await step("card migration: old copies deleted", () => manager.startCardMigration());

  write(path.join(netplay, "pponline-sd", "manifest.json"), manifest({ path: 5, size: 4 }));
  await step("card migration: P+'s copy folder without its card", () => manager.startCardMigration());

  write(path.join(netplay, "User", "Wii", "sd.raw"), "card");
  write(path.join(netplay, "pponline-sd", "sd.raw"), "copy");
  write(path.join(netplay, "pponline-sd", "manifest.json"), manifest({ path: 5, size: 4 }));
  await step("card migration: P+'s manifest with a card path that is no text", () => manager.startCardMigration());

  write(path.join(netplay, "pponline-sd", "sd.raw"), "copy");
  fs.utimesSync(path.join(netplay, "User", "Wii", "sd.raw"), 1700000002, 1700000002);
  write(
    path.join(netplay, "pponline-sd", "manifest.json"),
    manifest({ path: path.join(netplay, "User", "Wii", "sd.raw"), size: 4, mtimeMs: 1 }),
  );
  await step("card migration: P+'s copy of a card changed since", () => manager.startCardMigration());

  write(path.join(netplay, "pponline-sd", "sd.raw"), "copy");
  write(
    path.join(netplay, "pponline-sd", "manifest.json"),
    manifest({ path: path.join(netplay, "User", "Wii", "sd.raw"), size: 4, mtimeMs: 1700000002000 }),
  );
  await step("card migration: P+'s copy of the card as it is, the card no FAT image", () =>
    manager.startCardMigration(),
  );

  write(path.join(netplay, "pponline-sd", "manifest.json"), manifest({ path: 5 }, { variant: "x" }));
  write(path.join(netplay, "pponline-sd", "sd.raw"), "copy");
  await step("card migration: P+'s copy of another variant", () => manager.startCardMigration());
}

/** The snapshot makers' look at what to make (nothing here makes one: no game is set up). */
async function snapshots() {
  fresh();
  const netplay = at("userData", "netplay");
  const m = manager as any;
  await step("snapshots: a request with nothing open", () => m._snapshotRequest());
  await step("snapshots: no last search", () => m._lastSearchKeys());
  write(
    path.join(netplay, "User", "Online", "search-games.json"),
    JSON.stringify({ games: [{ key: "a" }, { key: 5 }, {}, { key: "b" }, { name: "c" }] }),
  );
  await step("snapshots: the last search's keys", () => m._lastSearchKeys());
  write(path.join(netplay, "User", "Online", "search-games.json"), JSON.stringify({ games: [{ key: "a" }, null] }));
  await step("snapshots: a last search with a game that is null", () => m._lastSearchKeys());
  write(path.join(netplay, "User", "Online", "search-games.json"), JSON.stringify({ games: { key: "a" } }));
  await step("snapshots: a last search whose games are no list", () => m._lastSearchKeys());
  await step("snapshots: targets with nothing set up", () => m._snapshotTargets());
  process.env.PPO_DOLPHIN_PATH = path.join(netplay, "Dolphin.exe");
  const target = { engine: "dolphin", key: "pplus", name: "Project+", card: at("card.raw"), boot: at("boot.dol") };
  await step("snapshots: inputs without a Dolphin", () => m._snapshotInputs(target));
  write(path.join(netplay, "Dolphin.exe"), "exe");
  write(
    path.join(netplay, "dolphin.json"),
    JSON.stringify({ version: "1", executable: "Dolphin.exe", entries: ["Dolphin.exe"], files: 1, size: 3 }),
  );
  fs.utimesSync(path.join(netplay, "Dolphin.exe"), 1700000000, 1700000000);
  write(
    path.join(netplay, "User", "Config", "Dolphin.ini"),
    "[Core]\nCPUCore = 1\nGFXBackend = Vulkan\n[Online]\nMusic = False\nDelay = 4\n[Interface]\nX = 1\n",
  );
  write(path.join(netplay, "User", "Config", "GFX.ini"), "[Settings]\nMSAA = 4\n[Hacks]\nEFBToTextureEnable = False\n");
  const save = path.join(netplay, "User", "Wii", "title", "00010000", "52534245", "data");
  write(path.join(save, "autosv0.bin"), "a".repeat(0x300));
  write(path.join(save, "other.bin"), "other");
  fs.utimesSync(path.join(save, "other.bin"), 1700000001, 1700000001);
  await step("snapshots: inputs of a Dolphin target", () => m._snapshotInputs(target));
  delete process.env.PPO_DOLPHIN_PATH;
}

(async () => {
  await moves();
  await closing();
  await bundled();
  await launching();
  await migration();
  await snapshots();
  console.log(JSON.stringify({ steps }, null, 1));
  fs.rmSync(dir, { recursive: true, force: true });
  process.exit(0);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
