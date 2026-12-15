/* eslint-disable @typescript-eslint/no-var-requires */
/* eslint global-require: off, no-console: off, promise/always-return: off */

/**
 * This module executes inside of electron's main process. You can start
 * electron renderer process from here and communicate with the other processes
 * through IPC.
 *
 * When running `npm run build` or `npm run build:main`, this file is compiled to
 * `./src/main.js` using webpack. This gives us some performance wins.
 */
import type { BrawlLink } from "@common/brawl_link";
import { findBrawlLink, isBrawlLink, parseBrawlLink } from "@common/brawl_link";
import { delay } from "@common/delay";
import { Preconditions } from "@common/preconditions";
import { APP_ID, LEGACY_PRODUCT_NAMES, PRODUCT_NAME } from "@common/product";
import { readTestMode } from "@common/test_mode";
import { killMakersNow } from "@dolphin/maker_process";
import { DolphinLaunchType } from "@dolphin/types";
import { ipc_statsPageRequestedEvent } from "@replays/ipc";
import { ipc_openSettingsModalEvent } from "@settings/ipc";
import type CrossProcessExports from "electron";
import { app, autoUpdater, BrowserWindow, screen, shell } from "electron";
import log from "electron-log";
import get from "lodash/get";
import last from "lodash/last";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import path from "path";
import { fileExists } from "utils/file_exists";

import { handleAppScheme, LegacyLocalStorage, registerPrivilegedSchemes } from "./app_scheme";
import { noteLaunchVersion } from "./changelog_version";
import { getConfigFlags } from "./flags/flags";
import { JS_CALL_STACKS_FEATURE, watchChildProcesses, watchMainLoop, watchWindow } from "./hang_watch";
import { installModules } from "./install_modules";
import { attachInterfaceZoom } from "./interface_zoom";
import { ipc_brawlLinkEvent, ipc_takeBrawlLinks } from "./ipc";
import { legacyUserDataNames, migrateLegacyUserData } from "./legacy_user_data";
import { chooseGtkInputMethod } from "./linux_input_method";
import { MenuBuilder } from "./menu";
import { registerUrlScheme } from "./url_scheme";
import { clearTempFolder, getWindowIcon, resolveHtmlPath } from "./util";

// Neutral until the renderer applies the theme (see renderer/styles/theme.ts).
const BACKGROUND_COLOR = "#1c1c1c";

const isDevelopment = process.env.NODE_ENV === "development" || process.env.DEBUG_PROD === "true";

const isMac = process.platform === "darwin";

// stdout and stderr can close while the launcher runs: the terminal that started the AppImage is
// closed, or whatever started it stops reading. Every console write then fails with EPIPE, emitted
// on the stream with no listener, so each log line was an uncaught error and electron-log's
// "A JavaScript error occurred in the browser process" box (player report 2026-10-13). The log
// file is unaffected; the console transport stops once its stream is gone.
for (const stream of [process.stdout, process.stderr]) {
  stream?.on("error", () => {
    log.transports.console.level = false;
  });
}

let menu: CrossProcessExports.Menu | null = null;
let mainWindow: BrowserWindow | null = null;
let didFinishLoad = false;

// In development Electron would use the generic "Electron" profile folder, shared by every dev app;
// keep ours separate (and apart from an installed copy, which uses the product name).
if (!app.isPackaged) {
  app.setName(`${PRODUCT_NAME}-dev`);
}

// Windows names notifications after the Start Menu shortcut with the process's AppUserModelID;
// the installer's shortcut carries APP_ID. Electron's default id shows as "electron.app.Electron".
if (process.platform === "win32") {
  app.setAppUserModelId(APP_ID);
}

// SteamOS and Gaming Mode: GTK's simple input method, as the session's doubles every key typed
// (see linux_input_method.ts). Before any window, so Chromium's GTK input context sees it.
const gtkInputMethod = chooseGtkInputMethod(
  process.platform,
  process.env,
  process.platform === "linux" && existsSync("/etc/os-release") ? readFileSync("/etc/os-release", "utf8") : null,
);
if (gtkInputMethod.kind === "set") {
  process.env.GTK_IM_MODULE = gtkInputMethod.module;
}

// A staging build (tools/staging) carries its environment in <resources>/staging-env.json, so it
// keeps its own profile and servers however it is started (the Dock, Finder, the .exe). Releases
// never have the file. Only PPO_* keys, and a variable already set wins (`run --profile b`).
const stagingEnvFile = app.isPackaged ? path.join(process.resourcesPath, "staging-env.json") : null;
if (stagingEnvFile && existsSync(stagingEnvFile)) {
  try {
    const stagingEnv: Record<string, unknown> = JSON.parse(readFileSync(stagingEnvFile, "utf8"));
    for (const [key, value] of Object.entries(stagingEnv)) {
      if (key.startsWith("PPO_") && typeof value === "string" && process.env[key] === undefined) {
        process.env[key] = value;
      }
    }
  } catch (err) {
    console.error(`staging-env.json: ${err}`);
  }
}

// Test switches (unpackaged runs, or PPO_TEST_MODE=1; see common/test_mode.ts). The userData
// override must come before anything reads userData: the log file, settings, sessions, the
// replay database and Chromium's profile (sessionData) all live there, so two launchers with
// different PPO_USER_DATA_DIRs run side by side without sharing state.
const testMode = readTestMode(process.env, app.isPackaged);
if (testMode.userDataDir) {
  const userDataDir = path.resolve(testMode.userDataDir);
  mkdirSync(userDataDir, { recursive: true });
  app.setPath("userData", userDataDir);
  app.setPath("sessionData", userDataDir);
  // The logs too: on macOS they would go to ~/Library/Logs/<product>, shared with the real install.
  const logsDir = path.join(userDataDir, "logs");
  app.setAppLogsPath(logsDir);
  log.transports.file.resolvePathFn = (vars) => path.join(logsDir, vars.fileName ?? "main.log");
}

// The userData folder is named after the product. A profile left from an earlier name is renamed
// to the current one; if that fails (an old launcher still holds files open), this run uses it as is.
const legacyUserData = testMode.userDataDir
  ? null
  : migrateLegacyUserData(app.getPath("userData"), legacyUserDataNames(LEGACY_PRODUCT_NAMES, app.isPackaged));
if (legacyUserData?.kind === "kept") {
  app.setPath("userData", legacyUserData.from);
  app.setPath("sessionData", legacyUserData.from);
}

log.initialize();
log.errorHandler.startCatching();
// Test mode logs at info level too, so a test can read the Dolphin command line from main.log.
log.transports.file.level = isDevelopment || testMode.active ? "info" : "warn";

// Only allow a single app instance in production
const lockObtained = !app.isPackaged || app.requestSingleInstanceLock();
if (!lockObtained) {
  app.quit();
}

registerPrivilegedSchemes();

const flags = getConfigFlags();
const { dolphinManager, settingsManager, appUpdater, browserWindowManager } = installModules(flags);

// The page: the webpack dev server in development, else dist/renderer as app://launcher (app_scheme.ts).
const servesAppScheme = process.env.NODE_ENV !== "development";
const rendererDir = path.resolve(__dirname, "../renderer");
const legacyLocalStorage = new LegacyLocalStorage(settingsManager, rendererDir);

// Settings > Advanced > Hardware Acceleration, before the app is ready (Electron's rule).
if (!settingsManager.get().settings.hardwareAcceleration) {
  app.disableHardwareAcceleration();
  log.warn("Hardware acceleration is off (Settings > Advanced)");
}

// A frozen window is logged with what its page runs (bug report #602): hang_watch.ts.
app.commandLine.appendSwitch("enable-features", JS_CALL_STACKS_FEATURE);
watchChildProcesses(app, (m) => log.warn(m));

if (isDevelopment) {
  require("electron-debug")();

  // Disable IPC hooks in development to prevent duplicate console logs
  // In dev mode, both main and renderer import electron-log, which causes duplication
  log.transports.ipc.level = false;
}

// Remote debugging (React DevTools, and the DevTools protocol for end-to-end tests):
// PPO_REMOTE_DEBUGGING_PORT in test mode, else 9222 in development.
const remoteDebuggingPort = testMode.remoteDebuggingPort ?? (isDevelopment ? 9222 : null);
if (remoteDebuggingPort !== null) {
  app.commandLine.appendSwitch("remote-debugging-port", String(remoteDebuggingPort));
}
// On macOS, test mode keeps its keys out of the keychain: safeStorage and Chromium's cookies use a
// stand-in key, which is not the same from one start to the next (so sessions.json isn't
// encrypted there: accounts/setup.ts). A staging build is signed ad hoc again each time, so the
// keychain sees a new app and asked for the password at every run to read "Brawl Online Safe
// Storage" (the real install's item, which a test profile shouldn't touch anyway).
if (testMode.active && process.platform === "darwin") {
  app.commandLine.appendSwitch("use-mock-keychain");
}
if (gtkInputMethod.kind === "set") {
  log.info(`GTK_IM_MODULE=${gtkInputMethod.module} (was ${gtkInputMethod.previous ?? "unset"})`);
}
if (legacyUserData?.kind === "moved") {
  log.info(`Moved the userData folder from ${legacyUserData.from} to ${legacyUserData.to}`);
} else if (legacyUserData?.kind === "kept") {
  log.warn(`Could not move ${legacyUserData.from} to ${legacyUserData.to} (${legacyUserData.error}); using it as is`);
}
if (testMode.active) {
  log.info(`Test mode: userData ${app.getPath("userData")}, remote debugging port ${remoteDebuggingPort ?? "off"}`);
}

const installExtensions = async () => {
  const installer = require("electron-devtools-installer");
  const forceDownload = Boolean(process.env.UPGRADE_EXTENSIONS);
  const extensions = ["REACT_DEVELOPER_TOOLS"];

  return installer
    .default(
      extensions.map((name) => installer[name]),
      forceDownload,
    )
    .catch(console.log);
};

const createWindow = async () => {
  if (isDevelopment) {
    await installExtensions();
  }

  // clear temp files safely before the app has fully started and replays are being loaded for playback
  try {
    await clearTempFolder();
  } catch (err) {
    // silently fail since this isn't a critical issue
    log.error(
      `Could not clear temp folder on startup due to:
      ${err instanceof Error ? err.message : JSON.stringify(err)}`,
    );
  }

  mainWindow = new BrowserWindow({
    show: false,
    width: 1280,
    height: 750,
    // The minimum size (MIN_WINDOW at 100 %) and the size at the player's Interface Size: attachInterfaceZoom.
    backgroundColor: BACKGROUND_COLOR,
    icon: getWindowIcon(),

    // This setting only takes effect on macOS, and simply opts it into the modern
    // Big-Sur frame UI for the window style.
    titleBarStyle: "hiddenInset",
    autoHideMenuBar: true,

    webPreferences: {
      sandbox: false,
      // The production build (packaged, or run unpackaged from release/app) has preload.js next to
      // main.js; development (ts-node) uses the webpack dev build in .erb/dll.
      preload:
        app.isPackaged || process.env.NODE_ENV === "production"
          ? path.join(__dirname, "preload.js")
          : path.join(__dirname, "../../.erb/dll/preload.js"),
    },
  });

  attachInterfaceZoom(mainWindow, settingsManager, { isMac, screen, enforceMinimum: !isDevelopment });
  watchWindow(mainWindow, (m) => log.warn(m));
  if (servesAppScheme) {
    legacyLocalStorage.start();
  }
  mainWindow.loadURL(resolveHtmlPath("index.html")).catch(log.error);

  mainWindow.on("ready-to-show", () => {
    Preconditions.checkExists(mainWindow, '"mainWindow" is not defined');

    didFinishLoad = true;

    if (process.env.START_MINIMIZED) {
      mainWindow.minimize();
    } else {
      mainWindow.show();
    }
  });

  mainWindow.on("closed", () => {
    mainWindow = null;
  });

  mainWindow.on("page-title-updated", (event) => {
    // Always keep the initial window title
    event.preventDefault();
  });

  const menuBuilder = new MenuBuilder({
    mainWindow,
    browserWindowManager,
    onOpenPreferences: () => {
      void openPreferences().catch(log.error);
    },
    onOpenReplayFile: playReplayAndShowStats,
    createWindow,
    onOpenAppSupportFolder: () => {
      const path = app.getPath("userData");
      void shell.openPath(path);
    },
    enableDevTools: isDevelopment,
  });
  menu = menuBuilder.buildMenu();

  // Open urls in the user's browser
  mainWindow.webContents.setWindowOpenHandler((edata) => {
    void shell.openExternal(edata.url);
    return { action: "deny" };
  });
};

/**
 * Add event listeners...
 */

app.on("window-all-closed", () => {
  // On macOS, the window closing shouldn't quit the actual process.
  // Instead, grab and activate a hidden menu item to enable the user to
  // recreate the window on-demand.
  if (isMac && menu) {
    const macMenuItem = menu.getMenuItemById("macos-window-toggle");
    if (macMenuItem) {
      macMenuItem.enabled = true;
      macMenuItem.visible = true;
    }
    return;
  }

  app.quit();
});

// In the Launch Project+ mode the game's Dolphin closes with the launcher (closeNetplayForQuit):
// the quit waits for it, then goes ahead. An update's install quits as before (electron-updater
// emits before-quit-for-update first on every platform).
let netplayClosedForQuit = false;
let closingNetplayForQuit = false;
autoUpdater.on("before-quit-for-update", () => {
  netplayClosedForQuit = true;
});
app.on("before-quit", (event) => {
  if (netplayClosedForQuit || !dolphinManager.isNetplayRunning()) {
    return;
  }
  event.preventDefault();
  if (closingNetplayForQuit) {
    return;
  }
  closingNetplayForQuit = true;
  dolphinManager
    .closeNetplayForQuit()
    .catch((err) => log.error("Could not close the netplay Dolphin on quit:", err))
    .finally(() => {
      netplayClosedForQuit = true;
      app.quit();
    });
});

// A setting counts before its save reaches the Settings file (SettingsManager.change): the quit waits for a save
// still on its way, so what a window showed as set is set at the next start. (Not for long: a disk that does not
// answer must not keep the launcher open.)
const SETTINGS_SAVE_WAIT_MS = 5000;
let settingsSavedForQuit = false;
app.on("will-quit", (event) => {
  if (settingsSavedForQuit || !settingsManager.isSaving()) {
    return;
  }
  event.preventDefault();
  settingsSavedForQuit = true;
  void Promise.race([settingsManager.whenSaved(), delay(SETTINGS_SAVE_WAIT_MS)]).finally(() => app.quit());
});

// The hidden game switch snapshot makers end with the launcher: unseen, one left running would run until the PC shuts
// down (dolphin/maker_process.ts). 'exit' too, for a quit that never gets to 'quit'.
app.on("quit", () => killMakersNow());
process.on("exit", () => killMakersNow());

const waitForMainWindow = async () => {
  let retryIdx = 0;
  while (!didFinishLoad && retryIdx < 200) {
    // It's okay to await in loop, we want things to be slow in this case
    await delay(100); // eslint-disable-line
    retryIdx += 1;
  }

  if (retryIdx >= 100) {
    throw "Timed out waiting for mainWindow to exist."; // eslint-disable-line
  }

  log.info(`Found mainWindow after ${retryIdx} tries.`);
};

/**
 * Opens a replay file passed on the command line or through the OS file association.
 * Slippi also registers a `slippi://` URL scheme that downloads replays from its cloud
 * storage; we have no replay storage yet, so only local files are handled.
 */
const handleOpenFileAsync = async (aUrl: string) => {
  log.info("Handling file...");
  log.info(aUrl);

  if (!(await fileExists(aUrl))) {
    return;
  }

  // When handling a request, focus the window
  if (mainWindow) {
    if (mainWindow.isMinimized()) {
      mainWindow.restore();
    }
    mainWindow.focus();
  } else {
    await createWindow();
  }

  await playReplayAndShowStats(aUrl);
};

const handleOpenFile = (aUrl: string) => {
  // Filter out command line parameters and invalid urls
  if (aUrl.startsWith("-")) {
    return;
  }

  handleOpenFileAsync(aUrl).catch((err) => {
    log.error("Handling file encountered error");
    log.error(err);
  });
};

/**
 * `brawlonline://` links (src/common/brawl_link.ts) wait here until the renderer takes them
 * (`takeBrawlLinks`): it asks once its main page is up, and again whenever one arrives.
 */
const pendingBrawlLinks: BrawlLink[] = [];

ipc_takeBrawlLinks.main!.handle(async () => {
  return { links: pendingBrawlLinks.splice(0) };
});

const handleBrawlLink = (aUrl: string) => {
  const link = parseBrawlLink(aUrl);
  if (!link) {
    log.warn(`Ignoring link ${aUrl}`);
    return;
  }
  log.info(`Link: ${aUrl}`);
  pendingBrawlLinks.push(link);
  if (mainWindow) {
    if (mainWindow.isMinimized()) {
      mainWindow.restore();
    }
    mainWindow.focus();
  } else if (app.isReady() && lockObtained) {
    // macOS with every window closed: the new window takes the link once it loads.
    void createWindow();
  }
  if (didFinishLoad) {
    void ipc_brawlLinkEvent.main!.trigger({}).catch(log.error);
  }
};

app.on("open-url", (event, aUrl) => {
  log.info(`Received open-url event: ${aUrl}`);
  if (isBrawlLink(aUrl)) {
    event.preventDefault();
    handleBrawlLink(aUrl);
    return;
  }
  handleOpenFile(aUrl);
});

app.on("open-file", (_, aUrl) => {
  log.info(`Received open-file event: ${aUrl}`);
  handleOpenFile(aUrl);
});

app.on("second-instance", (_, argv) => {
  log.info("Second instance detected...");
  log.info(argv);

  const link = findBrawlLink(argv);
  if (link) {
    handleBrawlLink(link);
    return;
  }

  const lastItem = last(argv);
  if (argv.length === 1 || !lastItem) {
    return;
  }

  handleOpenFile(lastItem);
});

app.on("activate", () => {
  // On macOS it's common to re-create a window in the app when the
  // dock icon is clicked and there are no other windows open.
  if (mainWindow === null) {
    void createWindow();
  }
});

const playReplayAndShowStats = async (filePath: string, startFrame?: number) => {
  // Ensure playback dolphin is actually installed
  await dolphinManager.installDolphin(DolphinLaunchType.PLAYBACK);

  // On the Project+ release or the mod it was recorded on, as the Replays tab plays it (card 1298: a file opened
  // from Explorer booted P+'s card whatever it was). When that release's files or the mod are not here, the
  // renderer plays it as the tab does, asking first (with_replay_version.ts).
  const d = await dolphinManager.decideReplayRelease([filePath], "auto");
  const playing = d.result.status === "playing";
  if (playing) {
    await dolphinManager.launchPlaybackDolphin(
      "playback",
      {
        mode: "normal",
        replay: filePath,
        startFrame,
        playAnyway: d.playAnyway || undefined,
      },
      { pplusRelease: d.release },
    );
  }

  // Show the stats page
  await waitForMainWindow();
  if (mainWindow) {
    await ipc_statsPageRequestedEvent.main!.trigger({ filePath, ...(playing ? {} : { play: true }) });
  }
};

const main = async () => {
  await app.whenReady();
  if (!lockObtained) {
    return;
  }
  if (servesAppScheme) {
    handleAppScheme(rendererDir);
  }
  watchMainLoop((m) => log.warn(m));

  await appUpdater.verifyPendingUpdate();
  await noteLaunchVersion(settingsManager, app.getVersion());
  void registerUrlScheme({ packaged: app.isPackaged, testMode: testMode.active });
  await createWindow();
  // The renderer checks once as it starts (initialize_app); a launcher left open keeps checking.
  appUpdater.startPeriodicChecks();

  // Handle a replay file if provided. Started as `electron <app folder>` (process.defaultApp),
  // argv[1] is the app folder, not a file to open.
  const startLink = findBrawlLink(process.argv);
  const argURI = get(process.argv, process.defaultApp ? 2 : 1);
  if (startLink) {
    handleBrawlLink(startLink);
  } else if (argURI) {
    handleOpenFile(argURI);
  }
};

const openPreferences = async () => {
  if (!mainWindow) {
    await createWindow();
  }
  await ipc_openSettingsModalEvent.main!.trigger({});
};

main().catch(log.error);
