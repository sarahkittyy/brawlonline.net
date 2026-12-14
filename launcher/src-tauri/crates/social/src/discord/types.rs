//! social/discord/types.ts.
//!
//! The player's Discord activity (Settings > Social): the renderer builds it from what the launcher
//! knows (renderer/lib/discord), the main process sends it to the Discord app on this computer
//! (discord_rpc.rs). Discord shows it as "Brawl Online", the name of the Discord application below.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Number, Value};

/// A number of the page's: the bridge writes `NaN`, the infinities and `-0` as tagged objects
/// (`{ "$ppo": "number", "v": "NaN" }`). Anything else is no number.
fn number_of(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return Some(n);
    }
    if v.get(ppo_ipc::js::TAG)?.as_str()? != "number" {
        return None;
    }
    match v.get("v")?.as_str()? {
        "NaN" => Some(f64::NAN),
        "Infinity" => Some(f64::INFINITY),
        "-Infinity" => Some(f64::NEG_INFINITY),
        "-0" => Some(-0.0),
        _ => None,
    }
}

fn number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    Ok(number_of(&Value::deserialize(deserializer)?))
}

fn party<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<DiscordParty>, D::Error> {
    let v = Value::deserialize(deserializer)?;
    let field = |key: &str| v.get(key).and_then(number_of);
    Ok(field("size").zip(field("max")).map(|(size, max)| DiscordParty { size, max }))
}

/// The Discord application whose name ("Brawl Online") the activity shows under.
pub const DISCORD_APPLICATION_ID: &str = "1574665391597162608";

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordActivity {
    /// The first line under "Brawl Online" (Ranked · vs Peachy); the member list shows it too.
    #[serde(default)]
    pub details: Option<String>,
    /// The second line (Game 2 · 1 - 0).
    #[serde(default)]
    pub state: Option<String>,
    /// What the timer counts from (Unix ms).
    #[serde(default, deserialize_with = "number")]
    pub started_at: Option<f64>,
    /// The big picture: an image URL. (The page always gives one; without it the frame has none.)
    #[serde(default)]
    pub large_image: Option<String>,
    /// Its hover text (the stage).
    #[serde(default)]
    pub large_text: Option<String>,
    /// The small picture: an image URL.
    #[serde(default)]
    pub small_image: Option<String>,
    #[serde(default)]
    pub small_text: Option<String>,
    /// "(3 of 4)" after the second line.
    #[serde(default, deserialize_with = "party")]
    pub party: Option<DiscordParty>,
    /// Up to 2 buttons, each a web link.
    #[serde(default)]
    pub buttons: Option<Vec<DiscordButton>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiscordParty {
    pub size: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DiscordButton {
    pub label: String,
    pub url: String,
}

/// A player of the game being played, from game-status.json's `game` (the replay's INFO).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordGamePlayer {
    pub port: Number,
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
    pub character_id: Number,
    pub team_id: Option<Number>,
}

/// The online game Dolphin is in the middle of (game-status.json `game`, only while it is played).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordGame {
    pub mode: String,
    pub game_index: Number,
    pub stage_id: Option<Number>,
    pub is_teams: bool,
    pub start_time: Option<String>,
    pub players: Vec<DiscordGamePlayer>,
    /// The player's own port (1-4).
    pub own_port: Option<Number>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordReplayPlayer {
    pub display_name: String,
    pub character_id: Number,
    pub team_id: Option<Number>,
}

/// A replay the playback Dolphin plays.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordReplay {
    pub stage_id: Option<Number>,
    /// The build it was played on (replay_format.ts `gameBuild`): whose stage `stageId` is. Null: Project+'s.
    pub game_build: Option<String>,
    pub players: Vec<DiscordReplayPlayer>,
}

/// What the Dolphins the launcher started show, for the activity.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordGameState {
    /// The netplay Dolphin is open.
    pub netplay_open: bool,
    /// It plays a game without P+'s online plugin (an Other Games build's name, or "Project Punch").
    pub other_game: Option<String>,
    /// game-status.json's `screen` (menus, online-css, room, searching, match, single-player, other), when fresh.
    pub screen: Value,
    /// game-status.json's `scene` (scSelCharacter, scSelStage, scMelee, ...).
    pub scene: Option<String>,
    pub game: Option<DiscordGame>,
    /// The plugin game other than Project+ the netplay Dolphin plays (mm's id): whose stage `game` names.
    pub online_game: Option<String>,
    /// That game's build name ("Brawl", "Cobalt 1.35"), shown on the activity.
    pub online_game_name: Option<String>,
    /// The playback Dolphin is open.
    pub playback_open: bool,
    /// The replay it plays (not a spectated game: the renderer has those).
    pub replay: Option<DiscordReplay>,
}
