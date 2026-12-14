/**
 * The Tauri launcher's page bridge: the script that Electron ran as the window's preload
 * (src/main/preload.ts), built for the page itself. The Rust side puts it in front of the page's own
 * scripts (src-tauri/app/src/window.rs), so `window.electron` is there when renderer.js starts, as
 * it was under Electron.
 *
 * The preload's code is not changed: webpack.config.tauri.bridge.ts points its imports of
 * "electron", "electron-log", "fs-extra" and "path" at the stand-ins in this folder.
 */
import { contextBridge, ipcRenderer } from "./electron";
import { watchZoomWheel } from "./zoom_wheel";

// Node's `process`, where the shared code reads it: utils/ipc.ts picks the page's half of each
// endpoint by process.type, electron-log's preload asks process.contextIsolated.
const globals = window as unknown as { process?: Record<string, unknown> };
const hadProcess = "process" in globals;
globals.process = { ...(globals.process ?? {}), type: "renderer", contextIsolated: true };

// electron-log's own preload (electron-log 5.4.3 src/renderer/electron-log-preload.js), which
// log.initialize() in the main process added to every window: the page's log lines go to the main
// process's log file through `window.__electronLog`. Written out here because the original also sets
// `window.__electronLog` on the preload's own window, which here is the page's.
ipcRenderer.on("__ELECTRON_LOG_IPC__", (_, message) => {
  window.postMessage({ cmd: "message", ...(message as Record<string, unknown>) });
});
ipcRenderer.invoke("__ELECTRON_LOG__", { cmd: "getOptions" }).catch((e: Error) =>
  // eslint-disable-next-line no-console
  console.error(
    new Error(`electron-log isn't initialized in the main process. Please call log.initialize() before. ${e.message}`),
  ),
);
const electronLog: Record<string, (...data: unknown[]) => void> = {
  sendToMain(message: unknown) {
    try {
      ipcRenderer.send("__ELECTRON_LOG__", message);
    } catch (e) {
      // eslint-disable-next-line no-console
      console.error("electronLog.sendToMain ", e, "data:", message);
      const error = e as Error | undefined;
      ipcRenderer.send("__ELECTRON_LOG__", {
        cmd: "errorHandler",
        error: { message: error?.message, stack: error?.stack },
        errorName: "sendToMain",
      });
    }
  },
  log(...data: unknown[]) {
    electronLog.sendToMain({ data, level: "info" });
  },
};
for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
  electronLog[level] = (...data: unknown[]) => electronLog.sendToMain({ data, level });
}
contextBridge.exposeInMainWorld("__electronLog", electronLog);

// eslint-disable-next-line @typescript-eslint/no-var-requires
require("../../main/preload");

watchZoomWheel();

// The page had no `process` under Electron (context isolation): none is left behind.
if (!hadProcess) {
  delete globals.process;
}

// Nor anything else of the bridge's that a page script could list: what the Rust side handed over
// is read by now, and Tauri's own objects (which its calls need at their names) are kept out of
// `Object.keys(window)` and `for ... in window`, where Electron's page had `electron` and
// `__electronLog` only.
delete (window as unknown as Record<string, unknown>).__PPO_BRIDGE_START__;
for (const name of Object.getOwnPropertyNames(window)) {
  if (name.startsWith("__TAURI")) {
    const descriptor = Object.getOwnPropertyDescriptor(window, name);
    if (descriptor?.configurable && descriptor.enumerable) {
      Object.defineProperty(window, name, { ...descriptor, enumerable: false });
    }
  }
}
