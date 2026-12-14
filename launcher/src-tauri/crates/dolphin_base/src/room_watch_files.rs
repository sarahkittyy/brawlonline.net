//! launcher/src/dolphin/room_watch_files.ts
//!
//! Room watch's clips (Online/RoomWatch.h; 2026-11-26, with Render). A player sitting out in a room watches the room's game in their own netplay game (Dolphin or
//! EmissaryRecomp), whose seek bar has Clip, "Save as highlight" and Render as the playback Dolphin's has. The game
//! keeps a clipped game in `<Online>/RoomWatch/<uid>.brep` (a game nobody clipped is never written) and says what was
//! clipped in `<Online>/room-watch-clips.json`:
//!   {version: 1, run, savedClips: [{path, startFrame, endFrame}], renderRequests: [{seq, path, startFrame, endFrame,
//!    music, clip, label?}], showRender?: {seq, id}}
//! the fields of the playback Dolphin's status (types.rs ReplayPlaybackStatus), `run` naming the game's run (`seq`
//! counts from 1 in each). The launcher's side of its seek bar (the colour, the renders' progress) is
//! `<Online>/room-watch-overlay.json`, the playback Dolphin's `<comm>.overlay.json`.
//!
//! This follows both while a netplay game is open: each new clips file is handed on as a status of the instance
//! ROOM_WATCH_INSTANCE_ID (manual_clips.ts keeps the clips, a copy of the game in <Root Replay Folder>/Spectated, as a
//! spectated game's; use_playback_overlay.ts renders what is asked), and the overlay is written when it changed.

use crate::js::{json_stringify, JsNumber};
use crate::node_path;
use crate::types::{PlaybackOverlayFile, RenderRequestItem, ReplayPlaybackStatus, SavedClip, ShowRender};
use ppo_core::Scope;
use serde_json::Value;

const LOG: Scope = Scope::new("dolphin/room-watch");

pub const ROOM_WATCH_CLIPS_FILE: &str = "room-watch-clips.json";
pub const ROOM_WATCH_OVERLAY_FILE: &str = "room-watch-overlay.json";
/// The clipped games' folder in `<Online>/` (manual_clips.ts copies them out as spectated games).
pub const ROOM_WATCH_FOLDER: &str = "RoomWatch";
/// The clips file is at most this large (500 clips and renders, as the game keeps at most).
const MAX_CLIPS_FILE: usize = 512 << 10;

/// `typeof v === "number" && Number.isFinite(v) && v >= 0`.
fn frame(v: Option<&Value>) -> Option<JsNumber> {
    v.and_then(Value::as_f64).filter(|x| x.is_finite() && *x >= 0.0).map(JsNumber)
}

fn string(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::to_string)
}

/// The clips file as a playback status (only its clip fields, each checked), or `None` when it isn't one.
pub fn parse_room_watch_clips(text: &str) -> Option<ReplayPlaybackStatus> {
    let raw: Value = serde_json::from_str(text).ok()?;
    // (`!raw || typeof raw !== "object"`; an array has no `version`.)
    let o = raw.as_object()?;
    if o.get("version").and_then(Value::as_f64) != Some(1.0) {
        return None;
    }
    let run = o.get("run")?.as_str()?.to_string();
    let list = |key: &str| o.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let saved_clips: Vec<SavedClip> = list("savedClips")
        .iter()
        .filter_map(|c| {
            Some(SavedClip {
                path: string(c.get("path"))?,
                start_frame: frame(c.get("startFrame"))?,
                end_frame: frame(c.get("endFrame"))?,
            })
        })
        .collect();
    let render_requests: Vec<RenderRequestItem> = list("renderRequests")
        .iter()
        .filter_map(|a| {
            Some(RenderRequestItem {
                seq: frame(a.get("seq"))?,
                path: string(a.get("path"))?,
                start_frame: frame(a.get("startFrame"))?,
                end_frame: frame(a.get("endFrame"))?,
                music: a.get("music")?.as_bool()?,
                clip: Some(a.get("clip") != Some(&Value::Bool(false))),
                label: string(a.get("label")),
            })
        })
        .collect();
    let show_render = o.get("showRender").and_then(|show| Some(ShowRender { seq: frame(show.get("seq"))?, id: string(show.get("id"))? }));
    Some(ReplayPlaybackStatus {
        run: Some(run),
        saved_clips: Some(saved_clips),
        render_requests: Some(render_requests),
        show_render,
        ..Default::default()
    })
}

pub struct RoomWatchFilesDeps {
    /// The open netplay game's `<User>/Online/`, or `None` when none is open.
    pub online_dir: Box<dyn Fn() -> Option<String> + Send + Sync>,
    /// The launcher's side of the seek bar, as the playback Dolphins get it (`None`: none).
    pub overlay: Box<dyn Fn() -> Option<PlaybackOverlayFile> + Send + Sync>,
    /// A clips file that changed.
    pub on_status: Box<dyn Fn(ReplayPlaybackStatus) + Send + Sync>,
}

#[derive(Default)]
struct State {
    clips_read: String,
    /// (dir, text)
    overlay_written: Option<(String, String)>,
}

pub struct RoomWatchFiles {
    deps: RoomWatchFilesDeps,
    /// Held by the tick that is going (the TypeScript's `busy`).
    state: tokio::sync::Mutex<State>,
}

impl RoomWatchFiles {
    pub fn new(deps: RoomWatchFilesDeps) -> Self {
        Self { deps, state: tokio::sync::Mutex::new(State::default()) }
    }

    /// One look at both files (a timer's; a tick still going is not run twice).
    pub async fn tick(&self) {
        let Ok(mut state) = self.state.try_lock() else {
            return;
        };
        if let Some(dir) = (self.deps.online_dir)().filter(|dir| !dir.is_empty()) {
            self.read_clips(&mut state, &dir).await;
            self.write_overlay(&mut state, &dir).await;
        }
    }

    async fn read_clips(&self, state: &mut State, dir: &str) {
        let Ok(bytes) = tokio::fs::read(node_path::join(&[dir, ROOM_WATCH_CLIPS_FILE])).await else {
            // (None: nothing clipped in this run of the game, which deletes the last run's at its start.)
            state.clips_read.clear();
            return;
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        // (`text.length`: UTF-16 units.)
        if text == state.clips_read || text.encode_utf16().count() > MAX_CLIPS_FILE {
            return;
        }
        let Some(status) = parse_room_watch_clips(&text) else {
            // (A file being replaced is renamed over whole: this is not one of ours.)
            return;
        };
        state.clips_read = text;
        (self.deps.on_status)(status);
    }

    async fn write_overlay(&self, state: &mut State, dir: &str) {
        // (`overlay ? ... : ""`: an overlay of `false`, `0` or `""` is none.)
        let overlay = (self.deps.overlay)().filter(|o| match &o.raw {
            Some(serde_json::Value::Bool(b)) => *b,
            Some(serde_json::Value::Number(n)) => n.as_f64() != Some(0.0),
            Some(serde_json::Value::String(s)) => !s.is_empty(),
            _ => true,
        });
        // (The page's object as `JSON.stringify` writes it: its numbers as V8 writes them.)
        let text = overlay
            .as_ref()
            .map(|o| match &o.raw {
                Some(raw) => crate::js::json_stringify_value(raw),
                None => json_stringify(o),
            })
            .unwrap_or_default();
        if state.overlay_written.as_ref().is_some_and(|(d, t)| d == dir && *t == text) {
            return;
        }
        let file = node_path::join(&[dir, ROOM_WATCH_OVERLAY_FILE]);
        let result: Result<(), crate::error::DolphinError> = async {
            if overlay.is_some() {
                let tmp = format!("{file}.tmp");
                tokio::fs::write(&tmp, &text).await.map_err(|e| crate::error::DolphinError::fs(&e, "open", &tmp))?;
                tokio::fs::rename(&tmp, &file).await.map_err(|e| crate::error::DolphinError::fs_dest(&e, "rename", &tmp, &file))?;
            } else {
                let _ = tokio::fs::remove_file(&file).await;
            }
            Ok(())
        }
        .await;
        match result {
            Ok(()) => state.overlay_written = Some((dir.to_string(), text)),
            Err(err) => LOG.warn(format!("room watch overlay: {err}")),
        }
    }
}
