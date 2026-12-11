import { EventEmitter } from "events";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { WatchedWindow } from "./hang_watch";
import { pageStack, watchChildProcesses, watchMainLoop, watchWindow } from "./hang_watch";

class FakeContents extends EventEmitter {
  mainFrame: { collectJavaScriptCallStack?: () => Promise<string | void> } | null = null;
}

const fakeWindow = (contents: FakeContents, state = { visible: true, minimized: false, focused: true }) =>
  ({
    webContents: contents,
    isVisible: () => state.visible,
    isMinimized: () => state.minimized,
    isFocused: () => state.focused,
  } as WatchedWindow);

const flush = () => new Promise((resolve) => setImmediate(resolve));

describe("watchWindow", () => {
  it("logs the page freezing with its stack and how long until it answers again", async () => {
    const contents = new FakeContents();
    contents.mainFrame = {
      collectJavaScriptCallStack: async () => "Error\n    at loop (app://launcher/renderer.js:1:200)\n    at x",
    };
    const lines: string[] = [];
    let now = 1000;
    watchWindow(
      fakeWindow(contents),
      (m) => lines.push(m),
      () => now,
    );
    contents.emit("unresponsive");
    contents.emit("unresponsive");
    await flush();
    now += 42_500;
    contents.emit("responsive");
    contents.emit("responsive");
    expect(lines).toEqual([
      "The launcher's page stopped responding (window shown, focused)",
      "The launcher's page is stuck in: Error | at loop (app://launcher/renderer.js:1:200) | at x",
      "The launcher's page responds again after 42.5 s",
    ]);
  });

  it("says when no script runs and when the stack can't be read", async () => {
    vi.useFakeTimers();
    try {
      const contents = new FakeContents();
      contents.mainFrame = { collectJavaScriptCallStack: () => new Promise(() => undefined) };
      const lines: string[] = [];
      watchWindow(
        fakeWindow(contents, { visible: false, minimized: true, focused: false }),
        (m) => lines.push(m),
        () => 0,
        5000,
      );
      contents.emit("unresponsive");
      await vi.advanceTimersByTimeAsync(5000);
      contents.emit("render-process-gone", {}, { reason: "crashed", exitCode: -1073741819 });
      contents.mainFrame = { collectJavaScriptCallStack: async () => undefined };
      contents.emit("unresponsive");
      await vi.advanceTimersByTimeAsync(0);
      expect(lines).toEqual([
        "The launcher's page stopped responding (window hidden, minimized, not focused)",
        "The launcher's page: no JavaScript ran in 5 s (stuck outside scripts)",
        "The launcher's page process ended: crashed, exit code -1073741819",
        "The launcher's page stopped responding (window hidden, minimized, not focused)",
        "The launcher's page: its JavaScript stack could not be read",
      ]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("reads no stack without Electron's call", async () => {
    expect(await pageStack(new FakeContents())).toBeNull();
  });
});

describe("watchChildProcesses", () => {
  it("logs a process that ended badly, not one that closed", () => {
    const app = new EventEmitter();
    const lines: string[] = [];
    watchChildProcesses(app, (m) => lines.push(m));
    app.emit("child-process-gone", {}, { type: "GPU", reason: "crashed", exitCode: 34 });
    app.emit("child-process-gone", {}, { type: "Utility", name: "Network Service", reason: "clean-exit", exitCode: 0 });
    app.emit("child-process-gone", {}, { type: "Utility", name: "Audio Service", reason: "killed", exitCode: 1 });
    expect(lines).toEqual([
      "The launcher's GPU process ended: crashed, exit code 34",
      "The launcher's Utility (Audio Service) process ended: killed, exit code 1",
    ]);
  });
});

describe("watchMainLoop", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("logs the main process running nothing for a while", () => {
    let now = 0;
    const lines: string[] = [];
    const stop = watchMainLoop((m) => lines.push(m), { everyMs: 1000, logOverMs: 3000, now: () => now });
    now = 1000;
    vi.advanceTimersByTime(1000);
    now = 3500; // 1.5 s late: not logged
    vi.advanceTimersByTime(1000);
    now = 11_500; // 7 s late
    vi.advanceTimersByTime(1000);
    stop();
    expect(lines).toEqual(["The launcher's main process ran nothing for 7.0 s (busy, or the computer slept)"]);
  });
});
