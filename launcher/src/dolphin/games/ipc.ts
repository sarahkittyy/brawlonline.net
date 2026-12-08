import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { GameOnDisk, GamesState, KeptReleaseReason } from "./types";

export const ipc_gamesGetState = makeEndpoint.main("games_getState", <{ refresh: boolean }>_, <GamesState>_);

export const ipc_gamesInstall = makeEndpoint.main(
  "games_install",
  <{ id: string }>_,
  <{ ok: true; state: GamesState } | { ok: false; cancelled: boolean; message: string }>_,
);

export const ipc_gamesInstallRelease = makeEndpoint.main(
  "games_installRelease",
  <{ id: string; release: string; reason?: KeptReleaseReason }>_,
  <{ ok: true; state: GamesState } | { ok: false; cancelled: boolean; message: string }>_,
);

export const ipc_gamesRemoveRelease = makeEndpoint.main(
  "games_removeRelease",
  <{ id: string; release: string }>_,
  <SuccessPayload>_,
);

export const ipc_gamesOnDisk = makeEndpoint.main("games_onDisk", <EmptyPayload>_, <GameOnDisk[]>_);

export const ipc_gamesCancel = makeEndpoint.main("games_cancel", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_gamesRemove = makeEndpoint.main("games_remove", <{ id: string }>_, <SuccessPayload>_);

export const ipc_gamesOpenFolder = makeEndpoint.main("games_openFolder", <{ id: string }>_, <SuccessPayload>_);

// Events

export const ipc_gamesState = makeEndpoint.renderer("games_state", <GamesState>_);
