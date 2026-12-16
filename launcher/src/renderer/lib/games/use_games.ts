// The built-in games' state from main (dolphin/games): what the catalog offers, what is on this computer, and the
// download running. Other Games and Home's tiles read it; a download goes on in main while the page is closed.
import type { GamesState, KeptReleaseReason } from "@dolphin/games/types";
import log from "electron-log";
import { create } from "zustand";

import createNotificationClient from "@/services/notification/notification.service";

type Store = { state: GamesState | null };

export const useGames = create<Store>(() => ({ state: null }));

let subscribed = false;

/** Listens to main's state (once) and reads it. */
export function watchGames() {
  if (subscribed || !window.launcher?.games) {
    return;
  }
  subscribed = true;
  window.launcher.games.onState((state) => useGames.setState({ state }));
  void refreshGames(false);
}

/**
 * Reads the state again; `refresh` reads the catalog again too. The same state as shown keeps its object, so Home's
 * every-5-minutes read of an unchanged catalog draws nothing again.
 */
export async function refreshGames(refresh = true): Promise<void> {
  try {
    const state = await window.launcher.games.getState(refresh);
    if (JSON.stringify(state) !== JSON.stringify(useGames.getState().state)) {
      useGames.setState({ state });
    }
  } catch (err) {
    log.warn(err);
  }
}

/**
 * Downloads or updates a game; resolves with whether it is whole now. A failure shows in the state's `error` and
 * as a toast (the download may have been started from a room or Home, away from the game's panel). Main has
 * already tried every download the catalog gives the game: one that fails goes on to the next by itself.
 */
export async function installGame(id: string): Promise<boolean> {
  try {
    useGames.setState({ state: await window.launcher.games.install(id) });
    return true;
  } catch (err) {
    if (!(err as { cancelled?: boolean }).cancelled) {
      log.warn(err);
      const name = useGames.getState().state?.games.find((e) => e.game.id === id)?.game.name;
      const message = err instanceof Error ? err.message : String(err);
      createNotificationClient().showError(name ? `${name}: ${message}` : message);
    }
    await refreshGames(false);
    return false;
  }
}

/**
 * Downloads an older release of a catalog game beside it, for a replay played on it (the newest is `installGame`).
 * Resolves to whether it is here; a failure is shown as `installGame`'s are.
 */
export async function installGameRelease(
  id: string,
  release: string,
  reason: KeptReleaseReason = "replay",
): Promise<boolean> {
  try {
    useGames.setState({ state: await window.launcher.games.installRelease(id, release, reason) });
    return true;
  } catch (err) {
    if (!(err as { cancelled?: boolean }).cancelled) {
      log.warn(err);
      const name = useGames.getState().state?.games.find((e) => e.game.id === id)?.game.name;
      const message = err instanceof Error ? err.message : String(err);
      createNotificationClient().showError(name ? `${name} ${release}: ${message}` : message);
    }
    await refreshGames(false);
    return false;
  }
}

export const cancelGameDownload = () => void window.launcher.games.cancel().catch(log.warn);

export async function removeGame(id: string): Promise<void> {
  await window.launcher.games.remove(id);
  await refreshGames(false);
}

/** Deletes an older release of a catalog game kept for replays. */
export async function removeGameRelease(id: string, release: string): Promise<void> {
  await window.launcher.games.removeRelease(id, release);
  await refreshGames(false);
}

export const openGameFolder = (id: string) => window.launcher.games.openFolder(id);
