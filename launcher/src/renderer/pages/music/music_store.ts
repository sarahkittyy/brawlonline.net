import { withoutIpcPrefix } from "@common/disk_space";
import type {
  MusicArt,
  MusicChange,
  MusicPlaylist,
  MusicPlaylistChange,
  MusicRow,
  MusicSong,
  MusicState,
} from "@music/types";
import { create } from "zustand";

import { mayRemove } from "../skins/profiles/profiles_store";
import { useSkinsView } from "../skins/skins_store";
import { MusicMessages as Messages } from "./music_page.messages";
import { placesOf } from "./stages";

export type MusicView = "stages" | "songs" | "playlists" | "install";

/**
 * The Music tab's state: the build shown, and what the launcher says of its music after each change. The build and what
 * was open are kept while the launcher runs, as the page's other tabs are.
 */
type Store = {
  view: MusicView;
  /** The stage or the playlist that is open, and the song over it. */
  stage: string | null;
  playlist: string | null;
  song: string | null;
  search: string;
  build: string;
  state: MusicState | null;
  art: MusicArt | null;
  /** Something changed since the launcher started: it plays from the next game start. */
  pending: boolean;
  error: string | null;
};

const PPLUS = "pplus";

export const useMusic = create<Store>(() => ({
  view: "stages",
  stage: null,
  playlist: null,
  song: null,
  search: "",
  build: PPLUS,
  state: null,
  art: null,
  pending: false,
  error: null,
}));

/** A failed call's message as the page shows it. */
const errorText = (e: unknown) => withoutIpcPrefix(e instanceof Error ? e.message : String(e));

export const setMusicError = (error: unknown) => useMusic.setState({ error: error === null ? null : errorText(error) });

/** The changes answered so far: what was read before one is older than its answer. */
let changed = 0;

/** Reads the build's music, again when it is the one shown. */
export const loadMusic = async (build = useMusic.getState().build): Promise<void> => {
  const { build: was } = useMusic.getState();
  if (was !== build) {
    useMusic.setState({ build, state: null, art: null });
  }
  try {
    const at = changed;
    const state = await window.launcher.music.state(build);
    if (useMusic.getState().build !== build) {
      return;
    }
    if (at !== changed) {
      await loadMusic(build);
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
    setMusicError(e);
  }
};

let reading = false;
let another = false;

/** A song came in while an import has more to come: it is shown (one read at a time, however many come). */
export const songAdded = async () => {
  another = true;
  if (reading) {
    return;
  }
  reading = true;
  while (another) {
    another = false;
    await loadMusic();
  }
  reading = false;
};

export const changeMusic = async (change: MusicChange) => {
  const { build } = useMusic.getState();
  try {
    const state = await window.launcher.music.change(build, change);
    changed++;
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
    .then((state) => {
      changed++;
      useMusic.setState({ state, pending: true, error: null });
    })
    .catch(setMusicError);
};

/** Does something to the player's songs, then reads all of it again. */
export const withSongs = async <T>(run: () => Promise<T>): Promise<T | null> => {
  try {
    const got = await run();
    changed++;
    useMusic.setState({ pending: true, error: null });
    await loadMusic();
    return got;
  } catch (e) {
    setMusicError(e);
    return null;
  }
};

/** Removes a song of the player's, once they said so if another profile plays it too; `first` is run before. */
export const removeSong = async (id: string, first?: () => void) => {
  if (await mayRemove("songs", [id])) {
    first?.();
    await withSongs(() => window.launcher.music.removeSong(id));
  }
};

export const openPlaylist = (id: string) =>
  useMusic.setState({ view: "playlists", playlist: id, stage: null, song: null, search: "" });

/** Whether some list of the game shown has the playlist. */
const listed = (id: string) =>
  Object.values(useMusic.getState().state?.lists ?? {}).some((l) => l.playlists.includes(id));

/** Changes the playlists, then reads all of it again; answers the one it was. */
export const changePlaylist = async (change: MusicPlaylistChange): Promise<MusicPlaylist | null> => {
  try {
    // (One that no stage plays changes nothing in the game.)
    const played = change.op !== "create" && change.op !== "rename" && listed(change.id);
    const playlist = await window.launcher.music.changePlaylist(change);
    useMusic.setState((s) => ({ pending: s.pending || played, error: null }));
    await loadMusic();
    return playlist;
  } catch (e) {
    setMusicError(e);
    return null;
  }
};

/** The first "Playlist 1", "Playlist 2".. that no playlist is called. */
export const newPlaylistName = (playlists: MusicPlaylist[]): string => {
  const names = new Set(playlists.map((p) => p.name));
  let n = playlists.length + 1;
  while (names.has(Messages.playlistNo(n))) {
    n++;
  }
  return Messages.playlistNo(n);
};

/** `name`, or the first "`name` 2", "`name` 3".. when a playlist is called that. */
export const freePlaylistName = (playlists: MusicPlaylist[], name: string): string => {
  const names = new Set(playlists.map((p) => p.name));
  let free = name;
  for (let n = 2; names.has(free); n++) {
    free = `${name} ${n}`;
  }
  return free;
};

/** Imports songs from disk; answers those added (or there already). */
export const importSongs = async (paths: string[]): Promise<MusicSong[]> => {
  const got = await withSongs(() => window.launcher.music.importSongs(paths));
  if (got && got.refused.length > 0) {
    setMusicError(got.refused.join("\n"));
  }
  return got?.added ?? [];
};

/** Copies a song of another game among the player's own; answers that one. */
export const takeSong = (build: string, key: string): Promise<MusicSong | null> =>
  withSongs(() => window.launcher.music.takeSong(build, key));

/**
 * Songs the page brought in, in the library by now: on the stage or in the playlist that is open (`here`: on the Music
 * tab), else shown among the player's.
 */
export const songsCame = async (songs: MusicSong[], here: boolean) => {
  await loadMusic(useSkinsView.getState().build);
  if (useMusic.getState().state?.custom === false) {
    // (A game that can't play them.)
    useSkinsView.getState().show({ build: PPLUS });
    await loadMusic(PPLUS);
  }
  const { state, view, stage, playlist, song } = useMusic.getState();
  if (here && !song && view === "playlists" && state?.playlists.some((p) => p.id === playlist)) {
    await changePlaylist({ op: "add", id: playlist!, songs: songs.map((s) => s.id) });
    return;
  }
  const place =
    here && state && !song
      ? placesOf(state, Messages.menu(), Messages.waitingRoom()).find((p) => p.id === stage)
      : undefined;
  useMusic.setState({ pending: true, error: null });
  if (!place) {
    useMusic.setState({
      view: "songs",
      stage: null,
      playlist: null,
      song: songs.length === 1 ? songs[0].id : null,
      search: "",
    });
    return;
  }
  for (const s of songs) {
    await changeMusic({ op: "add", lists: place.layouts.map((l) => l.list), key: `c:${s.id}` });
  }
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

/** The key of a playlist's song: the player's are in it by their id, built-in ones by their key. */
export const keyInPlaylist = (song: string) => (song.includes(":") ? song : `c:${song}`);

/** The song of a row as a playlist has it: the player's that plays there, else the build's own. */
export const songInPlaylist = (row: MusicRow): string =>
  // (The second of a song that is in a list twice is the same song.)
  row.song ?? row.key.replace(/#\d+$/, "");

/** Every song of the build itself: its title by its key. */
export const builtInSongs = (lists: MusicState["lists"]): Map<string, string> => {
  const all = new Map<string, string>();
  for (const { rows } of Object.values(lists)) {
    for (const r of rows) {
      // (A song that is in a list twice has a second key there, which no other list knows.)
      if (!r.key.startsWith("c:") && !r.key.includes("#")) {
        all.set(r.key, r.was ?? r.title);
      }
    }
  }
  return all;
};

export const clock = (seconds: number) => {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};
