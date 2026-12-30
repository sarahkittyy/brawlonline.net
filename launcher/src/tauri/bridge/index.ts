/**
 * The page's bridge: one script (dist/tauri/bridge.js) that the app puts in front of the page's own
 * scripts (src-tauri/app/src/window.rs), so that `window.launcher` is there when renderer.js starts.
 * It gives the page its API (main/preload.ts) and the page's log its line to main.log
 * (page_log.ts), routes their calls to the app (host.ts), and sets up the window (window_setup.ts,
 * zoom_wheel.ts, window_drag.ts, file_drops.ts).
 */
import { watchFileDrops } from "./file_drops";
import { connectPageLog } from "./page_log";
import { watchWindowDrag } from "./window_drag";
import { setUpWindow } from "./window_setup";
import { watchZoomWheel } from "./zoom_wheel";

connectPageLog();

// eslint-disable-next-line @typescript-eslint/no-var-requires
require("../../main/preload");

watchZoomWheel();
watchWindowDrag();
watchFileDrops();
setUpWindow();

// Nothing else of the bridge's is left where a page script could list it: what the app handed over
// is read by now, and Tauri's own objects (which its calls need at their names) are kept out of
// `Object.keys(window)` and `for ... in window`, which list only `launcher` and `__electronLog`.
delete (window as unknown as Record<string, unknown>).__PPO_BRIDGE_START__;
for (const name of Object.getOwnPropertyNames(window)) {
  if (name.startsWith("__TAURI")) {
    const descriptor = Object.getOwnPropertyDescriptor(window, name);
    if (descriptor?.configurable && descriptor.enumerable) {
      Object.defineProperty(window, name, { ...descriptor, enumerable: false });
    }
  }
}
