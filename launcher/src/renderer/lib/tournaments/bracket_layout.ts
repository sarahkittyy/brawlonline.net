import type { BracketSet } from "@accounts/tournament_types";

/** A set's letter, as start.gg names sets: A ... Z, AA, AB ... by the set's id. */
export function setLetter(id: number): string {
  let n = id;
  let s = "";
  do {
    s = String.fromCharCode(65 + (n % 26)) + s;
    n = Math.floor(n / 26) - 1;
  } while (n >= 0);
  return s;
}

export type Column = {
  side: "winners" | "losers";
  /** From 0, left to right, over the rounds that have sets. */
  index: number;
  /** 1-based among the side's rounds that have sets. */
  number: number;
  /** How far the round is from its side's last one: 0 the final, 1 the semifinal, 2 the quarterfinal. */
  fromLast: number;
  /** The grand final's columns, at the right of the winners'. */
  special?: "grand-final" | "grand-final-reset";
  bestOf: number;
};

export type PlacedSet = {
  set: BracketSet;
  column: number;
  /** In rows, from the top of its block (the winners' or the losers'); halves for a set between two. */
  row: number;
};

export type Block = { columns: Column[]; sets: PlacedSet[]; rows: number };

export type BracketLayout = {
  winners: Block;
  /** No rows for a single elimination. */
  losers: Block;
  /** Lines from a set to the set its winner goes to, within a block: [from id, to id]. */
  links: [number, number][];
};

const feeder = (set: BracketSet, slot: 0 | 1): number | null => {
  const from = set.from[slot];
  return "winnerOf" in from ? from.winnerOf : null;
};

/**
 * Where each set of a bracket is drawn (docs/design/tournaments-ui.md §4): rounds are columns, a set sits midway
 * between the sets its players come from, and a first set of its branch takes the next free row. The server's
 * structure holds only sets that are played (a bye makes none), so rounds can be uneven and a set can have one
 * feeder or none. A set with status `skipped` (the grand final's second set when it is not needed) is still
 * placed: the caller dims it.
 */
export function layoutBracket(sets: BracketSet[]): BracketLayout {
  const byId = new Map(sets.map((s) => [s.id, s]));
  const links: [number, number][] = [];

  const place = (side: "winners" | "losers"): Block => {
    const main = sets.filter((s) => s.side === side);
    const rounds = [...new Set(main.map((s) => s.round))].sort((a, b) => a - b);
    const columnOf = new Map(rounds.map((r, i) => [r, i]));
    const rowOf = new Map<number, number>();
    let next = 0;
    const visit = (set: BracketSet): number => {
      const known = rowOf.get(set.id);
      if (known != null) {
        return known;
      }
      const rows: number[] = [];
      for (const slot of [0, 1] as const) {
        const id = feeder(set, slot);
        const from = id != null ? byId.get(id) : undefined;
        if (from && from.side === side) {
          rows.push(visit(from));
          links.push([from.id, set.id]);
        }
      }
      const row = rows.length > 0 ? rows.reduce((a, b) => a + b, 0) / rows.length : next++;
      rowOf.set(set.id, row);
      return row;
    };
    // From the last round back, so every branch is laid out under the set it leads to; then whatever is left.
    for (const set of [...main].sort((a, b) => b.round - a.round || a.id - b.id)) {
      visit(set);
    }
    return {
      columns: rounds.map((round, index) => ({
        side,
        index,
        number: index + 1,
        fromLast: rounds.length - 1 - index,
        bestOf: Math.max(...main.filter((s) => s.round === round).map((s) => s.bestOf)),
      })),
      sets: main.map((set) => ({ set, column: columnOf.get(set.round) ?? 0, row: rowOf.get(set.id) ?? 0 })),
      rows: main.length > 0 ? Math.max(next, 1) : 0,
    };
  };

  const winners = place("winners");
  const losers = place("losers");
  const last = winners.sets.reduce<PlacedSet | null>((a, b) => (!a || b.column > a.column ? b : a), null);
  const finalRow = last?.row ?? 0;
  let column = winners.columns.length;
  let before = last?.set.id;
  for (const special of ["grand-final", "grand-final-reset"] as const) {
    const set = sets.find((s) => s.side === special);
    if (!set) {
      continue;
    }
    winners.columns.push({
      side: "winners",
      index: column,
      number: column + 1,
      fromLast: 0,
      special,
      bestOf: set.bestOf,
    });
    winners.sets.push({ set, column, row: finalRow });
    winners.rows = Math.max(winners.rows, 1);
    if (before != null) {
      links.push([before, set.id]);
    }
    before = set.id;
    column++;
  }
  const third = sets.find((s) => s.side === "third-place");
  if (third && last) {
    // Under the final, in its column.
    const row = finalRow + 1.5;
    winners.sets.push({ set: third, column: last.column, row });
    winners.rows = Math.max(winners.rows, Math.ceil(row) + 1);
  }
  return { winners, losers, links };
}
