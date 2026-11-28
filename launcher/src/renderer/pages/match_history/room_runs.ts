import type { MatchHistoryItem } from "@/services/backend/types";

/**
 * A Match history row: one match, or a room's games played back to back by the same players (bug report #387, Sarah's
 * board: "games where the players are the same for many runs in a row, like, no one joins in or leaves or anything").
 * A run shows as one row like a set: each player's wins added up, the first game's time, every game's replays.
 */
export type MatchHistoryRow = MatchHistoryItem & {
  /** The games of the row, newest first (one for a match that is not a room run). */
  matchIds: string[];
};

/** A longer pause between two of a room's games starts a new row, so a room kept open for days doesn't join them. */
export const ROOM_RUN_GAP_MS = 30 * 60 * 1000;

/**
 * What two of a room's games in a row must share to be one row: the room, how it played, its ruleset and the players
 * (on the same teams). Null for the other modes, which the server already lists by set.
 */
const runKey = (item: MatchHistoryItem): string | null => {
  if (item.mode !== "room" || !item.room) {
    return null;
  }
  const seats = item.players
    .map((p) => `${p.uid}:${p.team ?? ""}`)
    .sort()
    .join(",");
  const ruleset = item.room.ruleset ? `${item.room.ruleset.code}@${item.room.ruleset.version}` : "";
  return [item.room.code, item.room.mode, ruleset, seats].join("|");
};

/** A game somebody won (a draw, or one whose reports don't agree yet, gives nobody a win). */
const decided = (item: MatchHistoryItem) => item.players.some((p) => p.wins > 0);

/**
 * The rows of `items` (newest first, as the server lists them): a room's games in a row with the same players become
 * one, the rest stay as they are. A run's free-for-all or team battle gets `games` (the games somebody won), so its
 * score reads like a 2v2 match's: my wins, then the won games I didn't win.
 */
export function condenseRoomRuns(items: readonly MatchHistoryItem[]): MatchHistoryRow[] {
  const rows: MatchHistoryRow[] = [];
  let lastKey: string | null = null;
  for (const item of items) {
    const key = runKey(item);
    const last = rows[rows.length - 1];
    if (
      key != null &&
      key === lastKey &&
      last &&
      Date.parse(last.createdAt) - Date.parse(item.createdAt) <= ROOM_RUN_GAP_MS
    ) {
      rows[rows.length - 1] = {
        ...last,
        // The run's time is its first game's, as a set's is.
        createdAt: item.createdAt,
        matchIds: [...last.matchIds, item.matchId],
        players: last.players.map((p) => ({
          ...p,
          wins: p.wins + (item.players.find((q) => q.uid === p.uid)?.wins ?? 0),
          // One game's place says nothing about the run.
          place: null,
        })),
        games: (last.games ?? (decided(last) ? 1 : 0)) + (decided(item) ? 1 : 0),
      };
    } else {
      rows.push({ ...item, matchIds: [item.matchId] });
    }
    lastKey = key;
  }
  return rows;
}
