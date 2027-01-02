//! The cases of replay_format, and the golden file of the format
//! (tests/golden/replay_format.json).

mod common;

use common::{chunk, header, trailer, Diffs, TempDir};
use ppo_replays::replay_format::{
    is_replay_file_name, parse_replay_header, read_replay_file_info, read_replay_header, to_slippi_shapes, ReplayFormatError,
    ReplayHeaderInfo, ReplayPlayer,
};
use serde_json::{json, Value};

// A replay as Dolphin writes it (ReplayFile.cpp): header, chunks, trailer.

fn info() -> Value {
    json!({
        "v": 1,
        "startTime": "2026-10-12T18:03:12.345Z",
        "mode": "ranked",
        "matchId": "mode.ranked-2026-10-12T18:02:55.120Z-1a",
        "gameIndex": 2,
        "isTeams": false,
        "stageId": 2,
        "players": [
            { "port": 2, "uid": "u2", "displayName": "Bob", "connectCode": "BOB#2", "characterId": 0x13, "costume": 1, "teamId": null },
            { "port": 1, "uid": "u1", "displayName": "Alice\u{202e}", "connectCode": "ALIC#1", "characterId": 7, "costume": 0, "teamId": null },
        ],
        "rules": { "stocks": 4, "timeMinutes": 8 },
        "recorder": { "port": 1, "role": "host" },
        "build": { "dolphin": "test", "sim": 1, "game": "RSBE01" },
        "session": { "startFrame": 120 },
    })
}

fn endg() -> Value {
    json!({
        "endMethod": "game",
        "firstFrame": 0,
        "lastFrame": 5000,
        "finalFrame": 4992,
        "winnerPort": 1,
        "players": [
            { "port": 1, "stocks": 2, "damage": 40.5, "isWinner": true },
            { "port": 2, "stocks": 0, "damage": 0, "isWinner": false },
        ],
    })
}

fn replay_with(with_endg: bool, info_value: Option<Value>) -> Vec<u8> {
    let mut out = header(0xab);
    out.extend(chunk("INFO", info_value.unwrap_or_else(info).to_string().as_bytes(), false));
    out.extend(chunk("SETP", b"{}", false));
    out.extend(chunk("FRMS", &[1u8; 300], true));
    if with_endg {
        let offset = out.len() as u32;
        out.extend(chunk("ENDG", endg().to_string().as_bytes(), false));
        out.extend(trailer(offset, 5000));
    }
    out
}

fn replay() -> Vec<u8> {
    replay_with(true, None)
}

fn parse(b: &[u8]) -> Result<ReplayHeaderInfo, ReplayFormatError> {
    parse_replay_header(b, b, b.len() as u64)
}

#[test]
fn lists_our_brep_replays_only() {
    assert!(is_replay_file_name("2026-10-12 1403 Ranked G2 - Alice (Fox) vs Bob (Marth).brep"));
    assert!(is_replay_file_name("a.BREP"));
    assert!(!is_replay_file_name("Game_20231030T2041.slp"));
    assert!(!is_replay_file_name("old.rep"));
}

#[test]
fn reads_the_metadata_and_the_result() {
    let h = parse(&replay()).unwrap();
    assert!(h.complete);
    assert_eq!(h.uid, "ab".repeat(16));
    assert_eq!(h.meta.mode, "ranked");
    assert_eq!(h.meta.players.iter().map(|p| p.port).collect::<Vec<_>>(), [1, 2]);
    // Text from another player's machine: control and bidi characters are taken out.
    assert_eq!(h.meta.players[0].display_name, "Alice");
    let end = h.end.as_ref().unwrap();
    assert_eq!(end.winner_port, Some(1));
    assert_eq!(end.end_method, "game");
    // The frames recorded, as playback seeks them (a whole match rendered to video).
    assert_eq!(end.first_frame, 0);
    assert_eq!(end.last_frame, 5000);
    let s = to_slippi_shapes(&h);
    assert_eq!(s.winner_indices, [0]);
    assert_eq!(s.settings.match_info.session_id.as_deref(), info()["matchId"].as_str());
    assert_eq!(s.settings.match_info.game_number, 2);
    assert_eq!(s.settings.players.iter().map(|p| p.character_id).collect::<Vec<_>>(), [7, 0x13]);
    // Slippi's frame numbers (the countdown from -123): the last frame of the game's clock.
    assert_eq!(s.metadata.last_frame, Some(5000 + 120 - 123));
}

/// An offline game (bug report #1278): nobody's account, no match, a CPU as Slippi's shapes name one.
#[test]
fn reads_an_offline_game_with_a_cpu() {
    let mut offline = info();
    offline["mode"] = json!("offline");
    offline["matchId"] = json!("");
    offline["players"] = json!([
        { "port": 1, "uid": "", "displayName": "", "connectCode": "", "characterId": 7, "costume": 0, "teamId": null },
        { "port": 3, "uid": "", "displayName": "", "connectCode": "", "characterId": 0x13, "costume": 1, "teamId": null, "cpu": 60 },
    ]);
    offline.as_object_mut().unwrap().remove("recorder");
    let h = parse(&replay_with(true, Some(offline))).unwrap();
    assert_eq!(h.meta.mode, "offline");
    assert_eq!(h.meta.recorder_port, None);
    assert_eq!(h.meta.players.iter().map(|p| p.cpu).collect::<Vec<_>>(), [None, Some(60)]);
    let s = to_slippi_shapes(&h).settings;
    assert_eq!(s.match_info.session_id, None);
    assert_eq!(s.players.iter().map(|p| (p.port, p.kind)).collect::<Vec<_>>(), [(1, 0), (3, 1)]);
}

#[test]
fn reads_a_game_in_progress_or_cut_short_by_a_crash_metadata_no_result() {
    let b = replay_with(false, None);
    let h = parse(&b).unwrap();
    assert!(!h.complete);
    assert_eq!(h.end, None);
    assert_eq!(to_slippi_shapes(&h).winner_indices, Vec::<i64>::new());
    // Cut in the middle of the frames: still the same.
    assert_eq!(Some(parse(&b[..b.len() - 5]).unwrap().meta.match_id.as_str()), info()["matchId"].as_str());
}

#[test]
fn ignores_a_trailer_that_does_not_check_out() {
    let mut b = replay();
    let last = b.len() - 1;
    b[last] ^= 0xff;
    let h = parse(&b).unwrap();
    assert!(!h.complete);
    assert_eq!(h.end, None);
}

#[test]
fn refuses_what_is_not_a_replay_or_is_damaged() {
    assert!(parse(b"not a replay at all, not even close...").is_err());
    let mut newer = replay();
    newer[8..10].copy_from_slice(&2u16.to_le_bytes());
    assert!(parse(&newer).unwrap_err().0.contains("newer"));
    let mut damaged = replay();
    damaged[60] ^= 0xff; // inside the INFO chunk
    assert!(parse(&damaged).is_err());
    let not_json = replay_with(true, Some(json!("x")));
    assert!(parse(&not_json).is_err());
}

#[test]
fn bounds_what_a_hostile_file_can_make_it_do() {
    // An INFO chunk that claims more than the limit, or a deflate bomb for ENDG: refused or
    // ignored, never inflated past the limit.
    let mut big = replay();
    big[32 + 12..32 + 16].copy_from_slice(&(10u32 * 1024 * 1024).to_le_bytes());
    assert!(parse(&big).is_err());
    let mut bomb = replay_with(false, None);
    bomb.extend(chunk("ENDG", &vec![0x20u8; 1 << 20], true));
    assert_eq!(parse(&bomb).unwrap().end, None);
    // Absurd values in the metadata are dropped, not trusted.
    let mut odd_info = info();
    odd_info["gameIndex"] = json!(1e30);
    odd_info["players"] = json!([{ "port": 9 }, { "port": 1, "characterId": -5 }]);
    let odd = parse(&replay_with(true, Some(odd_info))).unwrap();
    assert_eq!(odd.meta.game_index, 1);
    assert_eq!(
        odd.meta.players,
        [ReplayPlayer {
            port: 1,
            uid: "".into(),
            display_name: "".into(),
            connect_code: "".into(),
            character_id: 0xff,
            costume: 0,
            team_id: None,
            cpu: None
        }]
    );
}

#[test]
fn reads_a_file_from_the_disk_and_lists_a_damaged_one_by_name() {
    let dir = TempDir::new("ppo-brep-");
    std::fs::write(dir.path("a.brep"), replay()).unwrap();
    std::fs::write(dir.path("b.brep"), vec![0u8; 42]).unwrap();
    assert!(read_replay_header(&dir.path("a.brep")).unwrap().complete);
    let a = read_replay_file_info(&dir.root(), "a.brep");
    assert_eq!(a.settings.as_ref().unwrap().players.len(), 2);
    let b = read_replay_file_info(&dir.root(), "b.brep");
    assert_eq!(b.size_bytes, 42);
    assert_eq!(b.settings, None);
}

// ---------------------------------------------------------------------------------------------
// Golden: the recorded answers for the same bytes
// ---------------------------------------------------------------------------------------------

/// A case's answer as the recording writes it: `{ header, slippi }` or `{ error }`.
fn answer(result: Result<ReplayHeaderInfo, String>) -> Value {
    match result {
        Ok(h) => json!({ "header": serde_json::to_value(&h).unwrap(), "slippi": serde_json::to_value(to_slippi_shapes(&h)).unwrap() }),
        Err(message) => json!({ "error": message }),
    }
}

fn minus_zero_is_zero(value: &mut Value) {
    match value {
        Value::Object(map) if map.get("$ppo") == Some(&json!("number")) && map.get("v") == Some(&json!("-0")) => *value = json!(0),
        Value::Object(map) => map.values_mut().for_each(minus_zero_is_zero),
        Value::Array(items) => items.iter_mut().for_each(minus_zero_is_zero),
        _ => {}
    }
}

#[test]
fn golden_replay_format() {
    let golden = common::golden("replay_format");
    let mut diffs = Diffs::default();

    for case in golden["names"].as_array().unwrap() {
        let name = case["input"].as_str().unwrap();
        // A name with a backslash: Windows' path.extname takes it as a separator, macOS' and Linux' do not.
        diffs.check_unless_windows_answer(&format!("isReplayFileName {name:?}"), &json!(is_replay_file_name(name)), &case["output"], name.contains('\\'));
    }
    for case in golden["crc32"].as_array().unwrap() {
        let bytes = common::base64(case["input"].as_str().unwrap());
        diffs.check("crc32", &json!(ppo_replays::replay_format::crc32(&bytes)), &case["output"]);
    }
    // parseReplayHeader(bytes, bytes, bytes.length)
    for case in golden["parse"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let bytes = common::base64(case["bytes"].as_str().unwrap());
        let mut theirs = case["output"].clone();
        if name == "info text minus zero" {
            // INFO's whole numbers are integers here: a "-0" in the file is 0, where JavaScript keeps
            // -0. (A result's `damage` is a double and keeps it: the
            // case "endg damage minus zero".)
            minus_zero_is_zero(&mut theirs);
        }
        diffs.check(&format!("parse {name}"), &answer(parse(&bytes).map_err(|e| e.0)), &theirs);
    }
    // parseReplayHeader(head, tail, size) with the head, tail and size given apart.
    for case in golden["windows"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let head = common::base64(case["head"].as_str().unwrap());
        let tail = common::base64(case["tail"].as_str().unwrap());
        let size = case["size"].as_u64().unwrap();
        diffs.check(&format!("window {name}"), &answer(parse_replay_header(&head, &tail, size).map_err(|e| e.0)), &case["output"]);
    }
    // readReplayHeader and readReplayFileInfo of files on the disk (`parts`: [byte, count] runs, so a
    // long file stays short here).
    let dir = TempDir::new("ppo-brep-golden-");
    for case in golden["files"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let mut bytes = Vec::new();
        for part in case["parts"].as_array().unwrap() {
            match part {
                Value::String(text) => bytes.extend(common::base64(text)),
                run => bytes.extend(std::iter::repeat_n(run[0].as_u64().unwrap() as u8, run[1].as_u64().unwrap() as usize)),
            }
        }
        let file = "case.brep";
        std::fs::write(dir.path(file), &bytes).unwrap();
        diffs.check(
            &format!("file {name}"),
            &answer(read_replay_header(&dir.path(file)).map_err(|e| e.message().to_string())),
            &case["output"],
        );
        // (The file's creation time is the test's own: everything else of the info.)
        let mut info = serde_json::to_value(read_replay_file_info(&dir.root(), file)).unwrap();
        assert!(info["birthTime"].is_string(), "{name}: birthTime");
        info["birthTime"] = json!("-");
        diffs.check(&format!("file info {name}"), &info, &case["info"]);
    }
    // A file that is not there.
    let missing = read_replay_file_info(&dir.root(), "none.brep");
    diffs.check("missing file info", &serde_json::to_value(missing).unwrap(), &golden["missing"]["info"]);
    let error = read_replay_header(&dir.path("none.brep")).unwrap_err();
    let message = error.message().replace(&dir.path("none.brep"), "<path>");
    diffs.check("missing file", &json!(message), &golden["missing"]["error"]);
    diffs.finish("replay_format");
}
