import type { SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type {
  MusicAdded,
  MusicArt,
  MusicChange,
  MusicHeard,
  MusicListingItem,
  MusicPlaylist,
  MusicPlaylistChange,
  MusicPlayRequest,
  MusicSong,
  MusicSongEdit,
  MusicSound,
  MusicState,
} from "./types";

// ppo-music setup.rs

export const ipc_musicState = makeEndpoint.main("music_state", <{ build: string }>_, <MusicState>_);

export const ipc_musicChange = makeEndpoint.main(
  "music_change",
  <{ build: string; change: MusicChange }>_,
  <MusicState>_,
);

export const ipc_musicUndo = makeEndpoint.main("music_undo", <{ build: string }>_, <MusicState>_);

export const ipc_musicArt = makeEndpoint.main("music_art", <{ build: string }>_, <MusicArt>_);

export const ipc_musicImport = makeEndpoint.main("music_import", <{ paths: string[] }>_, <MusicAdded>_);

export const ipc_musicSongs = makeEndpoint.main(
  "music_songs",
  <{ build: string }>_,
  <{ songs: { key: string; title: string }[] }>_,
);

export const ipc_musicTake = makeEndpoint.main("music_take", <{ build: string; key: string }>_, <MusicSong>_);

/** A song came into the library: one of an import that may have more to come. */
export const ipc_musicAddedEvent = makeEndpoint.renderer("music_added", <{ id: string }>_);

export const ipc_musicSong = makeEndpoint.main("music_song", <{ id: string; edit: MusicSongEdit }>_, <SuccessPayload>_);

export const ipc_musicOutline = makeEndpoint.main("music_outline", <{ id: string }>_, <{ outline: number[] }>_);

export const ipc_musicLastStock = makeEndpoint.main(
  "music_lastStock",
  <{ id: string; path: string | null }>_,
  <SuccessPayload>_,
);

export const ipc_musicRemove = makeEndpoint.main("music_remove", <{ id: string }>_, <SuccessPayload>_);

export const ipc_musicPlaylist = makeEndpoint.main(
  "music_playlist",
  <{ change: MusicPlaylistChange }>_,
  <MusicPlaylist>_,
);

export const ipc_musicPlay = makeEndpoint.main("music_play", <MusicPlayRequest>_, <MusicHeard>_);

export const ipc_musicListing = makeEndpoint.main(
  "music_listing",
  <Record<string, never>>_,
  <{ items: MusicListingItem[] }>_,
);

export const ipc_musicInstall = makeEndpoint.main("music_install", <{ id: number }>_, <MusicAdded>_);

// The song that plays, in the launcher's own process (src-tauri/app/src/song_player.rs). `played` false: the page plays
// it.

export const ipc_musicStart = makeEndpoint.main("music_start", <MusicSound>_, <{ played: boolean }>_);

export const ipc_musicVolume = makeEndpoint.main("music_volume", <{ volume: number }>_, <SuccessPayload>_);

export const ipc_musicStop = makeEndpoint.main("music_stop", <{ no: number }>_, <SuccessPayload>_);
