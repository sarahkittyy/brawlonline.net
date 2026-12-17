import { setGamesTable } from "@common/games_table";
import { ipc_gamesTableChanged, ipc_gamesTableGet } from "@common/games_table_ipc";
import log from "electron-log";

import { gamesTableChanged } from "@/lib/hooks/use_online_game";

/**
 * Puts the app's games table in place of the built-in one (the app waits a few seconds for the server's at its start,
 * then gives the one it has), and each new one the app puts in place later. Without an answer the built-in one stays.
 */
export async function loadGamesTable(): Promise<void> {
  try {
    const { result } = await ipc_gamesTableGet.renderer!.trigger({});
    if (setGamesTable(result)) {
      log.info("The server's games table is in place");
    }
  } catch (err) {
    log.warn(`No games table from the app: ${err}`);
  }
  ipc_gamesTableChanged.renderer!.handle(async (table) => {
    if (setGamesTable(table)) {
      log.info("A new games table is in place");
      gamesTableChanged();
    }
  });
}
