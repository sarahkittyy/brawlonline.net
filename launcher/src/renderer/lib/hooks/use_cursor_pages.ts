import type { InfiniteData, QueryKey } from "@tanstack/react-query";
import { hashKey, keepPreviousData, useInfiniteQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef } from "react";

/** A page of a keyset-paginated list: `next` is the cursor of the page after it, null on the last. */
export type CursorPage<T> = { items: T[]; next: string | null };

/** Retries of one page after 429 answers before the list shows an error with a Retry button. */
export const MAX_RATE_LIMIT_RETRIES = 4;
const BASE_BACKOFF_MS = 2000;
const MAX_BACKOFF_MS = 60_000;
/** A `refresh` list is looked at again at most this often (a window focused again and again in a row). */
export const REFRESH_MIN_MS = 15_000;

/** A 429 from the accounts API (`AccountsError` with status 429 / code `rate_limited`). */
export function isRateLimited(err: unknown): boolean {
  if (err == null || typeof err !== "object") {
    return false;
  }
  const e = err as { status?: unknown; code?: unknown };
  return e.status === 429 || e.code === "rate_limited";
}

/**
 * How long to wait before retry `attempt` (0-based) of a rate-limited page: the server's
 * `Retry-After` when it sent one, else 2 s doubling up to a minute.
 */
export function retryDelayMs(err: unknown, attempt: number): number {
  const retryAfter = (err as { retryAfter?: unknown } | null)?.retryAfter;
  if (typeof retryAfter === "number" && Number.isFinite(retryAfter) && retryAfter >= 0) {
    return Math.min(retryAfter * 1000, MAX_BACKOFF_MS);
  }
  return Math.min(BASE_BACKOFF_MS * 2 ** Math.max(0, attempt), MAX_BACKOFF_MS);
}

export type CursorPages<T> = {
  items: T[];
  /** The first page's extra data (for example the leaderboard's `total`). */
  firstPage: CursorPage<T> | undefined;
  /** The first page is loading (with `keepPrevious`, only when there is no earlier list to show). */
  isLoading: boolean;
  /** With `keepPrevious`: the items are the previous key's while this key's first page loads. */
  isPrevious: boolean;
  /** A page after the first is loading (or waiting to retry). */
  isLoadingMore: boolean;
  hasMore: boolean;
  /** Seconds until the next try of a rate-limited page, while it waits; else null. */
  rateLimitedFor: number | null;
  /** The last page failed for good (a 429 after every retry, or another error). */
  error: Error | null;
  /** Loads the next page, unless one is loading, the list is complete or it failed. */
  loadMore: () => void;
  /** Tries the failed page again. */
  retry: () => void;
};

/**
 * A keyset-paginated list loaded one page at a time: the first page on mount, then the next
 * only when `loadMore` is called (the list calls it when the user scrolls near its bottom).
 * Stops at `next: null`. A 429 is retried after the server's `Retry-After` (or a growing
 * backoff); other errors, and a 429 after {@link MAX_RATE_LIMIT_RETRIES} retries, stop loading
 * until `retry` is called. With `refresh`, the first page is fetched again on every mount and
 * when the window regains focus or shows again (at most every {@link REFRESH_MIN_MS}; the app's
 * default keeps the first load for the whole run): the same first page keeps every page loaded as
 * it is, another one (a new match, a new ruleset) starts the list again from it. Every loaded page
 * was fetched again each time before (board card, 2026-12-15).
 * With `keepPrevious`, a new `queryKey` (a new search) keeps showing the last key's list until
 * its own first page arrives, instead of an empty list. `staleTime` is how long a key's loaded
 * pages are used as they are when it comes back (the app's default: refetched at once).
 */
export function useCursorPages<T>({
  queryKey,
  fetchPage,
  enabled = true,
  refresh = false,
  keepPrevious = false,
  staleTime,
}: {
  queryKey: QueryKey;
  fetchPage: (cursor: string | undefined) => Promise<CursorPage<T>>;
  enabled?: boolean;
  refresh?: boolean;
  keepPrevious?: boolean;
  staleTime?: number;
}): CursorPages<T> {
  const query = useInfiniteQuery({
    queryKey,
    queryFn: ({ pageParam }) => fetchPage(pageParam),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last: CursorPage<T>) => last.next ?? undefined,
    enabled,
    refetchOnMount: refresh ? false : undefined,
    refetchOnWindowFocus: refresh ? false : undefined,
    retry: (failures, err) => isRateLimited(err) && failures < MAX_RATE_LIMIT_RETRIES,
    retryDelay: (attempt, err) => retryDelayMs(err, attempt),
    placeholderData: keepPrevious ? keepPreviousData : undefined,
    staleTime,
  });
  const {
    data,
    hasNextPage,
    isFetching,
    isError,
    isPlaceholderData,
    fetchNextPage,
    refetch,
    failureCount,
    failureReason,
  } = query;

  useFirstPageRefresh(refresh && enabled, queryKey, fetchPage);

  const items = useMemo(() => data?.pages.flatMap((p) => p.items) ?? [], [data]);
  const waiting = isFetching && failureCount > 0 && isRateLimited(failureReason);
  const rateLimitedFor = waiting ? Math.ceil(retryDelayMs(failureReason, failureCount - 1) / 1000) : null;

  const loadMore = useCallback(() => {
    if (hasNextPage && !isFetching && !isError && !isPlaceholderData) {
      // Joins a fetch already under way (the rendered state can lag a call behind) instead of
      // cancelling and repeating it.
      void fetchNextPage({ cancelRefetch: false });
    }
  }, [hasNextPage, isFetching, isError, isPlaceholderData, fetchNextPage]);

  const retry = useCallback(() => {
    if (isFetching) {
      return;
    }
    if (data == null) {
      void refetch({ cancelRefetch: false });
    } else {
      void fetchNextPage({ cancelRefetch: false });
    }
  }, [isFetching, data, refetch, fetchNextPage]);

  return {
    items,
    firstPage: data?.pages[0],
    isLoading: query.isPending && enabled,
    isPrevious: isPlaceholderData,
    isLoadingMore: query.isFetchingNextPage,
    hasMore: Boolean(hasNextPage),
    rateLimitedFor,
    error: isError && !isFetching ? (query.error as Error) : null,
    loadMore,
    retry,
  };
}

/**
 * `refresh`'s look at a list: on mount, and when the window is focused or shown again, its first page is fetched; the
 * list starts again from it when it differs from the one shown. Nothing when the list isn't loaded yet (the query
 * fetches it itself) or a page is loading.
 */
function useFirstPageRefresh<T>(
  on: boolean,
  queryKey: QueryKey,
  fetchPage: (cursor: string | undefined) => Promise<CursorPage<T>>,
) {
  const queryClient = useQueryClient();
  const lookedAt = useRef(0);
  const key = hashKey(queryKey);
  const keyRef = useRef(queryKey);
  keyRef.current = queryKey;
  useEffect(() => {
    if (!on) {
      return;
    }
    const look = () => {
      const queryKey = keyRef.current;
      if (document.hidden || Date.now() - lookedAt.current < REFRESH_MIN_MS) {
        return;
      }
      const shown = queryClient.getQueryData<InfiniteData<CursorPage<T>, string | undefined>>(queryKey);
      if (!shown) {
        // Not loaded yet: the query reads its first page itself now.
        lookedAt.current = Date.now();
        return;
      }
      if (queryClient.isFetching({ queryKey, exact: true }) > 0) {
        return;
      }
      lookedAt.current = Date.now();
      fetchPage(undefined)
        .then((first) => {
          // Not over a list that changed meanwhile (a page loaded, Retry).
          if (
            queryClient.getQueryData(queryKey) !== shown ||
            JSON.stringify(first) === JSON.stringify(shown.pages[0])
          ) {
            return;
          }
          queryClient.setQueryData<InfiniteData<CursorPage<T>, string | undefined>>(queryKey, {
            pages: [first],
            pageParams: [undefined],
          });
        })
        .catch(() => undefined);
    };
    // Another list (another mode, another search) is looked at once.
    lookedAt.current = 0;
    look();
    const onVisible = () => !document.hidden && look();
    window.addEventListener("focus", look);
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      window.removeEventListener("focus", look);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [on, key, fetchPage, queryClient]);
}
