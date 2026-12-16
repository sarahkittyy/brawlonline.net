//! The channels between the page and Project Punch (launcher/src/dolphin/project_punch/ipc.ts). What each takes and
//! answers is in setup.rs, beside its handler.

/// `{ refresh }` → `ProjectPunchState`
pub const PROJECT_PUNCH_GET_STATE: &str = "projectPunch_getState";
/// `{}` → `{ ok: true, state } | { ok: false, cancelled, message }`
pub const PROJECT_PUNCH_INSTALL: &str = "projectPunch_install";
/// `{}` → `{ success: true }`
pub const PROJECT_PUNCH_CANCEL: &str = "projectPunch_cancel";
/// `{}` → `{ success: true }`
pub const PROJECT_PUNCH_REMOVE: &str = "projectPunch_remove";
/// `{}` → `{ emissaryFallback? }`
pub const PROJECT_PUNCH_PLAY: &str = "projectPunch_play";
/// To the page: `ProjectPunchState`
pub const PROJECT_PUNCH_STATE: &str = "projectPunch_state";
