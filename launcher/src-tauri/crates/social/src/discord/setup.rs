//! The Discord activity's endpoints.

use super::discord_rpc::{DiscordRpc, DiscordRpcOptions};
use super::ipc::*;
use super::types::*;
use futures::future::BoxFuture;
use ppo_core::Scope;
use ppo_ipc::{IpcError, IpcResult, Registry, Success};
use serde_json::{json, Number, Value};
use std::path::PathBuf;
use std::sync::Arc;

const LOG: Scope = Scope::new("discord");

/// What the playback Dolphin plays (`ReplayPlaybackStatus`): the two fields the activity reads.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackStatus {
    pub state: String,
    pub replay: Option<String>,
}

/// What the Discord activity is set up with from the rest of the launcher.
pub struct DiscordSetup {
    /// `dolphinManager.isNetplayRunning()`
    pub is_netplay_running: Arc<dyn Fn() -> bool + Send + Sync>,
    /// `dolphinManager.runningPlusFamily()`
    pub running_plus_family: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// `dolphinManager.runningOtherGame()`
    pub running_other_game: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// `dolphinManager.netplayOnlineDir()`; its error is the one the endpoint answers with.
    pub netplay_online_dir: Arc<dyn Fn() -> IpcResult<PathBuf> + Send + Sync>,
    /// `dolphinManager.isPlaybackOpen()`
    pub is_playback_open: Arc<dyn Fn() -> bool + Send + Sync>,
    /// `dolphinManager.playbackStatus()`
    pub playback_status: Arc<dyn Fn() -> BoxFuture<'static, IpcResult<Option<PlaybackStatus>>> + Send + Sync>,
    /// `readGameStatus(onlineDir)`: game-status.json when it is `fresh`, else none.
    pub read_game_status: Arc<dyn Fn(PathBuf) -> BoxFuture<'static, Option<Value>> + Send + Sync>,
    /// `readReplayHeader(file)` (ppo-replays): the header's stage, build and players, or the
    /// error's message.
    pub read_replay_header: Arc<dyn Fn(String) -> BoxFuture<'static, Result<DiscordReplay, String>> + Send + Sync>,
    /// The client's options (tests); none: the Discord app's own pipes.
    pub rpc: Option<DiscordRpcOptions>,
}

/// `typeof v === "number" && Number.isFinite(v) ? v : null` (a JSON number is finite).
fn num(v: Option<&Value>) -> Option<Number> {
    v?.as_number().cloned()
}

fn string(v: Option<&Value>) -> Option<String> {
    v?.as_str().map(str::to_owned)
}

/// game-status.json's `game` (the replay's INFO JSON Dolphin starts the game with), checked.
/// An error is the `TypeError` for a player that is `null` (`p.port` of null); every other wrong
/// value is replaced by a default.
pub fn read_status_game(raw: Option<&Value>) -> IpcResult<Option<DiscordGame>> {
    let Some(g) = raw.filter(|raw| raw.is_object() || raw.is_array()) else {
        return Ok(None);
    };
    let Some(players) = g.get("players").and_then(Value::as_array) else {
        return Ok(None);
    };
    let zero = || Number::from(0);
    let players = players
        .iter()
        .map(|p| {
            if p.is_null() {
                return Err(IpcError::named("TypeError", "Cannot read properties of null (reading 'port')"));
            }
            Ok(DiscordGamePlayer {
                port: num(p.get("port")).unwrap_or_else(zero),
                uid: string(p.get("uid")).unwrap_or_default(),
                display_name: string(p.get("displayName")).unwrap_or_default(),
                connect_code: string(p.get("connectCode")).unwrap_or_default(),
                character_id: num(p.get("characterId")).unwrap_or_else(|| Number::from(-1)),
                team_id: num(p.get("teamId")),
            })
        })
        .collect::<IpcResult<Vec<_>>>()?;
    Ok(Some(DiscordGame {
        mode: string(g.get("mode")).unwrap_or_else(|| "unknown".to_owned()),
        game_index: num(g.get("gameIndex")).unwrap_or_else(zero),
        stage_id: num(g.get("stageId")),
        is_teams: g.get("isTeams") == Some(&Value::Bool(true)),
        start_time: string(g.get("startTime")),
        players,
        own_port: num(g.get("recorder").and_then(|r| r.get("port"))),
    }))
}

/// Registers the two endpoints. The client it returns is to be closed when the app quits
/// (`app.on("will-quit", () => rpc.close())`).
pub fn setup(registry: &mut Registry, mut deps: DiscordSetup) -> DiscordRpc {
    let rpc = DiscordRpc::new(DISCORD_APPLICATION_ID, deps.rpc.take().unwrap_or_default());

    let setter = rpc.clone();
    // `async ({ activity }) => { rpc.setActivity(activity); ... }`: the page's value as it came (V8's
    // destructuring errors for no payload and null); what wireActivity then makes of it, and throws,
    // is the client's.
    registry.handle_wire(DISCORD_SET_ACTIVITY, move |wire: Value| {
        let rpc = setter.clone();
        async move {
            rpc.set_activity(ppo_common::js_payload::destructure(&ppo_common::js_payload::of(&wire), "activity")?);
            Ok(Success::OK)
        }
    });

    // The replay the playback Dolphin plays: its header, read once per file.
    let replay_cache: Arc<tokio::sync::Mutex<(Option<String>, Option<DiscordReplay>)>> = Arc::default();
    let deps = Arc::new(deps);
    registry.handle(DISCORD_GAME_STATE, move |_: Value| {
        let (deps, replay_cache) = (deps.clone(), replay_cache.clone());
        async move {
            let netplay_open = (deps.is_netplay_running)();
            // A game with P+'s online plugin (vBrawl, Cobalt, REX...) plays the online flow and writes game-status.json:
            // its rooms and sets show as P+'s do, with its name. Only a game without the plugin is one of Other Games.
            let plugin_game = if netplay_open { (deps.running_plus_family)() } else { None };
            let plugin = plugin_game.as_deref().is_some_and(|g| !g.is_empty());
            let game_name = (deps.running_other_game)();
            let other_game = if plugin { None } else { game_name.clone() };
            let mut screen = Value::Null;
            let mut scene = None;
            let mut game = None;
            if netplay_open && other_game.as_deref().is_none_or(str::is_empty) {
                if let Some(status) = (deps.read_game_status)((deps.netplay_online_dir)()?).await {
                    screen = status.get("screen").cloned().unwrap_or(Value::Null);
                    scene = string(status.get("scene")).filter(|s| !s.is_empty());
                    game = read_status_game(status.get("game"))?;
                }
            }
            let playback_open = (deps.is_playback_open)();
            let status = if playback_open { (deps.playback_status)().await? } else { None };
            let replay = match status {
                Some(PlaybackStatus { state, replay: Some(file) }) if state == "playing" && !file.is_empty() => {
                    let mut cache = replay_cache.lock().await;
                    if cache.0.as_deref() != Some(&file) {
                        *cache = (Some(file.clone()), None);
                        match (deps.read_replay_header)(file).await {
                            Ok(replay) => cache.1 = Some(replay),
                            Err(message) => LOG.info(format!("No replay header for the activity: {message}")),
                        }
                    }
                    cache.1.clone()
                }
                _ => None,
            };
            let state = DiscordGameState {
                netplay_open,
                other_game,
                screen,
                scene,
                game,
                online_game_name: if plugin { game_name } else { None },
                online_game: plugin_game,
                playback_open,
                replay,
            };
            Ok(json!({ "state": state }))
        }
    });
    rpc
}
