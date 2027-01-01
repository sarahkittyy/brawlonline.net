import type { ChatKeyPress } from "@common/chat_key";
import type { HighlightListView, HighlightPlayItem } from "@replays/highlights/types";
import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { RoomVisibility } from "./hand_off_target";
import type { RoomHandOffResult } from "./room_handoff";
import type {
  DolphinEvent,
  DolphinLaunchType,
  MainFolderMoveOutcome,
  MissingDll,
  NetplayFocus,
  NetplayLaunchResult,
  PlaybackOverlayFile,
  PlayKey,
  PPlusPrepareReason,
  PPlusPrepareResult,
  PPlusVersionsInfo,
  RenderJobInfo,
  RenderRequest,
  RenderResult,
  ReplayPlayChoice,
  ReplayPlayResult,
  ReplayQueueItem,
  SearchGameLook,
} from "./types";

// Handlers

export const ipc_downloadDolphin = makeEndpoint.main(
  "downloadDolphin",
  <{ dolphinType: DolphinLaunchType }>_,
  <SuccessPayload>_,
);

export const ipc_configureDolphin = makeEndpoint.main(
  "configureDolphin",
  <{ dolphinType: DolphinLaunchType }>_,
  <SuccessPayload>_,
);

export const ipc_hardResetDolphin = makeEndpoint.main(
  "hardResetDolphin",
  <{ dolphinType: DolphinLaunchType }>_,
  <SuccessPayload>_,
);

export const ipc_softResetDolphin = makeEndpoint.main(
  "softResetDolphin",
  <{ dolphinType: DolphinLaunchType }>_,
  <SuccessPayload>_,
);

export const ipc_openDolphinSettingsFolder = makeEndpoint.main(
  "openDolphinSettingsFolder",
  <{ dolphinType: DolphinLaunchType }>_,
  <SuccessPayload>_,
);

export const ipc_getDolphinPaths = makeEndpoint.main(
  "getDolphinPaths",
  <{ dolphinType: DolphinLaunchType }>_,
  <{ executable: string; userFolder: string; playKeyFile: string; gameFilesFolder: string }>_,
);

/** Settings > Dolphin: moves the game files and the replays into the Brawl Online folder `folder` (dolphin_install's main_folder.rs). */
export const ipc_moveMainFolder = makeEndpoint.main("moveMainFolder", <{ folder: string }>_, <MainFolderMoveOutcome>_);

export const ipc_storePlayKeyFile = makeEndpoint.main("storePlayKeyFile", <{ key: PlayKey }>_, <SuccessPayload>_);

export const ipc_checkPlayKeyExists = makeEndpoint.main(
  "checkPlayKeyExists",
  <{ key: PlayKey }>_,
  <{ exists: boolean }>_,
);

export const ipc_removePlayKeyFile = makeEndpoint.main("removePlayKeyFile", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_viewSlpReplay = makeEndpoint.main(
  "viewSlpReplay",
  <
    {
      files: ReplayQueueItem[];
      choice?: ReplayPlayChoice;
      /** Ours: the request's id, and the Replays tab's list (the playback Dolphin's "12/340 << >>"). */
      commandId?: string;
      nav?: HighlightListView["nav"];
    }
  >_,
  <ReplayPlayResult>_,
);

export const ipc_renderHighlights = makeEndpoint.main(
  "renderHighlights",
  <{ request: RenderRequest; choice?: ReplayPlayChoice }>_,
  <RenderResult>_,
);

/** The playback Dolphin's seek bar, the launcher's side (`<comm>.overlay.json`): its colour, the in-game renders. */
export const ipc_setPlaybackOverlay = makeEndpoint.main(
  "setPlaybackOverlay",
  <{ overlay: PlaybackOverlayFile | null }>_,
  <SuccessPayload>_,
);

export const ipc_cancelRender = makeEndpoint.main("cancelRender", <{ jobId: string }>_, <SuccessPayload>_);

export const ipc_getRenderJobs = makeEndpoint.main("getRenderJobs", <EmptyPayload>_, <{ jobs: RenderJobInfo[] }>_);

export const ipc_findMissingDlls = makeEndpoint.main(
  "findMissingDlls",
  <{ dolphinType: DolphinLaunchType }>_,
  <{ dlls: MissingDll[] }>_,
);

export const ipc_playHighlights = makeEndpoint.main(
  "playHighlights",
  <
    {
      items: HighlightPlayItem[];
      commandId: string;
      choice?: ReplayPlayChoice;
      list?: HighlightListView;
      /** Only an open playback Dolphin's request updated (the same commandId): never starts one. */
      updateOnly?: boolean;
    }
  >_,
  <ReplayPlayResult>_,
);

export const ipc_getPPlusVersions = makeEndpoint.main("getPPlusVersions", <EmptyPayload>_, <PPlusVersionsInfo>_);

export const ipc_preparePPlusRelease = makeEndpoint.main(
  "preparePPlusRelease",
  <{ release: string; importFrom?: string; reason?: PPlusPrepareReason }>_,
  <PPlusPrepareResult>_,
);

export const ipc_removeProjectPlus = makeEndpoint.main("removeProjectPlus", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_getProjectPlus = makeEndpoint.main("getProjectPlus", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_removePPlusRelease = makeEndpoint.main(
  "removePPlusRelease",
  <{ release: string }>_,
  <SuccessPayload>_,
);

/** `bootGame` boots P+ whatever the Play button setting says (an invite, a room, Create room). */
export const ipc_launchNetplayDolphin = makeEndpoint.main(
  "launchNetplayDolphin",
  <{ bootGame?: boolean }>_,
  <NetplayLaunchResult>_,
);

/** An SD card of another Project+ release is replaced with the launcher's release. */
export const ipc_replaceProjectPlusCard = makeEndpoint.main(
  "replaceProjectPlusCard",
  <EmptyPayload>_,
  <SuccessPayload>_,
);

/** Closes the netplay Dolphin if it is open without a game (dolphin_base's quit_if_idle.rs); `closed`: none is open now. */
export const ipc_closeNetplayIfIdle = makeEndpoint.main("closeNetplayIfIdle", <EmptyPayload>_, <{ closed: boolean }>_);

/**
 * The games a search from the game plays (docs/design/game-switch.md §4.6): `ids` mm's ids; empty clears it. `looks`:
 * each one's picture and colour for a game switch's banner (§4.8), by id.
 */
export const ipc_prepareSearchGames = makeEndpoint.main(
  "prepareSearchGames",
  <{ ids: string[]; looks?: Record<string, SearchGameLook> }>_,
  <{ names: string[] }>_,
);

/** A search's match in a game the running one could not switch to (docs/design/game-switch.md §4.3), or null. */
export const ipc_gameSwitchRequest = makeEndpoint.main(
  "gameSwitchRequest",
  <EmptyPayload>_,
  <{ request: { gameId: string; mode: "unranked" | "ranked"; at: string } | null }>_,
);

/** Closes the netplay game for that switch (as for a Brawlback match). */
export const ipc_closeNetplayForSwitch = makeEndpoint.main("closeNetplayForSwitch", <EmptyPayload>_, <SuccessPayload>_);

/** Whether the netplay game's window is the one in front (game-status.json `focused`), or null when it doesn't say. */
export const ipc_netplayFocused = makeEndpoint.main("netplayFocused", <EmptyPayload>_, <NetplayFocus>_);

/** A room in the list was clicked while the game may be running (docs/rooms-protocol.md). */
export const ipc_joinRoomInGame = makeEndpoint.main(
  "joinRoomInGame",
  <{ code: string; ruleset?: string; visibility?: RoomVisibility; replaceGame?: boolean }>_,
  <RoomHandOffResult>_,
);

/** Writes the room request a game that is about to start reads once it reaches the menus. */
export const ipc_prepareRoomLaunch = makeEndpoint.main(
  "prepareRoomLaunch",
  <{ code: string; ruleset?: string; visibility?: RoomVisibility }>_,
  <{ id: string }>_,
);

/** Takes a prepared room request back (Play did not start the game). */
export const ipc_cancelRoomLaunch = makeEndpoint.main("cancelRoomLaunch", <{ id: string }>_, <SuccessPayload>_);

/** The key that opens the chat box, as an expression (common/chat_key.ts). */
export const ipc_getChatKey = makeEndpoint.main("getChatKey", <EmptyPayload>_, <{ chatKey: string }>_);

/** Sets the chat key to the pressed key; `chatKey` is null for a key that can't open chat. */
export const ipc_setChatKey = makeEndpoint.main(
  "setChatKey",
  <{ press: ChatKeyPress }>_,
  <{ chatKey: string | null }>_,
);

export const ipc_installRosetta = makeEndpoint.main("installRosetta", <EmptyPayload>_, <{ exitCode: number }>_);

// Events

export const ipc_dolphinEvent = makeEndpoint.renderer("dolphin_dolphinEvent", <DolphinEvent>_);
