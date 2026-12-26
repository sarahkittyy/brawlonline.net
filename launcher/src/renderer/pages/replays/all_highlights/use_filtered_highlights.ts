/**
 * The filter's list (highlight_filter.tsx): the strings that fit, searched for in the launcher's database by the
 * replays crate (highlights/string_search.rs), which looks through the replays once, the first time the filter is
 * used. While it does, the search is done again every few seconds, so the list fills as they are found.
 * One search is asked for at a time, then the newest one wanted (useSearch).
 */
import type {
  GameHighlights,
  HighlightCriteria,
  HighlightStringSearch,
  HighlightStringsFound,
} from "@replays/highlights/types";
import { useCallback, useEffect, useRef, useState } from "react";

import { useServices } from "@/services";

import type { favoriteKey } from "../replay_file_stats/highlights/favorites";

/** While the replays are looked through, the list is searched for again this often. */
const AGAIN_MS = 3000;

const sameSearch = (a: HighlightStringSearch, b: HighlightStringSearch) =>
  a.criteria === b.criteria && a.whose === b.whose && a.order === b.order;

/**
 * Asks for one search at a time, then for the last one wanted meanwhile: those between are never asked for (bug report
 * #1066). Each is of every replay's strings, thousands of rows, and the database does them in turn: quick picks
 * clicked faster than it answers left the list, and every other page's calls, waiting for all of them.
 */
const useSearch = (
  onAnswer: (found: HighlightStringsFound) => void,
  onError: (message: string) => void,
): ((search: HighlightStringSearch | null) => void) => {
  const { replayService } = useServices();
  /** The list's search now (null: none), and whether it is still to be asked for. */
  const wanted = useRef<HighlightStringSearch | null>(null);
  const toAsk = useRef(false);
  const asking = useRef(false);
  return useCallback(
    (search) => {
      wanted.current = search;
      toAsk.current = search !== null;
      if (asking.current) {
        return;
      }
      const run = async () => {
        asking.current = true;
        while (toAsk.current && wanted.current) {
          const asked = wanted.current;
          toAsk.current = false;
          // (The same search wanted again meanwhile, more replays looked through: this answer shows until that one's.)
          const current = () => wanted.current !== null && sameSearch(wanted.current, asked);
          try {
            const found = await replayService.searchHighlightStrings(asked);
            if (current()) {
              onAnswer(found);
            }
          } catch (err) {
            if (current()) {
              onError(err instanceof Error ? err.message : String(err));
            }
          }
        }
        asking.current = false;
      };
      void run();
    },
    [replayService, onAnswer, onError],
  );
};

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
  const search = useSearch(
    useCallback((answer: HighlightStringsFound) => {
      setFound(answer);
      setError(null);
    }, []),
    setError,
  );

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
      search(null);
      setFound(null);
      return;
    }
    search({ criteria, whose, order });
  }, [search, on, criteria, whose, order, round]);
  useEffect(() => () => search(null), [search]);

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
