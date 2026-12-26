import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { PlayerProfile } from "@/services/backend/types";

import { useOwnRank } from "./use_own_rank";

const standing = (setsToPlace: number): PlayerProfile["ranked"] => ({
  rank: null,
  rating: null,
  setsPlayed: 0,
  setsToPlace,
  wins: 0,
  losses: 0,
  position: null,
  rankedPlayers: 0,
});

// Told apart by their sets to place: the account's Project+ 1, the profile's Project+ 2, Brawl's 3.
const account = { userData: { rankedNetplayProfile: standing(1) } };
vi.mock("@/lib/hooks/use_account", () => ({
  useAccount: (select: (s: typeof account) => unknown) => select(account),
}));

const profile = (primaryGame?: string): PlayerProfile => ({
  uid: "me",
  displayName: "Me",
  connectCode: "",
  link: null,
  ranked: standing(2),
  ...(primaryGame === undefined ? {} : { primaryGame, primaryRanked: standing(primaryGame ? 3 : 2) }),
});
const fetchProfile = vi.fn<(uid: string) => Promise<PlayerProfile>>();
vi.mock("@/services", () => ({ useServices: () => ({ backendService: { fetchProfile } }) }));

function renderRank() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  return { client, ...renderHook(() => useOwnRank("me", true), { wrapper }) };
}

describe("useOwnRank", () => {
  beforeEach(() => {
    fetchProfile.mockReset();
  });

  it("is the picked game's, and a new pick's at once (bug report #1070)", async () => {
    fetchProfile.mockResolvedValue(profile("vbrawl-v4"));
    const { client, result } = renderRank();
    // Not Project+'s while the pick isn't known.
    expect(result.current).toBeUndefined();
    await waitFor(() => expect(result.current?.setsToPlace).toBe(3));

    // As edit mode does when a game is picked.
    act(() => void client.setQueryData(["profile", "me"], profile("")));
    await waitFor(() => expect(result.current?.setsToPlace).toBe(1));
    act(() => void client.setQueryData(["profile", "me"], profile("vbrawl-v4")));
    await waitFor(() => expect(result.current?.setsToPlace).toBe(3));
  });

  it("is the account's Project+ from an older server, and when the profile can't be read", async () => {
    fetchProfile.mockResolvedValue(profile());
    const older = renderRank();
    await waitFor(() => expect(older.result.current?.setsToPlace).toBe(1));

    fetchProfile.mockRejectedValue(new Error("no"));
    const failed = renderRank();
    await waitFor(() => expect(failed.result.current?.setsToPlace).toBe(1));
  });
});
