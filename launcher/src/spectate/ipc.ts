import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { LiveList, LiveMode, MultiviewState, SpectateState, WatchResult } from "./types";

export const ipc_spectateList = makeEndpoint.main("spectate_list", <{ uid: string }>_, <{ list: LiveList }>_);

export const ipc_spectateWatch = makeEndpoint.main(
  "spectate_watch",
  <{ uid: string; stream: string }>_,
  <{ result: WatchResult }>_,
);

export const ipc_spectateStop = makeEndpoint.main("spectate_stop", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_spectateGetState = makeEndpoint.main(
  "spectate_getState",
  <EmptyPayload>_,
  <{ state: SpectateState }>_,
);

export const ipc_spectateSetAutoPlay = makeEndpoint.main("spectate_setAutoPlay", <{ on: boolean }>_, <SuccessPayload>_);

export const ipc_spectateSetAutoPlayGames = makeEndpoint.main(
  "spectate_setAutoPlayGames",
  <{ games: string[]; modes: LiveMode[] }>_,
  <SuccessPayload>_,
);

// Multiview (docs/design/multiview.md)

export const ipc_multiviewOpen = makeEndpoint.main("multiview_open", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_multiviewDragStart = makeEndpoint.main(
  "multiview_dragStart",
  <{ uid: string; stream: string; mouse: boolean }>_,
  <{ open: boolean }>_,
);

export const ipc_multiviewDragEnd = makeEndpoint.main(
  "multiview_dragEnd",
  <{ drop: boolean; lost: boolean }>_,
  <{ cell: number | null }>_,
);

export const ipc_multiviewGetState = makeEndpoint.main(
  "multiview_getState",
  <EmptyPayload>_,
  <{ state: MultiviewState }>_,
);

// Events

export const ipc_spectateStateChangedEvent = makeEndpoint.renderer(
  "spectate_stateChanged",
  <{ state: SpectateState }>_,
);

export const ipc_multiviewStateChangedEvent = makeEndpoint.renderer(
  "multiview_stateChanged",
  <{ state: MultiviewState }>_,
);
