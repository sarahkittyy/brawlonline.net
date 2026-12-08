import type { PublicRoom } from "@/services/backend/types";

/**
 * Home's public rooms in the order they are listed, every game's mixed: the rooms one can join first, full rooms below
 * all the others (2026-12-07); and within each, the rooms of a game this computer does not have (a download first)
 * below the ones it does (board card, 2026-12-08). So: open rooms of the player's games, waiting then in game; open
 * rooms of the other games, waiting then in game; full rooms of the player's games; full rooms of the others. Each
 * kind keeps the server's order.
 *
 * `here`: the room's game plays from this computer with no download first (game_items.ts playableHere).
 */
export function orderRooms<T extends Pick<PublicRoom, "joinable" | "status">>(
  rooms: readonly T[],
  here: (room: T) => boolean,
): T[] {
  const rank = (r: T) => (!r.joinable ? 4 : r.status === "in-game" ? 1 : 0) + (here(r) ? 0 : 2);
  return rooms
    .map((room, at) => ({ room, at, rank: rank(room) }))
    .sort((x, y) => x.rank - y.rank || x.at - y.at)
    .map((x) => x.room);
}
