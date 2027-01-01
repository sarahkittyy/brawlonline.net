import type { BracketSet, SetGame } from "@accounts/tournament_types";
import { describe, expect, it } from "vitest";

import type { Games } from "./line_score";
import {
  canToggle,
  changedWinner,
  countOf,
  isWhole,
  knownGames,
  playedAfter,
  staffOutcome,
  toggleCell,
} from "./line_score";

const game = (winner: 0 | 1): SetGame => ({ winner, by: "room" });
const set = (over: Partial<BracketSet> = {}): BracketSet =>
  ({
    id: 0,
    side: "winners",
    round: 1,
    from: [{ seed: 1 }, { seed: 2 }],
    top: 0,
    bestOf: 3,
    status: "ready",
    entries: [1, 2],
    result: null,
    games: null,
    held: false,
    endedAt: null,
    objection: null,
    live: null,
    ...over,
  } as BracketSet);
const done = (winner: 0 | 1, score: [number, number], games: Games | null, over: Partial<BracketSet> = {}) =>
  set({ status: "done", result: { winner, score, how: "played" }, games: games?.map(game) ?? null, ...over });

describe("a set's games as a line score", () => {
  it("counts the games and knows a whole set", () => {
    expect(countOf([0, 1, 0])).toEqual([2, 1]);
    expect(isWhole([0, 1], 3)).toBe(false);
    expect(isWhole([0, 1, 0], 3)).toBe(true);
    expect(isWhole([1, 1, 0, 1], 5)).toBe(true);
    expect(isWhole([1, 1, 0], 5)).toBe(false);
  });

  it("shows the games the server knows in order, and only starts a draft from a score alone", () => {
    const even = { score: [1, 1] } as BracketSet["live"];
    expect(knownGames(set({ games: [game(0), game(1)], live: even }))).toEqual({ games: [0, 1], ordered: true });
    // Games that are not the score any more (staff corrected a finished set's score): the score alone.
    expect(knownGames(done(0, [2, 0], [0, 1, 0]))).toEqual({ games: [0, 0], ordered: false });
    // Staff entered 1-2 without the order: nothing to show game by game.
    const live = { score: [1, 2] } as BracketSet["live"];
    expect(knownGames(set({ live }))).toEqual({ games: [0, 1, 1], ordered: false });
    expect(knownGames(set())).toEqual({ games: [], ordered: true });
    // A forfeit has no games.
    const forfeit = set({ status: "done", result: { winner: 0, score: [0, 0], how: "forfeit" } });
    expect(knownGames(forfeit).games).toEqual([]);
  });

  it("enters games in order: the next one, another winner for one, the last one taken back", () => {
    expect(toggleCell([], 0, 1, 3)).toEqual([1]);
    expect(toggleCell([1], 1, 0, 3)).toEqual([1, 0]);
    // Not the next game: nothing.
    expect(canToggle([1], 2, 3)).toBe(false);
    expect(toggleCell([1], 2, 0, 3)).toEqual([1]);
    // The other side's cell of a game gives it to them.
    expect(toggleCell([1, 0], 0, 0, 3)).toEqual([0, 0]);
    // The winner's own cell: the last game goes, an earlier one stays.
    expect(toggleCell([1, 0], 1, 0, 3)).toEqual([1]);
    expect(toggleCell([1, 0], 0, 1, 3)).toEqual([1, 0]);
    // A decided set takes no more games, and a change that decides it earlier drops the games after.
    expect(canToggle([0, 0], 2, 3)).toBe(false);
    expect(toggleCell([0, 1, 1], 1, 0, 3)).toEqual([0, 0]);
    // Never more games than the set has.
    expect(canToggle([0, 1, 0, 1, 0], 5, 5)).toBe(false);
  });
});

describe("what the staff's draft of a set's games does", () => {
  it("is nothing when the draft is what the set has", () => {
    expect(staffOutcome(set({ games: [game(0)], live: { score: [1, 0] } as BracketSet["live"] }), [0], 0)).toBeNull();
    expect(staffOutcome(done(0, [2, 1], [0, 1, 0]), [0, 1, 0], 2)).toBeNull();
  });

  it("saves the games so far of a set being played, in order, and reports it once a side has the games", () => {
    const live = { score: [1, 0] } as BracketSet["live"];
    expect(staffOutcome(set({ games: [game(0)], live }), [0, 1], 0)).toEqual({
      action: { do: "score", score: [1, 1], games: [0, 1] },
      final: false,
      score: [1, 1],
      resets: false,
    });
    expect(staffOutcome(set({ games: [game(0)], live }), [0, 1, 1], 0)).toEqual({
      action: { do: "score", score: [1, 2], games: [0, 1, 1] },
      final: true,
      score: [1, 2],
      resets: false,
    });
  });

  it("corrects a finished set's games for the same winner without touching later sets", () => {
    expect(staffOutcome(done(0, [2, 1], [0, 1, 0]), [0, 0], 2)).toEqual({
      action: { do: "report", winner: 0, score: [2, 0], games: [0, 0] },
      final: false,
      score: [2, 0],
      resets: false,
    });
  });

  it("takes the later sets back when a finished set gets another winner or is opened again", () => {
    const other = staffOutcome(done(0, [2, 1], [0, 1, 0]), [0, 1, 1], 2);
    expect(other).toEqual({
      action: { do: "report", winner: 1, score: [1, 2], games: [0, 1, 1], withLater: true },
      final: true,
      score: [1, 2],
      resets: true,
    });
    const open = staffOutcome(done(0, [2, 1], [0, 1, 0]), [0, 1], 2);
    expect(open?.action).toEqual({ do: "score", score: [1, 1], games: [0, 1], withLater: true });
    expect(open?.resets).toBe(true);
    // Nothing was played after it: nothing to take back.
    expect(staffOutcome(done(0, [2, 1], [0, 1, 0]), [0, 1, 1], 0)?.action).toEqual({
      do: "report",
      winner: 1,
      score: [1, 2],
      games: [0, 1, 1],
    });
  });

  it("changes a played set's winner by turning its score round", () => {
    expect(changedWinner(done(0, [2, 1], null), 1)).toEqual({
      action: { do: "report", winner: 1, score: [1, 2], withLater: true },
      final: true,
      score: [1, 2],
      resets: true,
    });
    expect(changedWinner(set({ status: "done", result: { winner: 0, score: [0, 0], how: "forfeit" } }), 0)).toBeNull();
    expect(changedWinner(set(), 0)).toBeNull();
  });
});

describe("the sets played after a set", () => {
  // Four players, double elimination: A, B winners round 1; C winners final; D losers round 1 (losers of A, B);
  // E losers final (loser of C, winner of D); F grand final.
  const sets = [
    done(0, [2, 0], null, { id: 0 }),
    done(1, [0, 2], null, { id: 1, from: [{ seed: 2 }, { seed: 3 }] }),
    done(0, [2, 1], null, { id: 2, from: [{ winnerOf: 0 }, { winnerOf: 1 }] }),
    done(0, [2, 0], null, { id: 3, side: "losers", from: [{ loserOf: 0 }, { loserOf: 1 }] }),
    set({ id: 4, side: "losers", from: [{ loserOf: 2 }, { winnerOf: 3 }] }),
    set({ id: 5, side: "grand-final", status: "waiting", from: [{ winnerOf: 2 }, { winnerOf: 4 }] }),
  ];

  it("are the finished ones its winner and loser went on to, and theirs", () => {
    expect(playedAfter(sets, 0).map((s) => s.id)).toEqual([2, 3]);
    expect(playedAfter(sets, 2).map((s) => s.id)).toEqual([]);
    expect(playedAfter(sets, 3).map((s) => s.id)).toEqual([]);
  });

  it("follow a set whose source has a larger id", () => {
    const odd = [
      done(0, [2, 0], null, { id: 0, from: [{ winnerOf: 2 }, { seed: 1 }] }),
      done(0, [2, 0], null, { id: 1 }),
      done(0, [2, 0], null, { id: 2, from: [{ winnerOf: 1 }, { seed: 4 }] }),
    ];
    expect(playedAfter(odd, 1).map((s) => s.id)).toEqual([0, 2]);
  });
});
