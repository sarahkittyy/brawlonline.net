import { ONLINE_GAMES } from "@common/online_games";

import { installGame } from "@/lib/games/use_games";

import { askWatchDownload } from "./watch_download_dialog";

/**
 * Watching a mod's game plays it on the player's card of the mod (card 1298): without one, the catalog's download
 * of it first, as Play and switching the client to the game do (the sidebar shows it), once the player says yes to
 * "Download {name}?" (bug report #886: a mis-click on a row no longer downloads a whole game). Resolves false when
 * the player said no or it could not be had (installGame said why); true for Project+'s games, a mod the player has,
 * or one the catalog hasn't (watching then says to add it in Games).
 */
export async function ensureWatchGame(
  mods: { hasOnlineGame(gameId: string): Promise<boolean> },
  build: string | undefined,
  ask: (catalogId: string, name: string) => Promise<boolean> = askWatchDownload,
): Promise<boolean> {
  const game = build ? ONLINE_GAMES.find((g) => g.id === build) : undefined;
  if (!build || !game?.catalogId || (await mods.hasOnlineGame(build).catch(() => true))) {
    return true;
  }
  return (await ask(game.catalogId, game.name)) && (await installGame(game.catalogId));
}
