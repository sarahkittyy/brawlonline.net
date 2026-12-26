import type { ReplayFilter } from "@database/filters/types";
import type { FileResult } from "@replays/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { MatchHistoryItem } from "@/services/backend/types";

import { useListView, useShowInReplays } from "./list_view";
import { MatchHistoryPage } from "./match_history_page";

const { services, listGames, fetchMatchHistory, navigate, showError } = vi.hoisted(() => {
  const navigate = vi.fn();
  const showError = vi.fn();
  const listGames = vi.fn();
  const fetchMatchHistory = vi.fn();
  const services = {
    replayService: {
      listGames,
      findReplaysForMatches: async (ids: string[]) => Object.fromEntries(ids.map((id) => [id, []])),
      versionCounts: async () => [],
      searchPlayers: async () => [],
    },
    backendService: { fetchMatchHistory, fetchOpponents: async () => [] },
    dolphinService: {},
    notificationService: { showError },
  };
  return { services, listGames, fetchMatchHistory, navigate, showError };
});
vi.mock("@/services", () => ({ useServices: () => services }));
vi.mock("@/lib/hooks/use_settings", () => {
  const state = { settings: { rootSlpPath: "C:/r", extraSlpPaths: [] as string[], favoriteReplays: [] as string[] } };
  return {
    useSettings: Object.assign((select: (s: typeof state) => unknown) => select(state), { getState: () => state }),
  };
});
vi.mock("@/lib/hooks/use_account", () => {
  const state = { user: { uid: "me" }, userData: { playKey: { connectCode: "ME#1" } } };
  return { useAccount: (select: (s: typeof state) => unknown) => select(state) };
});
vi.mock("@/lib/hooks/use_replays", () => ({
  useReplayPresenter: () => ({ selectFile: () => undefined }),
  useReplays: Object.assign(() => undefined, { setState: () => undefined }),
}));
vi.mock("react-router-dom", () => ({ useNavigate: () => navigate }));
vi.mock("@/lib/dolphin/use_dolphin_actions", () => ({ useDolphinActions: () => ({}) }));
vi.mock("@/pages/replays/replay_browser/file_list/use_match_renders", () => ({ useMatchRenders: () => new Map() }));
vi.mock("@/pages/replays/replay_file_stats/highlights/highlight_playlist", () => ({
  useReplayListPlayer: () => async () => true,
}));
vi.mock("@/pages/replays/folder_buttons/folder_buttons", () => ({ FolderButtons: () => null }));

const FOX = 0x07;

/** Game `n` of match `m`, which the player played as `characterId`. */
const file = (m: number, n: number, characterId: number): FileResult =>
  ({
    id: `${m}-${n}`,
    fileName: `2026-12-17 2200 Ranked G${n} - m${m}.brep`,
    fullPath: `C:/r/m${m} G${n}.brep`,
    game: {
      players: [
        { port: 1, characterId, userId: "me", connectCode: "ME#1", displayName: "me", isWinner: true },
        { port: 2, characterId: 0x13, userId: "bob", connectCode: "BOB#2", displayName: "bob", isWinner: false },
      ],
      isTeams: false,
      sessionId: `m${m}`,
      gameNumber: n,
      startTime: new Date(Date.UTC(2026, 11, 17) - m * 3_600_000).toISOString(),
      lastFrame: 3600,
    },
  } as unknown as FileResult);

/** 60 matches, newest first: Fox in the second game of every other one. */
const games = Array.from({ length: 60 }, (_, m) => [file(m, 1, 0x09), file(m, 2, m % 2 ? 0x09 : FOX)]).flat();

const item = (m: number): MatchHistoryItem =>
  ({
    matchId: `m${m}`,
    mode: "ranked",
    createdAt: new Date(Date.UTC(2026, 11, 17) - m * 3_600_000).toISOString(),
    status: "COMPLETE",
    ranked: true,
    players: [
      { uid: "me", displayName: "me", connectCode: "ME#1", wins: 2 },
      { uid: "bob", displayName: "bob", connectCode: "BOB#2", wins: 0 },
    ],
    winner: "me",
    endReason: null,
    room: null,
  } as unknown as MatchHistoryItem);

/** listGames' filters the page asks with, as the database applies them. */
const keeps = (g: FileResult, f: ReplayFilter) => {
  switch (f.type) {
    case "session":
      return f.sessionIds.includes(g.game.sessionId ?? "") !== !!f.negate;
    case "player":
      return g.game.players.some((p) => !f.characterIds || f.characterIds.includes(p.characterId!));
    case "fileName":
      return f.fileNames.includes(g.fullPath.split("/").pop()!);
    case "date":
      return g.game.startTime! >= f.minDate! && g.game.startTime! < f.maxDateExclusive!;
    default:
      return true;
  }
};

/** The list scrolled to its end again and again: its end comes into view as long as it is watched. */
class InSight {
  private timer?: ReturnType<typeof setInterval>;
  constructor(private seen: (entries: { isIntersecting: boolean }[]) => void) {}
  observe() {
    this.timer = setInterval(() => this.seen([{ isIntersecting: true }]), 10);
  }
  disconnect() {
    clearInterval(this.timer);
  }
}

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", InSight);
  listGames.mockImplementation(async (filters: ReplayFilter[]) =>
    games.filter((g) => filters.every((f) => keeps(g, f))),
  );
  fetchMatchHistory.mockImplementation(async (_mode: string, before?: string, options?: { matches?: string[] }) => {
    const all = Array.from({ length: 60 }, (_, m) => item(m)).filter(
      (m) => !options?.matches || options.matches.includes(m.matchId),
    );
    await new Promise((resolve) => setTimeout(resolve, 5));
    const from = Number(before ?? 0);
    return { matches: all.slice(from, from + 20), next: from + 20 < all.length ? String(from + 20) : null };
  });
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("Replays' fighter filter", () => {
  it("lists the server's sets the fighter was played in, each whole, and all of them again on the X", async () => {
    const page = render(
      <QueryClientProvider client={new QueryClient()}>
        <MatchHistoryPage />
      </QueryClientProvider>,
    );
    const rows = () => page.container.querySelectorAll("[data-result]").length;
    const listed = (n: number) => waitFor(() => expect(rows()).toBe(n), { timeout: 8000 });
    await listed(60);
    fetchMatchHistory.mockClear();

    fireEvent.click(page.getByTestId("skins-fighter"));
    await act(async () => void fireEvent.click(page.getByTestId(`skin-fighter-${FOX}`)));
    await listed(30);
    // The server was asked for those sets alone, a page of them at a time.
    const asked = fetchMatchHistory.mock.calls.map((call) => call[2].matches as string[]);
    expect(asked.map((ids) => ids.length)).toEqual([20, 10]);
    expect(asked.flat()).toEqual(Array.from({ length: 30 }, (_, i) => `m${i * 2}`));
    // Both games of a set are on its row.
    expect(
      page.container.querySelector('[data-part="tiles"]')?.querySelectorAll("button, img, span").length,
    ).toBeGreaterThan(1);

    await act(async () => void fireEvent.click(page.getByTestId("skins-fighter-clear")));
    await listed(60);
  }, 30_000);
});

describe("Hide short games", () => {
  it("is on, and lists the sets of quick quits once turned off, the next time too", async () => {
    // Every third match was quit in its first game, 10 seconds in.
    const quit = (m: number) => m % 3 === 0;
    const played = games
      .map((g) => ({ g, m: Number(g.game.sessionId!.slice(1)) }))
      .filter(({ g, m }) => !quit(m) || g.game.gameNumber === 1)
      .map(({ g, m }) =>
        quit(m)
          ? {
              ...g,
              game: { ...g.game, lastFrame: 477, players: g.game.players.map((p) => ({ ...p, isWinner: false })) },
            }
          : g,
      );
    listGames.mockImplementation(async (filters: ReplayFilter[]) =>
      played.filter((g) => filters.every((f) => keeps(g, f))),
    );
    const everyPage = fetchMatchHistory.getMockImplementation()!;
    fetchMatchHistory.mockImplementation(async (...args: unknown[]) => {
      const page = await everyPage(...args);
      return {
        ...page,
        matches: page.matches.map((m: MatchHistoryItem) =>
          quit(Number(m.matchId.slice(1))) ? { ...m, players: m.players.map((p) => ({ ...p, wins: 0 })) } : m,
        ),
      };
    });
    useListView.setState({ mode: "all", character: null, jump: null });
    const page = render(
      <QueryClientProvider client={new QueryClient()}>
        <MatchHistoryPage />
      </QueryClientProvider>,
    );
    const rows = () => page.container.querySelectorAll('[data-part="score"]').length;
    await waitFor(() => expect(rows()).toBe(40), { timeout: 8000 });

    const box = page.getByLabelText("Hide short games") as HTMLInputElement;
    expect(box.checked).toBe(true);
    await act(async () => void fireEvent.click(box));
    await waitFor(() => expect(rows()).toBe(60), { timeout: 8000 });
    expect(localStorage.getItem("REPLAYS_HIDE_SHORT_GAMES")).toBe("false");
    await act(async () => void fireEvent.click(box));
    await waitFor(() => expect(rows()).toBe(40), { timeout: 8000 });
  }, 30_000);
});

describe("a highlight's Show in Replays", () => {
  const showInReplays = async (path: string) => {
    const { result } = renderHook(() => useShowInReplays());
    await act(() => result.current(path));
  };

  it("lists the sets of the game's day with its own opened and the game in view, until the day is closed", async () => {
    const scrolledTo: Element[] = [];
    Element.prototype.scrollIntoView = function () {
      scrolledTo.push(this);
    };
    // (A filter left on the list would hide it.)
    useListView.setState({ mode: "ranked", character: FOX });
    // The oldest set of the day before the newest's: on the second page of that day's sets, and two pages down the list.
    const start = (m: number) => new Date(games[m * 2].game.startTime!).toDateString();
    const days = [...new Set(Array.from({ length: 60 }, (_, m) => start(m)))];
    const ofDay = Array.from({ length: 60 }, (_, m) => m).filter((m) => start(m) === days[1]);
    const target = ofDay[ofDay.length - 1];
    await showInReplays(`C:/r/m${target} G2.brep`);
    expect(navigate).toHaveBeenCalledWith("/main/replays/list");

    const page = render(
      <QueryClientProvider client={new QueryClient()}>
        <MatchHistoryPage />
      </QueryClientProvider>,
    );
    const rows = () => page.container.querySelectorAll("[data-result]").length;
    await waitFor(() => expect(scrolledTo).toHaveLength(1), { timeout: 8000 });
    await waitFor(() => expect(rows()).toBe(ofDay.length), { timeout: 8000 });
    expect(ofDay.length).toBeGreaterThan(20);
    // Its set alone is opened, and the second game is the one in view.
    const lines = Array.from(page.container.querySelectorAll('[data-part="game"]'));
    expect(lines).toHaveLength(2);
    expect(scrolledTo[0]).toBe(lines[1]);

    await act(async () => void fireEvent.click(page.getByTestId("CloseRoundedIcon")));
    await waitFor(() => expect(rows()).toBe(60), { timeout: 8000 });
  }, 30_000);

  it("says so when the replay isn't here any more", async () => {
    await showInReplays("C:/r/gone.brep");
    expect(showError).toHaveBeenCalledOnce();
    expect(navigate).not.toHaveBeenCalled();
  });
});
