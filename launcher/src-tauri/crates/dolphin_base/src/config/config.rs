//! The settings the launcher keeps in Dolphin's INI files (Dolphin.ini's `[Online]`, the game
//! folders, the default ISO, the chat key).

use super::ini_file::IniFile;
use crate::from_others::{
    input_delay_for_game, normalize_input_delay_text, InputDisplaySettings, DEFAULT_CHAT_KEY, DOLPHIN_INI_SECTION,
};
use crate::js::{number_to_string, JsNumber};
use serde::{Deserialize, Serialize};
use ppo_common::manual_port::ManualPortSettings;
use ppo_common::node_error::NodeError;
use ppo_common::waiting_room::WaitingRoomSettings;

/// Settings the launcher and Dolphin keep in sync (Slippi's replay settings, and the input delay).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedDolphinSettings {
    pub replay_path: String,
    pub enable_netplay_replays: bool,
    pub enable_monthly_subfolders: bool,
    /// `[Online] InputDelay` as the game takes it (ppo_common::input_delay): a profile or frames, never Match Offline.
    pub input_delay: JsNumber,
    /// The game's music (`[Online] Music`; off applies P+'s Music Off code).
    pub enable_music: bool,
    /// No chat window in the game (`[Online] DisableChat`).
    pub disable_chat: bool,
    /// Potato mode: matches draw less (`[Online] PotatoMode`, docs/game-code.md).
    pub potato_mode: bool,
    /// No screen shake in the picture (`[Online] DisableScreenShake`, docs/game-code.md).
    pub disable_screen_shake: bool,
    /// Red flash on a missed L-cancel (`[Online] RedFlashLCancel`, docs/game-code.md).
    pub red_flash_l_cancel: bool,
    /// "Show my games on the Spectate tab" (`[Online] StreamGames`, docs/design/spectating.md).
    pub enable_stream_games: bool,
    /// "Network for online games" (`[Online] ForceLanIP` and `LanIP`): "" = automatic, else
    /// "a.b.c.d/prefix". Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub netplay_network: Option<String>,
    /// "Manual Port Forward" (`[Online] ForceNetplayPort` and `NetplayPort`; ppo_common::manual_port). Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_port_forward: Option<ManualPortSettings>,
    /// The Project+ release on the card (`[Online] PPlusRelease`): replays record it. Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pplus_release: Option<String>,
    /// The input display (`[Online] InputDisplay`, `InputDisplayX/Y/Width`; ppo_common::input_display). Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_display: Option<InputDisplaySettings>,
    /// "Show Ranking": off, the Ranked CSS shows no rating at the top (`[Online] ShowRank`). Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_rank: Option<bool>,
    /// "Ranked Opponent": the launcher's "full", "nameOnly" or "blind" (`[Online] RankedOpponent`, as
    /// ranked_opponent_ini writes it). Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranked_opponent: Option<String>,
    /// Manual Clip Hotkey (Settings > Clips): its GameCube buttons, 0 when off (`[Online] ClipHotkey`;
    /// a saved game says "Clip Saved" on a press). Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_hotkey: Option<JsNumber>,
    /// The offline input delay's frames (`[Online] OfflineInputDelay`, 0-9; ppo_common::input_delay's
    /// offline delay frames): what offline play adds to this PC's controllers. Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline_input_delay: Option<JsNumber>,
}

/// `Partial<SyncedDolphinSettings>`: what `setOnlineSettings` and `updateSettings` take.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartialSyncedDolphinSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_netplay_replays: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_monthly_subfolders: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_delay: Option<JsNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_music: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disable_chat: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub potato_mode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disable_screen_shake: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub red_flash_l_cancel: Option<bool>,
    /// Pause Behavior: Hold (`[Online] HoldToPause`, docs/game-code.md): this player pauses on a held START.
    /// Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_to_pause: Option<bool>,
    /// Results Screen (`[Online] ResultsScreen`, docs/game-code.md): Brawl's results screen after this player's
    /// online matches. Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub results_screen: Option<bool>,
    /// "Waiting Room" (`[Online] WaitingRoomCpuLevel` and `WaitingRoomCpuCharacter`; ppo_common::waiting_room).
    /// Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_room: Option<WaitingRoomSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_stream_games: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub netplay_network: Option<String>,
    /// "Manual Port Forward" (`[Online] ForceNetplayPort` and `NetplayPort`; ppo_common::manual_port). Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_port_forward: Option<ManualPortSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pplus_release: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_display: Option<InputDisplaySettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_rank: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranked_opponent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_hotkey: Option<JsNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline_input_delay: Option<JsNumber>,
    /// Background Audio (`[DSP] BackgroundAudio`, Dolphin's own section): the game heard while its window is not in
    /// focus. Written only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_audio: Option<bool>,
}

pub async fn add_game_path(ini_file: &mut IniFile, game_dir: &str) -> Result<(), NodeError> {
    let general_section = ini_file.get_or_create_section("General");
    let num_paths = general_section.get("ISOPaths", "0");
    general_section.set("ISOPaths", if num_paths != "0" { &num_paths } else { "1" });
    general_section.set("ISOPath0", game_dir);
    ini_file.save().await
}

/// P+'s launcher DOL boots Dolphin's default ISO after applying its Gecko codes.
pub async fn set_default_iso(ini_file: &mut IniFile, iso_path: &str) -> Result<(), NodeError> {
    let core_section = ini_file.get_or_create_section("Core");
    if core_section.get("DefaultISO", "") != iso_path {
        core_section.set("DefaultISO", iso_path);
        ini_file.save().await?;
    }
    Ok(())
}

/// Writes the synced settings with Slippi mainline's key names (`ReplayDir`,
/// `SaveReplays`, `ReplayMonthlyFolders`) into our own section of Dolphin.ini.
pub async fn set_online_settings(ini_file: &mut IniFile, options: &PartialSyncedDolphinSettings) -> Result<(), NodeError> {
    let section = ini_file.get_or_create_section(DOLPHIN_INI_SECTION);

    if let Some(replay_path) = &options.replay_path {
        section.set("ReplayDir", replay_path);
    }
    if let Some(value) = options.enable_netplay_replays {
        section.set("SaveReplays", convert_boolean_to_ini_val(value));
    }
    if let Some(value) = options.enable_monthly_subfolders {
        section.set("ReplayMonthlyFolders", convert_boolean_to_ini_val(value));
    }
    if let Some(input_delay) = options.input_delay {
        // Match Offline (only the launcher knows it) as Dolphin's frames, should it ever get here unresolved.
        section.set("InputDelay", &input_delay_for_game(input_delay.0, false).to_string());
    }
    if let Some(offline_input_delay) = options.offline_input_delay {
        // Math.min(9, Math.max(0, Math.trunc(x) || 0))
        let truncated = offline_input_delay.0.trunc();
        let frames = if truncated.is_nan() { 0.0 } else { truncated }.clamp(0.0, 9.0);
        section.set("OfflineInputDelay", &number_to_string(frames));
    }
    if let Some(value) = options.enable_music {
        section.set("Music", convert_boolean_to_ini_val(value));
    }
    if let Some(value) = options.disable_chat {
        section.set("DisableChat", convert_boolean_to_ini_val(value));
    }
    if let Some(value) = options.potato_mode {
        section.set("PotatoMode", convert_boolean_to_ini_val(value));
    }
    if let Some(value) = options.disable_screen_shake {
        section.set("DisableScreenShake", convert_boolean_to_ini_val(value));
    }
    if let Some(value) = options.red_flash_l_cancel {
        section.set("RedFlashLCancel", convert_boolean_to_ini_val(value));
    }
    if let Some(value) = options.hold_to_pause {
        section.set("HoldToPause", convert_boolean_to_ini_val(value));
    }
    if let Some(value) = options.results_screen {
        section.set("ResultsScreen", convert_boolean_to_ini_val(value));
    }
    if let Some(room) = options.waiting_room {
        section.set("WaitingRoomCpuLevel", &room.ini_level().to_string());
        section.set("WaitingRoomCpuCharacter", &room.character.to_string());
    }
    if let Some(value) = options.enable_stream_games {
        section.set("StreamGames", convert_boolean_to_ini_val(value));
    }
    if let Some(pplus_release) = &options.pplus_release {
        section.set("PPlusRelease", pplus_release);
    }
    if let Some(input_display) = &options.input_display {
        section.set("InputDisplay", convert_boolean_to_ini_val(input_display.enabled));
        section.set("InputDisplayX", &number_to_string(input_display.x.0));
        section.set("InputDisplayY", &number_to_string(input_display.y.0));
        section.set("InputDisplayWidth", &number_to_string(input_display.width.0));
    }
    if let Some(value) = options.show_rank {
        section.set("ShowRank", convert_boolean_to_ini_val(value));
    }
    if let Some(value) = &options.ranked_opponent {
        section.set("RankedOpponent", ranked_opponent_ini(value));
    }
    if let Some(clip_hotkey) = options.clip_hotkey {
        section.set("ClipHotkey", &number_to_string(clip_hotkey.0));
    }
    match options.netplay_network.as_deref() {
        Some(network) if !network.is_empty() => {
            section.set("ForceLanIP", "True");
            section.set("LanIP", network);
        }
        Some(_) if section.get("LanIP", "").contains('/') => {
            // Automatic: undo the launcher's own choice, not a Force LAN IP set by hand (no prefix).
            section.set("ForceLanIP", "False");
            section.set("LanIP", "");
        }
        _ => {}
    }
    if let Some(ManualPortSettings { enabled, port }) = options.manual_port_forward {
        let port = port.to_string();
        if enabled {
            section.set("ForceNetplayPort", "True");
            section.set("NetplayPort", &port);
        } else if section.get("NetplayPort", "") == port {
            // Undoes the launcher's own choice, not a port set by hand.
            section.set("ForceNetplayPort", "False");
        }
    }
    if let Some(value) = options.background_audio {
        ini_file.get_or_create_section("DSP").set("BackgroundAudio", convert_boolean_to_ini_val(value));
    }

    ini_file.save().await
}

/// `default_root_slp_path`: the default settings' `rootSlpPath`
/// (the default replay folder), the answer's `replayPath` when the file has no `ReplayDir`.
///
/// (Takes the file to change it: a file without `[Online]` gets the section.)
/// The launcher's "Ranked Opponent" ("full", "nameOnly", "blind") as the game reads it (`[Online]
/// RankedOpponent` and rank-display.json's "opponent": core Ranked::GetOpponentView); anything else is Full.
pub fn ranked_opponent_ini(value: &str) -> &'static str {
    match value {
        "nameOnly" => "NameOnly",
        "blind" => "Blind",
        _ => "Full",
    }
}

pub fn get_online_settings(ini_file: &mut IniFile, default_root_slp_path: &str) -> SyncedDolphinSettings {
    let section = ini_file.get_or_create_section(DOLPHIN_INI_SECTION);

    let replay_path = section.get("ReplayDir", default_root_slp_path);
    let enable_netplay_replays = section.get("SaveReplays", "True") == "True";
    let enable_monthly_subfolders = section.get("ReplayMonthlyFolders", "True") == "True";
    let input_delay = normalize_input_delay_text(&section.get("InputDelay", "0"));
    let enable_music = section.get("Music", "True") == "True";
    let disable_chat = section.get("DisableChat", "False") == "True";
    let potato_mode = section.get("PotatoMode", "False") == "True";
    let disable_screen_shake = section.get("DisableScreenShake", "False") == "True";
    let red_flash_l_cancel = section.get("RedFlashLCancel", "False") == "True";
    let enable_stream_games = section.get("StreamGames", "True") == "True";

    SyncedDolphinSettings {
        replay_path,
        enable_netplay_replays,
        enable_monthly_subfolders,
        input_delay: JsNumber::from(input_delay),
        enable_music,
        disable_chat,
        potato_mode,
        disable_screen_shake,
        red_flash_l_cancel,
        enable_stream_games,
        netplay_network: None,
        manual_port_forward: None,
        pplus_release: None,
        input_display: None,
        show_rank: None,
        ranked_opponent: None,
        clip_hotkey: None,
        offline_input_delay: None,
    }
}

/// Hotkeys.ini's key for the chat hotkey (Dolphin's HotkeyManager: group "General").
const CHAT_HOTKEY: &str = "General/Activate NetPlay Chat";

/// The key that opens the chat box (ppo_common::chat_key): `[Online] ChatKey` when the launcher set
/// it, else Hotkeys.ini's binding (set in Dolphin's Hotkey Settings), else Dolphin's default.
pub fn get_chat_key(dolphin_ini: &IniFile, hotkeys_ini: &IniFile) -> String {
    let chat_key = dolphin_ini.get_section(DOLPHIN_INI_SECTION).map(|s| s.get("ChatKey", "")).unwrap_or_default();
    if !chat_key.is_empty() {
        return chat_key;
    }
    match hotkeys_ini.get_section("Hotkeys") {
        Some(hotkeys) if hotkeys.exists(CHAT_HOTKEY) => hotkeys.get(CHAT_HOTKEY, ""),
        _ => DEFAULT_CHAT_KEY.to_string(),
    }
}

pub async fn set_chat_key(dolphin_ini: &mut IniFile, expression: &str) -> Result<(), NodeError> {
    dolphin_ini.get_or_create_section(DOLPHIN_INI_SECTION).set("ChatKey", expression);
    dolphin_ini.save().await
}

fn convert_boolean_to_ini_val(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}
