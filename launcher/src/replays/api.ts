/* eslint-disable import/no-default-export */
import type { ReplayFilter } from "@database/filters/types";

import type { AllHighlightsEvent, HighlightStringSearch, HighlightStringsProgress } from "./highlights/types";
import {
  ipc_allHighlightsEvent,
  ipc_calculateGameStats,
  ipc_calculateStadiumStats,
  ipc_deleteReplays,
  ipc_findHighlightStrings,
  ipc_findReplaysForMatches,
  ipc_getAllFilePaths,
  ipc_getAllHighlights,
  ipc_getReplayHighlights,
  ipc_highlightStringsEvent,
  ipc_initializeFolderTree,
  ipc_listGames,
  ipc_loadProgressUpdatedEvent,
  ipc_replayVersionCounts,
  ipc_searchGames,
  ipc_searchHighlightStrings,
  ipc_searchPlayers,
  ipc_selectTreeFolder,
  ipc_starredHighlightStrings,
  ipc_statsPageRequestedEvent,
} from "./ipc";
import type { Progress, ReplayService, SearchGamesOptions } from "./types";

const replayApi: ReplayService = {
  async initializeFolderTree(folders: readonly string[]) {
    const { result } = await ipc_initializeFolderTree.renderer!.trigger({ folders });
    return result;
  },
  async selectTreeFolder(folderPath: string) {
    const { result } = await ipc_selectTreeFolder.renderer!.trigger({ folderPath });
    return result;
  },
  async searchGames(options: SearchGamesOptions) {
    const { result } = await ipc_searchGames.renderer!.trigger(options);
    return result;
  },
  async searchPlayers(query: string, limit = 8) {
    const { result } = await ipc_searchPlayers.renderer!.trigger({ query, limit });
    return result;
  },
  async getAllFilePaths(options: SearchGamesOptions) {
    const { result } = await ipc_getAllFilePaths.renderer!.trigger(options);
    return result;
  },
  async calculateGameStats(filePath: string) {
    const { result } = await ipc_calculateGameStats.renderer!.trigger({ filePath });
    return result;
  },
  async calculateStadiumStats(filePath: string) {
    const { result } = await ipc_calculateStadiumStats.renderer!.trigger({ filePath });
    return result;
  },
  async deleteReplays(fileIds: string[]) {
    await ipc_deleteReplays.renderer!.trigger({ fileIds });
  },
  async versionCounts() {
    const { result } = await ipc_replayVersionCounts.renderer!.trigger({});
    return result;
  },
  async findReplaysForMatches(matchIds: string[], folders: string[]) {
    const { result } = await ipc_findReplaysForMatches.renderer!.trigger({ matchIds, folders });
    return result;
  },
  async listGames(filters: ReplayFilter[], limit = 200) {
    const { result } = await ipc_listGames.renderer!.trigger({ filters, limit });
    return result;
  },
  async getHighlights(filePath: string) {
    const { result } = await ipc_getReplayHighlights.renderer!.trigger({ filePath });
    return result;
  },
  async getAllHighlights() {
    const { result } = await ipc_getAllHighlights.renderer!.trigger({});
    return result;
  },
  onAllHighlights(handle: (event: AllHighlightsEvent) => void) {
    const { destroy } = ipc_allHighlightsEvent.renderer!.handle(async (event) => {
      handle(event);
    });
    return destroy;
  },
  async findHighlightStrings() {
    const { result } = await ipc_findHighlightStrings.renderer!.trigger({});
    return result;
  },
  async searchHighlightStrings(search: HighlightStringSearch) {
    const { result } = await ipc_searchHighlightStrings.renderer!.trigger(search);
    return result;
  },
  async starredHighlightStrings(starred: { path: string; startFrame: number }[]) {
    const { result } = await ipc_starredHighlightStrings.renderer!.trigger({ starred });
    return result;
  },
  onHighlightStrings(handle: (progress: HighlightStringsProgress) => void) {
    const { destroy } = ipc_highlightStringsEvent.renderer!.handle(async (progress) => {
      handle(progress);
    });
    return destroy;
  },
  onReplayLoadProgressUpdate(handle: (progress: Progress) => void) {
    const { destroy } = ipc_loadProgressUpdatedEvent.renderer!.handle(async (progress) => {
      handle(progress);
    });
    return destroy;
  },
  onStatsPageRequest(handle: (filePath: string, play?: boolean) => void) {
    const { destroy } = ipc_statsPageRequestedEvent.renderer!.handle(async ({ filePath, play }) => {
      handle(filePath, play);
    });
    return destroy;
  },
};

export default replayApi;
