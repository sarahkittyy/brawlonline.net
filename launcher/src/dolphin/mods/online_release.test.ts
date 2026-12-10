import { describe, expect, it } from "vitest";

import { catalogGamesFirst, onNewestRelease } from "./online_release";

describe("a mod online on its catalog game's newest release", () => {
  const newest = { release: "1.35.1", olderRoots: ["a".repeat(64)] };

  it("takes the catalog's download of the newest release only", () => {
    expect(onNewestRelease({ catalogId: "cobalt-x", catalogRelease: "1.35.1" }, "cobalt-x", newest)).toBe(true);
    expect(onNewestRelease({ catalogId: "cobalt-x", catalogRelease: "1.35" }, "cobalt-x", newest)).toBe(false);
  });

  it("takes a player's own copy unless its card is an older release's", () => {
    const own = (sdCard?: string) => ({ parts: { disc: "", launcher: null, sd: true, sdCard } });
    expect(onNewestRelease(own("b".repeat(64)), "cobalt-x", newest)).toBe(true);
    expect(onNewestRelease(own(), "cobalt-x", newest)).toBe(true);
    expect(onNewestRelease(own("a".repeat(64)), "cobalt-x", newest)).toBe(false);
  });

  it("takes whatever is here when the catalog cannot say", () => {
    expect(onNewestRelease({ catalogId: "cobalt-x", catalogRelease: "1.35" }, "cobalt-x", null)).toBe(true);
  });
});

describe("the player's games in the order Play takes a mod's card from", () => {
  it("puts the catalog's downloads before the games the player added, each in the list's order", () => {
    const builds = [
      { id: "own REX", catalogId: undefined },
      { id: "Cobalt", catalogId: "cobalt-x" },
      { id: "own Cobalt" },
      { id: "REX", catalogId: "rex" },
    ];
    expect(catalogGamesFirst(builds).map((b) => b.id)).toEqual(["Cobalt", "REX", "own REX", "own Cobalt"]);
  });
});
