/* eslint-disable import/no-default-export, no-console */
/**
 * "electron-log" as the launcher's preload script sees it (utils/ipc.ts takes a scope for the main
 * process's side only). The preload's own lines went to the page's console in Electron too.
 */
const logger = {
  error: console.error.bind(console),
  warn: console.warn.bind(console),
  info: console.info.bind(console),
  verbose: console.debug.bind(console),
  debug: console.debug.bind(console),
  silly: console.debug.bind(console),
  log: console.log.bind(console),
  scope: () => logger,
};

export default logger;
