import { ONLINE_GAMES } from "@common/online_games";
import type { ModBuild } from "@dolphin/mods/types";
import { describe, expect, it } from "vitest";

import { gameCaps } from "@/lib/home_games/home_game";
import type { HomeGame, HomeGames } from "@/lib/home_games/use_home_games";
import { chipItems } from "@/lib/home_games/use_library";
import type { GameItem } from "@/pages/home/mods/game_items";

import { eventGameName, mainGameOf, mainGames, otherGamesFor } from "./event_games";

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
const catalog = (id: string, name = id): GameItem =>
  item(`catalog:${id}`, { name, entry: { game: { id } } as GameItem["entry"] });
const library = [
  catalog("mario-kart-wii"),
  catalog("cobalt-x", "Cobalt"),
  catalog("vbrawl", "Brawl"),
  item("game:pplus", { pplus: true }),
];
const chipsOf = (home: { featured: string[]; more: string[] }): HomeGame[] =>
  chipItems(library, home).map((i) => ({ item: i, label: i.pplus ? "Project+" : i.name, caps: gameCaps(i) }));
const idOf = (catalogId: string) => ONLINE_GAMES.find((g) => g.catalogId === catalogId)!.id;

const chips = chipsOf({ featured: ["pplus", "vbrawl", "mario-kart-wii"], more: ["cobalt-x"] });
const build = (id: string, over: Partial<ModBuild> = {}) => ({ id, name: id, ...over } as ModBuild);

describe("the games an event can be played on", () => {
  it("are Home's, in Home's order, with Home's names, without its machine games", () => {
    expect(mainGames(chips).map((g) => [g.id, g.name])).toEqual([
      ["pplus", "Project+"],
      [idOf("vbrawl"), "Brawl"],
      [idOf("cobalt-x"), "Cobalt"],
    ]);
  });

  const builds = [
    build("own-pplus", { builtIn: true }),
    build("brawl-disc", { builtIn: true, builtInGame: "brawl" }),
    build("cobalt", { catalogId: "cobalt-x" }),
    build("kart", { catalogId: "mario-kart-wii" }),
    build("my-mod"),
    build("my-cobalt", { plusFamily: idOf("cobalt-x") }),
  ];

  it("then the player's others, never one of Home's, nor Brawl's disc alone while Brawl is on Home", () => {
    expect(otherGamesFor(builds, mainGames(chips)).map((b) => b.id)).toEqual(["kart", "my-mod"]);
  });

  it("with a game Home does not have among the others", () => {
    const main = mainGames(chipsOf({ featured: ["pplus"], more: ["mario-kart-wii"] }));
    expect(otherGamesFor(builds, main).map((b) => b.id)).toEqual([
      "brawl-disc",
      "cobalt",
      "kart",
      "my-mod",
      "my-cobalt",
    ]);
  });
});

describe("what an event plays", () => {
  const home = { chips, library: { items: library } } as unknown as HomeGames;

  it("is Project+ with no game, and the release after one that was retired", () => {
    expect(mainGameOf(undefined).id).toBe("pplus");
    expect(mainGameOf("").id).toBe("pplus");
    expect(mainGameOf("cobalt-1.34").id).toBe(idOf("cobalt-x"));
  });

  it("is named as Home names it", () => {
    expect(eventGameName({ pluginGame: "" }, home)).toBe("Project+");
    expect(eventGameName({ pluginGame: idOf("cobalt-x") }, home)).toBe("Cobalt");
    expect(eventGameName({ game: { build: { hash: "", name: "My mod" }, codes: [] } }, home)).toBe("My mod");
  });
});
