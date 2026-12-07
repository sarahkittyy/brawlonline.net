import { create } from "zustand";

import type { HomeGame } from "@/lib/home_games/use_home_games";

/**
 * A search of several games from the launcher (docs/design/every-game.md §6, Sarah's board 2026-12-07: "i like (a),
 * where you just wait in the launcher and you're brought into the first game that succeeds. if you queue just one
 * game, or if you're just queuing from the in-game UI, nothing changes").
 *
 * Play unranked / Play ranked with several ticked plugin games that have it start one (`POST /v1/me/search`); the
 * player waits in the launcher (the sidebar's queue box, with the games' pictures and a cancel). accounts pairs two
 * searches whose games meet and tells both launchers (`search-found`): the launcher switches to that game and sends it
 * to that mode's character select, where the player picks and searches, and mm pairs the two with each other first.
 */
export type LauncherSearch = {
  mode: "unranked" | "ranked";
  /** The games searched, in the row's order. */
  games: readonly HomeGame[];
  /** When it started (ms). */
  since: number;
  /** The covers' address for the games' pictures (the library's). */
  coversUrl: string | null;
};

type Store = {
  search: LauncherSearch | null;
  set: (search: LauncherSearch | null) => void;
};

export const useLauncherSearch = create<Store>((set) => ({
  search: null,
  set: (search) => set({ search }),
}));

/** The plugin games of a list that a launcher search covers; a search of several is one of 2 or more of them. */
export function searchableGames(list: readonly HomeGame[]): HomeGame[] {
  return list.filter((g) => g.caps.online != null);
}
