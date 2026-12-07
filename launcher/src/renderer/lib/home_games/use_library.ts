import type { ModsState } from "@dolphin/mods/types";
import { useEffect, useMemo, useState } from "react";

import { useGames, watchGames } from "@/lib/games/use_games";
import { useRoomList } from "@/lib/social/use_room_list";
import type { GameItem } from "@/pages/home/mods/game_items";
import { buildGameItems } from "@/pages/home/mods/game_items";
import { useServices } from "@/services";

import { useGameChips } from "./use_game_chips";

/** Set once Project+ was put first among the stars (the launcher before chips had no such star). */
const STARS_SEEDED_KEY = "HOME_GAMES_SEEDED";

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
 * read the way Home > Games reads them. Home's chips are its starred games.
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
  // Project+ is a chip from the start, first: the launcher's own game (once; the player may unstar it after).
  const pplusKey = items.find((i) => i.pplus)?.key;
  useEffect(() => {
    if (!pplusKey || localStorage.getItem(STARS_SEEDED_KEY)) {
      return;
    }
    localStorage.setItem(STARS_SEEDED_KEY, "1");
    const { starred: now, setStarred } = useGameChips.getState();
    if (!now.includes(pplusKey)) {
      setStarred([pplusKey, ...now]);
    }
  }, [pplusKey]);
  return { items, mods, coversUrl: games?.coversUrl ?? null, catalogDisc };
}

/** The chips: the starred games of the library, in the order they were starred. */
export function chipItems(items: readonly GameItem[], starred: readonly string[]): GameItem[] {
  const byKey = new Map(items.map((i) => [i.key, i]));
  return starred.map((k) => byKey.get(k)).filter((i): i is GameItem => !!i);
}
