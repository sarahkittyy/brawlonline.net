// Real keys, clicks and wheel turns in both launchers' windows, and what each did, compared.
// For what a page script cannot press: the browser's own keys, the menu bar, the right-click menu.
//
//   node input.mjs <tauri pid> <electron pid> [step names...]
//
// Ports as parity.mjs (PARITY_TAURI_PORT, PARITY_ELECTRON_PORT). Windows only (winput.ps1). The
// two windows must not cover each other. It takes the keyboard and mouse while it runs (about a
// second per step and launcher).
//
// Per step it records: the keydown, wheel and contextmenu events the page saw, whether the page
// was loaded again, its address, zoom and size, whether it is fullscreen, and the launcher's
// visible windows (their classes, whether the main one shows a menu bar, its size).
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { connect } from "./cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const [tauriPid, electronPid, ...only] = process.argv.slice(2);
const ports = {
  tauri: Number(process.env.PARITY_TAURI_PORT || 9333),
  electron: Number(process.env.PARITY_ELECTRON_PORT || 9334),
};
const pids = { tauri: Number(tauriPid), electron: Number(electronPid) };

// [name, input, what puts the window back]. Inputs are winput.ps1 commands without the pid.
const STEPS = [
  ["F5", "keys f5"],
  ["Ctrl+R", "keys ctrl+r"],
  ["Ctrl+Shift+R", "keys ctrl+shift+r"],
  ["Ctrl+P", "keys ctrl+p", "keys esc"],
  ["Ctrl+F", "keys ctrl+f", "keys esc"],
  ["F3", "keys f3", "keys esc"],
  ["Ctrl+G", "keys ctrl+g", "keys esc"],
  ["Ctrl+J", "keys ctrl+j", "keys esc"],
  ["Ctrl+U", "keys ctrl+u"],
  ["Ctrl+H", "keys ctrl+h"],
  ["Ctrl+S", "keys ctrl+s", "keys esc"],
  ["Ctrl+N", "keys ctrl+n"],
  ["Ctrl+T", "keys ctrl+t"],
  ["F12", "keys f12"],
  ["Ctrl+Shift+I", "keys ctrl+shift+i"],
  ["Ctrl+Shift+J", "keys ctrl+shift+j"],
  ["Ctrl+Shift+C", "keys ctrl+shift+c"],
  ["F7", "keys f7", "keys esc"],
  ["Alt+Left", "keys alt+left"],
  ["Alt+Right", "keys alt+right"],
  ["BrowserBack key", "keys browserback"],
  ["mouse back button", "click 600 400 back"],
  ["Ctrl+=", "keys ctrl+=", "keys ctrl+0"],
  ["Ctrl+Shift+=", "keys ctrl+shift+=", "keys ctrl+0"],
  ["Ctrl+-", "keys ctrl+-", "keys ctrl+0"],
  ["Ctrl+Shift+-", "keys ctrl+shift+-", "keys ctrl+0"],
  ["Ctrl+0", "keys ctrl+0"],
  ["Ctrl+Shift+0", "keys ctrl+shift+0"],
  ["Ctrl+Alt+=", "keys ctrl+alt+=", "keys ctrl+0"],
  ["Ctrl+wheel up", "wheel 600 400 1 ctrl", "keys ctrl+0"],
  ["Ctrl+wheel down", "wheel 600 400 -1 ctrl", "keys ctrl+0"],
  ["wheel", "wheel 600 400 -1"],
  ["F11", "keys f11", "keys f11"],
  ["Alt", "keys alt", "keys esc"],
  ["Alt, Alt", "keys alt;keys alt"],
  ["Alt+F", "keys alt+f", "keys esc;keys esc"],
  ["Alt+V", "keys alt+v", "keys esc;keys esc"],
  ["Alt+W", "keys alt+w", "keys esc;keys esc"],
  ["Alt+X", "keys alt+x", "keys esc"],
  ["Alt+F, Enter", "keys alt+f;keys enter", "closedialogs"],
  ["Alt, Right, Down, Esc, Esc", "keys alt;keys right;keys down;keys esc;keys esc"],
  ["F10", "keys f10", "keys esc"],
  ["right click", "click 600 400 right", "keys esc"],
  ["Ctrl+O", "keys ctrl+o", "closedialogs"],
  // The same keys while the page prevents every keydown: what the menu still does.
  ["F11 prevented", "keys f11", "keys f11"],
  ["Ctrl+O prevented", "keys ctrl+o", "closedialogs"],
  ["Ctrl+= prevented", "keys ctrl+=", "keys ctrl+0"],
  ["Ctrl+R prevented", "keys ctrl+r"],
  ["F5 prevented", "keys f5"],
  ["F12 prevented", "keys f12"],
  ["Alt+F prevented", "keys alt+f", "keys esc;keys esc"],
];

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function startInput() {
  const child = spawn("powershell", ["-NoProfile", "-File", path.join(here, "winput.ps1")], { stdio: ["pipe", "pipe", "inherit"] });
  let buffered = "";
  const waiting = [];
  child.stdout.setEncoding("utf8");
  child.stdout.on("data", (chunk) => {
    buffered += chunk;
    let end = buffered.indexOf("\n");
    while (end >= 0) {
      const line = buffered.slice(0, end).trim();
      buffered = buffered.slice(end + 1);
      if (line) {
        waiting.shift()?.(JSON.parse(line));
      }
      end = buffered.indexOf("\n");
    }
  });
  return {
    ask: (command) =>
      new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error(`${command}: no answer in 30 s`)), 30_000);
        waiting.push((answer) => {
          clearTimeout(timer);
          resolve(answer);
        });
        child.stdin.write(`${command}\n`);
      }),
    stop: () => child.stdin.write("quit\n"),
  };
}

const RECORD = (prevent) => `(() => {
  window.__ppoMark = true;
  window.__ppoSeen = [];
  window.__ppoPrevent = ${prevent};
  if (!window.__ppoRecording) {
    window.__ppoRecording = true;
    const mods = (e) => (e.ctrlKey ? "C" : "") + (e.altKey ? "A" : "") + (e.shiftKey ? "S" : "");
    addEventListener("keydown", (e) => {
      window.__ppoSeen.push("key " + mods(e) + " " + e.key);
      if (window.__ppoPrevent) e.preventDefault();
    }, true);
    addEventListener("wheel", (e) => window.__ppoSeen.push("wheel " + mods(e) + " " + Math.sign(e.deltaY)), true);
    addEventListener("contextmenu", () => window.__ppoSeen.push("contextmenu"), true);
    addEventListener("mouseup", (e) => e.button > 2 && window.__ppoSeen.push("mouse button " + e.button), true);
  }
  return true;
})()`;

const STATE = `({
  loadedAgain: window.__ppoMark !== true,
  seen: window.__ppoSeen ?? [],
  address: location.href,
  zoom: devicePixelRatio,
  page: [innerWidth, innerHeight],
  fullscreen: matchMedia("(display-mode: fullscreen)").matches,
  focused: document.hasFocus(),
})`;

async function evaluate(shell, expression) {
  // The page may be loading again: a few tries.
  for (let attempt = 0; ; attempt++) {
    let page;
    try {
      page = await connect(ports[shell]);
      return await page.evaluate(expression);
    } catch (err) {
      if (attempt >= 8) {
        return { failed: String(err.message ?? err) };
      }
      await sleep(500);
    } finally {
      page?.close();
    }
  }
}

async function windowsOf(input, shell) {
  const all = await input.ask(`windows ${pids[shell]}`);
  const real = all.filter((w) => !/IME|PseudoConsole|Thread Event Target|Electron_NotifyIcon|Base_PowerMessage/.test(w.class) && w.rect[2] > 16);
  const main = real.find((w) => /Tauri Window|Chrome_WidgetWin_1/.test(w.class) && w.owner === 0 && w.title);
  return {
    // Chromium's own popups are drawn by it; the system's (#32768 menu, #32770 dialog) by Windows.
    others: real.filter((w) => w !== main).map((w) => (/^#327/.test(w.class) ? w.class : "window")).sort(),
    mainSize: main ? [main.rect[2], main.rect[3]] : null,
    mainClient: main?.client ?? null,
    menuBar: main?.menu ?? null,
    maximized: main?.maximized ?? null,
  };
}

async function run(input, shell, [name, action, undo]) {
  await input.ask(`focus ${pids[shell]}`);
  await evaluate(shell, RECORD(name.endsWith(" prevented")));
  for (const part of action.split(";")) {
    const [verb, ...rest] = part.split(" ");
    await input.ask(`${verb} ${pids[shell]} ${rest.join(" ")}`);
    await sleep(350);
  }
  await sleep(700);
  const windows = await windowsOf(input, shell);
  const state = await evaluate(shell, STATE);
  for (const part of (undo ?? "").split(";").filter(Boolean)) {
    const [verb, ...rest] = part.split(" ");
    await input.ask(`${verb} ${pids[shell]} ${rest.join(" ")}`);
    await sleep(500);
  }
  if (state.loadedAgain) {
    await sleep(2500);
  } else {
    await evaluate(shell, "window.__ppoPrevent = false");
  }
  return { name, ...state, ...windows };
}

const input = startInput();
const steps = only.length ? STEPS.filter(([name]) => only.includes(name)) : STEPS;
let different = 0;
for (const step of steps) {
  const electron = await run(input, "electron", step);
  const tauri = await run(input, "tauri", step);
  const [a, b] = [JSON.stringify(electron), JSON.stringify(tauri)];
  if (a === b) {
    console.log(`same      ${step[0]}: ${a.slice(a.indexOf(",") + 1, -1)}`);
  } else {
    different++;
    console.log(`DIFFERENT ${step[0]}`);
    for (const key of Object.keys(electron)) {
      if (JSON.stringify(electron[key]) !== JSON.stringify(tauri[key])) {
        console.log(`   ${key}: electron ${JSON.stringify(electron[key])} | tauri ${JSON.stringify(tauri[key])}`);
      }
    }
  }
}
input.stop();
process.exitCode = different ? 1 : 0;
