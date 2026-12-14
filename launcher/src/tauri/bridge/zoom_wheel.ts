/**
 * Ctrl with the mouse wheel changes the Interface Size setting (main/interface_zoom.ts
 * `zoom-changed`). Electron told its main process of such a turn; a web view zooms the page itself
 * or (as set up here: src-tauri/app/src/webview_windows.rs) does nothing, so the page's bridge tells
 * the Rust side.
 *
 * As Chromium decides it (content/browser/web_contents `HandleWheelEvent`): only a turn the page
 * itself did not take (`preventDefault`), whole notches (a smooth wheel's parts are added up), and
 * not on macOS, where Ctrl with the wheel is the system's own zoom. The Rust side drops a pinch on a
 * touchpad, which a page also sees as a wheel turn with Ctrl.
 */
import { send, start } from "./host";

const NOTCH = 120;

export function watchZoomWheel(): void {
  if (start.platform === "darwin") {
    return;
  }
  let remainder = 0;
  window.addEventListener(
    "wheel",
    (event) => {
      const turned = (event as WheelEvent & { wheelDeltaY?: number }).wheelDeltaY ?? -event.deltaY;
      if (!event.ctrlKey || !turned) {
        return;
      }
      // After the page's own listeners have had it.
      setTimeout(() => {
        if (event.defaultPrevented) {
          return;
        }
        remainder += turned / NOTCH;
        const whole = Math.round(remainder);
        remainder -= whole;
        if (whole !== 0) {
          send("ppo:zoomWheel", [whole > 0]);
        }
      }, 0);
    },
    { capture: true, passive: true },
  );
}
