// The games' pictures on the Replays page (its tabs' game filter, and a mod's own fighter's stock), read from the
// library once for the whole page.
import { gameOfBuild, isPPlus } from "@common/game_stages";
import React, { useCallback, useContext, useMemo } from "react";

import { CharacterNameTooltip } from "@/components/character_name_tooltip";
import { gameItemOfOnline } from "@/lib/home_games/home_game";
import { useLibrary } from "@/lib/home_games/use_library";
import { getCharacterIcon, getGameCharacterIcon, getGameCharacterName, useEnsureGameCharacterIcons } from "@/lib/utils";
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

/**
 * A character's stock icon in a recording: an icon's address and the character's name, or (a mod's own fighter, without
 * a card of the mod) the game whose picture it is.
 */
export type RecordingStock = { src: string; name?: string } | { game: GameItem; coversUrl: string | null };

/**
 * The stock icons of a recording's characters (its `gameBuild`): P+'s, and in a mod's game the character's portrait from
 * the player's own card of the mod. Without that card: P+'s icon when P+ has the character, else (REX's Cloud, Cobalt's
 * own) the game's picture in a circle, as on Spectate. Drawn by RecordingStockIcon.
 */
export function useRecordingCharacterIcon(
  gameBuild: string | null | undefined,
): (characterId: number | undefined, costume?: number) => RecordingStock {
  const library = useReplayGamesLibrary();
  const game = gameOfBuild(gameBuild);
  const portraits = useEnsureGameCharacterIcons(game);
  return useCallback(
    (characterId, costume = 0) => {
      if (characterId == null || isPPlus(game)) {
        const name = characterId != null ? getGameCharacterName(game, characterId) : undefined;
        return { src: getCharacterIcon(characterId, costume), name };
      }
      const icon = getGameCharacterIcon(game, characterId, costume);
      if (icon) {
        return { src: icon, name: getGameCharacterName(game, characterId) };
      }
      const item = gameItemOf(library, game);
      return item
        ? { game: item, coversUrl: library?.coversUrl ?? null }
        : { src: getCharacterIcon(characterId, costume) };
    },
    // (portraits: getGameCharacterIcon and getGameCharacterName read them.)
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [game, library, portraits],
  );
}

/**
 * A recording's stock icon (useRecordingCharacterIcon), `size` px square: the icon, with the character's name as its
 * tooltip (`named` false: none, where a tooltip of its own is around it), or the game's picture round.
 */
export const RecordingStockIcon = ({
  stock,
  size,
  className,
  style,
  named = true,
}: {
  stock: RecordingStock;
  size: number;
  className?: string;
  style?: React.CSSProperties;
  named?: boolean;
}) =>
  "src" in stock ? (
    <CharacterNameTooltip name={named ? stock.name : undefined}>
      <img
        className={className}
        src={stock.src}
        width={size}
        height={size}
        style={{ objectFit: "contain", ...style }}
        alt={stock.name ?? ""}
      />
    </CharacterNameTooltip>
  ) : (
    <span className={className} style={{ display: "inline-grid", verticalAlign: "middle", ...style }}>
      <GameArt item={stock.game} coversUrl={stock.coversUrl} size={size} round={true} />
    </span>
  );
