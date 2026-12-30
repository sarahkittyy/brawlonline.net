import type { ListingItem, ListingPage, ListingQuery, SkinPreviewResult } from "@skins/types";
import type { SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { InstalledStages, LookedStages, StageArtFrom, StageArts, StageLibrary } from "./types";

// ppo-stages setup.rs

/** The game it is for (`BrawlBuild.id`). */
type For = { build: string };

type Mod = For & { id: string; name: string; author?: string; picture?: string; shas?: string[] };

export const ipc_stagesLibrary = makeEndpoint.main("stages_library", <For>_, <StageLibrary>_);

export const ipc_stagesTurn = makeEndpoint.main(
  "stages_turn",
  <For & { sha256: string; on: boolean; layout?: string }>_,
  <StageLibrary>_,
);

export const ipc_stagesRemove = makeEndpoint.main("stages_remove", <For & { sha256: string }>_, <StageLibrary>_);

export const ipc_stagesListing = makeEndpoint.main(
  "stages_listing",
  <For & Omit<ListingQuery, "kind"> & { page: number }>_,
  <{ page: ListingPage }>_,
);

export const ipc_stagesItem = makeEndpoint.main("stages_item", <For & { id: string }>_, <{ item: ListingItem }>_);

export const ipc_stagesLook = makeEndpoint.main("stages_look", <Mod>_, <LookedStages>_);

export const ipc_stagesInstall = makeEndpoint.main("stages_install", <Mod>_, <{ installed: InstalledStages | null }>_);

export const ipc_stagesCancel = makeEndpoint.main("stages_cancel", <{ id: string }>_, <SuccessPayload>_);

export const ipc_stagesArt = makeEndpoint.main("stages_art", <For & { layout?: string }>_, <StageArts>_);

export const ipc_stagesChooseArt = makeEndpoint.main(
  "stages_chooseArt",
  <For & { of: string; from: StageArtFrom }>_,
  <StageArts>_,
);

export const ipc_stagesUploadArt = makeEndpoint.main(
  "stages_uploadArt",
  <For & { of: string; path: string }>_,
  <StageArts>_,
);

export const ipc_stagesPreview = makeEndpoint.main(
  "stages_preview",
  <For & { sha256: string; layout: string; looked?: string }>_,
  <SkinPreviewResult>_,
);
