//! spectate/spectate_client.test.ts, case for case.

mod common;

use common::*;
use ppo_spectate::live_game_file::{frms_last_frame, LiveGameFile};
use ppo_spectate::spectate_client::{pick_auto_play, start_place};
use serde_json::{json, Value};

fn path_of(dir: &std::path::Path, name: &str) -> String {
    dir.join(name).to_str().unwrap().to_owned()
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

// ---------------------------------------------------------------- LiveGameFile

#[tokio::test]
async fn writes_the_header_the_chunks_as_relayed_and_the_trailer_a_whole_replay() {
    let dir = temp_dir("spectate-");
    let p = path_of(&dir, "1.brep");
    let mut f = LiveGameFile::create(&p, UID).await.unwrap();
    let info = chunk("INFO", b"{}", false);
    let a = frms(600, 60);
    let b = frms(660, 23);
    let endg = chunk("ENDG", br#"{"endMethod":"game"}"#, false);
    for c in [&info, &a, &b, &endg] {
        f.append(c).await.unwrap();
    }
    f.end().await.unwrap();
    let bytes = std::fs::read(&p).unwrap();
    assert_eq!(bytes[..8], [0x89, 0x42, 0x52, 0x50, 0x0d, 0x0a, 0x1a, 0x0a]);
    assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 1);
    assert_eq!(u32_at(&bytes, 12), 32);
    assert_eq!(hex(&bytes[16..32]), UID);
    assert_eq!(bytes[32..bytes.len() - 16], [info.clone(), a.clone(), b.clone(), endg.clone()].concat());
    let t = &bytes[bytes.len() - 16..];
    assert_eq!(&t[..4], b"BRPT");
    assert_eq!(u32_at(t, 4) as usize, 32 + info.len() + a.len() + b.len()); // where ENDG starts
    assert_eq!(u32_at(t, 8), 682); // the last frame
    assert_eq!(u32_at(t, 12), crc32fast::hash(&t[..12]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn has_no_trailer_when_the_game_didnt_end_and_refuses_what_isnt_a_chunk() {
    let dir = temp_dir("spectate-");
    let p = path_of(&dir, "2.brep");
    let mut f = LiveGameFile::create(&p, UID).await.unwrap();
    f.append(&frms(600, 60)).await.unwrap();
    assert!(f.append(b"not a chunk at all, really").await.is_err());
    f.close().await.unwrap();
    assert_eq!(std::fs::read(&p).unwrap().len(), 32 + frms(600, 60).len());
    assert!(LiveGameFile::create(&path_of(&dir, "x.brep"), "../../etc").await.is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reads_an_frms_chunks_last_frame_and_nothing_from_a_broken_one() {
    assert_eq!(frms_last_frame(&frms(1200, 60)), Some(1259.0));
    let mut broken = frms(1200, 60);
    broken[20..].fill(0);
    assert_eq!(frms_last_frame(&broken), None);
}

// ---------------------------------------------------------------- choosing what to watch

fn with_game(mut entry: Value, patch: Value) -> Value {
    for (key, value) in patch.as_object().unwrap() {
        if value.is_null() {
            // `place: undefined`
            entry["game"].as_object_mut().unwrap().shift_remove(key);
        } else {
            entry["game"][key] = value.clone();
        }
    }
    entry
}

fn id_of(picked: Option<Value>) -> Option<String> {
    picked.map(|g| g["id"].as_str().unwrap().to_owned())
}

#[test]
fn starts_at_the_game_being_played_or_at_the_next_one_between_games() {
    assert_eq!(start_place(&entry(STREAM, "2026-10-14T01:00:00Z")).unwrap(), Some(json!(1)));
    let between = with_game(entry(STREAM, "2026-10-14T01:00:00Z"), json!({ "place": 2, "state": "between" }));
    assert_eq!(start_place(&between).unwrap(), Some(json!(3)));
    let old = with_game(entry(STREAM, "2026-10-14T01:00:00Z"), json!({ "place": null }));
    assert_eq!(start_place(&old).unwrap(), None);
    // An ended stream is watched from its first game.
    let ended = with_game(entry(STREAM, "2026-10-14T01:00:00Z"), json!({ "place": 3, "state": "over" }));
    assert_eq!(start_place(&ended).unwrap(), None);
}

#[test]
fn auto_play_takes_the_newest_live_game_leaving_out_the_one_watched_the_players_own_and_ended_ones() {
    let mut mine = entry("cccccccccccc", "2026-10-14T01:09:00Z");
    mine["players"] =
        json!([{ "uid": ME, "displayName": "me", "connectCode": "ME#1", "characterId": 1, "costume": 0, "teamId": null, "wins": 0 }]);
    let games = vec![
        entry("aaaaaaaaaaaa", "2026-10-14T01:00:00Z"),
        entry("bbbbbbbbbbbb", "2026-10-14T01:05:00Z"),
        mine,
        with_game(entry("dddddddddddd", "2026-10-14T01:08:00Z"), json!({ "state": "over" })),
    ];
    let list = json!({ "games": games });
    assert_eq!(id_of(pick_auto_play(&list, None, ME, &[]).unwrap()).as_deref(), Some("bbbbbbbbbbbb"));
    assert_eq!(id_of(pick_auto_play(&list, Some("bbbbbbbbbbbb"), ME, &[]).unwrap()).as_deref(), Some("aaaaaaaaaaaa"));
    assert_eq!(pick_auto_play(&json!({ "games": [games[2]] }), None, ME, &[]).unwrap(), None);
    // A game being played comes before a newer one waiting for its set's next game.
    let waiting = with_game(entry("eeeeeeeeeeee", "2026-10-14T01:20:00Z"), json!({ "state": "between" }));
    let with_waiting: Vec<Value> = games.iter().cloned().chain([waiting.clone()]).collect();
    assert_eq!(id_of(pick_auto_play(&json!({ "games": with_waiting }), None, ME, &[]).unwrap()).as_deref(), Some("bbbbbbbbbbbb"));
    assert_eq!(
        id_of(pick_auto_play(&json!({ "games": [games[0], waiting] }), Some("aaaaaaaaaaaa"), ME, &[]).unwrap()).as_deref(),
        Some("eeeeeeeeeeee")
    );
}

#[test]
fn auto_play_picks_only_the_games_spectates_games_filter_picked_waiting_when_none_of_theirs_is_live() {
    let mut rex = entry("ffffffffffff", "2026-10-14T01:30:00Z");
    rex["build"] = json!("rex-0.5");
    let list = json!({ "games": [entry("aaaaaaaaaaaa", "2026-10-14T01:00:00Z"), rex] });
    assert_eq!(id_of(pick_auto_play(&list, None, ME, &[]).unwrap()).as_deref(), Some("ffffffffffff"));
    assert_eq!(id_of(pick_auto_play(&list, None, ME, &[json!("pplus")]).unwrap()).as_deref(), Some("aaaaaaaaaaaa"));
    assert_eq!(id_of(pick_auto_play(&list, None, ME, &[json!("rex-0.5")]).unwrap()).as_deref(), Some("ffffffffffff"));
    assert_eq!(id_of(pick_auto_play(&list, None, ME, &[json!("rex-0.5"), json!("pplus")]).unwrap()).as_deref(), Some("ffffffffffff"));
    assert_eq!(pick_auto_play(&json!({ "games": [rex] }), None, ME, &[json!("pplus")]).unwrap(), None);
}
