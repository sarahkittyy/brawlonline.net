//! spectate/types.ts.
//!
//! Spectating (docs/design/spectating.md §3.3, §6; docs/spectate-protocol.md §3): the live games
//! (`GET /v1/live`), and watching one in the playback Dolphin.
//!
//! A live game (`LiveGameEntry`) and the list of them (`LiveList`) are the server's JSON as it came:
//! the TypeScript passes them to the page unread (`body as T`), so fields this launcher does not
//! know, and their order, reach the page. They are `serde_json::Value`s here, read the way the
//! TypeScript reads them.

use crate::js::truthy;
use ppo_common::online_games::PPLUS_ONLINE_GAME;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::Value;

/// A live game's game: mm's id, PPLUS_ONLINE_GAME for Project+ (a stream with no build).
/// `game.build || PPLUS_ONLINE_GAME`
pub fn live_game_of(game: &Value) -> Value {
    match game.as_object().and_then(|g| g.get("build")) {
        Some(build) if truthy(Some(build)) => build.clone(),
        _ => Value::String(PPLUS_ONLINE_GAME.into()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SpectateStatus {
    /// Nothing watched.
    Idle,
    /// Opening the watch stream (or getting the game's first frames).
    Connecting,
    Watching,
    /// The watch stream dropped; reconnecting from the newest chunk.
    Reconnecting,
    /// The stream is over (playback may still be going: everything is on disk).
    Over,
    Error,
}

/// `SpectateState.message`: the object gets the key the first time an update names it, and keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Message {
    /// The state never had the key.
    #[default]
    Absent,
    /// `message: undefined`
    Undefined,
    Text(String),
}

impl Message {
    /// What an update with `message` leaves.
    pub fn of(message: Option<String>) -> Self {
        match message {
            Some(text) => Message::Text(text),
            None => Message::Undefined,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Message::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// The state as the page gets it: the six keys of the client's first state in its order, then
/// `message` once an update has named it.
#[derive(Debug, Clone, PartialEq)]
pub struct SpectateState {
    pub status: SpectateStatus,
    /// The stream watched (or last watched).
    pub stream: Option<String>,
    /// Its /v1/live entry, from the watch stream's welcome (null: none).
    pub entry: Value,
    /// A number, unless the server sent something else for it.
    pub spectators: Value,
    /// An error, or why the stream ended.
    pub message: Message,
    /// Auto play (docs/design/spectating.md §6.2): at a stream's end, watch the newest live game.
    /// What the page sent for it (`None`: `undefined`).
    pub auto_play: Option<Value>,
    /// Auto play found no other live game: waiting for one to start.
    pub waiting_for_game: bool,
}

impl SpectateState {
    pub fn idle() -> Self {
        Self {
            status: SpectateStatus::Idle,
            stream: None,
            entry: Value::Null,
            spectators: Value::from(0),
            message: Message::Absent,
            auto_play: Some(Value::Bool(false)),
            waiting_for_game: false,
        }
    }

    /// `state.autoPlay` as a condition.
    pub fn auto_play_on(&self) -> bool {
        truthy(self.auto_play.as_ref())
    }
}

impl Serialize for SpectateState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let undefined = ppo_ipc::js::undefined();
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("status", &self.status)?;
        map.serialize_entry("stream", &self.stream)?;
        map.serialize_entry("entry", &self.entry)?;
        map.serialize_entry("spectators", &self.spectators)?;
        map.serialize_entry("autoPlay", self.auto_play.as_ref().unwrap_or(&undefined))?;
        map.serialize_entry("waitingForGame", &self.waiting_for_game)?;
        match &self.message {
            Message::Absent => {}
            Message::Undefined => map.serialize_entry("message", &undefined)?,
            Message::Text(text) => map.serialize_entry("message", text)?,
        }
        map.end()
    }
}

/// `{ ok: true } | { ok: false; message: string }`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchResult {
    Ok,
    Refused { message: String },
}

impl WatchResult {
    pub fn refused(message: impl Into<String>) -> Self {
        WatchResult::Refused { message: message.into() }
    }

    pub fn ok(&self) -> bool {
        matches!(self, WatchResult::Ok)
    }
}

impl Serialize for WatchResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        match self {
            WatchResult::Ok => map.serialize_entry("ok", &true)?,
            WatchResult::Refused { message } => {
                map.serialize_entry("ok", &false)?;
                map.serialize_entry("message", message)?;
            }
        }
        map.end()
    }
}
