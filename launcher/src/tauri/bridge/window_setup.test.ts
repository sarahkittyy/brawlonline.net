// @vitest-environment jsdom
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

const sent = vi.hoisted(() => [] as [string, unknown[]][]);

vi.mock("./host", () => ({
  on: vi.fn(),
  send: (channel: string, ...args: unknown[]) => sent.push([channel, args]),
  sendSync: vi.fn(() => ({ x: 0, y: 0, width: 800, height: 600 })),
  start: { platform: "linux" },
}));

import { setUpWindow } from "./window_setup";

const ALT = 18;
const TAB = 9;

function key(type: "keydown" | "keyup", keyCode: number, altKey: boolean): void {
  window.dispatchEvent(new KeyboardEvent(type, { keyCode, altKey, bubbles: true }));
}

/** The keys told as Alt alone (what opens the menu bar). */
async function menuKeys(): Promise<unknown[]> {
  await new Promise((resolve) => setTimeout(resolve, 0));
  return sent
    .filter(([channel, args]) => channel === "ppo:menuKey" && (args[0] as { altAlone: boolean }).altAlone)
    .map(([, args]) => args[0]);
}

describe("the menu's keys after the page", () => {
  let focused = true;
  beforeAll(() => {
    vi.spyOn(document, "hasFocus").mockImplementation(() => focused);
    setUpWindow();
  });
  beforeEach(() => {
    sent.length = 0;
    focused = true;
  });

  it("tells of Alt pressed and let go alone", async () => {
    key("keydown", ALT, true);
    key("keyup", ALT, false);
    expect(await menuKeys()).toEqual([expect.objectContaining({ keyCode: ALT, altAlone: true })]);
  });

  it("does not when another key came between (told as itself, not Alt alone)", async () => {
    key("keydown", ALT, true);
    key("keydown", TAB, true);
    key("keyup", ALT, false);
    expect(await menuKeys()).toEqual([]);
  });

  it("does not after the window lost the keyboard: Alt+Tab whose Tab the desktop took (bug report #811)", async () => {
    key("keydown", ALT, true);
    await menuKeys();
    window.dispatchEvent(new FocusEvent("blur"));
    key("keyup", ALT, false);
    expect(await menuKeys()).toEqual([]);

    // Back in the window, Alt let go: the Alt that went down before the window left is forgotten.
    key("keydown", ALT, true);
    await menuKeys();
    window.dispatchEvent(new FocusEvent("blur"));
    window.dispatchEvent(new FocusEvent("focus"));
    key("keyup", ALT, false);
    expect(await menuKeys()).toEqual([]);
  });

  it("does not when Alt is let go as the window loses the keyboard", async () => {
    key("keydown", ALT, true);
    key("keyup", ALT, false);
    focused = false;
    expect(await menuKeys()).toEqual([]);
  });
});
