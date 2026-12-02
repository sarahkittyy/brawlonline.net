import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { BrawlbackState } from "./types";

export const ipc_brawlbackGetState = makeEndpoint.main("brawlback_getState", <EmptyPayload>_, <BrawlbackState>_);

export const ipc_brawlbackConnect = makeEndpoint.main(
  "brawlback_connect",
  <{ mode: "sign-in" | "sign-up" }>_,
  <{ ok: true; state: BrawlbackState } | { ok: false; cancelled: boolean; message: string }>_,
);

export const ipc_brawlbackCancelConnect = makeEndpoint.main(
  "brawlback_cancelConnect",
  <EmptyPayload>_,
  <SuccessPayload>_,
);

export const ipc_brawlbackDisconnect = makeEndpoint.main("brawlback_disconnect", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_brawlbackSetUp = makeEndpoint.main("brawlback_setUp", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_brawlbackCancelJob = makeEndpoint.main("brawlback_cancelJob", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_brawlbackRemove = makeEndpoint.main("brawlback_remove", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_brawlbackWatchRooms = makeEndpoint.main(
  "brawlback_watchRooms",
  <{ watching: boolean }>_,
  <SuccessPayload>_,
);

export const ipc_brawlbackJoinRoom = makeEndpoint.main(
  "brawlback_joinRoom",
  <{ id: string; password: string }>_,
  <{ ok: true } | { ok: false; message: string }>_,
);

export const ipc_brawlbackLeaveRoom = makeEndpoint.main("brawlback_leaveRoom", <EmptyPayload>_, <SuccessPayload>_);

// Events

export const ipc_brawlbackState = makeEndpoint.renderer("brawlback_state", <BrawlbackState>_);
