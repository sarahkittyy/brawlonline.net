/* eslint-disable */
/**
 * The real SettingsManager (src/settings/settings_manager.ts) on a real Settings file, with the real
 * electron-settings and lodash, for the Rust port's test `settings_manager_golden`: per scenario, the
 * Settings file as the launcher finds it, what the constructor makes of it (or throws), then changes
 * one after the other, and after each: what the windows were told, every `settingChange` event, how
 * the save ended, the file's text, and `get()`.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/settings/tests/golden/settings_manager.golden.ts | gzip -9 -n > src-tauri/crates/settings/tests/golden/settings_manager.json.gz
 *
 * The scratch folder is written as `<root>`, a temporary file's number as `<tmp>`. Made on Windows:
 * the paths in it are Windows'.
 */
import fs from "fs";
import os from "os";
import path from "path";

import { enc, fake, random, standInForElectron } from "./support";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-settings-golden-"));
fake.paths.home = path.join(root, "home");
fake.paths.documents = path.join(root, "home", "Documents");
fs.mkdirSync(path.join(root, "iso"), { recursive: true });
fs.writeFileSync(path.join(root, "iso", "Brawl.iso"), "disc");
const iso = path.join(root, "iso", "Brawl.iso");
const isoGone = path.join(root, "iso", "Gone.iso");

const req = standInForElectron();
const { SettingsManager } = req("./settings_manager");
const { DolphinLaunchType } = req("@dolphin/types");

type Step =
  | { call: "updateSetting"; key: string; value: unknown }
  | { call: "updateSettings"; updates: { key: string; value: unknown }[] }
  | { call: "restart" }
  | { call: "writeFile"; text: string }
  | { call: "deleteFile" }
  | { call: "readOnly"; on: boolean };
type Scenario = { name: string; file: string | null; steps: Step[] };

const set = (key: string, value: unknown): Step => ({ call: "updateSetting", key, value });
const batch = (...updates: [string, unknown][]): Step => ({
  call: "updateSettings",
  updates: updates.map(([key, value]) => ({ key, value })),
});
const j = (value: unknown) => JSON.stringify(value, null, 2);

const now = new Date(1765630800123);
const accounts = {
  activeId: "u1",
  list: [{ id: "u1", email: "a@example.invalid", displayName: "A", displayPicture: "", lastActive: now }],
};

const scenarios: Scenario[] = [
  {
    name: "a new install",
    file: null,
    steps: [
      set("potatoMode", true),
      set("potatoMode", true),
      set("isoPath", iso),
      batch(["enableMusic", false], ["inputDelay", 3], ["lastRunVersion", "0.2.48"]),
      set("accounts", accounts),
      { call: "restart" },
      set("accounts", { activeId: null, list: [] }),
    ],
  },
  {
    name: "a profile from before Match Offline was its own setting: 2 frames become Match Offline",
    file: j({ settings: { inputDelay: 2, enableMusic: false }, lastRunVersion: "0.2.40" }),
    steps: [set("inputDelay", 2), { call: "restart" }, set("inputDelay", -4)],
  },
  {
    name: "2 frames picked after the split stay 2 frames",
    file: j({ settings: { matchOfflineSplit: true, inputDelay: 2 } }),
    steps: [set("inputDelay", 2), set("inputDelay", 0)],
  },
  { name: "3 frames stay at the split", file: j({ settings: { inputDelay: 3 } }), steps: [set("potatoMode", true)] },
  { name: "a text delay stays at the split", file: j({ settings: { inputDelay: "2" } }), steps: [set("inputDelay", 2)] },
  { name: "the split with no settings object", file: j({ lastRunVersion: "0.2.40" }), steps: [set("themeColor", "#ff0000")] },
  { name: "matchOfflineSplit stored as another truth", file: '{"settings":{"matchOfflineSplit":1,"inputDelay":2}}', steps: [set("enableMusic", false)] },
  { name: "matchOfflineSplit stored false", file: '{"settings":{"matchOfflineSplit":false,"inputDelay":2,"z":1}}', steps: [] },
  {
    name: "a disc that is gone is not restored, and stays in the file until the setting changes",
    file: j({ settings: { matchOfflineSplit: true, isoPath: isoGone, potatoMode: true } }),
    steps: [set("potatoMode", false), set("isoPath", null), set("isoPath", iso), { call: "restart" }],
  },
  { name: "a disc that is there is restored", file: j({ settings: { matchOfflineSplit: true, isoPath: iso } }), steps: [set("isoPath", iso)] },
  { name: "a disc path that is no text", file: '{"settings":{"matchOfflineSplit":true,"isoPath":5}}', steps: [set("isoPath", null)] },
  { name: "a disc path that is a folder", file: j({ settings: { matchOfflineSplit: true, isoPath: path.join(root, "iso") } }), steps: [] },
  {
    name: "a file written another way, with settings this version does not know",
    file: '{"future":{"b":[1,2,{"c":null}],"a":1.50},\r\n\t"settings":{"unknownSwitch":true,"matchOfflineSplit":true,"quickChat":["hi","there"],"zzz":{"y":1}},"10":"ten","2":"two"}\n',
    steps: [
      set("potatoMode", true),
      set("quickChat", ["a", "b", "c"]),
      set("future", { b: [], added: true }),
      set("unknownSwitch", false),
      set("5", "five"),
      { call: "restart" },
    ],
  },
  {
    name: "values only a running launcher has: undefined, a Date, NaN",
    file: j({ settings: { matchOfflineSplit: true, themeColor: "#112233" }, pendingUpdateVersion: "0.2.49" }),
    steps: [
      set("pendingUpdateVersion", undefined),
      set("pendingUpdateVersion", undefined),
      set("themeColor", undefined),
      set("lastOnlineInputDelay", NaN),
      set("lastOnlineInputDelay", NaN),
      set("brawlbackDelay", -0),
      set("brawlbackDelay", 0),
      set("accounts", accounts),
      batch(["modsController", undefined], ["changelogSeenAt", new Date(0)], ["notificationVolume", Infinity]),
      set("manualClips", [{ path: "a.brep", at: undefined, start: 5 }, undefined, null]),
      { call: "restart" },
    ],
  },
  {
    name: "lists and objects always count as a change; a shorter list keeps the defaults' tail in get()",
    file: j({ settings: { matchOfflineSplit: true } }),
    steps: [
      set("extraSlpPaths", []),
      set("extraSlpPaths", []),
      set("quickChat", ["only one"]),
      set("inputDisplay", { enabled: true }),
      set("inputDisplay", { enabled: true, x: 1, y: 2, width: 300, extra: "kept" }),
      set("clipHotkeys", [{ buttons: 16, since: 1765630800000 }]),
      set("modRoomGames", { abcdef01: "pplus", "12345678": "cobalt-1.35", "007": "x", "9": "nine" }),
      set("modBuilds", [{ hash: "abc", parts: { sdCard: null, codes: undefined } }]),
      { call: "restart" },
    ],
  },
  {
    name: "one message for a batch, with the same key twice",
    file: j({ settings: { matchOfflineSplit: true } }),
    steps: [
      batch(["potatoMode", true], ["potatoMode", false], ["potatoMode", true], ["enableMusic", true]),
      batch(),
      batch(["discordButtons", true], ["netplayNetwork", "10.1.2.3/24"], ["interfaceZoom", 110], ["clipsFolder", "D:\\Clips"]),
    ],
  },
  {
    name: "keys that are no setting's name",
    file: j({ settings: { matchOfflineSplit: true }, "a.b": "one key" }),
    steps: [
      set("futureSetting", { on: true }),
      set("a.b", "the key that is there"),
      set("c.d", "a path"),
      set("list[1].x", true),
      set("settings.potatoMode", true),
      set("", "empty"),
      set("caf\u00e9", "\ud83d\ude00"),
      { call: "restart" },
    ],
  },
  {
    name: "the settings object replaced whole",
    file: j({ settings: { matchOfflineSplit: true, potatoMode: true } }),
    steps: [set("settings", { enableMusic: false }), set("potatoMode", true), { call: "restart" }],
  },
  { name: "an empty object", file: "{}", steps: [set("potatoMode", true)] },
  { name: "the file holds null", file: "null", steps: [set("potatoMode", true), { call: "restart" }] },
  { name: "the file holds a number", file: " 5\n", steps: [set("potatoMode", true), { call: "restart" }] },
  { name: "the file holds a text", file: '"abc"', steps: [set("potatoMode", true), { call: "restart" }] },
  { name: "the file holds false", file: "false", steps: [set("potatoMode", true)] },
  { name: "the file holds a list", file: "[1,[2]]", steps: [set("potatoMode", true), set("1", "one"), { call: "restart" }] },
  { name: "the file holds an empty list", file: "[]", steps: [set("potatoMode", true)] },
  { name: "settings is a number", file: '{"settings":5,"a":1}', steps: [set("potatoMode", true), { call: "restart" }] },
  { name: "settings is a text", file: '{"settings":"abc","a":1}', steps: [set("potatoMode", true), { call: "restart" }] },
  { name: "settings is null", file: '{"a":1,"settings":null}', steps: [set("potatoMode", true), { call: "restart" }] },
  { name: "settings is a list", file: '{"settings":[7,8],"a":1}', steps: [set("potatoMode", true), set("themeColor", "#000000"), { call: "restart" }] },
  { name: "settings is true", file: '{"settings":true}', steps: [set("potatoMode", true)] },
  {
    name: "stored values of other types",
    file: j({
      settings: {
        matchOfflineSplit: true,
        isoPath: "",
        rootSlpPath: null,
        enableMusic: "yes",
        inputDelay: "3",
        lastOnlineInputDelay: "4",
        offlineInputDelay: null,
        quickChat: { 0: "zero", 3: "three" },
        inputDisplay: [1, 2],
        clipOnLrz: 0,
        clipHotkeys: "x",
        clipsFolder: 7,
        playbackDolphinPath: "",
        extraSlpPaths: null,
      },
      accounts: [],
    }),
    steps: [set("enableMusic", "yes"), set("enableMusic", true), set("inputDelay", 3)],
  },
  {
    name: "the getters' own rules",
    file: j({
      settings: {
        matchOfflineSplit: true,
        inputDelay: -4,
        lastOnlineInputDelay: 3,
        offlineInputDelay: true,
        quickChat: ["hi", "x".repeat(150)],
        inputDisplay: { enabled: true, x: 950, y: 990, width: 5000 },
        clipOnLrz: true,
        clipHotkeys: [
          { buttons: 112, since: 0 },
          { buttons: 16, since: 1765630800000 },
        ],
        clipsFolder: null,
        rootSlpPath: "D:\\Replays\\..\\Replays",
        netplayDolphinPath: "D:\\Dolphin\\Dolphin.exe",
      },
    }),
    steps: [set("playbackDolphinPath", "D:\\Playback\\Dolphin.exe"), set("clipsFolder", "D:\\Clips"), set("clipOnLrz", false), set("inputDelay", 9), set("offlineInputDelay", false)],
  },
  { name: "a file that is not JSON", file: '{"settings": {"potatoMode": tru', steps: [] },
  { name: "an empty file", file: "", steps: [] },
  { name: "a file with a byte order mark", file: "\ufeff{}", steps: [] },
  { name: "a file of zero bytes' worth of nothing but spaces", file: "  \n", steps: [] },
  {
    name: "the file is damaged while the launcher runs: the change counts, its save fails, the file is left",
    file: j({ settings: { matchOfflineSplit: true } }),
    steps: [
      { call: "writeFile", text: '{"settings":' },
      set("potatoMode", true),
      batch(["enableMusic", false], ["themeColor", "#000000"]),
      { call: "writeFile", text: "{}" },
      set("disableChat", true),
      { call: "restart" },
    ],
  },
  {
    name: "the file is deleted while the launcher runs: it is made again with the next change alone",
    file: j({ settings: { matchOfflineSplit: true, potatoMode: true }, lastRunVersion: "0.2.48" }),
    steps: [{ call: "deleteFile" }, set("enableMusic", false), { call: "restart" }],
  },
  {
    name: "a read-only Settings file",
    file: j({ settings: { matchOfflineSplit: true } }),
    steps: [{ call: "readOnly", on: true }, set("potatoMode", true), batch(["enableMusic", false], ["disableChat", true]), { call: "readOnly", on: false }, set("themeColor", null), set("themeColor", "#abcdef")],
  },
  {
    name: "a read-only Settings file at the start, before the split",
    file: j({ settings: { inputDelay: 2 } }),
    steps: [],
  },
];
const readOnlyAtStart = new Set(["a read-only Settings file at the start, before the split"]);

// Changes picked with a seed, over files picked with a seed.
const rng = random(20261214);
const pool: Record<string, unknown[]> = {
  isoPath: [null, iso, isoGone],
  rootSlpPath: ["D:\\Replays", path.join(root, "home", "Documents", "Brawl Online")],
  extraSlpPaths: [[], ["D:\\More"], ["D:\\More", "E:\\Even more"]],
  playProjectPlusWith: ["dolphin", "emissary"],
  onlineGame: ["pplus", "vbrawl-v4", "cobalt-1.35"],
  brawlbackDelay: [null, 0, 4, 10],
  brawlbackBuffer: [null, 1, 7],
  brawlbackMaxPing: [150, 90, 200.5],
  inputDelay: [0, -1, -2, -3, -4, 1, 2, 8],
  lastOnlineInputDelay: [null, 0, 2, 5],
  quickChat: [["a"], Array.from({ length: 16 }, (_, i) => `m${i}`), []],
  netplayNetwork: ["", "10.147.17.5/24"],
  inputDisplay: [{ enabled: true, x: 20, y: 760, width: 220 }, { enabled: false, x: 500, y: 100, width: 100 }],
  clipHotkeys: [[], [{ buttons: 16, since: 5 }]],
  clipsFolder: [null, "D:\\Clips"],
  clipResolution: [480, 720, 1080, 1440],
  favoriteHighlights: [[], ["D:\\r\\a.brep|combo|120"]],
  manualClips: [[], [{ id: "c1", path: "D:\\r\\a.brep", startFrame: 100, endFrame: 400 }]],
  netplayDolphinPath: [null, "D:\\Dolphin\\Dolphin.exe"],
  playbackDolphinPath: [null, "D:\\Playback\\Dolphin.exe"],
  gameFilesFolder: [null, "E:\\Games\\netplay"],
  mainFolder: [null, "E:\\Brawl Online"],
  notificationVolume: [0, 15, 100],
  interfaceZoom: [80, 100, 125],
  themeColor: [null, "#ff8800"],
  accounts: [{ activeId: null, list: [] }, accounts],
  modBuilds: [undefined, [], [{ hash: "abc" }]],
  modsController: [undefined, "gc", "wiimote"],
  modRoomGames: [{}, { abc: "pplus" }, { "123": "a", abc: "b", "45": "c" }],
  modsHashVersion: ["2", "3"],
  previousVersion: [undefined, "0.2.47"],
  pendingUpdateVersion: [undefined, "0.2.49"],
  lastRunVersion: ["0.2.48", "0.2.49"],
  changelogPending: [true, false, undefined],
  changelogSeenAt: ["2026-12-01T10:00:00.000Z", undefined],
  rendererStorageMoved: [true],
  futureSetting: [1, "x", null, { a: [1] }],
};
const booleans = [
  "enableNetplayReplays",
  "useMonthlySubfolders",
  "launchGameOnPlay",
  "emissaryAutoUpdate",
  "brawlbackCrossplay",
  "hideBrawlbackOnHome",
  "howToPlayAsked",
  "offlineInputDelay",
  "matchOfflineSplit",
  "enableMusic",
  "disableChat",
  "potatoMode",
  "disableScreenShake",
  "redFlashLCancel",
  "enableStreamGames",
  "closeDolphinAfterSpectating",
  "clipOnLrz",
  "disableHighlightDetection",
  "autoUpdateLauncher",
  "hardwareAcceleration",
  "enableRankDisplay",
  "notificationSounds",
  "discordActivity",
  "discordShowPlayers",
  "discordButtons",
];
for (const key of booleans) {
  pool[key] = [true, false];
}
const keys = Object.keys(pool);
const anyUpdate = (): [string, unknown] => {
  const key = rng.pick(keys);
  return [key, rng.pick(pool[key])];
};
for (let i = 0; i < 40; i++) {
  const stored: Record<string, unknown> = {};
  const settings: Record<string, unknown> = {};
  const count = rng.int(8);
  for (let k = 0; k < count; k++) {
    const [key, value] = anyUpdate();
    if (value !== undefined) {
      (booleans.includes(key) || key in pool === false || !["accounts", "modBuilds", "modsController", "modRoomGames", "modsHashVersion", "previousVersion", "pendingUpdateVersion", "lastRunVersion", "changelogPending", "changelogSeenAt", "rendererStorageMoved", "futureSetting"].includes(key) ? settings : stored)[key] = value;
    }
  }
  if (rng.next() < 0.8) {
    stored.settings = settings;
  }
  const steps: Step[] = [];
  const length = 3 + rng.int(6);
  for (let s = 0; s < length; s++) {
    const kind = rng.next();
    if (kind < 0.65) {
      steps.push(set(...anyUpdate()));
    } else if (kind < 0.9) {
      steps.push(batch(...Array.from({ length: 1 + rng.int(4) }, anyUpdate)));
    } else {
      steps.push({ call: "restart" });
    }
  }
  scenarios.push({ name: `changes from seed, ${i}`, file: i % 7 === 6 ? null : j(stored), steps });
}

// ---- running them ----

const once = JSON.stringify(root).slice(1, -1);
const clean = (text: string) =>
  text
    .split(once)
    .join("<root>")
    .split(root)
    .join("<root>")
    .replace(/Settings\.\d+/g, "Settings.<tmp>");
const deep = (value: unknown): unknown => {
  if (typeof value === "string") {
    return clean(value);
  }
  if (Array.isArray(value)) {
    return value.map(deep);
  }
  if (value && typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const key of Object.keys(value)) {
      Object.defineProperty(out, clean(key), { value: deep((value as any)[key]), enumerable: true, writable: true, configurable: true });
    }
    return out;
  }
  return value;
};
const errorText = (err: unknown) => `${(err as Error).name}: ${(err as Error).message}`;

async function run(scenario: Scenario, index: number) {
  const dir = path.join(root, `profile-${index}`);
  fake.paths.userData = dir;
  const file = path.join(dir, "Settings");
  if (scenario.file !== null) {
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(file, scenario.file);
    if (readOnlyAtStart.has(scenario.name)) {
      fs.chmodSync(file, 0o444);
    }
  }
  const read = () => (fs.existsSync(file) ? fs.readFileSync(file, "utf-8") : null);
  let events: unknown[] = [];
  let manager: any;
  const getters = () => ({
    rootSlpPath: manager.getRootSlpPath(),
    enableNetplayReplays: manager.getEnableNetplayReplays(),
    enableMonthlySubfolders: manager.getEnableMonthlySubfolders(),
    inputDelay: manager.getInputDelay(),
    gameInputDelay: [manager.getGameInputDelay(), manager.getGameInputDelay(true)],
    offlineDelayFrames: [manager.getOfflineDelayFrames(), manager.getOfflineDelayFrames(true)],
    enableMusic: manager.getEnableMusic(),
    quickChat: manager.getQuickChat(),
    disableChat: manager.getDisableChat(),
    inputDisplay: manager.getInputDisplay(),
    clipHotkeyButtons: manager.getClipHotkeyButtons(),
    potatoMode: manager.getPotatoMode(),
    disableScreenShake: manager.getDisableScreenShake(),
    redFlashLCancel: manager.getRedFlashLCancel(),
    enableStreamGames: manager.getEnableStreamGames(),
    netplayNetwork: manager.getNetplayNetwork(),
    closeDolphinAfterSpectating: manager.getCloseDolphinAfterSpectating(),
    clipsFolder: manager.getClipsFolder(),
    dolphinPath: [manager.getDolphinPath(DolphinLaunchType.NETPLAY), manager.getDolphinPath(DolphinLaunchType.PLAYBACK)],
  });
  const tryGetters = () => {
    try {
      return enc(getters());
    } catch (err) {
      return { threw: errorText(err) };
    }
  };
  const start = () => {
    try {
      manager = new SettingsManager();
    } catch (err) {
      manager = undefined;
      return { error: errorText(err), file: read() };
    }
    manager.on("settingChange", (event: unknown) => events.push(enc(event)));
    return { freshInstall: manager.freshInstall, file: read(), get: enc(manager.get()), getters: tryGetters() };
  };
  const out: any = { name: scenario.name, file: scenario.file, readOnly: readOnlyAtStart.has(scenario.name), start: start(), steps: [] };
  for (const step of scenario.steps) {
    if (!manager) {
      throw new Error(`${scenario.name}: steps after a failed start`);
    }
    fake.sent.length = 0;
    events = [];
    const record: any = { step: enc(step) };
    switch (step.call) {
      case "restart":
        record.start = start();
        break;
      case "writeFile":
        fs.writeFileSync(file, step.text);
        break;
      case "deleteFile":
        fs.unlinkSync(file);
        break;
      case "readOnly":
        fs.chmodSync(file, step.on ? 0o444 : 0o666);
        break;
      default: {
        const promise = step.call === "updateSetting" ? manager.updateSetting(step.key, step.value) : manager.updateSettings(step.updates);
        // What counts before anything is awaited.
        record.told = fake.sent.map((sent) => ({ channel: sent.channel, payload: enc(sent.payload) }));
        record.events = events;
        record.get = enc(manager.get());
        try {
          await promise;
          record.result = "ok";
        } catch (err) {
          record.result = errorText(err);
        }
        if (fake.sent.length !== record.told.length || manager.isSaving()) {
          throw new Error(`${scenario.name}: something came after the change returned`);
        }
        record.file = read();
        record.getters = tryGetters();
      }
    }
    out.steps.push(record);
  }
  if (fs.existsSync(file)) {
    fs.chmodSync(file, 0o666);
  }
  out.left = fs.existsSync(dir) ? fs.readdirSync(dir).sort() : null;
  return deep(out);
}

(async () => {
  const done: unknown[] = [];
  for (let i = 0; i < scenarios.length; i++) {
    done.push(await run(scenarios[i], i));
  }
  fs.rmSync(root, { recursive: true, force: true });
  console.log(`{"platform":${JSON.stringify(process.platform)},"scenarios":[\n${done.map((s) => JSON.stringify(s)).join(",\n")}\n]}`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
