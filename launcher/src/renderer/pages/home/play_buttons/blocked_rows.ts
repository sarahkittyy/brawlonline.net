import type { GamesState } from "@dolphin/games/types";

import type { HomeGame } from "@/lib/home_games/use_home_games";
import { isPlayableNow } from "@/lib/queue/use_launcher_search";
import { needsDownload } from "@/pages/home/mods/game_items";

/** How long Play's rows stay greyed out before main.log says why (the library and the catalog load first). */
export const BLOCKED_LOG_MS = 10_000;

/**
 * Why Home's Play rows are greyed out, for main.log: every ticked game with a search still has to be downloaded. Each
 * such game with what its files are doing, and `onlineGame`, the client's game; null while one of them can be played.
 * Bug report #991 (launcher 0.2.65, Windows 10): "it just loads forever" from Play Unranked, with REX the client's
 * game and its files never downloaded, and nothing in the report said which games were ticked.
 */
export function blockedPlayText(
  games: readonly HomeGame[],
  state: Pick<GamesState, "job" | "queued" | "error"> | null,
  onlineGame: string,
): string | null {
  const searched = games.filter((g) => g.caps.unranked || g.caps.ranked || g.caps.twos);
  if (searched.length === 0 || searched.some((g) => !g.caps.online || isPlayableNow(g))) {
    return null;
  }
  const files = (g: HomeGame): string => {
    const id = g.item.entry?.game.id;
    if (id && state?.job?.id === id) {
      return `downloading, ${state.job.phase} ${state.job.done} of ${state.job.total}`;
    }
    if (id && state?.queued?.includes(id)) {
      return "waiting for another download";
    }
    const why = g.item.missing
      ? "its files are gone"
      : needsDownload(g.item) === "update"
      ? "an older release"
      : "not here";
    return id && state?.error?.id === id ? `${why}; its download failed: ${state.error.message}` : why;
  };
  const list = searched.map((g) => `${g.label} (${files(g)})`).join(", ");
  return `Play is greyed out: no ticked game can be played yet: ${list}; the client's game is ${onlineGame}`;
}
