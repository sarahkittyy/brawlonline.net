import { describe, expect, it } from "vitest";

import { SLOW_FRAMES_QUIET_MS, slowFrameOf, SlowFrameTally } from "./slow_frames";

describe("slow_frames", () => {
  it("logs nothing while the slow frames stay under a second in the window", () => {
    const tally = new SlowFrameTally();
    for (let i = 0; i < 9; i++) {
      tally.add({ duration: 100 });
    }
    expect(tally.close(10_000, "#/home")).toBeNull();
  });

  it("logs the window's slow frames and the longest one's parts", () => {
    const tally = new SlowFrameTally();
    for (let i = 0; i < 10; i++) {
      tally.add({ duration: 90 });
    }
    tally.add({
      duration: 240,
      styleAndLayout: 180,
      script: { name: "ResizeObserver.callback in renderer.js", duration: 40 },
    });
    expect(tally.close(10_000, "#/home/spectate")).toBe(
      "The window drew slowly on #/home/spectate: 11 frames over 50 ms in 10 s (1140 ms in all), the longest 240 ms: " +
        "style and layout 180 ms, script 40 ms (ResizeObserver.callback in renderer.js)",
    );
  });

  it("logs once a minute at most and counts the windows left out", () => {
    const tally = new SlowFrameTally();
    const slowWindow = () => tally.add({ duration: 1200 });
    slowWindow();
    expect(tally.close(10_000, "#/a")).not.toBeNull();
    slowWindow();
    expect(tally.close(20_000, "#/a")).toBeNull();
    slowWindow();
    expect(tally.close(30_000, "#/a")).toBeNull();
    slowWindow();
    expect(tally.close(10_000 + SLOW_FRAMES_QUIET_MS, "#/a")).toMatch(/; 2 more such 10 s since the last line$/);
  });

  it("reads a long animation frame's style and layout and its longest script", () => {
    const frame = slowFrameOf({
      name: "long-animation-frame",
      entryType: "long-animation-frame",
      startTime: 1000,
      duration: 120,
      styleAndLayoutStart: 1050,
      scripts: [
        { duration: 10, invoker: "TimerHandler:setInterval", sourceURL: "app://launcher/renderer.js?x=1" },
        { duration: 40, invoker: "", sourceFunctionName: "check", sourceURL: "app://launcher/renderer.js" },
      ],
      toJSON: () => ({}),
    } as any);
    expect(frame).toEqual({
      duration: 120,
      styleAndLayout: 70,
      script: { name: "check in renderer.js", duration: 40 },
    });
  });

  it("takes a long task as its duration alone", () => {
    expect(
      slowFrameOf({ name: "self", entryType: "longtask", startTime: 5, duration: 75, toJSON: () => ({}) } as any),
    ).toEqual({
      duration: 75,
    });
  });
});
