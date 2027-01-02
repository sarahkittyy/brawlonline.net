//! The cases of brawl_stats, and the recorded answers (tests/golden/stats.json).

mod common;

use common::{Diffs, TempDir};
use ppo_replays::highlights::replay_frames::{decode_timeline, Timeline, TimelinePlayer, PAD_KEPT};
use ppo_replays::stats::brawl_stats::{compute_stats, read_stats, SuccessFail};
use serde_json::json;

// Brawl status and motion kinds the tests use (BrawlHeaders ft/fighter.h).
const WAIT: i32 = 0x00;
const DASH: i32 = 0x03;
const TURN: i32 = 0x06;
const TURN_DASH: i32 = 0x07;
const JUMP_SQUAT: i32 = 0x0a;
const JUMP: i32 = 0x0b;
const FALL: i32 = 0x0e;
const LANDING_ATTACK_AIR: i32 = 0x18;
const LANDING_FALL_SPECIAL: i32 = 0x19;
const ESCAPE_AIR: i32 = 0x21;
const ATTACK_HI4_START: i32 = 0x30;
const ATTACK_HI4: i32 = 0x32;
const ATTACK_AIR: i32 = 0x33;
const CATCH_WAIT: i32 = 0x39;
const THROW: i32 = 0x3c;
const CAPTURE_PULLED: i32 = 0x3d;
const CAPTURE_THROWN: i32 = 0x42;
const DAMAGE_FLY: i32 = 0x45;
const DAMAGE_SONG: i32 = 0x5d; // asleep
const BIND: i32 = 0x5f; // paralyzed
const DEAD: i32 = 0xbd;
const BURY: i32 = 0xc7;
const ICE: i32 = 0xca; // frozen
const SPECIAL_N: i32 = 0x112;
const SPECIAL_HI: i32 = 0x114;
const SPECIAL_LW: i32 = 0x115;
const SPECIAL_OWN: i32 = 0x117; // the first of a fighter's own statuses
const MOTION_ATTACK_AIR_F: i32 = 0x63;
const MOTION_ATTACK_AIR_B: i32 = 0x64;
const MOTION_LANDING_AIR_F: i32 = 0x68;
const MOTION_THROW_F: i32 = 0x73;
const B: u32 = 0x200;
const X: u32 = 0x400;

/// slippi-js `moves.getMoveName`, for the ids the tests meet.
fn move_name(id: i64) -> &'static str {
    match id {
        11 => "Up Smash",
        14 => "Forward Air",
        15 => "Back Air",
        18 => "Neutral B",
        19 => "Side B",
        20 => "Up B",
        21 => "Down B",
        53 => "Forward Throw",
        _ => "?",
    }
}

/// slippi-js `animations.getDeathDirection`.
fn death_direction(id: i64) -> Option<&'static str> {
    match id {
        0 => Some("down"),
        1 => Some("left"),
        2 => Some("right"),
        3 => Some("up"),
        _ => None,
    }
}

/// A two-player (or n-player) timeline of `frames` frames: everyone waiting at 0%, 4 stocks.
fn timeline_of(frames: usize, players: usize) -> Timeline {
    fn make<T: Clone>(players: usize, column: Vec<T>) -> Vec<Vec<T>> {
        vec![column; players]
    }
    Timeline {
        first_frame: 0,
        frames,
        players: (0..players)
            .map(|i| TimelinePlayer {
                index: i,
                port: i as i64 + 1,
                display_name: format!("P{}", i + 1),
                connect_code: String::new(),
                character_id: 7,
                costume: 0,
                team_id: None,
                entry_id: 0x10000 + i as u32,
                local: i == 0,
            })
            .collect(),
        recorder_port: Some(1),
        is_teams: false,
        stage_id: None,
        game_build: None,
        damage: make(players, vec![0.0; frames]),
        stocks: make(players, vec![4; frames]),
        status: make(players, vec![WAIT; frames]),
        attacker: make(players, vec![0; frames]),
        anim: make(players, vec![0.0; frames]),
        motion: make(players, vec![0; frames]),
        x: make(players, vec![0.0; frames]),
        y: make(players, vec![0.0; frames]),
        kind: make(players, vec![6; frames]),
        aerial_landings: make(players, vec![0.0; frames]),
        l_cancels: make(players, vec![0.0; frames]),
        hit_record: Some(make(players, vec![0; frames])),
        pads: make(players, vec![0; frames * PAD_KEPT]),
        after: None,
    }
}

fn timeline(frames: usize) -> Timeline {
    timeline_of(frames, 2)
}

/// Sets fighter `p`'s status and motion for frames [from, to).
fn state_with(t: &mut Timeline, p: usize, from: usize, to: usize, status: i32, motion: i32) {
    t.status[p][from..to].fill(status);
    t.motion[p][from..to].fill(motion);
}

fn state(t: &mut Timeline, p: usize, from: usize, to: usize, status: i32) {
    state_with(t, p, from, to, status, 0);
}

fn press(t: &mut Timeline, p: usize, f: usize, buttons: u32, stick: (i8, i8)) {
    let at = f * PAD_KEPT;
    t.pads[p][at..at + 4].copy_from_slice(&buttons.to_be_bytes());
    t.pads[p][at + 4] = stick.0 as u8;
    t.pads[p][at + 5] = stick.1 as u8;
}

/// The victim's damage goes up by `amount` at frame `f` (and stays), with no hit recorded.
fn damage_only(t: &mut Timeline, victim: usize, f: usize, amount: f32) {
    for d in &mut t.damage[victim][f..] {
        *d += amount;
    }
}

/// The victim is hit for `amount` at frame `f`: its damage goes up and its hit record changes.
fn hit(t: &mut Timeline, victim: usize, f: usize, amount: f32) {
    damage_only(t, victim, f, amount);
    if let Some(record) = t.hit_record.as_mut() {
        let next = record[victim][f] + 1;
        record[victim][f..].fill(next);
    }
}

// ---- L-cancels ----

#[test]
fn counts_p_s_decision_at_each_aerial_landing() {
    let mut t = timeline(100);
    // Three landings: L-cancelled, missed, L-cancelled.
    for (f, cancelled) in [(10, true), (40, false), (70, true)] {
        for g in f..100 {
            t.aerial_landings[0][g] += 1.0;
            t.l_cancels[0][g] += if cancelled { 1.0 } else { 0.0 };
        }
    }
    let s = compute_stats(&t, true);
    assert_eq!(s.action_counts[0].l_cancel_count, SuccessFail { success: 2, fail: 1 });
    assert_eq!(s.action_counts[1].l_cancel_count, SuccessFail { success: 0, fail: 0 });
}

#[test]
fn does_not_count_another_fighter_instances_counters_zelda_to_sheik() {
    let mut t = timeline(60);
    t.kind[0][30..].fill(0x14); // the other instance from frame 30, its own counters
    t.aerial_landings[0][30..].fill(5.0);
    t.l_cancels[0][30..].fill(3.0);
    assert_eq!(compute_stats(&t, true).action_counts[0].l_cancel_count, SuccessFail { success: 0, fail: 0 });
}

// ---- movement ----

#[test]
fn tells_wavedashes_from_wavelands_and_late_air_dodges_and_takes_their_dodges_out() {
    let mut t = timeline(200);
    // Wavedash: jump squat 3 frames, 2 in the air, the dodge, the landing.
    state(&mut t, 0, 10, 13, JUMP_SQUAT);
    state(&mut t, 0, 13, 15, JUMP);
    state(&mut t, 0, 15, 17, ESCAPE_AIR);
    state(&mut t, 0, 17, 27, LANDING_FALL_SPECIAL);
    // Waveland: falling, a dodge, the landing (no jump squat in the last 15 frames).
    state(&mut t, 0, 60, 80, FALL);
    state(&mut t, 0, 80, 82, ESCAPE_AIR);
    state(&mut t, 0, 82, 92, LANDING_FALL_SPECIAL);
    // A late air dodge: only the dodge and the landing in the last 15 frames.
    state(&mut t, 0, 120, 140, ESCAPE_AIR);
    state(&mut t, 0, 140, 150, LANDING_FALL_SPECIAL);
    let c = compute_stats(&t, true).action_counts[0];
    assert_eq!(c.wavedash_count, 1);
    assert_eq!(c.waveland_count, 1);
    assert_eq!(c.air_dodge_count, 1); // three dodges, two of them a wavedash and a waveland
}

#[test]
fn counts_brawls_dash_back_dash_one_frame_of_turn_dash_dash_as_a_dash_dance_not_a_turn() {
    let mut t = timeline(100);
    state(&mut t, 0, 10, 16, DASH);
    state(&mut t, 0, 16, 17, TURN_DASH);
    state(&mut t, 0, 17, 23, DASH);
    state(&mut t, 0, 23, 24, TURN_DASH);
    state(&mut t, 0, 24, 30, DASH);
    // Melee's pattern (a TURN) is a turn around in Brawl, not a dash dance.
    state(&mut t, 0, 50, 56, DASH);
    state(&mut t, 0, 56, 57, TURN);
    state(&mut t, 0, 57, 63, DASH);
    assert_eq!(compute_stats(&t, true).action_counts[0].dash_dance_count, 2);
}

// ---- conversions, kills and moves ----

#[test]
fn names_each_move_by_its_generic_slippi_js_id_and_the_kills_direction() {
    let mut t = timeline(400);
    // P1: a forward air, then an up smash that KOs P2 off the top; P2 is in hitstun throughout.
    state_with(&mut t, 0, 20, 40, ATTACK_AIR, MOTION_ATTACK_AIR_F);
    state_with(&mut t, 0, 40, 46, LANDING_ATTACK_AIR, MOTION_LANDING_AIR_F);
    state(&mut t, 0, 60, 66, ATTACK_HI4_START);
    state(&mut t, 0, 66, 90, ATTACK_HI4);
    hit(&mut t, 1, 30, 12.0);
    hit(&mut t, 1, 70, 17.0);
    state(&mut t, 1, 30, 120, DAMAGE_FLY);
    state(&mut t, 1, 120, 130, DEAD);
    t.y[1][120..130].fill(260.0); // past the top blast zone
    t.stocks[1][121..].fill(3);
    t.damage[1][121..].fill(0.0);
    let s = compute_stats(&t, true);
    assert_eq!(s.conversions.len(), 1);
    let c = &s.conversions[0];
    assert_eq!(c.player_index, 1);
    assert!(c.did_kill);
    assert_eq!(c.start_frame, 30);
    assert_eq!(c.end_frame, Some(121));
    assert_eq!(c.opening_type, "neutral-win");
    assert_eq!(c.moves.iter().map(|m| move_name(m.move_id)).collect::<Vec<_>>(), vec!["Forward Air", "Up Smash"]);
    assert_eq!(c.moves.iter().map(|m| m.damage).collect::<Vec<_>>(), vec![12.0, 17.0]);
    let lost = s.stocks.iter().find(|st| st.player_index == 1 && st.end_frame.is_some()).expect("a lost stock");
    assert_eq!(lost.end_frame, Some(121));
    assert_eq!(death_direction(lost.death_animation.unwrap_or(-1)), Some("up"));
    assert_eq!(s.overall[0].kill_count, 1);
    assert_eq!(s.overall[0].total_damage, 29.0);
}

#[test]
fn keeps_a_star_kos_percent_while_the_stock_goes_130_frames_later() {
    let mut t = timeline(400);
    state(&mut t, 0, 20, 40, ATTACK_HI4);
    hit(&mut t, 1, 30, 120.0);
    state(&mut t, 1, 30, 100, DAMAGE_FLY);
    state(&mut t, 1, 100, 240, DEAD); // the stock goes while the fighter is still dead (as recorded)
    t.y[1][100..240].fill(300.0);
    t.damage[1][150..].fill(0.0); // reset before the stock goes
    t.stocks[1][231..].fill(3);
    let s = compute_stats(&t, true);
    let lost = s.stocks.iter().find(|st| st.player_index == 1 && st.end_frame.is_some()).expect("a lost stock");
    assert_eq!((lost.end_frame, lost.current_percent, lost.end_percent), (Some(231), 120.0, Some(120.0)));
    let c = &s.conversions[0];
    assert_eq!((c.did_kill, c.start_percent, c.current_percent, c.end_percent), (true, 0.0, 120.0, Some(120.0)));
}

/// The moves of the first opening, each with its hits.
fn landed(t: &Timeline) -> Vec<(&'static str, i64)> {
    let s = compute_stats(t, true);
    s.conversions[0].moves.iter().map(|m| (move_name(m.move_id), m.hit_count)).collect()
}

#[test]
fn names_a_special_by_its_status_and_counts_one_move_for_its_chain_of_states() {
    let mut t = timeline(200);
    // Down and side at once is a Down B.
    press(&mut t, 0, 20, B, (100, -100));
    state(&mut t, 0, 20, 30, SPECIAL_LW);
    state(&mut t, 0, 30, 50, SPECIAL_OWN);
    hit(&mut t, 1, 25, 4.0);
    hit(&mut t, 1, 35, 4.0);
    state(&mut t, 1, 25, 60, DAMAGE_FLY);
    assert_eq!(landed(&t), vec![("Down B", 2)]);
}

#[test]
fn keeps_a_specials_name_when_its_animation_changes_with_the_stick_to_a_side_bug_1045() {
    // Meta Knight's Down B, the stick then held to a side: he comes back with another animation and hits.
    let mut t = timeline(200);
    press(&mut t, 0, 20, B, (0, -127));
    state(&mut t, 0, 20, 40, SPECIAL_LW);
    state(&mut t, 0, 40, 80, SPECIAL_OWN);
    for f in 21..80 {
        press(&mut t, 0, f, 0, (127, 0));
    }
    t.motion[0][60..80].fill(0x1c0);
    hit(&mut t, 1, 65, 16.0);
    state(&mut t, 1, 65, 100, DAMAGE_FLY);
    assert_eq!(landed(&t), vec![("Down B", 1)]);
}

#[test]
fn names_a_special_that_begins_in_a_fighters_own_status_by_the_stick_and_a_special_out_of_another_by_its_status() {
    for (stick, name) in [((0, 0), "Neutral B"), ((100, 40), "Side B"), ((100, 100), "Up B"), ((-85, -56), "Down B")] {
        let mut t = timeline(200);
        press(&mut t, 0, 20, B, stick);
        state(&mut t, 0, 20, 50, SPECIAL_OWN);
        hit(&mut t, 1, 25, 4.0);
        state(&mut t, 1, 25, 60, DAMAGE_FLY);
        assert_eq!(landed(&t), vec![(name, 1)]);
        // The same, but it goes into an Up B before it hits.
        state(&mut t, 0, 22, 50, SPECIAL_HI);
        assert_eq!(landed(&t), vec![("Up B", 1)]);
    }
}

#[test]
fn keeps_the_kos_move_when_the_kod_fighter_takes_the_off_screen_bubbles_1_after_it_github_58() {
    // P1 (Lucario) back airs P2 off the side, then begins Neutral B (an aura sphere charge) at once;
    // P2, off-screen, takes 1% a second there before the blast zone: no hit, nothing recorded.
    let mut t = timeline(400);
    state_with(&mut t, 0, 20, 40, ATTACK_AIR, MOTION_ATTACK_AIR_B);
    press(&mut t, 0, 45, B, (0, 0));
    state(&mut t, 0, 45, 200, SPECIAL_N);
    hit(&mut t, 1, 30, 14.0);
    state(&mut t, 1, 30, 160, DAMAGE_FLY);
    damage_only(&mut t, 1, 90, 1.0);
    damage_only(&mut t, 1, 150, 1.0);
    state(&mut t, 1, 160, 170, DEAD);
    t.x[1][160..170].fill(-260.0);
    t.stocks[1][161..].fill(3);
    t.damage[1][161..].fill(0.0);
    let s = compute_stats(&t, true);
    let c = &s.conversions[0];
    assert_eq!((c.did_kill, c.end_percent), (true, Some(16.0)));
    assert_eq!(
        c.moves.iter().map(|m| (move_name(m.move_id), m.hit_count, m.damage)).collect::<Vec<_>>(),
        vec![("Back Air", 1, 14.0)]
    );
    // A file without the hit record: every rise is a hit, by the newest move (what #58 saw).
    let old = compute_stats(&Timeline { hit_record: None, ..t.clone() }, true);
    assert_eq!(
        old.conversions[0].moves.iter().map(|m| move_name(m.move_id)).collect::<Vec<_>>(),
        vec!["Back Air", "Neutral B"]
    );
}

#[test]
fn counts_a_rise_with_no_hit_record_as_the_move_still_hitting_a_throw_or_a_hit_that_changes_the_state() {
    let mut t = timeline(300);
    // A multi-hit's repeat (no new record) while its move is still on: the same move.
    press(&mut t, 0, 10, B, (0, 127));
    state(&mut t, 0, 10, 40, SPECIAL_HI);
    hit(&mut t, 1, 20, 4.0);
    damage_only(&mut t, 1, 24, 2.0);
    state(&mut t, 1, 20, 50, DAMAGE_FLY);
    // A throw (P2 held the frame before) writes no record either.
    state(&mut t, 0, 100, 110, CATCH_WAIT);
    state_with(&mut t, 0, 110, 130, THROW, MOTION_THROW_F);
    state(&mut t, 1, 100, 110, CAPTURE_PULLED);
    state(&mut t, 1, 110, 120, CAPTURE_THROWN);
    state(&mut t, 1, 120, 150, DAMAGE_FLY);
    damage_only(&mut t, 1, 120, 9.0);
    // A hit on a sleeping fighter wrote none: it sends P2 from asleep into hitstun.
    state_with(&mut t, 0, 200, 220, ATTACK_AIR, MOTION_ATTACK_AIR_F);
    state(&mut t, 1, 198, 210, DAMAGE_SONG);
    state(&mut t, 1, 210, 250, DAMAGE_FLY);
    damage_only(&mut t, 1, 210, 13.0);
    let s = compute_stats(&t, true);
    let moves: Vec<Vec<(&str, i64)>> =
        s.conversions.iter().map(|c| c.moves.iter().map(|m| (move_name(m.move_id), m.hit_count)).collect()).collect();
    assert_eq!(moves, vec![vec![("Up B", 2)], vec![("Forward Throw", 1)], vec![("Forward Air", 1)]]);
}

#[test]
fn counts_a_freezing_hit_and_its_ko_bug_1167() {
    // P1's Neutral B freezes P2, who flies off the side frozen (never in a damage status), while P1
    // begins a forward air; P2, off-screen, takes the bubble's 1% before the blast zone.
    let mut t = timeline(400);
    press(&mut t, 0, 20, B, (0, 0));
    state(&mut t, 0, 20, 50, SPECIAL_N);
    state_with(&mut t, 0, 60, 90, ATTACK_AIR, MOTION_ATTACK_AIR_F);
    hit(&mut t, 1, 30, 14.0);
    state(&mut t, 1, 30, 120, ICE);
    damage_only(&mut t, 1, 80, 1.0);
    state(&mut t, 1, 120, 130, DEAD);
    t.x[1][120..130].fill(260.0);
    t.stocks[1][121..].fill(3);
    t.damage[1][121..].fill(0.0);
    let s = compute_stats(&t, true);
    assert_eq!(s.conversions.len(), 1);
    let c = &s.conversions[0];
    assert_eq!((c.did_kill, c.start_frame, c.end_frame), (true, 30, Some(121)));
    assert_eq!(landed(&t), vec![("Neutral B", 1)]);
    assert_eq!(s.overall[0].kill_count, 1);
}

#[test]
fn counts_a_hit_that_puts_to_sleep_paralyzes_or_buries() {
    for status in [DAMAGE_SONG, BIND, BURY] {
        let mut t = timeline(200);
        press(&mut t, 0, 20, B, (0, 0));
        state(&mut t, 0, 20, 50, SPECIAL_N);
        hit(&mut t, 1, 30, 5.0);
        state(&mut t, 1, 30, 90, status);
        assert_eq!(landed(&t), vec![("Neutral B", 1)], "status {status:#x}");
    }
}

#[test]
fn names_a_throw_by_its_motion() {
    let mut t = timeline(200);
    state(&mut t, 0, 20, 30, CATCH_WAIT);
    state_with(&mut t, 0, 30, 50, THROW, MOTION_THROW_F);
    state(&mut t, 1, 20, 30, CAPTURE_PULLED);
    state(&mut t, 1, 30, 50, CAPTURE_THROWN);
    state(&mut t, 1, 50, 80, DAMAGE_FLY);
    hit(&mut t, 1, 40, 9.0);
    let s = compute_stats(&t, true);
    assert_eq!(s.conversions[0].moves.iter().map(|m| move_name(m.move_id)).collect::<Vec<_>>(), vec!["Forward Throw"]);
}

#[test]
fn ends_a_punish_45_frames_after_the_victim_is_back_in_control_and_calls_a_reply_before_that_a_counter_attack() {
    let mut t = timeline(300);
    // P1 up smashes P2 (hitstun 20-40, then waiting: in control); P2 hits back at 60, inside P1's
    // punish, which ends at 85 (the 46th frame in control).
    state(&mut t, 0, 10, 30, ATTACK_HI4);
    hit(&mut t, 1, 20, 10.0);
    state(&mut t, 1, 20, 40, DAMAGE_FLY);
    state(&mut t, 1, 50, 70, ATTACK_HI4);
    hit(&mut t, 0, 60, 10.0);
    state(&mut t, 0, 60, 80, DAMAGE_FLY);
    let s = compute_stats(&t, true);
    let found: Vec<(i64, i64, Option<i64>, &str)> =
        s.conversions.iter().map(|c| (c.player_index, c.start_frame, c.end_frame, c.opening_type.as_str())).collect();
    assert_eq!(found, vec![(1, 20, Some(85), "neutral-win"), (0, 60, Some(125), "counter-attack")]);
}

#[test]
fn calls_two_openings_on_the_same_frame_a_trade() {
    let mut t = timeline(200);
    for (a, v) in [(0, 1), (1, 0)] {
        state(&mut t, a, 10, 30, ATTACK_HI4);
        state(&mut t, v, 30, 60, DAMAGE_FLY);
        hit(&mut t, v, 30, 10.0);
    }
    let s = compute_stats(&t, true);
    assert_eq!(s.conversions.iter().map(|c| c.opening_type.as_str()).collect::<Vec<_>>(), vec!["trade", "trade"]);
}

// ---- inputs and the game ----

#[test]
fn counts_button_presses_and_stick_moves_into_a_new_region_per_minute() {
    let mut t = timeline(3600);
    for f in (100..3600).step_by(100) {
        press(&mut t, 0, f, X, (127, 0)); // X and the stick right on one frame, then back to neutral
    }
    let s = compute_stats(&t, true);
    let o = &s.overall[0];
    assert_eq!(o.input_counts.buttons, 35);
    assert_eq!(o.input_counts.joystick, 35);
    assert!((o.inputs_per_minute.ratio.unwrap() - 70.0).abs() < 0.005);
    assert!((o.digital_inputs_per_minute.ratio.unwrap() - 35.0).abs() < 0.005);
}

#[test]
fn gives_frames_as_the_replays_playbacks_frames_and_says_whether_the_game_ended() {
    let mut t = timeline(500);
    t.first_frame = 100; // the timeline's first frame is the replay's frame 100
    state(&mut t, 0, 10, 30, ATTACK_HI4);
    hit(&mut t, 1, 20, 10.0);
    state(&mut t, 1, 20, 40, DAMAGE_FLY);
    let s = compute_stats(&t, false);
    assert_eq!((s.last_frame, s.playable_frame_count, s.game_complete), (599, 500, false));
    assert_eq!(s.stocks.iter().map(|st| (st.player_index, st.start_frame)).collect::<Vec<_>>(), vec![(0, 100), (1, 100)]);
    assert_eq!((s.conversions[0].start_frame, s.conversions[0].moves[0].frame), (120, 120));
}

#[test]
fn has_nothing_for_3_or_4_players_as_slippi_js_singles_only() {
    let s = compute_stats(&timeline_of(100, 3), true);
    assert!(s.stocks.is_empty());
    assert!(s.conversions.is_empty());
    assert!(s.action_counts.is_empty());
}

// ---- the recorded answers ----

#[test]
fn golden_stats() {
    let golden = common::golden("stats");
    let mut diffs = Diffs::default();
    for case in golden["cases"].as_array().unwrap() {
        let data = common::base64(case["bytes"].as_str().unwrap());
        let complete = case["complete"].as_bool().unwrap();
        let ours = match decode_timeline(&data) {
            Ok(t) => serde_json::to_value(compute_stats(&t, complete)).unwrap(),
            Err(e) => json!({ "error": e.0 }),
        };
        diffs.check(case["name"].as_str().unwrap(), &ours, &case["output"]);
    }
    diffs.finish("stats");
}

#[test]
fn golden_stats_files() {
    let golden = common::golden("stats");
    let mut diffs = Diffs::default();
    let dir = TempDir::new("golden-stats-");
    for (i, case) in golden["files"].as_array().unwrap().iter().enumerate() {
        let full = dir.path(&format!("{i}.brep"));
        if let Some(bytes) = case["bytes"].as_str() {
            std::fs::write(&full, common::base64(bytes)).unwrap();
        }
        let ours = match read_stats(&full) {
            Ok(stats) => serde_json::to_value(stats).unwrap(),
            Err(e) => json!({ "error": e.message() }),
        };
        // (The file's path, which is another at each run, is written as <path>.)
        let escaped = serde_json::to_string(&full).unwrap();
        let text = serde_json::to_string(&ours).unwrap().replace(&escaped[1..escaped.len() - 1], "<path>");
        diffs.check(case["name"].as_str().unwrap(), &serde_json::from_str(&text).unwrap(), &case["output"]);
    }
    diffs.finish("stats files");
}
