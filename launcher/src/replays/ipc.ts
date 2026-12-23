import type { ReplayFilter } from "@database/filters/types";
import type { StadiumStatsType, StatsType } from "@slippi/slippi-js/node";
import type { EmptyPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type {
  AllHighlightsEvent,
  GameHighlights,
  HighlightStringSearch,
  HighlightStringsFound,
  HighlightStringsProgress,
  ReplayHighlights,
} from "./highlights/types";
import type {
  FileResult,
  FolderResult,
  MatchReplay,
  Progress,
  ReplayPlayer,
  ReplayVersionCount,
  SearchGamesOptions,
  SearchGamesResult,
} from "./types";

// Handlers

export const ipc_searchGames = makeEndpoint.main("searchGames", <SearchGamesOptions>_, <SearchGamesResult>_);

export const ipc_searchPlayers = makeEndpoint.main(
  "searchReplayPlayers",
  <{ query: string; limit: number }>_,
  <ReplayPlayer[]>_,
);

export const ipc_getAllFilePaths = makeEndpoint.main("getAllFilePaths", <SearchGamesOptions>_, <string[]>_);

export const ipc_replayVersionCounts = makeEndpoint.main(
  "replayVersionCounts",
  <EmptyPayload>_,
  <ReplayVersionCount[]>_,
);

export const ipc_initializeFolderTree = makeEndpoint.main(
  "initializeFolderTree",
  <{ folders: readonly string[] }>_,
  <readonly FolderResult[]>_,
);

export const ipc_selectTreeFolder = makeEndpoint.main(
  "selectTreeFolder",
  <{ folderPath: string }>_,
  <readonly FolderResult[]>_,
);

export const ipc_calculateGameStats = makeEndpoint.main(
  "calculateGameStats",
  <{ filePath: string }>_,
  <{ file: FileResult; stats: StatsType | undefined }>_,
);

export const ipc_calculateStadiumStats = makeEndpoint.main(
  "calculateStadiumStats",
  <{ filePath: string }>_,
  <{ file: FileResult; stadiumStats: StadiumStatsType | undefined }>_,
);

export const ipc_deleteReplays = makeEndpoint.main("deleteReplays", <{ fileIds: string[] }>_, <{ success: boolean }>_);

export const ipc_findReplaysForMatches = makeEndpoint.main(
  "findReplaysForMatches",
  <{ matchIds: string[]; folders: string[] }>_,
  <Record<string, MatchReplay[]>>_,
);

/** `ReplayFilter[]` and a limit → the games, newest first (Matches & Replays; no later call cuts it short). */
export const ipc_listGames = makeEndpoint.main(
  "listGames",
  <{ filters: ReplayFilter[]; limit: number }>_,
  <FileResult[]>_,
);

export const ipc_getReplayHighlights = makeEndpoint.main(
  "getReplayHighlights",
  <{ filePath: string }>_,
  <ReplayHighlights>_,
);

export const ipc_getAllHighlights = makeEndpoint.main(
  "getAllHighlights",
  <EmptyPayload>_,
  <{ games: GameHighlights[]; pending: number; total: number }>_,
);

/** Finds the strings the Highlights tab's filter looks through, in the background (ipc_highlightStringsEvent). */
export const ipc_findHighlightStrings = makeEndpoint.main(
  "findHighlightStrings",
  <EmptyPayload>_,
  <HighlightStringsProgress>_,
);

export const ipc_searchHighlightStrings = makeEndpoint.main(
  "searchHighlightStrings",
  <HighlightStringSearch>_,
  <HighlightStringsFound>_,
);

export const ipc_starredHighlightStrings = makeEndpoint.main(
  "starredHighlightStrings",
  <{ starred: { path: string; startFrame: number }[] }>_,
  <HighlightStringsFound>_,
);

// Events

export const ipc_highlightStringsEvent = makeEndpoint.renderer("replays_highlightStrings", <HighlightStringsProgress>_);

export const ipc_allHighlightsEvent = makeEndpoint.renderer("replays_allHighlights", <AllHighlightsEvent>_);

export const ipc_loadProgressUpdatedEvent = makeEndpoint.renderer("replays_loadProgressUpdated", <Progress>_);

/** `play`: main didn't play it (its release's files or its mod are not here): the renderer plays it, asking first. */
export const ipc_statsPageRequestedEvent = makeEndpoint.renderer(
  "replays_showStatsPage",
  <{ filePath: string; play?: boolean }>_,
);
