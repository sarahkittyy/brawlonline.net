import type { SearchFound } from "./types";

/**
 * A `search-found` event of a launcher search (docs/design/every-game.md §6), from the social stream or from
 * `GET /v1/me/search` (which tells it again when the stream was down), or null when it is not one.
 */
export function parseSearchFound(ev: any): SearchFound | null {
  const o = ev?.opponent;
  if (
    (ev?.mode === "unranked" || ev?.mode === "ranked") &&
    typeof ev.game === "string" &&
    ev.game !== "" &&
    o &&
    typeof o.uid === "string" &&
    typeof o.displayName === "string" &&
    typeof o.connectCode === "string"
  ) {
    return {
      type: "search-found",
      ...(typeof ev.pair === "number" ? { pair: ev.pair } : {}),
      mode: ev.mode,
      game: ev.game,
      opponent: { uid: o.uid, displayName: o.displayName, connectCode: o.connectCode },
    };
  }
  return null;
}
