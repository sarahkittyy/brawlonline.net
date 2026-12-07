import { ONLINE_GAMES } from "@common/online_games";

import { installGame } from "@/lib/games/use_games";

/**
 * Watching a mod's game plays it on the player's card of the mod (card 1298): without one, the catalog's download
 * of it first, as Play and switching the client to the game do (the sidebar shows it). Resolves false when it could
 * not be had (installGame said why); true for Project+'s games, a mod the player has, or one the catalog hasn't
 * (watching then says to add it in Games).
 */
export async function ensureWatchGame(
  mods: { hasOnlineGame(gameId: string): Promise<boolean> },
  build: string | undefined,
): Promise<boolean> {
  const catalogId = build ? ONLINE_GAMES.find((g) => g.id === build)?.catalogId : undefined;
  if (!build || !catalogId || (await mods.hasOnlineGame(build).catch(() => true))) {
    return true;
  }
  return await installGame(catalogId);
}
