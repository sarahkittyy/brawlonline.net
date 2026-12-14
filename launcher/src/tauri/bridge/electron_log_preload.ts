/**
 * electron-log's own preload (electron-log 5.4.3 src/renderer/electron-log-preload.js `initialize`),
 * written out for the page: the main process's log lines (`__ELECTRON_LOG_IPC__`, electron-log's
 * `ipc` transport) are posted to the page, whose electron-log prints them on its console, and the
 * page's log lines go to the main process through `window.__electronLog`.
 *
 * In the Electron launcher it runs twice in the page: once as the session's preload that
 * `log.initialize()` registers, once more when the launcher's preload imports electron-log
 * (utils/ipc.ts; electron-log's index.js requires this file in a renderer, and its module code calls
 * `initialize` at once): see electron_log.ts. The second run's `exposeInMainWorld` throws, and
 * electron-log ignores it ("Sometimes this files can be included twice").
 */
import { contextBridge, ipcRenderer } from "./electron";

export function electronLogPreload(): void {
  ipcRenderer.on("__ELECTRON_LOG_IPC__", (_, message) => {
    window.postMessage({ cmd: "message", ...(message as Record<string, unknown>) });
  });

  ipcRenderer.invoke("__ELECTRON_LOG__", { cmd: "getOptions" }).catch((e: Error) =>
    // eslint-disable-next-line no-console
    console.error(
      new Error(
        `electron-log isn't initialized in the main process. Please call log.initialize() before. ${e.message}`,
      ),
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

  try {
    contextBridge.exposeInMainWorld("__electronLog", electronLog);
  } catch {
    // Sometimes this files can be included twice
  }
  // (`window.__electronLog = electronLog` then set it in the preload's own world, which the page
  // does not see: here the preload's world is the page's, so it is left out.)
}
