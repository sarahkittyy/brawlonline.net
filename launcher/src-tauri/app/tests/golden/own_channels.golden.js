/* eslint-disable */
/**
 * The app's own channels given payloads of every odd shape (tools/golden/payload_cases.ts), in Electron 34 as the
 * launcher runs them, for src/shell.rs's golden test:
 *
 * - showOpenDialog and openInNewBrowserWindow: main/setup.ts itself (`setupMainIpc`, its other managers stood in
 *   for), with Electron's real `dialog` whose binding is replaced by a recorder (no dialog opens: the settings
 *   Electron's dialog.ts hands the native side are recorded, and the answer is a cancelled dialog), and the real
 *   BrowserWindowManager (main/browser_window_manager.ts) with `BrowserWindow` replaced by a recorder (no window
 *   opens: its options and the address loaded are recorded). A manager of its own for each step. The answer as the
 *   bridge sends it, or the rejection's text (utils/ipc.ts' hash included).
 * - The preload's `utils.pathExists` (fs-extra's pathExists, which the page reaches through contextBridge) given each
 *   kind of value.
 * - The preload's `shell` (Electron's own functions, exposed to the page through contextBridge as preload.ts does)
 *   given each kind of value that Electron cannot take as a path or address: what the page sees. Texts and null are
 *   not given (Electron would open them); nothing opens for the others, Electron refuses them before it acts. The
 *   same calls through the Tauri launcher's bridge (src/tauri/bridge, its contextBridge and shell, the real code run
 *   here with a stand-in for Tauri's invoke): what the page sees there ("bridge"), and what reached Tauri.
 *
 *   cd launcher
 *   node_modules/electron/dist/electron.exe src-tauri/app/tests/golden/own_channels.golden.js <an empty scratch folder>
 *   copy <scratch>/own_channels.json src-tauri/app/tests/golden/own_channels.json
 *
 * Nothing is written outside the scratch folder: userData and the logs are moved there first.
 */
const electron = require("electron");
const { app, BrowserWindow, Menu } = electron;
const fs = require("fs");
const Module = require("module");
const path = require("path");

const scratch = path.resolve(process.argv[2] || "");
if (!process.argv[2] || !fs.existsSync(scratch)) {
  console.error("electron own_channels.golden.js <an empty scratch folder>");
  app.exit(2);
}
app.setPath("userData", path.join(scratch, "userData"));
app.setPath("sessionData", path.join(scratch, "userData"));
app.setAppLogsPath(path.join(scratch, "logs"));
// (A Date's text is in this zone.)
process.env.TZ = "Europe/Stockholm";

const launcher = path.resolve(__dirname, "../../../..");
process.env.TS_NODE_PROJECT = path.join(launcher, "tsconfig.json");
process.env.TS_NODE_TRANSPILE_ONLY = "true";
require(path.join(launcher, "node_modules/ts-node")).register({ transpileOnly: true, project: path.join(launcher, "tsconfig.json") });
require(path.join(launcher, "node_modules/tsconfig-paths/register"));
Object.defineProperty(process, "type", { value: "browser" });

// ---- Electron's dialog: the binding's call recorded, a cancelled dialog answered. ----
const dialogBinding = process._linkedBinding("electron_browser_dialog");
let dialogAsked = [];
dialogBinding.showOpenDialog = (settings) => {
  dialogAsked.push(settings);
  return Promise.resolve({ canceled: true, filePaths: [] });
};

// ---- BrowserWindow recorded. ----
let windowsMade = [];
class RecordedWindow {
  constructor(options) {
    this.record = { options, loaded: [] };
    windowsMade.push(this.record);
    this.webContents = { on: () => {}, setWindowOpenHandler: () => {}, closeDevTools: () => {} };
  }
  isDestroyed() {
    return false;
  }
  isMinimized() {
    return false;
  }
  restore() {}
  show() {}
  focus() {}
  on() {}
  setMenu() {}
  setAlwaysOnTop() {}
  async loadURL(url) {
    this.record.loaded.push(url);
  }
}
RecordedWindow.getAllWindows = () => [];

const handlers = new Map();
const fakeIpcMain = {
  on: () => {},
  handle: (name, handler) => handlers.set(name, handler),
  removeHandler: (name) => handlers.delete(name),
};
const fakeElectron = Object.create(electron, {
  ipcMain: { value: fakeIpcMain },
  BrowserWindow: { value: RecordedWindow },
});

const originalLoad = Module._load;
Module._load = function load(request, ...rest) {
  if (request === "electron") {
    return fakeElectron;
  }
  if (request === "electron-log") {
    const logOf = () => ({ error() {}, warn() {}, info() {}, verbose() {}, debug() {}, silly() {} });
    return { __esModule: true, default: { ...logOf(), scope: logOf } };
  }
  if (request === "electron-updater") {
    return { autoUpdater: { on: () => {} } };
  }
  if (request === "./network_diagnostics") {
    return { getNetworkDiagnostics: async () => ({}) };
  }
  return originalLoad.call(this, request, ...rest);
};

const { KINDS, MISSING, callHandler, payloadMatrix } = require(path.join(launcher, "src-tauri/tools/golden/payload_cases.ts"));
const { encode } = require(path.join(launcher, "src/tauri/codec.ts"));

// The fields an odd element of `properties` and `filters` is given in.
const DIALOG_BASE = () => ({
  title: "Pick a disc",
  defaultPath: "C:\\Games",
  buttonLabel: "Use",
  message: "m",
  filters: [{ name: "Discs", extensions: ["iso", "wbfs"] }],
  properties: ["openFile", "multiSelections"],
  securityScopedBookmarks: false,
});
const DIALOG_FIELDS = ["title", "defaultPath", "buttonLabel", "message", "filters", "properties", "securityScopedBookmarks"];
const PROPERTY_LISTS = [
  ["every property", () => ["openFile", "openDirectory", "multiSelections", "showHiddenFiles", "createDirectory", "promptToCreate", "noResolveAliases", "treatPackageAsDirectory", "dontAddToRecent"]],
  ["unknown names", () => ["x", "OpenFile", "constructor", "hasOwnProperty", "__proto__"]],
  ["odd items", () => [5, null, true, ["openDirectory"], { a: 1 }, 1n, new Date(0)]],
  ["a hole", () => [, "openDirectory"]],
  ["empty", () => []],
];

async function dialogAndWindowSteps(setupMainIpc, BrowserWindowManager) {
  let manager = null;
  setupMainIpc({
    dolphinManager: {},
    settingsManager: { get: () => ({ settings: {} }), updateSetting: async () => {} },
    flags: {},
    browserWindowManager: {
      openInNewBrowserWindow: (url) => manager.openInNewBrowserWindow(url),
    },
    appUpdater: {
      getUpdateState: () => ({}),
      quitAndInstall: async () => {},
      checkForUpdates: async () => ({ updateAvailable: false }),
      requiredUpdate: async () => null,
    },
    accountsManager: {},
  });
  const steps = [
    ...payloadMatrix("showOpenDialog", DIALOG_BASE, DIALOG_FIELDS),
    ...PROPERTY_LISTS.map(([name, make]) => ({
      channel: "showOpenDialog",
      name: `properties ${name}`,
      payload: () => ({ ...DIALOG_BASE(), properties: make() }),
    })),
    // Which check comes first.
    ...[
      ["title", "properties"],
      ["title", "buttonLabel", "defaultPath", "message"],
      ["buttonLabel", "defaultPath", "message"],
      ["defaultPath", "message"],
    ].map((keys) => ({
      channel: "showOpenDialog",
      name: `${keys.join(", ")} 5`,
      payload: () => ({ ...DIALOG_BASE(), ...Object.fromEntries(keys.map((key) => [key, 5])) }),
    })),
    ...payloadMatrix("openInNewBrowserWindow", () => ({ url: "https://example.com/stream?a=1" }), ["url"]),
    { channel: "openInNewBrowserWindow", name: "url a list of an address", payload: () => ({ url: ["https://example.com/a"] }) },
    ...["http://[::1]:8080/x", "HTTPS://Example.COM", "about:blank", "file:///C:/x", "https://ex%41mple.com/", " https://example.com/ "].map((url) => ({
      channel: "openInNewBrowserWindow",
      name: `url ${JSON.stringify(url)}`,
      payload: () => ({ url }),
    })),
  ];
  const out = [];
  for (const step of steps) {
    manager = new BrowserWindowManager();
    dialogAsked = [];
    windowsMade = [];
    const output = await callHandler(handlers, step, encode);
    const record = { channel: step.channel, name: step.name, payload: encode(step.payload()), ...output };
    if (step.channel === "showOpenDialog") {
      record.dialog = dialogAsked.map((settings) => encode({ ...settings, window: settings.window ?? null }));
    } else {
      record.windows = windowsMade.map(({ options, loaded }) => ({
        partition: options.webPreferences.partition,
        width: options.width,
        height: options.height,
        loaded: loaded.map(encode),
      }));
    }
    out.push(record);
  }
  return out;
}

async function pathExistsSteps() {
  const { pathExists } = require(path.join(launcher, "node_modules/fs-extra"));
  const existing = path.join(scratch, "there");
  fs.mkdirSync(existing, { recursive: true });
  const values = [...KINDS, ['"<there>"', () => existing], ['"a\\u0000b"', () => "a\u0000b"]];
  const out = [];
  for (const [name, make] of values) {
    const value = make();
    const given = value === MISSING ? undefined : value;
    let answer;
    try {
      answer = { result: await (value === MISSING ? pathExists() : pathExists(structuredClone(given))) };
    } catch (err) {
      answer = { error: String(err) };
    }
    out.push({ name, value: value === MISSING ? "missing" : encode(given), ...answer });
  }
  return { there: existing, steps: out };
}

// ---- The preload's shell through contextBridge, in Electron and in the Tauri launcher's bridge. ----
const SHELL_VALUES = KINDS.filter(([name]) => !["null", '"x"', '""', '"5"'].includes(name));
const PRELOAD = `
const { contextBridge, shell } = require("electron");
contextBridge.exposeInMainWorld("electron", {
  shell: { openPath: shell.openPath, openExternal: shell.openExternal, showItemInFolder: shell.showItemInFolder },
});
`;

function pageCall(fn, source) {
  // What the page sees: a throw, or the promise's outcome.
  return `(async () => {
    const value = ${source === "MISSING" ? "undefined" : source};
    let returned;
    try {
      returned = ${source === "MISSING" ? `${fn}()` : `${fn}(value)`};
    } catch (err) {
      return { threw: Object.prototype.toString.call(err) + " " + err.name + ": " + err.message };
    }
    try {
      const answer = await returned;
      return { returned: answer === undefined ? "undefined" : answer };
    } catch (err) {
      return { rejected: String(err) };
    }
  })()`;
}

const KIND_SOURCES = {
  missing: "MISSING",
  undefined: "undefined",
  5: "5",
  0: "0",
  "-1.5": "-1.5",
  NaN: "NaN",
  true: "true",
  false: "false",
  "[]": "[]",
  '["x"]': '["x"]',
  "{}": "({})",
  "{a: 1}": "({ a: 1 })",
  "1n": "1n",
  "0n": "0n",
  Date: "new Date(0)",
};

async function shellSteps() {
  fs.writeFileSync(path.join(scratch, "preload.js"), PRELOAD);
  fs.writeFileSync(path.join(scratch, "page.html"), "<!doctype html><title>probe</title>");
  const win = new BrowserWindow({
    show: false,
    webPreferences: { preload: path.join(scratch, "preload.js"), sandbox: false, backgroundThrottling: false },
  });
  await win.loadFile(path.join(scratch, "page.html"));

  // The bridge, run here (as crates/common/tests/golden/payload_clone.golden.js runs it).
  let sentToTauri = [];
  globalThis.window = {
    __PPO_BRIDGE_START__: { platform: "win32", cwd: launcher, driveCwds: {}, syncUrl: "", invokeKey: "" },
    __TAURI_INTERNALS__: {
      invoke: async (command, args) => {
        sentToTauri.push({ command, args: JSON.parse(JSON.stringify(args)) });
        return { native: true, value: null };
      },
      transformCallback: () => 0,
      unregisterCallback: () => {},
    },
  };
  const bridge = require(path.join(launcher, "src/tauri/bridge/electron.ts"));
  bridge.contextBridge.exposeInMainWorld("electron", {
    shell: { openPath: bridge.shell.openPath, openExternal: bridge.shell.openExternal, showItemInFolder: bridge.shell.showItemInFolder },
  });

  const out = [];
  for (const fn of ["openPath", "openExternal", "showItemInFolder"]) {
    for (const [name] of SHELL_VALUES) {
      const source = KIND_SOURCES[name];
      if (!source) throw new Error(`no source for ${name}`);
      const electronSaw = await win.webContents.executeJavaScript(pageCall(`window.electron.shell.${fn}`, source));
      sentToTauri = [];
      const bridgeSaw = await new Function(`return ${pageCall(`window.electron.shell.${fn}`, source)};`)();
      await new Promise((resolve) => setTimeout(resolve, 10));
      out.push({ fn, name, electron: electronSaw, bridge: bridgeSaw, sent: sentToTauri.map((call) => call.args) });
    }
  }
  win.destroy();
  return out;
}

app.whenReady().then(async () => {
  try {
    const setupMainIpc = require(path.join(launcher, "src/main/setup.ts")).default;
    const { BrowserWindowManager } = require(path.join(launcher, "src/main/browser_window_manager.ts"));
    const channels = await dialogAndWindowSteps(setupMainIpc, BrowserWindowManager);
    const pathExists = await pathExistsSteps();
    const shell = await shellSteps();
    const text = JSON.stringify({ electron: process.versions.electron, zone: process.env.TZ, channels, pathExists, shell }, null, 1)
      .split(JSON.stringify(scratch).slice(1, -1))
      .join("<scratch>");
    fs.writeFileSync(path.join(scratch, "own_channels.json"), text + "\n");
    app.exit(0);
  } catch (err) {
    console.error(err);
    app.exit(1);
  }
});
