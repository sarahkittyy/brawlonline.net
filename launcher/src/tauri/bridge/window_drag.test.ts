// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";

import { dragsWindow } from "./window_drag";

// What the app puts in the page before the bridge (host.ts reads them as it loads).
vi.hoisted(() => {
  Object.assign(window, { __TAURI_INTERNALS__: {}, __PPO_BRIDGE_START__: { platform: "darwin" } });
});

function box(element: Element, top: number, height: number): void {
  element.getBoundingClientRect = () => ({ left: 0, right: 800, top, bottom: top + height } as DOMRect);
}

function press(target: Element, clientX: number, clientY: number): MouseEvent {
  const event = new MouseEvent("mousedown", { clientX, clientY, bubbles: true });
  Object.defineProperty(event, "target", { value: target });
  return event;
}

describe("dragsWindow", () => {
  afterEach(() => {
    document.body.innerHTML = "";
  });

  it("drags on a marked element's own space, not its children's", () => {
    document.body.innerHTML = `<aside><div id="logo-row" data-window-drag=""><button id="logo">Logo</button></div><div id="spacer" data-window-drag=""></div><nav id="nav"></nav></aside>`;
    expect(dragsWindow(press(document.getElementById("logo-row")!, 10, 10))).toBe(true);
    expect(dragsWindow(press(document.getElementById("spacer")!, 10, 300))).toBe(true);
    expect(dragsWindow(press(document.getElementById("logo")!, 10, 10))).toBe(false);
    expect(dragsWindow(press(document.getElementById("nav")!, 10, 100))).toBe(false);
  });

  it("drags inside a strip's box over what comes before it, not under what comes after", () => {
    document.body.innerHTML = `<div id="shell"><main id="page"><h1 id="title">Play</h1></main><div id="strip" data-window-drag="strip"></div><div id="chat"></div></div><div id="dialog"></div>`;
    box(document.getElementById("strip")!, 0, 16);
    const title = document.getElementById("title")!;
    // The page under the strip, and the shell's own background.
    expect(dragsWindow(press(title, 100, 8))).toBe(true);
    expect(dragsWindow(press(document.getElementById("shell")!, 100, 8))).toBe(true);
    // Below the strip.
    expect(dragsWindow(press(title, 100, 30))).toBe(false);
    // The chat's windows and dialogs come after it: theirs.
    expect(dragsWindow(press(document.getElementById("chat")!, 100, 8))).toBe(false);
    expect(dragsWindow(press(document.getElementById("dialog")!, 100, 8))).toBe(false);
  });
});
