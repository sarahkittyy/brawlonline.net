/**
 * The launcher's Electron main process without a window: the Tauri launcher (src-tauri) starts it
 * hidden and passes it the calls of every endpoint that is not written in Rust yet, so the whole
 * launcher works in the Tauri window from the first day of the port, and a ported endpoint's answers
 * can be compared with this one's (src-tauri/PORTING.md). It goes when the last endpoint is ported;
 * it is never part of a release.
 *
 * The modules are installed as main.ts installs them. What belongs to the window itself (creating
 * it, its menu, its zoom, the app:// and game-asset:// pages, links, the updater's timers) is the
 * Tauri side's and is left out here.
 */
// First: see capture.ts.
// eslint-disable-next-line simple-import-sort/imports
import { invokeHandlers, pageContents, post, sendListeners, setLine } from "./capture";

import { PRODUCT_NAME } from "@common/product";
import { app } from "electron";
import log from "electron-log";
import { mkdirSync } from "node:fs";
import net from "node:net";
import path from "path";

import type * as ChangelogVersion from "../../main/changelog_version";
import type * as Flags from "../../main/flags/flags";
import type * as InstallModules from "../../main/install_modules";
import { decode, encode } from "../codec";

type Request =
  | { id: number; type: "invoke"; channel: string; payload: unknown }
  | { id: number; type: "sendSync"; channel: string; args: unknown[] }
  | { type: "send"; channel: string; args: unknown[] };

const pipePath = process.env.PPO_SIDECAR_PIPE;
const userDataDir = process.env.PPO_SIDECAR_USER_DATA;
if (!pipePath || !userDataDir) {
  // eslint-disable-next-line no-console
  console.error("The sidecar is started by the Tauri launcher (PPO_SIDECAR_PIPE, PPO_SIDECAR_USER_DATA)");
  app.exit(2);
}

// The same profile folder as the Tauri launcher that started this, whatever Electron would pick.
if (!app.isPackaged) {
  app.setName(`${PRODUCT_NAME}-dev`);
}
mkdirSync(userDataDir!, { recursive: true });
app.setPath("userData", userDataDir!);
app.setPath("sessionData", path.join(userDataDir!, "sidecar-session"));
const logsDir = path.join(userDataDir!, "logs");
app.setAppLogsPath(logsDir);
log.transports.file.resolvePathFn = (vars) => path.join(logsDir, vars.fileName ?? "main.log");

async function onRequest(request: Request) {
  if (request.type === "invoke") {
    const handler = invokeHandlers.get(request.channel);
    if (!handler) {
      post({ id: request.id, ok: false, error: `Error: No handler registered for '${request.channel}'` });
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
  const event = { returnValue: undefined as unknown, sender: pageContents, reply: () => undefined };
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
      post({ id: request.id, ok: false, error: `No listener for '${request.channel}'` });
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
log.transports.file.level = "info";

// After the patches above: the modules take ipcMain's handle() as they load.
// eslint-disable-next-line @typescript-eslint/no-var-requires
const { getConfigFlags } = require("../../main/flags/flags") as typeof Flags;
// eslint-disable-next-line @typescript-eslint/no-var-requires
const { noteLaunchVersion } = require("../../main/changelog_version") as typeof ChangelogVersion;
// eslint-disable-next-line @typescript-eslint/no-var-requires
const { installModules } = require("../../main/install_modules") as typeof InstallModules;

const flags = getConfigFlags();
const { settingsManager } = installModules(flags);

if (!settingsManager.get().settings.hardwareAcceleration) {
  app.disableHardwareAcceleration();
}
app.dock?.hide();
// No window is ever opened here, and none closing must end this process.
app.on("window-all-closed", () => undefined);

void app.whenReady().then(async () => {
  // As main.ts does before the window opens.
  await noteLaunchVersion(settingsManager, app.getVersion());
  connect();
  post({
    type: "ready",
    channels: [...invokeHandlers.keys()],
    sendChannels: [...sendListeners.keys()],
    version: app.getVersion(),
  });
});
