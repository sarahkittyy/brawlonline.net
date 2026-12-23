/**
 * A replay's highlights and L+R+Z clips, as the stats page lists them (the replays crate's highlights/highlight_service.rs finds
 * and caches them). Frames are the replay's (session frames, as playback seeks): `startFrame` to
 * `endFrame` is what plays.
 */
export type HighlightPlayer = {
  port: number; // 1-4
  displayName: string;
  connectCode: string;
  characterId: number;
  costume: number;
  teamId: number | null;
};

export type ReplayHighlight = {
  kind: "highlight";
  /** The attacker (the player with most of the string's damage) and the victim, as ports. */
  attackerPort: number;
  victimPort: number;
  firstHitFrame: number;
  startFrame: number;
  endFrame: number;
  kill: boolean;
  /**
   * The players who were their other form for most of the string (a Zelda who was Sheik, a Sheik who
   * was Zelda), with that form's characterId, so the row shows who did it (bug report #323); none
   * for everyone else. Results cached before detector version 7 have none.
   */
  forms?: { port: number; characterId: number }[];
  /** Private (DESIGN.md): only used to sort. */
  score: number;
};

export type ReplayClip = {
  kind: "clip";
  /** Who held L+R+Z. */
  port: number;
  /** When the hold was complete. */
  frame: number;
  startFrame: number;
  endFrame: number;
};

/** A player's stock count from `frame` on (the game's first frame, then each change). */
export type StockChange = { frame: number; port: number; stocks: number };

export type ReplayHighlights = {
  detectorVersion: number;
  players: HighlightPlayer[];
  isTeams: boolean;
  /** The stage id (its game's: @common/game_stages), as the replay's INFO; null when it doesn't say. */
  stageId?: number | null;
  /**
   * The build it was played on (INFO's `gameBuild`, "<folder>:<hash>"): the game whose stage it names. Null for none
   * (Project+'s); results cached before it was kept get it from the replay's header as they are read.
   */
  gameBuild?: string | null;
  /** Everyone's stocks through the game (a row shows them at its start: stocksAt). */
  stocks?: StockChange[];
  /**
   * This machine's player (the replay's recorder), whose highlights are "mine" in Replays >
   * Highlights; null when the replay doesn't say. (Results cached before it was kept get it from
   * the replay's header as they are read: highlight_service.rs.)
   */
  recorderPort?: number | null;
  /** Sorted by score, best first. */
  highlights: ReplayHighlight[];
  /** In game order. */
  clips: ReplayClip[];
  /** Why nothing could be found (an older replay without fighter memory, a damaged file). */
  error?: string;
};

/**
 * A manual clip (docs/design/highlights.md §9): frames of a replay or a spectated game the player
 * chose on the playback Dolphin's seek bar (Clip, then "Save as highlight"). Kept in the settings
 * (`manualClips`) with what its rows show of the game, as the replay's highlights aren't always
 * found (a spectated game has no fighter memory).
 */
export type ManualClip = {
  /** The replay (a spectated game: its copy in <Root Replay Folder>/Spectated). */
  path: string;
  startFrame: number;
  endFrame: number;
  /** When it was saved, and when the game was played (ISO). */
  savedAt: string;
  date: string;
  players: HighlightPlayer[];
  isTeams: boolean;
  recorderPort: number | null;
  /** The replay's stage (clips saved before 2026-11-08 have none). */
  stageId?: number | null;
  /** The replay's build (ReplayHighlights `gameBuild`; clips saved before 2026-12-07 have none: Project+'s). */
  gameBuild?: string | null;
  /** Clipped while spectating. */
  spectated?: boolean;
  /** A spectated game's: the stream's file it was clipped from (a cache cleared at every start), as Dolphin named it. */
  source?: string;
};

/** A manual clip as a row of the lists. */
export type ReplayManualClip = {
  kind: "manual";
  startFrame: number;
  endFrame: number;
  savedAt: string;
};

/** An L+R+Z clip is of the last this many seconds before the hold (the replays crate's highlights/lrz_clips.rs). */
export const CLIP_BEFORE_SECONDS = 20;

/** What the stats page asks for. */
export type HighlightsRequest = {
  filePath: string;
};

/** A row the playback Dolphin plays: the replay from `startFrame` to `endFrame`. */
export type HighlightPlayItem = {
  path: string;
  startFrame: number;
  endFrame: number;
};

/**
 * What the playback Dolphin shows of the launcher's list (highlight_playlist.ts, ReplayPlayback.h):
 * the list's highlights of the replay playing, as stars on the seek bar with their place in the list
 * (1-based), and "position/total  << < > >>" (whether there is a replay before or after this one).
 */
export type HighlightListView = {
  marks: { startFrame: number; endFrame: number; position: number }[];
  /** `clips` false: a list of replays (the Replays tab's), << >> only. */
  nav: { position: number; total: number; hasPrevReplay: boolean; hasNextReplay: boolean; clips?: boolean };
};

/** A replay's highlights in the Replays > Highlights tab: which replay, when it was played (ISO). */
export type GameHighlights = {
  path: string;
  date: string;
  highlights: ReplayHighlights;
};

/**
 * What the Highlights tab's filter asks of a string of hits (the replays crate's highlights/strings.rs); a limit left
 * out is none, and nothing at all is the detector's own list.
 */
export type HighlightCriteria = {
  kill?: true;
  minMoves?: number;
  minDamage?: number;
  /** The victim's damage before the first hit. */
  maxStartPercent?: number;
  /** The most moves landed within one second. */
  minMovesInSecond?: number;
  minInputsPerSecond?: number;
  minDifferentMoves?: number;
  /** The attacker's attacks that hit nothing. */
  maxMissed?: number;
};

export type HighlightStringSearch = {
  criteria: HighlightCriteria;
  whose: "all" | "mine" | "opponents";
  /** Which are answered first, when there are more than an answer has. */
  order: "newest" | "best";
};

export type HighlightStringsFound = {
  games: GameHighlights[];
  /** More fit than were answered. */
  capped: boolean;
};

/** How many of the replays the filter's strings have been found in. */
export type HighlightStringsProgress = { done: number; total: number };

/** The Highlights tab's fill: a replay done (`game` when it has any), and how many of all. */
export type AllHighlightsEvent = {
  game?: GameHighlights;
  done: number;
  total: number;
};
