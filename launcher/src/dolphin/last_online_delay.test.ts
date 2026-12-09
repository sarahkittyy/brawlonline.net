import { describe, expect, it } from "vitest";

import { onlineDelayOf } from "./last_online_delay";

describe("onlineDelayOf", () => {
  it("reads the running online game's delay from game-status.json", () => {
    expect(onlineDelayOf({ state: "busy", inputDelay: { setting: 0, current: 2, offline: 1 } })).toBe(2);
    expect(onlineDelayOf({ state: "busy", inputDelay: { setting: -3, current: 0 } })).toBe(0);
  });

  it("is null outside an online game and for anything odd", () => {
    expect(onlineDelayOf({ state: "idle", inputDelay: { setting: 0, current: null } })).toBeNull();
    expect(onlineDelayOf({ state: "idle" })).toBeNull();
    expect(onlineDelayOf(null)).toBeNull();
    for (const current of [-1, 10, 1.5, "2"]) {
      expect(onlineDelayOf({ inputDelay: { current } })).toBeNull();
    }
  });
});
