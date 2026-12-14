/**
 * The launcher's Electron main process without a window: the Tauri launcher (src-tauri) starts it
 * hidden and passes it the calls of every endpoint that is not written in Rust yet, so the whole
 * launcher works in the Tauri window from the first day of the port, and a ported endpoint's answers
 * can be compared with this one's (src-tauri/PORTING.md). It goes when the last endpoint is ported;
 * it is never part of a release.
 *
 * The modules are installed as main.ts installs them. What belongs to the window itself (creating
 * it, its menu, its zoom, the app:// and game-asset:// pages, links, the single instance lock) is
 * the Tauri side's and is left out here. What main.ts does with the modules it installed (the
 * updater's check of a pending update and its timer, the quit's waits) is here, started by the
 * Tauri side at main.ts's moments.
 */
// First: see capture.ts.
// eslint-disable-next-line simple-import-sort/imports
import { invokeHandlers, pageContents, post, runQuitListeners, sendListeners, setLine } from "./capture";

import { PRODUCT_NAME } from "@common/product";
import { app, autoUpdater } from "electron";
import log from "electron-log";
import { mkdirSync } from "node:fs";
import net from "node:net";
import path from "path";

import type * as DolphinTypes from "@dolphin/types";

import type * as ChangelogVersion from "../../main/changelog_version";
import type * as Flags from "../../main/flags/flags";
import type * as InstallModules from "../../main/install_modules";
import { decode, encode } from "../codec";

type Request =
  | { id: number; type: "invoke"; channel: string; payload: unknown }
  | { id: number; type: "sendSync"; channel: string; args: unknown[] }
  | { type: "send"; channel: string; args: unknown[] }
  | { type: "log"; level: string; scope: string; text: string }
  | { type: "quit" };

const pipePath = process.env.PPO_SIDECAR_PIPE;
const userDataDir = process.env.PPO_SIDECAR_USER_DATA;
// A second start of the launcher, which has handed its command line to the first (src-tauri/app/src/sidecar.rs
// `run_second_instance`): main.ts went on after its `app.quit()` to install the modules, then ended.
const secondInstance = process.env.PPO_SIDECAR_SECOND_INSTANCE === "1";
if ((!pipePath && !secondInstance) || !userDataDir) {
  // eslint-disable-next-line no-console
  console.error("The sidecar is started by the Tauri launcher (PPO_SIDECAR_PIPE, PPO_SIDECAR_USER_DATA)");
  app.exit(2);
}

// The same profile folder as the Tauri launcher that started this, whatever Electron would pick.
if (!app.isPackaged) {
  app.setName(`${PRODUCT_NAME}-dev`);
}
// The launcher's own app folder (release/app, with dist/migrations in it), not this bundle's.
// (Electron has the call; its types do not list it.)
(app as unknown as { setAppPath: (appPath: string) => void }).setAppPath(path.resolve(__dirname, "..", ".."));
mkdirSync(userDataDir!, { recursive: true });
app.setPath("userData", userDataDir!);
app.setPath("sessionData", path.join(userDataDir!, "sidecar-session"));
const logsDir = path.join(userDataDir!, "logs");
app.setAppLogsPath(logsDir);
log.transports.file.resolvePathFn = (vars) => path.join(logsDir, vars.fileName ?? "main.log");

// main.ts: stdout and stderr can close while the launcher runs (the terminal that started it is
// closed); each console write would then be an uncaught error. The console transport stops instead.
for (const stream of [process.stdout, process.stderr]) {
  stream?.on("error", () => {
    log.transports.console.level = false;
  });
}

async function onRequest(request: Request) {
  if (request.type === "log") {
    // A line of the Tauri side's (src-tauri/app/src/applog.rs): main.log has one writer, this
    // process. To the file alone: the Tauri side has written it to its console already.
    if (request.scope) {
      // (The scope's label widens the padding of the lines after it, as any scope's does.)
      log.scope(request.scope);
    }
    log.processMessage(
      {
        data: [request.text],
        level: request.level,
        scope: request.scope || undefined,
      } as Parameters<typeof log.processMessage>[0],
      { transports: ["file"] },
    );
    return;
  }
  if (request.type === "quit") {
    // The Tauri side's quit, once its windows are closed: this process quits as the launcher did.
    quitAskedByHost = true;
    app.quit();
    return;
  }
  if (request.type === "invoke") {
    const handler = invokeHandlers.get(request.channel);
    if (!handler) {
      post({
        id: request.id,
        ok: false,
        error: `Error: No handler registered for '${request.channel}'`,
      });
      return;
    }
    try {
      const value = await handler({ sender: pageContents }, decode(request.payload));
      post({ id: request.id, ok: true, value: encode(value) });
    } catch (err) {
      // As Electron words a handler's failure for ipcRenderer.invoke.
      post({ id: request.id, ok: false, error: `${err}` });
    }
    return;
  }
  const listeners = sendListeners.get(request.channel) ?? [];
  const event = {
    returnValue: undefined as unknown,
    sender: pageContents,
    reply: () => undefined,
  };
  const args = request.args.map(decode);
  for (const listener of listeners) {
    try {
      listener(event, ...args);
    } catch (err) {
      log.error(err);
    }
  }
  if (request.type === "sendSync") {
    if (listeners.length === 0) {
      post({
        id: request.id,
        ok: false,
        error: `No listener for '${request.channel}'`,
      });
    } else {
      post({ id: request.id, ok: true, value: encode(event.returnValue) });
    }
  }
}

function connect() {
  const connection = net.connect(pipePath!);
  let buffered = "";
  connection.setEncoding("utf8");
  connection.on("connect", () => setLine(connection));
  connection.on("data", (chunk: string) => {
    buffered += chunk;
    let end = buffered.indexOf("\n");
    while (end >= 0) {
      const line = buffered.slice(0, end);
      buffered = buffered.slice(end + 1);
      if (line.trim()) {
        void onRequest(JSON.parse(line) as Request);
      }
      end = buffered.indexOf("\n");
    }
  });
  // The Tauri launcher closed (or never listened): this process has nothing left to do.
  connection.on("close", () => app.exit(0));
  connection.on("error", (err) => {
    log.error("sidecar line:", err);
    app.exit(1);
  });
}

log.initialize();
log.errorHandler.startCatching();
// main.ts: "info" in development and test mode, else "warn". The Tauri side knows which.
log.transports.file.level = process.env.PPO_SIDECAR_LOG_LEVEL === "warn" ? "warn" : "info";

// main.ts `if (!lockObtained) { app.quit(); }`, at the same place.
if (secondInstance) {
  app.quit();
}

// After the patches above: the modules take ipcMain's handle() as they load.
// eslint-disable-next-line @typescript-eslint/no-var-requires
const { getConfigFlags } = require("../../main/flags/flags") as typeof Flags;
// eslint-disable-next-line @typescript-eslint/no-var-requires
const { noteLaunchVersion } = require("../../main/changelog_version") as typeof ChangelogVersion;
// eslint-disable-next-line @typescript-eslint/no-var-requires
const { installModules } = require("../../main/install_modules") as typeof InstallModules;

// eslint-disable-next-line @typescript-eslint/no-var-requires
const { DolphinLaunchType } = require("@dolphin/types") as typeof DolphinTypes;

const flags = getConfigFlags();
const { settingsManager, dolphinManager, appUpdater } = installModules(flags);

// ---- what main.ts itself does for the window, asked for by the Tauri side (src-tauri/app/src/host.rs
// `sidecar_call`). Not endpoints of the launcher's: the page cannot name them through its API. ----

// main.ts `playReplayAndShowStats`, up to "Show the stats page" (which the Tauri side does: it has the
// window). File > Open.
invokeHandlers.set("sidecar:openReplayFile", async (_event, payload) => {
  const { filePath, startFrame } = payload as {
    filePath: string;
    startFrame?: number;
  };
  // A failure goes back whole, for the Tauri side to log as main.ts logs it (its stack, not only its message).
  return openReplayFile(filePath, startFrame).catch((err: unknown) =>
    err instanceof Error ? { errorStack: err.stack ?? `${err}` } : { thrown: String(err) },
  );
});
async function openReplayFile(filePath: string, startFrame?: number) {
  // Ensure playback dolphin is actually installed
  await dolphinManager.installDolphin(DolphinLaunchType.PLAYBACK);

  // On the Project+ release or the mod it was recorded on, as the Replays tab plays it. When that
  // release's files or the mod are not here, the renderer plays it as the tab does, asking first.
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
  return { playing };
}

// main.ts `before-quit`, for a quit the Tauri side starts: it asks this before it closes its windows
// (in the Electron launcher the windows closed after `before-quit` let the quit through).
invokeHandlers.set("sidecar:beforeQuit", async () => {
  if (dolphinManager.isNetplayRunning()) {
    await dolphinManager
      .closeNetplayForQuit()
      .catch((err) => log.error("Could not close the netplay Dolphin on quit:", err));
  }
  netplayClosedForQuit = true;
  return null;
});

// main.ts, once the window is made: the renderer checks once as it starts (initialize_app); a
// launcher left open keeps checking.
invokeHandlers.set("sidecar:windowCreated", async () => {
  appUpdater.startPeriodicChecks();
  return null;
});

// ---- quitting, as main.ts has it. The Tauri side's quit ends in this process's `app.quit()`
// ("quit" above), so the modules' own `will-quit` and `quit` listeners run here as they did. ----

let quitAskedByHost = false;
let toldHostOfQuit = false;

// In the Launch Project+ mode the game's Dolphin closes with the launcher (closeNetplayForQuit):
// the quit waits for it, then goes ahead. An update's install quits as before (electron-updater
// emits before-quit-for-update first on every platform).
let netplayClosedForQuit = false;
let closingNetplayForQuit = false;
let quitForUpdate = false;
autoUpdater.on("before-quit-for-update", () => {
  netplayClosedForQuit = true;
  quitForUpdate = true;
});
app.on("before-quit", (event) => {
  // A quit that starts here (a module's `app.quit()`: the updater's install): the Tauri side
  // closes its windows and ends with this process.
  if (!quitAskedByHost && !toldHostOfQuit) {
    toldHostOfQuit = true;
    post({ type: "quitting", forUpdate: quitForUpdate });
  }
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
let endingAfterQuitListeners = false;
app.on("will-quit", (event) => {
  if (settingsSavedForQuit || !settingsManager.isSaving()) {
    // The quit goes on: Electron's `quit` event, whose listeners this process runs and waits for
    // before it ends (capture.ts).
    event.preventDefault();
    if (!endingAfterQuitListeners) {
      endingAfterQuitListeners = true;
      void runQuitListeners(0).finally(() => app.exit(0));
    }
    return;
  }
  event.preventDefault();
  settingsSavedForQuit = true;
  void Promise.race([
    settingsManager.whenSaved(),
    new Promise((resolve) => setTimeout(resolve, SETTINGS_SAVE_WAIT_MS)),
  ]).finally(() => app.quit());
});

// Settings > Advanced > Hardware Acceleration (the Tauri side reads the setting for its web view).
if (!settingsManager.get().settings.hardwareAcceleration) {
  app.disableHardwareAcceleration();
  log.warn("Hardware acceleration is off (Settings > Advanced)");
}
// The lines main.ts logs here about its first steps (GTK's input method, the legacy profile
// folder, test mode). The Tauri side took those steps (ppo-platform) and hands the lines over.
for (const line of JSON.parse(process.env.PPO_SIDECAR_START_LINES || "[]") as {
  level: string;
  text: string;
}[]) {
  if (line.level === "warn") {
    log.warn(line.text);
  } else {
    log.info(line.text);
  }
}
app.dock?.hide();
// No window is ever opened here, and none closing must end this process.
app.on("window-all-closed", () => undefined);

void app.whenReady().then(async () => {
  // main.ts `main()`: `if (!lockObtained) return;`
  if (secondInstance) {
    return;
  }
  // As main.ts does before the window opens.
  await appUpdater.verifyPendingUpdate();
  await noteLaunchVersion(settingsManager, app.getVersion());
  connect();
  post({
    type: "ready",
    channels: [...invokeHandlers.keys()],
    sendChannels: [...sendListeners.keys()],
    version: app.getVersion(),
  });
});
