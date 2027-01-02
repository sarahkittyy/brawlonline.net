import type { FileResult, PlayerInfo } from "@replays/types";
import { describe, expect, it } from "vitest";

import type { MatchHistoryItem } from "@/services/backend/types";

import {
  gameRecord,
  gamesByMatch,
  hasCharacter,
  headToHead,
  iWon,
  localGamesFilters,
  localSets,
  matchesWithCharacter,
  matchIdsOf,
  mergeSets,
  modeOfFile,
  myPort,
  nameOf,
  sessionsOf,
  viewerOf,
  winsByPlayer,
  withoutShortGames,
} from "./match_sets";

const ME = { uid: "me", code: "ME#1" };

const player = (port: number, code: string, won: boolean, extra: Partial<PlayerInfo> = {}): PlayerInfo => ({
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
  ...extra,
});

/** A game of `match` (number `n`) that the player won or lost against `them`, at `time`. */
const game = (
  match: string | undefined,
  n: number,
  iWin: boolean | null,
  time: string,
  them = "BOB#2",
  mine: Partial<PlayerInfo> = { userId: "me" },
  theirs: Partial<PlayerInfo> = {},
): FileResult => ({
  id: `${match}-${n}`,
  fileName: `${match} G${n}.brep`,
  fullPath: `C:/r/${match} G${n}.brep`,
  game: {
    players: [player(1, "ME#1", iWin === true, mine), player(2, them, iWin === false, theirs)],
    isTeams: false,
    stageId: 1,
    startTime: time,
    platform: undefined,
    consoleNickname: undefined,
    mode: undefined,
    lastFrame: 3600,
    timerType: undefined,
    startingTimerSeconds: undefined,
    sessionId: match,
    gameNumber: match ? n : undefined,
  },
});

const server = (matchId: string, createdAt: string): MatchHistoryItem => ({
  matchId,
  mode: "unranked",
  createdAt,
  status: "ASSIGNED",
  ranked: false,
  players: [],
  winner: null,
  endReason: null,
});

describe("match sets", () => {
  it("finds the player by their account, else by their code, and who won each game", () => {
    const won = game("m1", 1, true, "2026-12-17T22:00:00Z");
    expect(myPort(won, ME)).toBe(1);
    expect(myPort(game("m1", 1, true, "2026-12-17T22:00:00Z", "BOB#2", {}), { code: "ME#1" })).toBe(1);
    expect(myPort(won, { uid: "someone else", code: "NOPE#9" })).toBeUndefined();
    expect(iWon(won, ME)).toBe(true);
    expect(iWon(game("m1", 2, false, "2026-12-17T22:05:00Z"), ME)).toBe(false);
    // Nobody won (a quit, a disconnect): neither.
    expect(iWon(game("m1", 3, null, "2026-12-17T22:10:00Z"), ME)).toBeUndefined();
    expect(
      gameRecord([won, game("m1", 2, false, "2026-12-17T22:05:00Z"), game("m1", 3, null, "2026-12-17T22:10:00Z")], ME),
    ).toEqual([1, 1]);
  });

  it("groups games by their match in the order they were played; a game of no match is its own", () => {
    const grouped = gamesByMatch([
      game("m1", 2, false, "2026-12-17T22:05:00Z"),
      game(undefined, 1, true, "2026-12-17T21:00:00Z"),
      game("m1", 1, true, "2026-12-17T22:00:00Z"),
      // The same file twice (two folders listing it): once.
      game("m1", 1, true, "2026-12-17T22:00:00Z"),
    ]);
    expect([...grouped.keys()]).toEqual(["m1", "file:C:/r/undefined G1.brep"]);
    expect(grouped.get("m1")!.map((g) => g.game.gameNumber)).toEqual([1, 2]);
  });

  it("puts each server set's games under it and the games of no server set among them by time", () => {
    const sets = mergeSets({
      rows: [server("new", "2026-12-17T23:00:00Z"), server("old", "2026-12-17T20:00:00Z")],
      games: gamesByMatch([game("new", 1, true, "2026-12-17T23:01:00Z")]),
      localOnly: [
        game("friend", 1, true, "2026-12-17T21:00:00Z"),
        // Older than every server set loaded: may be one of the sets not loaded yet.
        game("older", 1, true, "2026-12-16T21:00:00Z"),
        // A server set's game: not its own set.
        game("new", 2, false, "2026-12-17T23:05:00Z"),
      ],
      complete: false,
    });
    expect(sets.map((s) => s.key)).toEqual(["new", "local:friend", "old"]);
    expect(sets[0].games).toHaveLength(1);
    expect(sets[2].games).toEqual([]);

    const all = mergeSets({
      rows: [],
      games: new Map(),
      localOnly: [game("older", 1, true, "2026-12-16T21:00:00Z")],
      complete: true,
    });
    expect(all.map((s) => s.key)).toEqual(["local:older"]);
  });

  it("lists a room run's games oldest first, though its matches come newest first", () => {
    const [set] = mergeSets({
      rows: [{ ...server("g3", "2026-12-17T22:00:00Z"), matchIds: ["g3", "g2", "g1"] }],
      games: gamesByMatch([
        game("g1", 1, true, "2026-12-17T22:00:00Z"),
        game("g3", 1, false, "2026-12-17T22:10:00Z"),
        game("g2", 1, true, "2026-12-17T22:05:00Z"),
      ]),
      endings: {
        g1: [{ path: "1", ending: "won" }],
        g2: [{ path: "2", ending: "won" }],
        g3: [{ path: "3", ending: "won" }],
      },
      localOnly: [],
      complete: true,
    });
    expect(set.games.map((g) => g.game.sessionId)).toEqual(["g1", "g2", "g3"]);
    expect(set.replays!.map((r) => r.path)).toEqual(["1", "2", "3"]);
  });

  it("takes a room game the server has no match for (quit, nobody reported it) into the room run it was played in", () => {
    const id = (n: number) => `mode.room-LJGN-2026-12-19T15:${10 + n}:00.000Z-${n}`;
    const at = (minute: number) => `2026-12-19T15:${String(minute).padStart(2, "0")}:20Z`;
    const roomGame = (match: string, time: string, iWin: boolean | null, bob = "bob") =>
      game(match, 1, iWin, time, "BOB#2", { userId: "me" }, { userId: bob });
    const seat = (uid: string, wins: number) => ({
      uid,
      displayName: uid,
      connectCode: "",
      wins,
      ratingBefore: null,
      ratingAfter: null,
      ratingChange: null,
    });
    const run: MatchHistoryItem & { matchIds: string[] } = {
      ...server(id(3), "2026-12-19T15:11:00Z"),
      mode: "room",
      players: [seat("me", 1), seat("bob", 1)],
      room: { code: "LJGN", mode: "1v1", set: null },
      matchIds: [id(3), id(1)],
    };
    const [first, quit, last] = [
      roomGame(id(1), at(11), true),
      roomGame(id(2), at(12), null),
      roomGame(id(3), at(13), false),
    ];
    const sets = mergeSets({
      rows: [run],
      games: gamesByMatch([first, last]),
      endings: {
        [id(1)]: [{ path: first.fullPath, ending: "won" }],
        [id(3)]: [{ path: last.fullPath, ending: "won" }],
      },
      localOnly: [
        quit,
        // Another room's, another opponent's and one well after the run: sets of their own.
        roomGame("mode.room-QQQQ-2026-12-19T15:12:30.000Z-9", at(12), null),
        roomGame(id(4), at(14), null, "carol"),
        roomGame(id(50), "2026-12-19T16:00:00Z", null),
      ],
      complete: true,
    });
    expect(sets.map((s) => s.key)).toEqual([
      `local:${id(50)}`,
      `local:${id(4)}`,
      "local:mode.room-QQQQ-2026-12-19T15:12:30.000Z-9",
      id(3),
    ]);
    expect(sets[3].games.map((g) => g.game.sessionId)).toEqual([id(1), id(2), id(3)]);
    // Its ending from the file, until the lookup by match id says it was quit.
    expect(sets[3].replays).toEqual([
      { path: first.fullPath, ending: "won" },
      { path: quit.fullPath, ending: "unfinished" },
      { path: last.fullPath, ending: "won" },
    ]);
  });

  it("counts the sets and games against one player from the replays here", () => {
    const games = [
      game("a", 1, true, "2026-12-17T22:00:00Z"),
      game("a", 2, true, "2026-12-17T22:05:00Z"),
      game("b", 1, false, "2026-12-17T23:00:00Z"),
      game("b", 2, true, "2026-12-17T23:05:00Z"),
      game("b", 3, false, "2026-12-17T23:10:00Z"),
      // Someone else's set.
      game("c", 1, true, "2026-12-17T23:20:00Z", "CY#3"),
    ];
    expect(headToHead(games, ME, "BOB#2")).toEqual({ sets: [1, 1], games: [3, 2] });
  });

  it("splits the sets where an hour or more passed", () => {
    const t = (hm: string) => ({ time: Date.parse(`2026-12-17T${hm}:00Z`) });
    expect(sessionsOf([t("23:00"), t("22:30"), t("20:00"), t("19:30"), t("18:30")]).map((s) => s.length)).toEqual([
      2, 2, 1,
    ]);
  });
});

describe("local sets", () => {
  /** A room game (its own match id, as the server makes every room game) between two players, at `time`. */
  const roomGame = (id: string, time: string, aWins: boolean, a = "AL#1", b = "BO#2", port = 1): FileResult => {
    const g = game(id, 1, null, time);
    return {
      ...g,
      fileName: `2026-12-17 0227 Room G${id.slice(1)} - x.brep`,
      fullPath: `C:/r/${id}.brep`,
      game: {
        ...g.game,
        sessionId: id,
        // (A room's slots change between games.)
        players: [player(port, a, aWins), player(3 - port, b, !aWins)],
      },
    };
  };

  it("reads the mode from the file's name", () => {
    expect(modeOfFile("2026-12-17 0227 Room G42 - KoF (Diddy Kong) vs sarahkitty (Mario).brep")).toBe("room");
    expect(modeOfFile("2026-12-17 0227 Ranked G2 - a vs b.brep")).toBe("ranked");
    expect(modeOfFile("2026-12-17 0227 2v2 G1 - a vs b.brep")).toBe("twos");
    expect(modeOfFile("2026-12-17 0227 Spectated Room G3 - a vs b.brep")).toBe("room");
    expect(modeOfFile("2026-12-17 0227 Offline - P1 (Mario) vs CPU (Fox).brep")).toBe("offline");
    expect(modeOfFile("Game 1.brep")).toBeUndefined();
  });

  it("makes a room's games in a row with the same players one set, and each player's wins add up across slots", () => {
    const games = [
      roomGame("r1", "2026-12-17T02:00:00Z", true),
      roomGame("r2", "2026-12-17T02:05:00Z", false, "AL#1", "BO#2", 2),
      roomGame("r3", "2026-12-17T02:10:00Z", true),
      // Someone else: a set of its own.
      roomGame("r4", "2026-12-17T02:15:00Z", true, "AL#1", "CY#3"),
      // The first two again, but after a long break.
      roomGame("r5", "2026-12-17T03:30:00Z", true),
    ];
    const sets = localSets(games);
    expect(sets.map((s) => s.map((g) => g.game.sessionId))).toEqual([["r5"], ["r4"], ["r1", "r2", "r3"]]);
    expect(winsByPlayer(sets[2]).map((w) => [w.player.connectCode, w.wins])).toEqual([
      ["AL#1", 2],
      ["BO#2", 1],
    ]);
  });

  it("sees a set from the player's side, else from the side of two others that won more of it", () => {
    const games = [
      game("m1", 1, true, "2026-12-17T22:00:00Z"),
      game("m1", 2, false, "2026-12-17T22:05:00Z"),
      game("m1", 3, true, "2026-12-17T22:10:00Z"),
    ];
    expect(viewerOf(games, ME)).toBe(ME);
    // Another's set (spectated): ME#1 won two of three.
    const other = { uid: "x", code: "X#9" };
    const viewer = viewerOf(games, other);
    expect(viewer).toEqual({ uid: "me", code: "ME#1" });
    expect(games.map((g) => iWon(g, viewer))).toEqual([true, false, true]);
    expect(viewerOf(games.slice(1, 2), other)).toEqual({ uid: null, code: "BOB#2" });
  });

  it("keeps a ranked set's games together and apart from the room games around it", () => {
    const ranked = (n: number, time: string) => ({
      ...game("m1", n, true, time),
      fileName: `2026-12-17 0227 Ranked G${n} - x.brep`,
    });
    const sets = localSets([
      ranked(1, "2026-12-17T02:00:00Z"),
      ranked(2, "2026-12-17T02:05:00Z"),
      roomGame("r1", "2026-12-17T02:10:00Z", true, "ME#1", "BOB#2"),
    ]);
    expect(sets.map((s) => s.length)).toEqual([1, 2]);
  });
});

describe("the character filter", () => {
  const FOX = 0x07;
  const at = "2026-12-17T22:00:00Z";
  const as = (characterId: number) => ({ characterId });
  /** `file`'s game of `match`, named as the launcher names a game of `mode`. */
  const named = (file: FileResult, mode: string): FileResult => ({
    ...file,
    fileName: `2026-12-17 2200 ${mode} G1 - x`,
  });

  it("finds a character whoever played it, and a mod's form of it in its own game alone", () => {
    expect(hasCharacter(game("m", 1, true, at, "BOB#2", as(FOX)), FOX)).toBe(true);
    expect(hasCharacter(game("m", 1, true, at, "BOB#2", {}, as(FOX)), FOX)).toBe(true);
    expect(hasCharacter(game("m", 1, true, at), FOX)).toBe(false);
    // Combo Mode's Fox (Melee), 0x55: nobody in Project+.
    expect(hasCharacter(game("m", 1, true, at, "BOB#2", as(0x55)), FOX)).toBe(false);
  });

  it("keeps every game of a set it was played in, and none of the others", () => {
    const games = [
      game("a", 1, true, at),
      game("a", 2, true, at, "BOB#2", as(FOX)),
      game("b", 1, true, at),
      game(undefined, 3, true, at, "BOB#2", as(FOX)),
    ];
    expect(matchesWithCharacter(games, FOX).map((g) => g.id)).toEqual(["a-1", "a-2", "undefined-3"]);
  });

  it("asks the server for each match once, a tab's by the files' names", () => {
    const games = [
      named(game("r", 2, true, at), "Ranked"),
      named(game("r", 1, true, at), "Ranked"),
      named(game("d", 1, true, at), "Direct"),
      named(game("room", 1, true, at), "Room"),
      game("renamed", 1, true, at),
      game(undefined, 1, true, at),
    ];
    expect(matchIdsOf(games, "all")).toEqual(["r", "d", "room", "renamed"]);
    expect(matchIdsOf(games, "ranked")).toEqual(["r", "renamed"]);
    expect(matchIdsOf(games, "unranked")).toEqual(["d", "renamed"]);
    expect(matchIdsOf(games, "rooms")).toEqual(["room", "renamed"]);
  });
});

describe("offline games (bug report #1278)", () => {
  /** A game of no match: P1 against a second player or a CPU on port 2. */
  const offline = (time: string, p1Wins: boolean, cpu: boolean): FileResult => {
    const g = game(undefined, 1, p1Wins, time);
    const at = time.replace(/\D/g, "").slice(8, 12);
    const nobody = { connectCode: "", displayName: "", userId: undefined };
    return {
      ...g,
      fileName: `2027-01-01 ${at} Offline - a vs b.brep`,
      fullPath: `C:/r/${time}.brep`,
      game: {
        ...g.game,
        players: [player(1, "", p1Wins, nobody), player(2, "", !p1Wins, { ...nobody, type: cpu ? 1 : 0 })],
      },
    };
  };
  const games = [
    offline("2027-01-01T22:00:00Z", true, false),
    offline("2027-01-01T22:05:00Z", false, false),
    offline("2027-01-01T22:08:00Z", true, false),
    offline("2027-01-01T22:12:00Z", true, true),
    offline("2027-01-01T23:12:00Z", true, true),
  ];

  it("names the players P1 to P4 and CPU", () => {
    expect(games[0].game.players.map(nameOf)).toEqual(["P1", "P2"]);
    expect(games[3].game.players.map(nameOf)).toEqual(["P1", "CPU"]);
  });

  it("are one set while the same players play on, with each one's wins", () => {
    const sets = localSets(games);
    expect(sets.map((s) => s.length)).toEqual([1, 1, 3]);
    expect(winsByPlayer(sets[2]).map(({ player: p, wins }) => [nameOf(p), wins])).toEqual([
      ["P1", 2],
      ["P2", 1],
    ]);
  });

  it("are not asked of the server", () => {
    expect(matchIdsOf(games, "all")).toEqual([]);
  });
});

describe("localGamesFilters", () => {
  /** Whether SQLite's LIKE (case-insensitive) finds the text search's pattern in a file name, as textSearch asks it. */
  const nameMatches = (filter: ReturnType<typeof localGamesFilters>[number], fileName: string) => {
    if (filter.type !== "textSearch") {
      throw new Error(filter.type);
    }
    const like = `%${filter.query}%`
      .replace(/[.*+?^${}()|[\]\\]/g, "\\$&")
      .replace(/%/g, ".*")
      .replace(/_/g, ".");
    return new RegExp(`^${like}$`, "is").test(fileName);
  };

  it("lists spectated games alone in the Spectated tab and none of them in the player's own (bug report #855)", () => {
    const [only] = localGamesFilters([], [], "spectated");
    const [none] = localGamesFilters([], [], "own");
    expect(only).toMatchObject({ type: "textSearch", searchFileNameOnly: true, negate: false });
    expect(none).toMatchObject({ type: "textSearch", searchFileNameOnly: true, negate: true });
    expect(nameMatches(only, "2026-12-17 2349 Spectated Unranked G6 - epicRAMEN vs noxd.brep")).toBe(true);
    expect(nameMatches(only, "2026-10-24 1530 Spectated Online G1 - abc.brep")).toBe(true);
    // The player's own game, a room game with a player named Spectated, an old game of no such name.
    expect(nameMatches(only, "2026-12-17 0227 Ranked G2 - a vs b.brep")).toBe(false);
    expect(nameMatches(only, "2026-12-17 0227 Room G4 - x - Spectated (Mario) vs b (Wario).brep")).toBe(false);
    expect(nameMatches(only, "Game_20231201T120000.brep")).toBe(false);
  });

  it("lists offline games alone in the Offline tab, and among the player's own (bug report #1278)", () => {
    const [only] = localGamesFilters([], [], "offline");
    const [own] = localGamesFilters([], [], "own");
    expect(only).toMatchObject({ type: "textSearch", searchFileNameOnly: true, negate: false });
    const offline = "2027-01-01 2349 Offline - P1 (Mario) vs CPU (Fox).brep";
    expect(nameMatches(only, offline)).toBe(true);
    expect(nameMatches(own, offline)).toBe(false);
    expect(nameMatches(only, "2026-12-17 0227 Room G4 - Offline - a (Mario) vs b (Wario).brep")).toBe(false);
  });

  it("logged out lists every game here, and keeps the match and player filters", () => {
    expect(localGamesFilters([], [], undefined)).toEqual([]);
    expect(localGamesFilters(["m1"], ["A#1"], undefined)).toEqual([
      { type: "session", sessionIds: ["m1"], negate: true },
      { type: "player", connectCode: "A#1" },
    ]);
    expect(localGamesFilters(["m1"], ["A#1"], "spectated").map((f) => f.type)).toEqual([
      "session",
      "player",
      "textSearch",
    ]);
  });
});

describe("withoutShortGames", () => {
  const T = "2026-12-17T22:00:00Z";
  const lasting = (g: FileResult, lastFrame: number | undefined): FileResult => ({
    ...g,
    game: { ...g.game, lastFrame },
  });
  /** 30 seconds, in a replay's frames (its first is -123). */
  const HALF_MINUTE = 1800 - 123;
  const quit = lasting(game("m1", 1, null, T), HALF_MINUTE - 1);
  const setOf = (games: FileResult[], players?: Partial<MatchHistoryItem["players"][number]>[]) =>
    mergeSets({
      rows: players ? [{ ...server("m1", T), players: players as MatchHistoryItem["players"] }] : [],
      games: players ? gamesByMatch(games) : new Map(),
      endings: { m1: games.map((g) => ({ path: g.fullPath, ending: "quit" as const })) },
      localOnly: players ? [] : games,
      complete: true,
    });
  const shown = (sets: ReturnType<typeof setOf>, keep = (_: FileResult) => false) =>
    withoutShortGames(sets, keep).map((s) => s.games.map((g) => g.game.gameNumber));

  it("leaves out the games under 30 seconds nobody won, and a set of nothing else", () => {
    const won = lasting(game("m1", 2, true, T), 600);
    const longQuit = lasting(game("m1", 3, null, T), HALF_MINUTE);
    const unknown = lasting(game("m1", 4, null, T), undefined);
    const sets = setOf([quit, won, longQuit, unknown]);
    expect(shown(sets)).toEqual([[2, 3, 4]]);
    // The score's note counts the games shown.
    expect(withoutShortGames(sets, () => false)[0].replays).toHaveLength(3);
    expect(shown(setOf([quit]))).toEqual([]);
    expect(shown(setOf([quit]), (g) => g === quit)).toEqual([[1]]);
  });

  it("keeps a server's set with a result, and one with no games here", () => {
    const players = (mine: object) => [
      { uid: "me", wins: 0, ...mine },
      { uid: "bob", wins: 0 },
    ];
    expect(shown(setOf([quit], players({})))).toEqual([]);
    expect(shown(setOf([quit], players({ wins: 1 })))).toEqual([[1]]);
    expect(shown(setOf([quit], players({ ratingChange: 12 })))).toEqual([[1]]);
    expect(shown(setOf([], players({})))).toEqual([[]]);
  });
});
