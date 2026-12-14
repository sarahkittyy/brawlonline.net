/* eslint-disable */
/**
 * Not a golden: prints in what order electron-updater's `quitAndInstall` logs an installer that cannot be started and
 * quits the app, in the launcher's own Electron (34). The installer is a file that is not there; `admin` asks for
 * elevate.exe, which Electron's own resources folder has not got either. tests/update_engine_live.rs checks the port
 * against it ("log lines and events before the quit").
 *
 *   node_modules/electron/dist/electron.exe src-tauri/crates/main/tests/golden/install_order.probe.js <scratch folder> <plain|admin>
 *
 * Writes <scratch folder>/order-<plain|admin>.json. With a missing installer (plain) Electron opens it with
 * `shell.openPath` and its process may not end after its "quit" event: stop it by its process id.
 */
const { app, autoUpdater } = require("electron");
const fs = require("fs");
const path = require("path");
const { NsisUpdater } = require(path.resolve(__dirname, "../../../../../node_modules/electron-updater"));

const [scratch, mode] = process.argv.slice(-2);
const outFile = path.join(scratch, `order-${mode}.json`);
app.setPath("userData", path.join(scratch, "userData"));
const order = [];
const save = () => fs.writeFileSync(outFile, JSON.stringify(order, null, 1));

app.whenReady().then(() => {
  const missing = path.join(scratch, "no-such-installer.exe");
  const updater = new NsisUpdater();
  const line = (level) => (message) => {
    order.push(`${level} ${String(message).split("\n")[0]}`);
    save();
  };
  updater.logger = { info: line("info"), warn: line("warn"), error: line("error"), debug() {} };
  updater.on("error", (e) => {
    order.push(`event error ${e.message}`);
    save();
  });
  // A downloaded update, as the download leaves it.
  Object.defineProperty(updater, "installerPath", { get: () => missing });
  updater.downloadedUpdateHelper = {
    downloadedFileInfo: { isAdminRightsRequired: mode === "admin" },
    file: missing,
    packageFile: null,
  };
  for (const [emitter, name] of [
    [autoUpdater, "before-quit-for-update"],
    [app, "before-quit"],
    [app, "will-quit"],
  ]) {
    emitter.on(name, () => {
      order.push(name);
      save();
    });
  }
  app.on("quit", (_e, code) => {
    order.push(`quit ${code}`);
    save();
  });
  updater.quitAndInstall(false, true);
  order.push("quitAndInstall returned");
  save();
  setTimeout(() => app.exit(0), 10000);
});
