//! The channels between the page and the games store (the page's are in games/ipc.ts). What each
//! takes and answers is in setup.rs, beside its handler.

/// `{ refresh }` → `GamesState`
pub const GAMES_GET_STATE: &str = "games_getState";
/// `{ id }` → `{ ok: true, state } | { ok: false, cancelled, message }`
pub const GAMES_INSTALL: &str = "games_install";
/// `{ id, release, reason? }` → as `games_install`
pub const GAMES_INSTALL_RELEASE: &str = "games_installRelease";
/// `{ id, release }` → `{ success: true }`
pub const GAMES_REMOVE_RELEASE: &str = "games_removeRelease";
/// `{}` → `GameOnDisk[]`
pub const GAMES_ON_DISK: &str = "games_onDisk";
/// `{}` → `{ success: true }`
pub const GAMES_CANCEL: &str = "games_cancel";
/// `{ id }` → `{ success: true }`
pub const GAMES_REMOVE: &str = "games_remove";
/// `{ id }` → `{ success: true }`
pub const GAMES_OPEN_FOLDER: &str = "games_openFolder";
/// To the page: `GamesState`
pub const GAMES_STATE: &str = "games_state";
