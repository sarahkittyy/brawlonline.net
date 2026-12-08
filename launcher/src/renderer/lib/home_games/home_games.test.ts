import { describe, expect, it } from "vitest";

import type { GameItem } from "@/pages/home/mods/game_items";
import { playableHere } from "@/pages/home/mods/game_items";

import { chipLabel, gameCaps, onlineGameOf } from "./home_game";
import { LAUNCH_GAME_KEY, ROOM_GAME_KEY, tickedAfter, tickedChips, tickedFirst, useGameChips } from "./use_game_chips";
import { chipItems, PPLUS_CHIP } from "./use_library";

const item = (key: string, over: Partial<GameItem> = {}): GameItem => ({
  key,
  name: key,
  pplus: false,
  inQueue: 0,
  inGame: 0,
  starred: false,
  lastPlayed: 0,
  ...over,
});
const catalog = (id: string): GameItem =>
  item(`catalog:${id}`, {
    name: id.toUpperCase(),
    entry: { game: { id } } as GameItem["entry"],
  });

describe("game chips", () => {
  it("tick the first chip until the player picks, and never none", () => {
    const chips = ["p", "rex", "kart"];
    expect(tickedChips(chips, [])).toEqual(["p"]);
    // A ticked game that is no longer a chip is not ticked.
    expect(tickedChips(chips, ["gone"])).toEqual(["p"]);
    expect(tickedChips(chips, ["kart", "rex"])).toEqual(["rex", "kart"]);
    // A click on another adds it (in the row's order), on a ticked one takes it off, the last one stays.
    expect(tickedAfter(chips, [], "kart")).toEqual(["p", "kart"]);
    expect(tickedAfter(chips, ["p", "kart"], "p")).toEqual(["kart"]);
    expect(tickedAfter(chips, ["kart"], "kart")).toEqual(["kart"]);
  });

  it("show the ticked ones first on Home's row, each part in the row's order", () => {
    const chips = ["p", "rex", "kart", "cobalt"].map((key) => ({ item: { key } }));
    const keys = (ticked: string[]) => tickedFirst(chips, ticked).map((c) => c.item.key);
    expect(keys(["kart"])).toEqual(["kart", "p", "rex", "cobalt"]);
    expect(keys(["cobalt", "rex"])).toEqual(["rex", "cobalt", "p", "kart"]);
    expect(keys(["p"])).toEqual(["p", "rex", "kart", "cobalt"]);
  });

  it("are Project+, vBrawl, REX, Cobalt X and REX Raturdays in that order, whatever else is in the library", () => {
    const items = [
      item("game:brawl", { name: "Super Smash Bros. Brawl", starred: true }),
      item("game:kart", { starred: true }),
      catalog("rex-raturdays-te"),
      catalog("minus"),
      catalog("cobalt-x"),
      catalog("rex"),
      catalog("vbrawl"),
      item("game:pplus", { pplus: true }),
    ];
    expect(chipItems(items).map((i) => i.key)).toEqual([
      "game:pplus",
      "catalog:vbrawl",
      "catalog:rex",
      "catalog:cobalt-x",
      "catalog:rex-raturdays-te",
    ]);
    // A game the catalog does not have (yet) is no chip.
    expect(chipItems(items.filter((i) => i.key !== "catalog:vbrawl")).map((i) => i.key)).toEqual([
      "game:pplus",
      "catalog:rex",
      "catalog:cobalt-x",
      "catalog:rex-raturdays-te",
    ]);
  });

  it("start with Project+ (the one ticked by default) even before the library lists it", () => {
    const keys = chipItems([catalog("rex"), catalog("vbrawl")]).map((i) => i.key);
    expect(keys).toEqual([PPLUS_CHIP.key, "catalog:vbrawl", "catalog:rex"]);
    expect(tickedChips(keys, [])).toEqual([PPLUS_CHIP.key]);
    expect(onlineGameOf(PPLUS_CHIP)?.id).toBe("pplus");
    // No library yet: no chips (Home as before the chips).
    expect(chipItems([])).toEqual([]);
  });
});

describe("whether a game plays from this computer", () => {
  it("is Project+ always, else a game whose files are here, whole and of the catalog's release", () => {
    const build = {} as NonNullable<GameItem["build"]>;
    const entry = (status: string) => ({ game: { id: "rex" }, status } as unknown as GameItem["entry"]);
    expect(playableHere(PPLUS_CHIP)).toBe(true);
    expect(playableHere(item("catalog:rex", { entry: entry("notInstalled") }))).toBe(false);
    expect(playableHere(item("catalog:rex", { build, entry: entry("installed") }))).toBe(true);
    expect(playableHere(item("catalog:rex", { build, entry: entry("update") }))).toBe(false);
    expect(playableHere(item("catalog:rex", { build, missing: true }))).toBe(false);
    expect(playableHere(item("game:kart", { build }))).toBe(true);
  });
});

describe("what a game can do", () => {
  it("is P+'s online flow for Project+ and the mods in mm's games table, lobbies for the rest", () => {
    const pplus = item("game:pplus", { pplus: true, name: "Project+ v3.2.1" });
    expect(onlineGameOf(pplus)?.id).toBe("pplus");
    expect(gameCaps(pplus)).toMatchObject({ unranked: true, ranked: true, twos: true, rooms: "pplus" });
    expect(chipLabel(pplus)).toBe("Project+");

    // The catalog's REX and Cobalt X are mm's rex-0.5 and cobalt-1.34: every mode (the table's `modes`).
    expect(onlineGameOf(catalog("rex"))?.id).toBe("rex-0.5");
    expect(gameCaps(catalog("cobalt-x"))).toMatchObject({ unranked: true, ranked: true, twos: true, rooms: "pplus" });
    // The server's `gameModes` are each game's switch: a mode it turned off is not there.
    expect(gameCaps(catalog("cobalt-x"), { "cobalt-1.34": ["unranked", "direct"] })).toMatchObject({
      unranked: true,
      ranked: false,
      twos: false,
    });

    // A REX the player added that no catalog game took in: REX by its card (ModBuild.plusFamily), its colour too.
    const ownRex = item("own-rex", { name: "REX", build: { plusFamily: "rex-0.5" } as GameItem["build"] });
    expect(onlineGameOf(ownRex)?.id).toBe("rex-0.5");
    expect(onlineGameOf(ownRex)?.themeColor).toBe("#7b55bc");
    expect(onlineGameOf(item("own-other", { build: { plusFamily: null } as GameItem["build"] }))).toBeNull();

    // A game no build of mm's table is: whole-machine lobbies only, no search (Sarah's board, 2026-12-07).
    expect(gameCaps(catalog("brawl-minus"))).toEqual({
      online: null,
      unranked: false,
      ranked: false,
      twos: false,
      rooms: "lobby",
    });
    expect(chipLabel(catalog("brawl-minus"))).toBe("BRAWL-MINUS");
  });
});

describe("Launch's and Create room's games", () => {
  it("are none until picked, then kept on this computer", () => {
    expect(useGameChips.getState().launchGame).toBeNull();
    expect(useGameChips.getState().roomGame).toBeNull();
    useGameChips.getState().setLaunchGame("catalog:cobalt-x");
    useGameChips.getState().setRoomGame("catalog:rex");
    expect(useGameChips.getState().launchGame).toBe("catalog:cobalt-x");
    expect(localStorage.getItem(LAUNCH_GAME_KEY)).toBe("catalog:cobalt-x");
    expect(localStorage.getItem(ROOM_GAME_KEY)).toBe("catalog:rex");
  });
});
