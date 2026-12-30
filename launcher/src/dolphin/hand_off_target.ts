/**
 * What the room hand-off (room_handoff.ts) takes instead of a room or connect code to have the game
 * create a room, or go to the Unranked, Ranked or 2v2 character select (Home's Play unranked / Play
 * ranked / Play 2v2), and the room codes' check. Its own file without Node imports, so the renderer can use it.
 */
export const CREATE_ROOM = "create";
/**
 * Who can join a room Create room makes (docs/design/rooms.md §1.5, §1.6): everyone, the friends of its players (by its
 * code too), only who a launcher invite brings, or anyone with its code. In the order of the game's own button.
 */
export const ROOM_VISIBILITIES = ["public", "friends", "invite", "private"] as const;
export type RoomVisibility = (typeof ROOM_VISIBILITIES)[number];
export const QUEUE_UNRANKED = "unranked";
export const QUEUE_RANKED = "ranked";
/** The 2v2 queue (docs/design/2v2.md): the game opens its 2V2 character select (the player's party). */
export const QUEUE_TWOS = "twos";

/**
 * A launcher search of several games found the opponent (docs/design/every-game.md §6): that mode's character select,
 * as `QUEUE_UNRANKED` / `QUEUE_RANKED`, but its search waits on the character select, not in the waiting room
 * (training), since mm holds the pair for it; Ranked's starts by itself once a character is picked.
 */
export const QUEUE_UNRANKED_PAIRED = "unranked-paired";
export const QUEUE_RANKED_PAIRED = "ranked-paired";

export type QueueTarget =
  | typeof QUEUE_UNRANKED
  | typeof QUEUE_RANKED
  | typeof QUEUE_TWOS
  | typeof QUEUE_UNRANKED_PAIRED
  | typeof QUEUE_RANKED_PAIRED;

export function isQueueTarget(code: string): code is QueueTarget {
  return (
    code === QUEUE_UNRANKED ||
    code === QUEUE_RANKED ||
    code === QUEUE_TWOS ||
    code === QUEUE_UNRANKED_PAIRED ||
    code === QUEUE_RANKED_PAIRED
  );
}

/** The queue a queue target opens (`join-room.json`'s `queue`) and whether a launcher search paired it already. */
export function queueOf(code: QueueTarget): { queue: "unranked" | "ranked" | "twos"; paired: boolean } {
  switch (code) {
    case QUEUE_UNRANKED_PAIRED:
      return { queue: QUEUE_UNRANKED, paired: true };
    case QUEUE_RANKED_PAIRED:
      return { queue: QUEUE_RANKED, paired: true };
    default:
      return { queue: code, paired: false };
  }
}

/** Room codes: 4 letters without vowels (and without Y). */
export function isRoomCode(code: string): boolean {
  return /^[BCDFGHJKLMNPQRSTVWXZ]{4}$/.test(code);
}

/**
 * A typed room code with an O or a 0 read as the Q it is (bug report #643: SKQN typed as SKON gave
 * "Room not found" on every try): codes have no vowels and no digits, so neither can be in one.
 * Anything that does not become a room code that way comes back as it was.
 */
export function correctRoomCode(code: string): string {
  const fixed = code.replace(/[O0]/g, "Q");
  return fixed !== code && isRoomCode(fixed) ? fixed : code;
}
