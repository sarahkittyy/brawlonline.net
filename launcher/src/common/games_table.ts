import builtIn from "../../../server/config/games.json";

/**
 * mm's games table, which online_games, game_stages, game_special and game_characters read: the copy the launcher was
 * built with, until the app gives the one the server plays (`GET /v1/games`, the Rust side's
 * `ppo_accounts::games_table`, `setGamesTable`). So a new release of a mod (its entry, its keys, `tables` naming the
 * release whose launcher tables it keeps) needs no launcher release (docs/design/mod-releases.md section 11).
 */
export type GamesTableEntry = {
  id: string;
  /** The release whose launcher tables it uses (stages, fighters, Special words), by id; none: its own. */
  tables?: string;
};

export type GamesTable = { games: GamesTableEntry[] };

/** Project+'s id (online_games.ts PPLUS_ONLINE_GAME; not imported, which reads this file). */
const PPLUS = "pplus";

let table: GamesTable = builtIn as GamesTable;
const listeners = new Set<() => void>();

/** The entries of the table in place, as the reader types them. */
export function catalogGames<T extends GamesTableEntry>(): T[] {
  return table.games as T[];
}

/**
 * Whether a value is a games table the launcher can play from (the app checks the server's the same way: entries with
 * an id, Project+ first, every `tables` another mod's id that has tables of its own).
 */
export function isGamesTable(value: unknown): value is GamesTable {
  const games = (value as GamesTable | null)?.games;
  if (!Array.isArray(games) || games.length === 0 || games.some((g) => typeof g?.id !== "string")) {
    return false;
  }
  if (games[0].id !== PPLUS) {
    return false;
  }
  return games.every((g) => {
    if (g.tables == null) {
      return true;
    }
    const to = games.find((o) => o.id === g.tables);
    return g.tables !== g.id && g.tables !== PPLUS && to !== undefined && to.tables == null;
  });
}

/** Puts this table in place, when it is one the launcher can play from and not the one in place: true if it changed. */
export function setGamesTable(next: unknown): boolean {
  if (!isGamesTable(next) || JSON.stringify(next) === JSON.stringify(table)) {
    return false;
  }
  table = next;
  listeners.forEach((listener) => listener());
  return true;
}

/** Calls `listener` after each new table; returns its removal. */
export function onGamesTableChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The id whose launcher tables a game uses: its entry's `tables`, else its own. */
export function tablesOf(id: string): string {
  return table.games.find((g) => g.id === id)?.tables ?? id;
}
