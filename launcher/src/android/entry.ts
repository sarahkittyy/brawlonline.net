// entry.ts - the Android WebView bundle's first module (ANDROID.md): the desktop preload, run in the page itself,
// puts `window.electron` in place (its `electron` import is src/android/electron_shim.ts), the main-process modules
// that run in the page register their handlers (main.ts), then the renderer starts.
import "./process_polyfill";
import "../main/preload";
import "./main";

import { ipcRenderer } from "./electron_shim";
import { setupViewport } from "./viewport";

setupViewport(ipcRenderer.sendSync("getAppSettingsSync")?.settings?.interfaceZoom);
