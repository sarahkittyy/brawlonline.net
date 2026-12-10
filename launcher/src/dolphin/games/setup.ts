// Built-in games (games.ts): the catalog, the downloads, and the games manager told what is on this computer.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { readTestMode } from "@common/test_mode";
import { app, shell } from "electron";
import electronLog from "electron-log";
import path from "path";

import { freeDiskBytes } from "../install/disk_space";
import type { DolphinManager } from "../manager";
import type { ModsManager } from "../mods/mods_manager";
import { Games, GAMES_FOLDER, GamesCancelled } from "./games";
import {
  ipc_gamesCancel,
  ipc_gamesGetState,
  ipc_gamesInstall,
  ipc_gamesInstallRelease,
  ipc_gamesOnDisk,
  ipc_gamesOpenFolder,
  ipc_gamesRemove,
  ipc_gamesRemoveRelease,
  ipc_gamesState,
} from "./ipc";

const log = electronLog.scope("dolphin/games");

/** Where the catalog is, beside the launcher's other downloads on the site. */
export const catalogUrlFor = (site: string) => `${site.replace(/\/+$/, "")}/downloads/games/catalog.json`;

// eslint-disable-next-line import/no-default-export
export default function setupGamesIpc({
  dolphinManager,
  mods,
  site,
}: {
  dolphinManager: DolphinManager;
  mods: ModsManager;
  /** The site the launcher's services are on (staging's, in staging). */
  site: string;
}) {
  const test = readTestMode(process.env, app.isPackaged);
  // Another catalog, to try a store before it is published (`PPO_GAMES_CATALOG=http://127.0.0.1:8787/catalog.json`).
  const catalogUrl = (test.active && process.env.PPO_GAMES_CATALOG?.trim()) || catalogUrlFor(site);
  // The game files can move (Settings > Dolphin): one store per folder.
  let store: Games | null = null;
  let root = "";
  const games = (): Games => {
    const now = path.join(dolphinManager.netplayFolder(), GAMES_FOLDER);
    if (!store || root !== now) {
      root = now;
      store = new Games({
        root: () => now,
        catalogUrl,
        freeBytes: async (folder) => freeDiskBytes(folder).catch(() => null),
        // warn: main.log keeps warn and up in packaged builds; installs, updates and failures belong in bug reports.
        log: (message) => log.warn(message),
        onChange: (state) => {
          void ipc_gamesState.main!.trigger(state).catch(log.error);
        },
        onInstalled: (list, removed) => mods.setCatalogGames(list, removed),
        ownCopy: (game) => mods.ownCopyOf({ cardRoot: game.card.root, launcherSha256: game.launcher?.sha256 ?? null }),
      });
    }
    return store;
  };
  // Replays of an older release play on it where it is kept (games.ts `releases`).
  dolphinManager.gameReleases = () => games().releases();
  // A mod plays online on its catalog game's newest release (mods/online_release.ts).
  mods.catalogNewest = (id) => games().newestRelease(id);
  // A game the player adds that is a catalog game file for file becomes that game: looked for whenever the games'
  // files or hashes change (a game added, or checked).
  let ownCopiesKey = "";
  const adoptOwnCopies = () =>
    void games()
      .adoptOwnCopies()
      .catch((err) => log.warn(`the player's own copies of games could not be checked: ${err}`));
  // Games installed before the catalog had their save get it (the games manager starts their saves from it).
  const fetchSaves = () =>
    void games()
      .fetchSaves()
      .catch((err) => log.warn(`the games' saves could not be downloaded: ${err}`));
  mods.onEvent((event) => {
    if (event.type !== "state") {
      return;
    }
    const key = event.state.builds
      .filter((b) => !b.builtIn && b.launcherPath && b.sdPath)
      .map((b) => `${b.id}|${b.parts?.launcher ?? ""}|${b.parts?.sdCard ?? ""}`)
      .join(",");
    if (key !== ownCopiesKey) {
      ownCopiesKey = key;
      if (key) {
        adoptOwnCopies();
      }
    }
  });
  // The games already here are in the list before the page is opened.
  void app.whenReady().then(async () => {
    try {
      await mods.setCatalogGames(await games().installed());
      adoptOwnCopies();
      fetchSaves();
    } catch (err) {
      log.warn(`the downloaded games could not be listed: ${err}`);
    }
  });

  ipc_gamesGetState.main!.handle(async ({ refresh }) => {
    const state = await games().state({ refresh });
    if (refresh) {
      // The page opened: files deleted since are seen (the games manager's list says they are missing).
      void games()
        .installed()
        .then((list) => mods.setCatalogGames(list))
        .catch((err) => log.warn(`the downloaded games could not be listed: ${err}`));
    }
    return state;
  });

  ipc_gamesInstall.main!.handle(async ({ id }) => {
    try {
      // Its files are open in Dolphin while a room or online mod plays it.
      if (mods.runningCatalogId() === id || dolphinManager.runningCatalogId() === id) {
        throw new Error("Close the game first.");
      }
      return { ok: true as const, state: await games().install(id) };
    } catch (err) {
      return {
        ok: false as const,
        cancelled: err instanceof GamesCancelled,
        message: err instanceof Error ? err.message : String(err),
      };
    }
  });

  ipc_gamesInstallRelease.main!.handle(async ({ id, release, reason }) => {
    try {
      return { ok: true as const, state: await games().installRelease(id, release, reason) };
    } catch (err) {
      return {
        ok: false as const,
        cancelled: err instanceof GamesCancelled,
        message: err instanceof Error ? err.message : String(err),
      };
    }
  });

  ipc_gamesCancel.main!.handle(async () => {
    games().cancel();
    return { success: true };
  });

  ipc_gamesRemove.main!.handle(async ({ id }) => {
    if (mods.runningCatalogId() === id || dolphinManager.runningCatalogId() === id) {
      throw new Error("Close the game first.");
    }
    await games().remove(id);
    return { success: true };
  });

  ipc_gamesRemoveRelease.main!.handle(async ({ id, release }) => {
    // (a replay plays on a copy of its card, _preparePlusFamilySdCard: nothing of it is open)
    await games().removeRelease(id, release);
    return { success: true };
  });

  ipc_gamesOnDisk.main!.handle(async () => games().onDisk());

  ipc_gamesOpenFolder.main!.handle(async ({ id }) => {
    if (!/^[a-z0-9][a-z0-9-]*$/.test(id)) {
      throw new Error("Not a game.");
    }
    const error = await shell.openPath(games().folder(id));
    if (error) {
      throw new Error(error);
    }
    return { success: true };
  });

  return { games };
}
