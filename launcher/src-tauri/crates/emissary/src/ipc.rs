//! The channels between the page (Settings > Add-ons' card, Play) and the add-on
//! (launcher/src/dolphin/emissary/ipc.ts).
//! What each takes and answers is in setup.rs, beside its handler.

/// `{ refresh: boolean }` → `EmissaryState`
pub const EMISSARY_GET_STATE: &str = "emissary_getState";
/// `{}` → `{ ok: true, state: EmissaryState } | { ok: false, cancelled: boolean, message: string }`
pub const EMISSARY_INSTALL: &str = "emissary_install";
/// `{}` → `{ success: true }`
pub const EMISSARY_CANCEL: &str = "emissary_cancel";
/// `{}` → `{ success: true }`
pub const EMISSARY_REMOVE: &str = "emissary_remove";
/// To the page: `EmissaryState`.
pub const EMISSARY_STATE_EVENT: &str = "emissary_state";
/// To the page: `{}`. Update Now closed the game (update_watch.rs): the page's Play starts the new version.
pub const EMISSARY_RELAUNCH_EVENT: &str = "emissary_relaunch";
