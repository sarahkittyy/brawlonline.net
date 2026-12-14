//! Highlights in a replay's timeline (replay_frames.rs), as the prototype's highlights.py finds them
//! (D:\code\brawl-highlights; DESIGN.md §1).
//!
//! A *conversion* (Slippi's term) is one player's string of hits on another that the victim never
//! escapes: it goes on while the victim is hit, grabbed, tumbling, downed or teching, and ends once
//! the victim has been free for RESET_FRAMES, or dies. Each one gets features (moves, damage, start
//! percent, a KO, speed, the attacker's inputs a second, whiffs) and tags:
//!
//!   combo          4+ moves, 30%+ damage
//!   zero-to-death  a KO in one conversion starting at 0% (low-to-death: at 30% or less)
//!   fast           4+ moves landed within one second, or 3+ moves with the attacker at
//!                  FAST_INPUTS_PER_S+ inputs a second
//!   clean          3+ moves and no whiffed attack from the first hit to the last
//!
//! A move is one attack instance: a new action state, a new animation or the animation restarting
//! (two fairs in a row are two moves); a special's chain of states and an aerial's landing are one.
//! A highlight is a conversion with a tag other than `clean`.
//!
//! The score (never shown: the list shows only who and on whom, sorted by it) rewards moves, damage,
//! a KO (more from lower percents), speed and a clean string, scaled by the share of attacks that
//! hit. Since detector version 2 (2026-10-20) it also rewards using different moves: a move of a
//! kind the string already used (the same motion) counts half, and every kind past the second adds a
//! bonus. Chain grabs and other repeated strings are kept, ranked below varied ones.
//!
//! (launcher/src/replays/highlights/detect_highlights.ts)

use super::replay_frames::{Timeline, PAD_KEPT};
use crate::js::{self, math_hypot, math_round};
use serde::Serialize;
use std::collections::HashSet;

/// Bumped whenever what is found or its score changes: cached results of another version are found
/// again (5: a fighter's frames that were not read keep its last values: replay_frames.rs; 6: results
/// carry the stage and everyone's stocks, for the rows; 7: a highlight says whether a Zelda/Sheik was
/// the other one in it: `forms`).
pub const DETECTOR_VERSION: i64 = 7;

const RESET_FRAMES: u32 = 45; // Slippi's COMBO_STRING_RESET_FRAMES
const DEAD: i32 = 189; // Status_Dead (then P+'s post-KO 267, seen before every stock loss)
const FPS: usize = 60;
const FAST_INPUTS_PER_S: f64 = 12.0;
const SPECIALS: i32 = 0x112; // fighter-specific statuses (specials) start here
const LANDING_AIR_ATTACK: i32 = 0x18;
const AIR_ATTACK: i32 = 0x33;
/// The weight of a move whose kind the string already used (detector version 2).
const REPEAT_WEIGHT: f64 = 0.5;
/// The bonus of each kind of move past the second (detector version 2).
const VARIETY_BONUS: f64 = 0.75;

/// `ATTACKS[st & 1023]`.
fn is_attack(st: i32) -> bool {
    let s = st & 1023;
    (0x24..0x39).contains(&s) // jab .. aerials, grabs
        || s == 0x3a || s == 0x3c // pummel, throw
        || s == 0x53 || s == 0x76 || s == 0x8f // getup, ledge and trip attacks
        || s >= SPECIALS
}
fn is_grab(st: i32) -> bool {
    (0x34..0x39).contains(&st)
}
fn is_captured(st: i32) -> bool {
    (0x3d..0x43).contains(&st)
}

/// `PUNISHABLE[st & 511]`.
fn is_punishable(st: i32) -> bool {
    let s = st & 511;
    (0x3d..0x65).contains(&s) // captured, damage/hitstun/tumble, down, shield break, dizzy, song, bind, techs
        || (0x6e..0x71).contains(&s) // footstooled
        || (0xcc..0xec).contains(&s) // bitten, clung, swallowed, carried, captured by specials
        || s == DEAD || s == 267
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub frame: usize,
    #[serde(serialize_with = "js::ser_f64")]
    pub damage: f64,
    /// Player index.
    pub attacker: usize,
    /// The attacker's action instance (the frame its move began).
    #[serde(rename = "move")]
    pub move_start: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversion {
    pub victim: usize,
    /// (-1 only while no hit is counted: never in a conversion `find_conversions` gives.)
    pub attacker: i64,
    /// Timeline index of the first hit.
    pub start_frame: usize,
    pub end_frame: usize,
    #[serde(serialize_with = "js::ser_f64")]
    pub start_percent: f64,
    #[serde(serialize_with = "js::ser_f64")]
    pub end_percent: f64,
    pub hits: Vec<Hit>,
    pub kill: bool,
    pub kill_frame: Option<usize>,
    pub moves: usize,
    pub move_kinds: usize,
    pub attacks: usize,
    pub whiffs: usize,
    #[serde(serialize_with = "js::ser_f64")]
    pub damage: f64,
    #[serde(serialize_with = "js::ser_f64")]
    pub seconds: f64,
    #[serde(serialize_with = "js::ser_f64")]
    pub attacker_inputs_per_s: f64,
    pub densest_moves_1s: usize,
    #[serde(serialize_with = "js::ser_f64")]
    pub attacker_share: f64,
    pub tags: Vec<String>,
    #[serde(serialize_with = "js::ser_f64")]
    pub score: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DetectOptions {
    /// Version 1's score (no reward for different moves): to compare with the Python prototype.
    pub no_variety: bool,
}

/// `Math.max(a, b)`: NaN if either is.
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// `Math.min(a, b)`: NaN if either is.
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

/// Python's round (half to even).
fn round_half_even(x: f64) -> f64 {
    let r = math_round(x);
    if (x % 1.0).abs() == 0.5 && r % 2.0 != 0.0 {
        r - 1.0
    } else {
        r
    }
}

fn stick_zone(x: u8, y: u8) -> i32 {
    let sx = x as i8 as f64;
    let sy = y as i8 as f64;
    if math_hypot(sx, sy) <= 40.0 {
        return 0;
    }
    let z = round_half_even(sy.atan2(sx) / (std::f64::consts::PI / 4.0)) as i32;
    (z % 8 + 8) % 8 + 1
}

/// Button presses, main-stick moves into a new direction, C-stick flicks and trigger presses over
/// the pads of frames [from, to] (inclusive).
fn input_events(pads: &[u8], from: usize, to: usize) -> u32 {
    if to < from + 1 {
        return 0;
    }
    let mut count = 0;
    let at = |f: usize, k: usize| pads.get(f * PAD_KEPT + k).copied().unwrap_or(0);
    let buttons = |f: usize| u32::from_be_bytes([at(f, 0), at(f, 1), at(f, 2), at(f, 3)]);
    let mut prev_buttons = buttons(from);
    let mut prev_stick = stick_zone(at(from, 4), at(from, 5));
    let mut prev_c = stick_zone(at(from, 6), at(from, 7));
    let mut prev_trig = at(from, 8) > 0x50 || at(from, 9) > 0x50;
    for f in from + 1..=to {
        let b = buttons(f);
        count += (b & !prev_buttons).count_ones();
        let stick = stick_zone(at(f, 4), at(f, 5));
        let c = stick_zone(at(f, 6), at(f, 7));
        let trig = at(f, 8) > 0x50 || at(f, 9) > 0x50;
        if stick != prev_stick && stick != 0 {
            count += 1;
        }
        if c != 0 && prev_c == 0 {
            count += 1;
        }
        if trig && !prev_trig {
            count += 1;
        }
        prev_buttons = b;
        prev_stick = stick;
        prev_c = c;
        prev_trig = trig;
    }
    count
}

/// For each frame, the frame the player's current move (action instance) began (also the replay
/// stats' move: stats/brawl_stats.rs).
pub fn move_starts(t: &Timeline, i: usize) -> Vec<i32> {
    let st = &t.status[i];
    let mo = &t.motion[i];
    let an = &t.anim[i];
    let mut out = vec![0i32; t.frames];
    let mut start = 0;
    for f in 1..t.frames {
        // (`Math.fround(an[f - 1] - 0.5)`: the subtraction as a float's.)
        let mut change = st[f] != st[f - 1] || mo[f] != mo[f - 1] || an[f] < an[f - 1] - 0.5f32;
        // One move: a special's chain of states, an aerial into its landing.
        let same = (st[f] >= SPECIALS && st[f - 1] >= SPECIALS && st[f] != st[f - 1])
            || (st[f] == LANDING_AIR_ATTACK && st[f - 1] == AIR_ATTACK);
        change = change && !same;
        if change {
            start = f as i32;
        }
        out[f] = start;
    }
    out
}

/// Every conversion in the timeline, scored and tagged.
pub fn find_conversions(t: &Timeline, options: DetectOptions) -> Vec<Conversion> {
    let mut out: Vec<Conversion> = Vec::new();
    let n = t.players.len();
    let starts: Vec<Vec<i32>> = (0..n).map(|i| move_starts(t, i)).collect();
    // The first player with an entry id is that id's.
    let by_entry = |id: u32| t.players.iter().find(|p| p.entry_id == id).map(|p| p.index);
    for v in 0..n {
        let dmg = &t.damage[v];
        let stk = &t.stocks[v];
        let st = &t.status[v];
        let att = &t.attacker[v];
        let mut conv: Option<Conversion> = None;
        let mut reset = 0;
        for f in 1..t.frames {
            let lost = stk[f] < stk[f - 1];
            let died = st[f] == DEAD && st[f - 1] != DEAD;
            let up = (dmg[f] - dmg[f - 1]) as f64;
            if up > 0.05 && !lost && stk[f] > 0 {
                let mut who = by_entry(att[f]);
                if who.is_none() && n == 2 {
                    who = Some(1 - v);
                }
                if let Some(who) = who.filter(|who| *who != v) {
                    let c = conv.get_or_insert_with(|| new_conversion(v, who, f, dmg[f - 1] as f64, dmg[f] as f64));
                    c.hits.push(Hit { frame: f, damage: up, attacker: who, move_start: starts[who][f] });
                    c.end_frame = f;
                    c.end_percent = dmg[f] as f64;
                    reset = 0;
                }
            }
            let Some(c) = conv.as_mut() else {
                continue;
            };
            if died && !c.kill {
                // The KO: the stock goes 1 frame later (blast zone) or ~130 (star and screen KOs).
                c.kill = true;
                c.kill_frame = Some(f);
            }
            if lost || (c.kill && c.kill_frame.is_some_and(|k| f - k > 200)) {
                c.kill = true;
                c.kill_frame = Some(c.kill_frame.unwrap_or(f));
                c.end_frame = f;
                out.extend(conv.take());
                continue;
            }
            if c.kill {
                continue;
            }
            if is_punishable(st[f]) {
                reset = 0;
                c.end_frame = f;
            } else {
                reset += 1;
                if reset > RESET_FRAMES {
                    out.extend(conv.take());
                }
            }
        }
        out.extend(conv.take());
    }
    for c in out.iter_mut() {
        features(t, c, &starts, options);
    }
    out
}

fn new_conversion(victim: usize, attacker: usize, f: usize, before: f64, after: f64) -> Conversion {
    Conversion {
        victim,
        attacker: attacker as i64,
        start_frame: f,
        end_frame: f,
        start_percent: before,
        end_percent: after,
        hits: Vec::new(),
        kill: false,
        kill_frame: None,
        moves: 0,
        move_kinds: 0,
        attacks: 0,
        whiffs: 0,
        damage: 0.0,
        seconds: 0.0,
        attacker_inputs_per_s: 0.0,
        densest_moves_1s: 0,
        attacker_share: 1.0,
        tags: Vec::new(),
        score: 0.0,
    }
}

fn features(t: &Timeline, c: &mut Conversion, starts: &[Vec<i32>], options: DetectOptions) {
    // Each attacker's damage, in the order they first hit.
    let mut by: Vec<(usize, f64)> = Vec::new();
    for h in &c.hits {
        match by.iter_mut().find(|(a, _)| *a == h.attacker) {
            Some((_, d)) => *d += h.damage,
            None => by.push((h.attacker, 0.0 + h.damage)),
        }
    }
    let mut total = 0.0;
    let mut best: i64 = -1;
    let mut best_damage = f64::NEG_INFINITY;
    for (a, d) in &by {
        total += d;
        if *d > best_damage {
            best = *a as i64;
            best_damage = *d;
        }
    }
    c.attacker = best;
    c.attacker_share = best_damage / js_max(total, 1e-6);
    // Each move (an attacker's action instance) with the frame of its first hit, in the order they hit.
    let mut move_first: Vec<((usize, i32), usize)> = Vec::new();
    for h in &c.hits {
        let key = (h.attacker, h.move_start);
        if !move_first.iter().any(|(k, _)| *k == key) {
            move_first.push((key, h.frame));
        }
    }
    c.moves = move_first.len();
    // Kinds of move: the motion (animation) each move began with, per attacker.
    let kinds: HashSet<(usize, i32)> = move_first.iter().map(|((a, m), _)| (*a, t.motion[*a][*m as usize])).collect();
    c.move_kinds = kinds.len();
    c.damage = c.hits.iter().fold(0.0, |s, h| s + h.damage);
    let first = c.hits[0].frame;
    let last = c.hits[c.hits.len() - 1].frame;
    c.seconds = (last - first) as f64 / FPS as f64;
    // (An attacker is always found: every hit's damage is above 0.05, so some sum is above -Infinity.)
    let a = c.attacker.max(0) as usize;
    c.attacker_inputs_per_s = input_events(&t.pads[a], first, last) as f64 / js_max(c.seconds, 0.5);
    let mut move_frames: Vec<usize> = move_first.iter().map(|(_, f)| *f).collect();
    move_frames.sort_unstable();
    move_frames.dedup();
    c.densest_moves_1s =
        move_frames.iter().map(|f| move_frames.iter().filter(|g| *f <= **g && **g < *f + FPS).count()).max().unwrap_or(0);

    // Whiffs: the attacker's attacks from the first hit's move to the last hit that hit nothing (a
    // grab counts when the victim is held during it).
    let ms = &starts[a];
    let sa = &t.status[a];
    let sv = &t.status[c.victim];
    let hit_moves: HashSet<i32> = c.hits.iter().filter(|h| h.attacker == a).map(|h| h.move_start).collect();
    let mut tried: HashSet<i32> = HashSet::new();
    for f in ms[first] as usize..=last {
        if is_attack(sa[f]) {
            tried.insert(ms[f]);
        }
    }
    let mut whiffs = 0;
    for m in &tried {
        if hit_moves.contains(m) {
            continue;
        }
        let m = *m as usize;
        let mut end = m;
        while end + 1 <= last && ms[end + 1] as usize == m {
            end += 1;
        }
        if is_grab(sa[m]) && (m..(end + 12).min(t.frames)).any(|f| is_captured(sv[f])) {
            continue;
        }
        whiffs += 1;
    }
    c.attacks = tried.union(&hit_moves).count();
    c.whiffs = whiffs;

    let mut tags: Vec<String> = Vec::new();
    if c.moves >= 4 && c.damage >= 30.0 {
        tags.push("combo".into());
    }
    if c.kill && c.start_percent < 1.0 {
        tags.push("zero-to-death".into());
    } else if c.kill && c.start_percent <= 30.0 {
        tags.push("low-to-death".into());
    }
    if c.densest_moves_1s >= 4 || (c.moves >= 3 && c.attacker_inputs_per_s >= FAST_INPUTS_PER_S) {
        tags.push("fast".into());
    }
    if !tags.is_empty() && c.moves >= 3 && c.whiffs == 0 {
        tags.push("clean".into());
    }
    let has = |tag: &str| tags.iter().any(|t| t == tag);
    let speed = js_max(c.densest_moves_1s as f64 - 2.0, 0.0) * 1.5 + js_max(c.attacker_inputs_per_s - 8.0, 0.0) * 0.4;
    let kill_bonus = if has("zero-to-death") {
        6.0
    } else if has("low-to-death") {
        3.0
    } else if c.kill {
        1.5
    } else {
        0.0
    };
    let accuracy = 1.0 - c.whiffs as f64 / c.attacks.max(1) as f64;
    let move_value = if options.no_variety {
        c.moves as f64
    } else {
        c.move_kinds as f64 + REPEAT_WEIGHT * (c.moves as f64 - c.move_kinds as f64)
    };
    let variety = if options.no_variety { 0.0 } else { VARIETY_BONUS * js_max(c.move_kinds as f64 - 2.0, 0.0) };
    let clean_bonus = if c.whiffs == 0 && c.moves >= 3 { move_value } else { 0.0 };
    c.score = (move_value + c.damage / 15.0 + kill_bonus + js_min(speed, 8.0) + clean_bonus + variety)
        * (0.5 + 0.5 * accuracy)
        * c.attacker_share;
    c.tags = tags;
}

/// A conversion worth showing: one with a tag other than `clean`.
pub fn is_highlight(c: &Conversion) -> bool {
    c.tags.iter().any(|tag| tag != "clean")
}
