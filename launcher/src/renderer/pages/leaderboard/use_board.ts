import type { UseQueryResult } from "@tanstack/react-query";
import { keepPreviousData, useQueries, useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { isRateLimited, MAX_RATE_LIMIT_RETRIES, retryDelayMs } from "@/lib/hooks/use_cursor_pages";
import { useServices } from "@/services";
import type { LeaderboardEntry, LeaderboardPage } from "@/services/backend/types";

/** Rows per page (the server's most). */
export const BOARD_PAGE = 100;
/** The view has to stay on the same pages this long before they are asked for. */
export const BOARD_PAUSE_MS = 150;

export type Board = {
  /** The player at a row (from 0), or undefined while its page isn't loaded. */
  entryAt: (index: number) => LeaderboardEntry | undefined;
  /** Every row of the pages at the view. */
  loaded: LeaderboardEntry[];
  /** Players on the board; undefined until the first page is here. */
  total: number | undefined;
  /** The rows are the last game's while this one's first page loads. */
  isPrevious: boolean;
  isLoading: boolean;
  isLoadingMore: boolean;
  rateLimitedFor: number | null;
  error: Error | null;
  retry: () => void;
};

/**
 * A game's whole leaderboard, its pages loaded by position: the first one, and those of the rows `from` to `to` (the
 * rows drawn) once the view has stayed on them for {@link BOARD_PAUSE_MS}. A page scrolled past is never asked for, so
 * the end of the board is one request away; loaded one after the other from the top, 6,000 players took over 120 of
 * them, against the server's 30 a minute (bug report #1188).
 */
export function useBoard({
  game,
  from,
  to,
  active,
  staleTime,
}: {
  game: string | undefined;
  from: number;
  to: number;
  /** The board is the list shown: only its first page (its total) is loaded otherwise. */
  active: boolean;
  staleTime: number;
}): Board {
  const { backendService } = useServices();
  const pageQuery = (page: number) => ({
    queryKey: ["leaderboardFrom", game, page],
    queryFn: () => backendService.fetchLeaderboardFrom(page * BOARD_PAGE + 1, BOARD_PAGE, game),
    staleTime,
    refetchOnMount: true,
    retry: (failures: number, err: unknown) => isRateLimited(err) && failures < MAX_RATE_LIMIT_RETRIES,
    retryDelay: (attempt: number, err: unknown) => retryDelayMs(err, attempt),
  });
  const first = useQuery<LeaderboardPage>({ ...pageQuery(0), placeholderData: keepPreviousData });
  const total = first.data?.total;

  const numbers: number[] = [];
  if (active && total != null && !first.isPlaceholderData) {
    const end = Math.min(to, total);
    for (let page = Math.max(1, Math.floor(from / BOARD_PAGE)); page * BOARD_PAGE < end; page++) {
      numbers.push(page);
    }
  }
  const wanted = `${game}:${numbers.join()}`;
  const [settled, setSettled] = useState(wanted);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(wanted), BOARD_PAUSE_MS);
    return () => clearTimeout(timer);
  }, [wanted]);
  // (Not asked for yet, a page still shows what was loaded of it before.)
  const rest = useQueries({ queries: numbers.map((page) => ({ ...pageQuery(page), enabled: settled === wanted })) });

  const pages = new Map<number, LeaderboardEntry[]>();
  [first, ...rest].forEach(({ data }, i) => {
    const page = i === 0 ? 0 : numbers[i - 1];
    // (An older server doesn't know `from` and answers with the top: not this page's rows.)
    if (data?.entries[0]?.position === page * BOARD_PAGE + 1) {
      pages.set(page, data.entries);
    }
  });

  const queries: UseQueryResult<LeaderboardPage>[] = [first, ...rest];
  const waiting = queries.find((q) => q.isFetching && q.failureCount > 0 && isRateLimited(q.failureReason));
  const failed = queries.filter((q) => q.isError && !q.isFetching);
  return {
    entryAt: (index) => pages.get(Math.floor(index / BOARD_PAGE))?.[index % BOARD_PAGE],
    loaded: [...pages.values()].flat(),
    total,
    isPrevious: first.isPlaceholderData,
    isLoading: first.isPending,
    isLoadingMore: false,
    rateLimitedFor: waiting ? Math.ceil(retryDelayMs(waiting.failureReason, waiting.failureCount - 1) / 1000) : null,
    error: failed[0]?.error ?? null,
    retry: () => failed.forEach((q) => void q.refetch()),
  };
}
