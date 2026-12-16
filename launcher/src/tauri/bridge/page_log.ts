/**
 * The page's log, which goes through electron-log: its renderer logger sends each line to
 * `window.__electronLog`, set up here, and the app writes it to main.log in electron-log's line
 * format (src-tauri/crates/platform/src/log). Both ends use electron-log's channel names
 * (`__ELECTRON_LOG__` for the page's lines and electron-log's own questions, `__ELECTRON_LOG_IPC__`
 * for the app's lines). The app's own log lines come back to the page on the second, and are posted
 * to it as electron-log's `message` command, which the page's electron-log prints on its console.
 *
 * Written after electron-log 5.4.3's src/renderer/electron-log-preload.js `initialize`.
 */
import { exposeOnWindow } from "./expose";
import { invoke, on, send } from "./host";

export function connectPageLog(): void {
  on("__ELECTRON_LOG_IPC__", (message) => {
    window.postMessage({ cmd: "message", ...(message as Record<string, unknown>) });
  });

  invoke("__ELECTRON_LOG__", { cmd: "getOptions" }).catch((e: Error) =>
    // eslint-disable-next-line no-console
    console.error(new Error(`The app did not answer electron-log's options: ${e.message}`)),
  );

  const electronLog: Record<string, (...data: unknown[]) => void> = {
    sendToMain(message: unknown) {
      try {
        send("__ELECTRON_LOG__", message);
      } catch (e) {
        // eslint-disable-next-line no-console
        console.error("electronLog.sendToMain ", e, "data:", message);
        const error = e as Error | undefined;
        send("__ELECTRON_LOG__", {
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

  // The name electron-log's renderer logger looks for.
  exposeOnWindow("__electronLog", electronLog);
}
