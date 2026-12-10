// A mod plays online on its catalog game's newest release (docs/design/mod-releases.md section 8). A release of a mod
// can keep the game keys of the one before (its codes and boot file the same) and still change fighters: mm cannot
// tell the two apart and pairs them, and the match desyncs. So Play, the queue and a switch to the game take a card of
// the newest release only, and the games manager brings the update first.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import type { ModBuild } from "./types";

/** A catalog game's newest release, as the catalog has it now (games.ts `newestRelease`). */
export type CatalogNewest = {
  release: string;
  /** The card roots of its older releases (a player's own copy of one of those cards is an older release too). */
  olderRoots: string[];
};

/**
 * Whether `build`, whose card is a release of mm's game from catalog game `catalogId`, may play it online. Null
 * `newest`: the catalog could not be read, or has not the game, or mm's game is a set release (`catalogRelease` in
 * games.json); whatever is here plays, as before. A download of the catalog game must be its newest release; a
 * player's own copy plays unless its card is one of the older releases'.
 */
export function onNewestRelease(
  build: Pick<ModBuild, "catalogId" | "catalogRelease" | "parts">,
  catalogId: string,
  newest: CatalogNewest | null,
): boolean {
  if (!newest) {
    return true;
  }
  if (build.catalogId) {
    return build.catalogId !== catalogId || build.catalogRelease === newest.release;
  }
  const root = build.parts?.sdCard;
  return !root || !newest.olderRoots.includes(root);
}
