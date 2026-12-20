import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, renderHook, waitFor } from "@testing-library/react";
import React from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { RATING_HISTORY_SETS, useRatingHistory } from "./use_rating_history";

type Match = { game?: string; players: { uid: string; ratingAfter: number | null }[] };
const fetchMatchHistory =
  vi.fn<(mode: string, before?: string, o?: { limit?: number }) => Promise<{ matches: Match[] }>>();
vi.mock("@/services", () => ({
  useServices: () => ({ backendService: { fetchMatchHistory } }),
}));

const account = { user: { uid: "me" }, userData: { rankedNetplayProfile: { rating: 1471 } } };
vi.mock("@/lib/hooks/use_account", () => ({
  useAccount: (select: (s: typeof account) => unknown) => select(account),
}));

afterEach(() => {
  cleanup();
  fetchMatchHistory.mockReset();
});

const set = (ratingAfter: number | null, game?: string): Match => ({
  game,
  players: [
    { uid: "me", ratingAfter },
    { uid: "them", ratingAfter: 1500 },
  ],
});

const history = () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const wrapper = ({ children }: { children: React.ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  return renderHook(() => useRatingHistory(), { wrapper });
};

describe("useRatingHistory", () => {
  it("leaves out a mod's sets, which have a rating of their own (bug report #875)", async () => {
    // Newest first, as the history sends them.
    fetchMatchHistory.mockResolvedValue({
      matches: [set(1471), set(1207, "cobalt-1.35.2"), set(1417), set(1199, "rex-0.5"), set(null), set(1458)],
    });
    const { result } = history();
    await waitFor(() => expect(result.current).toEqual([1458, 1417, 1471]));
    expect(fetchMatchHistory).toHaveBeenCalledWith("ranked", undefined, { limit: 50 });
  });

  it("keeps the last sets' worth of Project+ ratings", async () => {
    const pplus = Array.from({ length: 30 }, (_, i) => set(1500 - i));
    fetchMatchHistory.mockResolvedValue({ matches: pplus.flatMap((m) => [m, set(1100, "rex-0.5")]) });
    const { result } = history();
    await waitFor(() => expect(result.current).toHaveLength(RATING_HISTORY_SETS));
    expect(result.current.at(-1)).toBe(1500);
    expect(result.current[0]).toBe(1500 - RATING_HISTORY_SETS + 1);
  });
});
