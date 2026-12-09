import { gameOfBuild } from "@common/game_stages";
import { buildName, ONLINE_GAMES, PPLUS_ONLINE_GAME, sameGameIds } from "@common/online_games";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useEffect, useMemo } from "react";
import { create } from "zustand";

import { chipLabel, gameItemOfOnline } from "@/lib/home_games/home_game";
import { useReplayFilter } from "@/lib/hooks/use_replay_filter";
import { GameArt } from "@/pages/home/mods/game_art";
import chipStyles from "@/pages/play/game_chips/game_chips.module.css";
import { DEFAULT_THEME_COLOR } from "@/styles/theme_color";

import styles from "./replay_game_chips.module.css";
import { useReplayGamesLibrary } from "./replay_games";

/**
 * The games some recordings were played on (their builds, replay_format.ts `gameBuild`), by mm's id, each once, in
 * the games table's order (Project+ first). A build no game names has none: its replays are always listed.
 */
export function replayGamesOf(builds: readonly (string | null | undefined)[]): string[] {
  const ids = new Set(builds.map((b) => gameOfBuild(b)).filter((id): id is string => id != null));
  const order = ONLINE_GAMES.map((g) => g.id);
  const rank = (id: string) => (order.includes(id) ? order.indexOf(id) : order.length);
  return [...ids].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
}

/** The games left out after a click on `game`'s chip: ticked or unticked, never every game of `games` left out. */
export function hiddenAfter(games: readonly string[], hidden: readonly string[], game: string): string[] {
  if (hidden.includes(game)) {
    return hidden.filter((g) => g !== game);
  }
  const ticked = games.filter((g) => !hidden.includes(g));
  return ticked.length === 1 && ticked[0] === game ? [...hidden] : [...hidden, game];
}

/** Whether a recording of this build is listed with these games left out (a build no game names always is). */
export function replayShown(gameBuild: string | null | undefined, hidden: readonly string[]): boolean {
  const id = gameOfBuild(gameBuild);
  return id == null || !hidden.includes(id);
}

/**
 * The filter's games (one icon each) for the games some recordings were played on (replayGamesOf's order): a game's
 * releases are one (Cobalt 1.34's and 1.35's replays under Cobalt's icon). `shown` is the release it is shown as
 * (the newest one of them with replays), `ids` every release of it in mm's table.
 */
export type ReplayFilterGame = { shown: string; ids: string[] };

export function replayFilterGames(games: readonly string[]): ReplayFilterGame[] {
  const out: ReplayFilterGame[] = [];
  for (const id of games) {
    if (!out.some((g) => g.ids.includes(id))) {
      out.push({ shown: id, ids: sameGameIds(id) });
    }
  }
  return out;
}

/**
 * The games left out (mm's ids) after a click on `game`'s icon: all its releases left out or brought back, never every
 * game of `games` left out; games left out that aren't in `games` (another folder's) stay so.
 */
export function hiddenAfterGame(
  games: readonly ReplayFilterGame[],
  hidden: readonly string[],
  game: ReplayFilterGame,
): string[] {
  const out = (g: ReplayFilterGame) => g.ids.every((id) => hidden.includes(id));
  if (out(game)) {
    return hidden.filter((id) => !game.ids.includes(id));
  }
  const ticked = games.filter((g) => !out(g));
  if (ticked.length === 1 && ticked[0] === game) {
    return [...hidden];
  }
  return [...hidden, ...game.ids.filter((id) => !hidden.includes(id))];
}

/** The games the open tab's recordings were played on (replayGamesOf), for the filter on the tabs' line. */
const useTabGames = create<{ games: readonly string[]; set: (games: readonly string[]) => void }>((set) => ({
  games: [],
  set: (games) => set({ games }),
}));

/** A tab says which games its recordings were played on (the filter on the tabs' line shows them while it is open). */
export function usePublishReplayGames(games: readonly string[]) {
  const set = useTabGames((s) => s.set);
  const key = games.join(",");
  useEffect(() => {
    set(games);
    return () => set([]);
    // (by value: a new array of the same games changes nothing)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, set]);
}

/**
 * The Replays and Highlights tabs' game filter, right of the tabs: the games the open tab's replays were played on, as
 * their pictures alone (Home's chips folded, as Spectate's filter), all ticked at first; a click leaves a game's
 * replays out or brings them back (one stays ticked). Their own, not Home's ticks. None with replays of one game only.
 */
export const ReplayGameFilter = React.memo(function ReplayGameFilter() {
  const tabGames = useTabGames((s) => s.games);
  const hidden = useReplayFilter((s) => s.hiddenGames);
  const setHidden = useReplayFilter((s) => s.setHiddenGames);
  const library = useReplayGamesLibrary();
  const games = useMemo(() => replayFilterGames(tabGames), [tabGames]);
  if (games.length < 2) {
    return null;
  }
  return (
    <div className={styles.filter} data-testid="replay-game-filter">
      {games.map((game) => {
        const id = game.shown;
        const item = library ? gameItemOfOnline(library.items, id) : undefined;
        const name = item ? chipLabel(item) : id === PPLUS_ONLINE_GAME ? "Project+" : buildName(id) ?? id;
        // Home's chips' fill: the game's colour, Project+'s the launcher's own.
        const color = id === PPLUS_ONLINE_GAME ? DEFAULT_THEME_COLOR : themeColorOf(id);
        const on = !game.ids.every((g) => hidden.includes(g));
        return (
          <Tooltip key={id} title={name} placement="top" enterDelay={300} disableInteractive={true}>
            <button
              type="button"
              className={clsx(chipStyles.chip, chipStyles.iconOnly, on && chipStyles.on, styles.toggle)}
              style={on && color ? { backgroundColor: color, borderColor: color } : undefined}
              aria-pressed={on}
              aria-label={name}
              onClick={() => setHidden(hiddenAfterGame(games, hidden, game))}
              data-testid={`replay-game-chip-${id}`}
            >
              {item && library ? (
                <span className={clsx(chipStyles.art, styles.art)}>
                  <GameArt item={item} coversUrl={library.coversUrl} size={22} />
                </span>
              ) : (
                <span className={styles.initial}>{name.charAt(0)}</span>
              )}
            </button>
          </Tooltip>
        );
      })}
    </div>
  );
});

/** A game's colour: its own, else (a release the menu doesn't have, as Cobalt 1.34) its newest release's. */
function themeColorOf(id: string): string | undefined {
  return sameGameIds(id)
    .map((g) => ONLINE_GAMES.find((o) => o.id === g)?.themeColor)
    .find(Boolean);
}
