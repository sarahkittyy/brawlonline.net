import type { PlayedSet } from "@accounts/tournament_types";
import type { FileResult, PlayerInfo } from "@replays/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import React from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { formatMatchScore } from "@/lib/ranked_format";
import type { MatchHistoryItem } from "@/services/backend/types";

import { ListModeSelect, WITHOUT_TOURNAMENTS } from "./list_mode_select";
import { setMode, useListView } from "./list_view";
import { MatchHistoryPage, MatchRow } from "./match_history_page";
import { gamesByMatch, localSets, matchIdsOf, mergeSets } from "./match_sets";
import { condenseRoomRuns } from "./room_runs";

const { services, listGames, fetchMatchHistory, playedSets, navigate, tournaments } = vi.hoisted(() => {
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
    notificationService: {},
  };
  const tournaments = { shown: true };
  return { services, listGames, fetchMatchHistory, playedSets: vi.fn(), navigate: vi.fn(), tournaments };
});
vi.mock("@/services", () => ({ useServices: () => services }));
vi.mock("@/lib/tournaments/use_tournaments", () => ({
  useTournamentsShown: () => tournaments.shown,
  useTournaments: { getState: () => ({ list: { visible: tournaments.shown } }) },
}));
vi.mock("@/lib/tournaments/api", () => ({ tournamentApi: { playedSets }, errorText: String }));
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

const played = (over: Partial<PlayedSet> = {}): PlayedSet => ({
  code: "BCDFGH",
  name: "Catfight 2",
  event: 1,
  eventName: "Singles",
  set: 5,
  round: { side: "winners", number: 3, of: 4, double: true },
  ...over,
});

const minute = (n: number) => new Date(Date.UTC(2026, 11, 29, 20, n)).toISOString();
const matchId = (n: number) => `mode.room-LJGN-${minute(n)}-${n}`;

/** The server's match of game `n` of a set, which the player won or lost. */
const item = (n: number, iWin: boolean, set: PlayedSet | null = played()): MatchHistoryItem => {
  const seat = (uid: string, wins: number) => ({
    uid,
    displayName: uid,
    connectCode: `${uid.toUpperCase()}#1`,
    wins,
    ratingBefore: null,
    ratingAfter: null,
    ratingChange: null,
  });
  return {
    matchId: matchId(n),
    mode: "room",
    createdAt: minute(n),
    status: "ASSIGNED",
    ranked: false,
    players: [seat("bob", iWin ? 0 : 1), seat("me", iWin ? 1 : 0)],
    winner: null,
    endReason: null,
    room: { code: "LJGN", mode: "1v1", set: { id: `room-set-${n > 2 ? 2 : 1}`, bestOf: 5 }, tournament: set },
  };
};

/** Game `n`'s replay here, between two players; `winner` null: nobody won (a quit). */
const file = (n: number, winner: string | null, uids: [string, string] = ["me", "bob"]): FileResult => {
  const player = (uid: string, port: number) =>
    ({
      port,
      characterId: 9,
      userId: uid,
      connectCode: `${uid.toUpperCase()}#1`,
      displayName: uid,
      isWinner: uid === winner,
    } as unknown as PlayerInfo);
  return {
    id: `${n}`,
    fileName: `2026-12-29 200${n} Room G${n} - x.brep`,
    fullPath: `C:/r/${n}.brep`,
    game: {
      players: uids.map((uid, i) => player(uid, i + 1)),
      isTeams: false,
      sessionId: matchId(n),
      gameNumber: 1,
      startTime: minute(n),
      lastFrame: 3600,
    },
  } as unknown as FileResult;
};

const row = (set: React.ComponentProps<typeof MatchRow>["set"]) => {
  const { container } = render(<MatchRow set={set} me={{ uid: "me", code: "ME#1" }} myUid="me" />);
  const part = (name: string) => container.querySelector(`[data-part=${name}]`)?.textContent;
  return {
    line: container.querySelector("[data-testid=match-tournament]"),
    mode: part("mode"),
    score: part("score"),
    result: container.querySelector("[data-result]")?.getAttribute("data-result"),
  };
};

beforeEach(() => {
  tournaments.shown = true;
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  useListView.setState({ mode: "all" });
});

describe("a tournament's set in Replays", () => {
  it("is one row whatever came between its games, apart from the next set of the same players", () => {
    const next = played({ set: 9 });
    const other: MatchHistoryItem = { ...item(4, true, null), matchId: "u", mode: "unranked", room: null };
    // Newest first; the third game was played in another session (a hold), with an Unranked match in between.
    const rows = condenseRoomRuns([item(6, true, next), item(5, true), other, item(2, false), item(1, true)]);
    expect(rows.map((r) => [r.matchId, r.matchIds.length])).toEqual([
      [matchId(6), 1],
      [matchId(5), 3],
      ["u", 1],
    ]);
    expect(formatMatchScore(rows[1], "me")).toBe("2 - 1");
    expect(rows[1].createdAt).toBe(minute(1));
  });

  it("has a line with the tournament, the event and the round, whose name opens the set in its bracket", async () => {
    const [set] = mergeSets({
      rows: condenseRoomRuns([item(1, true)]),
      games: new Map(),
      localOnly: [],
      complete: true,
    });
    const { line, mode } = row(set);
    expect(line?.textContent).toBe("Catfight 2Singles · Winners semifinal");
    // Its length, and not that it was in a room.
    expect(mode?.startsWith("1v1Bo5")).toBe(true);
    fireEvent.click(line!.querySelector("button")!);
    await waitFor(() => expect(navigate).toHaveBeenCalledWith("/main/tournaments/BCDFGH?event=1&set=5"));
  });

  it("names a deleted tournament's set without a link", () => {
    const gone = played({ name: "", eventName: "", round: undefined });
    const [set] = mergeSets({
      rows: condenseRoomRuns([item(1, true, gone)]),
      games: new Map(),
      localOnly: [],
      complete: true,
    });
    const { line } = row(set);
    expect(line?.textContent).toBe("Tournament");
    expect(line?.querySelector("button")).toBeNull();
  });

  it("has the bracket's score, which can count a game that was quit, and its winner", () => {
    const score = (result: PlayedSet["result"]) => {
      const set = played({ result });
      const rows = condenseRoomRuns([item(2, false, set), item(1, true, set)]);
      const quit = file(3, null);
      const [merged] = mergeSets({
        rows,
        games: gamesByMatch([file(1, "me"), file(2, "bob")]),
        endings: {},
        localOnly: [quit],
        played: new Map([[matchId(3), set]]),
        complete: true,
      });
      expect(merged.games).toHaveLength(3);
      const { score, result: went } = row(merged);
      cleanup();
      return [score, went];
    };
    expect(score(undefined)).toEqual(["1 - 11 unfinished", "draw"]);
    expect(score({ winners: ["me"], score: [3, 1] })).toEqual(["3 - 1", "win"]);
    expect(score({ winners: ["bob"], score: [3, 1] })).toEqual(["1 - 3", "loss"]);
    // A forfeit's winner can be behind in games.
    expect(score({ winners: ["me"], score: [0, 1] })).toEqual(["0 - 1", "win"]);
    // Somebody else's set by now (a substitute's): the games here say it.
    expect(score({ winners: ["cy"], score: [3, 0] })).toEqual(["1 - 11 unfinished", "draw"]);
  });

  it("of two others (spectated) is its own row beside the next one, with the bracket's score", () => {
    const [first, second] = [played({ result: { winners: ["cy"], score: [2, 1] } }), played({ set: 6 })];
    const games = [file(1, "bob", ["bob", "cy"]), file(2, "cy", ["bob", "cy"]), file(3, "cy", ["bob", "cy"])];
    expect(localSets(games)).toHaveLength(1);
    const sets = new Map([
      [matchId(1), first],
      [matchId(2), first],
      [matchId(3), second],
    ]);
    const merged = mergeSets({ rows: [], games: new Map(), localOnly: games, played: sets, complete: true });
    expect(merged.map((s) => [s.tournament?.set, s.games.length])).toEqual([
      [6, 1],
      [5, 2],
    ]);
    expect(row(merged[1]).score).toBe("2 - 1");
  });

  it("asks the server for the character filter's room games in Tournaments too", () => {
    expect(matchIdsOf([file(1, "me")], "tournaments")).toEqual([matchId(1)]);
    expect(matchIdsOf([file(1, "me")], "rooms")).toEqual([matchId(1)]);
    expect(matchIdsOf([file(1, "me")], "ranked")).toEqual([]);
  });
});

describe("the Tournaments list", () => {
  const page = () =>
    render(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MatchHistoryPage />
      </QueryClientProvider>,
    );

  it("lists the server's tournament sets, with a game of one that nobody reported in it", async () => {
    const quit = file(2, null);
    listGames.mockImplementation(async (filters: { type: string; negate?: boolean }[]) =>
      filters.some((f) => f.type === "session" && f.negate) ? [quit] : [],
    );
    fetchMatchHistory.mockResolvedValue({ matches: [item(1, true)], next: null });
    playedSets.mockResolvedValue({ matches: { [matchId(2)]: played() } });
    setMode("tournaments");
    const { container, findByText } = page();
    await findByText("Catfight 2");
    expect(fetchMatchHistory.mock.calls.map(([mode]) => mode)).toContain("tournaments");
    await waitFor(() => expect(playedSets).toHaveBeenCalledWith([matchId(2)]));
    // The row has its game now: a row of one game is that game's.
    await waitFor(() => expect(container.querySelectorAll("[data-part=game]")).toHaveLength(1));
    expect(container.querySelectorAll("[data-testid=match-tournament]")).toHaveLength(1);
  });

  it("names the tournament of a spectated set, by its match", async () => {
    listGames.mockResolvedValue([file(1, "bob", ["bob", "cy"])]);
    playedSets.mockResolvedValue({ matches: { [matchId(1)]: played() } });
    setMode("spectated");
    const { findByText } = page();
    expect((await findByText("Catfight 2")).tagName).toBe("BUTTON");
  });

  it("is not there, and nothing is asked, for a player the server shows no tournaments", async () => {
    tournaments.shown = false;
    listGames.mockResolvedValue([file(1, "me")]);
    fetchMatchHistory.mockResolvedValue({ matches: [], next: null });
    setMode("tournaments");
    page();
    await waitFor(() => expect(fetchMatchHistory).toHaveBeenCalled());
    expect(fetchMatchHistory.mock.calls.map(([mode]) => mode)).toEqual(["all"]);
    expect(playedSets).not.toHaveBeenCalled();
    cleanup();
    const options = (only?: typeof WITHOUT_TOURNAMENTS) => {
      const { getByRole, getAllByRole } = render(<ListModeSelect value="all" onChange={() => undefined} only={only} />);
      fireEvent.mouseDown(getByRole("combobox"));
      const names = getAllByRole("option").map((o) => o.textContent);
      cleanup();
      return names;
    };
    expect(options()).toEqual([
      "All",
      "Ranked",
      "Unranked",
      "Rooms",
      "Tournaments",
      "2v2",
      "Offline",
      "Spectated",
      "Favorites",
    ]);
    expect(options(WITHOUT_TOURNAMENTS)).not.toContain("Tournaments");
  });
});
