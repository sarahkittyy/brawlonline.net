//! The cases of replay_marks.

mod common;

use ppo_replays::highlights::replay_marks::{replay_marks, request_marks, without_removed_clips, PlaybackMark, MAX_REPLAY_MARKS};
use ppo_replays::highlights::types::{ManualClip, ReplayClip, ReplayHighlight, ReplayHighlights};

const A: &str = "C:/r/2026-11-20 1200 Ranked G1 - a (Fox) vs b (Wolf).brep";
const B: &str = "C:/r/2026-11-20 1210 Ranked G2 - a (Fox) vs b (Wolf).brep";

fn found(highlights: &[(i64, i64)], clips: &[(i64, i64)]) -> ReplayHighlights {
    let mut found = ReplayHighlights::empty(0);
    found.highlights = highlights
        .iter()
        .map(|&(start_frame, end_frame)| ReplayHighlight {
            kind: "highlight".into(),
            attacker_port: 1,
            victim_port: 2,
            first_hit_frame: start_frame,
            start_frame,
            end_frame,
            kill: false,
            forms: None,
            score: 0.0,
        })
        .collect();
    found.clips = clips
        .iter()
        .map(|&(start_frame, end_frame)| ReplayClip { kind: "clip".into(), port: 1, frame: end_frame, start_frame, end_frame })
        .collect();
    found
}

fn manual(path: &str, start_frame: f64, end_frame: f64) -> ManualClip {
    ManualClip {
        path: path.into(),
        start_frame,
        end_frame,
        saved_at: String::new(),
        date: String::new(),
        players: Vec::new(),
        is_teams: false,
        recorder_port: None,
        stage_id: None,
        game_build: None,
        spectated: None,
        source: None,
    }
}

fn mark(path: &str, start_frame: f64, end_frame: f64) -> PlaybackMark {
    PlaybackMark { path: path.into(), start_frame, end_frame, position: 0 }
}

#[test]
fn has_every_highlight_hotkey_clip_and_manual_clip_of_the_replay_by_start_each_once() {
    let marks = replay_marks(
        A,
        Some(&found(&[(3000, 3300), (900, 1100)], &[(2000, 3320), (900, 1100)])),
        &[manual(A, 5000.0, 6200.0), manual(B, 100.0, 200.0), manual(A, 2000.0, 3320.0)],
    );
    assert_eq!(marks, [mark(A, 900.0, 1100.0), mark(A, 2000.0, 3320.0), mark(A, 3000.0, 3300.0), mark(A, 5000.0, 6200.0)]);
    // The keys as the request file has them.
    assert_eq!(
        serde_json::to_string(&marks[0]).unwrap(),
        format!("{{\"path\":\"{A}\",\"startFrame\":900,\"endFrame\":1100,\"position\":0}}")
    );
}

#[test]
fn a_hotkey_clip_the_player_removed_has_no_star() {
    let game = || found(&[(900, 1100)], &[(0, 700), (0, 1000), (2000, 3320)]);
    let marks = |path: &str, removed: &[String]| replay_marks(path, Some(&without_removed_clips(path, game(), removed)), &[]);
    let removed = [format!("{A}|0|700"), format!("{A}|900|1100"), format!("{B}|2000|3320")];
    // (The two that start with the game are told apart by their ends; a highlight stays.)
    assert_eq!(marks(A, &removed), [mark(A, 0.0, 1000.0), mark(A, 900.0, 1100.0), mark(A, 2000.0, 3320.0)]);
    assert_eq!(marks(B, &removed), [mark(B, 0.0, 700.0), mark(B, 0.0, 1000.0), mark(B, 900.0, 1100.0)]);
}

#[test]
fn leaves_out_frames_that_arent_a_clip() {
    assert_eq!(replay_marks(A, Some(&found(&[(300, 200), (-5, 10)], &[])), &[]), []);
    // (A highlight's frames are whole numbers here; a manual clip's are any number, as the settings hold them.)
    assert_eq!(
        replay_marks(
            A,
            None,
            &[manual(A, f64::NAN, 4.0), manual(A, 300.0, 200.0), manual(A, -5.0, 10.0), manual(A, 1.0, f64::INFINITY)]
        ),
        []
    );
}

#[tokio::test]
async fn has_the_manual_clips_of_a_replay_whose_highlights_cant_be_read() {
    let marks = request_marks(
        &[A.to_string(), B.to_string(), A.to_string()],
        |p| async move {
            if p == B {
                return Err("damaged");
            }
            Ok(found(&[(10, 70)], &[]))
        },
        &[manual(B, 400.0, 500.0)],
    )
    .await;
    assert_eq!(marks, [mark(A, 10.0, 70.0), mark(B, 400.0, 500.0)]);
}

#[tokio::test]
async fn stops_at_dolphins_limit() {
    let many: Vec<(i64, i64)> = (0..MAX_REPLAY_MARKS as i64 + 50).map(|i| (i * 10, i * 10 + 5)).collect();
    let marks = request_marks(&[A.to_string()], |_| async { Ok::<_, ()>(found(&many, &[])) }, &[]).await;
    assert_eq!(marks.len(), MAX_REPLAY_MARKS);
}

/// A number as the golden file names it (`Number(text)`).
fn number(text: &str) -> f64 {
    match text {
        "NaN" => f64::NAN,
        "Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        other => other.parse().unwrap(),
    }
}

/// tests/golden/folders.json `marks`: 120 seeded sets of highlights, clips and manual clips
/// (frames that are not a clip, the same clip several times, more than Dolphin takes, replays whose
/// highlights can't be read), each through `replay_marks` with and without highlights and through
/// `request_marks`.
#[tokio::test]
async fn golden_marks() {
    use serde_json::json;

    const PATHS: [&str; 4] = ["C:/r/a.brep", "C:/r/b.brep", "C:/r/A.brep", ""];
    let golden = common::golden("folders");
    let mut diffs = common::Diffs::default();
    for case in golden["marks"].as_array().unwrap() {
        let pairs = |key: &str| -> Vec<(i64, i64)> {
            case[key].as_array().unwrap().iter().map(|p| (p[0].as_i64().unwrap(), p[1].as_i64().unwrap())).collect()
        };
        let (highlights, clips) = (pairs("highlights"), pairs("clips"));
        let manual_clips: Vec<ManualClip> = case["manual"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| manual(m["path"].as_str().unwrap(), number(m["startFrame"].as_str().unwrap()), number(m["endFrame"].as_str().unwrap())))
            .collect();
        let asked: Vec<String> = case["asked"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()).collect();
        let damaged: Vec<&str> = case["damaged"].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect();
        let one = replay_marks(PATHS[0], Some(&found(&highlights, &clips)), &manual_clips);
        let none = replay_marks(PATHS[1], None, &manual_clips);
        let request = request_marks(
            &asked,
            |p| {
                let result = if damaged.contains(&p.as_str()) {
                    Err("damaged")
                } else {
                    let shift = PATHS.iter().position(|path| *path == p).unwrap() as i64 * 7;
                    let shifted = |list: &[(i64, i64)]| list.iter().map(|&(a, b)| (a + shift, b + shift)).collect::<Vec<_>>();
                    Ok(found(&shifted(&highlights), &shifted(&clips)))
                };
                async move { result }
            },
            &manual_clips,
        )
        .await;
        let value = |marks: &[PlaybackMark]| serde_json::to_value(marks).unwrap();
        diffs.check(
            case["name"].as_str().unwrap(),
            &json!({ "one": value(&one), "none": value(&none), "request": value(&request) }),
            &json!({ "one": case["one"], "none": case["none"], "request": case["request"] }),
        );
    }
    diffs.finish("folders.json marks");
}
