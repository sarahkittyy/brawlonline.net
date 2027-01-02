import { describe, expect, it } from "vitest";

import builtIn from "../../../server/config/games.json";
import { gameCompetitiveLists, gameStagePages } from "./game_stages";
import { setGamesTable, tablesOf } from "./games_table";
import { buildName, ONLINE_GAMES, onlineGame, rankedGameParam, sameGameIds } from "./online_games";
import { PRODUCT_NAME } from "./product";

describe("online games (the logo's menu)", () => {
  it("lists Project+ first, then the games mm's table names for the menu", () => {
    expect(ONLINE_GAMES.map((g) => [g.id, g.onlineName])).toEqual([
      ["pplus", PRODUCT_NAME],
      ["cobalt-1.35.2", "Cobalt Online"],
      ["rex-0.5", "REX Online"],
      ["rplus-2027.01.01", "R+ Online"],
      ["vbrawl-v4", "Brawl Online"],
      ["combo-1.2.1", "Combo Mode Online"],
      ["minus-5.1.5", "Brawl Minus Online"],
    ]);
  });

  it("reads an unknown id as Project+, whose Ranked takes no game parameter", () => {
    expect(onlineGame("gone-9.9").id).toBe("pplus");
    expect(onlineGame(undefined).id).toBe("pplus");
    expect(rankedGameParam("pplus")).toBeUndefined();
    expect(rankedGameParam("gone-9.9")).toBeUndefined();
    expect(rankedGameParam("rex-0.5")).toBe("rex-0.5");
    // A new release of a mod plays on its first release's ladder; a retired release (a setting kept from before the
    // table took the new one) is read as the release of its mod the menu has.
    expect(rankedGameParam("cobalt-1.35.2")).toBe("cobalt-1.34");
    expect(onlineGame("cobalt-1.34").id).toBe("cobalt-1.35.2");
    expect(onlineGame("cobalt-1.35").id).toBe("cobalt-1.35.2");
    expect(rankedGameParam("cobalt-1.35")).toBe("cobalt-1.34");
    // R+ (2026-12-10) is REX Raturdays TE renamed: its Ranked is Raturdays'.
    expect(rankedGameParam("rplus-2027.01.01")).toBe("rex-raturdays-1.2.0");
    expect(onlineGame("rex-raturdays-1.2.0").id).toBe("rplus-2027.01.01");
    // P+ Ex is in the table but in no catalog: Project+.
    expect(onlineGame("pex-1.8").id).toBe("pplus");
  });

  it("gives the mods their own colour, their Games download, and the modes mm's table lists (each game's switch)", () => {
    expect(ONLINE_GAMES.map((g) => [g.id, g.themeColor, g.catalogId, g.twos, g.ranked])).toEqual([
      ["pplus", undefined, undefined, true, true],
      ["cobalt-1.35.2", "#058eaf", "cobalt-x", true, true],
      ["rex-0.5", "#7b55bc", "rex", true, true],
      ["rplus-2027.01.01", "#00b0a0", "rex-raturdays-te", true, true],
      ["vbrawl-v4", "#b8343a", "vbrawl", true, true],
      ["combo-1.2.1", "#00b471", "combo-mode", true, true],
      ["minus-5.1.5", "#8a3ffc", "brawl-minus", true, true],
    ]);
    // Every build's name, also one the client can't switch to.
    expect(buildName("pex-1.8")).toBe("Project+ Ex 1.8");
    expect(buildName("gone-9.9")).toBeNull();
  });

  it("takes the server's table, where a new release plays with the tables it names (last: the table is the file's)", () => {
    expect(setGamesTable({ games: [{ id: "cobalt-1.35.2" }] })).toBe(false);
    expect(setGamesTable({ games: [{ id: "pplus" }, { id: "a-1", tables: "a-1" }] })).toBe(false);
    expect(setGamesTable(structuredClone(builtIn))).toBe(false);

    const table = structuredClone(builtIn) as { games: Record<string, unknown>[] };
    const at = table.games.findIndex((g) => g.id === "cobalt-1.35.2");
    const next = { ...table.games[at], id: "cobalt-1.36", name: "Cobalt 1.36" };
    table.games[at] = { ...table.games[at], retired: true, catalogRelease: "1.35.2" };
    table.games.splice(at, 0, next);
    expect(setGamesTable(table)).toBe(true);

    const listed = ONLINE_GAMES.map((g) => g.id);
    expect(listed).toContain("cobalt-1.36");
    expect(listed).not.toContain("cobalt-1.35.2");
    expect(onlineGame("cobalt-1.35.2").id).toBe("cobalt-1.36");
    expect(rankedGameParam("cobalt-1.36")).toBe("cobalt-1.34");
    expect(sameGameIds("cobalt-1.36").slice(0, 2)).toEqual(["cobalt-1.36", "cobalt-1.35.2"]);
    expect(tablesOf("cobalt-1.36")).toBe("cobalt-1.35");
    expect(gameStagePages("cobalt-1.36")).not.toBeNull();
    expect(gameStagePages("cobalt-1.36")).toEqual(gameStagePages("cobalt-1.35"));
    expect(gameCompetitiveLists("cobalt-1.36")).toEqual(gameCompetitiveLists("cobalt-1.35"));
  });
});
