// viewport.ts - the page's size on a phone (ANDROID.md). The desktop window opens at 1280x750 and its UI is laid
// out for that; a phone's WebView is about 800x360 CSS pixels at its own scale. The viewport is set so the page is
// 720 CSS pixels tall (the phone's width for its aspect, about 1560 on a 19.5:9 screen), and Settings > Appearance's
// Interface zoom scales it as the desktop's zoom factor does. Held upright (the launcher turns with the phone), the
// page is the desktop window's narrowest (main/interface_zoom.ts MIN_WINDOW, 980), taller than any desktop's: the
// UI is laid out for a desktop's width, never a phone's.
import { ipcRenderer } from "./electron_shim";

const BASE_HEIGHT = 720;
const PORTRAIT_WIDTH = 980;
let zoom = 100;

function apply() {
  const w = Math.max(window.screen.width, window.screen.height);
  const h = Math.min(window.screen.width, window.screen.height);
  const portrait = window.innerHeight > window.innerWidth;
  const cssHeight = (BASE_HEIGHT * 100) / zoom;
  // Upright, a zoom above 100 % cannot narrow the page below the desktop's smallest window.
  const width = Math.round(
    portrait ? Math.max(PORTRAIT_WIDTH, (PORTRAIT_WIDTH * 100) / zoom) : (cssHeight * w) / h,
  );
  let meta = document.querySelector('meta[name="viewport"]') as HTMLMetaElement | null;
  if (!meta) {
    meta = document.createElement("meta");
    meta.name = "viewport";
    document.head.appendChild(meta);
  }
  meta.content = `width=${width}, user-scalable=no`;
}

export function setupViewport(initialZoom: number | undefined) {
  if (typeof initialZoom === "number" && initialZoom > 0) zoom = initialZoom;
  apply();
  window.addEventListener("resize", apply);
  ipcRenderer.on("settings_settingChanged", (_e: unknown, payload: { updates?: { key: string; value: unknown }[] }) => {
    const update = payload?.updates?.find((u) => u.key === "interfaceZoom");
    if (update && typeof update.value === "number" && update.value > 0) {
      zoom = update.value;
      apply();
    }
  });
}
