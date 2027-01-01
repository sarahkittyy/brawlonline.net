import type { EventSettings } from "@accounts/tournament_types";
import type { OnlineGame } from "@common/online_games";
import { ONLINE_GAMES, onlineGame, PPLUS_ONLINE_GAME } from "@common/online_games";
import type { ModBuild } from "@dolphin/mods/types";
import { useMemo } from "react";

import { gameItemOfOnline } from "@/lib/home_games/home_game";
import { inSavedOrder, useGameChips } from "@/lib/home_games/use_game_chips";
import type { HomeGame, HomeGames } from "@/lib/home_games/use_home_games";
import { useHomeGames } from "@/lib/home_games/use_home_games";
import type { GameItem } from "@/pages/home/mods/game_items";

/** One of Home's games an event can be played on: mm's id, Home's name for it, and its library entry (its picture). */
export type MainGame = { id: string; name: string; item: GameItem };

/** Home's games with rooms of their own (its chips, without a machine game's), in the order given. */
export function mainGames(chips: readonly HomeGame[]): MainGame[] {
  return chips.flatMap((c) => (c.caps.online ? [{ id: c.caps.online.id, name: c.label, item: c.item }] : []));
}

/** Home's games as this player's Home has them (their order too), and what their pictures need. */
export function useMainGames(): { games: MainGame[]; home: HomeGames; coversUrl: string | null } {
  const home = useHomeGames();
  const order = useGameChips((s) => s.order);
  const games = useMemo(() => mainGames(inSavedOrder(home.chips, order)), [home.chips, order]);
  return { games, home, coversUrl: home.library.coversUrl };
}

/**
 * The main game an event plays, by its settings' `pluginGame`: empty is Project+, and a release that was retired since
 * the event was made is the one after it (`onlineGame`, as everywhere in the launcher).
 */
export const mainGameOf = (pluginGame: string | undefined): OnlineGame => onlineGame(pluginGame || PPLUS_ONLINE_GAME);

/**
 * The TO's Other Games an event can be played on: every game of theirs that is not one of Home's. Brawl's disc alone
 * is left out while Brawl is on Home: picking "Brawl" there made an Other Games event of it, without its rooms.
 */
export function otherGamesFor(builds: readonly ModBuild[], main: readonly MainGame[]): ModBuild[] {
  const ids = new Set(main.map((g) => g.id));
  const catalogIds = new Set(
    ONLINE_GAMES.filter((g) => ids.has(g.id)).flatMap((g) => (g.catalogId ? [g.catalogId] : [])),
  );
  return builds.filter((b) => {
    if (b.catalogId) {
      return !catalogIds.has(b.catalogId);
    }
    if (b.plusFamily && ids.has(b.plusFamily)) {
      return false;
    }
    // Built in: Brawl Online's own Project+, or Brawl's disc alone.
    return !b.builtIn || (b.builtInGame === "brawl" && !catalogIds.has("vbrawl"));
  });
}

/** The name of what an event plays: Home's for a main game, the game's own in Other Games. */
export function eventGameName(settings: Pick<EventSettings, "game" | "pluginGame">, home: HomeGames): string {
  if (settings.game) {
    return settings.game.build.name;
  }
  const online = mainGameOf(settings.pluginGame);
  return home.chips.find((c) => c.caps.online?.id === online.id)?.label ?? online.name;
}

/** The library's entry of a main game, for its picture; undefined for one the library does not have. */
export const mainGameItem = (home: HomeGames, id: string): GameItem | undefined =>
  home.chips.find((c) => c.caps.online?.id === id)?.item ?? gameItemOfOnline(home.library.items, id);
