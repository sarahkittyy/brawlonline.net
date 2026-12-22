import type { SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type {
  MusicAdded,
  MusicArt,
  MusicChange,
  MusicHeard,
  MusicListingItem,
  MusicPlayRequest,
  MusicSongEdit,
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

export const ipc_musicSong = makeEndpoint.main("music_song", <{ id: string; edit: MusicSongEdit }>_, <SuccessPayload>_);

export const ipc_musicLastStock = makeEndpoint.main(
  "music_lastStock",
  <{ id: string; path: string | null }>_,
  <SuccessPayload>_,
);

export const ipc_musicRemove = makeEndpoint.main("music_remove", <{ id: string }>_, <SuccessPayload>_);

export const ipc_musicPlay = makeEndpoint.main("music_play", <MusicPlayRequest>_, <MusicHeard>_);

export const ipc_musicListing = makeEndpoint.main(
  "music_listing",
  <Record<string, never>>_,
  <{ items: MusicListingItem[] }>_,
);

export const ipc_musicInstall = makeEndpoint.main("music_install", <{ id: number }>_, <MusicAdded>_);

export const ipc_musicLink = makeEndpoint.main("music_link", <{ url: string }>_, <MusicAdded>_);
