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
/**
 * The chips the player put on Home's line, and the ones they took off it, in Customize (chipOrderKey of each): each
 * differs from the catalog's default (featured on, more off). Reset to default clears both, and the order.
 */
export const LINE_ON_KEY = "HOME_GAMES_ON";
export const LINE_OFF_KEY = "HOME_GAMES_OFF";
/** The chips this computer has shown in Customize (chipOrderKey): a chip not among them is new ("+N more"'s dot). */
export const SEEN_KEY = "HOME_GAMES_SEEN";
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
  /** Chips put on the line, and taken off it, against the catalog's default (chipOrderKey). */
  on: string[];
  off: string[];
  /** Puts a chip on Home's line or takes it off (`featured`: whether it is on by default). */
  setOnLine: (key: string, line: boolean, featured: boolean) => void;
  /** Customize's Reset to default: the catalog's line, in its order. */
  resetLine: () => void;
  /** The chips shown in Customize so far; null: never opened (nothing counts as new until it is first seen). */
  seen: string[] | null;
  setSeen: (keys: string[]) => void;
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
  on: read(LINE_ON_KEY),
  off: read(LINE_OFF_KEY),
  setOnLine: (key, line, featured) => {
    const { on, off } = get();
    const nextOn = on.filter((k) => k !== key).concat(line && !featured ? [key] : []);
    // Kept for a game that is not featured too: a ticked one is on the line unless it was taken off (lineChips).
    const nextOff = off.filter((k) => k !== key).concat(line ? [] : [key]);
    write(LINE_ON_KEY, nextOn);
    write(LINE_OFF_KEY, nextOff);
    set({ on: nextOn, off: nextOff });
  },
  resetLine: () => {
    write(LINE_ON_KEY, []);
    write(LINE_OFF_KEY, []);
    write(ORDER_KEY, []);
    set({ on: [], off: [], order: [] });
  },
  seen: localStorage.getItem(SEEN_KEY) === null ? null : read(SEEN_KEY),
  setSeen: (keys) => {
    write(SEEN_KEY, keys);
    set({ seen: keys });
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
 * The ticked set after Customize's All: every game that can be played now (`ready`) beside the ticked ones, or, when
 * they all are ticked already, the first of them alone (one stays ticked).
 */
export function tickedAfterAll(
  chips: readonly string[],
  ticked: readonly string[],
  ready: readonly string[],
): string[] {
  const now = tickedChips(chips, ticked);
  if (ready.length > 0 && ready.every((k) => now.includes(k))) {
    return chips.filter((k) => ready.includes(k)).slice(0, 1);
  }
  return chips.filter((k) => now.includes(k) || ready.includes(k));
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

/**
 * Home's line (docs/design/every-game.md §1.1): the chips on it (the catalog's featured ones, and the ones the player
 * put on it in Customize) and the ticked ones, less the ones they took off; `rest` are the others, counted in "+N
 * more", ticked or not. Both in the row's order (inSavedOrder first).
 */
export function lineChips<T extends { item: { key: string; pplus?: boolean } }>(
  chips: readonly T[],
  ticked: readonly string[],
  choice: { on: readonly string[]; off: readonly string[] },
  featured: (item: T["item"]) => boolean,
): { line: T[]; rest: T[] } {
  const onLine = (c: T) => {
    const k = chipOrderKey(c.item);
    if (choice.off.includes(k)) {
      return false;
    }
    return ticked.includes(c.item.key) || choice.on.includes(k) || featured(c.item);
  };
  return { line: chips.filter(onLine), rest: chips.filter((c) => !onLine(c)) };
}

/**
 * The whole row's order after some of its chips were moved among themselves (`moved`, in their new order: the line's
 * chips dragged on it, or the checked ones in Customize): each takes the next of the places those chips had.
 */
export function orderAfterMove(all: readonly string[], moved: readonly string[]): string[] {
  const queue = [...moved];
  return all.map((k) => (moved.includes(k) ? (queue.shift() as string) : k));
}
