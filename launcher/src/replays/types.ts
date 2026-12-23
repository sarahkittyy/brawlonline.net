import type { ReplayFilter } from "@database/filters/types";
import type { StadiumStatsType, StatsType } from "@slippi/slippi-js";

import type {
  AllHighlightsEvent,
  GameHighlights,
  HighlightStringSearch,
  HighlightStringsFound,
  HighlightStringsProgress,
  ReplayHighlights,
} from "./highlights/types";

/** The stats call's error for a file that is not ours (.brep has stats: the replays crate's stats/brawl_stats.rs). */
export const STATS_NOT_AVAILABLE = "Stats are not available for this replay format yet.";

/**
 * How a match's game ended, from its replay (the ENDG): with a winner (a Ranked quit's too), a
 * draw, a quit or runback, a desync, or neither (a disconnect, a crash, a file still recording).
 * Outside Ranked a quit and a desync do not count, and a draw adds no win: the match history
 * says so beside a score that has fewer wins than games.
 */
export type GameEnding = "won" | "draw" | "quit" | "desync" | "unfinished";

/** A replay of a match's game on this computer (findReplaysForMatches). */
export type MatchReplay = { path: string; ending: GameEnding };

export type PlayerInfo = {
  playerIndex: number;
  port: number;
  type: number | undefined;
  characterId: number | undefined;
  characterColor: number | undefined;
  teamId: number | undefined;
  isWinner: boolean;
  connectCode: string | undefined;
  displayName: string | undefined;
  tag: string | undefined;
  startStocks: number | undefined;
  /** Ours: the player's account; absent when the replay has none. */
  userId?: string;
};

export type FileResult = {
  id: string; // Database-generated file._id
  fileName: string;
  fullPath: string;
  game: GameInfo;
};

export type GameInfo = {
  players: PlayerInfo[];
  isTeams: boolean;
  stageId: number | undefined;
  startTime: string | undefined;
  platform: string | undefined;
  consoleNickname: string | undefined;
  mode: number | undefined;
  lastFrame: number | undefined;
  timerType: number | undefined;
  startingTimerSeconds: number | undefined;
  /** Ours: the Project+ release the replay was recorded on (common/pplus_releases.ts); undefined when unknown. */
  pplusRelease?: string;
  /** Ours: the build it was played on ("<folder>:<hash>", common/game_stages.ts gameOfBuild); undefined from
   * recordings before builds were recorded (Project+'s). */
  gameBuild?: string;
  /** Ours: the online match the game was part of (the server's match history id) and its number in it; absent when
   * the replay has none. */
  sessionId?: string;
  gameNumber?: number;
};

export type FolderResult = {
  name: string;
  fullPath: string;
  subdirectories: FolderResult[];
};

/** A player of the replays on this computer (the player search's suggestions): their most games' name and character. */
export type ReplayPlayer = {
  connectCode: string;
  displayName: string;
  characterId: number | null;
  costume: number | null;
  games: number;
};

export type Progress = {
  current: number;
  total: number;
};

/** How many replays the index has of a build and Project+ release (game.game_build, game.pplus_release). */
export type ReplayVersionCount = { gameBuild: string | null; pplusRelease: string | null; count: number };

export interface ReplayProvider {
  loadFile(filePath: string): Promise<FileResult>;
  calculateGameStats(fullPath: string): Promise<StatsType | undefined>;
  calculateStadiumStats(fullPath: string): Promise<StadiumStatsType | undefined>;
  deleteReplays(fileIds: string[]): Promise<void>;
  /** Every indexed replay counted by the build and the Project+ release it was played on. */
  versionCounts(): Promise<ReplayVersionCount[]>;
  searchReplays(
    folder: string | undefined,
    limit?: number,
    continuation?: string,
    orderBy?: {
      field: "lastFrame" | "startTime";
      direction?: "asc" | "desc";
    },
    filters?: ReplayFilter[],
    onProgress?: (progress: Progress) => void,
  ): Promise<{
    files: FileResult[];
    continuation: string | undefined;
    totalCount?: number;
  }>;
  getAllFilePaths(
    folder: string | undefined,
    orderBy?: {
      field: "lastFrame" | "startTime";
      direction?: "asc" | "desc";
    },
    filters?: ReplayFilter[],
  ): Promise<string[]>;
  findReplaysForMatches(matchIds: string[], folders: string[]): Promise<Record<string, MatchReplay[]>>;
  searchPlayers(query: string, limit: number): Promise<ReplayPlayer[]>;
}

export type SearchGamesOptions = {
  folderPath?: string; // If undefined, searches all files in database
  limit?: number;
  continuation?: string;
  orderBy?: {
    field: "startTime" | "lastFrame";
    direction?: "asc" | "desc";
  };
  filters?: ReplayFilter[];
};

export type SearchGamesResult = {
  files: FileResult[];
  continuation: string | undefined;
  totalCount?: number;
  /** First page: the builds the folder's games were played on, each once, whatever the filters (null: Project+'s). */
  gameBuilds?: (string | null)[];
};

export interface ReplayService {
  initializeFolderTree(folders: readonly string[]): Promise<readonly FolderResult[]>;
  selectTreeFolder(folderPath: string): Promise<readonly FolderResult[]>;
  searchGames(options: SearchGamesOptions): Promise<SearchGamesResult>;
  /** The players of the replays whose code, name or tag has `query`, the most games first (up to `limit`). */
  searchPlayers(query: string, limit?: number): Promise<ReplayPlayer[]>;
  getAllFilePaths(options: SearchGamesOptions): Promise<string[]>;
  calculateGameStats(filePath: string): Promise<{ file: FileResult; stats: StatsType | undefined }>;
  calculateStadiumStats(filePath: string): Promise<{ file: FileResult; stadiumStats: StadiumStatsType | undefined }>;
  deleteReplays(fileIds: string[]): Promise<void>;
  /** The indexed replays counted by the build and the Project+ release they were played on (Settings > Mod Versions). */
  versionCounts(): Promise<ReplayVersionCount[]>;
  /**
   * The replays on this computer of each online match (the server's match id: a set's games, a
   * runback), oldest first, with how each game ended, from the replay folders (`folders` and their
   * month folders, indexed first). A match without any is left out.
   */
  findReplaysForMatches(matchIds: string[], folders: string[]): Promise<Record<string, MatchReplay[]>>;
  /**
   * The indexed games the filters keep, newest first, at most `limit` (1-2000, 200 by default), with their players
   * (Matches & Replays: a page of sets' games by match id, the games with one player). Indexes nothing first: call
   * findReplaysForMatches before, which does.
   */
  listGames(filters: ReplayFilter[], limit?: number): Promise<FileResult[]>;
  /** A .brep's highlights and L+R+Z clips (found the first time, then cached). */
  getHighlights(filePath: string): Promise<ReplayHighlights>;
  /**
   * Every replay's highlights (the Replays > Highlights tab): the ones known now; the replays not
   * looked at yet are, one at a time, and come as `onAllHighlights` events.
   */
  getAllHighlights(): Promise<{ games: GameHighlights[]; pending: number; total: number }>;
  onAllHighlights(handle: (event: AllHighlightsEvent) => void): () => void;
  /**
   * The Highlights tab's filter: finds every string of hits in the replays not looked at for it yet, one at a time,
   * newest first, with how far that is as `onHighlightStrings` events; a search is of those found.
   */
  findHighlightStrings(): Promise<HighlightStringsProgress>;
  searchHighlightStrings(search: HighlightStringSearch): Promise<HighlightStringsFound>;
  /** The starred highlights the filter found (the detector's own are in getAllHighlights). */
  starredHighlightStrings(starred: { path: string; startFrame: number }[]): Promise<HighlightStringsFound>;
  onHighlightStrings(handle: (progress: HighlightStringsProgress) => void): () => void;
  onReplayLoadProgressUpdate(handle: (progress: Progress) => void): () => void;
  /** `play`: main left the replay for the renderer to play (with_replay_version.ts asks first). */
  onStatsPageRequest(handle: (filePath: string, play?: boolean) => void): () => void;
}
