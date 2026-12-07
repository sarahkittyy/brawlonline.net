import { gameOfBuild } from "@common/game_stages";
import { buildName, ONLINE_GAMES, onlineGame, PPLUS_ONLINE_GAME } from "@common/online_games";
import { clsx } from "clsx";
import React, { useMemo } from "react";

import { onlineGameOf } from "@/lib/home_games/home_game";
import { useLibrary } from "@/lib/home_games/use_library";
import { useReplayFilter } from "@/lib/hooks/use_replay_filter";
import { GameArt } from "@/pages/home/mods/game_art";
import styles from "@/pages/play/game_chips/game_chips.module.css";
import { DEFAULT_THEME_COLOR } from "@/styles/theme_color";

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
 * The Replays and Highlights tabs' game chips (Sarah's board, card 1298: "like, the filter bubbles"): one per game the
 * list's replays were played on, Home's chips' look, all ticked at first; a click leaves a game's replays out or
 * brings them back (one stays ticked). Their own, not Home's ticks. None with replays of one game only.
 */
export const ReplayGameChips = React.memo(function ReplayGameChips({ games }: { games: readonly string[] }) {
  const hidden = useReplayFilter((s) => s.hiddenGames);
  const setHidden = useReplayFilter((s) => s.setHiddenGames);
  const library = useLibrary();
  const chips = useMemo(
    () =>
      games.map((id) => {
        const item = library.items.find((i) => onlineGameOf(i)?.id === id) ?? null;
        const label = id === PPLUS_ONLINE_GAME ? "Project+" : buildName(id) ?? id;
        const color = id === PPLUS_ONLINE_GAME ? DEFAULT_THEME_COLOR : onlineGame(id).themeColor;
        return { id, item, label, color };
      }),
    [games, library.items],
  );
  if (games.length < 2) {
    return null;
  }
  return (
    <div className={styles.row} data-testid="replay-game-chips">
      {chips.map(({ id, item, label, color }) => {
        const on = !hidden.includes(id);
        return (
          <button
            key={id}
            type="button"
            className={clsx(styles.chip, on && styles.on)}
            style={on && color ? { backgroundColor: color, borderColor: color } : undefined}
            aria-pressed={on}
            onClick={() => setHidden(hiddenAfter(games, hidden, id))}
            data-testid={`replay-game-chip-${id}`}
          >
            {item && <GameArt item={item} coversUrl={library.coversUrl} size={24} className={styles.art} />}
            <span className={styles.label}>{label}</span>
          </button>
        );
      })}
    </div>
  );
});
