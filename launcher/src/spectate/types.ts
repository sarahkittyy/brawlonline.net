import type { Rank } from "@accounts/types";
import { PPLUS_ONLINE_GAME } from "@common/online_games";

/**
 * Spectating (docs/design/spectating.md §3.3, §6; docs/spectate-protocol.md §3): the live games
 * (`GET /v1/live`), and watching one in the playback Dolphin.
 */

export type LiveMode = "ranked" | "unranked" | "direct" | "room" | "twos";

export type LivePlayer = {
  uid: string;
  displayName: string;
  connectCode: string;
  /** gmCharacterKind, as replays store it. */
  characterId: number;
  costume: number;
  teamId: number | null;
  /** Games won in the set so far. */
  wins: number;
  /** Their Ranked rating, once placed (none while placing): only the list's Elo sort uses it, nothing shows it. */
  rating?: number;
  /** Their Ranked rank (the emblem beside their name in Spectate's list); null while placing or never ranked. Absent
   * from an older server. */
  rank?: Rank | null;
  /** Their flag (ISO 3166-1 alpha-2, lower case) when their profile shows one; absent otherwise and from an older
   * server (bug report #407: "spectate tab should show where players are from"). */
  country?: string;
};

export type LiveGameEntry = {
  /** The stream: a Direct, Unranked or Ranked set, or a room's games with the same players. */
  id: string;
  mode: LiveMode;
  room: string | null;
  isTeams: boolean;
  /** The set's start (UTC, ISO 8601): the list's order, newest first. */
  startedAt: string;
  spectators?: number;
  /** The build of the game it is played on, mm's id (`cobalt-1.34`); absent for Project+ (docs/design/every-game.md):
   * the spectator plays it on that build's card. */
  build?: string;
  /** The tournament's set it is; absent otherwise and from an older server. */
  tournament?: { code: string; name: string; event: number; eventName: string; set: number };
  game: {
    /** The game number the players see. */
    number: number;
    /** Its place in the stream (1-based): watching from it starts with this game. */
    place?: number;
    startedAt: string;
    stageId: number;
    /** `between`: waiting for the set's next game. */
    state: "playing" | "between" | "over";
  };
  players: LivePlayer[];
};

export type LiveList = { games: LiveGameEntry[] };

/** A live game's game: mm's id, PPLUS_ONLINE_GAME for Project+ (a stream with no build). */
export const liveGameOf = (game: LiveGameEntry): string => game.build || PPLUS_ONLINE_GAME;

export type SpectateStatus =
  /** Nothing watched. */
  | "idle"
  /** Opening the watch stream (or getting the game's first frames). */
  | "connecting"
  | "watching"
  /** The watch stream dropped; reconnecting from the newest chunk. */
  | "reconnecting"
  /** The stream is over (playback may still be going: everything is on disk). */
  | "over"
  | "error";

export type SpectateState = {
  status: SpectateStatus;
  /** The stream watched (or last watched). */
  stream: string | null;
  /** Its /v1/live entry, from the watch stream's welcome. */
  entry: LiveGameEntry | null;
  spectators: number;
  /** An error, or why the stream ended. */
  message?: string;
  /** Auto play (docs/design/spectating.md §6.2): at a stream's end, watch the newest live game. */
  autoPlay: boolean;
  /** Auto play found no other live game: waiting for one to start. */
  waitingForGame: boolean;
};

export type WatchResult = { ok: true } | { ok: false; message: string };

/** Multiview (docs/design/multiview.md): a window of up to four spectated games, filled by dragging Spectate's rows. */
export type MultiviewState = {
  /** Its window is open (a row can be dragged onto it). */
  open: boolean;
};

export type SpectateApi = {
  list(uid: string): Promise<LiveList>;
  /** Watches `stream` in the playback Dolphin (switching what it plays, if it is open). */
  watch(uid: string, stream: string): Promise<WatchResult>;
  stop(): Promise<void>;
  getState(): Promise<SpectateState>;
  setAutoPlay(on: boolean): Promise<void>;
  /** The games Spectate's games filter picked (liveGameOf's ids) and the modes its mode filter did, none for every
   * one: Auto play picks only a game of theirs. */
  setAutoPlayGames(games: readonly string[], modes: readonly LiveMode[]): Promise<void>;
  onStateChange(handle: (state: SpectateState) => void): () => void;
  /** Opens Multiview's window (or brings it forward). */
  openMultiview(): Promise<void>;
  /** A row's drag toward Multiview starts: false when its window isn't open. */
  multiviewDragStart(uid: string, stream: string, mouse: boolean): Promise<boolean>;
  /**
   * The drag is over; with `drop`, its game goes to the cell under the pointer (its index, null for none). `lost`: the
   * page lost the pointer before its release; a mouse drag then drops as its button is let go, where the app can tell.
   */
  multiviewDragEnd(drop: boolean, lost: boolean): Promise<number | null>;
  getMultiviewState(): Promise<MultiviewState>;
  onMultiviewStateChange(handle: (state: MultiviewState) => void): () => void;
};
