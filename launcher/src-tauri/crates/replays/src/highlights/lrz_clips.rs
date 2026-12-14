//! L+R+Z clips (Project Clippi's button-input highlights; DESIGN.md, 2026-10-20): a player pressing
//! L, R and Z together, for a frame or more, marks a clip of the CLIP_BEFORE frames before the hold
//! and CLIP_AFTER after it, and the next one counts only LOCKOUT frames later. Found after the game
//! in the recorded pads, so every replay's presses count, those made before this was written too.
//! The game only says "Clip Saved" (Dolphin's ReplayRecorder.cpp ClipWatch, on the presses found
//! here: keep the two in step).
//!
//! A press meant as a clip is a tap: 7 in 122 replays (2026-10-24) were down 6 to 16 frames, none 30
//! (half a second, the first threshold, which found none of them). Any press counts (no game
//! situation presses all three without meaning a clip); in those replays nothing else had the three
//! down at all, and over the first research's 167 replays they were down together in play 5 times, 4
//! frames at most.
//!
//! A press after the match's last frame, while the game still shows its end (GAME!, before it goes
//! back to the CSS), clips the match's last CLIP_BEFORE frames as a press in the match does
//! (2026-11-14). Those buttons are not in the match's pads: Dolphin keeps the recording player's
//! after the end and adds them to the file (Timeline.after, the AFTR chunk). The hold and the
//! lockout run on across the end, so a press held over it or right after a clip near the end makes
//! no second clip.
//!
//! (launcher/src/replays/highlights/lrz_clips.ts)

use super::replay_frames::{Timeline, PAD_KEPT};
use super::types::CLIP_BEFORE_SECONDS;

/// L+R+Z (GameCube pad bits), the hotkey of a player who set none.
// TODO(port): use ppo_common's clip_hotkey (launcher/src/common/clip_hotkey.ts DEFAULT_CLIP_BUTTONS).
pub const DEFAULT_CLIP_BUTTONS: u32 = 0x0070;

// gfPadStatus +0x0 (u32, big-endian): L, R and Z are in the low byte. Since 2026-11-03 the player
// sets the buttons (Settings > Clips > Manual Clip Hotkey, common/clip_hotkey): any of the low 13
// bits, so the low two bytes.
const LRZ: u32 = DEFAULT_CLIP_BUTTONS;
fn held(pads: &[u8], f: usize) -> u32 {
    ((pads[f * PAD_KEPT + 2] as u32) << 8) | pads[f * PAD_KEPT + 3] as u32
}
pub const HOLD_FRAMES: usize = 1;
// Project Clippi's defaults: 20 s before, 2 s after, a 5 s lockout.
pub const CLIP_BEFORE: usize = CLIP_BEFORE_SECONDS as usize * 60;
pub const CLIP_AFTER: usize = 2 * 60;
pub const LOCKOUT: usize = 5 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LrzClip {
    /// Timeline player index.
    pub player: usize,
    /// Timeline index of the frame the hold reached HOLD_FRAMES (the last frame for a press after the end).
    pub frame: usize,
    pub start: usize,
    pub end: usize,
}

/// The longest L+R+Z hold of a player, in frames (for checking the threshold against real games).
pub fn longest_lrz_hold(t: &Timeline, player: usize) -> usize {
    let pads = &t.pads[player];
    let mut run = 0;
    let mut best = 0;
    for f in 0..t.frames {
        run = if pads[f * PAD_KEPT + 3] as u32 & LRZ == LRZ { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}

/// The clips of the given players (timeline indices), in frame order: presses of `buttons` (all
/// held together; `None`: L+R+Z).
pub fn find_lrz_clips(t: &Timeline, players: &[usize], buttons: Option<u32>) -> Vec<LrzClip> {
    let buttons = buttons.unwrap_or(LRZ);
    let mut out: Vec<LrzClip> = Vec::new();
    if buttons == 0 || t.frames == 0 {
        return out;
    }
    let last = t.frames - 1;
    for player in players.iter().copied() {
        let pads = &t.pads[player];
        let after: &[u16] = match &t.after {
            Some(after) if t.players.get(player).is_some_and(|p| p.port == after.port) => &after.buttons,
            _ => &[],
        };
        let mut run = 0;
        let mut locked_until = 0;
        for f in 0..t.frames + after.len() {
            let down = if f < t.frames { held(pads, f) } else { after[f - t.frames] as u32 };
            run = if down & buttons == buttons { run + 1 } else { 0 };
            if run == HOLD_FRAMES && f >= locked_until {
                if f <= last {
                    out.push(LrzClip {
                        player,
                        frame: f,
                        start: (f + 1).saturating_sub(HOLD_FRAMES + CLIP_BEFORE),
                        end: (f + CLIP_AFTER).min(last),
                    });
                } else {
                    // After the end: the match's last frames, as a press on its last frame.
                    out.push(LrzClip { player, frame: last, start: last.saturating_sub(CLIP_BEFORE), end: last });
                    break;
                }
                locked_until = f + LOCKOUT;
            }
        }
    }
    // (A stable sort, as JavaScript's: clips of two players on one frame stay in the players' order.)
    out.sort_by_key(|c| c.frame);
    out
}
