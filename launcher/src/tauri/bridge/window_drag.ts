/**
 * macOS: a press on the page's empty space drags the window (bug report #778). The window has no
 * title bar there; the page marks that space with `data-window-drag`, and the app starts the window's drag
 * (src-tauri/app/src/mac/window_drag.rs); a double click there is a title bar's (zoom, by the
 * system's setting). Elsewhere the window keeps its title bar: nothing.
 *
 * Not with `-webkit-app-region`: WebKit has none, and Chromium tells the browser process of every
 * element that has it, again in each frame that moves one. With every element `no-drag` (as under
 * Electron) that was 400 KB a frame in a long Replays list: scrolling lagged, and the page hung.
 *
 * - `data-window-drag=""`: the element's own space, not its children's.
 * - `data-window-drag="strip"` (window_drag_strip.tsx, `pointer-events: none`): its whole box,
 *   over whatever came before it in the page, but not under what comes after (the chat's windows,
 *   dialogs).
 */
import { send, start } from "./host";

function inStrip(event: MouseEvent, target: Node): boolean {
  for (const strip of Array.from(document.querySelectorAll('[data-window-drag="strip"]'))) {
    const box = strip.getBoundingClientRect();
    const inside =
      event.clientX >= box.left && event.clientX < box.right && event.clientY >= box.top && event.clientY < box.bottom;
    if (inside && !(strip.compareDocumentPosition(target) & Node.DOCUMENT_POSITION_FOLLOWING)) {
      return true;
    }
  }
  return false;
}

/** Whether a press at `event` falls on space that drags the window. */
export function dragsWindow(event: MouseEvent): boolean {
  const target = event.target;
  if (!(target instanceof Element)) {
    return false;
  }
  const own = target.getAttribute("data-window-drag");
  return own === "" || own === "strip" || inStrip(event, target);
}

export function watchWindowDrag(): void {
  if (start.platform !== "darwin") {
    return;
  }
  window.addEventListener(
    "mousedown",
    (event) => {
      // The left button alone (Control with a click is the right button's on macOS).
      if (event.button !== 0 || event.ctrlKey || !dragsWindow(event)) {
        return;
      }
      send(event.detail === 2 ? "ppo:windowDoubleClick" : "ppo:windowDrag");
    },
    { capture: true },
  );
}
