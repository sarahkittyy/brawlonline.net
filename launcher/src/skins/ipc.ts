import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { HdTexturesProgress, HdTexturesState, SkinPreviewRequest, SkinPreviewResult } from "./types";

export const ipc_skinsSlotCount = makeEndpoint.main("skins_slotCount", <{ kind: number }>_, <{ count: number }>_);

export const ipc_skinsPreview = makeEndpoint.main(
  "skins_preview",
  <{ req: SkinPreviewRequest }>_,
  <{ result: SkinPreviewResult }>_,
);

export const ipc_skinsStopPreview = makeEndpoint.main("skins_stopPreview", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_skinsHdState = makeEndpoint.main(
  "skins_hdState",
  <EmptyPayload>_,
  <{ state: HdTexturesState; progress: HdTexturesProgress }>_,
);

export const ipc_skinsHdInstall = makeEndpoint.main("skins_hdInstall", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_skinsHdCancel = makeEndpoint.main("skins_hdCancel", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_skinsHdRemove = makeEndpoint.main("skins_hdRemove", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_skinsSetCustomTextures = makeEndpoint.main(
  "skins_setCustomTextures",
  <{ on: boolean }>_,
  <SuccessPayload>_,
);

// Events

export const ipc_skinsHdProgressEvent = makeEndpoint.renderer("skins_hdProgress", <{ progress: HdTexturesProgress }>_);
