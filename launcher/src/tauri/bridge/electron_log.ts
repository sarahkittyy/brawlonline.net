/* eslint-disable import/no-default-export */
/**
 * "electron-log" as the launcher's preload script imports it (utils/ipc.ts, which logs in the main
 * process's half only). In Electron's preload that import is electron-log's index.js for a
 * renderer, which first runs electron-log's own preload once more (a second listener of the main
 * process's lines: each one is posted to the page twice) and then gives electron-log's renderer
 * logger, whose `message` listener prints every posted line on the console as the page's own
 * electron-log does. So the Electron launcher's page console shows each main process line four
 * times (tools/parity/probes/log_ipc.js and the console of both launchers, 22d); the same here.
 */
import { electronLogPreload } from "./electron_log_preload";

electronLogPreload();

// eslint-disable-next-line @typescript-eslint/no-var-requires, global-require
const logger = require("electron-log/src/renderer/index.js");

export default logger;
