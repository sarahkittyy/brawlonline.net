import type { BracketSet, SetAction } from "@accounts/tournament_types";

/**
 * A set as a line score (docs/design/tournaments-ui.md §3.3): a row per side, a column per game, the winner of
 * each game ticked. This is the arithmetic of that table: what is known of a set's games, what a click on a cell
 * does to a draft of them, and which act a changed draft is.
 */

/** The games of a set in order, each by the slot that won it. */
export type Games = (0 | 1)[];

/** The games a side needs to take the set. */
export const neededOf = (bestOf: number) => Math.floor(bestOf / 2) + 1;

/** The games each slot won. */
export function countOf(games: Games): [number, number] {
  const ones = games.filter((g) => g === 1).length;
  return [games.length - ones, ones];
}

/** One side has the games the set takes. */
export function isWhole(games: Games, bestOf: number): boolean {
  return Math.max(...countOf(games)) >= neededOf(bestOf);
}

/**
 * What is known of a set's games. `ordered`: the server knows each game's winner (the table shows them); when it
 * knows the score alone (staff entered one without the order), the games here are slot 0's then slot 1's, a place
 * to start a draft from and nothing to show.
 */
export function knownGames(set: BracketSet): { games: Games; ordered: boolean } {
  const score = set.result ? (set.result.how === "played" ? set.result.score : [0, 0]) : set.live?.score ?? [0, 0];
  const told: Games = (set.games ?? []).map((g) => g.winner);
  // (Games that do not add up to the score are an older count: staff corrected the score since.)
  const count = countOf(told);
  if (told.length > 0 && (set.result?.how === "played" || set.live) && count[0] === score[0] && count[1] === score[1]) {
    return { games: told, ordered: true };
  }
  const games: Games = [...Array<0>(score[0] ?? 0).fill(0), ...Array<1>(score[1] ?? 0).fill(1)];
  return { games, ordered: games.length === 0 };
}

/** The games up to the one that decides the set: nothing is played after it. */
function untilDecided(games: Games, bestOf: number): Games {
  for (let n = 1; n <= games.length; n++) {
    if (isWhole(games.slice(0, n), bestOf)) {
      return games.slice(0, n);
    }
  }
  return games;
}

/** Whether a click on that cell does anything: a game that has a winner, or the next one of a set not decided. */
export function canToggle(games: Games, column: number, bestOf: number): boolean {
  return column < games.length || (column === games.length && column < bestOf && !isWhole(games, bestOf));
}

/**
 * A click on the cell of `column` (a game, from 0) in `slot`'s row. The next game: that side won it. A game that
 * has a winner: the other side's cell gives it to them; the winner's own cell takes the game back when it is the
 * last one (games are entered in order, so only the last can go).
 */
export function toggleCell(games: Games, column: number, slot: 0 | 1, bestOf: number): Games {
  if (!canToggle(games, column, bestOf)) {
    return games;
  }
  if (column === games.length) {
    return [...games, slot];
  }
  if (games[column] === slot) {
    return column === games.length - 1 ? games.slice(0, -1) : games;
  }
  return untilDecided(
    games.map((g, i) => (i === column ? slot : g)),
    bestOf,
  );
}

export const sameGames = (a: Games, b: Games) => a.length === b.length && a.every((g, i) => g === b[i]);

/**
 * The finished sets that were played with this set's players after it: the sets its winner and loser went on
 * to, and theirs. A change to this set's winner takes them back too (the server's `withLater`).
 */
export function playedAfter(sets: BracketSet[], id: number): BracketSet[] {
  const reached = new Set<number>([id]);
  // (A set's sources have smaller ids only in a round's order, not always: go round until nothing is added.)
  for (let grew = true; grew; ) {
    grew = false;
    for (const set of sets) {
      if (reached.has(set.id)) {
        continue;
      }
      const fed = set.from.some(
        (from) =>
          ("winnerOf" in from && reached.has(from.winnerOf)) || ("loserOf" in from && reached.has(from.loserOf)),
      );
      if (fed) {
        reached.add(set.id);
        grew = true;
      }
    }
  }
  return sets.filter((set) => set.id !== id && reached.has(set.id) && set.result != null);
}

/** What saving a draft does. `final`: it ends the set; `resets`: it takes the sets played after it back. */
export type Outcome = { action: SetAction; final: boolean; score: [number, number]; resets: boolean };

/**
 * The staff's act for a draft of a set's games (tournaments.md §16), or null when the draft is what the set has.
 * A set being played: its games in order (`score` with `games`), which is its result once a side has the games
 * it takes (the order stays known). A set that has ended: the same winner corrects its games; another winner, or fewer games than a
 * whole set (it is opened again), takes the sets played after it back (`later`: how many there are).
 */
export function staffOutcome(set: BracketSet, draft: Games, later: number): Outcome | null {
  if (sameGames(draft, knownGames(set).games)) {
    return null;
  }
  const score = countOf(draft);
  const whole = isWhole(draft, set.bestOf);
  const winner: 0 | 1 = score[0] > score[1] ? 0 : 1;
  if (set.status === "done") {
    if (whole && set.result?.winner === winner) {
      return { action: { do: "report", winner, score, games: draft }, final: false, score, resets: false };
    }
    const withLater = later > 0 ? { withLater: true } : {};
    return whole
      ? { action: { do: "report", winner, score, games: draft, ...withLater }, final: true, score, resets: later > 0 }
      : { action: { do: "score", score, games: draft, ...withLater }, final: false, score, resets: later > 0 };
  }
  return { action: { do: "score", score, games: draft }, final: whole, score, resets: false };
}

/** The other side won a finished set after all: its score the other way round. */
export function changedWinner(set: BracketSet, later: number): Outcome | null {
  const result = set.result;
  if (!result || result.how !== "played") {
    return null;
  }
  const winner: 0 | 1 = result.winner === 0 ? 1 : 0;
  const score: [number, number] = [result.score[1], result.score[0]];
  const withLater = later > 0 ? { withLater: true } : {};
  return { action: { do: "report", winner, score, ...withLater }, final: true, score, resets: later > 0 };
}
