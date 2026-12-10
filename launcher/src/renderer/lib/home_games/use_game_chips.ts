import { create } from "zustand";

/**
 * The player's game chips (docs/design/every-game.md §1): the games they starred (the library's stars, shared with
 * Home > Games' sidebar) and which of them are ticked, the filter Home's searches and rooms follow. Kept on this
 * computer (localStorage), as the library's stars always were.
 */
export const STARRED_KEY = "OTHER_GAMES_STARRED";
export const TICKED_KEY = "HOME_GAMES_TICKED";
/** The order the player dragged Home's chips into (chipOrderKey of each). */
export const ORDER_KEY = "HOME_GAMES_ORDER";
/** The game Play's Launch starts, and the one Create room makes a room in (picked in their menus). */
export const LAUNCH_GAME_KEY = "HOME_LAUNCH_GAME";
export const ROOM_GAME_KEY = "HOME_ROOM_GAME";

function read(key: string): string[] {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(key) ?? "[]");
    return Array.isArray(parsed) ? parsed.filter((k): k is string => typeof k === "string") : [];
  } catch {
    return [];
  }
}

function readOne(key: string): string | null {
  try {
    const value = localStorage.getItem(key);
    return value && value.length > 0 ? value : null;
  } catch {
    return null;
  }
}

function writeOne(key: string, value: string | null) {
  try {
    if (value === null) {
      localStorage.removeItem(key);
    } else {
      localStorage.setItem(key, value);
    }
  } catch {
    // (as write)
  }
}

function write(key: string, value: string[]) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // (a full or blocked storage: the chips still work until the launcher closes)
  }
}

type GameChipsStore = {
  /** Starred game keys (`GameItem.key`), in the order they were starred. */
  starred: string[];
  /** The ticked chips' keys. Empty: none chosen yet (the first chip counts as ticked). */
  ticked: string[];
  setStarred: (keys: string[]) => void;
  toggleStar: (key: string) => void;
  /** The ticked chips (the chip row works out the next set: tickedAfter). */
  setTicked: (keys: string[]) => void;
  /** Ticks this chip alone (a chip's double click, or the library's Play). */
  tickOnly: (key: string) => void;
  /** The chips' order on Home's row, as the player dragged them (chipOrderKey); empty: never dragged. */
  order: string[];
  setOrder: (keys: string[]) => void;
  /** The game Launch starts (`GameItem.key`); null: Project+. Picked in Launch's menu, kept until another is. */
  launchGame: string | null;
  setLaunchGame: (key: string) => void;
  /**
   * The game Create room makes a room in, picked in its menu of every chip; null (or no chip): the ticked plugin game
   * the client plays, else the first ticked. A change of the ticks clears it, so the room follows them again.
   */
  roomGame: string | null;
  setRoomGame: (key: string) => void;
};

export const useGameChips = create<GameChipsStore>((set, get) => ({
  starred: read(STARRED_KEY),
  ticked: read(TICKED_KEY),
  setStarred: (keys) => {
    write(STARRED_KEY, keys);
    set({ starred: keys });
  },
  toggleStar: (key) => {
    const { starred, ticked } = get();
    const on = starred.includes(key);
    const next = on ? starred.filter((k) => k !== key) : [...starred, key];
    write(STARRED_KEY, next);
    // An unstarred game is no chip, so no longer ticked either.
    const nextTicked = on ? ticked.filter((k) => k !== key) : ticked;
    write(TICKED_KEY, nextTicked);
    set({ starred: next, ticked: nextTicked });
  },
  setTicked: (keys) => {
    write(TICKED_KEY, keys);
    writeOne(ROOM_GAME_KEY, null);
    set({ ticked: keys, roomGame: null });
  },
  tickOnly: (key) => {
    write(TICKED_KEY, [key]);
    writeOne(ROOM_GAME_KEY, null);
    set({ ticked: [key], roomGame: null });
  },
  order: read(ORDER_KEY),
  setOrder: (keys) => {
    write(ORDER_KEY, keys);
    set({ order: keys });
  },
  launchGame: readOne(LAUNCH_GAME_KEY),
  setLaunchGame: (key) => {
    writeOne(LAUNCH_GAME_KEY, key);
    set({ launchGame: key });
  },
  roomGame: readOne(ROOM_GAME_KEY),
  setRoomGame: (key) => {
    writeOne(ROOM_GAME_KEY, key);
    set({ roomGame: key });
  },
}));

/**
 * The chips that are ticked: the ticked ones still on the row (a game unstarred or gone is not), else the first
 * chip (nothing chosen yet, or every ticked one gone).
 */
export function tickedChips(chips: readonly string[], ticked: readonly string[]): string[] {
  const on = chips.filter((k) => ticked.includes(k));
  return on.length > 0 ? on : chips.slice(0, 1);
}

/** The ticked set after a click on a chip: ticked or unticked, never none (the last one stays). */
export function tickedAfter(chips: readonly string[], ticked: readonly string[], key: string): string[] {
  const now = tickedChips(chips, ticked);
  if (now.includes(key)) {
    return now.length === 1 ? now : now.filter((k) => k !== key);
  }
  return chips.filter((k) => now.includes(k) || k === key);
}

/**
 * A chip's key in the saved order: Project+'s is "pplus" whichever item stands for it (PPLUS_CHIP before its files
 * are here, the library's own after), so its place stays when it downloads.
 */
export function chipOrderKey(item: { key: string; pplus?: boolean }): string {
  return item.pplus ? "pplus" : item.key;
}

/**
 * Home's chip row in the order the player dragged it into: the chips the saved order has, in its order, then any it
 * does not (a game new to the row), in the row's own order. Ticking a chip does not move it.
 */
export function inSavedOrder<T extends { item: { key: string; pplus?: boolean } }>(
  chips: readonly T[],
  order: readonly string[],
): T[] {
  const at = (c: T) => order.indexOf(chipOrderKey(c.item));
  const known = chips.filter((c) => at(c) >= 0).sort((a, b) => at(a) - at(b));
  return [...known, ...chips.filter((c) => at(c) < 0)];
}
