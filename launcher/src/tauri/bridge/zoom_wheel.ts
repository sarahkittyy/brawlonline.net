/**
 * Ctrl with the mouse wheel changes the Interface Size setting (common/interface_zoom.ts). The web
 * view does not zoom the page itself (src-tauri/app/src/webview_windows.rs), so the bridge tells
 * the app of each turn.
 *
 * Only a turn the page itself did not take (`preventDefault`), in whole notches (a smooth wheel's
 * parts are added up), and not on macOS, where Ctrl with the wheel is the system's own zoom. The app
 * drops a pinch on a touchpad, which a page also sees as a wheel turn with Ctrl.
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
          send("ppo:zoomWheel", whole > 0);
        }
      }, 0);
    },
    { capture: true, passive: true },
  );
}
