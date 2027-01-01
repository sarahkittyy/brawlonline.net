//! A replay's stars on the playback Dolphin's seek bar when it is played as a replay (not from a
//! highlights list): every highlight found in it, every hotkey (L+R+Z) clip and every manual clip
//! of it. A star plays its clip in the running match and pauses at its end
//! (Core/Rollback/ReplayPlayback.h, `marks`).

use std::collections::HashSet;
use std::future::Future;

use serde::{Deserialize, Serialize};

use super::types::{ManualClip, ReplayHighlights};
use crate::js;

/// As many as Dolphin takes (ReplayPlayback.cpp MAX_MARKS).
pub const MAX_REPLAY_MARKS: usize = 500;

/// A star on the playback Dolphin's seek bar, of the replay `path`, with its keys in the order this
/// file writes them: it goes to Dolphin's request file as it is.
// ppo_dolphin_base::types::PlaybackMark is the same type with `path` written last (and optional):
// the request file's bytes need this order for a replay's marks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackMark {
    pub path: String,
    #[serde(serialize_with = "js::ser_f64")]
    pub start_frame: f64,
    #[serde(serialize_with = "js::ser_f64")]
    pub end_frame: f64,
    pub position: i64,
}

/// `path`'s stars: its highlights, hotkey clips and manual clips, by where they start, each once.
pub fn replay_marks(path: &str, highlights: Option<&ReplayHighlights>, manual_clips: &[ManualClip]) -> Vec<PlaybackMark> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<PlaybackMark> = Vec::new();
    let mut add = |start_frame: f64, end_frame: f64| {
        if !start_frame.is_finite() || !end_frame.is_finite() || end_frame < start_frame || start_frame < 0.0 {
            return;
        }
        let key = format!("{}|{}", js::number_to_string(start_frame), js::number_to_string(end_frame));
        if !seen.insert(key) {
            return;
        }
        out.push(PlaybackMark { path: path.to_string(), start_frame, end_frame, position: 0 });
    };
    if let Some(found) = highlights {
        for h in &found.highlights {
            add(h.start_frame as f64, h.end_frame as f64);
        }
        for c in &found.clips {
            add(c.start_frame as f64, c.end_frame as f64);
        }
    }
    for c in manual_clips {
        if c.path == path {
            add(c.start_frame, c.end_frame);
        }
    }
    // (Every number here is finite, so the order is a whole one; the sort keeps ties as they were.)
    out.sort_by(|a, b| compare(a.start_frame, b.start_frame).then(compare(a.end_frame, b.end_frame)));
    out
}

/// Takes out of `found` the hotkey clips of `path` the player removed from the lists (`removedHotkeyClips`,
/// src/renderer/.../highlights/hotkey_clips.ts: `<replay path>|<start frame>|<end frame>`).
pub fn without_removed_clips(path: &str, mut found: ReplayHighlights, removed: &[String]) -> ReplayHighlights {
    if !removed.is_empty() {
        found.clips.retain(|c| !removed.contains(&format!("{path}|{}|{}", c.start_frame, c.end_frame)));
    }
    found
}

/// `a - b` as a sort's answer, for finite numbers (-0 and 0 are the same).
fn compare(a: f64, b: f64) -> std::cmp::Ordering {
    a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
}

/// Every replay's of a request, up to Dolphin's limit (a replay whose highlights can't be read has
/// its manual clips).
pub async fn request_marks<F, Fut, E>(paths: &[String], get_highlights: F, manual_clips: &[ManualClip]) -> Vec<PlaybackMark>
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Result<ReplayHighlights, E>>,
{
    let mut out: Vec<PlaybackMark> = Vec::new();
    let mut asked: HashSet<&str> = HashSet::new();
    for path in paths {
        if !asked.insert(path.as_str()) {
            continue;
        }
        let found = get_highlights(path.clone()).await.ok();
        out.extend(replay_marks(path, found.as_ref(), manual_clips));
        if out.len() >= MAX_REPLAY_MARKS {
            break;
        }
    }
    out.truncate(MAX_REPLAY_MARKS);
    out
}
