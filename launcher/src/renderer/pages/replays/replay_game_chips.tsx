import { gameOfBuild } from "@common/game_stages";
import { buildName, ONLINE_GAMES, PPLUS_ONLINE_GAME, sameGameIds } from "@common/online_games";
import RefreshIcon from "@mui/icons-material/Refresh";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useEffect, useMemo } from "react";
import { create } from "zustand";

import { chipLabel, gameItemOfOnline } from "@/lib/home_games/home_game";
import { useReplayFilter } from "@/lib/hooks/use_replay_filter";
import { GameArt } from "@/pages/home/mods/game_art";
import chipStyles from "@/pages/play/game_chips/game_chips.module.css";
import { DEFAULT_THEME_COLOR } from "@/styles/theme_color";

import { ReplayBrowserMessages as Messages } from "./replay_browser/replay_browser.messages";
import styles from "./replay_game_chips.module.css";
import { useReplayGamesLibrary } from "./replay_games";

/**
 * The games some recordings were played on (their builds, the replays crate's replay_format.rs `gameBuild`), by mm's id, each once, in
 * the games table's order (Project+ first). A build no game names has none: its replays are always listed.
 */
export function replayGamesOf(builds: readonly (string | null | undefined)[]): string[] {
  const ids = new Set(builds.map((b) => gameOfBuild(b)).filter((id): id is string => id != null));
  return [...ids].sort(byGameOrder);
}

/** The games table's order (Project+ first), unknown ids last. */
const gameRank = (id: string) => {
  const order = ONLINE_GAMES.map((g) => g.id);
  return order.includes(id) ? order.indexOf(id) : order.length;
};
const byGameOrder = (a: string, b: string) => gameRank(a) - gameRank(b) || a.localeCompare(b);

/**
 * Whether a recording of this build is listed with these games picked: every one with none picked, else only the
 * picked games' (a build no game names is then not).
 */
export function replayShown(gameBuild: string | null | undefined, picked: readonly string[]): boolean {
  if (picked.length === 0) {
    return true;
  }
  const id = gameOfBuild(gameBuild);
  return id != null && picked.includes(id);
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
 * The filter's icons: the open tab's games (replayFilterGames), and the picked games it has no replays of (a picked
 * game keeps its icon, so it can be unpicked), in the games table's order.
 */
export function filterGamesWithPicked(tabGames: readonly string[], picked: readonly string[]): ReplayFilterGame[] {
  const games = replayFilterGames(tabGames);
  const extra = replayFilterGames([...picked].sort(byGameOrder)).filter(
    (p) => !games.some((g) => g.ids.some((id) => p.ids.includes(id))),
  );
  return [...games, ...extra].sort((a, b) => byGameOrder(a.shown, b.shown));
}

/** Whether a game's icon is picked: all its releases are. */
export const gamePicked = (picked: readonly string[], game: ReplayFilterGame) =>
  game.ids.every((id) => picked.includes(id));

/**
 * The games picked (mm's ids) after a click on `game`'s icon: all its releases picked, or unpicked when they were.
 * None picked lists every game's replays.
 */
export function pickedAfterGame(picked: readonly string[], game: ReplayFilterGame): string[] {
  if (gamePicked(picked, game)) {
    return picked.filter((id) => !game.ids.includes(id));
  }
  return [...picked, ...game.ids.filter((id) => !picked.includes(id))];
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
 * The Replays and Highlights tabs' game filter, at the tabs' line's right end: the games the open tab's replays were
 * played on, as their pictures alone (Home's chips folded), as Spectate's filter (board card, 2026-12-09): none picked
 * at first, which lists every game's replays; a click picks a game (several can be), listing only theirs, and with any
 * picked, Reset (a round arrow after them) unpicks them all. Their own, not Home's ticks. None with replays of one game
 * only and none picked.
 */
export const ReplayGameFilter = React.memo(function ReplayGameFilter() {
  const tabGames = useTabGames((s) => s.games);
  const picked = useReplayFilter((s) => s.pickedGames);
  const setPicked = useReplayFilter((s) => s.setPickedGames);
  const library = useReplayGamesLibrary();
  const games = useMemo(() => filterGamesWithPicked(tabGames, picked), [tabGames, picked]);
  if (games.length < 2 && picked.length === 0) {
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
        const on = gamePicked(picked, game);
        return (
          <Tooltip key={id} title={name} placement="top" enterDelay={300} disableInteractive={true}>
            <button
              type="button"
              className={clsx(chipStyles.chip, chipStyles.iconOnly, on && chipStyles.on, styles.toggle)}
              style={on && color ? { backgroundColor: color, borderColor: color } : undefined}
              aria-pressed={on}
              aria-label={name}
              onClick={() => setPicked(pickedAfterGame(picked, game))}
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
      {picked.length > 0 && (
        <Tooltip title={Messages.resetGameFilter()} placement="top" enterDelay={300} disableInteractive={true}>
          <IconButton
            size="small"
            sx={{ color: "var(--text-secondary)" }}
            aria-label={Messages.resetGameFilter()}
            onClick={() => setPicked([])}
            data-testid="replay-game-filter-reset"
          >
            <RefreshIcon fontSize="small" />
          </IconButton>
        </Tooltip>
      )}
    </div>
  );
});

/** A game's colour: its own, else (a release the menu doesn't have, as Cobalt 1.34) its newest release's. */
function themeColorOf(id: string): string | undefined {
  return sameGameIds(id)
    .map((g) => ONLINE_GAMES.find((o) => o.id === g)?.themeColor)
    .find(Boolean);
}
