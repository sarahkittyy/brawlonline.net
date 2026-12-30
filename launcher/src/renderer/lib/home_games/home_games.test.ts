import type { RoomList } from "@accounts/types";
import { describe, expect, it } from "vitest";

import type { GameItem } from "@/pages/home/mods/game_items";
import { playableHere } from "@/pages/home/mods/game_items";

import { chipLabel, chipPlayers, gameCaps, onlineGameOf } from "./home_game";
import {
  chipOrderKey,
  inSavedOrder,
  LAUNCH_GAME_KEY,
  lineChips,
  orderAfterMove,
  ROOM_GAME_KEY,
  tickedAfter,
  tickedAfterAll,
  tickedChips,
  useGameChips,
} from "./use_game_chips";
import { chipItems, featuredByDefault, HOME_DEFAULT, onMainPage, PPLUS_CHIP } from "./use_library";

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

  it("keep the order the player dragged them into, whichever are ticked", () => {
    const chips = [{ key: "p", pplus: true }, { key: "rex" }, { key: "kart" }, { key: "cobalt" }].map((item) => ({
      item,
    }));
    const keys = (order: string[]) => inSavedOrder(chips, order).map((c) => c.item.key);
    // Never dragged: the row's own order.
    expect(keys([])).toEqual(["p", "rex", "kart", "cobalt"]);
    expect(keys(["kart", "pplus", "cobalt", "rex"])).toEqual(["kart", "p", "cobalt", "rex"]);
    // A chip the saved order does not have (a game new to the row) goes after the rest; a gone one is skipped.
    expect(keys(["cobalt", "gone", "rex"])).toEqual(["cobalt", "rex", "p", "kart"]);
    // Project+ keeps its place whichever item stands for it.
    expect(chipOrderKey({ key: "game:pplus", pplus: true })).toBe("pplus");
    expect(chipOrderKey({ key: "catalog:rex" })).toBe("catalog:rex");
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

describe("the main page's games (the Games page asks before a room of one)", () => {
  const kart = catalog("mario-kart-wii");
  const own = item("build:my-rex", { build: { id: "my-rex", plusFamily: "rex-0.5" } as GameItem["build"] });
  const brawl = item("build:brawl", { build: { id: "brawl", builtIn: true } as GameItem["build"] });
  const pplus = item("game:pplus", { pplus: true });
  const items = [pplus, catalog("rex"), catalog("vbrawl"), kart, own, brawl];

  it("are its plugin games, the player's own copy of one too", () => {
    expect(items.filter((i) => onMainPage(i, items)).map((i) => i.key)).toEqual([
      "game:pplus",
      "catalog:rex",
      "catalog:vbrawl",
      "build:my-rex",
    ]);
  });

  it("are not a machine game with a chip, nor a plugin game without one", () => {
    const home = { featured: ["pplus", "mario-kart-wii"], more: ["vbrawl"] };
    expect(onMainPage(kart, items, home)).toBe(false);
    expect(onMainPage(catalog("rex"), items, home)).toBe(false);
    expect(onMainPage(catalog("vbrawl"), items, home)).toBe(true);
  });
});

describe("Home's line", () => {
  const items = [
    catalog("rex-raturdays-te"),
    catalog("combo-mode"),
    catalog("cobalt-x"),
    catalog("rex"),
    catalog("vbrawl"),
    item("game:pplus", { pplus: true }),
  ];

  it("follows the catalog's home: featured then more, in its order, Project+ where it says or first", () => {
    const home = { featured: ["rex", "pplus", "combo-mode"], more: ["rex-raturdays-te", "minus"] };
    expect(chipItems(items, home).map((i) => i.key)).toEqual([
      "catalog:rex",
      "game:pplus",
      "catalog:combo-mode",
      "catalog:rex-raturdays-te",
    ]);
    expect(chipItems(items, { featured: ["vbrawl"], more: [] }).map((i) => i.key)).toEqual([
      "game:pplus",
      "catalog:vbrawl",
    ]);
    // The launcher's own list (no home in the catalog): Combo Mode and Brawl Minus before R+.
    expect(chipItems([...items, catalog("brawl-minus")], HOME_DEFAULT).map((i) => i.key)).toEqual([
      "game:pplus",
      "catalog:vbrawl",
      "catalog:rex",
      "catalog:cobalt-x",
      "catalog:combo-mode",
      "catalog:brawl-minus",
      "catalog:rex-raturdays-te",
    ]);
  });

  it("is the featured chips, the ones put on it, less the ones taken off, and every ticked one", () => {
    const home = { featured: ["pplus", "rex", "combo-mode"], more: ["rex-raturdays-te"] };
    const chips = chipItems(items, home).map((i) => ({ item: i }));
    const split = (ticked: string[], on: string[], off: string[]) => {
      const { line, rest } = lineChips(chips, ticked, { on, off }, (i) => featuredByDefault(home, i));
      return [line.map((c) => c.item.key), rest.map((c) => c.item.key)];
    };
    expect(split(["game:pplus"], [], [])).toEqual([
      ["game:pplus", "catalog:rex", "catalog:combo-mode"],
      ["catalog:rex-raturdays-te"],
    ]);
    expect(split(["game:pplus"], ["catalog:rex-raturdays-te"], ["catalog:rex"])).toEqual([
      ["game:pplus", "catalog:combo-mode", "catalog:rex-raturdays-te"],
      ["catalog:rex"],
    ]);
    // A ticked chip is on the line unless it was taken off it: then it is in "+N more", ticked.
    expect(split(["catalog:rex-raturdays-te"], [], ["pplus"])[0]).toEqual([
      "catalog:rex",
      "catalog:combo-mode",
      "catalog:rex-raturdays-te",
    ]);
    expect(split(["catalog:rex"], [], ["catalog:rex"])[1]).toEqual(["catalog:rex", "catalog:rex-raturdays-te"]);
  });

  it("ticks every game that is here with All, and goes back to one when they all are", () => {
    const chips = ["a", "b", "c", "d"];
    // d is not here: left as it is, unticked or ticked.
    expect(tickedAfterAll(chips, ["b"], ["a", "b", "c"])).toEqual(["a", "b", "c"]);
    expect(tickedAfterAll(chips, ["d"], ["a", "b", "c"])).toEqual(["a", "b", "c", "d"]);
    expect(tickedAfterAll(chips, ["a", "b", "c"], ["a", "b", "c"])).toEqual(["a"]);
    expect(tickedAfterAll(chips, ["d"], [])).toEqual(["d"]);
  });

  it("keeps the other chips' places when some are moved among themselves", () => {
    expect(orderAfterMove(["a", "b", "c", "d", "e"], ["d", "b"])).toEqual(["a", "d", "c", "b", "e"]);
    expect(orderAfterMove(["a", "b", "c"], ["c", "b", "a"])).toEqual(["c", "b", "a"]);
  });
});

describe("a chip's players", () => {
  const counts = (u: number, r: number, t: number, pu: number, pr: number, pt: number) => ({
    queues: { unranked: u, ranked: r, twos: t },
    playing: { unranked: pu, ranked: pr, twos: pt },
  });
  const list = {
    byGame: { "rex-0.5": counts(1, 0, 0, 2, 0, 0), pplus: counts(3, 1, 2, 4, 2, 4) },
    rooms: [
      { players: 2, game: "rex-0.5" },
      { players: 3, game: null },
      { players: 4, game: "cobalt-1.35.2" },
    ] as RoomList["rooms"],
  };

  it("are its Play rows' players and its rooms' players: Unranked, Ranked and 2v2, searching and in a match", () => {
    // REX: 1 searching and 2 in a match (Unranked), and its room's 2.
    expect(chipPlayers(catalog("rex"), list)).toBe(5);
    // Project+: none, whatever its counts and rooms.
    expect(chipPlayers(item("p", { pplus: true, inGame: 2 }), list)).toBe(0);
    // Nothing from mm yet: none.
    expect(chipPlayers(catalog("rex"))).toBe(0);
    // A game mm has no counts or rooms for: none.
    expect(chipPlayers(catalog("cobalt"), list)).toBe(0);
    // A machine game: no searches of mm's, so none (its lobbies do not count).
    expect(chipPlayers(item("kart", { inQueue: 1, inGame: 3 }), list)).toBe(0);
  });

  it("count a game's rooms without searches, but not Other Games' lobbies", () => {
    const rooms = [
      { players: 3, game: "rex-0.5" },
      { players: 2, game: "rex-0.5", lobby: true },
    ] as RoomList["rooms"];
    expect(chipPlayers(catalog("rex"), { rooms })).toBe(3);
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

    // The catalog's REX and Cobalt X are mm's rex-0.5 and cobalt-1.35.2: every mode (the table's `modes`).
    expect(onlineGameOf(catalog("rex"))?.id).toBe("rex-0.5");
    expect(gameCaps(catalog("cobalt-x"))).toMatchObject({ unranked: true, ranked: true, twos: true, rooms: "pplus" });
    // The server's `gameModes` are each game's switch: a mode it turned off is not there.
    expect(gameCaps(catalog("cobalt-x"), { "cobalt-1.35.2": ["unranked", "direct"] })).toMatchObject({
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
    expect(gameCaps(catalog("some-other-mod"))).toEqual({
      online: null,
      unranked: false,
      ranked: false,
      twos: false,
      rooms: "lobby",
    });
    expect(chipLabel(catalog("some-other-mod"))).toBe("SOME-OTHER-MOD");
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

  it("Create room's pick is cleared by a change of the ticks, Launch's is not", () => {
    useGameChips.getState().setLaunchGame("catalog:cobalt-x");
    useGameChips.getState().setRoomGame("catalog:rex");
    useGameChips.getState().setTicked(["catalog:vbrawl"]);
    expect(useGameChips.getState().roomGame).toBeNull();
    expect(localStorage.getItem(ROOM_GAME_KEY)).toBeNull();
    useGameChips.getState().setRoomGame("catalog:rex");
    useGameChips.getState().tickOnly("catalog:cobalt-x");
    expect(useGameChips.getState().roomGame).toBeNull();
    expect(useGameChips.getState().launchGame).toBe("catalog:cobalt-x");
  });
});
