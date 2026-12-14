//! What this crate's TypeScript imports from packages that were not ported when it was written:
//! the minimum of each, as it is there. Every item is listed in PORT_NOTES.md ("Needs from others")
//! with where it comes from, and is to be replaced by the other crate's.

use crate::js::{string_to_number, JsNumber};
use serde::{Deserialize, Serialize};
use ppo_common::node_error::NodeError;

// ---- @common/product ----
pub use ppo_common::product::DOLPHIN_INI_SECTION;

// ---- @common/chat_key ----
// TODO(port): use ppo_common::chat_key::ChatKeyPress
pub use ppo_common::chat_key::DEFAULT_CHAT_KEY;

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
pub use ppo_common::input_delay::{
    input_delay_for_game, input_delay_from_frames, match_offline_frames, INPUT_DELAY_AGGRESSIVE, INPUT_DELAY_MATCH_OFFLINE, INPUT_DELAY_NORMAL,
    INPUT_DELAY_SMOOTH, INPUT_DELAY_ZERO_FRAMES, INTERPOLATE_DELAY_FRAMES, MATCH_OFFLINE_FRAMES,
};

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
pub use ppo_common::file_exists::file_exists;

// ---- utils/remove_tree, utils/move_tree ----

/// `removeTree(p, { tries, delayMs })` (ppo-common's): `fs.promises.rm(p, { recursive: true,
/// force: true })` tried again up to `tries` times in all with a linear backoff while it fails with
/// an error a held file gives; the last error, Node's, is returned.
pub async fn remove_tree(p: &str, tries: u32, delay_ms: u64) -> Result<(), NodeError> {
    ppo_common::remove_tree::remove_tree_with(p, ppo_common::remove_tree::RemoveTreeOptions { tries, delay_ms: delay_ms as f64 }).await
}

pub use ppo_common::move_tree::MoveTreeOptions;

/// `moveTree(from, to, options)` (ppo-common's), its renames libuv's (`MoveFileExW`, which a
/// read-only file, a folder or a file another handle has open refuses with EPERM, where Rust's
/// rename replaces them) and its copy fallback Node's `cp`.
pub async fn move_tree(from: &str, to: &str, options: MoveTreeOptions<'_>) -> Result<(), NodeError> {
    ppo_common::move_tree::move_tree_using(
        std::path::Path::new(from),
        std::path::Path::new(to),
        options,
        |a, b| ppo_common::node_fs::rename(a.to_owned(), b.to_owned()),
        |a, b| ppo_common::node_fs::cp_recursive(a.to_owned(), b.to_owned()),
    )
    .await
}