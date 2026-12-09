import { describe, expect, it } from "vitest";

import { launcherNotesFirst } from "./changelog_order";

const at = (hours: number) => new Date(Date.UTC(2026, 11, 8) + hours * 3_600_000).toISOString();
const launcher = (id: number, hours: number) => ({ id, publishedAt: at(hours), emissaryVersion: null });
const emissary = (id: number, hours: number) => ({ id, publishedAt: at(hours), emissaryVersion: `v0.7.${id}` });
const ids = (entries: { id: number }[]) => entries.map((e) => e.id);

describe("launcherNotesFirst", () => {
  it("puts the launcher's patch notes above EmissaryRecomp's of the same push", () => {
    expect(ids(launcherNotesFirst([emissary(3, 1.5), launcher(2, 0), launcher(1, -48)]))).toEqual([2, 3, 1]);
  });

  it("keeps a recomp release of its own on top", () => {
    expect(ids(launcherNotesFirst([emissary(3, 72), launcher(2, 0), launcher(1, -48)]))).toEqual([3, 2, 1]);
  });

  it("moves only the near ones of several", () => {
    const feed = [emissary(5, 50), emissary(4, 3), emissary(3, 1), launcher(2, 0), emissary(1, -10)];
    expect(ids(launcherNotesFirst(feed))).toEqual([5, 2, 4, 3, 1]);
  });

  it("leaves a feed of one product as it is", () => {
    expect(ids(launcherNotesFirst([launcher(2, 0), launcher(1, -1)]))).toEqual([2, 1]);
    expect(ids(launcherNotesFirst([emissary(2, 0), emissary(1, -1)]))).toEqual([2, 1]);
    expect(launcherNotesFirst([])).toEqual([]);
  });

  it("works on staging's every-start pair, published seconds apart", () => {
    expect(ids(launcherNotesFirst([emissary(2, 0.001), launcher(1, 0)]))).toEqual([1, 2]);
  });
});
