/** The Music tab's data (ppo-music, docs/design/music.md). */

export type MusicBuild = { id: string; name: string };

/** A song's place in a list (ppo-music changes.rs Row). Its key: "d:26fc" (the disc's), "f:DK/Fear Factory" (the
 * card's), "c:<id>" (one of the player's). */
export type MusicRow = {
  key: string;
  title: string;
  /** 1-100; a song's chance is its odds in the sum of those that are on. */
  odds: number;
  on: boolean;
  /** The player's song that plays here. */
  song?: string;
  /** The title of the song it replaces. */
  was?: string;
  /** Replaced by the choice for every list. */
  everywhere?: boolean;
  /** Put in the list by the player. */
  added?: boolean;
  /** The playlist it is here for, when nothing else put it here. */
  playlist?: string;
  /** One of the player's that is off: it does not play here. */
  silent?: boolean;
};

/** `playlists`: the ids of those on the list. */
export type MusicList = { rows: MusicRow[]; one: string | null; changed: boolean; playlists: string[] };

/** `keys`: the buttons held on the stage select for the layouts that play `list` ("" for none, "L", "Y+L"). */
export type MusicLayout = { keys: string[]; list: string };

export type MusicStage = { id: number; layouts: MusicLayout[] };

/** One of the player's songs (library.rs Song). */
export type MusicSong = {
  id: string;
  name: string;
  author: string;
  page: string;
  on: boolean;
  seconds: number;
  /** Start and end in seconds; null: it plays once. */
  loop: [number, number] | null;
  /** 0-127. */
  volume: number;
  size: number;
  lastStock?: { name: string } | null;
  /** 0-255, evenly over the song. */
  outline: number[];
  addedAt: number;
};

/** Songs that are put on stages together: the player's by their id, built-in ones by their key (library.rs Playlist).
 * The game shown may have no song of such a key. */
export type MusicPlaylist = { id: string; name: string; songs: string[] };

export type MusicState = {
  builds: MusicBuild[];
  build: string;
  /** The build can play the player's own songs. */
  custom: boolean;
  customOff: boolean;
  stages: MusicStage[];
  lists: Record<string, MusicList>;
  /** The player's song by the key of the one it replaces in every list. */
  everywhere: Record<string, string>;
  songs: MusicSong[];
  playlists: MusicPlaylist[];
  /** How many changes can be taken back. */
  undos: number;
};

export type MusicChange =
  | { op: "odds"; lists: string[]; odds: Record<string, number> }
  | { op: "on"; lists: string[]; key: string; on: boolean }
  | { op: "one"; lists: string[]; key: string | null }
  | { op: "balance"; lists: string[] }
  | { op: "reset"; lists: string[] }
  | { op: "resetAll" }
  | { op: "resetSong"; lists: string[]; key: string }
  | { op: "add"; lists: string[]; key: string }
  | { op: "remove"; lists: string[]; key: string }
  | { op: "replace"; lists: string[]; key: string; song: string }
  | { op: "replaceEverywhere"; key: string; song: string | null }
  | { op: "customOff"; off: boolean }
  | { op: "playlist"; lists: string[]; id: string; on: boolean };

export type MusicPlaylistChange =
  | { op: "create"; name: string; songs: string[] }
  | { op: "rename"; id: string; name: string }
  | { op: "add"; id: string; songs: string[] }
  | { op: "take"; id: string; songs: string[] }
  | { op: "remove"; id: string };

export type MusicSongEdit = { name?: string; on?: boolean; volume?: number; loop?: [number, number] | null };

/** What to hear: a song of a list, one of the player's past its loop's end too, or an Install preview. */
export type MusicPlayRequest = { build: string; key: string } | { whole: string } | { preview: string };

/** A song decoded into the asset cache; `gain`: how loud the game plays it. */
export type MusicHeard = { file: string; seconds: number; loop: [number, number] | null; gain: number };

/** A song to start: calls are numbered, and one older than the last that was done does nothing. */
export type MusicSound = { no: number; url: string; at: number; loop: [number, number] | null; volume: number };

export type MusicAdded = { added: MusicSong[]; refused: string[] };

export type MusicListingItem = {
  id: number;
  name: string;
  author: string;
  page: string;
  preview: string | null;
  likes: number;
  added: number;
};

/** The stage pictures' folder in the asset cache, and which there are ("1", "1_L"). */
export type MusicArt = { folder: string; names: string[] };

export type MusicApi = {
  state(build: string): Promise<MusicState>;
  change(build: string, change: MusicChange): Promise<MusicState>;
  undo(build: string): Promise<MusicState>;
  art(build: string): Promise<MusicArt>;
  importSongs(paths: string[]): Promise<MusicAdded>;
  /** The songs on `build`'s card, by their keys. */
  cardSongs(build: string): Promise<{ key: string; title: string }[]>;
  /** Copies a song of `build`'s card among the player's own; answers that one. */
  takeSong(build: string, key: string): Promise<MusicSong>;
  /** Each song as it comes into the library, before its import is done. */
  onAdded(handle: (id: string) => void): () => void;
  editSong(id: string, edit: MusicSongEdit): Promise<void>;
  /** The song's outline in parts of 5 ms, 0-255 each. */
  outline(id: string): Promise<number[]>;
  setLastStock(id: string, path: string | null): Promise<void>;
  removeSong(id: string): Promise<void>;
  /** Answers the playlist as it then is. */
  changePlaylist(change: MusicPlaylistChange): Promise<MusicPlaylist>;
  play(what: MusicPlayRequest): Promise<MusicHeard>;
  listing(): Promise<MusicListingItem[]>;
  install(id: number): Promise<MusicAdded>;
  /** Starts a song in the launcher's own process; false when the page has to play it. */
  start(sound: MusicSound): Promise<boolean>;
  setVolume(volume: number): Promise<void>;
  stop(no: number): Promise<void>;
};
