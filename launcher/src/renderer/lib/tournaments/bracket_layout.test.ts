import type { BracketSet, SetSide, SetSource } from "@accounts/tournament_types";
import { describe, expect, it } from "vitest";

import { layoutBracket, setLetter } from "./bracket_layout";

const set = (id: number, side: SetSide, round: number, from: [SetSource, SetSource]): BracketSet => ({
  id,
  side,
  round,
  from,
  top: 0,
  bestOf: 3,
  status: "waiting",
  entries: [null, null],
  result: null,
  games: null,
  held: false,
  endedAt: null,
  objection: null,
  live: null,
});

describe("setLetter", () => {
  it("letters sets as start.gg does", () => {
    expect([0, 1, 25, 26, 27, 51, 52, 701, 702].map(setLetter)).toEqual([
      "A",
      "B",
      "Z",
      "AA",
      "AB",
      "AZ",
      "BA",
      "ZZ",
      "AAA",
    ]);
  });
});

describe("layoutBracket", () => {
  // Four entrants, double elimination with the second grand final set.
  const four = [
    set(0, "winners", 1, [{ seed: 1 }, { seed: 4 }]),
    set(1, "winners", 1, [{ seed: 2 }, { seed: 3 }]),
    set(2, "winners", 2, [{ winnerOf: 0 }, { winnerOf: 1 }]),
    set(3, "losers", 1, [{ loserOf: 0 }, { loserOf: 1 }]),
    set(4, "losers", 2, [{ winnerOf: 3 }, { loserOf: 2 }]),
    set(5, "grand-final", 1, [{ winnerOf: 2 }, { winnerOf: 4 }]),
    set(6, "grand-final-reset", 1, [{ winnerOf: 5 }, { loserOf: 5 }]),
  ];

  it("puts a set midway between the sets its players come from", () => {
    const layout = layoutBracket(four);
    const at = (id: number) => [...layout.winners.sets, ...layout.losers.sets].find((p) => p.set.id === id)!;
    expect([at(0).row, at(1).row, at(2).row]).toEqual([0, 1, 0.5]);
    expect([at(0).column, at(2).column, at(5).column, at(6).column]).toEqual([0, 1, 2, 3]);
    expect(at(5).row).toBe(0.5);
    expect([at(3).row, at(4).row, at(4).column]).toEqual([0, 0, 1]);
    expect(layout.winners.rows).toBe(2);
    expect(layout.losers.rows).toBe(1);
    expect(layout.winners.columns.map((c) => c.special ?? c.fromLast)).toEqual([
      1,
      0,
      "grand-final",
      "grand-final-reset",
    ]);
    expect(layout.links).toContainEqual([2, 5]);
    expect(layout.links).toContainEqual([5, 6]);
  });

  it("gives every set its own place, with byes", () => {
    // Three entrants: seed 1 has a bye, so the winners' first round has one set.
    const three = [
      set(0, "winners", 1, [{ seed: 2 }, { seed: 3 }]),
      set(1, "winners", 2, [{ seed: 1 }, { winnerOf: 0 }]),
      set(2, "losers", 2, [{ loserOf: 0 }, { loserOf: 1 }]),
      set(3, "grand-final", 1, [{ winnerOf: 1 }, { winnerOf: 2 }]),
    ];
    const layout = layoutBracket(three);
    const seen = new Set(layout.winners.sets.map((p) => `${p.column}/${p.row}`));
    expect(seen.size).toBe(layout.winners.sets.length);
    expect(layout.losers.sets).toHaveLength(1);
    expect(layout.losers.columns.map((c) => c.number)).toEqual([1]);
  });

  it("puts a third-place set under the final", () => {
    const single = [
      set(0, "winners", 1, [{ seed: 1 }, { seed: 4 }]),
      set(1, "winners", 1, [{ seed: 2 }, { seed: 3 }]),
      set(2, "winners", 2, [{ winnerOf: 0 }, { winnerOf: 1 }]),
      set(3, "third-place", 2, [{ loserOf: 0 }, { loserOf: 1 }]),
    ];
    const layout = layoutBracket(single);
    const third = layout.winners.sets.find((p) => p.set.id === 3)!;
    expect([third.column, third.row]).toEqual([1, 2]);
    expect(layout.losers.rows).toBe(0);
  });
});
