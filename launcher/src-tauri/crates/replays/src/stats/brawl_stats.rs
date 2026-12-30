//! Slippi's per-game stats (slippi-js `StatsType`, what the replay stats page shows: overall,
//! kills, openings and conversions) from a `.brep`'s timeline (highlights/replay_frames.rs).
//!
//! slippi-js computes them from Melee's per-frame action states and its L-cancel flag. These are the
//! same computations as its stats computers (conversions, stocks, actions, inputs, and
//! `generateOverallStats` itself) over Brawl's status kinds (BrawlHeaders ft/fighter.h) and P+'s own
//! L-cancel counters, as verified in P+ (docs/brawl-memory-map.md "Per player"):
//!
//! - a wavedash is Jump_Squat → Jump → Escape_Air → Landing_Fall_Special (Melee's shape); a waveland
//!   the same without the jump squat;
//! - a dash dance turn is Dash → Turn_Dash (one frame) → Dash, not Melee's TURN;
//! - L-cancels are P+'s own decision: its count of aerial landings grows on the landing's frame, its
//!   count of L-cancelled ones with it when the landing was cancelled (a missed one with the first
//!   only). Replays from before 2026-11-08 have no counters: no L-cancels counted.
//!
//! The page reads two Melee lookups: a move's name (slippi-js `moves`, `MoveLandedType.moveId`) and
//! a KO's direction (slippi-js `animations.getDeathDirection`, `StockType.deathAnimation`). Their ids
//! are generic (move 14 is "Forward Air", dead state 1 a KO off the left side), so Brawl's moves and
//! KOs are written with them. A special is Neutral / Side / Up / Down B by the status it begins in
//! (0x112-0x115 for every fighter), or by the stick when B began it where a fighter goes straight to a
//! status of its own; it keeps that name until it ends. Frames are the replay's (playback's and the
//! highlights').
//!
//! Only what the page shows is computed: of the action counts, rolls, air dodges, spot dodges,
//! wavedashes, wavelands, dash dances, ledge grabs and L-cancels (the rest stay 0), and no combos
//! (the page reads none). Like slippi-js, everything is for singles: a game of 3 or 4 players gets
//! empty lists.
//!
//! The overall stats follow slippi-js's `generateOverallStats` (its
//! `dist/common/stats/overall.esm.js`).

use crate::highlights::detect_highlights::move_starts;
use crate::highlights::replay_frames::{read_timeline, ReadTimelineError, Timeline, PAD_KEPT};
use crate::js::{math_hypot, ser_f64, ser_f64_or_undefined};
use crate::replay_format::read_replay_header;
use ppo_ipc::js::undefined_if_none;
use serde::Serialize;
use std::collections::HashMap;

// Brawl's status kinds (BrawlHeaders ft/fighter.h).
const DASH: i32 = 0x03;
const TURN_DASH: i32 = 0x07;
const JUMP_SQUAT: i32 = 0x0a;
const JUMP: i32 = 0x0b;
const FALL_AERIAL: i32 = 0x0f;
const SQUAT: i32 = 0x11;
const SQUAT_RV: i32 = 0x15;
const LANDING_FALL_SPECIAL: i32 = 0x19;
const ESCAPE: i32 = 0x1e;
const ESCAPE_F: i32 = 0x1f;
const ESCAPE_B: i32 = 0x20;
const ESCAPE_AIR: i32 = 0x21;
const ATTACK: i32 = 0x24;
const ATTACK_100: i32 = 0x25;
const ATTACK_DASH: i32 = 0x26;
const ATTACK_S3: i32 = 0x27;
const ATTACK_HI3: i32 = 0x28;
const ATTACK_LW3: i32 = 0x29;
const ATTACK_S4_START: i32 = 0x2a;
const ATTACK_S4: i32 = 0x2c;
const ATTACK_LW4_START: i32 = 0x2d;
const ATTACK_LW4: i32 = 0x2f;
const ATTACK_HI4_START: i32 = 0x30;
const ATTACK_HI4: i32 = 0x32;
const ATTACK_AIR: i32 = 0x33;
const CATCH: i32 = 0x34;
const CATCH_ATTACK: i32 = 0x3a;
const THROW: i32 = 0x3c;
const CAPTURE_PULLED: i32 = 0x3d;
const CAPTURE_THROWN: i32 = 0x42;
const DAMAGE: i32 = 0x43;
const DAMAGE_FALL: i32 = 0x49;
const DOWN_STAND_ATTACK: i32 = 0x53;
const DOWN_DAMAGE: i32 = 0x54; // hit while down (Melee's jab reset)
const DAMAGE_SONG_START: i32 = 0x5c; // put to sleep (asleep and waking up follow)
const BIND: i32 = 0x5f; // paralyzed (Zero Suit Samus's Paralyzer)
const TREAD_DAMAGE: i32 = 0x6e; // footstooled
const TREAD_DAMAGE_AIR: i32 = 0x70;
const CLIFF_CATCH: i32 = 0x74;
const CLIFF_ATTACK: i32 = 0x76;
const SLIP_STAND_ATTACK: i32 = 0x8f; // trip attack
const DEAD: i32 = 0xbd;
const BURY: i32 = 0xc7; // buried, stuck, jumping out; then frozen (Ice) and
const ICE_JUMP: i32 = 0xcb; // jumping out of the ice
const STANDBY: i32 = 0x10b; // P+'s state after a KO (before the stock goes)
const SPECIALS: i32 = 0x112; // the specials from here on: Neutral, Side, Up, Down B, then each fighter's own statuses
const SPECIAL_LW: i32 = 0x115;

// Motion kinds.
const ATTACK_11: i32 = 0x48; // jab 1; 0x49, 0x4a are jabs 2 and 3
const ATTACK_13: i32 = 0x4a;
const ATTACK_AIR_N: i32 = 0x62; // N, F, B, Hi, Lw follow
const THROW_B: i32 = 0x72;
const THROW_F: i32 = 0x73;
const THROW_HI: i32 = 0x74;
const THROW_LW: i32 = 0x75;
const CLIFF_ATTACK_QUICK: i32 = 0xd7;
const CLIFF_ATTACK_SLOW: i32 = 0xdc;

// slippi-js move ids (generic names: moves.getMoveName).
const MOVE_MISC: i32 = 1;
const MOVE_JAB: [i32; 3] = [2, 3, 4];
const MOVE_RAPID_JABS: i32 = 5;
const MOVE_DASH_ATTACK: i32 = 6;
const MOVE_FTILT: i32 = 7;
const MOVE_UTILT: i32 = 8;
const MOVE_DTILT: i32 = 9;
const MOVE_FSMASH: i32 = 10;
const MOVE_USMASH: i32 = 11;
const MOVE_DSMASH: i32 = 12;
const MOVE_AERIALS: [i32; 5] = [13, 14, 15, 16, 17]; // nair, fair, bair, uair, dair
const MOVE_NEUTRAL_B: i32 = 18;
const MOVE_SIDE_B: i32 = 19;
const MOVE_UP_B: i32 = 20;
const MOVE_DOWN_B: i32 = 21;
const MOVE_GETUP_ATTACK: i32 = 50;
const MOVE_PUMMEL: i32 = 52;
const MOVE_FTHROW: i32 = 53;
const MOVE_BTHROW: i32 = 54;
const MOVE_UTHROW: i32 = 55;
const MOVE_DTHROW: i32 = 56;
const MOVE_EDGE_ATTACK_SLOW: i32 = 61;
const MOVE_EDGE_ATTACK: i32 = 62;

// slippi-js `animations.getDeathDirection`'s ids (Melee's dead states).
const DEAD_DOWN: i64 = 0;
const DEAD_LEFT: i64 = 1;
const DEAD_RIGHT: i64 = 2;
const DEAD_UP: i64 = 3;

/// Damage below this between two frames is float noise, not a hit.
const DAMAGE_EPSILON: f64 = 0.05;

// Pads (gfPadStatus, GameCube bits; sticks ±127 at full tilt, triggers 0-255).
const BUTTON_B: u32 = 0x200;
const STICK_FULL: f64 = 127.0;
/// slippi-js's stick region threshold (0.2875 of full tilt).
const STICK_REGION: f64 = 0.2875 * STICK_FULL;
/// How far the stick goes for a Side, Up or Down B (from where 0x112-0x115 begin in recorded games).
const SPECIAL_STICK: f64 = 55.0;
/// slippi-js counts a trigger press past 0.3.
const TRIGGER_PRESS: f64 = 0.3 * 255.0;
/// A special's B press is found at most this many frames before the move began (a buffered press).
const SPECIAL_LOOKBACK: usize = 10;
/// slippi-js `Timers.PUNISH_RESET_FRAMES`.
const PUNISH_RESET_FRAMES: u32 = 45;

fn is_damaged(s: i32) -> bool {
    (DAMAGE..=DAMAGE_FALL).contains(&s) || s == DOWN_DAMAGE || (TREAD_DAMAGE..=TREAD_DAMAGE_AIR).contains(&s)
}
fn is_grabbed(s: i32) -> bool {
    (CAPTURE_PULLED..=CAPTURE_THROWN).contains(&s)
}
/// Held by an opponent's special: bitten, clung, swallowed, carried, captured (P+'s Brawl statuses).
fn is_command_grabbed(s: i32) -> bool {
    (0xcc..=0xdb).contains(&s) || (0xe6..=0xec).contains(&s) || s == 0xee || (0x102..=0x109).contains(&s)
}
/// Put out of action by a hit: asleep, paralyzed, buried or frozen. A frozen fighter flies in this
/// status, not in a damage one, up to the blast zone. (Not a hold: damage taken in it is a hit only
/// with a hit record, as in hitstun, or the off-screen bubble's 1% would be one: `is_hit`.)
fn is_disabled(s: i32) -> bool {
    (DAMAGE_SONG_START..=BIND).contains(&s) || (BURY..=ICE_JUMP).contains(&s)
}
fn is_in_control(s: i32) -> bool {
    s <= JUMP_SQUAT || (SQUAT..=SQUAT_RV).contains(&s) || (s > ATTACK && s <= ATTACK_HI4) || s == CATCH
}
fn is_dead(s: i32) -> bool {
    s == DEAD || s == STANDBY
}
/// Melee's CONTROLLED_JUMP range without the knee bend: jumps and falls.
fn is_airborne_jump(s: i32) -> bool {
    (JUMP..=FALL_AERIAL).contains(&s)
}
fn is_attack(s: i32) -> bool {
    (ATTACK..=ATTACK_AIR).contains(&s)
        || s == CATCH_ATTACK
        || s == THROW
        || s == DOWN_STAND_ATTACK
        || s == CLIFF_ATTACK
        || s == SLIP_STAND_ATTACK
        || s >= SPECIALS
}

/// A pad byte (what is past the end reads as 0: replay_frames.rs `Timeline.pads`).
fn pad(pads: &[u8], f: usize, k: usize) -> u8 {
    pads.get(f * PAD_KEPT + k).copied().unwrap_or(0)
}
fn buttons_at(pads: &[u8], f: usize) -> u32 {
    u32::from_be_bytes([pad(pads, f, 0), pad(pads, f, 1), pad(pads, f, 2), pad(pads, f, 3)])
}
fn stick_at(pads: &[u8], f: usize, c: bool) -> (f64, f64) {
    (pad(pads, f, if c { 6 } else { 4 }) as i8 as f64, pad(pads, f, if c { 7 } else { 5 }) as i8 as f64)
}

/// Neutral / Side / Up / Down B by a stick: up and down go before the side (a diagonal is Up or Down B).
fn special_from_stick((x, y): (f64, f64)) -> i32 {
    if y.abs() >= SPECIAL_STICK {
        return if y > 0.0 { MOVE_UP_B } else { MOVE_DOWN_B };
    }
    if x.abs() >= SPECIAL_STICK {
        return MOVE_SIDE_B;
    }
    MOVE_NEUTRAL_B
}

/// The special a status is for every fighter; `None` for a fighter's own.
fn special_of_status(s: i32) -> Option<i32> {
    (SPECIALS..=SPECIAL_LW).contains(&s).then(|| MOVE_NEUTRAL_B + (s - SPECIALS))
}

/// Which special began at `start`: the stick at its B press, else the C-stick (P+'s C-stick specials).
fn special_at(pads: &[u8], start: usize) -> i32 {
    let mut f = start;
    while f >= start.saturating_sub(SPECIAL_LOOKBACK).max(1) {
        if buttons_at(pads, f) & BUTTON_B != 0 && buttons_at(pads, f - 1) & BUTTON_B == 0 {
            return special_from_stick(stick_at(pads, f, false));
        }
        f -= 1;
    }
    let c = stick_at(pads, start, true);
    if math_hypot(c.0, c.1) >= STICK_REGION {
        special_from_stick(c)
    } else {
        special_from_stick(stick_at(pads, start, false))
    }
}

/// The slippi-js move id of the move a fighter begins at frame `f` (its status and motion).
fn move_id_at(t: &Timeline, p: usize, f: usize) -> i32 {
    let s = t.status[p][f];
    let m = t.motion[p][f];
    if s >= SPECIALS {
        return special_of_status(s).unwrap_or_else(|| special_at(&t.pads[p], f));
    }
    match s {
        ATTACK => {
            return if (ATTACK_11..=ATTACK_13).contains(&m) { MOVE_JAB[(m - ATTACK_11) as usize] } else { MOVE_JAB[0] };
        }
        ATTACK_100 => return MOVE_RAPID_JABS,
        ATTACK_DASH => return MOVE_DASH_ATTACK,
        ATTACK_S3 => return MOVE_FTILT,
        ATTACK_HI3 => return MOVE_UTILT,
        ATTACK_LW3 => return MOVE_DTILT,
        ATTACK_AIR => {
            return if m >= ATTACK_AIR_N && m < ATTACK_AIR_N + 5 { MOVE_AERIALS[(m - ATTACK_AIR_N) as usize] } else { MOVE_MISC };
        }
        CATCH_ATTACK => return MOVE_PUMMEL,
        THROW => {
            return match m {
                THROW_F => MOVE_FTHROW,
                THROW_B => MOVE_BTHROW,
                THROW_HI => MOVE_UTHROW,
                THROW_LW => MOVE_DTHROW,
                _ => MOVE_MISC,
            };
        }
        DOWN_STAND_ATTACK | SLIP_STAND_ATTACK => return MOVE_GETUP_ATTACK,
        CLIFF_ATTACK => {
            return match m {
                CLIFF_ATTACK_SLOW => MOVE_EDGE_ATTACK_SLOW,
                CLIFF_ATTACK_QUICK => MOVE_EDGE_ATTACK,
                _ => MOVE_MISC,
            };
        }
        _ => {}
    }
    if (ATTACK_S4_START..=ATTACK_S4).contains(&s) {
        return MOVE_FSMASH;
    }
    if (ATTACK_LW4_START..=ATTACK_LW4).contains(&s) {
        return MOVE_DSMASH;
    }
    if (ATTACK_HI4_START..=ATTACK_HI4).contains(&s) {
        return MOVE_USMASH;
    }
    MOVE_MISC
}

/// For each frame, the move id of the newest attack the fighter had begun by then (Melee's "last
/// attack landed" for a hit: a projectile hits after its thrower has moved on).
fn last_attacks(t: &Timeline, p: usize, starts: &[i32]) -> Vec<i32> {
    let mut out = vec![MOVE_MISC; t.frames];
    let mut current = MOVE_MISC;
    for f in 0..t.frames {
        let s = t.status[p][f];
        // A move's id is taken when it begins (a special's later states, an aerial's landing: the same move).
        let begins = if f > 0 && s >= SPECIALS && t.status[p][f - 1] >= SPECIALS {
            // `starts` also changes when a special's animation does (Meta Knight's cape, its stick held to
            // a side by then): it is another special only once it enters another one's status.
            s != t.status[p][f - 1] && special_of_status(s).is_some()
        } else {
            is_attack(s) && (f == 0 || starts[f] != starts[f - 1])
        };
        if begins {
            current = move_id_at(t, p, f);
        }
        out[f] = current;
    }
    out
}

/// Where a KO went, as slippi-js's dead states: the fighter's position on the frame it was KO'd
/// against typical P+ blast zones (left/right ~224, top ~190, bottom ~115), the farthest past wins.
fn death_direction(t: &Timeline, p: usize, lost_at: usize) -> i64 {
    let mut f = lost_at;
    let mut g = lost_at;
    loop {
        if t.status[p][g] == DEAD && (g == 0 || t.status[p][g - 1] != DEAD) {
            f = g;
            break;
        }
        if g == lost_at.saturating_sub(300) {
            break;
        }
        g -= 1;
    }
    let x = t.x[p][f] as f64;
    let y = t.y[p][f] as f64;
    let side = x.abs() / 224.0;
    let up = y / 190.0;
    let down = -y / 115.0;
    if up >= side && up >= down {
        return DEAD_UP;
    }
    if down >= side {
        return DEAD_DOWN;
    }
    if x < 0.0 {
        DEAD_LEFT
    } else {
        DEAD_RIGHT
    }
}

/// Whether a damage rise at frame `f` is a hit: the victim's hit record (Timeline.hit_record) changed
/// on it or the frame after, the victim was held the frame before (a throw writes none), or the rise
/// put it in another state (a hit on a sleeping fighter wrote none). Otherwise the damage is from no
/// one (the off-screen bubble's 1% a second, some stages) or the repeat hit of a multi-hit; a file
/// without the record counts every rise.
fn is_hit(t: &Timeline, v: usize, f: usize) -> bool {
    let Some(record) = t.hit_record.as_ref().and_then(|r| r.get(v)).filter(|_| f != 0) else {
        return true;
    };
    let before = t.status[v][f - 1];
    record[f] != record[f - 1]
        || (f + 1 < t.frames && record[f + 1] != record[f])
        || is_grabbed(before)
        || is_command_grabbed(before)
        || t.status[v][f] != before
}

/// Fighter indices in the timeline.
#[derive(Clone, Copy)]
struct Pair {
    player: usize,
    opponent: usize,
}

fn pairs(t: &Timeline) -> Vec<Pair> {
    if t.players.len() == 2 {
        vec![Pair { player: 0, opponent: 1 }, Pair { player: 1, opponent: 0 }]
    } else {
        Vec::new()
    }
}

/// slippi-js `MoveLandedType`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveLanded {
    pub player_index: i64,
    pub frame: i64,
    pub move_id: i64,
    pub hit_count: i64,
    #[serde(serialize_with = "ser_f64")]
    pub damage: f64,
}

/// slippi-js `ConversionType`. A field that is `undefined` there (an opening still going at the
/// last frame has no end) is `None`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversion {
    pub player_index: i64,
    pub last_hit_by: i64,
    pub start_frame: i64,
    #[serde(serialize_with = "undefined_if_none")]
    pub end_frame: Option<i64>,
    #[serde(serialize_with = "ser_f64")]
    pub start_percent: f64,
    #[serde(serialize_with = "ser_f64")]
    pub current_percent: f64,
    #[serde(serialize_with = "ser_f64_or_undefined")]
    pub end_percent: Option<f64>,
    pub moves: Vec<MoveLanded>,
    pub did_kill: bool,
    pub opening_type: String,
}

/// slippi-js `StockType`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stock {
    pub player_index: i64,
    pub start_frame: i64,
    #[serde(serialize_with = "undefined_if_none")]
    pub end_frame: Option<i64>,
    #[serde(serialize_with = "ser_f64")]
    pub start_percent: f64,
    #[serde(serialize_with = "ser_f64_or_undefined")]
    pub end_percent: Option<f64>,
    #[serde(serialize_with = "ser_f64")]
    pub current_percent: f64,
    pub count: i64,
    #[serde(serialize_with = "undefined_if_none")]
    pub death_animation: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SuccessSlow {
    pub success: i64,
    pub slow: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SuccessFail {
    pub success: i64,
    pub fail: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct AttackCount {
    pub jab1: i64,
    pub jab2: i64,
    pub jab3: i64,
    pub jabm: i64,
    pub dash: i64,
    pub ftilt: i64,
    pub utilt: i64,
    pub dtilt: i64,
    pub fsmash: i64,
    pub usmash: i64,
    pub dsmash: i64,
    pub nair: i64,
    pub fair: i64,
    pub bair: i64,
    pub uair: i64,
    pub dair: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ThrowCount {
    pub up: i64,
    pub forward: i64,
    pub back: i64,
    pub down: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct GroundTechCount {
    pub away: i64,
    #[serde(rename = "in")]
    pub inward: i64,
    pub neutral: i64,
    pub fail: i64,
}

/// slippi-js `ActionCountsType`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionCounts {
    pub player_index: i64,
    pub wavedash_count: i64,
    pub waveland_count: i64,
    pub air_dodge_count: i64,
    pub dash_dance_count: i64,
    pub spot_dodge_count: i64,
    pub ledgegrab_count: i64,
    pub roll_count: i64,
    pub taunt_count: i64,
    pub edge_cancel_count: SuccessSlow,
    pub l_cancel_count: SuccessFail,
    pub attack_count: AttackCount,
    pub grab_count: SuccessFail,
    pub throw_count: ThrowCount,
    pub ground_tech_count: GroundTechCount,
    pub wall_tech_count: SuccessFail,
}

/// slippi-js `RatioType`: `ratio` is `undefined` where the total is 0.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Ratio {
    #[serde(serialize_with = "ser_f64")]
    pub count: f64,
    #[serde(serialize_with = "ser_f64")]
    pub total: f64,
    #[serde(serialize_with = "ser_f64_or_undefined")]
    pub ratio: Option<f64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct InputCounts {
    pub buttons: i64,
    pub triggers: i64,
    pub cstick: i64,
    pub joystick: i64,
    pub total: i64,
}

/// slippi-js `OverallType`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overall {
    pub player_index: i64,
    pub input_counts: InputCounts,
    pub conversion_count: i64,
    #[serde(serialize_with = "ser_f64")]
    pub total_damage: f64,
    pub kill_count: i64,
    pub successful_conversions: Ratio,
    pub inputs_per_minute: Ratio,
    pub digital_inputs_per_minute: Ratio,
    pub openings_per_kill: Ratio,
    pub damage_per_opening: Ratio,
    pub neutral_win_ratio: Ratio,
    pub counter_hit_ratio: Ratio,
    pub beneficial_trade_ratio: Ratio,
}

/// slippi-js `StatsType`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub game_complete: bool,
    pub last_frame: i64,
    pub playable_frame_count: i64,
    pub stocks: Vec<Stock>,
    pub conversions: Vec<Conversion>,
    /// Always empty: the page reads none.
    pub combos: Vec<serde_json::Value>,
    pub action_counts: Vec<ActionCounts>,
    pub overall: Vec<Overall>,
}

/// slippi-js ConversionComputer.
fn conversions(t: &Timeline, starts: &[Vec<i32>], attacks: &[Vec<i32>]) -> Vec<Conversion> {
    let mut out: Vec<Conversion> = Vec::new();
    let frame = |f: usize| t.first_frame + f as i64;
    let index = |i: usize| t.players[i].port - 1;
    for Pair { player: a, opponent: v } in pairs(t) {
        // The opening going on (its place in `out`) and its move being landed (its place in its moves).
        let mut current: Option<usize> = None;
        let mut landing: Option<usize> = None;
        let mut reset_counter: u32 = 0;
        // The attacker's move (its start frame) that hit last.
        let mut last_hit_move: Option<i32> = None;
        let damage = &t.damage[v];
        let status = &t.status[v];
        for f in 0..t.frames {
            let s = status[f];
            let held = is_damaged(s) || is_grabbed(s) || is_command_grabbed(s) || is_disabled(s);
            let taken = if f > 0 { damage[f] as f64 - damage[f - 1] as f64 } else { 0.0 };
            if last_hit_move.is_some_and(|m| starts[a][f] != m) {
                last_hit_move = None;
            }
            if held {
                let at = *current.get_or_insert_with(|| {
                    out.push(Conversion {
                        player_index: index(v),
                        last_hit_by: index(a),
                        start_frame: frame(f),
                        end_frame: None,
                        start_percent: if f > 0 { damage[f - 1] as f64 } else { 0.0 },
                        current_percent: damage[f] as f64,
                        end_percent: None,
                        moves: Vec::new(),
                        did_kill: false,
                        opening_type: "unknown".into(),
                    });
                    out.len() - 1
                });
                // A rise with no hit record is not a new move: the one that hit last if it is still on
                // (a multi-hit's repeat), else nobody's (off-screen, after the KO's hit: GitHub #58).
                if taken > DAMAGE_EPSILON && (last_hit_move.is_some() || is_hit(t, v, f)) {
                    let hit_by = if f > 0 { f - 1 } else { f }; // the move that connected
                    let moves = &mut out[at].moves;
                    if last_hit_move.is_none() {
                        moves.push(MoveLanded {
                            player_index: index(a),
                            frame: frame(f),
                            move_id: attacks[a][hit_by] as i64,
                            hit_count: 0,
                            damage: 0.0,
                        });
                        landing = Some(moves.len() - 1);
                    }
                    if let Some(m) = landing {
                        moves[m].hit_count += 1;
                        moves[m].damage += taken;
                    }
                    last_hit_move = Some(starts[a][hit_by]);
                }
            }
            let Some(at) = current else {
                continue;
            };
            let c = &mut out[at];
            let lost_stock = f > 0 && t.stocks[v][f] < t.stocks[v][f - 1];
            // (A star or screen KO loses the stock ~130 frames after the KO: the percent stays the KO's.)
            if !lost_stock && !is_dead(s) {
                c.current_percent = damage[f] as f64;
            }
            if held {
                reset_counter = 0;
            }
            if (reset_counter == 0 && is_in_control(s)) || reset_counter > 0 {
                reset_counter += 1;
            }
            if lost_stock || reset_counter > PUNISH_RESET_FRAMES {
                c.did_kill = lost_stock;
                c.end_frame = Some(frame(f));
                c.end_percent = Some(if lost_stock {
                    c.current_percent
                } else if f > 0 {
                    damage[f - 1] as f64
                } else {
                    0.0
                });
                current = None;
                landing = None;
                reset_counter = 0;
            }
        }
    }
    out
}

/// slippi-js ConversionComputer._populateConversionTypes: trades, counter-attacks, neutral wins.
fn set_opening_types(conversions: &mut [Conversion]) {
    // The openings by the frame they began on, in the order those frames first came, then by frame.
    let mut by_start: Vec<(i64, Vec<usize>)> = Vec::new();
    for (i, c) in conversions.iter().enumerate() {
        match by_start.iter_mut().find(|(start, _)| *start == c.start_frame) {
            Some((_, group)) => group.push(i),
            None => by_start.push((c.start_frame, vec![i])),
        }
    }
    by_start.sort_by_key(|(start, _)| *start);
    let mut last_end_frame_by_opp_idx: HashMap<i64, Option<i64>> = HashMap::new();
    for (_, group) in &by_start {
        let is_trade = group.len() >= 2;
        for i in group {
            let c = &mut conversions[*i];
            last_end_frame_by_opp_idx.insert(c.player_index, c.end_frame);
            if is_trade {
                c.opening_type = "trade".into();
                continue;
            }
            let by = c.moves.last().map(|m| m.player_index).unwrap_or(c.player_index);
            let opp_end_frame = last_end_frame_by_opp_idx.get(&by).copied().flatten();
            // (`oppEndFrame && oppEndFrame > c.startFrame`: an end at frame 0 is no end.)
            let counter = opp_end_frame.is_some_and(|end| end != 0 && end > c.start_frame);
            c.opening_type = if counter { "counter-attack" } else { "neutral-win" }.into();
        }
    }
}

/// slippi-js StockComputer.
fn stocks(t: &Timeline) -> Vec<Stock> {
    let mut out: Vec<Stock> = Vec::new();
    for Pair { player: p, .. } in pairs(t) {
        let mut stock: Option<usize> = None;
        for f in 0..t.frames {
            let s = t.status[p][f];
            match stock {
                None => {
                    if is_dead(s) {
                        continue;
                    }
                    out.push(Stock {
                        player_index: t.players[p].port - 1,
                        start_frame: t.first_frame + f as i64,
                        end_frame: None,
                        start_percent: 0.0,
                        end_percent: None,
                        current_percent: 0.0,
                        count: t.stocks[p][f] as i64,
                        death_animation: None,
                    });
                    stock = Some(out.len() - 1);
                }
                Some(at) if f > 0 && t.stocks[p][f] < t.stocks[p][f - 1] => {
                    out[at].end_frame = Some(t.first_frame + f as i64);
                    out[at].end_percent = Some(out[at].current_percent);
                    out[at].death_animation = Some(death_direction(t, p, f));
                    stock = None;
                }
                Some(at) if !is_dead(s) => {
                    // (Kept from the KO on: a star KO loses the stock ~130 frames later.)
                    out[at].current_percent = t.damage[p][f] as f64;
                }
                Some(_) => {}
            }
        }
    }
    out
}

/// slippi-js ActionsComputer over Brawl's statuses, for the counts the page shows (each counted when
/// its status begins), and L-cancels from P+'s counters.
fn action_counts(t: &Timeline, p: usize) -> ActionCounts {
    let mut c = ActionCounts { player_index: t.players[p].port - 1, ..ActionCounts::default() };
    let st = &t.status[p];
    let mut last_air_dodge_end: i64 = -1;
    for f in 1..t.frames {
        // L-cancels: P+'s counters, on the landing's frame (one fighter instance: Zelda and Sheik count
        // apart). A file from before the counters has zeros: none counted.
        if t.kind[p][f] == t.kind[p][f - 1] {
            let landed = t.aerial_landings[p][f] as f64 - t.aerial_landings[p][f - 1] as f64;
            if landed > 0.0 && landed < 2.0 {
                if t.l_cancels[p][f] > t.l_cancels[p][f - 1] {
                    c.l_cancel_count.success += 1;
                } else {
                    c.l_cancel_count.fail += 1;
                }
            }
        }
        let s = st[f];
        let prev = st[f - 1];
        if s == prev {
            continue;
        }
        if f >= 2 && s == DASH && prev == TURN_DASH && st[f - 2] == DASH {
            c.dash_dance_count += 1;
        }
        if s == ESCAPE_F || s == ESCAPE_B {
            c.roll_count += 1;
        }
        if s == ESCAPE {
            c.spot_dodge_count += 1;
        }
        if s == ESCAPE_AIR {
            c.air_dodge_count += 1;
        }
        if s == CLIFF_CATCH {
            c.ledgegrab_count += 1;
        }
        handle_wavedash(&mut c, st, &t.y[p], f, &mut last_air_dodge_end);
    }
    c
}

/// slippi-js handleActionWavedash on frame `f` (a new status): a Landing_Fall_Special after an air
/// dodge or a jump is a wavedash when a jump squat came within the last 15 frames and the fighter
/// did not travel through the air to another height, else a waveland; its air dodge is not counted
/// as one (`last_air_dodge_end`: the last dodge a landing took, so no dodge is taken twice).
fn handle_wavedash(c: &mut ActionCounts, st: &[i32], ys: &[f32], f: usize, last_air_dodge_end: &mut i64) {
    let prev = st[f - 1];
    if st[f] != LANDING_FALL_SPECIAL || !(prev == ESCAPE_AIR || prev == JUMP_SQUAT || is_airborne_jump(prev)) {
        return;
    }
    const LOOKBACK: usize = 15;
    let from = (f + 1).saturating_sub(LOOKBACK);
    let recent = &st[from..=f];
    let dodge = recent.iter().rposition(|s| *s == ESCAPE_AIR);
    let mut kinds: Vec<i32> = recent.to_vec();
    kinds.sort_unstable();
    kinds.dedup();
    if let (2, Some(dodge)) = (kinds.len(), dodge) {
        // Only the dodge and the landing: a late air dodge, not a wavedash.
        *last_air_dodge_end = (from + dodge) as i64;
        return;
    }
    if let Some(dodge) = dodge {
        if (from + dodge) as i64 > *last_air_dodge_end {
            c.air_dodge_count -= 1;
            *last_air_dodge_end = (from + dodge) as i64;
        }
    }
    let Some(squat) = recent.iter().rposition(|s| *s == JUMP_SQUAT) else {
        c.waveland_count += 1;
        return;
    };
    let jump_frames = recent.iter().filter(|s| is_airborne_jump(**s)).count();
    let changed_y = (ys[f] as f64 - ys[from + squat] as f64).abs() > 0.1;
    if jump_frames >= 5 && changed_y {
        c.waveland_count += 1;
    } else {
        c.wavedash_count += 1;
    }
}

/// slippi-js InputComputer's per-player result (what generateOverallStats reads).
#[derive(Debug, Clone, Copy, Default)]
struct PlayerInput {
    player_index: i64,
    input_count: i64,
    joystick_input_count: i64,
    cstick_input_count: i64,
    button_input_count: i64,
    trigger_input_count: i64,
}

fn stick_region((x, y): (f64, f64)) -> u8 {
    let r = STICK_REGION;
    if x >= r && y >= r {
        return 1;
    }
    if x >= r && y <= -r {
        return 2;
    }
    if x <= -r && y <= -r {
        return 3;
    }
    if x <= -r && y >= r {
        return 4;
    }
    if y >= r {
        return 5;
    }
    if x >= r {
        return 6;
    }
    if y <= -r {
        return 7;
    }
    if x <= -r {
        return 8;
    }
    0
}

/// slippi-js InputComputer over the recorded pads.
fn inputs(t: &Timeline, p: usize) -> PlayerInput {
    let pads = &t.pads[p];
    let mut out = PlayerInput { player_index: t.players[p].port - 1, ..PlayerInput::default() };
    for f in 1..t.frames {
        let pressed = !buttons_at(pads, f - 1) & buttons_at(pads, f) & 0xfff;
        let n = pressed.count_ones() as i64;
        out.input_count += n;
        out.button_input_count += n;
        for c in [false, true] {
            let before = stick_region(stick_at(pads, f - 1, c));
            let now = stick_region(stick_at(pads, f, c));
            if now != before && now != 0 {
                out.input_count += 1;
                if c {
                    out.cstick_input_count += 1;
                } else {
                    out.joystick_input_count += 1;
                }
            }
        }
        for k in [8, 9] {
            if (pad(pads, f - 1, k) as f64) < TRIGGER_PRESS && pad(pads, f, k) as f64 >= TRIGGER_PRESS {
                out.input_count += 1;
                out.trigger_input_count += 1;
            }
        }
    }
    out
}

/// What generateOverallStats reads of the game's settings: the players (index, team).
struct SettingsPlayer {
    player_index: i64,
    team_id: Option<i64>,
}

/// slippi-js `getRatio`.
fn get_ratio(count: f64, total: f64) -> Ratio {
    // (`total ? count / total : undefined`: 0 and NaN are no total.)
    Ratio { count, total, ratio: if total != 0.0 && !total.is_nan() { Some(count / total) } else { None } }
}

/// The openings a player made (the first move's player; -1: an opening with no move), by type.
fn openings_of<'a>(conversions: &'a [Conversion], player_index: i64, opening_type: &str) -> Vec<&'a Conversion> {
    conversions
        .iter()
        .filter(|c| c.moves.first().map(|m| m.player_index).unwrap_or(-1) == player_index && c.opening_type == opening_type)
        .collect()
}

/// slippi-js `generateOverallStats`.
fn generate_overall_stats(
    is_teams: bool,
    players: &[SettingsPlayer],
    inputs: &[PlayerInput],
    conversions: &[Conversion],
    playable_frame_count: i64,
) -> Vec<Overall> {
    let game_minutes = playable_frame_count as f64 / 3600.0;
    players
        .iter()
        .map(|player| {
            let player_index = player.player_index;
            // (`keyBy`: of two with one index, the later.)
            let player_inputs = inputs.iter().rev().find(|i| i.player_index == player_index);
            let input_counts = InputCounts {
                buttons: player_inputs.map(|i| i.button_input_count).unwrap_or(0),
                triggers: player_inputs.map(|i| i.trigger_input_count).unwrap_or(0),
                cstick: player_inputs.map(|i| i.cstick_input_count).unwrap_or(0),
                joystick: player_inputs.map(|i| i.joystick_input_count).unwrap_or(0),
                total: player_inputs.map(|i| i.input_count).unwrap_or(0),
            };
            let mut conversion_count: i64 = 0;
            let mut successful_conversion_count: i64 = 0;
            let opponent_indices: Vec<i64> = players
                .iter()
                // Players which aren't ourselves, and not on our team either.
                .filter(|opp| opp.player_index != player_index && (!is_teams || opp.team_id != player.team_id))
                .map(|opp| opp.player_index)
                .collect();
            let mut total_damage = 0.0;
            let mut kill_count: i64 = 0;
            // The conversions that we did on our opponents.
            for conversion in conversions.iter().filter(|c| c.player_index != player_index) {
                conversion_count += 1;
                if conversion.did_kill && conversion.last_hit_by == player_index {
                    kill_count += 1;
                }
                if conversion.moves.len() > 1 && conversion.moves[0].player_index == player_index {
                    successful_conversion_count += 1;
                }
                for m in &conversion.moves {
                    if m.player_index == player_index {
                        total_damage += m.damage;
                    }
                }
            }
            let opening_ratio = |opening_type: &str| {
                let openings = openings_of(conversions, player_index, opening_type).len();
                let opponent_openings: usize =
                    opponent_indices.iter().map(|opp| openings_of(conversions, *opp, opening_type).len()).sum();
                get_ratio(openings as f64, (openings + opponent_openings) as f64)
            };
            let beneficial_trade_ratio = {
                let player_trades = openings_of(conversions, player_index, "trade");
                let opponent_trades: Vec<&Conversion> =
                    opponent_indices.iter().flat_map(|opp| openings_of(conversions, *opp, "trade")).collect();
                // Which punishes benefited this player.
                let benefits_player = player_trades
                    .iter()
                    .zip(opponent_trades.iter())
                    .filter(|(ours, theirs)| {
                        let player_damage = ours.current_percent - ours.start_percent;
                        let opponent_damage = theirs.current_percent - theirs.start_percent;
                        (ours.did_kill && !theirs.did_kill) || player_damage > opponent_damage
                    })
                    .count();
                get_ratio(benefits_player as f64, player_trades.len() as f64)
            };
            Overall {
                player_index,
                input_counts,
                conversion_count,
                total_damage,
                kill_count,
                successful_conversions: get_ratio(successful_conversion_count as f64, conversion_count as f64),
                inputs_per_minute: get_ratio(input_counts.total as f64, game_minutes),
                digital_inputs_per_minute: get_ratio(input_counts.buttons as f64, game_minutes),
                openings_per_kill: get_ratio(conversion_count as f64, kill_count as f64),
                damage_per_opening: get_ratio(total_damage, conversion_count as f64),
                neutral_win_ratio: opening_ratio("neutral-win"),
                counter_hit_ratio: opening_ratio("counter-attack"),
                beneficial_trade_ratio,
            }
        })
        .collect()
}

/// The game's stats, as slippi-js's `SlippiGame.getStats()` gives a Melee game's.
pub fn compute_stats(t: &Timeline, game_complete: bool) -> Stats {
    let starts: Vec<Vec<i32>> = (0..t.players.len()).map(|i| move_starts(t, i)).collect();
    let attacks: Vec<Vec<i32>> = (0..t.players.len()).map(|i| last_attacks(t, i, &starts[i])).collect();
    let mut openings = conversions(t, &starts, &attacks);
    set_opening_types(&mut openings);
    let player_inputs: Vec<PlayerInput> = pairs(t).iter().map(|pair| inputs(t, pair.player)).collect();
    let playable_frame_count = t.frames as i64;
    // generateOverallStats reads only the players (index, team) and whether it is a teams game.
    let players: Vec<SettingsPlayer> = pairs(t)
        .iter()
        .map(|pair| SettingsPlayer { player_index: t.players[pair.player].port - 1, team_id: t.players[pair.player].team_id })
        .collect();
    let overall = generate_overall_stats(t.is_teams, &players, &player_inputs, &openings, playable_frame_count);
    Stats {
        game_complete,
        last_frame: t.first_frame + t.frames as i64 - 1,
        playable_frame_count,
        stocks: stocks(t),
        conversions: openings,
        combos: Vec::new(),
        action_counts: pairs(t).iter().map(|pair| action_counts(t, pair.player)).collect(),
        overall,
    }
}

/// A `.brep`'s stats (an error: no fighter memory, an older or damaged file, or one that cannot be read).
pub fn read_stats(full_path: &str) -> Result<Stats, ReadTimelineError> {
    let t = read_timeline(full_path)?;
    let complete = read_replay_header(full_path).map(|header| header.end.is_some()).unwrap_or(false);
    Ok(compute_stats(&t, complete))
}
