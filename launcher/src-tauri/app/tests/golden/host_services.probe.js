/* eslint-disable */
/**
 * What Electron 34 answers for the calls the crates ask of the app (PORT_NOTES.md, "Host services
 * (22a)"), on this PC, for src/host/*.rs to be compared with. Nothing is opened: only paths that
 * do not exist are given to `shell`.
 *
 *   electron.exe host_services.probe.js answers <scratch folder> <out.json>
 *       shell.openPath, shell.trashItem and shell.openExternal on missing paths, the screens,
 *       app.getLocale, Date's text, os.cpus/totalmem, the GPU, and the hand-over window's
 *       properties (made hidden, never shown).
 *   electron.exe host_services.probe.js message-box <scratch folder> <out.json>
 *       dialog.showMessageBox with confirmAdoptGameFiles' options on a hidden window, and then the
 *       replay question's without one: the answer of each when closed from outside (the caller
 *       closes them, see PORT_NOTES.md).
 *   electron.exe host_services.probe.js hand-over <scratch folder> <out.json>
 *       the hand-over window shown (showInactive) for 15 s with a page like transition_page.ts';
 *       its native handle goes to <out.json> at once, for the caller to read its styles.
 */
const { app, BrowserWindow, dialog, screen, shell } = require("electron");
const fs = require("fs");
const os = require("os");
const path = require("path");

const [mode, scratch, outFile] = process.argv.slice(2);
// The launcher's name in a run from the checkout: the default titles are the app's name.
app.setName("Brawl Online-dev");
app.setPath("userData", path.join(scratch, "userData"));
const out = {};
const settle = async (promise) => {
  try {
    return { resolved: await promise };
  } catch (err) {
    return { rejected: String(err), name: err && err.name, message: err && err.message };
  }
};
const write = () => fs.writeFileSync(outFile, JSON.stringify(out, null, 2) + "\n");

const handOverOptions = (place) => ({
  ...place,
  show: false,
  frame: false,
  resizable: false,
  movable: false,
  minimizable: false,
  maximizable: false,
  fullscreenable: false,
  focusable: false,
  skipTaskbar: true,
  alwaysOnTop: true,
  backgroundColor: "#171a2e",
  webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false, javascript: false },
});
const page = `<!doctype html><meta charset="utf-8"><body style="margin:0;background:#171a2e;color:#fff;font:14px system-ui">Player 2<br>Starting Brawlback...</body>`;
const dataUrl = `data:text/html;charset=utf-8,${encodeURIComponent(page)}`;

async function answers() {
  const missing = path.join(scratch, "no such folder", "no such file.txt");
  out.openPath = {
    missingFile: await shell.openPath(missing),
    missingFolder: await shell.openPath(path.join(scratch, "no such folder") + path.sep),
    relativeMissing: await shell.openPath("no-such-relative-path-7f3a"),
  };
  write();
  out.trashItem = {
    missingFile: await settle(shell.trashItem(missing)),
    relativeMissing: await settle(shell.trashItem("no-such-relative-path-7f3a")),
    empty: await settle(shell.trashItem("")),
  };
  write();
  out.openExternal = {
    notAUrl: await settle(shell.openExternal("not a url")),
  };
  write();
  out.locale = app.getLocale();
  out.dateString = new Date(Date.UTC(2026, 11, 14, 9, 11, 12)).toString();
  out.dateStringSummer = new Date(Date.UTC(2026, 6, 14, 9, 11, 12)).toString();
  out.cpus = { model: os.cpus()[0] && os.cpus()[0].model, count: os.cpus().length };
  out.totalmem = os.totalmem();
  out.release = os.release();
  out.arch = process.arch;
  out.runningUnderARM64Translation = app.runningUnderARM64Translation;
  out.versions = { electron: process.versions.electron, chrome: process.versions.chrome };
  out.gpuFeatureStatus = { ...app.getGPUFeatureStatus() };
  write();
  const cursor = screen.getCursorScreenPoint();
  out.cursorDisplayWorkArea = screen.getDisplayNearestPoint(cursor).workArea;
  write();
  out.farPointDisplay = screen.getDisplayNearestPoint({ x: -3000, y: 200 }).workArea;
  write();
  out.displays = screen.getAllDisplays().map((d) => ({
    id: d.id,
    bounds: d.bounds,
    workArea: d.workArea,
    size: d.size,
    scaleFactor: d.scaleFactor,
    displayFrequency: d.displayFrequency,
  }));
  write();
  const window = new BrowserWindow(handOverOptions({ width: 340, height: 92, x: 100, y: 120 }));
  window.setAlwaysOnTop(true, "screen-saver");
  window.setMenuBarVisibility(false);
  out.made = true;
  write();
  const before = window.getTitle();
  const loaded = await settle(window.loadURL(dataUrl));
  out.handOver = {
    titleBeforeLoad: before,
    loaded,
    title: window.getTitle(),
    bounds: window.getBounds(),
    contentBounds: window.getContentBounds(),
    visible: window.isVisible(),
    focusable: window.isFocusable(),
    alwaysOnTop: window.isAlwaysOnTop(),
    movable: window.isMovable(),
    resizable: window.isResizable(),
    menuBarVisible: window.isMenuBarVisible(),
  };
  window.destroy();
  out.handOver.afterDestroy = await settle(new BrowserWindow(handOverOptions({ width: 340, height: 92 })).loadURL(dataUrl).then(() => "loaded"));
  const doomed = new BrowserWindow(handOverOptions({ width: 340, height: 92 }));
  const loading = settle(doomed.loadURL(dataUrl));
  doomed.destroy();
  out.handOver.destroyedWhileLoading = await loading;
  write();
  out.gpuInfo = await app.getGPUInfo("basic").catch((e) => String(e));
}

async function messageBox() {
  const window = new BrowserWindow({ show: false, width: 400, height: 300 });
  out.adopt = await dialog.showMessageBox(window, {
    type: "question",
    buttons: ["Use these files", "Cancel"],
    defaultId: 0,
    cancelId: 1,
    message: "E:\\games already has game files.",
    detail: "Use them? The game files in D:\\old are deleted.",
  });
  write();
  out.replay = await dialog.showMessageBox({
    type: "question",
    buttons: ["Play anyway", "Cancel"],
    defaultId: 1,
    cancelId: 1,
    title: "Replay",
    message: "This replay may not play as it was played.",
    detail: "It was recorded with another version.\n\nPlay it anyway?",
  });
  window.destroy();
}

async function handOver() {
  const area = screen.getPrimaryDisplay().workArea;
  const window = new BrowserWindow(handOverOptions({ width: 340, height: 92, x: area.x + 40, y: area.y + 40 }));
  window.setAlwaysOnTop(true, "screen-saver");
  window.setMenuBarVisibility(false);
  window.once("ready-to-show", () => window.showInactive());
  await window.loadURL(dataUrl);
  out.hwnd = window.getNativeWindowHandle().readBigUInt64LE().toString();
  out.pid = process.pid;
  write();
  await new Promise((resolve) => setTimeout(resolve, 15000));
  window.destroy();
}

// (Destroying the last window would otherwise quit the app.)
app.on("window-all-closed", () => {});
app.whenReady().then(async () => {
  try {
    await { answers, "message-box": messageBox, "hand-over": handOver }[mode]();
  } catch (err) {
    out.error = String(err && err.stack);
  }
  write();
  app.exit(0);
});
