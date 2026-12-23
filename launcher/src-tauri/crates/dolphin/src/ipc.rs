//! The Dolphin module's channel names (the page's are in dolphin/ipc.ts; the payloads are in
//! `setup.rs`).

pub const DOWNLOAD_DOLPHIN: &str = "downloadDolphin";
pub const CONFIGURE_DOLPHIN: &str = "configureDolphin";
pub const HARD_RESET_DOLPHIN: &str = "hardResetDolphin";
pub const SOFT_RESET_DOLPHIN: &str = "softResetDolphin";
pub const OPEN_DOLPHIN_SETTINGS_FOLDER: &str = "openDolphinSettingsFolder";
pub const GET_DOLPHIN_PATHS: &str = "getDolphinPaths";
/// Settings > Dolphin: moves the game files and the replays into the Brawl Online folder `folder` (main_folder).
pub const MOVE_MAIN_FOLDER: &str = "moveMainFolder";
pub const STORE_PLAY_KEY_FILE: &str = "storePlayKeyFile";
pub const CHECK_PLAY_KEY_EXISTS: &str = "checkPlayKeyExists";
pub const REMOVE_PLAY_KEY_FILE: &str = "removePlayKeyFile";
pub const VIEW_SLP_REPLAY: &str = "viewSlpReplay";
pub const RENDER_HIGHLIGHTS: &str = "renderHighlights";
/// The playback Dolphin's seek bar, the launcher's side (`<comm>.overlay.json`): its colour, the in-game renders.
pub const SET_PLAYBACK_OVERLAY: &str = "setPlaybackOverlay";
pub const CANCEL_RENDER: &str = "cancelRender";
pub const GET_RENDER_JOBS: &str = "getRenderJobs";
pub const FIND_MISSING_DLLS: &str = "findMissingDlls";
pub const PLAY_HIGHLIGHTS: &str = "playHighlights";
pub const GET_PPLUS_VERSIONS: &str = "getPPlusVersions";
pub const PREPARE_PPLUS_RELEASE: &str = "preparePPlusRelease";
pub const REMOVE_PROJECT_PLUS: &str = "removeProjectPlus";
pub const GET_PROJECT_PLUS: &str = "getProjectPlus";
pub const REMOVE_PPLUS_RELEASE: &str = "removePPlusRelease";
/// `bootGame` boots P+ whatever the Play button setting says (an invite, a room, Create room).
pub const LAUNCH_NETPLAY_DOLPHIN: &str = "launchNetplayDolphin";
/// An SD card of another Project+ release is replaced with the launcher's release.
pub const REPLACE_PROJECT_PLUS_CARD: &str = "replaceProjectPlusCard";
/// Closes the netplay Dolphin if it is open without a game (quit_if_idle); `closed`: none is open now.
pub const CLOSE_NETPLAY_IF_IDLE: &str = "closeNetplayIfIdle";
/// The games a search from the game plays (docs/design/game-switch.md §4.6): `ids` mm's ids; empty clears it. `looks`:
/// each one's picture and colour for a game switch's banner (§4.8), by id.
pub const PREPARE_SEARCH_GAMES: &str = "prepareSearchGames";
/// A search's match in a game the running one could not switch to (docs/design/game-switch.md §4.3), or null.
pub const GAME_SWITCH_REQUEST: &str = "gameSwitchRequest";
/// Closes the netplay game for that switch (as for a Brawlback match).
pub const CLOSE_NETPLAY_FOR_SWITCH: &str = "closeNetplayForSwitch";
/// Whether the netplay game's window is the one in front (game-status.json `focused`), or null when it doesn't say.
pub const NETPLAY_FOCUSED: &str = "netplayFocused";
/// A room in the list was clicked while the game may be running (docs/rooms-protocol.md).
pub const JOIN_ROOM_IN_GAME: &str = "joinRoomInGame";
/// Writes the room request a game that is about to start reads once it reaches the menus.
pub const PREPARE_ROOM_LAUNCH: &str = "prepareRoomLaunch";
/// Takes a prepared room request back (Play did not start the game).
pub const CANCEL_ROOM_LAUNCH: &str = "cancelRoomLaunch";
/// The key that opens the chat box, as an expression (ppo_common::chat_key).
pub const GET_CHAT_KEY: &str = "getChatKey";
/// Sets the chat key to the pressed key; `chatKey` is null for a key that can't open chat.
pub const SET_CHAT_KEY: &str = "setChatKey";
pub const INSTALL_ROSETTA: &str = "installRosetta";

/// The event channel (`ipc_dolphinEvent`).
pub const DOLPHIN_EVENT: &str = "dolphin_dolphinEvent";

/// Every handler channel, in the page's ipc.ts order.
pub const CHANNELS: [&str; 35] = [
    DOWNLOAD_DOLPHIN,
    CONFIGURE_DOLPHIN,
    HARD_RESET_DOLPHIN,
    SOFT_RESET_DOLPHIN,
    OPEN_DOLPHIN_SETTINGS_FOLDER,
    GET_DOLPHIN_PATHS,
    MOVE_MAIN_FOLDER,
    STORE_PLAY_KEY_FILE,
    CHECK_PLAY_KEY_EXISTS,
    REMOVE_PLAY_KEY_FILE,
    VIEW_SLP_REPLAY,
    RENDER_HIGHLIGHTS,
    SET_PLAYBACK_OVERLAY,
    CANCEL_RENDER,
    GET_RENDER_JOBS,
    FIND_MISSING_DLLS,
    PLAY_HIGHLIGHTS,
    GET_PPLUS_VERSIONS,
    PREPARE_PPLUS_RELEASE,
    REMOVE_PROJECT_PLUS,
    GET_PROJECT_PLUS,
    REMOVE_PPLUS_RELEASE,
    LAUNCH_NETPLAY_DOLPHIN,
    REPLACE_PROJECT_PLUS_CARD,
    CLOSE_NETPLAY_IF_IDLE,
    PREPARE_SEARCH_GAMES,
    GAME_SWITCH_REQUEST,
    CLOSE_NETPLAY_FOR_SWITCH,
    NETPLAY_FOCUSED,
    JOIN_ROOM_IN_GAME,
    PREPARE_ROOM_LAUNCH,
    CANCEL_ROOM_LAUNCH,
    GET_CHAT_KEY,
    SET_CHAT_KEY,
    INSTALL_ROSETTA,
];
