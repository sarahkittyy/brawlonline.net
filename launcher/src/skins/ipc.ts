import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type {
  AboutMod,
  BrawlBuild,
  CheckedFile,
  HdTexturesProgress,
  HdTexturesState,
  Imported,
  ImportFrom,
  ImportResult,
  Library,
  ListingItem,
  ListingPage,
  ListingQuery,
  ListingSource,
  LookedMod,
  PictureKind,
  ReplaceSlot,
  SkinPictures,
  SkinPreviewRequest,
  SkinPreviewResult,
  SkinsDisk,
  TexturePack,
} from "./types";

export const ipc_skinsSlotCount = makeEndpoint.main("skins_slotCount", <{ kind: number }>_, <{ count: number }>_);

export const ipc_skinsPreview = makeEndpoint.main(
  "skins_preview",
  <{ req: SkinPreviewRequest }>_,
  <{ result: SkinPreviewResult }>_,
);

export const ipc_skinsStopPreview = makeEndpoint.main("skins_stopPreview", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_skinsHdState = makeEndpoint.main("skins_hdState", <EmptyPayload>_, <{ packs: HdTexturesState[] }>_);

export const ipc_skinsHdInstall = makeEndpoint.main("skins_hdInstall", <{ build: string }>_, <SuccessPayload>_);

export const ipc_skinsHdCancel = makeEndpoint.main("skins_hdCancel", <{ build: string }>_, <SuccessPayload>_);

export const ipc_skinsHdRemove = makeEndpoint.main("skins_hdRemove", <{ build: string }>_, <SuccessPayload>_);

export const ipc_skinsHdSet = makeEndpoint.main("skins_hdSet", <{ build: string; on: boolean }>_, <SuccessPayload>_);

export const ipc_skinsTextureSet = makeEndpoint.main(
  "skins_textureSet",
  <{ folder: string; name: string; on: boolean }>_,
  <SuccessPayload>_,
);

export const ipc_skinsTextures = makeEndpoint.main("skins_textures", <EmptyPayload>_, <{ packs: TexturePack[] }>_);

export const ipc_skinsTextureRemove = makeEndpoint.main(
  "skins_textureRemove",
  <{ folder: string; name: string }>_,
  <SuccessPayload>_,
);

// The library (ppo-skins library_setup.rs)

export const ipc_skinsLibrary = makeEndpoint.main("skins_library", <EmptyPayload>_, <Library>_);

export const ipc_skinsLibraryImport = makeEndpoint.main(
  "skins_libraryImport",
  <{ paths: string[]; build: string; tab: ImportFrom }>_,
  <{ result: ImportResult } & Omit<Imported, keyof ImportResult>>_,
);

export const ipc_skinsLibraryEnable = makeEndpoint.main(
  "skins_libraryEnable",
  <{ sha256: string; on: boolean }>_,
  <Library>_,
);

export const ipc_skinsLibraryRemove = makeEndpoint.main("skins_libraryRemove", <{ sha256: string }>_, <Library>_);

export const ipc_skinsBuilds = makeEndpoint.main("skins_builds", <EmptyPayload>_, <{ builds: BrawlBuild[] }>_);

export const ipc_skinsBuildOnline = makeEndpoint.main(
  "skins_buildOnline",
  <{ build: string }>_,
  <{ online: Record<string, boolean>; places: Record<string, number> }>_,
);

export const ipc_skinsReplaceSlots = makeEndpoint.main(
  "skins_replaceSlots",
  <{ sha256: string; build: string }>_,
  <{ slots: ReplaceSlot[] }>_,
);

export const ipc_skinsReplace = makeEndpoint.main(
  "skins_replace",
  <{ sha256: string; build: string; on: boolean; no?: number }>_,
  <Library>_,
);

export const ipc_skinsFallback = makeEndpoint.main("skins_fallback", <{ sha256: string; slot?: number }>_, <Library>_);

export const ipc_skinsTurn = makeEndpoint.main(
  "skins_turn",
  <{ shas: string[]; build: string; on: boolean }>_,
  <Library>_,
);

export const ipc_skinsLibraryClear = makeEndpoint.main("skins_libraryClear", <{ shas: string[] }>_, <Library>_);

export const ipc_skinsLibraryPictures = makeEndpoint.main(
  "skins_libraryPictures",
  <{ shas: string[]; looked?: string }>_,
  <{ pictures: Record<string, SkinPictures> }>_,
);

export const ipc_skinsPictureSet = makeEndpoint.main(
  "skins_pictureSet",
  <{ sha256: string; kind: PictureKind; path: string }>_,
  <Library>_,
);

export const ipc_skinsPictureReset = makeEndpoint.main(
  "skins_pictureReset",
  <{ sha256: string; kind: PictureKind }>_,
  <Library>_,
);

export const ipc_skinsPicturesMake = makeEndpoint.main(
  "skins_picturesMake",
  <{ wanted: { sha256: string; kinds: PictureKind[] }[]; auto?: boolean }>_,
  <SuccessPayload>_,
);

export const ipc_skinsPicturesCancel = makeEndpoint.main(
  "skins_picturesCancel",
  <{ wanted: { sha256: string; kinds: PictureKind[] }[] }>_,
  <SuccessPayload>_,
);

export const ipc_skinsDisk = makeEndpoint.main("skins_disk", <EmptyPayload>_, <SkinsDisk>_);

export const ipc_skinsClearCache = makeEndpoint.main("skins_clearCache", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_skinsListing = makeEndpoint.main(
  "skins_listing",
  <ListingQuery & { page: number }>_,
  <{ page: ListingPage }>_,
);

export const ipc_skinsListingDownloads = makeEndpoint.main(
  "skins_listingDownloads",
  <{ ids: string[] }>_,
  <{ downloads: Record<string, number> }>_,
);

export const ipc_skinsAboutMod = makeEndpoint.main("skins_aboutMod", <{ id: string }>_, <{ about: AboutMod }>_);

export const ipc_skinsListingItem = makeEndpoint.main("skins_listingItem", <{ id: string }>_, <{ item: ListingItem }>_);

export const ipc_skinsCheckFile = makeEndpoint.main("skins_checkFile", <{ path: string }>_, <CheckedFile>_);

export const ipc_skinsListingLook = makeEndpoint.main(
  "skins_listingLook",
  <{ id: string; name: string; author?: string }>_,
  <LookedMod>_,
);

export const ipc_skinsListingInstall = makeEndpoint.main(
  "skins_listingInstall",
  <{ id: string; name: string; author?: string; shas?: string[] }>_,
  <{ result: ImportResult | null }>_,
);

export const ipc_skinsListingCancel = makeEndpoint.main("skins_listingCancel", <{ id: string }>_, <SuccessPayload>_);

export const ipc_skinsImportLink = makeEndpoint.main(
  "skins_importLink",
  <{ url: string; build: string; tab: ImportFrom }>_,
  <{ result: ImportResult } & Omit<Imported, keyof ImportResult>>_,
);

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

/** The pictures asked for of a skin are made, or could not be. */
export const ipc_skinsPicturesMadeEvent = makeEndpoint.renderer(
  "skins_picturesMade",
  <{ sha256: string; made: boolean }>_,
);

/** How much of an entry being looked at or installed is downloaded and checked (0..1; null: it failed). */
export const ipc_skinsListingProgressEvent = makeEndpoint.renderer(
  "skins_listingProgress",
  <{ source: ListingSource; id: string; progress: number | null }>_,
);

export const ipc_skinsHdProgressEvent = makeEndpoint.renderer(
  "skins_hdProgress",
  <{ build: string; progress: HdTexturesProgress }>_,
);
