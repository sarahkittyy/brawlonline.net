import type { OnlineGame } from "@common/online_games";
import { onlineGame, PPLUS_ONLINE_GAME, rankedGameParam } from "@common/online_games";
import { useCallback } from "react";
import { create } from "zustand";

/**
 * The game the whole client is switched to (Settings `onlineGame`, the logo's menu;
 * docs/design/pplus-mods.md §8), as a store of its own that [`OnlineGameSync`] keeps equal to the
 * setting (the settings store reads the app as it loads, which a page's tests have not).
 */
export const useOnlineGameStore = create<{ id: string; tables?: number }>(() => ({ id: PPLUS_ONLINE_GAME }));

/** A new games table is in place (games_table.ts): what `useOnlineGame` gives is read again. */
export function gamesTableChanged() {
  useOnlineGameStore.setState((s) => ({ tables: (s.tables ?? 0) + 1 }));
}

/**
 * `game` (Project+ for an unknown id), `ranked` the `game` the Ranked endpoints take (none for
 * Project+), and `setGame` to switch (saved in Settings).
 */
export function useOnlineGame(): {
  game: OnlineGame;
  ranked: string | undefined;
  setGame: (id: string) => Promise<void>;
} {
  const id = useOnlineGameStore((s) => s.id);
  // (a new games table: the same id may be another game now)
  useOnlineGameStore((s) => s.tables);
  const setGame = useCallback(async (next: string) => {
    useOnlineGameStore.setState({ id: next });
    await window.launcher.settings.updateSettings([{ key: "onlineGame", value: next }]);
  }, []);
  return { game: onlineGame(id), ranked: rankedGameParam(id), setGame };
}
