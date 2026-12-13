import type { ModsState } from "@dolphin/mods/types";
import { useEffect, useMemo, useState } from "react";

import { useGames, watchGames } from "@/lib/games/use_games";
import { useRoomList } from "@/lib/social/use_room_list";
import type { GameItem } from "@/pages/home/mods/game_items";
import { buildGameItems, catalogKey } from "@/pages/home/mods/game_items";
import { useServices } from "@/services";

import { useGameChips } from "./use_game_chips";

export type Library = {
  /** Every game of the library (Project+ too), starred first, then by who plays now. */
  items: GameItem[];
  /** The library's game state from main (the player's games), as Home > Games has it. */
  mods: Pick<ModsState, "builds" | "discAlone" | "roomGames">;
  coversUrl: string | null;
  /** The disc the catalog's games are played on (the Brawl disc's part of a room's build), when known. */
  catalogDisc: string | null;
};

/**
 * The library (docs/design/every-game.md §1): the player's games and the catalog's, with how many play each now,
 * read the way Home > Games reads them. Its stars are the Games page's (Home's chips are CHIP_GAMES).
 */
export function useLibrary(): Library {
  const { modsService } = useServices();
  const [mods, setMods] = useState<Library["mods"]>({ builds: [] });
  const games = useGames((store) => store.state);
  const { uid, query } = useRoomList();
  const starred = useGameChips((s) => s.starred);
  useEffect(() => {
    // (a page's tests and stories may give no library: no games then, Project+'s pages as before)
    if (!modsService) {
      return;
    }
    watchGames();
    let alive = true;
    void modsService
      .getState()
      .then((state) => alive && setMods(state))
      .catch(() => undefined);
    const stop = modsService.onEvent((event) => {
      if (event.type === "state") {
        setMods(event.state);
      }
    });
    return () => {
      alive = false;
      stop();
    };
  }, [modsService]);
  const rooms = uid && !query.isError ? query.data?.modRooms : undefined;
  const builds = mods.builds;
  const catalogDisc = builds.find((b) => b.builtIn && !b.catalogId && b.parts)?.parts?.disc ?? null;
  const items = useMemo(
    () =>
      buildGameItems({
        builds,
        games,
        rooms: rooms ?? [],
        starred,
        recent: {},
        order: "players",
        catalogDisc,
        discAlone: mods.discAlone,
        roomGames: mods.roomGames,
      }),
    [builds, mods.discAlone, mods.roomGames, games, rooms, starred, catalogDisc],
  );
  return { items, mods, coversUrl: games?.coversUrl ?? null, catalogDisc };
}

/** The catalog games Home has a chip for, after Project+, in this order. */
export const CHIP_GAMES = ["vbrawl", "rex", "cobalt-x", "rex-raturdays-te", "combo-mode"] as const;

/**
 * Home's chips: Project+, vBrawl, REX, Cobalt X, REX Raturdays (R+) and Combo Mode, in that order, for every player whatever they
 * starred or added (a game the catalog does not have yet shows once it does). Every other game, Brawl's own disc
 * too, is on the Games page only.
 *
 * Project+ is always the first chip, so it is the one ticked until the player picks (tickedChips): the library lists
 * it only once the Brawl disc is set and its files are downloaded, and before this a new player's first chip, and so
 * the whole client's game, was vBrawl (board card, 2026-12-08). Until then its chip is PPLUS_CHIP, which plays as
 * Project+ does (setup downloads it).
 */
export function chipItems(items: readonly GameItem[]): GameItem[] {
  const byKey = new Map(items.map((i) => [i.key, i]));
  const mods = CHIP_GAMES.map((id) => byKey.get(catalogKey(id))).filter((i): i is GameItem => !!i);
  const pplus = items.find((i) => i.pplus) ?? (mods.length > 0 ? PPLUS_CHIP : undefined);
  return pplus ? [pplus, ...mods] : mods;
}

/** Project+'s chip while the library does not list it (not downloaded yet, or no Brawl disc set). */
export const PPLUS_CHIP: GameItem = {
  key: "pplus",
  name: "Project+",
  pplus: true,
  inQueue: 0,
  inGame: 0,
  starred: false,
  lastPlayed: 0,
};
