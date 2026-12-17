import { setGamesTable } from "@common/games_table";
import log from "electron-log";

import { gamesTableChanged } from "@/lib/hooks/use_online_game";

/**
 * Puts the app's games table in place of the built-in one (the app waits a few seconds for the server's at its start,
 * then gives the one it has), and each new one the app puts in place later. Without an answer the built-in one stays.
 *
 * Through the bridge's API (`window.launcher.common`, main/api.ts) like every call to the app: the page must not import
 * an endpoint (utils/ipc), which brings a second copy of the bridge's host.ts into the page, and that copy's start
 * throws ("Cannot redefine property: ppoIpc") before the page shows anything.
 */
export async function loadGamesTable(): Promise<void> {
  try {
    if (setGamesTable(await window.launcher.common.getGamesTable())) {
      log.info("The server's games table is in place");
    }
  } catch (err) {
    log.warn(`No games table from the app: ${err}`);
  }
  window.launcher.common.onGamesTableChange((table) => {
    if (setGamesTable(table)) {
      log.info("A new games table is in place");
      gamesTableChanged();
    }
  });
}
