import type { MusicArt, MusicChange, MusicRow, MusicSong, MusicState } from "@music/types";
import { create } from "zustand";

/** The Music tab's state: the build shown, and what the launcher says of its music after each change. */
type Store = {
  build: string;
  state: MusicState | null;
  art: MusicArt | null;
  /** Something changed since the launcher started: it plays from the next game start. */
  pending: boolean;
  error: string | null;
};

const BUILD_KEY = "music-build";
export const PPLUS = "pplus";

export const useMusic = create<Store>(() => ({
  build: localStorage.getItem(BUILD_KEY) ?? PPLUS,
  state: null,
  art: null,
  pending: false,
  error: null,
}));

const text = (e: unknown) => (e instanceof Error ? e.message : String(e));

export const setMusicError = (error: unknown) => useMusic.setState({ error: error === null ? null : text(error) });

/** Reads the build's music, again when it is the one shown. */
export const loadMusic = async (build = useMusic.getState().build): Promise<void> => {
  const { build: was } = useMusic.getState();
  if (was !== build) {
    useMusic.setState({ build, state: null, art: null });
  }
  localStorage.setItem(BUILD_KEY, build);
  try {
    const state = await window.launcher.music.state(build);
    if (useMusic.getState().build !== build) {
      return;
    }
    useMusic.setState({ state });
    if (!useMusic.getState().art) {
      const art = await window.launcher.music.art(build).catch(() => null);
      if (useMusic.getState().build === build) {
        useMusic.setState({ art });
      }
    }
  } catch (e) {
    // (The build kept from last time is not installed any more.)
    if (build !== PPLUS) {
      return loadMusic(PPLUS);
    }
    setMusicError(e);
  }
};

export const changeMusic = async (change: MusicChange) => {
  const { build } = useMusic.getState();
  try {
    const state = await window.launcher.music.change(build, change);
    useMusic.setState((s) => (s.build === build ? { state, pending: true, error: null } : s));
    return true;
  } catch (e) {
    setMusicError(e);
    return false;
  }
};

export const undoMusic = () => {
  const { build } = useMusic.getState();
  void window.launcher.music
    .undo(build)
    .then((state) => useMusic.setState({ state, pending: true, error: null }))
    .catch(setMusicError);
};

/** Does something to the player's songs, then reads all of it again. */
export const withSongs = async <T>(run: () => Promise<T>): Promise<T | null> => {
  try {
    const got = await run();
    useMusic.setState({ pending: true, error: null });
    await loadMusic();
    return got;
  } catch (e) {
    setMusicError(e);
    return null;
  }
};

/** Imports songs from disk; answers those added (or there already). */
export const importSongs = async (paths: string[]): Promise<MusicSong[]> => {
  const got = await withSongs(() => window.launcher.music.importSongs(paths));
  if (got && got.refused.length > 0) {
    setMusicError(got.refused.join("\n"));
  }
  return got?.added ?? [];
};

export const plays = (r: MusicRow) => r.on && !r.silent;

/** The songs that play, the likeliest first, each with its chance (0-1); one alone when the list has One track. */
export const playing = (rows: MusicRow[], one: string | null): { row: MusicRow; chance: number }[] => {
  const alone = one ? rows.find((r) => r.key === one) : undefined;
  if (alone) {
    return [{ row: alone, chance: 1 }];
  }
  const on = rows.filter(plays);
  const sum = on.reduce((a, r) => a + r.odds, 0);
  return [...on].sort((a, b) => b.odds - a.odds).map((row) => ({ row, chance: row.odds / sum }));
};

const STEP = 8;

/**
 * The odds that make `rows` (sorted, the likeliest first) be in the order `keys`, where `moved` was dragged: it gets
 * odds between its new neighbours', and where those have the same, the ones above move up as far as needed. Answers
 * only what changes.
 */
export const oddsForOrder = (rows: MusicRow[], keys: string[], moved: string): Record<string, number> => {
  const was = new Map(rows.map((r) => [r.key, r.odds]));
  const odds = keys.map((k) => was.get(k) ?? 40);
  const at = keys.indexOf(moved);
  const below = at + 1 < keys.length ? odds[at + 1] : null;
  const above = at > 0 ? odds[at - 1] : null;
  if (below === null) {
    odds[at] = above === null ? odds[at] : Math.max(1, Math.round(above * 0.6));
  } else if (above === null) {
    odds[at] = Math.max(below + STEP, Math.round(below * 1.5));
  } else {
    odds[at] = above - below >= 2 ? Math.round((above + below) / 2) : below + STEP;
  }
  // (At the bottom of a list of 1s, the others go up.)
  for (let i = at - 1; i >= 0; i--) {
    if (odds[i] <= odds[i + 1]) {
      odds[i] = odds[i + 1] + STEP;
    }
  }
  const most = Math.max(...odds);
  const scaled = most > 100 ? odds.map((o) => Math.max(1, Math.round((o * 100) / most))) : odds;
  return Object.fromEntries(keys.map((k, i) => [k, scaled[i]] as const).filter(([k, o]) => was.get(k) !== o));
};

export const clock = (seconds: number) => {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};
