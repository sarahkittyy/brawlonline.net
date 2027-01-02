//! Settings handed to a running game through files in its online folder.

use super::closing::{from_dolphin, mkdir_p};
use super::{DolphinManager, ManagerResult, LOG};
use ppo_common::input_display::{InputDisplaySettings, INPUT_DISPLAY_REQUEST_FILE};
use ppo_common::node_path;
use ppo_common::product::DOLPHIN_ONLINE_DIR;
use ppo_common::quick_chat::{quick_chat_file_text, QUICK_CHAT_FILE};
use ppo_dolphin_base::input_delay_handoff::{write_input_delay_request, InputDelayChange};
use ppo_dolphin_base::js::json_stringify_value;
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_install::InstallError;
use serde_json::{json, Value};

/// `${file}.${randomUUID()}.tmp` written with `text`, then renamed over `file`.
pub(crate) async fn write_by_rename(file: &str, text: String) -> ManagerResult<()> {
    let tmp = format!("{file}.{}.tmp", uuid::Uuid::new_v4());
    tokio::fs::write(&tmp, text).await.map_err(|err| InstallError::io(&err, "open", &tmp))?;
    ppo_common::node_fs::rename(&tmp, file).await.map_err(InstallError::from)
}

/// `String(x ?? "unchanged")` of a number.
fn or_unchanged(value: Option<f64>) -> String {
    value.map_or_else(|| "unchanged".to_owned(), ppo_common::js::number_to_string)
}

impl DolphinManager {
    /// The Input Delay setting or the offline delay changed: a running netplay Dolphin (Play, a room,
    /// Other Games, Project Punch) takes it from the next frame of its game (input_delay_handoff).
    /// Its Dolphin.ini has it already.
    pub async fn send_input_delay_to_game(&self, change: InputDelayChange) -> ManagerResult<()> {
        if !self.is_netplay_running() {
            return Ok(());
        }
        let dir = self.netplay_online_dir();
        mkdir_p(&dir).await?;
        let req = write_input_delay_request(&dir, change, ppo_dolphin_base::js::date_now()).await.map_err(from_dolphin)?;
        LOG.info(format!(
            "Input delay {}, offline {} sent to the running game (request {})",
            or_unchanged(change.input_delay),
            or_unchanged(change.offline_delay),
            req.id
        ));
        Ok(())
    }

    /// The Input Display setting changed (ppo_common::input_display): a running game (Play, a room, a
    /// replay or a spectated game) moves its box at once. Each one's Dolphin.ini has it already.
    /// The playback Dolphin's is on when Show in replays is.
    pub async fn send_input_display_to_game(&self, input_display: InputDisplaySettings) -> ManagerResult<()> {
        let mut dirs: Vec<(String, InputDisplaySettings)> = Vec::new();
        let (netplay, playback) = {
            let state = self.state();
            (state.netplay_dolphin_instance.is_some(), state.playback_count() > 0)
        };
        if netplay {
            dirs.push((self.netplay_online_dir(), input_display.for_play()));
        }
        if playback {
            let dir = node_path::join(&[self.get_installation(DolphinLaunchType::Playback).user_folder(), DOLPHIN_ONLINE_DIR]);
            dirs.push((dir, input_display.for_replays()));
        }
        futures::future::try_join_all(dirs.into_iter().map(|(dir, input_display)| {
            // `{ version: 1, ...inputDisplay }`
            let mut request = json!({ "version": 1 });
            if let (Some(out), Value::Object(fields)) = (request.as_object_mut(), serde_json::to_value(input_display).unwrap()) {
                out.extend(fields);
            }
            let text = json_stringify_value(&request);
            async move {
                mkdir_p(&dir).await?;
                let file = node_path::join(&[&dir, INPUT_DISPLAY_REQUEST_FILE]);
                write_by_rename(&file, text).await
            }
        }))
        .await?;
        Ok(())
    }

    /// Quick chat's messages (ppo_common::quick_chat) for the game: quick-chat.json in the netplay online
    /// folder, which Play's game and EmissaryRecomp read, and re-read when it changes while they run.
    pub async fn write_quick_chat(&self) -> ManagerResult<()> {
        let dir = self.netplay_online_dir();
        mkdir_p(&dir).await?;
        let file = node_path::join(&[&dir, QUICK_CHAT_FILE]);
        write_by_rename(&file, quick_chat_file_text(&self.0.settings.get_quick_chat())).await
    }

    /// Settings > Appearance > Show Ranking for a running game (core: Online/Ranked.h PollLauncherFile).
    pub async fn send_rank_display_to_game(&self, shown: bool) -> ManagerResult<()> {
        if !self.is_netplay_running() {
            return Ok(());
        }
        let dir = self.netplay_online_dir();
        mkdir_p(&dir).await?;
        let file = node_path::join(&[&dir, "rank-display.json"]);
        write_by_rename(&file, json_stringify_value(&json!({ "version": 1, "shown": shown }))).await
    }

    /// Ranked Opponent changed: rank-display.json's "opponent" (Full / NameOnly / Blind), which a
    /// running game takes within a second (Ranked::PollLauncherFile) from its next stage select.
    pub async fn send_ranked_opponent_to_game(&self, view: &str) -> ManagerResult<()> {
        if !self.is_netplay_running() {
            return Ok(());
        }
        let dir = self.netplay_online_dir();
        mkdir_p(&dir).await?;
        let file = node_path::join(&[&dir, "rank-display.json"]);
        let request = json!({ "version": 1, "opponent": ppo_dolphin_base::config::config::ranked_opponent_ini(view) });
        write_by_rename(&file, json_stringify_value(&request)).await
    }

    /// Waiting Room changed while the game runs: waiting-room.json, which the game takes within a second
    /// (core: Online/GameBridge.h PollLauncherFile) for its next waiting room.
    pub async fn send_waiting_room_to_game(&self, room: ppo_common::waiting_room::WaitingRoomSettings) -> ManagerResult<()> {
        if !self.is_netplay_running() {
            return Ok(());
        }
        let dir = self.netplay_online_dir();
        mkdir_p(&dir).await?;
        let file = node_path::join(&[&dir, "waiting-room.json"]);
        let request = json!({ "version": 1, "cpuLevel": room.ini_level(), "cpuCharacter": room.character });
        write_by_rename(&file, json_stringify_value(&request)).await
    }

    /// Manual Clip Hotkey changed while the game runs: its "Clip Saved" goes by it from the next game.
    pub async fn send_clip_hotkey_to_game(&self, buttons: u32) -> ManagerResult<()> {
        if !self.is_netplay_running() {
            return Ok(());
        }
        let dir = self.netplay_online_dir();
        mkdir_p(&dir).await?;
        let file = node_path::join(&[&dir, "clip-hotkey.json"]);
        let request = json!({ "version": 1, "buttons": buttons });
        write_by_rename(&file, json_stringify_value(&request)).await
    }

    /// The Disable Chat setting changed: chat-settings.json in the netplay online folder, which a
    /// running game (Dolphin or EmissaryRecomp) takes within a second (Online::Chat::PollLauncherFile)
    /// and deletes. Its Dolphin.ini has it already. Written when nothing runs too: the next game reads
    /// the same value from Dolphin.ini anyway.
    pub async fn send_chat_settings_to_game(&self, disable_chat: bool) -> ManagerResult<()> {
        let dir = self.netplay_online_dir();
        mkdir_p(&dir).await?;
        let file = node_path::join(&[&dir, "chat-settings.json"]);
        write_by_rename(&file, json_stringify_value(&json!({ "version": 1, "disabled": disable_chat }))).await
    }
}
