// The same file dialog asked for from both launchers' pages (`showOpenDialog`): the dialog's
// window (its title, its size, whether it belongs to the launcher's window), and the page's answer
// when it is closed.
//
//   node dialog.mjs <tauri pid> <electron pid> '<OpenDialogOptions as JSON>'
//
// Ports as parity.mjs. Windows only (winput.ps1).
import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { connect } from "./cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const [tauriPid, electronPid, options] = process.argv.slice(2);
const shells = {
  electron: { port: Number(process.env.PARITY_ELECTRON_PORT || 9334), pid: Number(electronPid) },
  tauri: { port: Number(process.env.PARITY_TAURI_PORT || 9333), pid: Number(tauriPid) },
};
const winput = (command) =>
  spawnSync("powershell", ["-NoProfile", "-File", path.join(here, "winput.ps1")], { input: `${command}\nquit\n`, encoding: "utf8" })
    .stdout.trim()
    .split("\n")
    .map((line) => JSON.parse(line));
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const answers = {};
for (const [shell, { port, pid }] of Object.entries(shells)) {
  const page = await connect(port);
  await page.evaluate(
    `(window.__ppoDialog = undefined, window.electron.common.showOpenDialog(${JSON.stringify(JSON.parse(options))}).then((r) => (window.__ppoDialog = r), (e) => (window.__ppoDialog = { threw: String(e) })), 1)`,
  );
  await sleep(2500);
  const [windows] = winput(`windows ${pid}`);
  const dialogs = windows.filter((w) => w.class === "#32770").map((w) => ({ title: w.title, size: [w.rect[2], w.rect[3]], owned: w.owner !== 0 }));
  winput(`closedialogs ${pid}`);
  await sleep(1200);
  answers[shell] = JSON.stringify({ dialogs, answer: await page.evaluate("window.__ppoDialog") });
  page.close();
}
if (answers.electron === answers.tauri) {
  console.log(`same      ${answers.tauri}`);
} else {
  console.log(`DIFFERENT\n   electron ${answers.electron}\n   tauri    ${answers.tauri}`);
  process.exitCode = 1;
}
