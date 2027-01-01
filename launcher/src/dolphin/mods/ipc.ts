import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { OnlineGameLaunchResult, PlusFamilyLaunchResult } from "../types";
import type {
  CardCodeset,
  ModBuild,
  ModBuildCodes,
  ModBuildFiles,
  ModBuildInput,
  ModCode,
  ModCodeLists,
  ModEventGame,
  ModFolderParts,
  ModRoomBuild,
  ModRoomRequest,
  ModSaveImportResult,
  ModSaveInfo,
  ModsController,
  ModSdCardCheck,
  ModsEvent,
  ModsHostOptions,
  ModsHostSetOptions,
  ModsHostSetResult,
  ModsJoinByCodeOptions,
  ModsJoinByCodeResult,
  ModsJoinOptions,
  ModsJoinResult,
  ModsRoomCardsOptions,
  ModsState,
} from "./types";

export const ipc_modsGetState = makeEndpoint.main("mods_getState", <EmptyPayload>_, <ModsState>_);

export const ipc_modsAddBuild = makeEndpoint.main("mods_addBuild", <{ input: ModBuildInput }>_, <{ build: ModBuild }>_);

export const ipc_modsUpdateBuild = makeEndpoint.main(
  "mods_updateBuild",
  <{ id: string; input: Partial<ModBuildInput> }>_,
  <{ build: ModBuild }>_,
);

export const ipc_modsRemoveBuild = makeEndpoint.main("mods_removeBuild", <{ id: string }>_, <SuccessPayload>_);

export const ipc_modsHashBuild = makeEndpoint.main("mods_hashBuild", <{ id: string }>_, <{ build: ModBuild }>_);

export const ipc_modsInspectFolder = makeEndpoint.main(
  "mods_inspectFolder",
  <{ folder: string }>_,
  <{ parts: ModFolderParts }>_,
);

export const ipc_modsHost = makeEndpoint.main("mods_host", <ModsHostOptions>_, <SuccessPayload>_);

export const ipc_modsHostSet = makeEndpoint.main("mods_hostSet", <ModsHostSetOptions>_, <ModsHostSetResult>_);

export const ipc_modsCheckGames = makeEndpoint.main("mods_checkGames", <{ build: ModRoomBuild }>_, <SuccessPayload>_);

export const ipc_modsEventGame = makeEndpoint.main("mods_eventGame", <{ id: string }>_, <ModEventGame>_);

export const ipc_modsPlayOffline = makeEndpoint.main("mods_playOffline", <{ buildId: string }>_, <SuccessPayload>_);

export const ipc_modsJoin = makeEndpoint.main("mods_join", <ModsJoinOptions>_, <ModsJoinResult>_);

/**
 * A game that is a supported mod of Project+ (Cobalt, P+Ex; dolphin_mods' plus_family.rs) plays online in the
 * P+ flow too: matchmaking and rooms in the game's own menus, with other players of that build
 * (docs/design/pplus-mods.md §4). `mods_onlineBuildOf` says whether a game is one (its card is
 * read, nothing starts); `mods_playOnline` starts it.
 */
export const ipc_modsOnlineBuildOf = makeEndpoint.main(
  "mods_onlineBuildOf",
  <{ id: string }>_,
  <{ build: { id: string; name: string } | null }>_,
);

export const ipc_modsPlayOnline = makeEndpoint.main("mods_playOnline", <{ id: string }>_, <PlusFamilyLaunchResult>_);

/** Play of the game the client is switched to, by mm's id (`cobalt-1.34`): the player's game of
 * it in Other Games, started as `mods_playOnline` starts one. */
export const ipc_modsPlayOnlineGame = makeEndpoint.main(
  "mods_playOnlineGame",
  <{ gameId: string }>_,
  <OnlineGameLaunchResult>_,
);

/** Whether one of the player's games is a supported release of the game the client is switched to (mm's id):
 * Play would start it. */
export const ipc_modsHasOnlineGame = makeEndpoint.main(
  "mods_hasOnlineGame",
  <{ gameId: string }>_,
  <{ has: boolean }>_,
);

export const ipc_modsJoinByCode = makeEndpoint.main(
  "mods_joinByCode",
  <ModsJoinByCodeOptions>_,
  <ModsJoinByCodeResult>_,
);

export const ipc_modsSetRoomGame = makeEndpoint.main(
  "mods_setRoomGame",
  <{ roomHash: string; buildId: string | null }>_,
  <SuccessPayload>_,
);

export const ipc_modsCheckRoomCards = makeEndpoint.main(
  "mods_checkRoomCards",
  <ModsRoomCardsOptions>_,
  <{ checks: Record<string, ModSdCardCheck> }>_,
);

export const ipc_modsRequest = makeEndpoint.main("mods_request", <{ request: ModRoomRequest }>_, <SuccessPayload>_);

export const ipc_modsSetController = makeEndpoint.main(
  "mods_setController",
  <{ controller: ModsController }>_,
  <SuccessPayload>_,
);

export const ipc_modsRefreshControllers = makeEndpoint.main(
  "mods_refreshControllers",
  <EmptyPayload>_,
  <SuccessPayload>_,
);

export const ipc_modsDismissError = makeEndpoint.main("mods_dismissError", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_modsConfigureControllers = makeEndpoint.main(
  "mods_configureControllers",
  <EmptyPayload>_,
  <SuccessPayload>_,
);

export const ipc_modsCheckFiles = makeEndpoint.main("mods_checkFiles", <{ id: string }>_, <ModBuildFiles>_);

export const ipc_modsCardCodesets = makeEndpoint.main(
  "mods_cardCodesets",
  <{ sdPath: string; discPath: string }>_,
  <{ sets: CardCodeset[] }>_,
);

export const ipc_modsSaveInfo = makeEndpoint.main("mods_saveInfo", <{ id: string }>_, <{ save: ModSaveInfo | null }>_);

export const ipc_modsImportSave = makeEndpoint.main(
  "mods_importSave",
  <{ id: string; source: string }>_,
  <ModSaveImportResult>_,
);

export const ipc_modsOpenSaveFolder = makeEndpoint.main("mods_openSaveFolder", <{ id: string }>_, <SuccessPayload>_);

export const ipc_modsCodeLists = makeEndpoint.main(
  "mods_codeLists",
  <{ id: string }>_,
  <{ codes: ModBuildCodes; lists: ModCodeLists }>_,
);

export const ipc_modsSetCodes = makeEndpoint.main(
  "mods_setCodes",
  <{ id: string; codes: ModBuildCodes }>_,
  <{ codes: ModBuildCodes }>_,
);

export const ipc_modsDatabaseCodes = makeEndpoint.main(
  "mods_databaseCodes",
  <{ id: string }>_,
  <{ codes: ModCode[] }>_,
);

// Events

export const ipc_modsEvent = makeEndpoint.renderer("mods_event", <ModsEvent>_);
