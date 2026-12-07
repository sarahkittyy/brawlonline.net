import type { SearchFound } from "@social/types";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { HomeGame } from "@/lib/home_games/use_home_games";
import type { GameItem } from "@/pages/home/mods/game_items";

import type { SearchFoundDeps } from "./use_launcher_search";
import { searchableGames, takeSearchFound, useLauncherSearch } from "./use_launcher_search";

const plugin = (key: string, item: Partial<GameItem>): HomeGame =>
  ({
    item: { key, name: key, pplus: false, inQueue: 0, inGame: 0, starred: true, lastPlayed: 0, ...item },
    label: key,
    caps: { online: { id: key }, unranked: true, ranked: true, twos: false, rooms: "pplus" },
  } as unknown as HomeGame);

describe("searchableGames", () => {
  it("leaves out games still to download (games-review.md §11)", () => {
    const pplus = plugin("pplus", { pplus: true });
    const here = plugin("rex-0.5", { build: {} as GameItem["build"], entry: { status: "installed" } as any });
    const notHere = plugin("cobalt-1.34", { entry: { status: "notInstalled" } as any });
    const gone = plugin("pex-1.8", { build: {} as GameItem["build"], missing: true });
    const old = plugin("vbrawl-v4", { build: {} as GameItem["build"], entry: { status: "update" } as any });
    const machine = { ...plugin("mkw", {}), caps: { online: null } } as unknown as HomeGame;
    expect(searchableGames([pplus, here, notHere, gone, old, machine]).map((g) => g.item.key)).toEqual([
      "pplus",
      "rex-0.5",
    ]);
  });
});

describe("takeSearchFound", () => {
  const found = (pair?: number): SearchFound => ({
    type: "search-found",
    ...(pair != null ? { pair } : {}),
    mode: "ranked",
    game: "rex-0.5",
    opponent: { uid: "u", displayName: "bob", connectCode: "BO#7" },
  });
  let game: string;
  let deps: SearchFoundDeps;
  let handOff: ReturnType<typeof vi.fn<(mode: SearchFound["mode"]) => Promise<boolean>>>;
  let endPair: ReturnType<typeof vi.fn<() => void>>;
  beforeEach(() => {
    game = "pplus";
    handOff = vi.fn(async (_mode: SearchFound["mode"]) => true);
    endPair = vi.fn(() => {});
    deps = {
      handled: new Set(),
      game: () => game,
      setGame: async (id) => {
        game = id;
      },
      handOff,
      endPair,
    };
    useLauncherSearch.getState().set({ mode: "ranked", games: [], since: 1, coversUrl: null });
  });

  it("switches to the game and hands it off, once per pair", async () => {
    expect(await takeSearchFound(found(7), deps)).toBe("taken");
    expect(game).toBe("rex-0.5");
    expect(handOff).toHaveBeenCalledWith("ranked");
    expect(useLauncherSearch.getState().search).toBeNull();
    // GET /v1/me/search tells the same pair again: nothing more, and its hold is not ended.
    expect(await takeSearchFound(found(7), deps)).toBe("repeated");
    expect(handOff).toHaveBeenCalledTimes(1);
    expect(endPair).not.toHaveBeenCalled();
  });

  it("ends the pair of a search the player had cancelled", async () => {
    useLauncherSearch.getState().set(null);
    expect(await takeSearchFound(found(8), deps)).toBe("not-searching");
    expect(handOff).not.toHaveBeenCalled();
    expect(game).toBe("pplus");
    expect(endPair).toHaveBeenCalledTimes(1);
  });

  it("switches back and ends the pair when the hand-off fails", async () => {
    handOff.mockResolvedValue(false);
    expect(await takeSearchFound(found(), deps)).toBe("not-handed-off");
    expect(game).toBe("pplus");
    expect(endPair).toHaveBeenCalledTimes(1);
  });
});
