//! The Dolphin module's shared types and constants. Names, JSON field names and string values are
//! those of the page's dolphin/types.ts (Rust casing for the names), and fields are in the order
//! it declares them: the page gets its keys in that order. A page's `number` is a [`JsNumber`]
//! (written to JSON as JavaScript writes it); a field `x?: T` is an `Option` that is left out when
//! `None`.
//!
//! `DolphinService` (the page's half of the endpoints, dolphin/api.ts) has no Rust side: the
//! endpoints' handlers are ppo-dolphin's.

use crate::config::config::{PartialSyncedDolphinSettings, SyncedDolphinSettings};
use crate::error::DolphinResult;
use crate::from_others::{HighlightListMark, HighlightListNav, HighlightPlayItem};
use crate::js::JsNumber;
use crate::room_handoff::RoomHandOffResult;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::fmt;

/// A game's look on a game switch's banner (docs/design/game-switch.md §4.8): its chip's picture and colour.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SearchGameLook {
    /// Its picture's address, as its chip shows it (a catalog picture, a disc's box art, Project+'s logo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
    /// Its chip's colour, "#rrggbb".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// `ReplayCommunication.mode` (default normal).
///
/// Ours, `highlights`: the queue's replays from each item's startFrame to its endFrame (ReplayPlayback.h);
/// `render`: the same, written to `output` (an MP4) by the render Dolphin (render_queue).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplayCommunicationMode {
    Normal,
    Mirror,
    Queue,
    Highlights,
    Render,
}

/// `ReplayCommunication.rollbackDisplayMethod`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RollbackDisplayMethod {
    Off,
    Normal,
    Visible,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayCommunication {
    pub mode: ReplayCommunicationMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Ours, `render`: the video's height (Settings > Clips).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<JsNumber>,
    /// path to the replay if in normal or mirror mode
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay: Option<String>,
    /// when to start watching the replay
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_frame: Option<JsNumber>,
    /// when to stop watching the replay
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_frame: Option<JsNumber>,
    /// random string, doesn't really matter
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_id: Option<String>,
    /// outputs gameStartAt and gameStation to text files (only works in queue mode)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_overlay_files: Option<bool>,
    /// default false; keeps dolphin fairly close to real time (about 2-3 frames); only relevant in mirror mode
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_real_time_mode: Option<bool>,
    /// default true; disables the resync functionality
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub should_resync: Option<bool>,
    /// default off; normal shows like a player experienced it, visible shows ALL frames (normal and rollback)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollback_display_method: Option<RollbackDisplayMethod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_station: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<Vec<ReplayQueueItem>>,
    /// Ours: play a replay recorded with another version anyway (the player was asked).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_anyway: Option<bool>,
    /// Ours, `mirror` (spectating, docs/design/spectating.md §6.2): `queue` is the live stream's games, still growing
    /// (games are only added at its end, under the same commandId); `streamOver` once no more come; at its end, with
    /// `closeOnEnd`, Dolphin counts down and asks to be closed (status `close`), else it shows `banner`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_over: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_on_end: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
    /// Ours, `mirror` with Auto play: at the stream's end Dolphin counts down "Next game in N s." (its X stays on the
    /// game, clip mode holds it), then says `next` in its status, and the launcher plays the newest live game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_play: Option<bool>,
    /// Ours: the stars on the seek bar. `highlights` from a list (highlight_playlist.ts): the list's of that replay; a
    /// replay played (`normal` / `queue`): its highlights, hotkey clips and manual clips, each with
    /// the replay's `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<Vec<PlaybackMark>>,
    /// Ours: the overlay's list buttons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav: Option<HighlightListNav>,
}

impl ReplayCommunication {
    /// A request of `mode` with nothing else set.
    pub fn new(mode: ReplayCommunicationMode) -> Self {
        Self {
            mode,
            output: None,
            height: None,
            replay: None,
            start_frame: None,
            end_frame: None,
            command_id: None,
            output_overlay_files: None,
            is_real_time_mode: None,
            should_resync: None,
            rollback_display_method: None,
            game_station: None,
            queue: None,
            play_anyway: None,
            stream_over: None,
            close_on_end: None,
            banner: None,
            auto_play: None,
            marks: None,
            nav: None,
        }
    }
}

/// A star on the playback Dolphin's seek bar (`path`: only on that replay of the request).
///
/// Its keys are written in the order of a replay's marks (`{ path, startFrame, endFrame,
/// position }`): they go to Dolphin's comm file. A list's marks (no `path`) are the page's objects,
/// passed on as JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaybackMark {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(flatten)]
    pub mark: HighlightListMark,
}

/// The launcher's side of the playback Dolphin's seek bar (`<comm file>.overlay.json`, ReplayPlayback.h): the
/// launcher's colour, and the renders asked for from its clip mode, as they go.
///
/// The page's object is written as it came (`raw`, see [`PlaybackOverlayFile::from_raw`]): it is
/// passed on to JSON.stringify unchecked, so an overlay without `toasts`, or with
/// fields of its own, is written as it is. One made here (`raw` none) is written from its fields.
#[derive(Debug, Clone, PartialEq, Default)]
#[derive(Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct PlaybackOverlayFile {
    /// "#rrggbb".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// "#rrggbb": clip mode's colour, opposite the accent (theme_color.ts clipColorOf).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(default)]
    pub toasts: Vec<PlaybackOverlayToast>,
    /// The page's object, written in place of the fields when present.
    #[serde(skip)]
    pub raw: Option<serde_json::Value>,
}

impl Serialize for PlaybackOverlayFile {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.raw {
            Some(raw) => raw.serialize(serializer),
            None => PlaybackOverlayFile::serialize(self, serializer),
        }
    }
}

impl<'de> Deserialize<'de> for PlaybackOverlayFile {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        PlaybackOverlayFile::deserialize(deserializer)
    }
}

impl PlaybackOverlayFile {
    /// The page's overlay as it came: the object itself (`raw`), with the fields
    /// read where they are what they should be (the rest default).
    pub fn from_raw(value: serde_json::Value) -> Self {
        let mut overlay: PlaybackOverlayFile = serde_json::from_value(value.clone()).unwrap_or_default();
        overlay.raw = Some(value);
        overlay
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackOverlayToastState {
    Queued,
    Rendering,
    Done,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackOverlayToast {
    /// The render job; the replay (as Dolphin asked for it) and its frames: a star's row shows its state.
    pub id: String,
    pub path: String,
    pub start_frame: JsNumber,
    pub end_frame: JsNumber,
    pub label: String,
    pub text: String,
    /// 0..1
    pub progress: JsNumber,
    pub state: PlaybackOverlayToastState,
    /// Still shown at the top right (a finished one for a few seconds).
    pub toast: bool,
    /// Done: its folder button opens the file explorer at the video (status `showRender`).
    pub folder: bool,
}

/// The playback status events of the netplay game's room watch (room_watch_files): only its clips' fields
/// (`savedClips`, `renderRequests`, `showRender`) and `run`.
pub const ROOM_WATCH_INSTANCE_ID: &str = "room-watch";

/// `ReplayPlaybackStatus.state`.
///
/// `between`: a spectated set's next game is coming; `close`: a spectated stream's end asks to be closed.
/// `seeking`: highlights, on the way to the clip's first frame (a fast-forward).
/// `next`: Auto play's countdown at a spectated stream's end ran out: the launcher plays the next live game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplayPlaybackState {
    Idle,
    Loading,
    Waiting,
    Seeking,
    Playing,
    Between,
    Ended,
    Close,
    Next,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedClip {
    pub path: String,
    pub start_frame: JsNumber,
    pub end_frame: JsNumber,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderRequestItem {
    pub seq: JsNumber,
    pub path: String,
    pub start_frame: JsNumber,
    pub end_frame: JsNumber,
    pub music: bool,
    /// False: a star's highlight playing (not saved as a Manual Clip); else clip mode's (saved first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<bool>,
    /// What the toast calls it ("Clip 2:13 - 2:20 (7 s)", Dolphin's clip mode wording).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowRender {
    pub seq: JsNumber,
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NavRequestAction {
    PrevReplay,
    PrevClip,
    NextClip,
    NextReplay,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NavRequest {
    pub seq: JsNumber,
    pub action: NavRequestAction,
    pub frame: JsNumber,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightPick {
    pub seq: JsNumber,
    pub start_frame: JsNumber,
    pub end_frame: JsNumber,
}

/// What the playback Dolphin writes to `<comm file>.status.json` (Core/Rollback/ReplayPlayback.h).
///
/// The parsed object itself is handed on (`status as ReplayPlaybackStatus`): a status read
/// from the file keeps it in `raw`, and is written back as that object (its keys in the file's order,
/// fields this type lacks included), as the PLAYBACK_STATUS event and `JSON.stringify(status)` have it.
/// A status made here (`raw` none) is written from its fields.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", remote = "Self")]
pub struct ReplayPlaybackStatus {
    /// The object it was read from (see the type's doc).
    #[serde(skip)]
    pub raw: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_id: Option<String>,
    /// Room watch's (ROOM_WATCH_INSTANCE_ID): the netplay game's run, whose `seq`s count from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<ReplayPlaybackState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_play_anyway: Option<bool>,
    /// Which of the request's replays (or highlights) plays, of how many.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<JsNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<JsNumber>,
    /// The session's frame (the last one run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<JsNumber>,
    #[serde(default, rename = "first_frame", skip_serializing_if = "Option::is_none")]
    pub first_frame: Option<JsNumber>,
    #[serde(default, rename = "last_frame", skip_serializing_if = "Option::is_none")]
    pub last_frame: Option<JsNumber>,
    /// Highlights: the playing one's frames, and the frame its fast-forward started from (-1: not yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlights: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_start: Option<JsNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_end: Option<JsNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seek_from: Option<JsNumber>,
    /// Rendering (`render`): the file, the clips written to it so far, and its frames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rendered: Option<JsNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames_written: Option<JsNumber>,
    /// Manual clips saved in this Dolphin's run (the seek bar's Clip, then "Save as highlight"): the
    /// replay (a spectated game's file too) and its frames. The launcher keeps each once
    /// (the page's manual_clips.ts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_clips: Option<Vec<SavedClip>>,
    /// Clip mode's Render (w/ Music) / Render (No Music) in this Dolphin's run (`seq` from 1): each clip is in
    /// `savedClips` too; the launcher renders each once (the page's use_playback_overlay.ts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_requests: Option<Vec<RenderRequestItem>>,
    /// A finished render's folder button, the last one clicked (`seq` from 1 for the Dolphin's run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_render: Option<ShowRender>,
    /// Auto play's countdown at a spectated stream's end: the seconds left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_in: Option<JsNumber>,
    /// A list's highlights (`nav` asked for), each counted from 1 for the commandId: a list button that
    /// needs another replay ("<<", ">>", or "<" / ">" past this replay's stars) at the frame shown, and
    /// the last star (or "<" / ">") Dolphin played itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_request: Option<NavRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_pick: Option<HighlightPick>,
    /// Spectator chat: what the spectator did in the window, for the launcher to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<SpectatorChatOutbox>,
}

impl Serialize for ReplayPlaybackStatus {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.raw {
            Some(raw) => raw.serialize(serializer),
            None => ReplayPlaybackStatus::serialize(self, serializer),
        }
    }
}

impl<'de> Deserialize<'de> for ReplayPlaybackStatus {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        ReplayPlaybackStatus::deserialize(deserializer)
    }
}

impl ReplayPlaybackStatus {
    /// The status file's parsed value as it is (`status as ReplayPlaybackStatus`, no
    /// check of its fields): the object itself kept (`raw`), and each field this type reads that is
    /// of its type. A field of another type is `None` here (its raw value is still in `raw`: see
    /// [`Self::raw_field`]); an array has none of the fields (`status.commandId` of an array is
    /// undefined).
    pub fn from_raw(value: serde_json::Value) -> Self {
        let mut status = match &value {
            serde_json::Value::Object(map) => {
                let mut fit = serde_json::Map::new();
                for (key, item) in map {
                    let one = serde_json::Value::Object(serde_json::Map::from_iter([(key.clone(), item.clone())]));
                    if serde_json::from_value::<ReplayPlaybackStatus>(one).is_ok() {
                        fit.insert(key.clone(), item.clone());
                    }
                }
                serde_json::from_value(serde_json::Value::Object(fit)).unwrap_or_default()
            }
            _ => ReplayPlaybackStatus::default(),
        };
        status.raw = Some(value);
        status
    }

    /// `status[key]`: the raw object's value (`None`: undefined); a status
    /// made here gives its field's value.
    pub fn raw_field(&self, key: &str) -> Option<serde_json::Value> {
        match &self.raw {
            Some(serde_json::Value::Object(map)) => map.get(key).cloned(),
            Some(_) => None,
            None => match serde_json::to_value(self) {
                Ok(serde_json::Value::Object(map)) => map.get(key).cloned(),
                _ => None,
            },
        }
    }

    /// `!!status.needsPlayAnyway`.
    pub fn asks_play_anyway(&self) -> bool {
        js_truthy(self.raw_field("needsPlayAnyway").as_ref())
    }

    /// `status.error` as text where it is written into a text (`${status.error ?? ""}`),
    /// `None` for null and undefined.
    pub fn error_text(&self) -> Option<String> {
        self.raw_field("error").filter(|e| !e.is_null()).map(|e| js_string_of(&e))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpectatorName {
    pub uid: String,
    pub name: String,
    pub code: String,
}

/// A line of the spectator chat: someone's, or a notice of the launcher's (a send refused).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SpectatorChatLine {
    Line { id: JsNumber, uid: String, name: String, code: String, text: String },
    Notice { id: JsNumber, notice: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpectatorChatDone {
    pub run: String,
    pub seq: JsNumber,
}

/// Spectator chat (docs/spectate-protocol.md §4.1): the launcher writes `<comm>.chat.json` for the playback
/// Dolphin's chat window. No file, or no `stream`: no spectator chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpectatorChatFile {
    pub stream: String,
    pub you: String,
    /// The stream ended: the lines stay, nothing more can be sent.
    pub over: bool,
    pub count: JsNumber,
    pub spectators: Vec<SpectatorName>,
    /// Oldest first; `id`s are the launcher's, increasing. A notice is the launcher's (a send refused).
    pub lines: Vec<SpectatorChatLine>,
    pub hidden: Vec<String>,
    /// The outbox items taken (sent, or refused with a notice), of Dolphin's run `run`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<SpectatorChatDone>,
}

/// The chat's Spectators window (`<comm>.spectators.json`): who watches, as far as it was loaded a page at a time
/// (`GET /v1/live/{id}/spectators`); `more` while there are more pages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpectatorListFile {
    pub stream: String,
    pub count: JsNumber,
    pub names: Vec<SpectatorName>,
    pub more: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpectatorListPage {
    First,
    Next,
}

/// What an outbox item asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SpectatorChatAction {
    Send { send: String },
    Hide { hide: String, hidden: bool },
    Report { report: JsNumber },
    List { list: SpectatorListPage },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpectatorChatOutItem {
    pub seq: JsNumber,
    pub stream: String,
    #[serde(flatten)]
    pub action: SpectatorChatAction,
}

/// Spectator chat: Dolphin's outbox in its status, one `run` per Dolphin process, `seq` increasing in it. `list`:
/// the Spectators window was opened (`first`: load its first page again) or scrolled to its end (`next`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpectatorChatOutbox {
    pub run: String,
    pub out: Vec<SpectatorChatOutItem>,
}

/// Rendering highlights to video (render_queue): `names[i]` is item i's file name (no folder or
/// extension); a `combo` is one file of all the items, named `names[0]`. `music`: off renders with
/// P+'s Music Off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderRequest {
    pub items: Vec<HighlightPlayItem>,
    pub names: Vec<String>,
    pub music: bool,
    pub combo: bool,
    /// Each item is its whole match (the replays list's Render to video): its frames are ignored and read from the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole_match: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RenderJobState {
    Queued,
    Starting,
    Rendering,
    Done,
    Error,
    Cancelled,
}

/// A render job (one file) and how far it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderJobInfo {
    pub job_id: String,
    /// The file's name (sanitized), and its path once it was chosen.
    pub name: String,
    pub output: Option<String>,
    /// The replays it renders from.
    pub paths: Vec<String>,
    /// A whole match (RenderRequest.wholeMatch), not highlights.
    pub whole_match: bool,
    /// Its clips, and the one being rendered (1-based; 0 before the first).
    pub clips: JsNumber,
    pub clip: JsNumber,
    pub music: bool,
    /// The video's height.
    pub resolution: JsNumber,
    pub release: Option<String>,
    pub state: RenderJobState,
    /// 0..1
    pub progress: JsNumber,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What a render request did: queued its jobs, or (as a play request) needs a Project+ release first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status")]
pub enum RenderResult {
    #[serde(rename = "queued")]
    Queued { jobs: Vec<RenderJobInfo> },
    #[serde(rename = "needs-files", rename_all = "camelCase")]
    NeedsFiles { release: String, current: String, download_bytes: JsNumber },
    #[serde(rename = "unplayable")]
    Unplayable {
        release: String,
        current: String,
        #[serde(default, rename = "mod", skip_serializing_if = "Option::is_none")]
        is_mod: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        game: Option<String>,
    },
}

/// A replay played from the Replays tab's list: its request's id and the list's buttons.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayListPlay {
    pub command_id: String,
    pub nav: HighlightListNav,
}

/// What playing replays needs, from the Project+ release they were recorded on (docs/design/
/// pplus-versions.md): `play` them (on their release's card, or the launcher's own: release null), or
/// that release's files first (`needs-files`), or not at all with this launcher (`unplayable`).
/// A request mixing releases plays the first replay's release only (`skipped` others).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status")]
pub enum ReplayPlayResult {
    #[serde(rename = "playing", rename_all = "camelCase")]
    Playing {
        release: Option<String>,
        skipped: JsNumber,
        /// decideReplayRelease writes `{ status, release, skipped, skippedRelease }`, the key always
        /// there: `Some(None)` is its `undefined` (nothing skipped). `None`: no key, as the endpoint's
        /// `{ status: "playing", release: null, skipped: 0 }` for an update no Dolphin plays.
        #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "release_or_undefined")]
        skipped_release: Option<Option<String>>,
    },
    #[serde(rename = "needs-files", rename_all = "camelCase")]
    NeedsFiles { release: String, current: String, download_bytes: JsNumber },
    /// `mod`: a replay of a mod of Project+ (`release` is the mod's name). It plays on that mod's
    /// card only, so not on the launcher's release either: no "play anyway" for it. `game`: mm's id
    /// of a listed mod's build (the catalog may have it to download).
    #[serde(rename = "unplayable")]
    Unplayable {
        release: String,
        current: String,
        #[serde(default, rename = "mod", skip_serializing_if = "Option::is_none")]
        is_mod: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        game: Option<String>,
    },
}

/// [`ReplayPlayResult::Playing`]'s `skippedRelease` when the key is there: the release, or `undefined`.
fn release_or_undefined<S: serde::Serializer>(value: &Option<Option<String>>, serializer: S) -> Result<S::Ok, S::Error> {
    ppo_ipc::js::undefined_if_none(value.as_ref().unwrap_or(&None), serializer)
}

/// `auto`: on the replays' own release when it is ready; `current`: on the launcher's release anyway.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplayPlayChoice {
    Auto,
    Current,
}

/// An older Project+ release on this PC (Settings > Mod Versions, the replay version dialog).
/// A failed prepare says why (`offline`, `card-unknown`, ...: PPlusVersionError's codes).
#[derive(Debug, Clone, PartialEq)]
pub enum PPlusPrepareResult {
    Ok { state: PPlusVersionInfo },
    Failed { code: String, message: String },
}

impl Serialize for PPlusPrepareResult {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            PPlusPrepareResult::Ok { state } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("ok", &true)?;
                map.serialize_entry("state", state)?;
                map.end()
            }
            PPlusPrepareResult::Failed { code, message } => {
                let mut map = serializer.serialize_map(Some(3))?;
                map.serialize_entry("ok", &false)?;
                map.serialize_entry("code", code)?;
                map.serialize_entry("message", message)?;
                map.end()
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PPlusKeptReason {
    Update,
    Replay,
    Download,
    Import,
}

/// How its files came here (`kept.json`'s note, ppo-dolphin-install's pplus_versions).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PPlusKept {
    pub reason: PPlusKeptReason,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PPlusVersionInfo {
    pub release: String,
    pub current: bool,
    pub playable: bool,
    pub files_ready: bool,
    pub card_ready: bool,
    pub download_bytes: JsNumber,
    pub files_bytes: JsNumber,
    pub card_bytes: JsNumber,
    /// How its files came here (`kept.json`'s note).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<PPlusKept>,
}

/// How a prepare was asked for: from a replay (the replay dialog) or Settings > Mod Versions' Download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PPlusPrepareReason {
    Replay,
    Download,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PPlusAsideCard {
    pub release: String,
    pub path: String,
    pub bytes: JsNumber,
}

/// The Project+ releases on this PC: the launcher's, the older ones, and cards of others put aside.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PPlusVersionsInfo {
    pub current: String,
    pub states: Vec<PPlusVersionInfo>,
    /// The player's own card (on `current`) and the copy Play boots: their size (0: Project+ is not here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_card_bytes: Option<JsNumber>,
    /// Cards of another release put aside next to the player's (`sd (Project+ v3.2.0).raw`): each is its release's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aside_cards: Option<Vec<PPlusAsideCard>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PPlusPreparePhase {
    Index,
    Download,
    Card,
}

/// (Its `type`, DolphinEventType.PPLUS_PREPARE_PROGRESS, is [`DolphinEvent`]'s tag.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PPlusPrepareProgressEvent {
    pub release: String,
    pub phase: PPlusPreparePhase,
    pub current: JsNumber,
    pub total: JsNumber,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayQueueItem {
    pub path: String,
    /// Ours, `mirror`: the rest of this live game won't come (its upload stopped): what's in the file is all of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_frame: Option<JsNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_frame: Option<JsNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_start_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_station: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DolphinLaunchType {
    Netplay,
    Playback,
}

impl DolphinLaunchType {
    /// The page's value: "netplay" or "playback".
    pub fn as_str(self) -> &'static str {
        match self {
            DolphinLaunchType::Netplay => "netplay",
            DolphinLaunchType::Playback => "playback",
        }
    }
}

impl fmt::Display for DolphinLaunchType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A `dolphinType` as the page sent it: the endpoint hands the payload's value to the manager as it is,
/// and the set-up events carry it back (`{ type: DOWNLOAD_START, dolphinType }`). One of the two
/// Dolphins, or any other value (`Other(None)` is `undefined`, the key still written).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DolphinTypeValue {
    Known(DolphinLaunchType),
    Other(Option<serde_json::Value>),
}

impl DolphinTypeValue {
    /// The value of a payload's `dolphinType` (`None`: absent, `undefined`).
    pub fn from_payload(value: Option<serde_json::Value>) -> Self {
        match value.as_ref().and_then(serde_json::Value::as_str) {
            Some("netplay") => DolphinTypeValue::Known(DolphinLaunchType::Netplay),
            Some("playback") => DolphinTypeValue::Known(DolphinLaunchType::Playback),
            _ => DolphinTypeValue::Other(value),
        }
    }

    /// The Dolphin it names, `None` for any other value.
    pub fn known(&self) -> Option<DolphinLaunchType> {
        match self {
            DolphinTypeValue::Known(t) => Some(*t),
            DolphinTypeValue::Other(_) => None,
        }
    }

    /// `String(dolphinType)` / `${dolphinType}`.
    pub fn js_string(&self) -> String {
        match self {
            DolphinTypeValue::Known(t) => t.as_str().to_owned(),
            DolphinTypeValue::Other(None) => "undefined".to_owned(),
            // (The value in the bridge's form: a NaN, a BigInt, a Date, a RegExp or a wrapper object is its String().)
            DolphinTypeValue::Other(Some(v)) => ppo_common::js_payload::string_of(&ppo_common::js_value::JsValue::from_wire(v)),
        }
    }
}

/// `String(value)` of a parsed JSON value (an array's items joined by ",", null in it as "").
pub fn js_string_of(value: &serde_json::Value) -> String {
    fn text(value: &serde_json::Value, top: bool) -> String {
        match value {
            serde_json::Value::Null if top => "null".to_owned(),
            serde_json::Value::Null => String::new(),
            serde_json::Value::Bool(b) => b.to_string(),
            serde_json::Value::Number(n) => crate::js::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Array(items) => items.iter().map(|v| text(v, false)).collect::<Vec<_>>().join(","),
            serde_json::Value::Object(_) => "[object Object]".to_owned(),
        }
    }
    text(value, true)
}

/// JavaScript's truthiness of a parsed JSON value (`None`: undefined).
pub fn js_truthy(value: Option<&serde_json::Value>) -> bool {
    match value {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(serde_json::Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

impl From<DolphinLaunchType> for DolphinTypeValue {
    fn from(t: DolphinLaunchType) -> Self {
        DolphinTypeValue::Known(t)
    }
}

impl PartialEq<DolphinLaunchType> for DolphinTypeValue {
    fn eq(&self, other: &DolphinLaunchType) -> bool {
        self.known() == Some(*other)
    }
}

impl Serialize for DolphinTypeValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            DolphinTypeValue::Known(t) => t.serialize(serializer),
            DolphinTypeValue::Other(v) => ppo_ipc::js::undefined_if_none(v, serializer),
        }
    }
}

impl<'de> Deserialize<'de> for DolphinTypeValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(if ppo_ipc::js::is_undefined(&value) { DolphinTypeValue::Other(None) } else { DolphinTypeValue::from_payload(Some(value)) })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DolphinUseType {
    Playback,
    Spectate,
    Config,
    Netplay,
}

impl DolphinUseType {
    pub fn as_str(self) -> &'static str {
        match self {
            DolphinUseType::Playback => "playback",
            DolphinUseType::Spectate => "spectate",
            DolphinUseType::Config => "config",
            DolphinUseType::Netplay => "netplay",
        }
    }
}

impl fmt::Display for DolphinUseType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayKey {
    pub uid: String,
    pub play_key: String,
    pub connect_code: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DolphinEventType {
    Closed,
    DownloadStart,
    DownloadProgress,
    DownloadComplete,
    Error,
    /// The playback Dolphin's status changed (`<comm>.status.json`; for highlights' progress).
    PlaybackStatus,
    /// An older Project+ release is downloaded or its card made (preparePPlusRelease).
    PplusPrepareProgress,
    /// A render job was queued, moved on, finished or failed (render_queue).
    RenderProgress,
}

impl DolphinEventType {
    pub fn as_str(self) -> &'static str {
        match self {
            DolphinEventType::Closed => "CLOSED",
            DolphinEventType::DownloadStart => "DOWNLOAD_START",
            DolphinEventType::DownloadProgress => "DOWNLOAD_PROGRESS",
            DolphinEventType::DownloadComplete => "DOWNLOAD_COMPLETE",
            DolphinEventType::Error => "ERROR",
            DolphinEventType::PlaybackStatus => "PLAYBACK_STATUS",
            DolphinEventType::PplusPrepareProgress => "PPLUS_PREPARE_PROGRESS",
            DolphinEventType::RenderProgress => "RENDER_PROGRESS",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MissingDllProblem {
    /// not found
    #[serde(rename = "missing")]
    Missing,
    /// found but not a 64-bit DLL
    #[serde(rename = "not-x64")]
    NotX64,
}

/// A DLL Dolphin imports that Windows cannot load (missing_dlls).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingDll {
    pub name: String,
    /// Who imports it (a file beside Dolphin.exe, or Dolphin.exe itself).
    pub imported_by: String,
    /// "missing": not found; "not-x64": found but not a 64-bit DLL.
    pub problem: MissingDllProblem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DolphinErrorType {
    NetworkError,
    RosettaRequired,
}

/// (`type` CLOSED and `dolphinType` netplay are [`DolphinEvent`]'s and [`DolphinClosedEvent`]'s tags.)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DolphinNetplayClosedEvent {
    /// A Windows exit code is a DWORD (a crash is 3221225477), which Node reports as it is.
    pub exit_code: Option<i64>,
    /// The run waited long for reads of the disc image (`crash_log::slow_disc_ms`): its drive is
    /// asleep, busy or failing. The key is written only when true.
    #[serde(default)]
    pub slow_disc: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DolphinPlaybackClosedEvent {
    pub instance_id: String,
    /// A Windows exit code is a DWORD (a crash is 3221225477), which Node reports as it is.
    pub exit_code: Option<i64>,
    /// Closed by the launcher to start it again (on another Project+ release's card), not by the player.
    /// In a playback or render Dolphin's close the key is always written, `undefined` for `None`
    /// (`DolphinClosedEvent`'s serializer); Configure's close has no such key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced: Option<bool>,
    /// The key order of the object the page gets: a playback or render Dolphin's close
    /// writes `{type, instanceId, dolphinType, exitCode,
    /// replaced}`; Configure's (`configureDolphin`) writes `{type, dolphinType, instanceId,
    /// exitCode}` (true here). Not a field of the event.
    #[serde(skip)]
    pub dolphin_type_first: bool,
}

/// `DolphinEventMap[CLOSED]`: `DolphinNetplayClosedEvent | DolphinPlaybackClosedEvent`, told apart by `dolphinType`.
///
/// Written with its keys in the page's order (see
/// [`DolphinPlaybackClosedEvent::dolphin_type_first`]): the page gets them in that order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "dolphinType", rename_all = "lowercase")]
pub enum DolphinClosedEvent {
    Netplay(DolphinNetplayClosedEvent),
    Playback(DolphinPlaybackClosedEvent),
}

impl Serialize for DolphinClosedEvent {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            DolphinClosedEvent::Netplay(event) => {
                let mut map = serializer.serialize_map(None)?;
                map.serialize_entry("dolphinType", "netplay")?;
                map.serialize_entry("exitCode", &event.exit_code)?;
                if event.slow_disc {
                    map.serialize_entry("slowDisc", &true)?;
                }
                map.end()
            }
            DolphinClosedEvent::Playback(event) => {
                let mut map = serializer.serialize_map(None)?;
                if event.dolphin_type_first {
                    map.serialize_entry("dolphinType", "playback")?;
                    map.serialize_entry("instanceId", &event.instance_id)?;
                } else {
                    map.serialize_entry("instanceId", &event.instance_id)?;
                    map.serialize_entry("dolphinType", "playback")?;
                }
                map.serialize_entry("exitCode", &event.exit_code)?;
                if event.dolphin_type_first {
                    // (Configure's close has no such key.)
                    if let Some(replaced) = event.replaced {
                        map.serialize_entry("replaced", &replaced)?;
                    }
                } else {
                    // `replaced: created.replaced || undefined`: the key is always there, undefined
                    // unless the launcher closed it to start it again.
                    match event.replaced {
                        Some(replaced) => map.serialize_entry("replaced", &replaced)?,
                        None => map.serialize_entry("replaced", &ppo_ipc::js::undefined())?,
                    }
                }
                map.end()
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DolphinDownloadStartEvent {
    /// The page's value as the endpoint passed it on (any value).
    pub dolphin_type: DolphinTypeValue,
}

/// The step a Dolphin download/progress event belongs to, so the Play button can name it. Slippi
/// had one step (its Dolphin download) and showed "Updating"; ours are:
/// - `installDolphin`: the bundled Dolphin copied into the netplay folder (bytes);
/// - `copyUserFolder`: development only, a new User folder seeded from the template (bytes);
/// - `downloadProjectPlus`, `verifyProjectPlus`, `extractProjectPlus`: P+'s release zip (bytes);
/// - `updateProjectPlus`: an installed SD card brought to a newer P+ release (bytes);
/// - `prepareSdCard`: the first Play's copy of the 2 GB SD card (bytes);
/// - `moveGameFiles`: Settings moving the netplay folder to another drive (bytes; nothing on one drive);
/// - `downloadGameFiles`: switched to a mod (the logo's menu), only P+'s launcher files and save template out of
///   P+'s release zip (packed bytes; ppo-dolphin-install's pplus_boot_files).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DolphinSetupPhase {
    InstallDolphin,
    CopyUserFolder,
    DownloadProjectPlus,
    VerifyProjectPlus,
    ExtractProjectPlus,
    UpdateProjectPlus,
    PrepareSdCard,
    MoveGameFiles,
    DownloadGameFiles,
    /// EmissaryRecomp's update, downloaded before it plays (the sidebar says "Updating Emissary").
    UpdateEmissary,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DolphinDownloadProgress {
    pub current: JsNumber,
    pub total: JsNumber,
    /// `undefined` in Slippi-style events (Slippi's Dolphin download): those are written
    /// `{ current, total, phase }`, so the key is always there.
    #[serde(default, serialize_with = "ppo_ipc::js::undefined_if_none")]
    pub phase: Option<DolphinSetupPhase>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DolphinDownloadProgressEvent {
    /// The page's value as the endpoint passed it on (any value).
    pub dolphin_type: DolphinTypeValue,
    pub progress: DolphinDownloadProgress,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DolphinDownloadCompleteEvent {
    /// The page's value as the endpoint passed it on (any value).
    pub dolphin_type: DolphinTypeValue,
    /// `string | undefined`, the key always written: `None` is `undefined` for the page.
    #[serde(default, serialize_with = "ppo_ipc::js::undefined_if_none")]
    pub dolphin_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DolphinNetworkErrorEvent {
    pub dolphin_type: DolphinLaunchType,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DolphinRosettaRequiredEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dolphin_type: Option<DolphinLaunchType>,
}

/// `DolphinEventMap[ERROR]`: `DolphinNetworkErrorEvent | DolphinRosettaRequiredEvent`, told apart by `errorType`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "errorType", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DolphinErrorEvent {
    NetworkError(DolphinNetworkErrorEvent),
    RosettaRequired(DolphinRosettaRequiredEvent),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DolphinPlaybackStatusEvent {
    pub instance_id: String,
    pub status: ReplayPlaybackStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DolphinRenderProgressEvent {
    pub job: RenderJobInfo,
}

/// `DolphinEvent` (`DolphinEventMap[DolphinEventType]`): each event with its `type` first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DolphinEvent {
    Closed(DolphinClosedEvent),
    DownloadStart(DolphinDownloadStartEvent),
    DownloadProgress(DolphinDownloadProgressEvent),
    DownloadComplete(DolphinDownloadCompleteEvent),
    Error(DolphinErrorEvent),
    PlaybackStatus(DolphinPlaybackStatusEvent),
    PplusPrepareProgress(PPlusPrepareProgressEvent),
    RenderProgress(DolphinRenderProgressEvent),
}

impl DolphinEvent {
    pub fn event_type(&self) -> DolphinEventType {
        match self {
            DolphinEvent::Closed(_) => DolphinEventType::Closed,
            DolphinEvent::DownloadStart(_) => DolphinEventType::DownloadStart,
            DolphinEvent::DownloadProgress(_) => DolphinEventType::DownloadProgress,
            DolphinEvent::DownloadComplete(_) => DolphinEventType::DownloadComplete,
            DolphinEvent::Error(_) => DolphinEventType::Error,
            DolphinEvent::PlaybackStatus(_) => DolphinEventType::PlaybackStatus,
            DolphinEvent::PplusPrepareProgress(_) => DolphinEventType::PplusPrepareProgress,
            DolphinEvent::RenderProgress(_) => DolphinEventType::RenderProgress,
        }
    }
}

/// What Play did: started the netplay Dolphin, or not because the SD card is on another Project+
/// release (`cardRelease`; "custom": its codes are no release's) than the launcher's (`release`;
/// ppo-dolphin-install's pplus_builds).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status")]
pub enum NetplayLaunchResult {
    /// `emissaryFallback`: Settings > Game says EmissaryRecomp, but Dolphin plays (why): emissary/types.ts
    /// `EmissaryFallback`, as JSON (the emissary crate depends on this one, not this one on it).
    #[serde(rename = "started", rename_all = "camelCase")]
    Started {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emissary_fallback: Option<serde_json::Value>,
    },
    #[serde(rename = "wrongPPlusBuild", rename_all = "camelCase")]
    WrongPPlusBuild { card_release: String, release: String },
}

/// A mod of Project+ started in the P+ online flow (DolphinManager.launchPlusFamilyDolphin): which
/// supported build it is (mm's id and its name), or `unsupported` when the build's SD card is not
/// a release mm lets play (ppo-dolphin-mods).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum PlusFamilyLaunchResult {
    Started { id: String, name: String },
    Unsupported,
}

/// Play of a mod the client is switched to (mods_playOnlineGame, the logo's game menu): started, or
/// `notSetUp` when none of the player's games in Other Games is a supported release of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum OnlineGameLaunchResult {
    Started { id: String, name: String },
    Unsupported,
    NotSetUp,
}

impl From<PlusFamilyLaunchResult> for OnlineGameLaunchResult {
    fn from(result: PlusFamilyLaunchResult) -> Self {
        match result {
            PlusFamilyLaunchResult::Started { id, name } => OnlineGameLaunchResult::Started { id, name },
            PlusFamilyLaunchResult::Unsupported => OnlineGameLaunchResult::Unsupported,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MainFolderReplays {
    Moved,
    Kept,
    Failed,
}

/// Settings > Dolphin's Brawl Online folder move (DolphinManager.moveMainFolder): where everything
/// is now, whether the replays moved (`kept`: a replay folder the player chose, or already there;
/// `failed`: they stay where they were, `replaysError` says why) and old folders some of whose
/// files could not be deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum MainFolderMoveOutcome {
    #[serde(rename_all = "camelCase")]
    Moved { folder: String, replays: MainFolderReplays, replays_error: Option<String>, left_behind: Vec<String> },
    Cancelled,
    Error { message: String },
}

/// `DolphinService.getDolphinPaths`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DolphinPaths {
    pub executable: String,
    pub user_folder: String,
    pub play_key_file: String,
    pub game_files_folder: String,
}

/// `DolphinService.gameSwitchRequest`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSwitchRequest {
    pub game_id: String,
    pub mode: GameSwitchMode,
    pub at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameSwitchMode {
    Unranked,
    Ranked,
}

/// The update channel's answer for a Dolphin build (here because `DolphinInstallation`
/// names it, and the install crate depends on this one).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DolphinVersionResponse {
    pub version: String,
    pub download_urls: DolphinDownloadUrls,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DolphinDownloadUrls {
    pub darwin: String,
    pub linux: String,
    pub win32: String,
}

/// `DolphinInstallation.validate`'s options.
pub struct ValidateOptions<'a> {
    pub on_start: Box<dyn Fn() + Send + Sync + 'a>,
    pub on_progress: Box<dyn Fn(f64, f64) + Send + Sync + 'a>,
    pub on_complete: Box<dyn Fn() + Send + Sync + 'a>,
    pub dolphin_download_info: DolphinVersionResponse,
}

/// `DolphinInstallation.downloadAndInstall`'s options.
pub struct DownloadAndInstallOptions<'a> {
    pub dolphin_download_info: DolphinVersionResponse,
    pub on_progress: Option<Box<dyn Fn(f64, f64) + Send + Sync + 'a>>,
    pub on_complete: Option<Box<dyn Fn() + Send + Sync + 'a>>,
    pub clean_install: Option<bool>,
}

/// A Dolphin on this PC (ppo-dolphin-install's `LocalDolphinInstallation` implements it).
pub trait DolphinInstallation: Send + Sync {
    fn installation_folder(&self) -> &str;
    fn user_folder(&self) -> String;
    fn sys_folder(&self) -> String;

    fn find_dolphin_executable(&self) -> BoxFuture<'_, DolphinResult<String>>;
    fn clear_cache(&self) -> BoxFuture<'_, DolphinResult<()>>;
    fn import_config<'a>(&'a self, from_path: &'a str) -> BoxFuture<'a, DolphinResult<()>>;
    fn validate<'a>(&'a self, options: ValidateOptions<'a>) -> BoxFuture<'a, DolphinResult<()>>;
    fn download_and_install<'a>(&'a self, options: DownloadAndInstallOptions<'a>) -> BoxFuture<'a, DolphinResult<()>>;
    fn add_game_path<'a>(&'a self, game_dir: &'a str) -> BoxFuture<'a, DolphinResult<()>>;
    fn get_settings(&self) -> BoxFuture<'_, DolphinResult<SyncedDolphinSettings>>;
    fn update_settings(&self, options: PartialSyncedDolphinSettings) -> BoxFuture<'_, DolphinResult<()>>;
    fn get_dolphin_version(&self) -> BoxFuture<'_, DolphinResult<Option<String>>>;
    fn find_play_key(&self) -> BoxFuture<'_, DolphinResult<String>>;
}

/// `DolphinService.joinRoomInGame`'s answer (room_handoff), under the page's name.
pub type JoinRoomInGameResult = RoomHandOffResult;
