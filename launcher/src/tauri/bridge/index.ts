/**
 * The Tauri launcher's page bridge: the script that Electron ran as the window's preload
 * (src/main/preload.ts), built for the page itself. The Rust side puts it in front of the page's own
 * scripts (src-tauri/app/src/window.rs), so `window.electron` is there when renderer.js starts, as
 * it was under Electron.
 *
 * The preload's code is not changed: webpack.config.tauri.bridge.ts points its imports of
 * "electron", "electron-log", "fs-extra" and "path" at the stand-ins in this folder.
 */
import { electronLogPreload } from "./electron_log_preload";
import { likeElectron } from "./like_electron";
import { watchZoomWheel } from "./zoom_wheel";

// Node's `process`, where the shared code reads it: utils/ipc.ts picks the page's half of each
// endpoint by process.type, electron-log's preload asks process.contextIsolated.
const globals = window as unknown as { process?: Record<string, unknown> };
const hadProcess = "process" in globals;
globals.process = { ...(globals.process ?? {}), type: "renderer", contextIsolated: true };

// electron-log's own preload, which log.initialize() in the main process added to the session: it
// runs before the window's preload (Electron's session preloads come first).
electronLogPreload();

// eslint-disable-next-line @typescript-eslint/no-var-requires
require("../../main/preload");

watchZoomWheel();
likeElectron();

// The page had no `process` under Electron (context isolation): none is left behind.
if (!hadProcess) {
  delete globals.process;
}

// Nor anything else of the bridge's that a page script could list: what the Rust side handed over
// is read by now, and Tauri's own objects (which its calls need at their names) are kept out of
// `Object.keys(window)` and `for ... in window`, where Electron's page had `electron` and
// `__electronLog` only.
delete (window as unknown as Record<string, unknown>).__PPO_BRIDGE_START__;
for (const name of Object.getOwnPropertyNames(window)) {
  if (name.startsWith("__TAURI")) {
    const descriptor = Object.getOwnPropertyDescriptor(window, name);
    if (descriptor?.configurable && descriptor.enumerable) {
      Object.defineProperty(window, name, { ...descriptor, enumerable: false });
    }
  }
}
