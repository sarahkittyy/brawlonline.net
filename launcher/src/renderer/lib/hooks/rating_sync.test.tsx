import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { act, cleanup, render, waitFor } from "@testing-library/react";
import React from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { RatingSync } from "./rating_sync";

type Profile = { rating: number };
const fetchRankedNetplayProfile = vi.fn<(uid: string) => Promise<Profile | undefined>>();
vi.mock("@/services", () => ({
  useServices: () => ({ backendService: { fetchRankedNetplayProfile } }),
}));

const updateRanking = vi.fn();
const account = { user: { uid: "me" } as { uid: string } | null, updateRanking };
vi.mock("@/lib/hooks/use_account", () => {
  const useAccount = (select: (s: typeof account) => unknown) => select(account);
  useAccount.getState = () => account;
  return { useAccount };
});

let onSocialEvent: ((e: { type: string }) => void) | null = null;
Object.assign(window, {
  launcher: {
    social: {
      onEvent: (fn: (e: { type: string }) => void) => {
        onSocialEvent = fn;
        return () => (onSocialEvent = null);
      },
    },
  },
});

afterEach(() => {
  cleanup();
  fetchRankedNetplayProfile.mockReset();
  updateRanking.mockReset();
  account.user = { uid: "me" };
});

/** A mod's rank query as Home's card has it, mounted or not. */
const ModRank = ({ fetch }: { fetch: () => Promise<number> }) => {
  useQuery({ queryKey: ["rankedProfile", "me", "combo"], queryFn: fetch });
  return null;
};

const renderWith = (children: React.ReactNode) => {
  const client = new QueryClient({ defaultOptions: { queries: { refetchOnMount: false, retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <RatingSync />
      {children}
    </QueryClientProvider>,
  );
};

describe("RatingSync", () => {
  it("reads the rating again when a set changed it (bug report #884), and nothing on other events", async () => {
    fetchRankedNetplayProfile.mockResolvedValue({ rating: 1158 });
    const modFetch = vi.fn(async () => 1);
    renderWith(<ModRank fetch={modFetch} />);
    await waitFor(() => expect(modFetch).toHaveBeenCalledTimes(1));

    act(() => onSocialEvent?.({ type: "account" }));
    expect(fetchRankedNetplayProfile).not.toHaveBeenCalled();

    act(() => onSocialEvent?.({ type: "rating" }));
    await waitFor(() => expect(updateRanking).toHaveBeenCalledWith({ rating: 1158 }));
    expect(fetchRankedNetplayProfile).toHaveBeenCalledWith("me");
    await waitFor(() => expect(modFetch).toHaveBeenCalledTimes(2));
  });

  it("reads the profile again when the account's links changed: its start.gg account shows there", async () => {
    const fetch = vi.fn(async () => 1);
    const Profile = () => {
      useQuery({ queryKey: ["profile", "me"], queryFn: fetch });
      return null;
    };
    renderWith(<Profile />);
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
    act(() => onSocialEvent?.({ type: "link" }));
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(2));
    expect(fetchRankedNetplayProfile).not.toHaveBeenCalled();
  });

  it("listens to nothing logged out", () => {
    account.user = null;
    renderWith(null);
    expect(onSocialEvent).toBeNull();
  });
});
