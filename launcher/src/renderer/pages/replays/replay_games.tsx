// The games' pictures on the Replays page (its tabs' game filter, and a mod's own fighter's stock), read from the
// library once for the whole page.
import { gameOfBuild, isPPlus } from "@common/game_stages";
import React, { useCallback, useContext, useMemo } from "react";

import { gameItemOfOnline } from "@/lib/home_games/home_game";
import { useLibrary } from "@/lib/home_games/use_library";
import { getCharacterIcon, getGameCharacterIcon } from "@/lib/utils";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";

export type ReplayGamesLibrary = { items: readonly GameItem[]; coversUrl: string | null };

/** The page's library (ReplayGamesProvider); stories give their own. */
export const ReplayGamesContext = React.createContext<ReplayGamesLibrary | null>(null);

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

/** A game's library item (mm's id); null when the library has not that game. */
function gameItemOf(library: ReplayGamesLibrary | null, game: string | null): GameItem | null {
  return library && game ? gameItemOfOnline(library.items, game) ?? null : null;
}

/** A character's stock icon in a recording: an icon's address, or (a mod's own fighter) the game whose picture it is. */
export type RecordingStock = { src: string } | { game: GameItem; coversUrl: string | null };

/**
 * The stock icons of a recording's characters (its `gameBuild`): P+'s icon of the character, also in a mod's game when
 * P+ has that character; a mod's own fighter (REX's Cloud, Cobalt's own) gets the game's picture in a circle, as on
 * Spectate. Drawn by RecordingStockIcon.
 */
export function useRecordingCharacterIcon(
  gameBuild: string | null | undefined,
): (characterId: number | undefined, costume?: number) => RecordingStock {
  const library = useReplayGamesLibrary();
  const game = gameOfBuild(gameBuild);
  return useCallback(
    (characterId, costume = 0) => {
      if (characterId == null || isPPlus(game)) {
        return { src: getCharacterIcon(characterId, costume) };
      }
      const icon = getGameCharacterIcon(game, characterId, costume);
      if (icon) {
        return { src: icon };
      }
      const item = gameItemOf(library, game);
      return item
        ? { game: item, coversUrl: library?.coversUrl ?? null }
        : { src: getCharacterIcon(characterId, costume) };
    },
    [game, library],
  );
}

/** A recording's stock icon (useRecordingCharacterIcon), `size` px square: the icon, or the game's picture round. */
export const RecordingStockIcon = ({
  stock,
  size,
  className,
  style,
}: {
  stock: RecordingStock;
  size: number;
  className?: string;
  style?: React.CSSProperties;
}) =>
  "src" in stock ? (
    <img className={className} src={stock.src} width={size} height={size} style={style} alt="" />
  ) : (
    <span className={className} style={{ display: "inline-grid", verticalAlign: "middle", ...style }}>
      <GameArt item={stock.game} coversUrl={stock.coversUrl} size={size} round={true} />
    </span>
  );
