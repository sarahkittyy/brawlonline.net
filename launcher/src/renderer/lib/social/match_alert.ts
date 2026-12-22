import type { QueueState, SocialRoom, SocialState } from "@social/types";

/** What `matchAlert` compares: the parts of the social state it reads. */
export type AlertState = Pick<SocialState, "status" | "room" | "modsRoom" | "queue">;

/** The searches whose match calls the player back (Direct is started by both players, so neither is waiting). */
const SEARCHES = new Set(["unranked", "ranked", "twos"]);

const playing = (queue: QueueState | null | undefined) => queue?.state === "playing";

/**
 * Whether the player should hear that their wait is over (bug report #950: players waiting in another window missed
 * a match, or a room's player who left before they came back): a search that became a match, or another player in
 * the player's room, 2v2 party or Other Games room. Only between two states of one connection: a launcher that starts
 * or reconnects mid-match or in a full room gets the state all at once, which is no change the player waited for.
 */
export function matchAlert(prev: AlertState, next: AlertState): boolean {
  if (prev.status !== "online" || next.status !== "online") {
    return false;
  }
  const queue = next.queue;
  if (queue?.state === "playing" && SEARCHES.has(queue.mode) && !playing(prev.queue)) {
    // A search seen first, or none: an Unranked match can be found within the second between two reads of mm's
    // status, so the search never shows. Without one, only a set's first game, so that a match missing from one read
    // mid-set doesn't sound again.
    if (prev.queue?.state === "searching" || (queue.game === 1 && queue.wins[0] + queue.wins[1] === 0)) {
      return true;
    }
  }
  if (playing(queue)) {
    return false;
  }
  return roomJoined(prev.room, next.room) || modsRoomJoined(prev, next);
}

/** More players in the same room, while it waits (not someone coming in to watch a game being played). */
function roomJoined(prev: SocialRoom | null, next: SocialRoom | null): boolean {
  return !!prev && !!next && prev.code === next.code && next.status !== "in-game" && next.players > prev.players;
}

function modsRoomJoined(prev: AlertState, next: AlertState): boolean {
  const [a, b] = [prev.modsRoom, next.modsRoom];
  return !!a && !!b && a.code === b.code && b.players > a.players;
}
