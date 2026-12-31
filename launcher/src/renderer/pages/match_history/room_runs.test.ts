import { describe, expect, it } from "vitest";

import { formatMatchScore } from "@/lib/ranked_format";
import type { MatchHistoryItem, MatchHistoryPlayer, RoomMode } from "@/services/backend/types";

import { condenseRoomRuns, ROOM_RUN_GAP_MS } from "./room_runs";

const player = (uid: string, wins: number, extra: Partial<MatchHistoryPlayer> = {}): MatchHistoryPlayer => ({
  uid,
  displayName: uid,
  connectCode: `${uid.toUpperCase()}#1`,
  wins,
  ratingBefore: null,
  ratingAfter: null,
  ratingChange: null,
  ...extra,
});

const at = (minutes: number) => new Date(Date.UTC(2026, 10, 27, 5, 0) + minutes * 60_000).toISOString();

const roomGame = (
  id: string,
  minutes: number,
  players: MatchHistoryPlayer[],
  {
    code = "FXDC",
    mode = "1v1" as RoomMode,
    ruleset = null as { code: string; version: number } | null,
    set = null as string | null,
  } = {},
): MatchHistoryItem => ({
  matchId: id,
  mode: "room",
  createdAt: at(minutes),
  status: "ASSIGNED",
  ranked: false,
  players,
  winner: null,
  endReason: null,
  room: {
    code,
    mode,
    ruleset: ruleset && { ...ruleset, name: "Rules", link: "" },
    set: set ? { id: set, bestOf: 3 } : null,
  },
});

const unranked = (id: string, minutes: number, players: MatchHistoryPlayer[]): MatchHistoryItem => ({
  matchId: id,
  mode: "unranked",
  createdAt: at(minutes),
  status: "ASSIGNED",
  ranked: false,
  players,
  winner: null,
  endReason: null,
});

describe("condenseRoomRuns", () => {
  it("makes a room's games in a row with the same players one row, like a set (bug #387)", () => {
    // Newest first, as the server lists them: tvet won all three, one at a time.
    const games = [3, 2, 1].map((n) => roomGame(`g${n}`, n * 3, [player("tvet", 1), player("kota", 0)]));
    const rows = condenseRoomRuns(games);
    expect(rows).toHaveLength(1);
    expect(rows[0].matchIds).toEqual(["g3", "g2", "g1"]);
    expect(rows[0].matchId).toBe("g3");
    expect(rows[0].createdAt).toBe(at(3));
    expect(rows[0].players.map((p) => [p.uid, p.wins])).toEqual([
      ["tvet", 3],
      ["kota", 0],
    ]);
    expect(formatMatchScore(rows[0], "kota")).toBe("0 - 3");
  });

  it("adds each game's wins by player, whatever slot order the games list them in", () => {
    const rows = condenseRoomRuns([
      roomGame("g2", 5, [player("kota", 1), player("tvet", 0)]),
      roomGame("g1", 1, [player("tvet", 1), player("kota", 0)]),
    ]);
    expect(rows).toHaveLength(1);
    expect(formatMatchScore(rows[0], "kota")).toBe("1 - 1");
  });

  it("starts a new row when someone joins or leaves, the room or its ruleset changes, or another match comes between", () => {
    const two = () => [player("a", 1), player("b", 0)];
    const rows = condenseRoomRuns([
      roomGame("joined", 30, [...two(), player("c", 0)], { mode: "ffa" }),
      roomGame("r2", 27, two(), { ruleset: { code: "ABCD", version: 2 } }),
      roomGame("r1", 24, two(), { ruleset: { code: "ABCD", version: 1 } }),
      roomGame("other-room", 21, two(), { code: "QRST" }),
      roomGame("g2", 18, two()),
      unranked("between", 15, two()),
      roomGame("g1", 12, two()),
    ]);
    expect(rows.map((r) => r.matchIds)).toEqual([
      ["joined"],
      ["r2"],
      ["r1"],
      ["other-room"],
      ["g2"],
      ["between"],
      ["g1"],
    ]);
  });

  it("keeps a room's best-of sets apart: each set is one row, and the single games around them another", () => {
    const two = (aWins: number) => [player("a", aWins), player("b", 1 - aWins)];
    const rows = condenseRoomRuns([
      roomGame("after2", 60, two(1)),
      roomGame("after1", 57, two(1)),
      // Two Bo3s back to back between the same players, the first's games far apart (a pause).
      roomGame("s2g2", 54, two(1), { set: "s2g1" }),
      roomGame("s2g1", 51, two(1), { set: "s2g1" }),
      roomGame("s1g3", 48, two(1), { set: "s1g1" }),
      roomGame("s1g2", 6, two(0), { set: "s1g1" }),
      roomGame("s1g1", 3, two(1), { set: "s1g1" }),
      roomGame("before", 1, two(0)),
    ]);
    expect(rows.map((r) => r.matchIds)).toEqual([
      ["after2", "after1"],
      ["s2g2", "s2g1"],
      ["s1g3", "s1g2", "s1g1"],
      ["before"],
    ]);
    expect(formatMatchScore(rows[2], "a")).toBe("2 - 1");
    expect(rows[2].room?.set).toEqual({ id: "s1g1", bestOf: 3 });
  });

  it("starts a new row after a long pause between two games", () => {
    const two = () => [player("a", 1), player("b", 0)];
    const gap = ROOM_RUN_GAP_MS / 60_000;
    const rows = condenseRoomRuns([
      roomGame("later", 2 * gap + 2, two()),
      roomGame("g2", gap + 1, two()),
      roomGame("g1", 1, two()),
    ]);
    expect(rows.map((r) => r.matchIds)).toEqual([["later"], ["g2", "g1"]]);
  });

  it("makes a team battle's games one row whatever the teams were (random teams are dealt anew every game)", () => {
    // The winners are team 0: a with b, a with c, then d with a.
    const teams = (...winners: string[]) =>
      ["a", "b", "c", "d"].map((uid) =>
        player(uid, winners.includes(uid) ? 1 : 0, { team: winners.includes(uid) ? 0 : 1 }),
      );
    const rows = condenseRoomRuns([
      roomGame("g3", 9, teams("d", "a"), { mode: "teams" }),
      roomGame("g2", 6, teams("a", "c"), { mode: "teams" }),
      roomGame("g1", 3, teams("a", "b"), { mode: "teams" }),
    ]);
    expect(rows.map((r) => r.matchIds)).toEqual([["g3", "g2", "g1"]]);
    // No teams for the row: its players' were not the same all along.
    expect(rows[0].players.map((p) => [p.uid, p.wins, p.team])).toEqual([
      ["a", 3, null],
      ["b", 1, null],
      ["c", 1, null],
      ["d", 1, null],
    ]);
    expect(formatMatchScore(rows[0], "a")).toBe("3 - 0");
    expect(formatMatchScore(rows[0], "b")).toBe("1 - 2");
  });

  it("keeps a team battle run's teams when they stayed the same", () => {
    const teams = (won: number) => [
      player("a", won, { team: 0 }),
      player("b", won, { team: 0 }),
      player("c", 1 - won, { team: 1 }),
    ];
    const rows = condenseRoomRuns([
      roomGame("g2", 6, teams(1), { mode: "teams" }),
      roomGame("g1", 3, teams(0), { mode: "teams" }),
    ]);
    expect(rows).toHaveLength(1);
    expect(rows[0].players.map((p) => p.team)).toEqual([0, 0, 1]);
    expect(formatMatchScore(rows[0], "a")).toBe("1 - 1");
  });

  it("scores a free-for-all run by my wins and the won games I didn't win, without one game's place", () => {
    const ffa = (winner: string | null) =>
      ["a", "b", "c"].map((uid, i) =>
        player(uid, uid === winner ? 1 : 0, { place: winner ? i + 1 : null, port: i + 1 }),
      );
    // b, a, a draw (nobody won), then a.
    const rows = condenseRoomRuns([
      roomGame("g4", 12, ffa("b"), { mode: "ffa" }),
      roomGame("g3", 9, ffa("a"), { mode: "ffa" }),
      roomGame("g2", 6, ffa(null), { mode: "ffa" }),
      roomGame("g1", 3, ffa("a"), { mode: "ffa" }),
    ]);
    expect(rows).toHaveLength(1);
    expect(rows[0].games).toBe(3);
    expect(rows[0].players.every((p) => p.place == null)).toBe(true);
    expect(formatMatchScore(rows[0], "a")).toBe("2 - 1");
    expect(formatMatchScore(rows[0], "c")).toBe("0 - 3");
  });

  it("leaves single games and the other modes as they are", () => {
    const game = roomGame("g1", 3, [player("a", 0, { place: 2 }), player("b", 1, { place: 1 })], { mode: "ffa" });
    const set = unranked("u1", 1, [player("a", 2), player("b", 1)]);
    const rows = condenseRoomRuns([game, set]);
    expect(rows).toEqual([
      { ...game, matchIds: ["g1"] },
      { ...set, matchIds: ["u1"] },
    ]);
    expect(formatMatchScore(rows[0], "a")).toBe("2nd");
  });
});
