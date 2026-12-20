import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type {
  ApproveResult,
  HdTexturesProgress,
  HdTexturesState,
  ImportResult,
  Library,
  ListingPage,
  ListingSort,
  ListingSource,
  SkinPreviewRequest,
  SkinPreviewResult,
  SkinRequest,
  SkinsCacheState,
} from "./types";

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

// The library (ppo-skins library_setup.rs)

export const ipc_skinsLibrary = makeEndpoint.main("skins_library", <EmptyPayload>_, <Library>_);

export const ipc_skinsLibraryImport = makeEndpoint.main(
  "skins_libraryImport",
  <{ paths: string[] }>_,
  <{ result: ImportResult }>_,
);

export const ipc_skinsLibraryEnable = makeEndpoint.main(
  "skins_libraryEnable",
  <{ sha256: string; on: boolean }>_,
  <Library>_,
);

export const ipc_skinsLibraryRemove = makeEndpoint.main("skins_libraryRemove", <{ sha256: string }>_, <Library>_);

export const ipc_skinsLibraryPicture = makeEndpoint.main(
  "skins_libraryPicture",
  <{ sha256: string; kind: string }>_,
  <{ url: string | null }>_,
);

export const ipc_skinsListing = makeEndpoint.main(
  "skins_listing",
  <{ kind: number; page: number; sort: ListingSort; source: ListingSource }>_,
  <{ page: ListingPage }>_,
);

export const ipc_skinsListingInstall = makeEndpoint.main(
  "skins_listingInstall",
  <{ source: ListingSource; id: string; name: string; author?: string }>_,
  <{ result: ImportResult }>_,
);

export const ipc_skinsImportLink = makeEndpoint.main(
  "skins_importLink",
  <{ url: string }>_,
  <{ result: ImportResult }>_,
);

export const ipc_skinsRequest = makeEndpoint.main(
  "skins_request",
  <{ url: string; kind?: number }>_,
  <SuccessPayload>_,
);

export const ipc_skinsRequests = makeEndpoint.main("skins_requests", <EmptyPayload>_, <{ requests: SkinRequest[] }>_);

export const ipc_skinsRequestReject = makeEndpoint.main("skins_requestReject", <{ id: number }>_, <SuccessPayload>_);

export const ipc_skinsApprove = makeEndpoint.main("skins_approve", <{ id?: number; url: string }>_, <ApproveResult>_);

export const ipc_skinsThumbs = makeEndpoint.main(
  "skins_thumbs",
  <{ shas: string[] }>_,
  <{ thumbs: Record<string, string> }>_,
);

// Events

export const ipc_skinsThumbReadyEvent = makeEndpoint.renderer(
  "skins_thumbReady",
  <{ sha256: string; url: string | null }>_,
);

export const ipc_skinsHdProgressEvent = makeEndpoint.renderer("skins_hdProgress", <{ progress: HdTexturesProgress }>_);

// Settings > Skins (skins online, docs/design/skins-sync.md).
export const ipc_skinsCacheState = makeEndpoint.main("skins_cacheState", <EmptyPayload>_, <SkinsCacheState>_);

export const ipc_skinsCacheClear = makeEndpoint.main(
  "skins_cacheClear",
  <EmptyPayload>_,
  <SkinsCacheState & { cleared: boolean }>_,
);
