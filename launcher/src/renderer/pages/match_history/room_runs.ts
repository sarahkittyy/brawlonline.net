import type { PlayedSet } from "@accounts/tournament_types";

import type { MatchHistoryItem } from "@/services/backend/types";

/**
 * A Match history row: one match, a room's best-of set, or a room's single games played back to back by the same
 * players, nobody joining or leaving (bug report #387; a room's best-of set stays its own row). Either shows as one row
 * like a set: each player's wins added up, the first game's time, every game's replays.
 */
export type MatchHistoryRow = MatchHistoryItem & {
  /** The games of the row, newest first (one for a match that is not a room run). */
  matchIds: string[];
};

/** A longer pause between two of a room's games starts a new row, so a room kept open for days doesn't join them. */
export const ROOM_RUN_GAP_MS = 30 * 60 * 1000;

/** Which tournament's set it is: its games are one row whatever came between them (a hold, a result taken back). */
export const playedSetKey = (set: PlayedSet): string => `${set.code}/${set.event}/${set.set}`;

/** The bracket's result of a set, when one of its winners is among these players (a substitute can have won it). */
export const resultAmong = (
  set: PlayedSet | null | undefined,
  uids: readonly (string | null | undefined)[],
): PlayedSet["result"] => (set?.result?.winners.some((w) => uids.includes(w)) ? set.result : undefined);

/**
 * What two of a room's games in a row must share to be one row: a set's games their set; single games the room, how
 * it played, its ruleset and the players, on whatever teams (a room with random teams deals new ones for every game).
 * Null for the other modes, which the server already lists by set.
 */
const runKey = (item: MatchHistoryItem): string | null => {
  if (item.mode !== "room" || !item.room) {
    return null;
  }
  if (item.room.tournament) {
    return `tournament|${playedSetKey(item.room.tournament)}`;
  }
  if (item.room.set) {
    return `set|${item.room.set.id}`;
  }
  const seats = item.players
    .map((p) => p.uid)
    .sort()
    .join(",");
  const ruleset = item.room.ruleset ? `${item.room.ruleset.code}@${item.room.ruleset.version}` : "";
  return ["games", item.room.code, item.room.mode, ruleset, seats].join("|");
};

/** Whether the players are on the same teams in both games. */
const sameTeams = (a: MatchHistoryItem, b: MatchHistoryItem) =>
  a.players.every((p) => (p.team ?? null) === (b.players.find((q) => q.uid === p.uid)?.team ?? null));

/** A game somebody won (a draw, or one whose reports don't agree yet, gives nobody a win). */
const decided = (item: MatchHistoryItem) => item.players.some((p) => p.wins > 0);

/** A tournament set's row: its score is the bracket's once it has one, else the games here; both sides' wins. */
function tournamentRow(row: MatchHistoryRow): MatchHistoryRow {
  const result = resultAmong(
    row.room?.tournament,
    row.players.map((p) => p.uid),
  );
  const winners = row.players.filter((p) => result?.winners.includes(p.uid));
  const won = (p: MatchHistoryItem["players"][number]) =>
    winners.some((w) => w.uid === p.uid || (w.team != null && w.team === p.team));
  const players = result ? row.players.map((p) => ({ ...p, wins: result.score[won(p) ? 0 : 1] })) : row.players;
  const sides = new Map<string | number, number>();
  for (const p of players) {
    sides.set(p.team ?? p.uid, Math.max(sides.get(p.team ?? p.uid) ?? 0, p.wins));
  }
  return { ...row, players, games: [...sides.values()].reduce((sum, wins) => sum + wins, 0) };
}

/**
 * The rows of `items` (newest first, as the server lists them): a room set's games become one row, a tournament set's
 * too (one with other games between its own as well), and so do a room's
 * single games in a row with the same players (never with a set's); the rest stay as they are. A run's free-for-all
 * or team battle gets `games` (the games somebody won), so its score reads like a 2v2 match's: my wins, then the won
 * games I didn't win. A run whose teams changed has no teams: each player has the wins of the teams they were on.
 */
export function condenseRoomRuns(items: readonly MatchHistoryItem[]): MatchHistoryRow[] {
  const rows: MatchHistoryRow[] = [];
  let lastKey: string | null = null;
  for (const item of items) {
    const key = runKey(item);
    const played = item.room?.tournament != null;
    const at = played ? rows.findIndex((r) => runKey(r) === key) : key === lastKey ? rows.length - 1 : -1;
    const last = rows[at];
    if (
      key != null &&
      last &&
      (played || item.room?.set != null || Date.parse(last.createdAt) - Date.parse(item.createdAt) <= ROOM_RUN_GAP_MS)
    ) {
      const teams = sameTeams(last, item);
      rows[at] = {
        ...last,
        // The run's time is its first game's, as a set's is.
        createdAt: item.createdAt,
        matchIds: [...last.matchIds, item.matchId],
        players: last.players.map((p) => ({
          ...p,
          wins: p.wins + (item.players.find((q) => q.uid === p.uid)?.wins ?? 0),
          // One game's place says nothing about the run.
          place: null,
          ...(teams ? {} : { team: null }),
        })),
        games: (last.games ?? (decided(last) ? 1 : 0)) + (decided(item) ? 1 : 0),
      };
    } else {
      rows.push({ ...item, matchIds: [item.matchId] });
    }
    lastKey = key;
  }
  return rows.map((row) => (row.room?.tournament ? tournamentRow(row) : row));
}
