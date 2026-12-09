// The games' pictures on the Replays page (its tabs' game filter, and a mod's own fighter's stock), read from the
// library once for the whole page.
import { gameOfBuild, isPPlus } from "@common/game_stages";
import React, { useCallback, useContext, useMemo } from "react";

import { gameItemOfOnline } from "@/lib/home_games/home_game";
import { useLibrary } from "@/lib/home_games/use_library";
import { getCharacterIcon, getGameCharacterIcon } from "@/lib/utils";
import { gameArtSources } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";

export type ReplayGamesLibrary = { items: readonly GameItem[]; coversUrl: string | null };

const ReplayGamesContext = React.createContext<ReplayGamesLibrary | null>(null);

/** The library for the Replays page's games (none in tests and stories: P+'s icons, the filter's initials). */
export const ReplayGamesProvider = ({ children }: React.PropsWithChildren) => {
  const library = useLibrary();
  const value = useMemo(
    () => ({ items: library.items, coversUrl: library.coversUrl }),
    [library.items, library.coversUrl],
  );
  return <ReplayGamesContext.Provider value={value}>{children}</ReplayGamesContext.Provider>;
};

export const useReplayGamesLibrary = () => useContext(ReplayGamesContext);

/** A game's picture (mm's id), as Home's chips show it; null when the library has not that game. */
export function gameArtUrl(library: ReplayGamesLibrary | null, game: string | null): string | null {
  if (!library || !game) {
    return null;
  }
  const item = gameItemOfOnline(library.items, game);
  return item ? gameArtSources(item, library.coversUrl)[0]?.url ?? null : null;
}

/**
 * The stock icons of a recording's characters (its `gameBuild`): P+'s icon of the character, also in a mod's game when
 * P+ has that character; a mod's own fighter (REX's Cloud, Cobalt's own) gets the game's picture, as on Spectate.
 */
export function useRecordingCharacterIcon(
  gameBuild: string | null | undefined,
): (characterId: number | undefined, costume?: number) => string {
  const library = useReplayGamesLibrary();
  const game = gameOfBuild(gameBuild);
  return useCallback(
    (characterId, costume = 0) => {
      if (characterId == null || isPPlus(game)) {
        return getCharacterIcon(characterId, costume);
      }
      return (
        getGameCharacterIcon(game, characterId, costume) ??
        gameArtUrl(library, game) ??
        getCharacterIcon(characterId, costume)
      );
    },
    [game, library],
  );
}
