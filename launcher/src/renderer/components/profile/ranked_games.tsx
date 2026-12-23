import { ONLINE_GAMES, PPLUS_ONLINE_GAME, rankedGameParam } from "@common/online_games";
import StarRoundedIcon from "@mui/icons-material/StarRounded";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useEffect, useMemo } from "react";

import { useGames, watchGames } from "@/lib/games/use_games";
import { CHIP_GAMES } from "@/lib/home_games/use_library";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";
import { catalogKey } from "@/pages/home/mods/game_items";

import styles from "./profile.module.css";

/**
 * A game a profile shows the Ranked of (docs/design/profiles.md §11): Home's chip games, Project+ first, that have
 * Ranked.
 */
export type RankedGame = {
  /** Its ladder as `?game=` and PlayerProfile.primaryGame name it; "" for Project+. */
  ladder: string;
  /** mm's id of the build the launcher plays (`pplus`, `cobalt-1.35`). */
  id: string;
  name: string;
  /** Its catalog game, for its picture; none for Project+. */
  catalogId?: string;
};

export const RANKED_GAMES: readonly RankedGame[] = [PPLUS_ONLINE_GAME, ...CHIP_GAMES].flatMap((key): RankedGame[] => {
  const g =
    key === PPLUS_ONLINE_GAME
      ? ONLINE_GAMES.find((o) => o.id === PPLUS_ONLINE_GAME)
      : ONLINE_GAMES.find((o) => o.catalogId === key && o.ranked);
  if (!g || !g.ranked) {
    return [];
  }
  return [
    { ladder: rankedGameParam(g.id) ?? "", id: g.id, name: g.name, ...(g.catalogId ? { catalogId: g.catalogId } : {}) },
  ];
});

/** The game of a ladder (PlayerProfile.primaryGame, the leaderboard's `?game=`); null for one the launcher hasn't. */
export function rankedGameOf(ladder: string | null | undefined): RankedGame | null {
  return RANKED_GAMES.find((g) => g.ladder === (ladder ?? "")) ?? null;
}

/**
 * The game whose Ranked the hover cards and profiles opened from here show, in place of the player's own choice: the
 * leaderboard's game on the leaderboard. Null (the default): the player's choice.
 */
export const ProfileGameContext = React.createContext<string | null>(null);

const PPLUS_ITEM: GameItem = {
  key: "pplus",
  name: "Project+",
  pplus: true,
  inQueue: 0,
  inGame: 0,
  starred: false,
  lastPlayed: 0,
};

const RANKED_GAME_SIZE = 30;

/** A game's picture as Home's chips show it: Project+'s logo, a mod's from the catalog (none until it is read). */
export const RankedGameArt = ({ game, size }: { game: Pick<RankedGame, "name" | "catalogId">; size: number }) => {
  useEffect(() => watchGames(), []);
  const entry = useGames((s) =>
    game.catalogId ? s.state?.games.find((e) => e.game.id === game.catalogId) : undefined,
  );
  const coversUrl = useGames((s) => s.state?.coversUrl ?? null);
  const item = useMemo<GameItem>(
    () =>
      game.catalogId
        ? { ...PPLUS_ITEM, key: catalogKey(game.catalogId), name: game.name, pplus: false, entry }
        : PPLUS_ITEM,
    [game, entry],
  );
  return <GameArt item={item} coversUrl={coversUrl} size={size} />;
};

/**
 * The games' pictures in a row, each in a square as on Home's Games page (a box art inside it, whole), the picked one
 * ringed. In edit mode (`editing`) they pick the game the profile shows first instead, starred.
 */
export const RankedGamePicks = ({
  selected,
  primary,
  editing,
  onPick,
}: {
  /** The ladder shown. */
  selected: string;
  /** The player's own choice (PlayerProfile.primaryGame). */
  primary: string;
  editing: boolean;
  onPick: (ladder: string) => void;
}) => (
  <div className={styles.rankedGames} data-testid="profile-ranked-games">
    {RANKED_GAMES.map((g) => {
      const on = g.ladder === selected;
      const isPrimary = g.ladder === primary;
      const label = isPrimary && editing ? `${g.name} (primary)` : g.name;
      return (
        <Tooltip key={g.id} title={label} placement="top" enterDelay={300} disableInteractive={true}>
          <button
            type="button"
            className={clsx(styles.rankedGame, on && styles.rankedGameOn)}
            aria-pressed={on}
            aria-label={label}
            onClick={() => onPick(g.ladder)}
            data-testid={`profile-ranked-game-${g.id}`}
            data-primary={(editing && isPrimary) || undefined}
          >
            <RankedGameArt game={g} size={RANKED_GAME_SIZE} />
            {editing && isPrimary && (
              <span className={styles.rankedGameStar}>
                <StarRoundedIcon sx={{ fontSize: 12 }} />
              </span>
            )}
          </button>
        </Tooltip>
      );
    })}
  </div>
);

/**
 * The hover card's mark of the game its rank is (docs/design/profiles.md §11): the game's picture in a circle, its
 * name on hover (a plain title: the card is a tooltip itself). A box art (Brawl's) fills the circle, cropped; a logo
 * fits inside it.
 */
export const RankedGameDot = ({ game }: { game: RankedGame }) => {
  const cover = useGames((s) =>
    game.catalogId ? s.state?.games.find((e) => e.game.id === game.catalogId)?.game.art?.cover ?? false : false,
  );
  return (
    <span
      className={styles.rankedGameDot}
      title={game.name}
      data-cover={cover || undefined}
      data-testid={`mini-ranked-game-${game.id}`}
    >
      <RankedGameArt game={game} size={22} />
    </span>
  );
};
