//! The channels between the page and the Skins tab (launcher/src/skins/ipc.ts).

/// `{ kind }` → `{ count }`
pub const SKINS_SLOT_COUNT: &str = "skins_slotCount";
/// `{ req: SkinPreviewRequest }` → `{ result: { ok: true, url } | { ok: false, error } }`: the
/// preview match's picture (motion JPEG on 127.0.0.1), the fighter in it now `req`'s.
pub const SKINS_PREVIEW: &str = "skins_preview";
/// `{}` → `{ success: true }`: the tab closed, the preview's Dolphin goes.
pub const SKINS_STOP_PREVIEW: &str = "skins_stopPreview";
/// `{}` → `{ packs: HdTexturesState[] }`: the HD textures of each game that has them, installed or not.
pub const SKINS_HD_STATE: &str = "skins_hdState";
/// `{ build }` → `{ success: true }` (the install goes on; its progress comes as SKINS_HD_PROGRESS)
pub const SKINS_HD_INSTALL: &str = "skins_hdInstall";
/// `{ build }` → `{ success: true }`
pub const SKINS_HD_CANCEL: &str = "skins_hdCancel";
/// `{ build }` → `{ success: true }`
pub const SKINS_HD_REMOVE: &str = "skins_hdRemove";
/// `{ build, on }` → `{ success: true }`: the switch of a game's HD textures.
pub const SKINS_HD_SET: &str = "skins_hdSet";
/// `{ folder, name, on }` → `{ success: true }`: a pack's switch.
pub const SKINS_TEXTURE_SET: &str = "skins_textureSet";
/// `{}` → `{ packs: TexturePack[] }`: the player's own (texture_packs.rs).
pub const SKINS_TEXTURES: &str = "skins_textures";
/// `{ folder, name }` → `{ success: true }`
pub const SKINS_TEXTURE_REMOVE: &str = "skins_textureRemove";
/// To the page: `{ build, progress: HdTexturesProgress }`
pub const SKINS_HD_PROGRESS: &str = "skins_hdProgress";

// The library (library_setup.rs, docs/design/skins-library.md).

/// `{}` → `{ skins: LibrarySkin[], folder }` (the folder of the skins' files)
pub const SKINS_LIBRARY: &str = "skins_library";
/// `{ paths, build, music }` → `{ result: ImportResult, packs, songs: MusicSong[], refusedSongs: string[] }`
/// (bring_in.rs): files or folders brought in, whatever is in them. The skins added, how many texture packs of the
/// game `build` were, and the songs (`music`: those first, from the Music tab).
pub const SKINS_LIBRARY_IMPORT: &str = "skins_libraryImport";
/// `{ sha256, on }` → `{ skins, folder }`
pub const SKINS_LIBRARY_ENABLE: &str = "skins_libraryEnable";
/// `{}` → `{ builds: { id, name }[] }`: the other Brawl builds installed.
pub const SKINS_BUILDS: &str = "skins_builds";
/// `{ build }` → `{ online: { [sha256]: boolean } }`: whether each skin may show online in that build, in the place of
/// the costume it replaces or would replace; not those that can't be used there. `places`: how many of the build's
/// costumes each may replace.
pub const SKINS_BUILD_ONLINE: &str = "skins_buildOnline";
/// `{ sha256, build }` → `{ slots: { no, online, css, portraits }[] }`: that build's costumes the skin may replace, in
/// the order of its character select. `no`: the file's number; `css`: the costume's places there. Project+'s also have
/// `others`: the other players may see the skin as this one.
pub const SKINS_REPLACE_SLOTS: &str = "skins_replaceSlots";
/// `{ sha256, build, on, no? }` → `{ skins, folder }`: the skin in the place of a costume of that build
/// (`no` absent: the best one), or off it.
pub const SKINS_REPLACE: &str = "skins_replace";
/// `{ sha256, slot? }` → `{ skins, folder }`: the CSS slot of the Project+ costume the other players see the skin as
/// (absent: the default).
pub const SKINS_FALLBACK: &str = "skins_fallback";
/// `{ shas, build, on }` → `{ skins, folder }`: these on or off in the build ("pplus" too). On: as many as it has
/// room for, in their order; none takes another skin's place.
pub const SKINS_TURN: &str = "skins_turn";
/// `{ sha256 }` → `{ skins, folder }`
pub const SKINS_LIBRARY_REMOVE: &str = "skins_libraryRemove";
/// `{ shas }` → `{ skins, folder }`: these removed.
pub const SKINS_LIBRARY_CLEAR: &str = "skins_libraryClear";
/// `{ shas, looked? }` → `{ pictures: { [sha256]: { csp, stc, bp: { url, own } | null } } }` (data: URLs):
/// a skin's portrait, stock icon and battle portrait; those it came without are Project+'s of the
/// costume it stands for (`own` false). `looked`: of a mod looked at (its `key`), not the library's.
pub const SKINS_LIBRARY_PICTURES: &str = "skins_libraryPictures";
/// `{ sha256, kind, path }` → `{ skins, folder }`: a picture file as the skin's `kind` (csp, stc, bp; art.rs).
pub const SKINS_PICTURE_SET: &str = "skins_pictureSet";
/// `{ sha256, kind }` → `{ skins, folder }`: the player's picture off, its mod's back.
pub const SKINS_PICTURE_RESET: &str = "skins_pictureReset";
/// `{ wanted: { sha256, kinds }[], auto? }` → `{ success: true }`: these pictures made of the skins, each skin's coming
/// as SKINS_PICTURES_MADE. `auto`: they wait while a game is open.
pub const SKINS_PICTURES_MAKE: &str = "skins_picturesMake";
/// `{ wanted: { sha256, kinds }[] }` → `{ success: true }`: these are no longer wanted; no SKINS_PICTURES_MADE comes
/// for a skin with none left (unless it was just being made).
pub const SKINS_PICTURES_CANCEL: &str = "skins_picturesCancel";
/// To the page: `{ sha256, made }` (false: they could not be).
pub const SKINS_PICTURES_MADE: &str = "skins_picturesMade";
/// `{}` → `{ skins, cache }`: bytes on disk of the library, and of what is made again when needed
/// (thumbnails, mods looked at).
pub const SKINS_DISK: &str = "skins_disk";
/// `{}` → `{ success: true }`: `cache` emptied.
pub const SKINS_CLEAR_CACHE: &str = "skins_clearCache";
/// `{ kind, search?, page, sort, featured?, since?, sources? }` → `{ page: ListingPage }`. `kind` null: every fighter's.
/// `sort`: listing.rs ListingSort. `since`: only those added since (seconds since 1970). `sources`: only these
/// sites'; none: every one's. Our own server's (own_mods.rs) come before the others.
pub const SKINS_LISTING: &str = "skins_listing";
/// `{ ids }` → `{ downloads: { [id]: number } }`: how often GameBanana's mods were downloaded.
pub const SKINS_LISTING_DOWNLOADS: &str = "skins_listingDownloads";
/// `{ id }` → `{ about: AboutMod }`: what GameBanana says of this mod (listing.rs).
pub const SKINS_ABOUT_MOD: &str = "skins_aboutMod";
/// `{ path }` → `{ key, folder, result: ImportResult, name, bytes, costumes, online, offline, fighter }`: a file of this
/// machine looked at as SKINS_LISTING_LOOK does, for an admin who puts it on our server. `fighter`: its first skin's.
pub const SKINS_CHECK_FILE: &str = "skins_checkFile";
/// `{ id }` → `{ item: ListingItem }`: this mod as the list has it (`bo<number>`: our own server's, asked now).
pub const SKINS_LISTING_ITEM: &str = "skins_listingItem";
/// `{ id, name, author? }` → `{ key, folder, result: ImportResult }`: downloaded and checked, not
/// installed (looked.rs).
pub const SKINS_LISTING_LOOK: &str = "skins_listingLook";
/// `{ id, name, author?, shas? }` → `{ result: ImportResult | null }` (null: cancelled). `shas`: only these of it.
pub const SKINS_LISTING_INSTALL: &str = "skins_listingInstall";
/// `{ id }` → `{ success: true }`: the entry's install stops, unless its skins are being put in the library already.
pub const SKINS_LISTING_CANCEL: &str = "skins_listingCancel";
/// To the page: `{ source, id, progress: number | null }`: how much of an entry being looked at or
/// installed is downloaded and checked (0..1; null: it failed or was cancelled).
pub const SKINS_LISTING_PROGRESS: &str = "skins_listingProgress";
/// `{ url, build }`: a link (GameBanana, MediaFire, Dropbox, a file) brought in the same way.
pub const SKINS_IMPORT_LINK: &str = "skins_importLink";
/// `{ shas }` → `{ thumbs: { [sha256]: url } }`: the ones made; the rest are made, these first, each
/// coming as SKINS_THUMB_READY.
pub const SKINS_THUMBS: &str = "skins_thumbs";
/// To the page: `{ sha256, url: string | null }` (null: it could not be made).
pub const SKINS_THUMB_READY: &str = "skins_thumbReady";
