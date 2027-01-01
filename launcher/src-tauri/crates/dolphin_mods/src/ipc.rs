//! The channels between the page and the mods manager (the page's side is
//! launcher/src/dolphin/mods/ipc.ts). What each takes and answers is in setup.rs, beside its handler.

/// `{}` → `ModsState`
pub const MODS_GET_STATE: &str = "mods_getState";
/// `{ input: ModBuildInput }` → `{ build }`
pub const MODS_ADD_BUILD: &str = "mods_addBuild";
/// `{ id, input: Partial<ModBuildInput> }` → `{ build }`
pub const MODS_UPDATE_BUILD: &str = "mods_updateBuild";
/// `{ id }` → `{ success: true }`
pub const MODS_REMOVE_BUILD: &str = "mods_removeBuild";
/// `{ id }` → `{ build }`
pub const MODS_HASH_BUILD: &str = "mods_hashBuild";
/// `{ folder }` → `{ parts: ModFolderParts }`
pub const MODS_INSPECT_FOLDER: &str = "mods_inspectFolder";
/// `ModsHostOptions` → `{ success: true }`
pub const MODS_HOST: &str = "mods_host";
/// `{ uid?, key, game: ModEventGame }` → `ModsHostSetResult`
pub const MODS_HOST_SET: &str = "mods_hostSet";
/// `{ build: ModRoomBuild }` → `{ success: true }`
pub const MODS_CHECK_GAMES: &str = "mods_checkGames";
/// `{ id }` → `ModEventGame`
pub const MODS_EVENT_GAME: &str = "mods_eventGame";
/// `{ buildId }` → `{ success: true }`
pub const MODS_PLAY_OFFLINE: &str = "mods_playOffline";
/// `ModsJoinOptions` → `ModsJoinResult`
pub const MODS_JOIN: &str = "mods_join";
/// `{ id }` → `{ build: { id, name } | null }`: whether a game is a supported mod of Project+
/// (its card is read, nothing starts).
pub const MODS_ONLINE_BUILD_OF: &str = "mods_onlineBuildOf";
/// `{ id }` → `PlusFamilyLaunchResult`
pub const MODS_PLAY_ONLINE: &str = "mods_playOnline";
/// `{ gameId }` → `OnlineGameLaunchResult`: Play of the game the client is switched to, by mm's id.
pub const MODS_PLAY_ONLINE_GAME: &str = "mods_playOnlineGame";
/// `{ gameId }` → `{ has }`
pub const MODS_HAS_ONLINE_GAME: &str = "mods_hasOnlineGame";
/// `ModsJoinByCodeOptions` → `ModsJoinByCodeResult`
pub const MODS_JOIN_BY_CODE: &str = "mods_joinByCode";
/// `{ roomHash, buildId }` → `{ success: true }`
pub const MODS_SET_ROOM_GAME: &str = "mods_setRoomGame";
/// `ModsRoomCardsOptions` → `{ checks }`
pub const MODS_CHECK_ROOM_CARDS: &str = "mods_checkRoomCards";
/// `{ request: ModRoomRequest }` → `{ success: true }`
pub const MODS_REQUEST: &str = "mods_request";
/// `{ controller }` → `{ success: true }`
pub const MODS_SET_CONTROLLER: &str = "mods_setController";
/// `{}` → `{ success: true }`
pub const MODS_REFRESH_CONTROLLERS: &str = "mods_refreshControllers";
/// `{}` → `{ success: true }`
pub const MODS_DISMISS_ERROR: &str = "mods_dismissError";
/// `{}` → `{ success: true }`
pub const MODS_CONFIGURE_CONTROLLERS: &str = "mods_configureControllers";
/// `{ id }` → `ModBuildFiles`
pub const MODS_CHECK_FILES: &str = "mods_checkFiles";
/// `{ sdPath, discPath }` → `{ sets: CardCodeset[] }`
pub const MODS_CARD_CODESETS: &str = "mods_cardCodesets";
/// `{ id }` → `{ save: ModSaveInfo | null }`
pub const MODS_SAVE_INFO: &str = "mods_saveInfo";
/// `{ id, source }` → `ModSaveImportResult`
pub const MODS_IMPORT_SAVE: &str = "mods_importSave";
/// `{ id }` → `{ success: true }`
pub const MODS_OPEN_SAVE_FOLDER: &str = "mods_openSaveFolder";
/// `{ id }` → `{ codes, lists }`
pub const MODS_CODE_LISTS: &str = "mods_codeLists";
/// `{ id, codes }` → `{ codes }`
pub const MODS_SET_CODES: &str = "mods_setCodes";
/// `{ id }` → `{ codes: ModCode[] }`
pub const MODS_DATABASE_CODES: &str = "mods_databaseCodes";
/// To the page: `ModsEvent`
pub const MODS_EVENT: &str = "mods_event";

/// Every channel the page invokes, in the order of the page's ipc.ts.
pub const CHANNELS: [&str; 32] = [
    MODS_GET_STATE,
    MODS_ADD_BUILD,
    MODS_UPDATE_BUILD,
    MODS_REMOVE_BUILD,
    MODS_HASH_BUILD,
    MODS_INSPECT_FOLDER,
    MODS_HOST,
    MODS_HOST_SET,
    MODS_CHECK_GAMES,
    MODS_EVENT_GAME,
    MODS_PLAY_OFFLINE,
    MODS_JOIN,
    MODS_ONLINE_BUILD_OF,
    MODS_PLAY_ONLINE,
    MODS_PLAY_ONLINE_GAME,
    MODS_HAS_ONLINE_GAME,
    MODS_JOIN_BY_CODE,
    MODS_SET_ROOM_GAME,
    MODS_CHECK_ROOM_CARDS,
    MODS_REQUEST,
    MODS_SET_CONTROLLER,
    MODS_REFRESH_CONTROLLERS,
    MODS_DISMISS_ERROR,
    MODS_CONFIGURE_CONTROLLERS,
    MODS_CHECK_FILES,
    MODS_CARD_CODESETS,
    MODS_SAVE_INFO,
    MODS_IMPORT_SAVE,
    MODS_OPEN_SAVE_FOLDER,
    MODS_CODE_LISTS,
    MODS_SET_CODES,
    MODS_DATABASE_CODES,
];
