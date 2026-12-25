import type { MusicRow, MusicState } from "@music/types";

import { playing } from "./music_store";
import type { Track } from "./player";
import type { Place } from "./stages";

/** What a row's play button plays: the player's song where one replaces it. */
export const playKey = (r: MusicRow) => (r.song ? `c:${r.song}` : r.key);

/** The song `key` of `build`, looped as the game loops it. */
export const trackOf = (build: string, key: string, title: string, mine: boolean, place?: string): Track => ({
  id: key,
  title,
  mine,
  what: { build, key },
  place,
});

export const rowTrack = (build: string, row: MusicRow, place?: string) =>
  trackOf(build, playKey(row), row.title, Boolean(row.song), place);

/** The songs of `rows`, each once. */
export const tracksOf = (build: string, rows: MusicRow[]): Track[] => [
  ...new Map(rows.map((r) => [playKey(r), rowTrack(build, r)])).values(),
];

export const shuffled = <T>(all: T[], random = Math.random): T[] => {
  const out = [...all];
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
};

/**
 * A song of each of `places`, in any order: one of a stage's layouts, and a song of its list by their chances, as a match
 * there would have. No song comes twice, so a stage whose songs all came already is left out.
 */
export const drawTracks = (state: MusicState, places: Place[], random = Math.random): Track[] => {
  const drawn = new Map<string, Track>();
  for (const place of shuffled(places, random)) {
    const { list } = place.layouts[Math.floor(random() * place.layouts.length)];
    const { rows, one } = state.lists[list];
    const songs = playing(rows, one).filter(({ row }) => !drawn.has(playKey(row)));
    let left = random() * songs.reduce((a, s) => a + s.chance, 0);
    const song = songs.find((s) => (left -= s.chance) < 0) ?? songs.at(-1);
    if (song) {
      drawn.set(playKey(song.row), rowTrack(state.build, song.row, place.name));
    }
  }
  return [...drawn.values()];
};
