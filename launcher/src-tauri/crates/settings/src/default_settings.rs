//! The settings' defaults (`defaultAppSettings`).

use ppo_common::fs_stat::PathStat as _;
use crate::types::{AccountData, AppSettings, PlayProjectPlusWith, SettingsSchema};
use ppo_common::input_delay::INPUT_DELAY_NORMAL;
use ppo_common::input_display::DEFAULT_INPUT_DISPLAY;
use ppo_common::manual_port::DEFAULT_MANUAL_PORT;
use ppo_common::waiting_room::DEFAULT_WAITING_ROOM;
use ppo_common::product::{LEGACY_PRODUCT_NAMES, PRODUCT_NAME};
use ppo_common::quick_chat::DEFAULT_QUICK_CHAT;
use ppo_core::{AppInfo, Platform, Scope};
use ppo_dolphin_base::node_path;
use std::path::Path;

const LOG: Scope = Scope::new("");

/// `getDefaultRootSlpPath()`: "Brawl Online" in Documents on Windows, in the home folder elsewhere.
///
/// (Where Windows has no Documents folder, `AppInfo` has an empty path for it.)
fn get_default_root_slp_path(app: &AppInfo) -> String {
    let mut root = app.paths.home.to_string_lossy().into_owned();
    if app.platform == Platform::Windows {
        if app.paths.documents.as_os_str().is_empty() {
            // there are rare cases where documents isn't defined so just use home instead
            LOG.error("Couldn't get the documents path");
        } else {
            root = app.paths.documents.to_string_lossy().into_owned();
        }
    }
    let current = node_path::join(&[&root, PRODUCT_NAME]);
    // Defaults are not persisted (SettingsManager merges them at read time), so a renamed product
    // would point existing profiles at a new, empty folder. Keep a folder from an earlier name.
    if !Path::new(&current).fs_exists() {
        let legacy = LEGACY_PRODUCT_NAMES.iter().map(|name| node_path::join(&[&root, name])).find(|p| Path::new(p).fs_exists());
        if let Some(legacy) = legacy {
            return legacy;
        }
    }
    current
}

/// `defaultAppSettings`. The SettingsManager makes it once and keeps it (the replay folder's default
/// looks at the disk).
pub fn default_app_settings(app: &AppInfo) -> AppSettings {
    default_app_settings_at(get_default_root_slp_path(app))
}

/// [`default_app_settings`] with the default replay folder given.
pub fn default_app_settings_at(root_slp_path: String) -> AppSettings {
    AppSettings {
        accounts: AccountData { active_id: None, list: Vec::new() },
        settings: SettingsSchema {
            iso_path: None,
            root_slp_path,
            enable_netplay_replays: true,
            use_monthly_subfolders: true,
            extra_slp_paths: Vec::new(),
            launch_game_on_play: true,
            play_project_plus_with: PlayProjectPlusWith::Dolphin,
            online_game: "pplus".into(),
            emissary_auto_update: true,
            brawlback_crossplay: true,
            hide_brawlback_on_home: false,
            how_to_play_asked: false,
            brawlback_delay: None,
            brawlback_buffer: None,
            brawlback_max_ping: 150.0,
            input_delay: f64::from(INPUT_DELAY_NORMAL),
            offline_input_delay: true,
            last_online_input_delay: None,
            match_offline_split: false,
            enable_music: true,
            background_audio: true,
            disable_chat: false,
            quick_chat: DEFAULT_QUICK_CHAT.iter().map(|m| m.to_string()).collect(),
            potato_mode: false,
            disable_screen_shake: false,
            red_flash_l_cancel: false,
            hold_to_pause: false,
            results_screen: false,
            waiting_room: DEFAULT_WAITING_ROOM,
            ranked_opponent: "full".to_string(),
            enable_stream_games: true,
            netplay_network: String::new(),
            manual_port_forward: DEFAULT_MANUAL_PORT,
            close_dolphin_after_spectating: true,
            save_spectated_games: true,
            input_display: DEFAULT_INPUT_DISPLAY,
            clip_on_lrz: true,
            clip_hotkeys: Vec::new(),
            disable_highlight_detection: false,
            clips_folder: None,
            clip_resolution: 720.0,
            favorite_highlights: Vec::new(),
            favorite_replays: Vec::new(),
            manual_clips: Vec::new(),
            removed_hotkey_clips: Vec::new(),
            auto_update_launcher: true,
            hardware_acceleration: true,
            netplay_dolphin_path: None,
            playback_dolphin_path: None,
            game_files_folder: None,
            main_folder: None,
            enable_rank_display: true,
            notification_sounds: true,
            notification_volume: 15.0,
            interface_zoom: 100.0,
            theme_color: None,
            launcher_font: "game".into(),
            disable_animations: false,
            discord_activity: true,
            discord_show_players: true,
            discord_buttons: false,
        },
        mod_builds: None,
        mods_controller: None,
        mod_room_games: None,
        mods_hash_version: None,
        previous_version: None,
        pending_update_version: None,
        last_run_version: None,
        changelog_pending: None,
        changelog_seen_at: None,
        renderer_storage_moved: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{golden, scratch};
    use ppo_core::log::Level;

    /// default_settings.json: the recorded `defaultAppSettings` with the product's folder there, an
    /// earlier name's, both, neither, and without a Documents folder. `<root>` stands for the scratch
    /// folder.
    #[test]
    fn default_settings_golden() {
        if !cfg!(windows) {
            // The golden file was recorded on Windows (Documents, backslashes).
            return;
        }
        let _log = crate::test_support::log_lock();
        let golden = golden("default_settings.json");
        let cases = golden["cases"].as_array().unwrap();
        assert!(cases.len() >= 5);
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let root = scratch("defaults");
            let home = root.join("home");
            let documents = home.join("Documents");
            std::fs::create_dir_all(&documents).unwrap();
            for folder in case["folders"].as_array().unwrap() {
                std::fs::create_dir_all(root.join(folder.as_str().unwrap())).unwrap();
            }
            let mut app = AppInfo::for_tests(&root);
            app.platform = Platform::Windows;
            app.paths.home = home;
            app.paths.documents = if case["documents"].as_bool().unwrap() { documents } else { Default::default() };

            let captured = ppo_core::log::capture();
            let made = default_app_settings(&app);
            // (The log's sink is the process's: other tests' lines are left out.)
            let logged: Vec<String> =
                captured.take().into_iter().filter(|l| l.level == Level::Error && l.scope.is_empty() && l.text.contains("documents")).map(|l| l.text).collect();

            let root_in_json = serde_json::to_string(&root.to_string_lossy()).unwrap();
            let text = serde_json::to_string(&made).unwrap().replace(root_in_json.trim_matches('"'), "<root>");
            assert_eq!(text, case["json"].as_str().unwrap(), "{name}");
            let expected_log: Vec<String> = case["errors"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_owned()).collect();
            assert_eq!(logged, expected_log, "{name}");
            let _ = std::fs::remove_dir_all(&root);
        }
    }
}
