//! A whole match as one clip (the replays list's Render to video).
//!
//! (launcher/src/replays/highlights/match_frames.ts)

use super::replay_frames::read_timeline;
use super::types::HighlightPlayItem;
use crate::replay_format::read_replay_header;

/// A whole match as one clip: from its first frame recorded to its last, the frames playback seeks.
/// From ENDG, else (a game that crashed has none) from the frames themselves. The error is the
/// message of what the TypeScript throws.
pub fn match_frames(full_path: &str) -> Result<HighlightPlayItem, String> {
    let header = read_replay_header(full_path).map_err(|e| e.message().to_string())?;
    if let Some(end) = &header.end {
        if end.first_frame >= 0 && end.last_frame >= end.first_frame {
            return Ok(HighlightPlayItem { path: full_path.to_string(), start_frame: end.first_frame, end_frame: end.last_frame });
        }
    }
    let t = read_timeline(full_path).map_err(|e| e.message().to_string())?;
    if t.frames == 0 {
        return Err("This replay has no frames to render.".into());
    }
    Ok(HighlightPlayItem { path: full_path.to_string(), start_frame: t.first_frame, end_frame: t.first_frame + t.frames as i64 - 1 })
}
