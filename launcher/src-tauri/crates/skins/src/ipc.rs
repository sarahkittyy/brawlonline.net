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
/// `{}` → `{ builds: { id, name }[] }`: the other Brawl builds installed.
pub const SKINS_BUILDS: &str = "skins_builds";
/// `{ sha256, build }` → `{ slots: { no, online }[] }`: that build's costumes the skin may replace.
pub const SKINS_REPLACE_SLOTS: &str = "skins_replaceSlots";
/// `{ sha256, build, on, no? }` → `{ skins, folder }`: the skin in the place of a costume of that build
/// (`no` absent: the best one), or off it.
pub const SKINS_REPLACE: &str = "skins_replace";
/// `{ sha256 }` → `{ skins, folder }`
pub const SKINS_LIBRARY_REMOVE: &str = "skins_libraryRemove";
/// `{ sha256, kind: "csp" | "stc" | "bp" }` → `{ url: string | null }` (a data: URL)
pub const SKINS_LIBRARY_PICTURE: &str = "skins_libraryPicture";
/// `{ kind, page, sort: "popular" | "new", source?: "gamebanana" | "brawlMart" }` →
/// `{ page: ListingPage }`
pub const SKINS_LISTING: &str = "skins_listing";
/// `{ source?, id, name, author? }` → `{ result: ImportResult }`
pub const SKINS_LISTING_INSTALL: &str = "skins_listingInstall";
/// `{ url }`: a link (GameBanana, Brawl Mart, MediaFire, Dropbox, a file) installed.
pub const SKINS_IMPORT_LINK: &str = "skins_importLink";
/// `{ shas }` → `{ thumbs: { [sha256]: url } }`: the ones made; the rest are made, these first, each
/// coming as SKINS_THUMB_READY.
pub const SKINS_THUMBS: &str = "skins_thumbs";
/// To the page: `{ sha256, url: string | null }` (null: it could not be made).
pub const SKINS_THUMB_READY: &str = "skins_thumbReady";
