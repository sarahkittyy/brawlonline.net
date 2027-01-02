//! The cases of the replay highlights.

mod common;

use common::{chunk, encode, encode_info, encode_with, game, game_holding, game_pressing, Frame, TempDir, ENTRY_IDS, L_R_Z};
use ppo_replays::highlights::analyze_replay::{analyze_replay, analyze_timeline, AnalyzeOptions, ClipPlayers};
use ppo_replays::highlights::detect_highlights::{find_conversions, is_highlight, Conversion, DetectOptions};
use ppo_replays::highlights::lrz_clips::{find_lrz_clips, longest_lrz_hold, LrzClip, CLIP_AFTER, CLIP_BEFORE, HOLD_FRAMES};
use ppo_replays::highlights::replay_frames::{decode_timeline, Timeline};
use ppo_replays::highlights::types::{Form, ReplayClip, StockChange};

fn decode(data: &[u8]) -> Timeline {
    decode_timeline(data).expect("a timeline")
}

fn highlights_of(t: &Timeline) -> Vec<Conversion> {
    find_conversions(t, DetectOptions::default()).into_iter().filter(is_highlight).collect()
}

fn options(highlights: bool, clips: bool) -> AnalyzeOptions {
    AnalyzeOptions { highlights, clips, clip_players: ClipPlayers::Local, clip_buttons: None }
}

#[test]
fn decodes_the_fighter_fields_and_pads_from_xor_delta_chunks() {
    let mut frames = game_holding(&[1, 2, 3, 4], 40);
    for (f, row) in frames.iter_mut().enumerate() {
        for (p, s) in row.fighters.iter_mut().enumerate() {
            s.x = if p == 0 { (-40.0 + f as f64 / 10.0) as f32 } else { 40.0 };
            s.y = 12.5;
            s.kind = if p == 0 { 0x06 } else { 0x13 };
            s.landings = if f >= 200 { 2.0 } else if f >= 150 { 1.0 } else { 0.0 };
            s.l_cancels = if f >= 200 { 1.0 } else { 0.0 };
        }
    }
    let t = decode(&encode_with(&frames, 1, true, false));
    assert_eq!(t.frames, 600);
    let players: Vec<(i64, &str, i64, u32)> =
        t.players.iter().map(|p| (p.port, p.display_name.as_str(), p.character_id, p.entry_id)).collect();
    assert_eq!(players, vec![(1, "Alice", 2, ENTRY_IDS[0]), (2, "Bob", 22, ENTRY_IDS[1])]);
    assert_eq!(t.recorder_port, Some(1));
    assert_eq!(t.damage[1][99], 0.0);
    assert_eq!(t.damage[1][100], 10.0);
    assert_eq!(t.damage[1][599], 40.0);
    assert_eq!(t.status[1][130], 0x45);
    assert_eq!(t.attacker[1][300], ENTRY_IDS[0]);
    assert_eq!(t.motion[0][120], 2);
    assert_eq!(longest_lrz_hold(&t, 0), 40);
    assert_eq!(longest_lrz_hold(&t, 1), 0);
    assert!((t.x[0][100] as f64 - -30.0).abs() < 0.005);
    assert_eq!([t.x[1][100], t.y[0][599]], [40.0, 12.5]);
    assert_eq!([t.kind[0][5], t.kind[1][5]], [0x06, 0x13]);
    assert_eq!([t.aerial_landings[0][149], t.aerial_landings[0][150], t.aerial_landings[0][200]], [0.0, 1.0, 2.0]);
    assert_eq!([t.l_cancels[0][199], t.l_cancels[0][200]], [0.0, 1.0]);
    // A file from before the L-cancel counters: zeros, the rest as it was.
    let older = decode(&encode(&frames));
    assert_eq!(older.aerial_landings[0][599], 0.0);
    assert_eq!(older.damage[1][599], 40.0);
    assert!(older.hit_record.is_none());
}

#[test]
fn hashes_what_a_hit_writes_it_changes_with_the_attacker_info_and_the_hitlag_not_with_the_damage_alone() {
    let mut frames = game(&[1, 2]);
    for (f, row) in frames.iter_mut().enumerate() {
        for (p, s) in row.fighters.iter_mut().enumerate() {
            s.attacker = if p == 1 && f >= 100 { ENTRY_IDS[0] } else { 0 };
            s.hit_stop = if p == 1 && (120..125).contains(&f) { 125 - f as i32 } else { 0 };
            // the off-screen bubble's 1%
            if p == 1 && f >= 300 {
                s.damage += 1.0;
            }
        }
    }
    let t = decode(&encode_with(&frames, 1, false, true));
    let r = &t.hit_record.as_ref().expect("a hit record")[1];
    let changes: Vec<usize> = (1..r.len()).filter(|f| r[*f] != r[*f - 1]).collect();
    assert_eq!(changes, vec![100, 120, 121, 122, 123, 124, 125]);
    assert_eq!(t.damage[1][300] - t.damage[1][299], 1.0);
}

#[test]
fn finds_a_string_of_four_different_moves_as_a_combo() {
    let t = decode(&encode(&game(&[1, 2, 3, 4])));
    let conv = highlights_of(&t);
    assert_eq!(conv.len(), 1);
    let c = &conv[0];
    assert_eq!((c.attacker, c.victim, c.start_frame, c.moves, c.move_kinds, c.damage.round()), (0, 1, 100, 4, 4, 40.0));
    assert!(c.tags.iter().any(|tag| tag == "combo"));
    assert!(!c.kill);
}

#[test]
fn keeps_a_string_of_one_move_repeated_a_chain_grab_scored_below_a_varied_one() {
    let varied = highlights_of(&decode(&encode(&game(&[1, 2, 3, 4, 5]))));
    let same = highlights_of(&decode(&encode(&game(&[7, 7, 7, 7, 7]))));
    assert_eq!(same.len(), 1);
    assert_eq!(same[0].moves, 5);
    assert_eq!(same[0].move_kinds, 1);
    assert!(same[0].score < varied[0].score);
    // Version 1's score did not tell them apart.
    let v1 = |moves: &[i32]| find_conversions(&decode(&encode(&game(moves))), DetectOptions { no_variety: true })[0].score;
    assert!((v1(&[7, 7, 7, 7, 7]) - v1(&[1, 2, 3, 4, 5])).abs() < 0.005);
}

#[test]
fn marks_an_l_r_z_press_as_a_clip_of_20_s_before_and_2_s_after() {
    let t = decode(&encode(&game_holding(&[1, 2, 3, 4], 40)));
    let clips = find_lrz_clips(&t, &[0, 1], None);
    assert_eq!(clips.len(), 1);
    let done = 400 + HOLD_FRAMES - 1;
    assert_eq!(clips[0], LrzClip { player: 0, frame: done, start: 0, end: (done + CLIP_AFTER).min(599) });
    assert_eq!(CLIP_BEFORE, 1200);
    // A press of one frame is one too; no press, none.
    assert_eq!(find_lrz_clips(&decode(&encode(&game_holding(&[1, 2, 3, 4], 1))), &[0, 1], None).len(), 1);
    assert_eq!(find_lrz_clips(&decode(&encode(&game_holding(&[1, 2, 3, 4], 0))), &[0, 1], None).len(), 0);
}

#[test]
fn clips_the_matchs_end_for_a_press_after_it_while_the_game_shows_game() {
    // Dolphin's AFTR chunk: the recording player's buttons from the frame after the last, a pair
    // where they change.
    let after_of = |buttons: &[(u32, u32)], port: i64, frames: u32| {
        let pairs: Vec<String> = buttons.iter().map(|(at, held)| format!("[{at},{held}]")).collect();
        let json = format!(r#"{{"port":{port},"pad":0,"frames":{frames},"buttons":[{}]}}"#, pairs.join(","));
        chunk("AFTR", json.as_bytes(), false)
    };
    let after = |buttons: &[(u32, u32)]| after_of(buttons, 1, 180);
    let with_after = |frames: &[Frame], extra: &[Vec<u8>]| {
        let mut data = encode(frames);
        for part in extra {
            data.extend_from_slice(part);
        }
        decode(&data)
    };
    let t = with_after(&game(&[1, 2, 3, 4]), &[after(&[(0, 0x100), (30, L_R_Z | 0x100), (34, 0)])]);
    assert_eq!(t.frames, 600);
    let recorded = t.after.as_ref().expect("the buttons after the end");
    assert_eq!(recorded.port, 1);
    assert_eq!(recorded.buttons[28..36], [0x100, 0x100, 0x170, 0x170, 0x170, 0x170, 0, 0]);
    assert_eq!(find_lrz_clips(&t, &[0, 1], None), vec![LrzClip { player: 0, frame: 599, start: 0, end: 599 }]);
    assert_eq!(
        analyze_timeline(&t, &options(false, true)).clips,
        vec![ReplayClip { kind: "clip".into(), port: 1, frame: 599, start_frame: 0, end_frame: 599 }]
    );
    // Another hotkey: only its buttons count.
    assert_eq!(find_lrz_clips(&t, &[0, 1], Some(0x0260)).len(), 0);
    // They are the player's that AFTR names: never another player's.
    assert_eq!(find_lrz_clips(&with_after(&game(&[1, 2, 3, 4]), &[after_of(&[(0, L_R_Z)], 2, 180)]), &[0], None).len(), 0);
    // A hold over the end, or a press right after a clip near it (the lockout), is no second clip.
    let mut late = game(&[1, 2, 3, 4]);
    for (f, row) in late.iter_mut().enumerate() {
        row.buttons = [if f >= 590 { L_R_Z } else { 0 }, 0];
    }
    assert_eq!(find_lrz_clips(&with_after(&late, &[after(&[(0, L_R_Z), (10, 0)])]), &[0, 1], None).len(), 1);
    assert_eq!(find_lrz_clips(&with_after(&late, &[after(&[(0, L_R_Z), (10, 0), (20, L_R_Z)])]), &[0, 1], None).len(), 1);
    // Two presses after the end: one clip.
    assert_eq!(
        find_lrz_clips(&with_after(&game(&[1, 2, 3, 4]), &[after(&[(5, L_R_Z), (6, 0), (100, L_R_Z)])]), &[0, 1], None).len(),
        1
    );
    // Nothing after the end, or a chunk that does not check out: no clip.
    assert!(with_after(&game(&[1, 2, 3, 4]), &[]).after.is_none());
    assert!(with_after(&game(&[1, 2, 3, 4]), &[after(&[(5, L_R_Z), (5, 0)])]).after.is_none());
    assert!(with_after(&game(&[1, 2, 3, 4]), &[after(&[(200, L_R_Z)])]).after.is_none());
}

#[test]
fn finds_presses_of_another_hotkey_across_both_button_bytes() {
    const L_R_A: u32 = 0x0160;
    let lra = decode(&encode(&game_pressing(&[1, 2, 3, 4], 10, L_R_A)));
    assert_eq!(find_lrz_clips(&lra, &[0, 1], None).len(), 0);
    assert_eq!(find_lrz_clips(&lra, &[0, 1], Some(L_R_A)).len(), 1);
    assert_eq!(find_lrz_clips(&lra, &[0, 1], Some(0x0100)).len(), 1);
    assert_eq!(find_lrz_clips(&decode(&encode(&game_holding(&[1, 2, 3, 4], 10))), &[0, 1], Some(L_R_A)).len(), 0);
    // Start + D-pad Down; more buttons held than the hotkey's still count.
    let start_down = decode(&encode(&game_pressing(&[1, 2, 3, 4], 10, 0x1004 | 0x0200)));
    assert_eq!(find_lrz_clips(&start_down, &[0, 1], Some(0x1004)).len(), 1);
    let with_buttons = AnalyzeOptions { clip_buttons: Some(L_R_A), ..options(false, true) };
    assert_eq!(analyze_timeline(&lra, &with_buttons).clips.len(), 1);
}

#[test]
fn counts_only_the_recording_players_l_r_z_by_default() {
    let options = options(true, true);
    let recorded_by = |port: i64| decode(&encode_with(&game_holding(&[1, 2, 3, 4], 40), port, false, false));
    assert_eq!(analyze_timeline(&recorded_by(1), &options).clips.len(), 1);
    assert_eq!(analyze_timeline(&recorded_by(2), &options).clips.len(), 0);
    let all = analyze_timeline(&recorded_by(2), &AnalyzeOptions { clip_players: ClipPlayers::All, ..options });
    assert_eq!(all.clips.iter().map(|c| c.port).collect::<Vec<_>>(), vec![1]);
    // (Replays > Highlights > My Highlights: the recorder's.)
    assert_eq!(all.recorder_port, Some(Some(2)));
}

/// An offline game has no recorder (bug report #1278): any of its players may press the hotkey, not a CPU.
#[test]
fn counts_every_offline_players_l_r_z_but_a_cpus() {
    let clips = |cpu: &str| {
        let info = format!(
            r#"{{"mode":"offline","players":[{{"port":1,"displayName":""{cpu}}},{{"port":2,"displayName":"","cpu":50}}],"isTeams":false,"stageId":2}}"#
        );
        let t = decode(&encode_info(&game_holding(&[1, 2, 3, 4], 40), &info, false, false));
        let found = analyze_timeline(&t, &options(true, true));
        assert_eq!(found.recorder_port, Some(None));
        (found.clips.len(), t.players.iter().map(|p| p.display_name.clone()).collect::<Vec<_>>())
    };
    assert_eq!(clips(""), (1, vec!["P1".into(), "CPU".into()]));
    assert_eq!(clips(r#","cpu":0"#), (0, vec!["CPU".into(), "CPU".into()]));
}

#[test]
fn plays_a_highlight_from_1_5_s_before_its_first_hit_to_1_s_after_the_string() {
    let dir = TempDir::new("highlights-");
    let file = dir.path("game.brep");
    std::fs::write(&file, encode(&game(&[1, 2, 3, 4]))).unwrap();
    let r = analyze_replay(&file, &options(true, false)).unwrap();
    assert_eq!(r.highlights.len(), 1);
    let h = &r.highlights[0];
    assert_eq!((h.attacker_port, h.victim_port, h.first_hit_frame, h.start_frame), (1, 2, 100, 10));
    // The string ends with Bob's hitstun (the last hit at 160, 30 frames of it), then 1 s.
    assert_eq!(h.end_frame, 160 + 30 + 60);
    assert_eq!(r.players.iter().map(|p| p.display_name.as_str()).collect::<Vec<_>>(), vec!["Alice", "Bob"]);
    let off = analyze_replay(&file, &options(false, true)).unwrap();
    assert_eq!(off.highlights.len(), 0);
}

#[test]
fn keeps_a_fighters_last_values_on_frames_it_was_not_read_between_lives_a_disconnects_last_frame() {
    // Bob is KO'd: a stock less at 300, then not read until 330 (between lives); nobody is read on
    // the last frame (the game ended in a disconnect).
    let mut frames = game(&[1, 2, 3, 4]);
    for (f, row) in frames.iter_mut().enumerate() {
        for (p, s) in row.fighters.iter_mut().enumerate() {
            s.stocks = if p == 1 && f >= 300 { 2 } else { 3 };
            s.blank = f == 599 || (p == 1 && f > 300 && f < 330);
        }
    }
    let t = decode(&encode(&frames));
    assert_eq!([t.stocks[1][299], t.stocks[1][300], t.stocks[1][315], t.stocks[1][330]], [3, 2, 2, 2]);
    assert_eq!([t.stocks[0][599], t.stocks[1][599]], [3, 2]);
    assert_eq!(t.damage[1][599], t.damage[1][598]);
    assert_eq!(t.players[1].entry_id, ENTRY_IDS[1]);
}

#[test]
fn gives_the_stage_and_everyones_stocks_through_the_game_for_the_rows() {
    // Bob loses a stock at frame 300.
    let mut frames = game(&[1, 2, 3, 4]);
    for (f, row) in frames.iter_mut().enumerate() {
        row.fighters[1].stocks = if f >= 300 { 2 } else { 3 };
    }
    let r = analyze_timeline(&decode(&encode(&frames)), &options(true, false));
    assert_eq!(r.stage_id, Some(Some(2)));
    assert_eq!(
        r.stocks,
        Some(vec![
            StockChange { frame: 0, port: 1, stocks: 3 },
            StockChange { frame: 0, port: 2, stocks: 3 },
            StockChange { frame: 300, port: 2, stocks: 2 },
        ])
    );
}

#[test]
fn shows_a_zelda_or_sheik_as_the_form_they_were_in_for_most_of_a_string_bug_report_323() {
    // Alice's live fighter: `kind` from frame `from` (90: just before the string's first hit at 100) on.
    let with_kind = |kind: u32, from: usize| {
        let mut frames = game(&[1, 2, 3, 4]);
        for (f, row) in frames.iter_mut().enumerate() {
            row.fighters[0].kind = if f >= from { kind } else { 0x0d };
        }
        frames
    };
    let forms = |frames: Vec<Frame>, character_id: i64| {
        let mut t = decode(&encode(&frames));
        t.players[0].character_id = character_id;
        let r = analyze_timeline(&t, &options(true, false));
        assert_eq!(r.highlights.len(), 1);
        r.highlights[0].forms.clone()
    };
    const ZELDA: i64 = 0x0e;
    const SHEIK: i64 = 0x0f;
    const FT_ZELDA: u32 = 0x0d;
    const FT_SHEIK: u32 = 0x0e;
    // Picked Zelda, transformed before the string: Sheik's. Picked Sheik and stayed: none.
    assert_eq!(forms(with_kind(FT_SHEIK, 90), ZELDA), Some(vec![Form { port: 1, character_id: SHEIK }]));
    assert_eq!(forms(with_kind(FT_SHEIK, 0), SHEIK), None);
    // Picked Sheik, Zelda for the string: Zelda's. Turning into Sheik after most of it: still Zelda's.
    assert_eq!(forms(with_kind(FT_ZELDA, 0), SHEIK), Some(vec![Form { port: 1, character_id: ZELDA }]));
    assert_eq!(forms(with_kind(FT_SHEIK, 170), SHEIK), Some(vec![Form { port: 1, character_id: ZELDA }]));
    // Anyone else: their character, whatever the fighter (another character's ftKind of 0x0e).
    assert_eq!(forms(with_kind(FT_SHEIK, 90), 2), None);
}

#[test]
fn refuses_a_file_without_fighter_memory_and_damaged_chunks() {
    let frames = encode(&game(&[1, 2, 3, 4]));
    let no_fighters = &frames[..32];
    assert!(decode_timeline(no_fighters).is_err());
    assert!(decode_timeline(b"not a replay at all, not at all").is_err());
    // A flipped byte in a late chunk: the frames before it are still read.
    let mut damaged = frames.clone();
    let at = damaged.len() - 10;
    damaged[at] ^= 0xff;
    let t = decode(&damaged);
    assert_eq!(t.frames, 540);
}

// ---------------------------------------------------------------------------------------------
// The recorded answers (tests/golden/highlights.json)
// ---------------------------------------------------------------------------------------------

mod golden {
    use super::common::{self, Diffs, TempDir};
    use ppo_replays::highlights::analyze_replay::{analyze_replay, analyze_timeline, AnalyzeOptions, ClipPlayers};
    use ppo_replays::highlights::detect_highlights::{find_conversions, move_starts, DetectOptions};
    use ppo_replays::highlights::lrz_clips::{find_lrz_clips, longest_lrz_hold};
    use ppo_replays::highlights::match_frames::match_frames;
    use ppo_replays::highlights::replay_frames::{decode_timeline, read_timeline, Timeline};
    use ppo_replays::js::ser_f64;
    use ppo_replays::replay_format::crc32;
    use serde_json::{json, Value};

    fn crc_f32(column: &[f32]) -> u32 {
        // (One NaN for all, as in the recording: which NaN a number is does not survive a JavaScript number.)
        let bytes: Vec<u8> =
            column.iter().flat_map(|v| if v.is_nan() { 0x7fc0_0000u32.to_le_bytes() } else { v.to_le_bytes() }).collect();
        crc32(&bytes)
    }
    fn crc_i32(column: &[i32]) -> u32 {
        crc32(&column.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())
    }
    fn crc_u32(column: &[u32]) -> u32 {
        crc32(&column.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())
    }
    fn crc_u16(column: &[u16]) -> u32 {
        crc32(&column.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())
    }
    fn each<T>(columns: &[Vec<T>], crc: fn(&[T]) -> u32) -> Value {
        json!(columns.iter().map(|c| crc(c)).collect::<Vec<u32>>())
    }

    fn timeline_summary(t: &Timeline) -> Value {
        json!({
            "firstFrame": t.first_frame,
            "frames": t.frames,
            "players": t.players.iter().map(|p| json!({
                "index": p.index,
                "port": p.port,
                "displayName": p.display_name,
                "connectCode": p.connect_code,
                "characterId": p.character_id,
                "costume": p.costume,
                "teamId": p.team_id,
                "entryId": p.entry_id,
            })).collect::<Vec<_>>(),
            "recorderPort": t.recorder_port,
            "isTeams": t.is_teams,
            "stageId": t.stage_id,
            "gameBuild": t.game_build,
            "damage": each(&t.damage, crc_f32),
            "stocks": each(&t.stocks, crc_i32),
            "status": each(&t.status, crc_i32),
            "attacker": each(&t.attacker, crc_u32),
            "anim": each(&t.anim, crc_f32),
            "motion": each(&t.motion, crc_i32),
            "x": each(&t.x, crc_f32),
            "y": each(&t.y, crc_f32),
            "kind": each(&t.kind, crc_u32),
            "aerialLandings": each(&t.aerial_landings, crc_f32),
            "lCancels": each(&t.l_cancels, crc_f32),
            "hitRecord": t.hit_record.as_ref().map(|h| each(h, crc_u32)),
            "pads": t.pads.iter().map(|p| crc32(p)).collect::<Vec<u32>>(),
            "after": t.after.as_ref().map(|a| json!({ "port": a.port, "frames": a.buttons.len(), "buttons": crc_u16(&a.buttons) })),
        })
    }

    #[derive(serde::Serialize)]
    struct Number(#[serde(serialize_with = "ser_f64")] f64);

    fn options(highlights: bool, clips: bool, clip_players: ClipPlayers, clip_buttons: Option<u32>) -> AnalyzeOptions {
        AnalyzeOptions { highlights, clips, clip_players, clip_buttons }
    }

    fn summary(data: &[u8]) -> Value {
        let t = match decode_timeline(data) {
            Ok(t) => t,
            Err(e) => return json!({ "error": e.0 }),
        };
        let everyone: Vec<usize> = t.players.iter().map(|p| p.index).collect();
        let clips: Vec<Value> = [None, Some(0x0010), Some(0x0160), Some(0x1004), Some(0)]
            .into_iter()
            .map(|buttons| {
                let found = find_lrz_clips(&t, &everyone, buttons);
                json!(found
                    .iter()
                    .map(|c| json!({ "player": c.player, "frame": c.frame, "start": c.start, "end": c.end }))
                    .collect::<Vec<_>>())
            })
            .collect();
        let scores: Vec<Number> =
            find_conversions(&t, DetectOptions { no_variety: true }).iter().map(|c| Number(c.score)).collect();
        json!({
            "timeline": timeline_summary(&t),
            "moveStarts": everyone.iter().map(|i| crc_i32(&move_starts(&t, *i))).collect::<Vec<u32>>(),
            "conversions": find_conversions(&t, DetectOptions::default()),
            "scoresWithoutVariety": scores,
            "holds": everyone.iter().map(|i| longest_lrz_hold(&t, *i)).collect::<Vec<usize>>(),
            "clips": clips,
            "analyzed": [
                analyze_timeline(&t, &options(true, true, ClipPlayers::Local, None)),
                analyze_timeline(&t, &options(true, true, ClipPlayers::All, Some(0x0160))),
                analyze_timeline(&t, &options(false, true, ClipPlayers::All, None)),
                analyze_timeline(&t, &options(true, false, ClipPlayers::Local, None)),
            ],
        })
    }

    #[test]
    fn golden_highlights() {
        let golden = common::golden("highlights");
        let mut diffs = Diffs::default();
        for case in golden["cases"].as_array().unwrap() {
            let data = common::base64(case["bytes"].as_str().unwrap());
            diffs.check(case["name"].as_str().unwrap(), &summary(&data), &case["output"]);
        }
        diffs.finish("highlights");
    }

    #[test]
    fn golden_highlight_files() {
        let golden = common::golden("highlights");
        let mut diffs = Diffs::default();
        let dir = TempDir::new("golden-highlights-");
        for (i, case) in golden["files"].as_array().unwrap().iter().enumerate() {
            let full = dir.path(&format!("{i}.brep"));
            if case["folder"] == json!(true) {
                std::fs::create_dir(&full).unwrap();
            } else if let Some(bytes) = case["bytes"].as_str() {
                std::fs::write(&full, common::base64(bytes)).unwrap();
            }
            let ours = json!({
                "timeline": match read_timeline(&full) {
                    Ok(t) => timeline_summary(&t),
                    Err(e) => json!({ "error": e.message() }),
                },
                "analyzed": match analyze_replay(&full, &options(true, true, ClipPlayers::All, None)) {
                    Ok(r) => serde_json::to_value(r).unwrap(),
                    Err(e) => json!({ "error": e.message() }),
                },
                "matchFrames": match match_frames(&full) {
                    Ok(item) => serde_json::to_value(item).unwrap(),
                    Err(message) => json!({ "error": message }),
                },
            });
            // (The file's path, which is another at each run, is written as <path>.)
            let escaped = serde_json::to_string(&full).unwrap();
            let text = serde_json::to_string(&ours).unwrap().replace(&escaped[1..escaped.len() - 1], "<path>");
            // A folder: Windows says its size is 0, so the recording reads nothing of it and finds no
            // replay; on macOS and Linux it has a size and the read fails (EISDIR).
            let name = case["name"].as_str().unwrap();
            diffs.check_unless_windows_answer(name, &serde_json::from_str(&text).unwrap(), &case["output"], name == "a folder");
        }
        diffs.finish("highlight files");
    }
}
