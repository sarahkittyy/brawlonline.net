import { describe, expect, it } from "vitest";

import { ONLINE_GAMES, onlineGame, rankedGameParam } from "./online_games";
import { PRODUCT_NAME } from "./product";

describe("online games (the logo's menu)", () => {
  it("lists Project+ first, then the games mm's table names for the menu", () => {
    expect(ONLINE_GAMES.map((g) => [g.id, g.onlineName])).toEqual([
      ["pplus", PRODUCT_NAME],
      ["cobalt-1.34", "Cobalt Online"],
      ["rex-0.5", "REX Online"],
    ]);
  });

  it("reads an unknown id as Project+, whose Ranked takes no game parameter", () => {
    expect(onlineGame("gone-9.9").id).toBe("pplus");
    expect(onlineGame(undefined).id).toBe("pplus");
    expect(rankedGameParam("pplus")).toBeUndefined();
    expect(rankedGameParam("gone-9.9")).toBeUndefined();
    expect(rankedGameParam("rex-0.5")).toBe("rex-0.5");
  });

  it("gives the mods their own colour, their Other Games download and no 2v2 queue; Project+ none of them", () => {
    expect(ONLINE_GAMES.map((g) => [g.id, g.themeColor, g.catalogId, g.twos])).toEqual([
      ["pplus", undefined, undefined, true],
      ["cobalt-1.34", "#058eaf", "cobalt-x", false],
      ["rex-0.5", "#7b55bc", "rex", false],
    ]);
  });
});
