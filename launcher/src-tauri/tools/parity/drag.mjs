// A file dragged out of one launcher's page (its `onDragStart`) and dropped on the other's, with
// the real mouse, both ways: what the page that takes the drop is given.
//
//   node drag.mjs <tauri pid> <electron pid> <file>
//
// Ports as parity.mjs. Windows only (winput.ps1). The two windows must not cover each other; the
// mouse is taken for about two seconds each way.
import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { connect } from "./cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const [tauriPid, electronPid, file] = process.argv.slice(2);
const shells = {
  tauri: { port: Number(process.env.PARITY_TAURI_PORT || 9333), pid: Number(tauriPid) },
  electron: { port: Number(process.env.PARITY_ELECTRON_PORT || 9334), pid: Number(electronPid) },
};
const winput = (command) =>
  spawnSync("powershell", ["-NoProfile", "-File", path.join(here, "winput.ps1")], { input: `${command}\nquit\n`, encoding: "utf8" }).stdout;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const results = {};
for (const [from, to] of [
  ["electron", "tauri"],
  ["tauri", "electron"],
]) {
  const source = await connect(shells[from].port);
  const target = await connect(shells[to].port);
  // A square at the page's top left that starts the drag as the Replays list does (use_file_drag.ts).
  await source.evaluate(`(() => {
    document.getElementById("ppo-drag")?.remove();
    const box = document.createElement("div");
    box.id = "ppo-drag";
    box.draggable = true;
    box.style.cssText = "position:fixed;left:300px;top:300px;width:80px;height:80px;background:#08f;z-index:99999;-webkit-user-drag:element;-webkit-app-region:no-drag";
    box.addEventListener("dragstart", (e) => { window.__ppoAfter.push("dragstart"); e.preventDefault(); window.electron.common.onDragStart([${JSON.stringify(file)}]); });
    window.__ppoAfter = [];
    for (const type of ["dragend", "mousedown", "mouseup", "mousemove"]) addEventListener(type, (e) => { if (type !== "mousemove" || window.__ppoAfter.at(-1) !== "mousemove") window.__ppoAfter.push(type + (type === "mousedown" ? " on " + (e.target.id || e.target.tagName) + " at " + e.clientX + "," + e.clientY : "")); }, true);
    document.body.append(box);
    return 1;
  })()`);
  await target.evaluate(`(() => {
    window.__ppoDrop = [];
    const note = (e) => window.__ppoDrop.push(e.type);
    addEventListener("dragenter", note, true);
    addEventListener("dragover", (e) => { e.preventDefault(); if (window.__ppoDrop.at(-1) !== "dragover") note(e); }, true);
    addEventListener("drop", (e) => {
      e.preventDefault();
      window.__ppoDrop.push({ drop: [...e.dataTransfer.files].map((f) => [f.name, f.size, window.electron.utils.getFilePath(f)]), types: [...e.dataTransfer.types], effect: e.dataTransfer.effectAllowed });
    }, { capture: true, once: true });
    return 1;
  })()`);
  winput(`drag ${shells[from].pid} 340 340 ${shells[to].pid} 700 400`);
  await sleep(1200);
  results[`${from} to ${to}`] = { taken: await target.evaluate("window.__ppoDrop"), sourceAfter: await source.evaluate("window.__ppoAfter") };
  await source.evaluate(`document.getElementById("ppo-drag")?.remove()`);
  source.close();
  target.close();
}
for (const [name, result] of Object.entries(results)) {
  console.log(name, JSON.stringify(result));
}
