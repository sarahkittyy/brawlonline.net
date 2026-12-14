//! What this crate's TypeScript imports from packages that were not ported when it was written:
//! the minimum of each, as it is there. Every item is listed in PORT_NOTES.md ("Needs from others")
//! with where it comes from, and is to be replaced by the other crate's.

use crate::js::{string_to_number, JsNumber};
use crate::node_errors::node_error_code;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
use std::time::Duration;

// ---- @common/product ----
// TODO(port): use ppo_common::product::DOLPHIN_INI_SECTION

/// Online settings the launcher syncs live in the `[Online]` section of `Config/Dolphin.ini`.
pub const DOLPHIN_INI_SECTION: &str = "Online";

// ---- @common/chat_key ----
// TODO(port): use ppo_common::chat_key::{DEFAULT_CHAT_KEY, ChatKeyPress}

/// Dolphin's own default binding.
pub const DEFAULT_CHAT_KEY: &str = "`T`";

/// The parts of a `KeyboardEvent` the chat key is made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatKeyPress {
    pub code: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctrl_key: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt_key: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift_key: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_key: Option<bool>,
}

// ---- @common/input_delay ----
// TODO(port): use ppo_common::input_delay::{INPUT_DELAY_ZERO_FRAMES, input_delay_for_game, normalize_input_delay}

pub const INPUT_DELAY_NORMAL: i32 = 0;
pub const INPUT_DELAY_AGGRESSIVE: i32 = -1;
pub const INPUT_DELAY_SMOOTH: i32 = -2;
pub const INPUT_DELAY_ZERO_FRAMES: i32 = -3;
pub const INPUT_DELAY_MATCH_OFFLINE: i32 = -4;
pub const MATCH_OFFLINE_FRAMES: i32 = 2;
/// The frames of input delay EmissaryRecomp's Interpolate adds: it shows a frame once the next one is made.
pub const INTERPOLATE_DELAY_FRAMES: i32 = 1;

/// The frames Match Offline plays: `MATCH_OFFLINE_FRAMES`, less the frame Interpolate already adds.
pub fn match_offline_frames(interpolates: bool) -> i32 {
    (MATCH_OFFLINE_FRAMES - if interpolates { INTERPOLATE_DELAY_FRAMES } else { 0 }).max(0)
}

/// A number of frames as the setting stores it (0 as -3).
pub fn input_delay_from_frames(frames: i32) -> i32 {
    if frames == 0 {
        INPUT_DELAY_ZERO_FRAMES
    } else {
        frames
    }
}

/// A stored value as the launcher uses it: a profile, one of the frames or Match Offline, else Normal.
pub fn normalize_input_delay(n: f64) -> i32 {
    // Profiles 0, -1, -2; Match Offline -4; 0 frames -3; 1-8 frames.
    if n.trunc() == n && (-4.0..=8.0).contains(&n) {
        n as i32
    } else {
        INPUT_DELAY_NORMAL
    }
}

/// `normalizeInputDelay` of an ini value (a string): `Number(value)`, an empty one NaN.
pub fn normalize_input_delay_text(value: &str) -> i32 {
    normalize_input_delay(if crate::js::js_trim(value).is_empty() { f64::NAN } else { string_to_number(value) })
}

/// The setting as the game takes it (Dolphin.ini `[Online] InputDelay`, input-delay.json): Match Offline as its frames
/// for the picture the game is played with (`interpolates`: EmissaryRecomp interpolating), anything else as it is.
pub fn input_delay_for_game(setting: f64, interpolates: bool) -> i32 {
    let normalized = normalize_input_delay(setting);
    if normalized == INPUT_DELAY_MATCH_OFFLINE {
        input_delay_from_frames(match_offline_frames(interpolates))
    } else {
        normalized
    }
}

// ---- @common/input_display ----
// TODO(port): use ppo_common::input_display::InputDisplaySettings

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InputDisplaySettings {
    pub enabled: bool,
    /// The box's left edge, per mille of the game's width (0-1000).
    pub x: JsNumber,
    /// The box's top edge, per mille of the game's height.
    pub y: JsNumber,
    /// The box's width, per mille of the game's width.
    pub width: JsNumber,
}

// ---- @common/clip_resolution ----
// TODO(port): use ppo_common::clip_resolution::ClipResolution

/// A rendered video's height (Settings > Clips): 480, 720, 1080 or 1440.
pub type ClipResolution = u32;

// ---- @replays/highlights/types ----
// TODO(port): use ppo_replays::highlights::types::{HighlightPlayItem, HighlightListView}

/// A row the playback Dolphin plays: the replay from `startFrame` to `endFrame`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightPlayItem {
    pub path: String,
    pub start_frame: JsNumber,
    pub end_frame: JsNumber,
}

/// What the playback Dolphin shows of the launcher's list (highlight_playlist.ts, ReplayPlayback.h).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HighlightListView {
    pub marks: Vec<HighlightListMark>,
    pub nav: HighlightListNav,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightListMark {
    pub start_frame: JsNumber,
    pub end_frame: JsNumber,
    pub position: JsNumber,
}

/// `clips` false: a list of replays (the Replays tab's), << >> only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightListNav {
    pub position: JsNumber,
    pub total: JsNumber,
    pub has_prev_replay: bool,
    pub has_next_replay: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clips: Option<bool>,
}

// ---- utils/file_exists ----
// TODO(port): use ppo_common::file_exists::file_exists

pub async fn file_exists(file_path: &str) -> bool {
    tokio::fs::metadata(file_path).await.is_ok()
}

// ---- utils/remove_tree ----
// TODO(port): use ppo_common::remove_tree::remove_tree

/// The errors a file another program holds gives on Windows (and a folder still emptying).
const RETRY_CODES: [&str; 6] = ["EBUSY", "EPERM", "EACCES", "ENOTEMPTY", "EMFILE", "ENFILE"];

/// `fs.promises.rm(p, { recursive: true, force: true })`: a file or a folder tree; nothing there is fine.
async fn rm_recursive_force(p: &str) -> io::Result<()> {
    let meta = match tokio::fs::symlink_metadata(p).await {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let result =
        if meta.is_dir() { tokio::fs::remove_dir_all(p).await } else { tokio::fs::remove_file(p).await };
    match result {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// `removeTree(p, { tries, delayMs })`: tried again up to `tries` times in all with a linear backoff
/// while it fails with an error a held file gives. The last error is returned.
pub async fn remove_tree(p: &str, tries: u32, delay_ms: u64) -> io::Result<()> {
    let mut attempt: u32 = 1;
    loop {
        match rm_recursive_force(p).await {
            Ok(()) => return Ok(()),
            Err(err) => {
                if attempt >= tries || !RETRY_CODES.contains(&node_error_code(&err)) {
                    return Err(err);
                }
                tokio::time::sleep(Duration::from_millis(attempt as u64 * delay_ms)).await;
            }
        }
        attempt += 1;
    }
}

// ---- utils/move_tree ----
// TODO(port): use ppo_common::move_tree::move_tree

/// What Windows answers a rename with while another program has a file in the folder open.
const HELD_CODES: [&str; 3] = ["EPERM", "EACCES", "EBUSY"];

async fn copy_tree_new(from: &Path, to: &Path) -> io::Result<()> {
    // `fs.promises.cp(from, to, { recursive: true, errorOnExist: true, force: false })`.
    let meta = tokio::fs::metadata(from).await?;
    if meta.is_dir() {
        tokio::fs::create_dir_all(to).await?;
        let mut entries = tokio::fs::read_dir(from).await?;
        while let Some(entry) = entries.next_entry().await? {
            Box::pin(copy_tree_new(&entry.path(), &to.join(entry.file_name()))).await?;
        }
        Ok(())
    } else {
        if tokio::fs::symlink_metadata(to).await.is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("Target already exists: cp returned EEXIST ({} already exists)", to.display()),
            ));
        }
        tokio::fs::copy(from, to).await.map(|_| ())
    }
}

/// `moveTree(from, to, { copyFallback, log })` with its default tries (15) and delay (200 ms).
pub async fn move_tree(from: &str, to: &str, copy_fallback: bool, log: &(dyn Fn(String) + Send + Sync)) -> io::Result<()> {
    const TRIES: u32 = 15;
    const DELAY_MS: u64 = 200;
    let mut last_err: Option<io::Error> = None;
    for attempt in 1..=TRIES {
        match tokio::fs::rename(from, to).await {
            Ok(()) => {
                if attempt > 1 {
                    log(format!("Moved {from} to {to} on try {attempt}"));
                }
                return Ok(());
            }
            Err(err) => {
                if !HELD_CODES.contains(&node_error_code(&err)) {
                    return Err(err);
                }
                last_err = Some(err);
                if attempt < TRIES {
                    tokio::time::sleep(Duration::from_millis(attempt as u64 * DELAY_MS)).await;
                }
            }
        }
    }
    let last_err = last_err.expect("a rename that failed");
    if !copy_fallback {
        return Err(last_err);
    }
    log(format!("Could not move {from} to {to} ({last_err}): copying it instead"));
    if let Err(err) = copy_tree_new(Path::new(from), Path::new(to)).await {
        let _ = remove_tree(to, 10, 200).await;
        return Err(err);
    }
    if let Err(err) = remove_tree(from, 10, 200).await {
        log(format!("Could not delete {from} after copying it: {err}"));
    }
    Ok(())
}
