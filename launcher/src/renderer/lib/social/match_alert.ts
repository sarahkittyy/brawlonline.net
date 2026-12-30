import type { QueueState, SocialRoom, SocialState } from "@social/types";

import type { SoundRole } from "./sounds";

/** What `matchAlert` compares: the parts of the social state it reads. */
export type AlertState = Pick<SocialState, "status" | "room" | "modsRoom" | "queue">;

/** The searches whose match calls the player back (Direct is started by both players, so neither is waiting). */
const SEARCHES = new Set(["unranked", "ranked", "twos"]);

const playing = (queue: QueueState | null | undefined) => queue?.state === "playing";

/**
 * The sound that tells the player their wait is over, or null (bug report #950: players waiting in another window
 * missed a match, or a room's player who left before they came back): `match-found` for a search that became a match,
 * `room-joined` for another player in the player's room, 2v2 party or Other Games room. Only between two states of one
 * connection: a launcher that starts or reconnects mid-match or in a full room gets the state all at once, which is no
 * change the player waited for. Played only to a player who isn't at the game (awayFromGame).
 */
export function matchAlert(
  prev: AlertState,
  next: AlertState,
): Extract<SoundRole, "match-found" | "room-joined"> | null {
  if (prev.status !== "online" || next.status !== "online") {
    return null;
  }
  const queue = next.queue;
  if (queue?.state === "playing" && SEARCHES.has(queue.mode) && !playing(prev.queue)) {
    // A search seen first, or none: an Unranked match can be found within the second between two reads of mm's
    // status, so the search never shows. Without one, only a set's first game, so that a match missing from one read
    // mid-set doesn't sound again.
    if (prev.queue?.state === "searching" || (queue.game === 1 && queue.wins[0] + queue.wins[1] === 0)) {
      return "match-found";
    }
  }
  if (playing(queue)) {
    return null;
  }
  return roomJoined(prev.room, next.room) || modsRoomJoined(prev, next) ? "room-joined" : null;
}

/** How often a found match's connect is looked at, in ms. */
const CONNECT_POLL = 250;

/**
 * Waits until the game is connected to the opponent the server found (true: the sound is due), or the match is off
 * (false, `matched` says so): bug report #1175, the siren with no match after it. About one found match in fifteen
 * never starts because the two games can't reach each other; the game then searches on. A game that doesn't say it
 * searches (none open, one still starting, a 2v2 search) isn't waited for.
 */
export async function matchConnected(searching: () => Promise<boolean>, matched: () => boolean): Promise<boolean> {
  while (matched() && (await searching())) {
    await new Promise((resolve) => setTimeout(resolve, CONNECT_POLL));
  }
  return matched();
}

/**
 * Whether the player is looking at something other than the game: the launcher, or whatever is in front of a game that
 * says its window isn't (`netplayFocused`; false with no game open). A game that doesn't say (null: one still
 * starting, or from before it could) counts as looked at, unless the launcher itself has the focus.
 */
export async function awayFromGame(
  netplayFocused: () => Promise<boolean | null>,
  launcherFocused: boolean,
): Promise<boolean> {
  return launcherFocused || (await netplayFocused()) === false;
}

/** More players in the same room, while it waits (not someone coming in to watch a game being played). */
function roomJoined(prev: SocialRoom | null, next: SocialRoom | null): boolean {
  return !!prev && !!next && prev.code === next.code && next.status !== "in-game" && next.players > prev.players;
}

function modsRoomJoined(prev: AlertState, next: AlertState): boolean {
  const [a, b] = [prev.modsRoom, next.modsRoom];
  return !!a && !!b && a.code === b.code && b.players > a.players;
}
