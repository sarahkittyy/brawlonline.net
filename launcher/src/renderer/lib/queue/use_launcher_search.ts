import type { SearchFound } from "@social/types";
import log from "electron-log";
import { create } from "zustand";

import type { HomeGame } from "@/lib/home_games/use_home_games";
import { needsDownload } from "@/pages/home/mods/game_items";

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

/**
 * The plugin games of a list that a launcher search covers: those on this computer and current (a match in a game
 * still to download would land the player at its download while their partner waits; games-review.md §11). A search
 * of several is one of 2 or more of them.
 */
export function searchableGames(list: readonly HomeGame[]): HomeGame[] {
  return list.filter((g) => g.caps.online != null && isPlayableNow(g));
}

/** A game whose files are here and current: Play starts it without a download first. */
function isPlayableNow(g: HomeGame): boolean {
  if (g.item.pplus) {
    return true;
  }
  return g.item.build != null && !g.item.missing && needsDownload(g.item) == null;
}

/** How long past the server's own limit (15 minutes) a search shows in the launcher when the server can't be asked. */
export const LAUNCHER_SEARCH_GIVE_UP_MS = 16 * 60 * 1000;
/** How often a running search asks the server how it is (a match or an end the social stream missed). */
export const LAUNCHER_SEARCH_CHECK_MS = 10 * 1000;

/** What [`takeSearchFound`] works with. */
export type SearchFoundDeps = {
  /** The pairs acted on already (the stream and `GET /v1/me/search` may both tell one). */
  handled: Set<number>;
  /** The client's game now (Settings `onlineGame`). */
  game: () => string;
  setGame: (id: string) => Promise<void>;
  /** Sends the game to that mode's character select; whether it took it (or is starting with it). */
  handOff: (mode: SearchFound["mode"]) => Promise<boolean>;
  /** Ends the search's pair on the server (`DELETE /v1/me/search`): both players search with anyone again. */
  endPair: () => void;
};

/**
 * The search of several games found someone (docs/design/every-game.md §6): the client switches to that game and
 * sends it to that mode's character select, where the player picks and searches; mm pairs the two first. Not when
 * the search had ended in the launcher (a cancel in the same second, or one that failed): then the pair ends on the
 * server, so the partner isn't held. A hand-off that fails ("close Project+ first") switches the client back to its
 * game, so the next hand-off to the running one isn't refused, and ends the pair too.
 */
export async function takeSearchFound(
  event: SearchFound,
  deps: SearchFoundDeps,
): Promise<"taken" | "repeated" | "not-searching" | "not-handed-off"> {
  if (event.pair != null) {
    if (deps.handled.has(event.pair)) {
      return "repeated";
    }
    deps.handled.add(event.pair);
  }
  const store = useLauncherSearch.getState();
  if (store.search == null) {
    log.info(`A launcher search found ${event.opponent.displayName} in ${event.game} after it ended: not taken`);
    deps.endPair();
    return "not-searching";
  }
  store.set(null);
  const before = deps.game();
  try {
    await deps.setGame(event.game);
  } catch (e) {
    log.warn(`Switching to ${event.game} for a launcher search failed`, e);
  }
  if (await deps.handOff(event.mode)) {
    return "taken";
  }
  log.info(`A launcher search's match in ${event.game} was not handed off: back to ${before}`);
  if (before !== event.game && deps.game() === event.game) {
    await deps.setGame(before).catch((e) => log.warn(`Switching back to ${before} failed`, e));
  }
  deps.endPair();
  return "not-handed-off";
}
