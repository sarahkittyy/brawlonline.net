//! The channels between the page and the spectate client (launcher/src/spectate/ipc.ts). What each takes and
//! answers is in setup.rs, beside its handler.

/// `{ uid }` → `{ list: LiveList }`
pub const SPECTATE_LIST: &str = "spectate_list";
/// `{ uid, stream }` → `{ result: WatchResult }`
pub const SPECTATE_WATCH: &str = "spectate_watch";
/// `{}` → `{ success: true }`
pub const SPECTATE_STOP: &str = "spectate_stop";
/// `{}` → `{ state: SpectateState }`
pub const SPECTATE_GET_STATE: &str = "spectate_getState";
/// `{ on }` → `{ success: true }`
pub const SPECTATE_SET_AUTO_PLAY: &str = "spectate_setAutoPlay";
/// `{ games: string[], modes: LiveMode[] }` → `{ success: true }`
pub const SPECTATE_SET_AUTO_PLAY_GAMES: &str = "spectate_setAutoPlayGames";
/// To the page: `{ state: SpectateState }`
pub const SPECTATE_STATE_CHANGED_EVENT: &str = "spectate_stateChanged";
