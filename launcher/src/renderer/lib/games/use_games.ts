// The built-in games' state from main (dolphin/games): what the catalog offers, what is on this computer, and the
// download running. Other Games and Home's tiles read it; a download goes on in main while the page is closed.
import type { GamesState } from "@dolphin/games/types";
import log from "electron-log";
import { create } from "zustand";

type Store = { state: GamesState | null };

export const useGames = create<Store>(() => ({ state: null }));

let subscribed = false;

/** Listens to main's state (once) and reads it. */
export function watchGames() {
  if (subscribed || !window.electron?.games) {
    return;
  }
  subscribed = true;
  window.electron.games.onState((state) => useGames.setState({ state }));
  void refreshGames(false);
}

/** Reads the state again; `refresh` reads the catalog again too. */
export async function refreshGames(refresh = true): Promise<void> {
  try {
    useGames.setState({ state: await window.electron.games.getState(refresh) });
  } catch (err) {
    log.warn(err);
  }
}

/** Downloads or updates a game; resolves with whether it is whole now. A failure shows in the state's `error`. */
export async function installGame(id: string): Promise<boolean> {
  try {
    useGames.setState({ state: await window.electron.games.install(id) });
    return true;
  } catch (err) {
    if (!(err as { cancelled?: boolean }).cancelled) {
      log.warn(err);
    }
    await refreshGames(false);
    return false;
  }
}

export const cancelGameDownload = () => void window.electron.games.cancel().catch(log.warn);

export async function removeGame(id: string): Promise<void> {
  await window.electron.games.remove(id);
  await refreshGames(false);
}

export const openGameFolder = (id: string) => window.electron.games.openFolder(id);
