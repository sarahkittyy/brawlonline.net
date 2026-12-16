import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import React from "react";
import { describe, expect, it, vi } from "vitest";

import type { CursorPage } from "./use_cursor_pages";
import {
  isRateLimited,
  MAX_RATE_LIMIT_RETRIES,
  REFRESH_MIN_MS,
  retryDelayMs,
  useCursorPages,
} from "./use_cursor_pages";

/** Rows 0..n-1 in pages of `size`; the cursor is the next row's index. Records every call. */
function fakeServer(n: number, size: number) {
  const calls: (string | undefined)[] = [];
  const failures: unknown[] = [];
  const fetchPage = async (cursor: string | undefined): Promise<CursorPage<number>> => {
    calls.push(cursor);
    const fail = failures.shift();
    if (fail) {
      throw fail;
    }
    const start = cursor ? Number(cursor) : 0;
    const end = Math.min(start + size, n);
    const items = Array.from({ length: end - start }, (_, i) => start + i);
    return { items, next: end < n ? String(end) : null };
  };
  return { calls, failures, fetchPage };
}

function wrapper() {
  // The app's defaults (create.tsx): no retries unless the query asks.
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false } } });
  return ({ children }: { children: React.ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
}

const rateLimited = (retryAfter?: number) =>
  Object.assign(new Error("Too many requests."), { code: "rate_limited", status: 429, retryAfter });

describe("useCursorPages", () => {
  it("loads the first page only, then one page per loadMore, and stops at next: null", async () => {
    const server = fakeServer(5, 2);
    const { result } = renderHook(() => useCursorPages({ queryKey: ["t1"], fetchPage: server.fetchPage }), {
      wrapper: wrapper(),
    });
    await waitFor(() => expect(result.current.items).toEqual([0, 1]));
    expect(server.calls).toEqual([undefined]);
    expect(result.current.hasMore).toBe(true);

    act(() => result.current.loadMore());
    // A second call while the page is loading does nothing.
    act(() => result.current.loadMore());
    await waitFor(() => expect(result.current.items).toEqual([0, 1, 2, 3]));
    expect(server.calls).toEqual([undefined, "2"]);

    act(() => result.current.loadMore());
    await waitFor(() => expect(result.current.items).toEqual([0, 1, 2, 3, 4]));
    expect(result.current.hasMore).toBe(false);
    act(() => result.current.loadMore());
    expect(server.calls).toEqual([undefined, "2", "4"]);
    expect(result.current.firstPage?.next).toBe("2");
  });

  it("waits out a 429 and retries the same page", async () => {
    const server = fakeServer(4, 2);
    const { result } = renderHook(() => useCursorPages({ queryKey: ["t2"], fetchPage: server.fetchPage }), {
      wrapper: wrapper(),
    });
    await waitFor(() => expect(result.current.items).toEqual([0, 1]));
    server.failures.push(rateLimited(0.3));
    act(() => result.current.loadMore());
    await waitFor(() => expect(result.current.rateLimitedFor).toBe(1));
    // While it waits, scrolling does not ask again.
    act(() => result.current.loadMore());
    await waitFor(() => expect(result.current.items).toEqual([0, 1, 2, 3]), { timeout: 3000 });
    expect(server.calls).toEqual([undefined, "2", "2"]);
    expect(result.current.rateLimitedFor).toBeNull();
    expect(result.current.error).toBeNull();
  });

  it("stops after an error until retry", async () => {
    const server = fakeServer(4, 2);
    server.failures.push(new Error("Could not reach the account server."));
    const { result } = renderHook(() => useCursorPages({ queryKey: ["t3"], fetchPage: server.fetchPage }), {
      wrapper: wrapper(),
    });
    await waitFor(() => expect(result.current.error?.message).toBe("Could not reach the account server."));
    // Not a 429: no automatic retry, and loadMore does nothing.
    act(() => result.current.loadMore());
    expect(server.calls).toEqual([undefined]);
    act(() => result.current.retry());
    await waitFor(() => expect(result.current.items).toEqual([0, 1]));
    expect(result.current.error).toBeNull();

    // A failed later page keeps the rows and retries from its own cursor.
    server.failures.push(new Error("boom"));
    act(() => result.current.loadMore());
    await waitFor(() => expect(result.current.error?.message).toBe("boom"));
    expect(result.current.items).toEqual([0, 1]);
    act(() => result.current.retry());
    await waitFor(() => expect(result.current.items).toEqual([0, 1, 2, 3]));
    expect(server.calls).toEqual([undefined, undefined, "2", "2"]);
  });

  it("with keepPrevious, shows the last key's list until the new key's first page arrives", async () => {
    let release: (() => void) | undefined;
    const fetchPage = (key: string) => async (): Promise<CursorPage<string>> => {
      if (key === "b") {
        await new Promise<void>((resolve) => (release = resolve));
      }
      return { items: [`${key}0`, `${key}1`], next: "more" };
    };
    const calls: string[] = [];
    const { result, rerender } = renderHook(
      ({ key }) =>
        useCursorPages({
          queryKey: ["t-keep", key],
          fetchPage: async () => {
            calls.push(key);
            return await fetchPage(key)();
          },
          keepPrevious: true,
        }),
      { wrapper: wrapper(), initialProps: { key: "a" } },
    );
    await waitFor(() => expect(result.current.items).toEqual(["a0", "a1"]));
    expect(result.current.isPrevious).toBe(false);

    rerender({ key: "b" });
    await waitFor(() => expect(result.current.isPrevious).toBe(true));
    expect(result.current.items).toEqual(["a0", "a1"]);
    expect(result.current.isLoading).toBe(false);
    // The old list's next page is not asked for while it stands in.
    act(() => result.current.loadMore());
    expect(calls).toEqual(["a", "b"]);

    act(() => release?.());
    await waitFor(() => expect(result.current.items).toEqual(["b0", "b1"]));
    expect(result.current.isPrevious).toBe(false);
  });

  it("gives up on a page after the 429 retries", async () => {
    const server = fakeServer(4, 2);
    for (let i = 0; i <= MAX_RATE_LIMIT_RETRIES; i++) {
      server.failures.push(rateLimited(0));
    }
    const { result } = renderHook(() => useCursorPages({ queryKey: ["t4"], fetchPage: server.fetchPage }), {
      wrapper: wrapper(),
    });
    await waitFor(() => expect(result.current.error).not.toBeNull());
    expect(server.calls.length).toBe(MAX_RATE_LIMIT_RETRIES + 1);
    expect(result.current.rateLimitedFor).toBeNull();
  });
});

describe("rate-limit backoff", () => {
  it("with refresh, fetches the list again on every mount; without, keeps the first load", async () => {
    // The app's defaults (create.tsx): a query mounted again keeps what it has.
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, refetchOnMount: false, refetchOnWindowFocus: false } },
    });
    const shared = ({ children }: { children: React.ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );
    // A set settles while the page is closed: the server has a new first row.
    let rows = [1, 0];
    const fetchPage = async (): Promise<CursorPage<number>> => ({ items: rows, next: null });
    const visit = async (refresh: boolean, key: string) => {
      const { result, unmount } = renderHook(() => useCursorPages({ queryKey: [key], fetchPage, refresh }), {
        wrapper: shared,
      });
      await waitFor(() => expect(result.current.isLoading).toBe(false));
      return { result, unmount };
    };
    for (const refresh of [true, false]) {
      rows = [1, 0];
      const key = `t-refresh-${refresh}`;
      (await visit(refresh, key)).unmount();
      rows = [2, 1, 0];
      const { result } = await visit(refresh, key);
      await waitFor(() => expect(result.current.items).toEqual(refresh ? [2, 1, 0] : [1, 0]));
    }
  });

  it("with refresh, a focus reads the first page alone: the same keeps every page, another starts from it", async () => {
    let first = 0;
    const calls: (string | undefined)[] = [];
    // Pages of two rows, newest first; `first` rows came since.
    const fetchPage = async (cursor: string | undefined): Promise<CursorPage<number>> => {
      calls.push(cursor);
      const start = cursor ? Number(cursor) : 0;
      const items = [start, start + 1].map((i) => first - i);
      return { items, next: start + 2 < 6 ? String(start + 2) : null };
    };
    const now = vi.spyOn(Date, "now");
    let clock = 1_000_000;
    now.mockImplementation(() => clock);
    try {
      const { result } = renderHook(() => useCursorPages({ queryKey: ["t-focus"], fetchPage, refresh: true }), {
        wrapper: wrapper(),
      });
      await waitFor(() => expect(result.current.items).toEqual([0, -1]));
      act(() => result.current.loadMore());
      await waitFor(() => expect(result.current.items).toEqual([0, -1, -2, -3]));
      expect(calls).toEqual([undefined, "2"]);

      // Focused again at once: not looked at (REFRESH_MIN_MS).
      act(() => void window.dispatchEvent(new Event("focus")));
      expect(calls).toEqual([undefined, "2"]);

      // Later, nothing new: the first page alone is read, and both pages stay.
      clock += REFRESH_MIN_MS;
      act(() => void window.dispatchEvent(new Event("focus")));
      await waitFor(() => expect(calls).toEqual([undefined, "2", undefined]));
      expect(result.current.items).toEqual([0, -1, -2, -3]);

      // A new row: the list starts again from the new first page.
      first = 1;
      clock += REFRESH_MIN_MS;
      act(() => void window.dispatchEvent(new Event("focus")));
      await waitFor(() => expect(result.current.items).toEqual([1, 0]));
      expect(calls).toEqual([undefined, "2", undefined, undefined]);
      expect(result.current.hasMore).toBe(true);
    } finally {
      now.mockRestore();
    }
  });

  it("follows Retry-After, else doubles from 2 s up to a minute", () => {
    expect(isRateLimited(rateLimited())).toBe(true);
    expect(isRateLimited({ status: 500 })).toBe(false);
    expect(isRateLimited(null)).toBe(false);
    expect(retryDelayMs(rateLimited(17), 0)).toBe(17_000);
    expect(retryDelayMs(rateLimited(3600), 0)).toBe(60_000);
    expect([0, 1, 2, 3, 10].map((a) => retryDelayMs(rateLimited(), a))).toEqual([2000, 4000, 8000, 16000, 60000]);
  });
});
