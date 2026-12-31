import type { FileResult, MatchReplay, PlayerInfo } from "@replays/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render } from "@testing-library/react";
import React from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { useSettings } from "@/lib/hooks/use_settings";
import { RATING_DOWN_COLOR, RATING_UP_COLOR } from "@/lib/ranked_format";
import { LeaderboardRow } from "@/pages/leaderboard/leaderboard_page";
import type { MatchHistoryItem } from "@/services/backend/types";

import { fileNameOf, withStar } from "./favorite_replays";
import { MatchRow } from "./match_history_page";
import type { MatchSet } from "./match_sets";
import { condenseRoomRuns } from "./room_runs";

// The replays cell reads the replay folders from the settings store, which loads window.launcher's settings.
vi.mock("@/lib/hooks/use_settings", () => {
  const state = { settings: { rootSlpPath: "", extraSlpPaths: [] as string[], favoriteReplays: [] as string[] } };
  const useSettings = Object.assign((select: (s: typeof state) => unknown) => select(state), { getState: () => state });
  return { useSettings };
});

// The set's games open the stats page (the presenter, the stores and the router are the app's).
vi.mock("@/lib/hooks/use_replays", () => ({
  useReplayPresenter: () => ({ selectFile: () => undefined }),
  useReplays: Object.assign(() => undefined, { setState: () => undefined }),
}));
vi.mock("react-router-dom", () => ({ useNavigate: () => () => undefined }));
// An opened set's games render and play in the app's Dolphin.
vi.mock("@/lib/dolphin/use_dolphin_actions", () => ({
  useDolphinActions: () => ({ renderHighlights: () => undefined }),
}));
vi.mock("@/pages/replays/replay_browser/file_list/use_match_renders", () => ({ useMatchRenders: () => new Map() }));
// A set's games delete and render through the app's services.
vi.mock("@/services", () => ({
  useServices: () => ({ replayService: {}, dolphinService: {}, notificationService: {} }),
}));
// Play plays the set's games in the playback Dolphin.
vi.mock("@/pages/replays/replay_file_stats/highlights/highlight_playlist", () => ({
  useReplayListPlayer: () => async () => true,
}));

const inTable = (row: React.ReactNode) => (
  <table>
    <tbody>{row}</tbody>
  </table>
);

const ME = { uid: "me" };

/** A server set as the page lists it, with how its games here ended (no games here). */
const setOf = (item: MatchHistoryItem & { matchIds?: string[] }, replays: MatchReplay[] | null = null): MatchSet => ({
  key: item.matchId,
  time: Date.parse(item.createdAt),
  item,
  games: [],
  replays,
});

/** Game `n` of a set the player won, 3600 frames long (1m 02s), on a stage of no known game. */
const gameFile = (n: number): FileResult => ({
  id: `g${n}`,
  fileName: `2026-12-17 0227 Ranked G${n} - x.brep`,
  fullPath: `C:/r/g${n}.brep`,
  game: {
    players: [
      {
        playerIndex: 0,
        port: 1,
        type: 0,
        characterId: 9,
        characterColor: 0,
        teamId: undefined,
        isWinner: true,
        userId: "me",
        connectCode: "ANN#1",
        displayName: "ann",
        tag: undefined,
        startStocks: 3,
      },
      {
        playerIndex: 1,
        port: 2,
        type: 0,
        characterId: 9,
        characterColor: 0,
        teamId: undefined,
        isWinner: false,
        connectCode: "BOB#2",
        displayName: "bob",
        tag: undefined,
        startStocks: 3,
      },
    ],
    isTeams: false,
    stageId: undefined,
    startTime: `2026-12-17T22:0${n}:00Z`,
    platform: undefined,
    consoleNickname: undefined,
    mode: undefined,
    lastFrame: 3600,
    timerType: undefined,
    startingTimerSeconds: undefined,
    sessionId: rankedSet.matchId,
    gameNumber: n,
  },
});

/** The row's parts' text by name: mode, players, score, tiles. */
const parts = (container: HTMLElement) =>
  Object.fromEntries(
    Array.from(container.querySelectorAll("[data-part]")).map((el) => [el.getAttribute("data-part"), el.textContent]),
  ) as Record<"mode" | "players" | "score" | "tiles", string>;

const rankedSet: MatchHistoryItem = {
  matchId: "mode.ranked-1",
  mode: "ranked",
  createdAt: "2026-10-08T20:00:00Z",
  status: "COMPLETE",
  ranked: true,
  // mm's order: the opponent first.
  players: [
    {
      uid: "opp",
      displayName: "bob",
      connectCode: "BOB#2",
      wins: 1,
      ratingBefore: 1500,
      ratingAfter: 1484,
      ratingChange: -16,
    },
    {
      uid: "me",
      displayName: "ann",
      connectCode: "ANN#1",
      wins: 2,
      ratingBefore: 1450.25,
      ratingAfter: 1466.25,
      ratingChange: 16,
    },
  ],
  winner: "me",
  endReason: null,
};

describe("the star", () => {
  const starOf = (container: HTMLElement, at = 0) => container.querySelectorAll("button[aria-pressed]")[at];
  const setWith = (games: FileResult[]): MatchSet => ({ ...setOf(rankedSet), games });
  const row = (set: MatchSet, open = false) =>
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MatchRow set={set} me={ME} myUid="me" open={open} />
      </QueryClientProvider>,
    );
  const settings = useSettings.getState().settings;
  afterEach(() => {
    settings.favoriteReplays = [];
  });

  it("is hollow on a set with no starred game, and gold with one", () => {
    const set = setWith([gameFile(1), gameFile(2)]);
    const plain = row(set);
    expect(starOf(plain.container).getAttribute("aria-pressed")).toBe("false");
    plain.unmount();
    settings.favoriteReplays = [gameFile(2).fullPath];
    const { container } = row(set, true);
    // The set's, then each game's.
    expect([0, 1, 2].map((i) => starOf(container, i).getAttribute("aria-pressed"))).toEqual(["true", "false", "true"]);
  });

  it("is on a set of one game, and not on a set with no games here", () => {
    expect(starOf(row(setWith([gameFile(1)])).container)).toBeTruthy();
    expect(starOf(row(setWith([])).container)).toBeUndefined();
  });

  it("stars every game of a set, and clears them all", () => {
    expect(withStar(["x", "b"], ["a", "b"], true)).toEqual(["x", "a", "b"]);
    expect(withStar(["x", "b"], ["a", "b"], false)).toEqual(["x"]);
  });

  it("finds a starred path's file by its name", () => {
    expect(fileNameOf("C:\\r\\2026-12\\Game 1.brep")).toBe("Game 1.brep");
    expect(fileNameOf("/home/a/r/we\\ird.brep")).toBe("we\\ird.brep");
  });
});

describe("MatchRow", () => {
  it("says the games of a set that are not on this computer", () => {
    const { container } = render(<MatchRow set={setOf(rankedSet)} me={ME} myUid="me" />);
    expect(parts(container).tiles).toBe("Not on this computer");
  });

  it("opens a set of games with its arrow, and a set of one game is its game's line: no arrow, its length, Render, Practice", () => {
    const client = new QueryClient();
    const withGames = (n: number) => ({
      ...setOf(rankedSet),
      games: Array.from({ length: n }, (_, i) => gameFile(i + 1)),
    });
    const two = render(
      <QueryClientProvider client={client}>
        <MatchRow set={withGames(2)} me={ME} myUid="me" />
      </QueryClientProvider>,
    );
    expect(two.container.querySelector("[data-testid=ExpandMoreIcon]")).not.toBeNull();
    expect(two.container.querySelector("[data-part=game]")).toBeNull();
    two.unmount();

    const one = render(
      <QueryClientProvider client={client}>
        <MatchRow set={withGames(1)} me={ME} myUid="me" />
      </QueryClientProvider>,
    );
    expect(one.container.querySelector("[data-testid=ExpandMoreIcon]")).toBeNull();
    expect(one.container.querySelector("[data-testid=PlayCircleOutlineIcon]")).not.toBeNull();
    // Its Render button, as a set's games have it.
    expect(one.container.querySelector("mask[id^=render-video]")).not.toBeNull();
    // A Project+ game's Practice in Training, a button as a set's games have it (not in the "..." menu).
    expect(one.container.querySelector("[aria-label='Practice in Training']")).not.toBeNull();
    expect(one.container.querySelector("[data-part=game]")).not.toBeNull();
    expect(parts(one.container).tiles).toBe("1m 02s");
  });

  it("opens a game's menu with a right click on its row: Launch replay, Reveal location, Delete", () => {
    const wrapper = ({ children }: { children: React.ReactNode }) => (
      <QueryClientProvider client={new QueryClient()}>{children}</QueryClientProvider>
    );
    const labels = () => Array.from(document.querySelectorAll("[role=menuitem]")).map((el) => el.textContent);
    const set = { ...setOf(rankedSet), games: [gameFile(1)] };
    const { container } = render(<MatchRow set={set} me={ME} myUid="me" />, { wrapper });
    fireEvent.contextMenu(container.querySelector("[data-row-menu]")!);
    expect(labels()).toEqual(["Launch replay", "Reveal location", "Delete"]);
  });

  it("shows four stage tiles and +N, and the narrow +N past three (a 700-900 px page hides the fourth tile)", () => {
    const set = { ...setOf(rankedSet), games: Array.from({ length: 6 }, (_, i) => gameFile(i + 1)) };
    const { container } = render(
      <QueryClientProvider client={new QueryClient()}>
        <MatchRow set={set} me={ME} myUid="me" />
      </QueryClientProvider>,
    );
    const tiles = container.querySelector("[data-part=tiles]")!;
    const shown = Array.from(tiles.querySelectorAll("[class*=tile_]")).filter((t) =>
      t.querySelector("[class*=tileFighters]"),
    );
    expect(shown).toHaveLength(4);
    expect(shown.map((t) => t.className.includes("lastTile"))).toEqual([false, false, false, true]);
    expect(tiles.querySelector("[class*=moreWide]")?.textContent).toBe("+2");
    expect(tiles.querySelector("[class*=moreNarrow]")?.textContent).toBe("+3");
  });

  it("shows the mode, the other player with their rating, and my score and rating change in color", () => {
    const { container } = render(<MatchRow set={setOf(rankedSet)} me={ME} myUid="me" />);
    const row = parts(container);
    expect(row.mode.startsWith("Ranked")).toBe(true);
    expect(row.score).toBe("2 - 1+16.0");
    // Their rating beside their name (no connect code); my change under the score.
    expect(row.players).toBe("bob1500.0");
    const colored = Array.from(container.querySelectorAll<HTMLElement>("[data-part] div, [data-part] span")).filter(
      (s) => /^[+-]\d/.test(s.textContent ?? "") && s.style.color,
    );
    expect(colored.map((s) => s.style.color)).toEqual([hexToRgb(RATING_UP_COLOR)]);
  });

  it("puts each player's rank then before their name, and the names open their profiles", () => {
    const ranks: MatchHistoryItem = {
      ...rankedSet,
      players: [
        { ...rankedSet.players[0], rank: { tier: "diamond", division: 3 } },
        { ...rankedSet.players[1], rank: null },
      ],
    };
    const { container, getByAltText } = render(<MatchRow set={setOf(ranks)} me={ME} myUid="me" />);
    expect(getByAltText("Diamond 3")).toBeTruthy();
    expect(container.querySelector<HTMLImageElement>("[data-part=players] img")?.alt).toBe("Diamond 3");
    expect(Array.from(container.querySelectorAll("button[data-profile-link]")).map((b) => b.textContent)).toEqual([
      "bob",
    ]);
  });

  it("notes an abandoned set and shows no rating for a player it did not change", () => {
    const abandoned: MatchHistoryItem = {
      ...rankedSet,
      status: "ABANDONED",
      endReason: "abandoned by opp",
      winner: null,
      players: [
        { ...rankedSet.players[0], wins: 0 },
        { ...rankedSet.players[1], wins: 0, ratingBefore: null, ratingAfter: null, ratingChange: null },
      ],
    };
    const { container } = render(<MatchRow set={setOf(abandoned)} me={ME} myUid="me" />);
    const row = parts(container);
    expect(row.mode.startsWith("RankedAbandoned by bob")).toBe(true);
    expect(row.score).toBe("0 - 0");
  });

  it("shows no rating for players still placing, nor ????", () => {
    const placing: MatchHistoryItem = {
      ...rankedSet,
      players: rankedSet.players.map((p) => ({
        ...p,
        ratingBefore: null,
        ratingAfter: null,
        ratingChange: null,
        ratingHidden: true,
      })),
    };
    const { container } = render(<MatchRow set={setOf(placing)} me={ME} myUid="me" />);
    const row = parts(container);
    expect(row.score).toBe("2 - 1");
    expect(row.players).toBe("bob");
  });

  it("shows two other players' set (spectated) with both names and the winner's score first, green, then red", () => {
    const player = (port: number, code: string, won: boolean): PlayerInfo => ({
      playerIndex: port - 1,
      port,
      type: 0,
      characterId: 9,
      characterColor: 0,
      teamId: undefined,
      isWinner: won,
      connectCode: code,
      displayName: code.split("#")[0],
      tag: undefined,
      startStocks: 3,
    });
    const game = (n: number, alWins: boolean): FileResult => ({
      id: `g${n}`,
      fileName: `2026-12-17 0227 Spectated Unranked G${n} - x.brep`,
      fullPath: `C:/r/g${n}.brep`,
      game: {
        players: [player(1, "AL#1", alWins), player(2, "BO#2", !alWins)],
        isTeams: false,
        stageId: undefined,
        startTime: `2026-12-17T22:0${n}:00Z`,
        platform: undefined,
        consoleNickname: undefined,
        mode: undefined,
        lastFrame: 3600,
        timerType: undefined,
        startingTimerSeconds: undefined,
        sessionId: "m1",
        gameNumber: n,
      },
    });
    const games = [game(1, false), game(2, true), game(3, true)];
    const set: MatchSet = { key: "local:m1", time: Date.parse("2026-12-17T22:01:00Z"), item: null, games, replays: [] };
    const { container } = render(<MatchRow set={set} me={ME} myUid="me" />);
    const row = parts(container);
    expect(row.players).toBe("ALBO");
    expect(row.score).toBe("2 - 1");
    const digits = Array.from(container.querySelectorAll<HTMLElement>("[data-part=score] span"));
    expect(digits.map((s) => [s.textContent, s.style.color])).toEqual([
      ["2", hexToRgb(RATING_UP_COLOR)],
      ["1", hexToRgb(RATING_DOWN_COLOR)],
    ]);
    // Not the player's set: no result strip of their own.
    expect(container.firstElementChild?.getAttribute("data-result")).toBeNull();
  });

  it("shows Unranked and Direct matches without ratings", () => {
    const direct: MatchHistoryItem = {
      ...rankedSet,
      mode: "direct",
      ranked: false,
      status: "ASSIGNED",
      winner: null,
      players: rankedSet.players.map((p) => ({ ...p, ratingBefore: null, ratingAfter: null, ratingChange: null })),
    };
    const { container } = render(<MatchRow set={setOf(direct)} me={ME} myUid="me" />);
    const row = parts(container);
    expect(row.mode.startsWith("Direct")).toBe(true);
    expect(row.score).toBe("2 - 1");
    expect(row.players).toBe("bob");
  });

  it("says which games on this computer added no win, so the score adds up with the replays", () => {
    // Bug report #95: Unranked 0 - 2 beside "Show 3 games"; the second game was quit (not counted).
    const unranked: MatchHistoryItem = {
      ...rankedSet,
      mode: "unranked",
      ranked: false,
      players: rankedSet.players.map((p) => ({
        ...p,
        wins: p.uid === "me" ? 0 : 2,
        ratingBefore: null,
        ratingAfter: null,
        ratingChange: null,
      })),
    };
    const replays = [
      { path: "C:/r/G1.brep", ending: "won" as const },
      { path: "C:/r/G2.brep", ending: "quit" as const },
      { path: "C:/r/G3.brep", ending: "won" as const },
    ];
    const { container } = render(<MatchRow set={setOf(unranked, replays)} me={ME} myUid="me" />);
    expect(parts(container).score).toBe("0 - 21 quit, not counted");

    const mixed = [
      { path: "C:/r/G1.brep", ending: "draw" as const },
      { path: "C:/r/G2.brep", ending: "desync" as const },
      { path: "C:/r/G3.brep", ending: "quit" as const },
      { path: "C:/r/G4.brep", ending: "quit" as const },
      { path: "C:/r/G5.brep", ending: "unfinished" as const },
    ];
    const other = render(<MatchRow set={setOf(unranked, mixed)} me={ME} myUid="me" />);
    expect(parts(other.container).score).toBe(
      "0 - 21 draw · 2 quit, not counted · 1 desynced, not counted · 1 unfinished",
    );

    // Every game won: the score is the whole story.
    const plain = render(<MatchRow set={setOf(unranked, [replays[0], replays[2]])} me={ME} myUid="me" />);
    expect(parts(plain.container).score).toBe("0 - 2");
  });

  const roomPlayer = (uid: string, name: string, place: number | null, port: number, team: number | null = null) => ({
    uid,
    displayName: name,
    connectCode: `${name.toUpperCase()}#${port}`,
    wins: place === 1 ? 1 : 0,
    ratingBefore: null,
    ratingAfter: null,
    ratingChange: null,
    place,
    port,
    team,
  });
  const roomGame = (mode: "1v1" | "ffa" | "teams", players: MatchHistoryItem["players"]): MatchHistoryItem => ({
    matchId: "mode.room-KFQB-1",
    mode: "room",
    createdAt: "2026-10-08T20:00:00Z",
    status: "ASSIGNED",
    ranked: false,
    players,
    winner: null,
    endReason: null,
    room: { code: "KFQB", mode },
  });

  it("shows a free-for-all with my place and everyone else's, best first", () => {
    const ffa = roomGame("ffa", [
      roomPlayer("b", "bob", 3, 1),
      roomPlayer("me", "ann", 2, 2),
      roomPlayer("c", "cy", 1, 3),
      roomPlayer("d", "dee", null, 4),
    ]);
    const { container } = render(<MatchRow set={setOf(ffa)} me={ME} myUid="me" />);
    const row = parts(container);
    expect(row.mode.startsWith("FFARoom")).toBe(true);
    expect(row.score).toBe("2nd");
    expect(row.players).toBe("cy1stbob3rddee");
  });

  it("shows all four players of a team battle, my side first, with the teams' colours and the result", () => {
    const teams = roomGame("teams", [
      roomPlayer("b", "bob", 2, 1, 0),
      roomPlayer("me", "ann", 1, 2, 1),
      roomPlayer("c", "cy", 2, 3, 0),
      roomPlayer("d", "dee", 1, 4, 1),
    ]);
    const { container } = render(<MatchRow set={setOf(teams)} me={ME} myUid="me" />);
    const row = parts(container);
    expect(row.mode.startsWith("TeamsRoom")).toBe(true);
    expect(row.score).toBe("Won");
    const sides = Array.from(container.querySelectorAll("[data-part=side]"));
    expect(sides.map((s) => s.textContent)).toEqual(["anndee", "bobcy"]);
    expect(sides.map((s) => s.querySelector("[aria-label]")?.getAttribute("aria-label"))).toEqual([
      "Blue team",
      "Red team",
    ]);
    expect(container.querySelector("[data-result]")?.getAttribute("data-result")).toBe("win");
  });

  it("shows a random teams run as one set: all four players with their wins, and my games won and lost", () => {
    const game = (id: string, winners: string[]) => ({
      ...roomGame(
        "teams",
        [
          ["b", "bob"],
          ["me", "ann"],
          ["c", "cy"],
          ["d", "dee"],
        ].map(([uid, name], i) =>
          roomPlayer(uid, name, winners.includes(uid) ? 1 : 2, i + 1, winners.includes(uid) ? 0 : 1),
        ),
      ),
      matchId: id,
    });
    const [run, ...rest] = condenseRoomRuns([
      game("g4", ["b", "d"]),
      game("g3", ["me", "c"]),
      game("g2", ["b", "c"]),
      game("g1", ["me", "b"]),
    ]);
    expect(rest).toEqual([]);
    const { container } = render(<MatchRow set={setOf(run)} me={ME} myUid="me" />);
    const row = parts(container);
    expect(row.score).toBe("2 - 2");
    expect(row.players).toBe("ann2 winsbob3 winscy2 winsdee1 win");
    // Even, though bob won more games than me: some of them were mine too.
    expect(container.querySelector("[data-result]")?.getAttribute("data-result")).toBe("draw");
  });

  it("names both teams of each game of an opened team set, mine first", () => {
    const names = ["ann", "bob", "cy", "dee"];
    const teamGame = (n: number, teams: number[]): FileResult => {
      const file = gameFile(n);
      const players = names.map((name, i) => ({
        ...file.game.players[0],
        playerIndex: i,
        port: i + 1,
        userId: name === "ann" ? "me" : name,
        connectCode: `${name.toUpperCase()}#${i + 1}`,
        displayName: name,
        teamId: teams[i],
        isWinner: teams[i] === 0,
      }));
      return { ...file, game: { ...file.game, isTeams: true, players } };
    };
    const games = [teamGame(1, [0, 1, 0, 1]), teamGame(2, [1, 0, 0, 1])];
    const set = { ...setOf(rankedSet), item: null, games };
    const { container } = render(
      <QueryClientProvider client={new QueryClient()}>
        <MatchRow set={set} me={ME} myUid="me" open={true} />
      </QueryClientProvider>,
    );
    const lines = Array.from(container.querySelectorAll("[data-part=game] [class*=gameFighters]"));
    expect(lines.map((l) => l.textContent)).toEqual(["anncyvsbobdee", "anndeevsbobcy"]);
    // Files alone (no server match): everyone with their wins, as the teams changed.
    expect(parts(container).players).toBe("ann1 wincy2 winsbob1 windee0 wins");
  });

  it("shows a room 1v1 by games won", () => {
    const duel = roomGame("1v1", [roomPlayer("b", "bob", 1, 1), roomPlayer("me", "ann", 2, 3)]);
    const { container } = render(<MatchRow set={setOf(duel)} me={ME} myUid="me" />);
    const row = parts(container);
    expect(row.mode.startsWith("1v1Room")).toBe(true);
    expect(row.score).toBe("0 - 1");
    expect(row.players).toBe("bob");
    expect(container.querySelector("[data-result]")?.getAttribute("data-result")).toBe("loss");
  });

  it("shows a free-for-all run (the same players game after game) with each player's wins, not one game's place", () => {
    const game = (id: string, winner: string) => ({
      ...roomGame("ffa", [
        roomPlayer("b", "bob", winner === "b" ? 1 : 2, 1),
        roomPlayer("me", "ann", winner === "me" ? 1 : 2, 2),
        roomPlayer("c", "cy", winner === "c" ? 1 : 3, 3),
      ]),
      matchId: id,
    });
    const [ffaRun] = condenseRoomRuns([game("g3", "c"), game("g2", "me"), game("g1", "c")]);
    const replays = ["g3", "g2", "g1"].map((g) => ({ path: `C:/r/${g}.brep`, ending: "won" as const }));
    const { container } = render(<MatchRow set={setOf(ffaRun, replays)} me={ME} myUid="me" />);
    const row = parts(container);
    expect(row.score).toBe("1 - 2");
    expect(row.players).toBe("bob0 winscy2 wins");
  });

  it("names a room set's length beside the room", () => {
    const game = (id: string, myWins: number) => ({
      ...roomGame("1v1", [
        { ...roomPlayer("b", "bob", null, 1), wins: 1 - myWins },
        { ...roomPlayer("me", "ann", null, 3), wins: myWins },
      ]),
      matchId: id,
    });
    const set = (g: MatchHistoryItem): MatchHistoryItem => ({
      ...g,
      room: { ...g.room!, set: { id: "g1", bestOf: 5 } },
    });
    const [run] = condenseRoomRuns([set(game("g3", 1)), set(game("g2", 1)), set(game("g1", 0))]);
    const { container } = render(<MatchRow set={setOf(run)} me={ME} myUid="me" />);
    const row = parts(container);
    expect(row.mode.startsWith("1v1Room · Bo5")).toBe(true);
    expect(row.score).toBe("2 - 1");
  });

  it("links a room game's published ruleset to its page", () => {
    const duel = roomGame("1v1", [roomPlayer("b", "bob", 1, 1), roomPlayer("me", "ann", 2, 3)]);
    const link = "https://brawlonline.net/r/BCDFGH";
    duel.room = { code: "KFQB", mode: "1v1", ruleset: { code: "BCDFGH", name: "NorCal Weekly", version: 3, link } };
    const { container } = render(<MatchRow set={setOf(duel)} me={ME} myUid="me" />);
    const a = container.querySelector("[data-part=mode] a");
    expect(a?.textContent).toBe("NorCal Weekly v3");
    expect(a?.getAttribute("href")).toBe(link);
  });

  it("opens and closes on a click anywhere on the row, the players' column too, but not on a name", () => {
    // Board card: the players' column (the row's widest) stopped every click, so most of the row did nothing.
    const file = (n: number) =>
      ({
        id: `g${n}`,
        fileName: `G${n}.brep`,
        fullPath: `C:/r/G${n}.brep`,
        game: {
          players: [1, 2].map((port) => ({
            playerIndex: port - 1,
            port,
            type: 0,
            characterId: 9,
            characterColor: 0,
            isWinner: port === 1,
            connectCode: port === 1 ? "ME#1" : "BOB#2",
            displayName: port === 1 ? "me" : "bob",
            userId: port === 1 ? "me" : "bob",
            startStocks: 3,
          })),
          isTeams: false,
          stageId: 1,
          startTime: "2026-10-08T20:00:00Z",
          lastFrame: 3600,
        },
      } as unknown as FileResult);
    const onToggle = vi.fn();
    const set = { ...setOf(rankedSet), games: [file(1), file(2)] };
    const { container } = render(<MatchRow set={set} me={ME} myUid="me" onToggle={onToggle} />);
    fireEvent.click(container.querySelector("[data-part=players]")!);
    expect(onToggle).toHaveBeenCalledWith(set.key);
    onToggle.mockClear();
    fireEvent.click(container.querySelector("button[data-profile-link]")!);
    expect(onToggle).not.toHaveBeenCalled();
  });
});

describe("LeaderboardRow", () => {
  it("shows position, name, code, rating with one decimal and W-L, and marks my row", () => {
    const entry = {
      position: 7,
      uid: "me",
      displayName: "ann",
      connectCode: "ANN#1",
      rating: 1612.345,
      setsPlayed: 15,
      wins: 10,
      losses: 5,
    };
    const { container } = render(inTable(<LeaderboardRow entry={entry} isMe={true} />));
    const cells = Array.from(container.querySelectorAll("td")).map((td) => td.textContent);
    // No rank from an older server, no flag or main shown: those cells stay empty (the flag, name and code share a
    // cell since the redesign).
    expect(cells).toEqual(["7", "", "annANN#1", "", "1612.3", "10-5"]);
    expect(container.querySelector("tr")!.getAttribute("data-me")).toBe("true");
    const { container: other } = render(inTable(<LeaderboardRow entry={{ ...entry, uid: "x" }} isMe={false} />));
    expect(other.querySelector("tr")!.getAttribute("data-me")).toBeNull();
  });

  it("shows the player's flag beside their name and their primary main in its column when they show them", () => {
    const entry = {
      position: 2,
      uid: "k",
      displayName: "knux",
      connectCode: "KNUX#190",
      rating: 1890.2,
      setsPlayed: 120,
      wins: 78,
      losses: 42,
      country: "us",
      main: "random",
    };
    const { container } = render(inTable(<LeaderboardRow entry={entry} isMe={false} />));
    const cells = container.querySelectorAll("td");
    expect(cells[2].querySelector("[title='United States']")).toBeTruthy();
    expect(cells[3].querySelector("[data-testid=stock-random] text")?.textContent).toBe("?");
  });

  it("shows the rank's emblem, named in its alt text, or the sets left while placing", () => {
    const entry = {
      position: 3,
      uid: "x",
      displayName: "bo",
      connectCode: "BO#2",
      rating: 1540,
      setsPlayed: 30,
      wins: 20,
      losses: 10,
    };
    const ranked = render(
      inTable(<LeaderboardRow entry={{ ...entry, rank: { tier: "emerald", division: 2 } }} isMe={false} />),
    );
    expect(ranked.container.querySelector("img")!.getAttribute("alt")).toBe("Emerald 2");
    const placing = render(inTable(<LeaderboardRow entry={{ ...entry, rank: null, setsToPlace: 3 }} isMe={false} />));
    expect(placing.container.querySelector("img")).toBeNull();
    expect(placing.container.querySelectorAll("td")[1].textContent).toBe("3 more");
  });

  it("shows the last day's move beside the position: up green, down red, NEW, nothing when still", () => {
    const entry = {
      position: 4,
      uid: "x",
      displayName: "cy",
      connectCode: "CY#3",
      rating: 1500,
      setsPlayed: 9,
      wins: 5,
      losses: 4,
    };
    const change = (positionChange?: number | null) => {
      const { container } = render(inTable(<LeaderboardRow entry={{ ...entry, positionChange }} isMe={false} />));
      const el = container.querySelector<HTMLElement>("[data-testid=position-change]");
      return {
        text: container.querySelector("td")!.textContent,
        color: el?.style.color,
        arrow: el?.querySelector("svg"),
      };
    };
    const up = change(11);
    expect(up.text).toBe("411");
    expect(up.color).toBe(hexToRgb(RATING_UP_COLOR));
    expect(up.arrow).not.toBeNull();
    const down = change(-2);
    expect(down.text).toBe("4-2");
    expect(down.color).toBe(hexToRgb(RATING_DOWN_COLOR));
    expect(change(null)).toMatchObject({ text: "4NEW", arrow: null });
    expect(change(0)).toEqual({ text: "4", color: undefined, arrow: undefined });
    expect(change(undefined)).toEqual({ text: "4", color: undefined, arrow: undefined });
  });
});

function hexToRgb(hex: string): string {
  const n = parseInt(hex.slice(1), 16);
  return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
}
