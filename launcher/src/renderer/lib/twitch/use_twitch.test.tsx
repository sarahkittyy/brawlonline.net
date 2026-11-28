import type { TwitchStream } from "@accounts/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { useTwitchStreams } from "./use_twitch";

const stream = (uid: string, displayName: string): TwitchStream => ({
  uid,
  displayName,
  connectCode: null,
  main: null,
  login: displayName.toLowerCase(),
  twitchName: displayName,
  title: "late night",
  game: "Super Smash Bros. Brawl",
  viewers: 12,
  thumbnail: "",
  startedAt: "2026-11-28T08:00:00Z",
});

const fetchTwitchStreams = vi.fn<() => Promise<TwitchStream[]>>();
vi.mock("@/services", () => ({ useServices: () => ({ backendService: { fetchTwitchStreams } }) }));

const account = { user: { uid: "me" } };
vi.mock("@/lib/hooks/use_account", () => ({
  useAccount: (select: (s: typeof account) => unknown) => select(account),
}));

vi.mock("@/lib/hooks/use_toasts", () => ({ useToasts: () => ({ showError: () => undefined }) }));

/** The hook with the last list read `ageMs` ago, as after the window sat hidden that long. */
function renderWithList(list: TwitchStream[], ageMs: number) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false, refetchOnMount: false } },
  });
  client.setQueryData(["twitchStreams", "me"], list, { updatedAt: Date.now() - ageMs });
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  return renderHook(() => useTwitchStreams(), { wrapper });
}

function setVisibility(state: "visible" | "hidden") {
  Object.defineProperty(document, "visibilityState", { configurable: true, get: () => state });
  window.dispatchEvent(new Event("visibilitychange"));
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  fetchTwitchStreams.mockReset();
  setVisibility("visible");
});

describe("useTwitchStreams", () => {
  it("shows a recent list", () => {
    fetchTwitchStreams.mockResolvedValue([]);
    const { result } = renderWithList([stream("smear", "Smear")], 10_000);
    expect(result.current.map((s) => s.displayName)).toEqual(["Smear"]);
    expect(fetchTwitchStreams).not.toHaveBeenCalled();
  });

  it("doesn't show a list read hours ago, and reads it again", async () => {
    fetchTwitchStreams.mockResolvedValue([stream("knux", "Knuckles")]);
    const { result } = renderWithList([stream("smear", "Smear")], 5 * 60 * 60_000);
    expect(result.current).toEqual([]);
    await waitFor(() => expect(result.current.map((s) => s.displayName)).toEqual(["Knuckles"]));
    expect(fetchTwitchStreams).toHaveBeenCalledTimes(1);
  });

  it("reads the list as soon as the window shows again, and hides it until then once it is old", async () => {
    let answer: (list: TwitchStream[]) => void = () => undefined;
    fetchTwitchStreams.mockImplementation(() => new Promise((resolve) => (answer = resolve)));
    const { result } = renderWithList([stream("smear", "Smear")], 0);
    expect(result.current.map((s) => s.displayName)).toEqual(["Smear"]);

    // Hidden for five hours (nothing is read while hidden), then shown.
    act(() => setVisibility("hidden"));
    const later = Date.now() + 5 * 60 * 60_000;
    vi.spyOn(Date, "now").mockReturnValue(later);
    act(() => setVisibility("visible"));

    await waitFor(() => expect(fetchTwitchStreams).toHaveBeenCalledTimes(1));
    expect(result.current).toEqual([]);
    act(() => answer([stream("knux", "Knuckles")]));
    await waitFor(() => expect(result.current.map((s) => s.displayName)).toEqual(["Knuckles"]));
  });
});
