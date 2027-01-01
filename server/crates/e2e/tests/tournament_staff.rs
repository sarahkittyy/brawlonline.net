//! End-to-end: what a tournament's staff do and see (`docs/design/tournaments.md` section 16,
//! `accounts/src/tournaments/staff_acts.rs`): two of them acting on one set, one who plays in the
//! set they rule on, check-in closed again, a start with too few checked in, and when a tournament
//! can be cancelled and deleted.

use e2e::{Stack, StackOptions, UserJson};
use serde_json::{json, Value};

async fn call(s: &Stack, method: &str, path: &str, session: &str, body: Value) -> (u16, Value) {
    match method {
        "GET" => s.get(path, Some(session)).await,
        "POST" => s.post(path, Some(session), body).await,
        "DELETE" => s.delete(path, Some(session)).await,
        "PUT" => s.put(path, Some(session), body).await,
        _ => panic!("{method}"),
    }
}

/// A request that must succeed.
async fn ok(s: &Stack, method: &str, path: &str, session: &str, body: Value) -> Value {
    let (status, answer) = call(s, method, path, session, body).await;
    assert!((200..300).contains(&status), "{method} {path}: {status} {answer}");
    answer
}

/// A request that must be refused, with this error code and sentence.
async fn refused(s: &Stack, method: &str, path: &str, session: &str, body: Value, code: &str, says: &str) {
    let (_, answer) = call(s, method, path, session, body).await;
    let error = (answer["error"]["code"].as_str(), answer["error"]["message"].as_str());
    assert_eq!(error, (Some(code), Some(says)), "{method} {path}: {answer}");
}

/// An open tournament of `toa`'s with one singles event, `mod` on its staff, these players entered.
async fn open_event(s: &Stack, toa: &str, staff: &UserJson, players: &[(String, UserJson)]) -> String {
    let settings = json!({"format": {"type": "single-elimination", "thirdPlace": false}, "bestOf": 3,
        "finalsFrom": 0, "cap": 8});
    let made = ok(s, "POST", "/v1/tournaments", toa, json!({"name": "Cup", "events": [{"settings": settings}]})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let path = format!("/v1/tournaments/{code}");
    ok(s, "PUT", &format!("{path}/staff/{}", staff.uid), toa, json!({"role": "mod"})).await;
    ok(s, "POST", &format!("{path}/state"), toa, json!({"to": "open"})).await;
    for (session, who) in players {
        ok(s, "POST", &format!("{path}/events/1/players/{}", who.uid), session, json!({"do": "enter"})).await;
    }
    code
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_tos_and_one_set() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, toa_json) = s.create_player("toa@x.test", "toa", "toa").await;
    let (moda, moda_json) = s.create_player("moda@x.test", "moda", "moda").await;
    let mut players = Vec::new();
    for name in ["amy", "bo", "cy"] {
        players.push(s.create_player(&format!("{name}@x.test"), name, name).await);
    }
    // The mod plays, too.
    players.push((moda.clone(), moda_json.clone()));
    let code = open_event(&s, &toa, &moda_json, &players).await;
    let ev = format!("/v1/tournaments/{code}/events/1");
    let order: Vec<&str> = [3, 0, 1, 2].iter().map(|i: &usize| players[*i].1.uid.as_str()).collect();
    ok(&s, "PUT", &format!("{ev}/seeds"), &toa, json!({"order": order})).await;
    ok(&s, "POST", &format!("{ev}/state"), &toa, json!({"to": "running"})).await;

    let view = |who: String| {
        let (s, path) = (&s, format!("/v1/tournaments/{code}"));
        async move { ok(s, "GET", &path, &who, json!({})).await["events"][0]["bracket"]["sets"].clone() }
    };
    // Its staff get the mark of each set; a player does not.
    let before = view(toa.clone()).await;
    assert!(before[1]["seen"].is_string() && before[1]["act"].is_null());
    let amys = view(players[0].0.clone()).await;
    assert!(amys[1]["seen"].is_null());

    // Both have set 1 (amy, bo) open; the mod's act is first, and the owner's is refused by name.
    let at = |set: usize, sets: &Value| format!("{ev}/sets/{set}?seen={}", sets[set]["seen"].as_str().unwrap());
    let forfeit = |loser: u8| json!({"do": "forfeit", "loser": loser});
    ok(&s, "POST", &at(1, &before), &moda, forfeit(0)).await;
    refused(&s, "POST", &at(1, &before), &toa, forfeit(1), "changed", "moda just changed this set.").await;
    let after = view(toa.clone()).await;
    assert_eq!(after[1]["result"]["winner"], 1, "the first one's stands");
    let act = &after[1]["act"];
    assert_eq!(
        (act["name"].as_str(), act["what"].as_str(), act["own"].as_bool()),
        (Some("moda"), Some("forfeit"), Some(false))
    );
    // With the set as it is now, the owner's act is made; one without a mark always is.
    ok(&s, "POST", &at(1, &after), &toa, json!({"do": "reset"})).await;
    ok(&s, "POST", &format!("{ev}/sets/1"), &toa, json!({"do": "hold"})).await;

    // The mod rules on the set they play: made, and marked for the others to see.
    let sets = view(moda.clone()).await;
    ok(&s, "POST", &at(0, &sets), &moda, forfeit(1)).await;
    let act = view(toa.clone()).await[0]["act"].clone();
    assert_eq!((act["uid"].as_str(), act["own"].as_bool()), (Some(moda_json.uid.as_str()), Some(true)));
    assert!(view(players[1].0.clone()).await[0]["act"].is_null(), "not the players' to see");
    // What a set refuses is a sentence.
    refused(&s, "POST", &format!("{ev}/sets/0"), &toa, forfeit(1), "bracket", "That set isn't being played.").await;

    // A running tournament with players is not deleted from under them: cancelled first.
    let path = format!("/v1/tournaments/{code}");
    refused(&s, "DELETE", &path, &toa, json!({}), "state", "Cancel the tournament first.").await;
    ok(&s, "POST", &format!("{path}/state"), &toa, json!({"to": "cancelled"})).await;
    ok(&s, "DELETE", &path, &toa, json!({})).await;
    let _ = toa_json;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn check_in_closes_again() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let (_, moda_json) = s.create_player("moda@x.test", "moda", "moda").await;
    let mut players = Vec::new();
    for name in ["amy", "bo"] {
        players.push(s.create_player(&format!("{name}@x.test"), name, name).await);
    }
    let code = open_event(&s, &toa, &moda_json, &players).await;
    let ev = format!("/v1/tournaments/{code}/events/1");
    let state = format!("{ev}/state");
    let check_in = |i: usize| (format!("{ev}/players/{}", players[i].1.uid), players[i].0.clone());

    ok(&s, "POST", &state, &toa, json!({"to": "check-in"})).await;
    let (path, session) = check_in(0);
    ok(&s, "POST", &path, &session, json!({"do": "check-in"})).await;
    // Two entered and one is here: it is said that way, and nobody was taken out by trying.
    let needs = "An event needs two checked-in entries to start.";
    refused(&s, "POST", &state, &toa, json!({"to": "running"}), "state", needs).await;

    // Closed: entries are open again, and amy stays checked in.
    let closed = ok(&s, "POST", &state, &toa, json!({"to": "registration"})).await;
    let event = &closed["events"][0];
    assert_eq!((event["state"].as_str(), event["entries"].as_array().unwrap().len()), (Some("registration"), 2));
    let here = |view: &Value| -> Vec<bool> {
        let entries = view["events"][0]["entries"].as_array().unwrap().clone();
        entries.iter().map(|e| e["members"][0]["checkedIn"].as_bool().unwrap()).collect()
    };
    assert_eq!(here(&closed).iter().filter(|h| **h).count(), 1);
    let again = ok(&s, "POST", &state, &toa, json!({"to": "check-in"})).await;
    assert_eq!(here(&again).iter().filter(|h| **h).count(), 1);
    let (path, session) = check_in(1);
    ok(&s, "POST", &path, &session, json!({"do": "check-in"})).await;
    ok(&s, "POST", &state, &toa, json!({"to": "running"})).await;

    // It is over with its one set; then it is not cancelled, and is deleted as it is.
    ok(&s, "POST", &format!("{ev}/sets/0"), &toa, json!({"do": "report", "winner": 0, "score": [2, 0]})).await;
    let path = format!("/v1/tournaments/{code}");
    let over = ok(&s, "GET", &path, &toa, json!({})).await;
    assert_eq!(over["phase"], "complete");
    let (_, answer) = call(&s, "POST", &format!("{path}/state"), &toa, json!({"to": "cancelled"})).await;
    assert_eq!(answer["error"]["message"], "The tournament is over.", "{answer}");
    ok(&s, "DELETE", &path, &toa, json!({})).await;
}
