/**
 * The filter's list (highlight_filter.tsx): the strings that fit, searched for in the launcher's database by the
 * replays crate (highlights/string_search.rs), which looks through the replays once, the first time the filter is
 * used. While it does, the search is done again every few seconds, so the list fills as they are found.
 */
import type { GameHighlights, HighlightCriteria, HighlightStringsFound } from "@replays/highlights/types";
import { useEffect, useRef, useState } from "react";

import { useServices } from "@/services";

import type { favoriteKey } from "../replay_file_stats/highlights/favorites";

/** While the replays are looked through, the list is searched for again this often. */
const AGAIN_MS = 3000;

type Progress = { done: number; total: number };

type Options = {
  criteria: HighlightCriteria;
  /** The list is the filter's (it is on, and the list one it filters). */
  on: boolean;
  /** Its menu is open: the replays are looked through already. */
  open: boolean;
  whose: "all" | "mine" | "opponents";
  order: "newest" | "best";
};

export const useFilteredHighlights = ({ criteria, on, open, whose, order }: Options) => {
  const { replayService } = useServices();
  const [progress, setProgress] = useState<Progress | null>(null);
  const [found, setFound] = useState<HighlightStringsFound | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [round, setRound] = useState(0);
  const wanted = on || open;

  // From the first time it is wanted while the page is open.
  const [started, setStarted] = useState(false);
  useEffect(() => {
    if (wanted) {
      setStarted(true);
    }
  }, [wanted]);
  useEffect(() => {
    if (!started) {
      return;
    }
    let live = true;
    const off = replayService.onHighlightStrings((p) => live && setProgress(p));
    replayService
      .findHighlightStrings()
      .then((p) => live && setProgress((now) => now ?? p))
      .catch((err) => live && setError(err instanceof Error ? err.message : String(err)));
    return () => {
      live = false;
      off();
    };
  }, [replayService, started]);

  const finding = progress !== null && progress.done < progress.total;
  // (One more once the last replay is done.)
  const wasFinding = useRef(false);
  useEffect(() => {
    if (!on) {
      return;
    }
    if (finding) {
      wasFinding.current = true;
      const timer = setInterval(() => setRound((r) => r + 1), AGAIN_MS);
      return () => clearInterval(timer);
    }
    if (wasFinding.current) {
      wasFinding.current = false;
      setRound((r) => r + 1);
    }
    return;
  }, [on, finding]);

  useEffect(() => {
    if (!on) {
      setFound(null);
      return;
    }
    let live = true;
    replayService
      .searchHighlightStrings({ criteria, whose, order })
      .then((answer) => {
        if (live) {
          setFound(answer);
          setError(null);
        }
      })
      .catch((err) => live && setError(err instanceof Error ? err.message : String(err)));
    return () => {
      live = false;
    };
  }, [replayService, on, criteria, whose, order, round]);

  return { found, progress, finding, error };
};

/**
 * The starred highlights only the filter finds: the detector's list doesn't have them, and Favorites keeps them with
 * the filter off. `keys` are favorites.ts's (path|kind|start frame), asked for when `on`.
 */
export const useStarredStrings = (keys: ReadonlySet<ReturnType<typeof favoriteKey>>, on: boolean): GameHighlights[] => {
  const { replayService } = useServices();
  const [games, setGames] = useState<GameHighlights[]>([]);
  useEffect(() => {
    if (!on) {
      return;
    }
    const starred = [...keys].flatMap((key) => {
      const [, path, frame] = /^(.*)\|highlight\|(-?\d+)$/.exec(key) ?? [];
      return path === undefined ? [] : [{ path, startFrame: Number(frame) }];
    });
    if (starred.length === 0) {
      setGames([]);
      return;
    }
    let live = true;
    replayService
      .starredHighlightStrings(starred)
      .then((answer) => live && setGames(answer.games))
      .catch((err) => console.warn("starred highlights:", err));
    return () => {
      live = false;
    };
  }, [replayService, keys, on]);
  return games;
};
