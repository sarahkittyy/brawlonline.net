import type { FileResult, PlayerInfo } from "@replays/types";
import { describe, expect, it } from "vitest";

import type { MatchHistoryItem } from "@/services/backend/types";

import { gameRecord, gamesByMatch, headToHead, iWon, mergeSets, myPort, sessionsOf } from "./match_sets";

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
): FileResult => ({
  id: `${match}-${n}`,
  fileName: `${match} G${n}.brep`,
  fullPath: `C:/r/${match} G${n}.brep`,
  game: {
    players: [player(1, "ME#1", iWin === true, mine), player(2, them, iWin === false)],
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
