// Play's search on Home > Other Games (docs/design/play-anything.md section 5): rooms for two, joined only by a game
// on the very same release, and two searches waiting alone in their own rooms of it made one. Shared by the main
// process (the room's slots) and the renderer (which room a search joins); no Node modules.

import type { ModRoom, ModRoomBuild } from "./types";

/** What a search matches rooms on: the build hash (disc, launcher, card or none) and the card's root ("" for none). */
export type SearchIdentity = { hash: string; sd: string };

/** Whether a room plays exactly this game: the same build and the same card, so the same release of a mod. A room
 * from a launcher that does not say its parts is never sure to be. */
export function roomIsExact(room: Pick<ModRoomBuild, "hash" | "disc" | "sd">, id: SearchIdentity): boolean {
  return !!room.disc && room.sd !== undefined && room.hash === id.hash && room.sd === id.sd;
}

/**
 * A search's own room is for two (Sarah's board, 2026-12-02: "queue matchmaking rooms should be 2player"): the
 * slots its host closes once the room is open. One seat stays beside the host's, the one a player already has or
 * else the first free one; every other free slot is closed. None for a room this player does not host.
 */
export function searchRoomSlotsToClose(room: Pick<ModRoom, "host" | "you" | "slots">): number[] {
  if (room.you !== room.host) {
    return [];
  }
  const others = room.slots.filter((s) => s.slot !== room.host);
  const free = others
    .filter((s) => s.open && !s.player)
    .map((s) => s.slot)
    .sort((a, b) => a - b);
  return others.some((s) => s.player) ? free : free.slice(1);
}

/** A public room as a search sees it. */
export type SearchRoom = {
  code: string;
  build: Pick<ModRoomBuild, "hash" | "disc" | "sd">;
  players: number;
  open: number;
};

/** A room a search waits in alone: one player, room for one more, and two slots (the ones Play's rooms have). */
export const isLoneSearchRoom = (room: Pick<SearchRoom, "players" | "open">) => room.players === 1 && room.open === 2;

/**
 * The room a search waiting alone in its own room moves to (Sarah's board, 2026-12-02: "2 people alone in a room
 * with an identical mod that specifically both launched through matchmaking should have one join the other"):
 * another search's room of exactly its game where its player waits alone. Of two such rooms the one with the later
 * code moves to the other, so the two never cross. Null when this room stays (it is not alone, its slots are not
 * closed yet, or there is no such room).
 */
export function searchMoveTarget(own: SearchRoom, rooms: readonly SearchRoom[]): SearchRoom | null {
  if (!isLoneSearchRoom(own) || !own.build.disc || own.build.sd === undefined) {
    return null;
  }
  const id: SearchIdentity = { hash: own.build.hash, sd: own.build.sd };
  const targets = rooms
    .filter((r) => r.code !== own.code && r.code < own.code && isLoneSearchRoom(r) && roomIsExact(r.build, id))
    .sort((a, b) => (a.code < b.code ? -1 : a.code > b.code ? 1 : 0));
  return targets[0] ?? null;
}
