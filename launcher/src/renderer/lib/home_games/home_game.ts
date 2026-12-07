import type { OnlineGame } from "@common/online_games";
import { ONLINE_GAMES, PPLUS_ONLINE_GAME } from "@common/online_games";

import type { GameItem } from "@/pages/home/mods/game_items";

/**
 * What a game of the library can do online (docs/design/every-game.md §3). A feature a game can't do is not shown
 * for it (Sarah's board, 2026-12-06: "it either all needs to work, or those non-working parts need to be unavailable
 * for those games, so you don't get confused").
 */
export type GameCaps = {
  /** A plugin game: P+'s online flow (the game's own online menus, mm's queues and rooms). */
  online: OnlineGame | null;
  /** Unranked's search. Never a machine game's: its rooms alone (Sarah's board, 2026-12-07: "i'd drop the play. just
   * rooms only for other games"). */
  unranked: boolean;
  ranked: boolean;
  twos: boolean;
  /** Its rooms are P+'s kind (mm's rooms) or lobbies (whole-machine rooms). */
  rooms: "pplus" | "lobby";
};

/**
 * The plugin game a library game is: Project+, the build of mm's games table the catalog game is, or the one a game the
 * player added is by its card and boot file (`ModBuild.plusFamily`: their own REX, which no catalog game took in).
 */
export function onlineGameOf(item: GameItem): OnlineGame | null {
  if (item.pplus) {
    return ONLINE_GAMES.find((g) => g.id === PPLUS_ONLINE_GAME) ?? null;
  }
  const catalogId = item.entry?.game.id ?? item.build?.catalogId;
  const byCatalog = catalogId ? ONLINE_GAMES.find((g) => g.catalogId === catalogId) : undefined;
  const plusFamily = item.build?.plusFamily;
  return byCatalog ?? (plusFamily ? ONLINE_GAMES.find((g) => g.id === plusFamily) ?? null : null);
}

/**
 * `serverModes`: the modes each game plays now as mm says (`GET /v1/rooms` `gameModes`; the games table's `modes`
 * are each game's switch, changed on the server without a launcher release); the bundled table's before it answers.
 */
export function gameCaps(item: GameItem, serverModes?: Readonly<Record<string, readonly string[]>>): GameCaps {
  const online = onlineGameOf(item);
  if (!online) {
    // A machine game: its lobbies alone, no search.
    return { online: null, unranked: false, ranked: false, twos: false, rooms: "lobby" };
  }
  const modes = serverModes?.[online.id];
  if (modes) {
    return {
      online,
      unranked: modes.includes("unranked"),
      ranked: modes.includes("ranked"),
      twos: modes.includes("twos"),
      rooms: "pplus",
    };
  }
  return { online, unranked: true, ranked: online.ranked, twos: online.twos, rooms: "pplus" };
}

/** A chip's short name: the game's own name without its release. */
export function chipLabel(item: GameItem): string {
  return item.pplus ? "Project+" : item.name;
}
