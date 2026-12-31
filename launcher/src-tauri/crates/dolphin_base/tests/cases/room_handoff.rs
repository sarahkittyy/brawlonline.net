//! `room_handoff`'s cases.

use crate::support::{write, TempDir};
use ppo_dolphin_base::hand_off_target::{QUEUE_RANKED_PAIRED, QUEUE_UNRANKED_PAIRED};
use ppo_dolphin_base::js::{date_now, date_parse, to_iso_string};
use ppo_dolphin_base::room_handoff::{
    clear_room_request, hand_off_room, is_connect_code, is_room_code, is_ruleset_code, read_game_status, request_path,
    status_path, write_room_request, GameStatus, HandOffOptions, RoomHandOffResult, RoomVisibility, CREATE_ROOM, QUEUE_RANKED,
    QUEUE_UNRANKED, STATUS_FRESH_MS,
};
use serde_json::{json, Value};
use std::time::Duration;

fn at(text: &str) -> i64 {
    date_parse(text) as i64
}

/// `writeStatus`: the given fields over `{version: 1, state: "idle", updatedAt: now}`.
fn write_status(dir: &str, s: Value) {
    let mut status = json!({ "version": 1, "state": "idle", "updatedAt": to_iso_string(date_now()) });
    for (key, value) in s.as_object().unwrap() {
        status[key] = value.clone();
    }
    write(&status_path(dir), status.to_string());
}

fn read_request(dir: &str) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(request_path(dir)).ok()?).ok()
}

async fn wait_for_request(dir: &str) -> Value {
    loop {
        if let Some(req) = read_request(dir) {
            return req;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn fast() -> HandOffOptions {
    HandOffOptions { ack_timeout_ms: Some(300), poll_ms: Some(20), ..Default::default() }
}

fn refused(message: &str) -> RoomHandOffResult {
    RoomHandOffResult::Refused { message: Some(message.to_string()) }
}

// room hand-off

#[test]
fn knows_room_codes() {
    assert!(is_room_code("KFQB"));
    for bad in ["kfqb", "KFQ", "KAQB", "KYQB", "KFQBB", ""] {
        assert!(!is_room_code(bad), "{bad}");
    }
}

#[test]
fn knows_connect_codes() {
    for ok in ["SARA#1", "AB#9999", "ABCD#123"] {
        assert!(is_connect_code(ok), "{ok}");
    }
    for bad in ["sara#1", "A#1", "ABCDE#1", "ABCD#1234", "AB#0", "AB#", "AB1", "AB#12a", "KFQB"] {
        assert!(!is_connect_code(bad), "{bad}");
    }
}

#[tokio::test]
async fn writes_a_direct_request_for_a_connect_code() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    let req = write_room_request(&dir, "SARA#12", at("2026-10-10T12:00:00Z"), None, None).await.unwrap();
    assert_eq!(
        read_request(&dir),
        Some(json!({
            "version": 1,
            "id": req.id,
            "kind": "direct",
            "connectCode": "SARA#12",
            "createdAt": "2026-10-10T12:00:00.000Z",
        }))
    );
}

#[tokio::test]
async fn writes_a_create_request() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    let req = write_room_request(&dir, CREATE_ROOM, at("2026-10-10T12:00:00Z"), None, None).await.unwrap();
    assert_eq!(
        read_request(&dir),
        Some(json!({ "version": 1, "id": req.id, "kind": "create", "createdAt": "2026-10-10T12:00:00.000Z" }))
    );
}

#[tokio::test]
async fn writes_a_create_request_with_a_ruleset() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    let req = write_room_request(&dir, CREATE_ROOM, at("2026-10-10T12:00:00Z"), Some("KFQBTR"), None).await.unwrap();
    assert_eq!(
        read_request(&dir),
        Some(json!({
            "version": 1,
            "id": req.id,
            "kind": "create",
            "ruleset": "KFQBTR",
            "createdAt": "2026-10-10T12:00:00.000Z",
        }))
    );
    // Only a create takes one, and only a ruleset code.
    assert!(write_room_request(&dir, "KFQB", date_now(), Some("KFQBTR"), None).await.is_err());
    assert!(write_room_request(&dir, CREATE_ROOM, date_now(), Some("kfqbtr"), None).await.is_err());
    assert!(write_room_request(&dir, CREATE_ROOM, date_now(), Some("KFQB"), None).await.is_err());
    assert!(write_room_request(&dir, CREATE_ROOM, date_now(), Some("AEIOUY"), None).await.is_err());
    assert!(is_ruleset_code("BCDFGH"));
    assert!(!is_ruleset_code("BCDFG"));
}

#[tokio::test]
async fn writes_a_private_create_request() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    let at = at("2026-10-24T12:00:00Z");
    let mut req = write_room_request(&dir, CREATE_ROOM, at, Some("KFQBTR"), Some(RoomVisibility::Private)).await.unwrap();
    assert_eq!(
        read_request(&dir),
        Some(json!({
            "version": 1,
            "id": req.id,
            "kind": "create",
            "ruleset": "KFQBTR",
            "public": false,
            "createdAt": "2026-10-24T12:00:00.000Z",
        }))
    );
    req = write_room_request(&dir, CREATE_ROOM, at, None, Some(RoomVisibility::Private)).await.unwrap();
    assert_eq!(
        read_request(&dir),
        Some(json!({
            "version": 1,
            "id": req.id,
            "kind": "create",
            "public": false,
            "createdAt": "2026-10-24T12:00:00.000Z",
        }))
    );
    // A public create says nothing (the game's default); only a create can be private.
    write_room_request(&dir, CREATE_ROOM, at, Some("KFQBTR"), Some(RoomVisibility::Public)).await.unwrap();
    assert!(read_request(&dir).unwrap().get("public").is_none());
    assert!(write_room_request(&dir, "KFQB", at, None, Some(RoomVisibility::Private)).await.is_err());
    // Friends only and invite only say so beside `public: false`, which is all an older game reads.
    for (visibility, key, other) in [(RoomVisibility::Friends, "friends", "invite"), (RoomVisibility::Invite, "invite", "friends")] {
        write_room_request(&dir, CREATE_ROOM, at, None, Some(visibility)).await.unwrap();
        let req = read_request(&dir).unwrap();
        assert_eq!((&req["public"], &req[key], req.get(other)), (&json!(false), &json!(true), None), "{key}");
        assert!(write_room_request(&dir, "KFQB", at, None, Some(visibility)).await.is_err());
    }
}

#[tokio::test]
async fn writes_a_queue_request_for_play_unranked_and_play_ranked() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    for queue in [QUEUE_UNRANKED, QUEUE_RANKED] {
        let req = write_room_request(&dir, queue, at("2026-10-12T12:00:00Z"), None, None).await.unwrap();
        assert_eq!(
            read_request(&dir),
            Some(json!({
                "version": 1,
                "id": req.id,
                "kind": "queue",
                "queue": queue,
                "createdAt": "2026-10-12T12:00:00.000Z",
            }))
        );
    }
    assert!(write_room_request(&dir, QUEUE_RANKED, date_now(), Some("KFQBTR"), None).await.is_err());
    assert!(write_room_request(&dir, "Ranked", date_now(), None, None).await.is_err());
}

#[tokio::test]
async fn marks_the_queue_request_of_a_launcher_search_that_found_the_opponent_as_paired() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    for (code, queue) in [(QUEUE_UNRANKED_PAIRED, QUEUE_UNRANKED), (QUEUE_RANKED_PAIRED, QUEUE_RANKED)] {
        let req = write_room_request(&dir, code, at("2026-12-08T12:00:00Z"), None, None).await.unwrap();
        assert_eq!(
            read_request(&dir),
            Some(json!({
                "version": 1,
                "id": req.id,
                "kind": "queue",
                "queue": queue,
                "paired": true,
                "createdAt": "2026-12-08T12:00:00.000Z",
            }))
        );
    }
}

#[tokio::test]
async fn hands_a_create_with_its_ruleset_to_a_running_game() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    write_status(&dir, json!({}));
    let opts = HandOffOptions { watch_after_accept_ms: Some(50), ruleset: Some("MNPQRS".into()), ..fast() };
    let game = async {
        let req = wait_for_request(&dir).await;
        assert_eq!(req["kind"], "create");
        assert_eq!(req["ruleset"], "MNPQRS");
        write_status(&dir, json!({ "lastRequest": { "id": req["id"], "result": "accepted" } }));
    };
    let (res, ()) = tokio::join!(hand_off_room(&dir, CREATE_ROOM, opts), game);
    assert_eq!(res.unwrap(), RoomHandOffResult::Accepted);
}

#[tokio::test]
async fn hands_a_private_create_to_a_running_game() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    write_status(&dir, json!({}));
    let opts = HandOffOptions { watch_after_accept_ms: Some(50), visibility: Some(RoomVisibility::Private), ..fast() };
    let game = async {
        let req = wait_for_request(&dir).await;
        assert_eq!(req["kind"], "create");
        assert_eq!(req["public"], false);
        write_status(&dir, json!({ "lastRequest": { "id": req["id"], "result": "accepted" } }));
    };
    let (res, ()) = tokio::join!(hand_off_room(&dir, CREATE_ROOM, opts), game);
    assert_eq!(res.unwrap(), RoomHandOffResult::Accepted);
}

#[tokio::test]
async fn a_create_answered_accepted_and_then_failed_reports_the_failure() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    write_status(&dir, json!({}));
    let opts = HandOffOptions { watch_after_accept_ms: Some(400), ..fast() };
    let game = async {
        let req = wait_for_request(&dir).await;
        write_status(&dir, json!({ "lastRequest": { "id": req["id"], "result": "accepted" } }));
        tokio::time::sleep(Duration::from_millis(100)).await;
        write_status(
            &dir,
            json!({ "lastRequest": { "id": req["id"], "result": "failed", "message": "Too many rooms. Wait a moment." } }),
        );
    };
    let (res, ()) = tokio::join!(hand_off_room(&dir, CREATE_ROOM, opts), game);
    assert_eq!(res.unwrap(), refused("Too many rooms. Wait a moment."));
    assert_eq!(
        serde_json::to_value(refused("Too many rooms. Wait a moment.")).unwrap(),
        json!({ "outcome": "refused", "message": "Too many rooms. Wait a moment." })
    );
}

#[tokio::test]
async fn writes_and_clears_the_request() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    let req = write_room_request(&dir, "KFQB", at("2026-10-09T12:00:00Z"), None, None).await.unwrap();
    assert_eq!(
        read_request(&dir),
        Some(json!({ "version": 1, "id": req.id, "code": "KFQB", "createdAt": "2026-10-09T12:00:00.000Z" }))
    );
    assert!(!clear_room_request(&dir, Some("someone-else")).await);
    assert!(read_request(&dir).is_some());
    assert!(clear_room_request(&dir, Some(&req.id)).await);
    assert!(read_request(&dir).is_none());
    assert!(write_room_request(&dir, "nope", date_now(), None, None).await.is_err());
}

#[tokio::test]
async fn reads_the_status_missing_stale_or_fresh() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    assert_eq!(read_game_status(&dir, date_now()).await.kind(), "missing");
    write(&status_path(&dir), "{not json");
    assert_eq!(read_game_status(&dir, date_now()).await.kind(), "missing");
    write_status(&dir, json!({ "state": "busy" }));
    assert_eq!(read_game_status(&dir, date_now()).await.kind(), "fresh");
    assert_eq!(read_game_status(&dir, date_now() + STATUS_FRESH_MS + 1000).await.kind(), "stale");
}

#[test]
fn says_whether_the_game_still_searches_for_an_opponent() {
    let searching = |s: Value| GameStatus(s.as_object().unwrap().clone()).searching();
    let search = json!({ "mode": "ranked", "games": ["Project+"], "startedAt": "2026-12-30T16:31:08.000Z" });
    assert!(searching(json!({ "state": "busy", "screen": "searching", "search": search })));
    // Connected: the same screen in the game, no search.
    assert!(!searching(json!({ "state": "busy", "screen": "searching" })));
}

#[test]
fn says_whether_the_games_window_is_in_front_when_the_game_does() {
    let focused = |s: Value| GameStatus(s.as_object().unwrap().clone()).focused();
    assert_eq!(focused(json!({ "state": "idle", "focused": true })), Some(true));
    assert_eq!(focused(json!({ "state": "busy", "focused": false })), Some(false));
    assert_eq!(focused(json!({ "state": "idle" })), None);
}

#[tokio::test]
async fn refuses_at_once_when_the_game_is_busy_without_writing_anything() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    write_status(&dir, json!({ "state": "busy", "screen": "match" }));
    assert_eq!(hand_off_room(&dir, "KFQB", fast()).await.unwrap(), RoomHandOffResult::Busy);
    assert!(read_request(&dir).is_none());
    assert_eq!(serde_json::to_value(RoomHandOffResult::Busy).unwrap(), json!({ "outcome": "busy" }));
}

#[tokio::test]
async fn asks_a_busy_game_on_another_screen_which_says_what_to_do_bug_report_224() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    write_status(&dir, json!({ "state": "busy", "screen": "other" }));
    let game = async {
        let req = wait_for_request(&dir).await;
        write_status(
            &dir,
            json!({
                "state": "busy",
                "screen": "other",
                "lastRequest": { "id": req["id"], "result": "refused", "message": "Go back to the menus first." },
            }),
        );
    };
    let (res, ()) = tokio::join!(hand_off_room(&dir, "KFQB", fast()), game);
    assert_eq!(res.unwrap(), refused("Go back to the menus first."));
}

#[tokio::test]
async fn returns_the_games_answer_to_the_request() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    write_status(&dir, json!({ "state": "idle", "screen": "menus" }));
    // A stand-in game: answers the request the moment it appears.
    let game = |result: &'static str, state: &'static str| {
        let dir = dir.clone();
        async move {
            for _ in 0..50 {
                if let Some(req) = read_request(&dir) {
                    clear_room_request(&dir, None).await;
                    write_status(
                        &dir,
                        json!({
                            "state": state,
                            "lastRequest": { "id": req["id"], "result": result, "message": "Can't go there now." },
                        }),
                    );
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    };
    let (res, ()) = tokio::join!(hand_off_room(&dir, "KFQB", fast()), game("accepted", "idle"));
    assert_eq!(res.unwrap(), RoomHandOffResult::Accepted);
    let (res, ()) = tokio::join!(hand_off_room(&dir, "KFQB", fast()), game("refused", "busy"));
    assert_eq!(res.unwrap(), RoomHandOffResult::Busy);
    // The game is idle again (its last answer said busy, which alone would refuse at once).
    write_status(&dir, json!({ "state": "idle" }));
    let (res, ()) = tokio::join!(hand_off_room(&dir, "KFQB", fast()), game("refused", "idle"));
    assert_eq!(res.unwrap(), refused("Can't go there now."));
    assert_eq!(serde_json::to_value(RoomHandOffResult::Accepted).unwrap(), json!({ "outcome": "accepted" }));
}

#[tokio::test]
async fn takes_the_request_back_when_no_game_answers_an_older_dolphin() {
    let tmp = TempDir::new("room-handoff-");
    let dir = tmp.str();
    assert_eq!(hand_off_room(&dir, "KFQB", fast()).await.unwrap(), RoomHandOffResult::NoResponse);
    assert!(read_request(&dir).is_none());
    // A stale busy status (a game that crashed) does not block: it is treated as unknown.
    write_status(&dir, json!({ "state": "busy", "updatedAt": to_iso_string(date_now() - 60_000) }));
    assert_eq!(hand_off_room(&dir, "KFQB", fast()).await.unwrap(), RoomHandOffResult::NoResponse);
    assert_eq!(serde_json::to_value(RoomHandOffResult::NoResponse).unwrap(), json!({ "outcome": "no-response" }));
}
