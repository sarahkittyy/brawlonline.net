/* eslint-disable */
/**
 * What the launcher's own Electron reports about this PC, for tests/electron_live.rs to compare the
 * Rust answers with: the folders of app.getPath, the locale, the system's release, and what
 * app.setAsDefaultProtocolClient writes to the registry.
 *
 *   electron.exe electron_app.probe.js <scratch folder> <out file> [<scheme to register, or -> [<scheme to check>]]
 *
 * Nothing is written outside the scratch folder, but for the scheme to register (the caller gives a
 * name made for the test and deletes its key).
 */
const { app } = require("electron");
const fs = require("fs");
const path = require("path");

const [scratch, outFile, setScheme, checkScheme] = process.argv.slice(2);
const out = {};
const get = (name) => {
  try {
    return app.getPath(name);
  } catch (e) {
    return `ERROR ${e.message}`;
  }
};

out.execPath = process.execPath;
out.resourcesPath = process.resourcesPath;
out.cwd = process.cwd();
out.isPackaged = app.isPackaged;
out.paths = {};
for (const name of ["home", "appData", "temp", "exe", "desktop", "documents", "downloads", "videos"]) {
  out.paths[name] = get(name);
}

// From here on the profile is in the scratch folder: userData follows appData and the name.
app.setPath("appData", path.join(scratch, "appData"));
app.setName("PPO Probe-dev");
const expectedUserData = path.join(scratch, "appData", "PPO Probe-dev");
out.name = app.getName();
out.userDataExistsBeforeGet = fs.existsSync(expectedUserData);
out.userData = get("userData");
out.userDataExistsAfterGet = fs.existsSync(expectedUserData);
out.logsExistsBeforeGet = fs.existsSync(path.join(expectedUserData, "logs"));
out.logs = get("logs");
out.logsExistsAfterGet = fs.existsSync(path.join(expectedUserData, "logs"));
out.localeBeforeReady = app.getLocale();

if (setScheme && setScheme !== "-") {
  out.isDefaultBeforeSet = app.isDefaultProtocolClient(setScheme);
  out.setResult = app.setAsDefaultProtocolClient(setScheme);
  out.isDefaultAfterSet = app.isDefaultProtocolClient(setScheme);
}
if (checkScheme) {
  out.isDefaultOfChecked = app.isDefaultProtocolClient(checkScheme);
}

app.whenReady().then(() => {
  out.locale = app.getLocale();
  out.systemLocale = app.getSystemLocale();
  out.osRelease = require("os").release();
  out.platform = process.platform;
  out.arch = process.arch;
  fs.writeFileSync(outFile, JSON.stringify(out, null, 1));
  app.exit(0);
});
