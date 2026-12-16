//! The channels between the page and the Brawlback manager (launcher/src/dolphin/brawlback/ipc.ts). What each takes and answers is in
//! setup.rs, beside its handler.

/// `{}` → `BrawlbackState`
pub const BRAWLBACK_GET_STATE: &str = "brawlback_getState";
/// `{ mode: "sign-in" | "sign-up" }` → `{ ok: true, state } | { ok: false, cancelled, message }`
pub const BRAWLBACK_CONNECT: &str = "brawlback_connect";
/// `{}` → `{ success: true }`
pub const BRAWLBACK_CANCEL_CONNECT: &str = "brawlback_cancelConnect";
/// `{}` → `{ success: true }`
pub const BRAWLBACK_DISCONNECT: &str = "brawlback_disconnect";
/// `{}` → `{ success: true }`
pub const BRAWLBACK_SET_UP: &str = "brawlback_setUp";
/// `{}` → `{ success: true }`
pub const BRAWLBACK_CANCEL_JOB: &str = "brawlback_cancelJob";
/// `{}` → `{ success: true }`
pub const BRAWLBACK_REMOVE: &str = "brawlback_remove";
/// `{ watching }` → `{ success: true }`
pub const BRAWLBACK_WATCH_ROOMS: &str = "brawlback_watchRooms";
/// `{ id, password }` → `{ ok: true } | { ok: false, message }`
pub const BRAWLBACK_JOIN_ROOM: &str = "brawlback_joinRoom";
/// `{}` → `{ success: true }`
pub const BRAWLBACK_LEAVE_ROOM: &str = "brawlback_leaveRoom";
/// To the page: `BrawlbackState`
pub const BRAWLBACK_STATE: &str = "brawlback_state";
