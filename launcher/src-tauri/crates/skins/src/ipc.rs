//! The channels between the page and the Skins tab (launcher/src/skins/ipc.ts).

/// `{ kind }` → `{ count }`
pub const SKINS_SLOT_COUNT: &str = "skins_slotCount";
/// `{ req: SkinPreviewRequest }` → `{ result: { ok: true, url } | { ok: false, error } }`: the
/// preview match's picture (motion JPEG on 127.0.0.1), the fighter in it now `req`'s.
pub const SKINS_PREVIEW: &str = "skins_preview";
/// `{}` → `{ success: true }`: the tab closed, the preview's Dolphin goes.
pub const SKINS_STOP_PREVIEW: &str = "skins_stopPreview";
/// `{}` → `{ state: HdTexturesState, progress: HdTexturesProgress }`
pub const SKINS_HD_STATE: &str = "skins_hdState";
/// `{}` → `{ success: true }` (the install goes on; its progress comes as SKINS_HD_PROGRESS)
pub const SKINS_HD_INSTALL: &str = "skins_hdInstall";
/// `{}` → `{ success: true }`
pub const SKINS_HD_CANCEL: &str = "skins_hdCancel";
/// `{}` → `{ success: true }`
pub const SKINS_HD_REMOVE: &str = "skins_hdRemove";
/// `{ on }` → `{ success: true }`
pub const SKINS_SET_CUSTOM_TEXTURES: &str = "skins_setCustomTextures";
/// To the page: `{ progress: HdTexturesProgress }`
pub const SKINS_HD_PROGRESS: &str = "skins_hdProgress";

// The library (library_setup.rs, docs/design/skins-library.md).

/// `{}` → `{ skins: LibrarySkin[], folder }` (the folder of the skins' files)
pub const SKINS_LIBRARY: &str = "skins_library";
/// `{ paths }` (.zip or costume files) → `{ result: ImportResult }`
pub const SKINS_LIBRARY_IMPORT: &str = "skins_libraryImport";
/// `{ sha256, on }` → `{ skins, folder }`
pub const SKINS_LIBRARY_ENABLE: &str = "skins_libraryEnable";
/// `{ sha256 }` → `{ skins, folder }`
pub const SKINS_LIBRARY_REMOVE: &str = "skins_libraryRemove";
/// `{ sha256, kind: "csp" | "stc" | "bp" }` → `{ url: string | null }` (a data: URL)
pub const SKINS_LIBRARY_PICTURE: &str = "skins_libraryPicture";
/// `{ kind, page, sort: "popular" | "new" }` → `{ page: ListingPage }`
pub const SKINS_LISTING: &str = "skins_listing";
/// `{ id, name }` → `{ result: ImportResult }`
pub const SKINS_LISTING_INSTALL: &str = "skins_listingInstall";
/// `{ shas }` → `{ thumbs: { [sha256]: url } }`: the ones made; the rest are made, these first, each
/// coming as SKINS_THUMB_READY.
pub const SKINS_THUMBS: &str = "skins_thumbs";
/// To the page: `{ sha256, url: string | null }` (null: it could not be made).
pub const SKINS_THUMB_READY: &str = "skins_thumbReady";

// Skins online (sync/, docs/design/skins-sync.md): Settings > Skins.

/// `{}` → `{ used, cap }`: bytes of catalog skins downloaded, and the cache's size.
pub const SKINS_CACHE_STATE: &str = "skins_cacheState";
/// `{}` → `{ cleared, used, cap }`: `cleared` false while the game is open (nothing deleted).
pub const SKINS_CACHE_CLEAR: &str = "skins_cacheClear";
