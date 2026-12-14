/* eslint-disable no-console, simple-import-sort/imports, import/first, no-await-in-loop, no-restricted-syntax, @typescript-eslint/no-explicit-any */
/**
 * The launch paths of the real DolphinManager (manager.ts) on a made-up installed Project+ v3.2.1, so that nothing is
 * downloaded: `<netplay>/User/Wii/sd.raw` a FAT card with a `/Project+` folder, the two launcher DOLs, the
 * `pplus/pplus.json` marker of v3.2.1 and `pplus/NetplaySave` with a Brawl save (banner and autosv0), the plugin a
 * file named by PPO_PLUGIN_PATH, and the crate's stand-in program as both Dolphins (Settings' paths, answering
 * `--version 0.1.0`). The stand-in writes its command line, its environment's BRAWL_ONLINE_* variables and its working
 * folder ("<own>": this process's) to `bin/run.json`; as a playback Dolphin it answers the comm file's requests in
 * the status file (stand_in/main.rs).
 *
 * Each step has, as manager.golden.ts: the answer or the error, the events in order, the log lines, the message
 * boxes, the stand-ins called, some settings, and every file under the scratch folder with its text (a FAT card as
 * its files' paths and texts).
 *
 * Made on Windows. Needs the stand-in built first:
 *
 *   cd launcher/src-tauri && cargo build -p ppo-dolphin --bin ppo-dolphin-stand-in
 *   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin/tests/golden/launch.golden.ts > src-tauri/crates/dolphin/tests/golden/launch.json
 */
import fs from "fs";
import Module from "module";
import path from "path";

Object.defineProperty(process, "type", { value: "browser" });

const STAND_IN =
  process.env.PPO_STAND_IN ?? "E:\\brawl-online-testing\\tauri-launcher\\target\\debug\\ppo-dolphin-stand-in.exe";
const SCRATCH = process.env.PPO_DOLPHIN_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\dolphin_d";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "launch-"));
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
        showMessageBox: async (...args: any[]) => {
          const options = args[args.length - 1];
          dialogs.push(options);
          return { response: answers.shift() ?? 0 };
        },
      },
    };
  }
  return originalLoad.call(this, request, ...rest);
};

// Nothing here reaches a server: a fetch is a bug of the script.
globalThis.fetch = (async (url: unknown) => {
  throw new Error(`the script fetched ${String(url)}`);
}) as any;

import { DolphinManager } from "@dolphin/manager";
import { replayMarks } from "@replays/highlights/replay_marks";
import { EmissaryRecomp } from "@dolphin/emissary/emissary";
import { SettingsManager } from "@settings/settings_manager";
import { encode } from "../../../../../src/tauri/codec";
import { FatImage } from "@brawl_assets/fat32";
import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image } from "@brawl_assets/testing/fat_image";

// --- what is told ------------------------------------------------------------------------------------------------
const escaped = JSON.stringify(dir).slice(1, -1);
const scrub = (s: string) =>
  s
    .split(escaped)
    .join("<tmp>")
    .split(dir)
    .join("<tmp>")
    .split(dir.replace(/\\/g, "/"))
    .join("<tmp>")
    .replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, "<uuid>")
    .replace(/\b\d+ ms\b/g, "N ms")
    .replace(/\b\d+\.\d s\b/g, "N s")
    .replace(/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z/g, "<time>")
    .replace(/\d{4}-\d{2}-\d{2}-\d{6}/g, "<date>")
    .replace(/playback-comms-[0-9a-f]{24}/g, "playback-comms-<id>")
    .replace(/render-[0-9a-z]+-(\d+)/g, "render-<t>-$1")
    // (instance.ts's random commandId, Math.random().toString(36).slice(2); the steps' own ids are shorter.)
    .replace(/(\\?"commandId\\?":\s*\\?")[0-9a-z]{8,}(\\?")/g, "$1<random>$2");
const told = (value: unknown): any => (value === undefined ? null : JSON.parse(scrub(JSON.stringify(value))));
// What reaches the page (an answer, an event) in the bridge's form, which keeps a key whose value is undefined
// (JSON.stringify drops it; Electron's clone keeps it). An answer of undefined itself is told as null, as before.
const forPage = (value: unknown): unknown => (value === undefined ? undefined : encode(value));

/** A FAT card's files, sorted by path, with their texts. */
async function cardFiles(file: string): Promise<unknown[] | null> {
  let image: FatImage;
  try {
    image = await FatImage.open(file);
  } catch {
    return null;
  }
  const out: unknown[] = [];
  const walk = async (d: string) => {
    const entries = (await image.readdir(d)).filter((e) => e.name !== "." && e.name !== "..");
    for (const e of entries.sort((a, b) => (a.name < b.name ? -1 : 1))) {
      const p = `${d === "/" ? "" : d}/${e.name}`;
      if (e.isDirectory) {
        out.push([`${p}/`]);
        await walk(p);
      } else {
        out.push([p, scrub((await image.readFile(p)).toString("utf8"))]);
      }
    }
  };
  try {
    await walk("/");
  } finally {
    await image.close();
  }
  return out;
}

async function listing(): Promise<unknown> {
  const out: unknown[] = [];
  const walk = async (d: string, rel: string) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
      const p = rel ? `${rel}/${e.name}` : e.name;
      if (p === "bin" || p === "userData/Settings" || p === "temp") {
        continue;
      }
      if (e.isSymbolicLink()) {
        // (A link or junction, as EmissaryRecomp's Brawl save is: not followed.)
        out.push([scrub(p), { link: true }]);
      } else if (e.isDirectory()) {
        if (p !== "userData") {
          out.push([`${p}/`]);
        }
        await walk(path.join(d, e.name), p);
      } else if (e.name.endsWith(".exe")) {
        out.push([scrub(p), "<binary>"]);
      } else {
        const card = e.name.endsWith(".raw") ? await cardFiles(path.join(d, e.name)) : null;
        out.push([scrub(p), card ? { card } : scrub(fs.readFileSync(path.join(d, e.name), "utf8"))]);
      }
    }
  };
  await walk(dir, "");
  return out;
}

const SETTING_KEYS = ["rootSlpPath", "isoPath", "enableMusic", "disableChat", "potatoMode", "enableNetplayReplays"];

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
    calls: told(calls.splice(0)),
    settings: told(Object.fromEntries(SETTING_KEYS.map((k) => [k, s[k] ?? null]))),
    tree: await listing(),
  });
}

function write(p: string, content: string | Buffer = "x") {
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, content);
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
/** Waits until `check` holds, a minute at most. */
async function until(check: () => boolean) {
  for (let i = 0; i < 2400 && !check(); i += 1) {
    await sleep(25);
  }
}

/** The stand-in's arguments for its next start. */
function standIn(...args: string[]) {
  write(at("bin", "stand-in.args"), ["--version", "0.1.0", "--out", at("bin", "run.json"), ...args].join("\n"));
}

/** How the stand-in was started last (and that file gone). */
async function ran(): Promise<unknown> {
  const file = at("bin", "run.json");
  await until(() => fs.existsSync(file));
  const run = JSON.parse(fs.readFileSync(file, "utf8"));
  fs.rmSync(file);
  return {
    argv: run.argv,
    env: run.env.filter(([name]: [string]) => name.startsWith("BRAWL_ONLINE")),
    cwd: run.cwd === process.cwd() ? "<own>" : run.cwd,
    cmdline: run.cmdline,
  };
}

/** Whether the playback comm file (`userData/temp/playback-comms-*.json`) has all these texts. */
const commHas = (...texts: string[]) => {
  const temp = at("userData", "temp");
  return (fs.existsSync(temp) ? fs.readdirSync(temp) : [])
    .filter((name) => /^playback-comms-[0-9a-f]+\.json$/.test(name))
    .some((name) => {
      const text = fs.readFileSync(path.join(temp, name), "utf8");
      return texts.every((t) => text.includes(t));
    });
};

/** A CLOSED event came, and a playback Dolphin's comm files are gone (its own close handler deletes them after). */
const closed = () => {
  const temp = at("userData", "temp");
  const left = fs.existsSync(temp) && fs.readdirSync(temp).some((name) => name.startsWith("playback-comms-"));
  return ofType("CLOSED").length > 0 && !left;
};

const ofType = (type: string) => events.filter((e: any) => e.type === type);

/** A FAT card with these files. */
async function makeCard(file: string, files: [string, string][]) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  await makeEmptyFat32Image(file);
  const vol = await Fat32Volume.open(file, { writable: true });
  for (const [sdPath, text] of files) {
    await vol.writeFile(sdPath, Buffer.from(text));
  }
  await vol.close();
}

/** A fresh scratch folder (but the stand-in), Settings and manager, with Project+ v3.2.1 installed. */
async function installed() {
  for (const name of fs.readdirSync(dir)) {
    if (name !== "bin") {
      fs.rmSync(path.join(dir, name), { recursive: true, force: true });
    }
  }
  store = {};
  app.isPackaged = false;
  settings = new SettingsManager();
  manager = new DolphinManager(settings);
  manager.events.subscribe((event: unknown) => events.push(event));
  await settings.updateSetting("netplayDolphinPath", at("bin", "Dolphin.exe"));
  await settings.updateSetting("playbackDolphinPath", at("bin", "Dolphin.exe"));
  const netplay = at("userData", "netplay");
  await makeCard(path.join(netplay, "User", "Wii", "sd.raw"), [["/Project+/pf/info.txt", "Project+ v3.2.1"]]);
  write(path.join(netplay, "User", "Launcher", "Project+ Netplay Launcher.dol"), "netplay dol");
  write(path.join(netplay, "User", "Launcher", "Project+ Offline Launcher.dol"), "offline dol");
  write(path.join(netplay, "pplus", "pplus.json"), JSON.stringify({ version: "v3.2.1" }));
  const save = path.join(netplay, "pplus", "NetplaySave", "title", "00010000", "52534245", "data");
  write(path.join(save, "banner.bin"), "b".repeat(0x72a0));
  write(path.join(save, "autosv0.bin"), "save");
  write(at("disc.iso"), "disc");
  logged.splice(0);
  events.splice(0);
}

const state = () => ({
  running: manager.isNetplayRunning(),
  busy: manager.isBusy(),
  message: manager.netplayOpenMessage(),
});

async function play() {
  await installed();
  const go = at("bin", "go-play");
  standIn("--linger", go);
  await step("play: no disc set", () => manager.launchNetplayDolphin({ bootGame: true }));
  await settings.updateSetting("isoPath", at("disc.iso"));
  await step("play: the game starts", async () => {
    const result = await manager.launchNetplayDolphin({ bootGame: true });
    return { result, run: await ran(), ...state() };
  });
  await step("play: again while it starts", () => manager.launchNetplayDolphin({ bootGame: true }));
  await step("play: it closes", async () => {
    write(go);
    await until(() => closed());
    fs.rmSync(go);
    return state();
  });

  // The settings Dolphin.ini and the online folder get, test mode's command line.
  await settings.updateSetting("launchGameOnPlay", true);
  await settings.updateSetting("enableMusic", false);
  await settings.updateSetting("disableChat", true);
  await settings.updateSetting("potatoMode", true);
  await settings.updateSetting("enableRankDisplay", true);
  await settings.updateSetting("redFlashLCancel", true);
  await settings.updateSetting("inputDelay", 5);
  await settings.updateSetting("quickChat", ["gg", "one more?"]);
  await settings.updateSetting("inputDisplay", { enabled: true, x: 12, y: 34, width: 200 });
  process.env.PPO_HARNESS_PORT = "20817";
  process.env.PPO_DOLPHIN_EXTRA_ARGS = JSON.stringify(["-C", "Dolphin.Core.Extra=1"]);
  await step("play: the Play button's setting, the settings and test mode", async () => {
    const result = await manager.launchNetplayDolphin();
    return { result, run: await ran(), ...state() };
  });
  await step("play: it closes again", async () => {
    write(go);
    await until(() => closed());
    fs.rmSync(go);
    return state();
  });
  delete process.env.PPO_HARNESS_PORT;
  delete process.env.PPO_DOLPHIN_EXTRA_ARGS;

  await settings.updateSetting("launchGameOnPlay", false);
  await step("play: Dolphin without the game", async () => {
    const result = await manager.launchNetplayDolphin();
    return { result, run: await ran(), ...state() };
  });
  await step("play: Dolphin without the game closes", async () => {
    write(go);
    await until(() => closed());
    fs.rmSync(go);
    return state();
  });

  // The launcher quits with the game open: its exit lines come before the quit's last line.
  await settings.updateSetting("launchGameOnPlay", true);
  standIn("--online", manager.netplayOnlineDir(), "--answer", "closing");
  await step("play: the game open when the launcher quits", async () => {
    const result = await manager.launchNetplayDolphin();
    return { result, run: await ran(), ...state() };
  });
  await step("play: the launcher quits", async () => {
    await manager.closeNetplayForQuit();
    await until(() => closed());
    return state();
  });
  await settings.updateSetting("launchGameOnPlay", false);

  write(at("userData", "netplay", "User", "Logs", "dolphin.log"), "the crashed run");
  standIn("--exit", "3221225477");
  await step("play: a crash with a Windows code past 2^31", async () => {
    const result = await manager.launchNetplayDolphin({ bootGame: true });
    await until(() => closed());
    await until(() => logged.some((l) => l.includes("Kept the crashed run's log")));
    return { result, run: await ran(), ...state() };
  });
}

async function playback() {
  await installed();
  await settings.updateSetting("isoPath", at("disc.iso"));
  // The marks as the replays module makes them (replay_marks.ts: its keys' order is what reaches the comm file).
  manager.replayMarks = async (replays: string[]) =>
    replays.flatMap((p, i) =>
      replayMarks(p, { highlights: [{ startFrame: 10 * i, endFrame: 10 * i + 5 }], clips: [] } as any, []),
    );
  const go = at("bin", "go-playback");
  standIn("--play", go);
  const statusOf = (id: string) => ofType("PLAYBACK_STATUS").some((e: any) => e.status?.commandId === id);
  await step("playback: a replay with a disc", async () => {
    await manager.launchPlaybackDolphin("p1", { mode: "normal", replay: at("r.brep"), commandId: "c1" } as any, {});
    const run = await ran();
    await until(() => statusOf("c1") && commHas('"c1"', '"marks"'));
    return { run, open: manager.isPlaybackOpen("p1"), busy: manager.isBusy() };
  });
  await step("playback: two replays in the same Dolphin", async () => {
    const queue = [
      { path: at("a.brep"), startFrame: 0, endFrame: 100 },
      { path: at("b.brep"), startFrame: 0, endFrame: 100 },
    ];
    await manager.launchPlaybackDolphin("p1", { mode: "queue", queue, commandId: "c2" } as any, {});
    await until(() => statusOf("c2") && commHas('"c2"', '"marks"'));
    return { open: manager.isPlaybackOpen("p1") };
  });
  await step("playback: an overlay of undefined, then of null", async () => {
    await manager.setPlaybackOverlay(undefined as any);
    await manager.setPlaybackOverlay(null);
    return { open: manager.isPlaybackOpen("p1") };
  });
  await step("playback: it closes", async () => {
    write(go);
    await until(() => closed());
    fs.rmSync(go);
    return { open: manager.isPlaybackOpen("p1"), busy: manager.isBusy() };
  });
  // A request without a commandId: play gives it a random one (scrubbed), which the stars use.
  await step("playback: a replay without a commandId", async () => {
    await manager.launchPlaybackDolphin("p1", { mode: "normal", replay: at("r.brep") } as any, {});
    const run = await ran();
    await until(() => ofType("PLAYBACK_STATUS").length > 0 && commHas('"commandId"', '"marks"'));
    return { run, open: manager.isPlaybackOpen("p1") };
  });
  await step("playback: it closes again", async () => {
    write(go);
    await until(() => closed());
    fs.rmSync(go);
    return { open: manager.isPlaybackOpen("p1"), busy: manager.isBusy() };
  });

  // (No stars from here: their write and play anyway's race for the comm file, in either order.)
  manager.replayMarks = null;
  standIn("--play", go, "--refuse", "Recorded on Project+ v3.0.");
  answers.push(0);
  await step("playback: played anyway", async () => {
    await manager.launchPlaybackDolphin("p1", { mode: "normal", replay: at("r.brep"), commandId: "c3" } as any, {});
    await ran();
    await until(() => statusOf("c3+anyway") && commHas('"c3+anyway"'));
    return { open: manager.isPlaybackOpen("p1") };
  });
  answers.push(1);
  await step("playback: not played anyway", async () => {
    await manager.launchPlaybackDolphin("p1", { mode: "normal", replay: at("r.brep"), commandId: "c4" } as any, {});
    await until(() => dialogs.length > 0 && statusOf("c4"));
    return { open: manager.isPlaybackOpen("p1") };
  });
  await step("playback: closed by the manager", async () => {
    manager.closePlaybackDolphin("p1");
    await until(() => closed());
    return { open: manager.isPlaybackOpen("p1"), busy: manager.isBusy() };
  });

  // A status file is taken as it was parsed: fields of other types, and a list.
  standIn("--play", go, "--status", '{"error":7,"commandId":"$id","needsPlayAnyway":"yes","index":"two","state":5}');
  answers.push(1);
  await step("playback: a status whose fields are of other types", async () => {
    const before = dialogs.length;
    await manager.launchPlaybackDolphin("p1", { mode: "normal", replay: at("r.brep"), commandId: "c5" } as any, {});
    await ran();
    await until(() => dialogs.length > before && statusOf("c5"));
    return { open: manager.isPlaybackOpen("p1") };
  });
  await step("playback: closed by the manager again", async () => {
    manager.closePlaybackDolphin("p1");
    await until(() => closed());
    return { open: manager.isPlaybackOpen("p1"), busy: manager.isBusy() };
  });
  standIn("--play", go, "--status", '["$id",{"commandId":"$id"}]');
  await step("playback: a status that is a list", async () => {
    await manager.launchPlaybackDolphin("p1", { mode: "normal", replay: at("r.brep"), commandId: "c6" } as any, {});
    await ran();
    await until(() => ofType("PLAYBACK_STATUS").some((e: any) => Array.isArray(e.status)));
    return { open: manager.isPlaybackOpen("p1") };
  });
  await step("playback: closed by the manager a third time", async () => {
    manager.closePlaybackDolphin("p1");
    await until(() => closed());
    return { open: manager.isPlaybackOpen("p1"), busy: manager.isBusy() };
  });
}

async function render() {
  await installed();
  await settings.updateSetting("isoPath", at("disc.iso"));
  const go = at("bin", "go-render");
  const job = (name: string) => ({
    name,
    music: false,
    playAnyway: false,
    resolution: 720,
    pieces: [{ release: null, items: [{ path: at("r.brep"), startFrame: 60, endFrame: 300 }] }],
  });
  const finished = () => manager.renders.jobs().every((j) => ["done", "error", "cancelled"].includes(j.state));
  standIn("--play", go, "--render", "ended");
  await step("render: a job to its end", async () => {
    const added = manager.renders.add([job("a clip")] as any);
    const run = await ran();
    await until(() => finished() && !manager.renders.busy && closed());
    return { added, run, jobs: manager.renders.jobs(), open: manager.isPlaybackOpen("render") };
  });
  standIn("--play", go, "--render", "error");
  await step("render: a job that fails", async () => {
    manager.renders.add([job("a failed clip")] as any);
    await ran();
    await until(() => finished() && !manager.renders.busy && closed());
    return { jobs: manager.renders.jobs(), open: manager.isPlaybackOpen("render") };
  });
  standIn("--play", go, "--render", "error", "--status", '{"commandId":"$id","state":"error","error":7}');
  await step("render: a job whose status has a number for its error", async () => {
    manager.renders.add([job("a clip with a number")] as any);
    await ran();
    await until(() => finished() && !manager.renders.busy && closed());
    return { jobs: manager.renders.jobs(), open: manager.isPlaybackOpen("render") };
  });
}

/** "Play Project+ with: EmissaryRecomp" when it can't play: Dolphin plays, and the answer or the log says why. */
async function emissaryFallbacks() {
  await installed();
  await settings.updateSetting("isoPath", at("disc.iso"));
  await settings.updateSetting("playProjectPlusWith", "emissary");
  const go = at("bin", "go-emissary");
  standIn("--linger", go);
  const closes = async (name: string) =>
    step(name, async () => {
      write(go);
      await until(() => closed());
      fs.rmSync(go);
      return state();
    });
  await step("emissary: not set up, Dolphin plays", async () => {
    const result = await manager.launchNetplayDolphin({ bootGame: true });
    return { result, run: await ran(), ...state() };
  });
  await closes("emissary: not set up, Dolphin closes");
  manager.setEmissary(
    () =>
      new EmissaryRecomp({
        root: at("userData", "netplay", "emissary-recomp"),
        platform: "aix" as any,
        isoPath: () => null,
        isoValid: () => false,
        dolphinTool: () => "",
      }),
  );
  await step("emissary: not made for this computer, Dolphin plays", async () => {
    const result = await manager.launchNetplayDolphin({ bootGame: true });
    return { result, run: await ran(), ...state() };
  });
  await closes("emissary: not made for this computer, Dolphin closes");
  standIn("--play", go);
  await step("emissary: a replay in Dolphin, not EmissaryRecomp", async () => {
    await manager.launchPlaybackDolphin("p2", { mode: "normal", replay: at("r.brep"), commandId: "e1" } as any, {});
    const run = await ran();
    await until(() => ofType("PLAYBACK_STATUS").length > 0);
    return { run, open: manager.isPlaybackOpen("p2") };
  });
  await closes("emissary: the replay's Dolphin closes");
}

/**
 * "Play Project+ with: EmissaryRecomp" with a ready install made up here: `emissary-recomp/current.json` names
 * `versions/<v>/Stand-in.exe` (the crate's stand-in, which reads `stand-in.args` next to it, hard-linked with its
 * program into `program/`), and `game.json` the Settings disc (its size and a fixed time) over `game/DATA`. The
 * latest release is asked of a fetch given here (told in `calls`), which answers with `latest`; its log is told
 * in `calls` too. The card has the codes the recomp is given (`/Project+/NETPLAY.GCT`, `gc.txt`, an info.xml of
 * the same release). Each Play makes a new EmissaryRecomp, as the app's does, so each asks for the latest release.
 */
async function emissaryPlays() {
  await installed();
  await settings.updateSetting("isoPath", at("disc.iso"));
  await settings.updateSetting("playProjectPlusWith", "emissary");
  await makeCard(at("userData", "netplay", "User", "Wii", "sd.raw"), [
    ["/Project+/pf/info.txt", "Project+ v3.2.1"],
    ["/Project+/NETPLAY.GCT", "the netplay codes"],
    ["/Project+/gc.txt", "RSBE01:\r\ncodeliststart = 80570000\r\n"],
    ["/Project+/info.xml", "<info>\n  <version> 3.2 </version>\n</info>\n"],
  ]);
  const root = at("userData", "netplay", "emissary-recomp");
  const discTime = new Date("2026-01-01T00:00:00.000Z");
  fs.utimesSync(at("disc.iso"), discTime, discTime);
  const record = (version: string) => ({
    v: 1,
    version,
    programBytes: 10,
    installedAt: "2026-01-02T00:00:00.000Z",
    features: { readOnlyCard: true, core: true, playback: true, discImages: false, plusFamily: true },
    program: "Stand-in.exe",
  });
  const out = at("bin", "run.json");
  const emissaryArgs = (version: string, ...args: string[]) =>
    write(path.join(root, "versions", version, "stand-in.args"), ["--out", out, ...args].join("\n"));
  const addVersion = (version: string) =>
    fs.copyFileSync(STAND_IN, path.join(root, "versions", version, "Stand-in.exe"));
  const go = at("bin", "go-emissary");
  emissaryArgs("v1.0.0", "--linger", go);
  addVersion("v1.0.0");
  write(path.join(root, "current.json"), JSON.stringify(record("v1.0.0")));
  write(
    path.join(root, "game.json"),
    JSON.stringify({
      v: 1,
      iso: at("disc.iso"),
      size: 4,
      mtimeMs: discTime.getTime(),
      bytes: 4,
      extractedAt: "2026-01-02T00:00:00.000Z",
    }),
  );
  write(path.join(root, "game", "DATA", "sys", "main.dol"), "the game");
  let latest = "v1.0.0";
  let gate: string | null = null;
  const github = "https://github.com/kalomaze/EmissaryRecomp/releases/download";
  manager.setEmissary(
    () =>
      new EmissaryRecomp({
        root,
        platform: "win32",
        arch: "x64",
        isoPath: () => at("disc.iso"),
        isoValid: () => true,
        dolphinTool: () => "",
        log: (message) => calls.push(`emissary: ${message}`),
        fetch: (async (url: string) => {
          calls.push(`fetch ${url}`);
          if (gate) {
            const g = gate;
            await until(() => fs.existsSync(g));
            fs.rmSync(g);
          }
          const name = `EmissaryRecomp-${latest}-Windows.zip`;
          const body = {
            tag_name: latest,
            assets: [{ name, size: 10, browser_download_url: `${github}/${latest}/${name}` }],
          };
          return new Response(JSON.stringify(body), { status: 200 });
        }) as any,
      }),
  );
  const closes = async (name: string) =>
    step(name, async () => {
      write(go);
      await until(() => closed());
      fs.rmSync(go);
      return state();
    });

  await step("emissary plays: the game starts", async () => {
    const result = await manager.launchNetplayDolphin({ bootGame: true });
    return { result, run: await ran(), ...state() };
  });
  await step("emissary plays: Play again while it runs", () => manager.launchNetplayDolphin({ bootGame: true }));
  await closes("emissary plays: it closes by itself");

  write(at("userData", "netplay", "User", "Logs", "dolphin.log"), "the crashed run's core log");
  emissaryArgs("v1.0.0", "--exit", "3221225477");
  await step("emissary plays: a crash with a Windows code past 2^31", async () => {
    const result = await manager.launchNetplayDolphin({ bootGame: true });
    const run = await ran();
    await until(() => closed() && logged.some((l) => l.includes("Kept the EmissaryRecomp run's core log")));
    return { result, run, ...state() };
  });
  // (No core log from here: its copy and the close's last line would race in the log.)
  fs.rmSync(at("userData", "netplay", "User", "Logs", "dolphin.log"));

  // A Brawlback match found while Play waits for the latest release: nothing is open yet, the game starts after.
  emissaryArgs("v1.0.0", "--linger", go);
  gate = at("bin", "gate-emissary");
  await step("emissary plays: closed for a Brawlback match while it starts", async () => {
    const playing = manager.launchNetplayDolphin({ bootGame: true });
    await until(() => calls.some((c) => c.startsWith("fetch")));
    await manager.closeNetplayForBrawlback();
    const closedFirst = state();
    write(gate!);
    const result = await playing;
    return { closedFirst, result, run: await ran(), ...state() };
  });
  gate = null;

  // A newer version downloaded while it ran (staged.json): closed for it only when its game is idle.
  emissaryArgs("v1.1.0", "--linger", go);
  addVersion("v1.1.0");
  write(path.join(root, "staged.json"), JSON.stringify(record("v1.1.0")));
  latest = "v1.1.0";
  const gameStatus = (state: string) =>
    write(
      path.join(manager.netplayOnlineDir(), "game-status.json"),
      JSON.stringify({ state, screen: "css", updatedAt: new Date().toISOString() }),
    );
  gameStatus("busy");
  await step("emissary plays: an update staged, its game busy: it stays", async () => ({
    closed: await manager.closeEmissaryForUpdate(),
    ...state(),
  }));
  gameStatus("idle");
  await step("emissary plays: an update staged, its game idle: it closes and the update is switched to", async () => {
    const closedForUpdate = await manager.closeEmissaryForUpdate();
    await until(() => closed() && calls.some((c) => c.includes("replaced v1.0.0")));
    return { closed: closedForUpdate, ...state() };
  });
  fs.rmSync(path.join(manager.netplayOnlineDir(), "game-status.json"));

  await step("emissary plays: the update plays", async () => {
    const result = await manager.launchNetplayDolphin({ bootGame: true });
    return { result, run: await ran(), ...state() };
  });
  await settings.updateSetting("launchGameOnPlay", true);
  await step("emissary plays: the launcher quits", async () => {
    await manager.closeNetplayForQuit();
    await until(() => closed());
    return state();
  });
  await settings.updateSetting("launchGameOnPlay", false);

  // Its program gone: Dolphin plays.
  fs.rmSync(path.join(root, "versions", "v1.1.0", "Stand-in.exe"));
  standIn("--linger", go);
  await step("emissary plays: its program gone, Dolphin plays", async () => {
    const result = await manager.launchNetplayDolphin({ bootGame: true });
    return { result, run: await ran(), ...state() };
  });
  await closes("emissary plays: that Dolphin closes");
}

/** The moves refused while a render waits to start and while Project+'s files come down. */
async function refusals() {
  await installed();
  await settings.updateSetting("isoPath", at("disc.iso"));
  const gate = at("bin", "gate");
  manager.setLaunchGate(async () => {
    calls.push("gate");
    await until(() => fs.existsSync(gate));
    fs.rmSync(gate);
    // app_updater.ts's LauncherUpdateRequiredError, as assertUpToDate throws it.
    throw Object.assign(new Error("Version 9.9.9 of the launcher is out. Update before starting Dolphin."), {
      name: "LauncherUpdateRequiredError",
    });
  });
  manager.renders.add([
    {
      name: "waiting",
      music: true,
      playAnyway: false,
      resolution: 480,
      pieces: [{ release: null, items: [{ path: at("r.brep"), startFrame: 0, endFrame: 60 }] }],
    },
  ] as any);
  await step("main folder: refused while a render waits to start", async () => {
    await until(() => calls.includes("gate"));
    return manager.moveMainFolder(at("Z"));
  });
  await step("render: its start refused by the launch gate", async () => {
    write(gate);
    await until(() => manager.renders.jobs().every((j) => j.state === "error") && !manager.renders.busy);
    return { jobs: manager.renders.jobs(), open: manager.isPlaybackOpen("render") };
  });
  await step("play: refused by the launch gate", async () => {
    write(gate);
    return manager.launchNetplayDolphin({ bootGame: true });
  });

  // Project+'s files without the card: Play gets them from the test mode's release, whose download the stand-in
  // server holds until `go` is there and then refuses (HTTP 404).
  await installed();
  await settings.updateSetting("isoPath", at("disc.iso"));
  fs.rmSync(at("userData", "netplay", "User", "Wii", "sd.raw"));
  const url = "http://127.0.0.1:20818/pplus.zip";
  process.env.PPO_PPLUS_RELEASE = JSON.stringify({ version: "v3.2.1", url, size: 4, sha256: "0".repeat(64) });
  const go = at("bin", "go-download");
  globalThis.fetch = (async (asked: unknown) => {
    calls.push(`fetch ${String(asked)}`);
    await until(() => fs.existsSync(go));
    return new Response(null, { status: 404, statusText: "Not Found" });
  }) as any;
  const playing = manager.launchNetplayDolphin({ bootGame: true }).then(
    (result) => ({ result }),
    (err) => ({ error: { name: err?.name ?? null, message: scrub(String(err?.message ?? err)) } }),
  );
  await step("main folder: refused while Project+'s files come down", async () => {
    await until(() => calls.some((c) => c.startsWith("fetch")));
    return manager.moveMainFolder(at("Z"));
  });
  await step("game files: refused while Project+'s files come down", () => manager.moveGameFiles(at("Z")));
  await step("play: Project+'s download refused", async () => {
    write(go);
    const outcome = await playing;
    fs.rmSync(go);
    return outcome;
  });
  delete process.env.PPO_PPLUS_RELEASE;
  globalThis.fetch = (async (asked: unknown) => {
    throw new Error(`the script fetched ${String(asked)}`);
  }) as any;
}

/** A packaged launcher's bundled Dolphin whose executable has gone: Play installs it again, then starts it. */
async function repair() {
  await installed();
  await settings.updateSetting("netplayDolphinPath", null);
  await settings.updateSetting("playbackDolphinPath", null);
  await settings.updateSetting("isoPath", at("disc.iso"));
  app.isPackaged = true;
  const size = fs.statSync(STAND_IN).size;
  write(
    at("bin", "bundle", "dolphin.json"),
    JSON.stringify({ version: "0.1.0", executable: "Dolphin.exe", entries: ["Dolphin.exe"], files: 1, size }),
  );
  fs.copyFileSync(STAND_IN, at("bin", "bundle", "Dolphin.exe"));
  process.env.PPO_BUNDLED_DOLPHIN = at("bin", "bundle");
  const go = at("bin", "go-repair");
  // (The installed copy reads its arguments next to itself.)
  write(
    at("userData", "netplay", "stand-in.args"),
    ["--version", "0.1.0", "--out", at("bin", "run.json"), "--linger", go].join("\n"),
  );
  await step("bundled: installed at start", () => manager.bundledDolphinReady());
  fs.rmSync(at("userData", "netplay", "Dolphin.exe"));
  await step("play: the bundled Dolphin's executable gone, installed again", async () => {
    const result = await manager.launchNetplayDolphin({ bootGame: true });
    return { result, run: await ran(), ...state() };
  });
  await step("play: the repaired Dolphin closes", async () => {
    write(go);
    await until(() => closed());
    fs.rmSync(go);
    return state();
  });
  delete process.env.PPO_BUNDLED_DOLPHIN;
  app.isPackaged = false;
}

/**
 * A card whose NETPLAY.GCT is no release's (a player's own codes): refused when its info.xml names an older version
 * than v3.2.1's "3.2" (wrongPPlusBuild), played when it names the same. (A card of another release by its GCT's
 * sha256 needs that release's real file, which the script does not have.)
 */
async function otherBuild() {
  const card = at("userData", "netplay", "User", "Wii", "sd.raw");
  const go = at("bin", "go-other");
  for (const [name, version] of [
    ["an older Project+", "3.0"],
    ["the same Project+ with the player's own codes", "3.2"],
  ]) {
    await installed();
    await settings.updateSetting("isoPath", at("disc.iso"));
    await makeCard(card, [
      ["/Project+/pf/info.txt", "Project+ v3.2.1"],
      ["/Project+/NETPLAY.GCT", "a player's own codes"],
      ["/Project+/info.xml", `<info>\n  <version> ${version} </version>\n</info>\n`],
    ]);
    standIn("--linger", go);
    await step(`play: a card of ${name}`, async () => {
      const result = await manager.launchNetplayDolphin({ bootGame: true });
      return result.status === "started" ? { result, run: await ran(), ...state() } : { result, ...state() };
    });
    if (manager.isNetplayRunning()) {
      await step(`play: a card of ${name} closes`, async () => {
        write(go);
        await until(() => closed());
        fs.rmSync(go);
        return state();
      });
    }
  }
}

(async () => {
  process.env.PPO_PLUGIN_PATH = at("bin", "PPOnline.rel");
  process.env.PPO_DOLPHIN_USER_TEMPLATE = at("bin", "template");
  fs.mkdirSync(at("bin"), { recursive: true });
  fs.copyFileSync(STAND_IN, at("bin", "Dolphin.exe"));
  write(at("bin", "PPOnline.rel"), "the plugin");
  write(at("bin", "template", "Config", "Dolphin.ini"), "[General]\n");
  await play();
  await playback();
  await render();
  await emissaryFallbacks();
  await emissaryPlays();
  await refusals();
  await repair();
  await otherBuild();
  console.log(JSON.stringify({ steps }, null, 1));
  fs.rmSync(dir, { recursive: true, force: true });
  process.exit(0);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
