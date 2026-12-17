import { describe, expect, it } from "vitest";

import { buildName, ONLINE_GAMES, onlineGame, rankedGameParam } from "./online_games";
import { PRODUCT_NAME } from "./product";

describe("online games (the logo's menu)", () => {
  it("lists Project+ first, then the games mm's table names for the menu", () => {
    expect(ONLINE_GAMES.map((g) => [g.id, g.onlineName])).toEqual([
      ["pplus", PRODUCT_NAME],
      ["cobalt-1.35.2", "Cobalt Online"],
      ["rex-0.5", "REX Online"],
      ["rplus", "R+ Online"],
      ["vbrawl-v4", "Brawl Online"],
      ["combo-1.2.1", "Combo Mode Online"],
    ]);
  });

  it("reads an unknown id as Project+, whose Ranked takes no game parameter", () => {
    expect(onlineGame("gone-9.9").id).toBe("pplus");
    expect(onlineGame(undefined).id).toBe("pplus");
    expect(rankedGameParam("pplus")).toBeUndefined();
    expect(rankedGameParam("gone-9.9")).toBeUndefined();
    expect(rankedGameParam("rex-0.5")).toBe("rex-0.5");
    // A new release of a mod plays on its first release's ladder; the retired release is not a game to switch to.
    expect(rankedGameParam("cobalt-1.35.2")).toBe("cobalt-1.34");
    expect(onlineGame("cobalt-1.34").id).toBe("pplus");
    // R+ (2026-12-10) is REX Raturdays TE renamed: its Ranked is Raturdays'.
    expect(rankedGameParam("rplus")).toBe("rex-raturdays-1.2.0");
    expect(onlineGame("rex-raturdays-1.2.0").id).toBe("pplus");
  });

  it("gives the mods their own colour, their Games download, and the modes mm's table lists (each game's switch)", () => {
    expect(ONLINE_GAMES.map((g) => [g.id, g.themeColor, g.catalogId, g.twos, g.ranked])).toEqual([
      ["pplus", undefined, undefined, true, true],
      ["cobalt-1.35.2", "#058eaf", "cobalt-x", true, true],
      ["rex-0.5", "#7b55bc", "rex", true, true],
      ["rplus", "#00b0a0", "rex-raturdays-te", true, true],
      ["vbrawl-v4", "#b8343a", "vbrawl", true, true],
      ["combo-1.2.1", "#00b471", "combo-mode", true, true],
    ]);
    // Every build's name, also one the client can't switch to.
    expect(buildName("pex-1.8")).toBe("Project+ Ex 1.8");
    expect(buildName("gone-9.9")).toBeNull();
  });
});
