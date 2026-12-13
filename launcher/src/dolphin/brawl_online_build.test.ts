import { describe, expect, it } from "vitest";

import { isBrawlOnlineDolphinVersion, isOlderReleaseDolphin, SILENT_DOLPHIN_VERSION } from "./brawl_online_build";

describe("isBrawlOnlineDolphinVersion", () => {
  it("accepts our releases and local builds", () => {
    expect(isBrawlOnlineDolphinVersion("0.1.77")).toBe(true);
    expect(isBrawlOnlineDolphinVersion("Project+ Dolphin f61c06a1")).toBe(true);
  });

  it("rejects Project+'s, Slippi's and stock Dolphin builds", () => {
    expect(isBrawlOnlineDolphinVersion("3.2.0")).toBe(false);
    expect(isBrawlOnlineDolphinVersion("3.4.2")).toBe(false);
    expect(isBrawlOnlineDolphinVersion("Dolphin 2512")).toBe(false);
    expect(isBrawlOnlineDolphinVersion("Dolphin 5.0-21088")).toBe(false);
  });

  it("rejects a Dolphin that printed no version (Project+ 3.2's Windows build)", () => {
    expect(isBrawlOnlineDolphinVersion(SILENT_DOLPHIN_VERSION)).toBe(false);
  });

  it("does not judge an unknown version", () => {
    expect(isBrawlOnlineDolphinVersion(undefined)).toBe(true);
    expect(isBrawlOnlineDolphinVersion("")).toBe(true);
  });
});

describe("isOlderReleaseDolphin", () => {
  it("is a release of ours older than the launcher's (bug report #643: 0.2.36 under 0.2.46)", () => {
    expect(isOlderReleaseDolphin("0.2.36", "0.2.46")).toBe(true);
    expect(isOlderReleaseDolphin("Project+ Dolphin v0.2.9", "0.2.46")).toBe(true);
    expect(isOlderReleaseDolphin("0.1.99", "0.2.0")).toBe(true);
  });

  it("is not the launcher's own release, a newer one, a local build or an unknown version", () => {
    expect(isOlderReleaseDolphin("0.2.46", "0.2.46")).toBe(false);
    expect(isOlderReleaseDolphin("0.2.46", "0.2.46-staging.abc")).toBe(false);
    expect(isOlderReleaseDolphin("0.2.47", "0.2.46")).toBe(false);
    expect(isOlderReleaseDolphin("Project+ Dolphin f61c06a1", "0.2.46")).toBe(false);
    expect(isOlderReleaseDolphin(undefined, "0.2.46")).toBe(false);
  });
});
