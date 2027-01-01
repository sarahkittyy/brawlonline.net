//! Live: a whole linked bracket against the real start.gg and parry.gg test tournaments
//! (`docs/design/tournaments.md` §12.2 layer 2), from this repository's server. Ignored unless
//! asked for:
//!
//! ```text
//! STARTGG_TOKEN_FILE=<file> PARRY_KEY_FILE=<file> TEST_DATABASE_URL=<postgres> \
//!     cargo test -p e2e --test linked_live -- --ignored --nocapture --test-threads 1
//! ```
//!
//! Writes go to `tournament/test-9197` on start.gg and the hidden `test-01a1f586` on parry.gg
//! only (`PLATFORM_WRITES_ONLY`; the server refuses any other). Before: start.gg's bracket with
//! no results (`python -I tools/startgg/testbed.py reset --go`), parry.gg's not started. Each
//! test hand-matches every entrant there to an account here, plays the first set in its room
//! (three games, with stages and characters), reports every other set as staff, and reads the
//! platform's bracket back to check it is the bracket here, set by set. The brackets are left
//! complete there, to be looked at; reset them after.

use std::time::{Duration, Instant};

use common::rooms::RoomRequest;
use e2e::{Stack, StackOptions, UserJson};
use serde_json::{json, Value};

const WAIT: Duration = Duration::from_secs(10);
/// The room's games' stages: P+'s ids and start.gg's.
const STAGES: [(u16, i64); 5] = [(0x21, 447), (0x01, 418), (0x02, 426), (0x2a, 453), (0x1f, 428)];

async fn ok(s: &Stack, method: &str, path: &str, session: Option<&str>, body: Value) -> Value {
    let (status, answer) = match method {
        "GET" => s.get(path, session).await,
        "POST" => s.post(path, session, body).await,
        "PUT" => s.put(path, session, body).await,
        _ => panic!("{method}"),
    };
    assert!(status == 200 || status == 201, "{method} {path}: {status} {answer}");
    answer
}

fn event(view: &Value) -> &Value {
    &view["events"][0]
}

fn sets(view: &Value) -> &Vec<Value> {
    event(view)["bracket"]["sets"].as_array().unwrap()
}

fn called(view: &Value) -> Vec<u64> {
    sets(view).iter().filter(|set| !set["live"].is_null()).map(|set| set["id"].as_u64().unwrap()).collect()
}

async fn view_until(s: &Stack, path: &str, session: &str, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let view = ok(s, "GET", path, Some(session), json!(null)).await;
        if pred(&view) {
            return view;
        }
        assert!(Instant::now() < deadline, "never: {what}: {}", event(&view)["platform"]);
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

/// Everything written there (none queued, none refused).
async fn written(s: &Stack, path: &str, session: &str) -> Value {
    view_until(s, path, session, "every write done", |view| {
        let link = &event(view)["platform"];
        assert_eq!(link["failed"], 0, "{link}");
        link["queued"] == 0
    })
    .await
}

fn better_here(view: &Value, id: u64) -> usize {
    let seed_of = |entry: &Value| {
        event(view)["entries"].as_array().unwrap().iter().find(|e| e["id"] == *entry).and_then(|e| e["seed"].as_u64())
    };
    let set = &sets(view)[id as usize];
    (0..2).min_by_key(|&slot| seed_of(&set["entries"][slot]).unwrap_or(u64::MAX)).unwrap()
}

fn online(s: &Stack, user: &UserJson) -> mmclient::room::OnlineClient {
    mmclient::room::OnlineClient::connect(s.mm_addr, &e2e::creds(user), "0.1.0").expect("connect").0
}

async fn tickets(s: &Stack, players: [&UserJson; 2], room: &str) {
    let sent: Vec<_> = players
        .into_iter()
        .map(|user| {
            let (server, creds, room) = (s.mm_addr, e2e::creds(user), room.to_string());
            tokio::task::spawn_blocking(move || mmclient::room::room_ticket(server, creds, &room))
        })
        .collect();
    for ticket in sent {
        assert_eq!(ticket.await.unwrap().unwrap().status, mmclient::Status::Matched);
    }
}

/// Plays a set in its room: `sides` its players by slot, `characters` theirs, `games` each game's
/// winning slot and stage.
async fn play_in_room(
    s: &Stack,
    path: &str,
    id: u64,
    sides: [&(String, UserJson); 2],
    characters: [u8; 2],
    games: &[(u8, u16)],
) {
    let room = |view: &Value| event(view)["you"]["set"]["room"].as_str().map(str::to_string);
    let code = room(&view_until(s, path, &sides[0].0, "the set's room", |view| room(view).is_some()).await).unwrap();
    let mut clients = [online(s, &sides[0].1), online(s, &sides[1].1)];
    for client in &mut clients {
        client.send(&RoomRequest::Join { code: code.clone() });
        client.wait_for(WAIT, |m| m["type"] == "room-state").expect("in the room");
    }
    for (n, &(winner, stage)) in games.iter().enumerate() {
        for (client, &character) in clients.iter_mut().zip(&characters) {
            let ready = RoomRequest::Ready {
                ready: true,
                character: Some(character),
                costume: Some(0),
                skin: None,
                stocks: None,
                hp: None,
            };
            client.send(&ready);
        }
        for client in &mut clients {
            client.wait_for(WAIT, |m| m["type"] == "room-start").expect("room-start");
        }
        tickets(s, [&sides[0].1, &sides[1].1], &code).await;
        for client in &mut clients {
            client.send(&RoomRequest::Result { game: n as u32 + 1, winner_side: winner, stage });
        }
        if n + 1 < games.len() {
            for client in &mut clients {
                client.send(&RoomRequest::Back { pickers: None, wins: None });
            }
            let score = n as u64 + 1;
            view_until(s, path, &sides[0].0, "the game counted", |view| {
                sets(view).iter().any(|set| {
                    set["live"]["score"]
                        .as_array()
                        .is_some_and(|sc| sc.iter().map(|v| v.as_u64().unwrap()).sum::<u64>() == score)
                })
            })
            .await;
        }
    }
    // The set is over before its players go.
    view_until(s, path, &sides[0].0, "the set over", |view| !sets(view)[id as usize]["result"].is_null()).await;
    for client in clients {
        client.close();
    }
}

/// Plays the bracket here: its first set in the room, the rest reported by staff, the better seed
/// winning (one set 2-1, the rest 2-0). Returns the final view.
async fn play_out(s: &Stack, t: &str, toa: &str, players: &[(String, UserJson)]) -> Value {
    let e = format!("{t}/events/1");
    let view = written(s, t, toa).await;
    let first = called(&view)[0];
    let seed_of = |entry: &Value| {
        event(&view)["entries"].as_array().unwrap().iter().find(|e| e["id"] == *entry).and_then(|e| e["seed"].as_u64())
    };
    let set = &sets(&view)[first as usize];
    let seats: Vec<u64> = (0..2).map(|slot| seed_of(&set["entries"][slot]).unwrap()).collect();
    let uid_of = |seed: u64| {
        event(&view)["entries"].as_array().unwrap().iter().find(|e| e["seed"] == seed).unwrap()["members"][0]["uid"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let player = |seed: u64| players.iter().find(|(_, json)| json.uid == uid_of(seed)).unwrap();
    // Fox and Marth; slot 0 wins all but game 2, on Smashville, Battlefield, Final Destination,
    // Yoshi's Story, Fountain of Dreams, as far as the set goes.
    let best_of = set["bestOf"].as_u64().unwrap() as usize;
    let games: Vec<(u8, u16)> = (0..best_of / 2 + 2).map(|n| (u8::from(n == 1), STAGES[n].0)).collect();
    play_in_room(s, t, first, [player(seats[0]), player(seats[1])], [0x07, 0x13], &games).await;
    view_until(s, t, toa, "the room's set over", |view| !sets(view)[first as usize]["result"].is_null()).await;
    for round in 0.. {
        assert!(round < 40, "the bracket never ended");
        let view = written(s, t, toa).await;
        if event(&view)["state"] == "complete" {
            return view;
        }
        let Some(&id) = called(&view).first() else {
            // Waiting on the platform: read it now.
            sqlx::query("UPDATE tournaments SET platform_read = NULL").execute(&s.pool).await.unwrap();
            ok(s, "POST", &format!("{t}/platform/check"), Some(toa), json!({})).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        };
        let w = better_here(&view, id);
        let score = if w == 0 { [2, 0] } else { [0, 2] };
        ok(s, "POST", &format!("{e}/sets/{id}"), Some(toa), json!({"do": "report", "winner": w, "score": score})).await;
    }
    unreachable!()
}

/// Hand-matches every person signed up there to an account of `players`, in the platform's order.
async fn match_everyone(s: &Stack, t: &str, toa: &str, players: &[(String, UserJson)], ids: &[String]) {
    assert!(ids.len() <= players.len(), "{} signed up: {ids:?}", ids.len());
    for (id, (_, json)) in ids.iter().zip(players) {
        ok(s, "PUT", &format!("{t}/platform/match"), Some(toa), json!({"id": id, "player": json.connect_code})).await;
    }
}

fn engine() -> mm::engine::EngineConfig {
    mm::engine::EngineConfig { rulesets: mm::ruleset::Rulesets::load(None).unwrap(), ..Default::default() }
}

/// start.gg's sets of the test bracket, read with the token (reading only).
async fn startgg_sets(group: &str) -> Vec<Value> {
    let token = std::fs::read_to_string(std::env::var("STARTGG_TOKEN_FILE").unwrap()).unwrap();
    let query = "query G($id: ID!) { phaseGroup(id: $id) { sets(page: 1, perPage: 60, sortType: ROUND) {
        nodes { id state winnerId displayScore slots { entrant { id } }
                games { orderNum winnerId stage { id } selections { entrant { id } selectionValue } } } } } }";
    let answer: Value = reqwest::Client::new()
        .post("https://api.start.gg/gql/alpha")
        .bearer_auth(token.trim())
        .json(&json!({"query": query, "variables": {"id": group}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    answer["data"]["phaseGroup"]["sets"]["nodes"].as_array().cloned().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "writes to the real start.gg test tournament"]
async fn live_startgg_test_9197() {
    let s = Stack::start(StackOptions { engine: engine(), real_platforms: true, ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let mut players = Vec::new();
    for n in 0..9 {
        players.push(s.create_player(&format!("p{n}@x.test"), &format!("player{n}"), "pl").await);
    }
    let made = ok(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "test-9197 live"})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let t = format!("/v1/tournaments/{code}");
    ok(&s, "POST", &format!("{t}/state"), Some(&toa), json!({"to": "open"})).await;
    let view = ok(
        &s,
        "PUT",
        &format!("{t}/platform"),
        Some(&toa),
        json!({"platform": "startgg", "address": "https://www.start.gg/tournament/test-9197"}),
    )
    .await;
    assert_eq!(view["platform"]["alerts"], json!([]), "{}", view["platform"]);
    let view = ok(&s, "PUT", &format!("{t}/events/1/platform"), Some(&toa), json!({"event": "project-singles"})).await;
    let link = &event(&view)["platform"];
    assert_eq!(
        (link["event"].as_str(), link["started"].as_bool()),
        (Some("tournament/test-9197/event/project-singles"), Some(true)),
        "{link}"
    );
    let ids: Vec<String> =
        view["platform"]["people"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_string()).collect();
    match_everyone(&s, &t, &toa, &players, &ids).await;
    let view = ok(&s, "GET", &t, Some(&toa), json!(null)).await;
    assert!(
        sets(&view).iter().all(|set| set["result"].is_null()),
        "reset start.gg's bracket first (testbed.py reset --go)"
    );
    let entries = event(&view)["entries"].as_array().unwrap();
    assert!(entries.iter().all(|e| e["members"].as_array().unwrap().len() == 1), "everyone matched");
    eprintln!("start.gg: {} entrants, {} sets here, {} called", entries.len(), sets(&view).len(), called(&view).len());

    let view = play_out(&s, &t, &toa, &players).await;
    // start.gg's bracket is this one: every set's winner, and the room's games with their stages
    // and characters.
    let group = {
        let row: (sqlx::types::Json<Value>,) = sqlx::query_as("SELECT platform FROM tournament_events WHERE code = $1")
            .bind(&code)
            .fetch_one(&s.pool)
            .await
            .unwrap();
        row.0 .0["bracket"].as_str().unwrap().to_string()
    };
    let theirs = startgg_sets(&group).await;
    let entrant_of = |entry: &Value| {
        event(&view)["entries"].as_array().unwrap().iter().find(|e| e["id"] == *entry).unwrap()["platformId"].clone()
    };
    let mut games_seen = 0;
    for set in sets(&view) {
        let Some(result) = set["result"].as_object() else { continue };
        let there = theirs
            .iter()
            .find(|n| n["id"].to_string().trim_matches('"') == set["platformId"].as_str().unwrap())
            .expect("the set there");
        let winner = entrant_of(&set["entries"][result["winner"].as_u64().unwrap() as usize]);
        assert_eq!(
            (there["state"].as_i64(), there["winnerId"].to_string()),
            (Some(3), winner.as_str().unwrap().to_string()),
            "{there}"
        );
        if let Some(games) = there["games"].as_array().filter(|g| g.iter().any(|g| !g["stage"].is_null())) {
            let stages: Vec<i64> = games.iter().filter_map(|g| g["stage"]["id"].as_i64()).collect();
            let expected: Vec<i64> = STAGES[..stages.len()].iter().map(|(_, id)| *id).collect();
            assert!(stages.len() >= 3 && stages == expected, "{stages:?}");
            let characters: Vec<i64> = games[0]["selections"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|s| s["selectionValue"].as_i64())
                .collect();
            assert_eq!(characters, [1600, 1614], "Fox and Marth");
            games_seen += 1;
        }
    }
    assert_eq!(games_seen, 1, "the room's set has its games there");
    eprintln!("start.gg: {} sets there, all as here", theirs.len());
    s.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "writes to the real parry.gg test tournament"]
async fn live_parry_test_tournament() {
    let s = Stack::start(StackOptions { engine: engine(), real_platforms: true, ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let mut players = Vec::new();
    for n in 0..9 {
        players.push(s.create_player(&format!("p{n}@x.test"), &format!("player{n}"), "pl").await);
    }
    let made = ok(&s, "POST", "/v1/tournaments", Some(&toa), json!({"name": "parry test live"})).await;
    let code = made["code"].as_str().unwrap().to_string();
    let t = format!("/v1/tournaments/{code}");
    ok(&s, "POST", &format!("{t}/state"), Some(&toa), json!({"to": "open"})).await;
    ok(
        &s,
        "PUT",
        &format!("{t}/platform"),
        Some(&toa),
        json!({"platform": "parry", "address": "https://parry.gg/test-01a1f586"}),
    )
    .await;
    let view = ok(&s, "PUT", &format!("{t}/events/1/platform"), Some(&toa), json!({"event": "p-singles"})).await;
    assert_eq!(event(&view)["platform"]["event"], "test-01a1f586/p-singles", "{}", event(&view)["platform"]);
    // The people of the event's entrants (parry.gg's users), each matched to an account here.
    let row: (sqlx::types::Json<Value>,) = sqlx::query_as("SELECT platform FROM tournament_events WHERE code = $1")
        .bind(&code)
        .fetch_one(&s.pool)
        .await
        .unwrap();
    let ids: Vec<String> = row.0 .0["entrants"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|e| e["people"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()))
        .collect();
    match_everyone(&s, &t, &toa, &players, &ids).await;
    // Started from here.
    let view = ok(&s, "POST", &format!("{t}/events/1/state"), Some(&toa), json!({"to": "running"})).await;
    assert_eq!(event(&view)["state"], "running", "{}", event(&view)["platform"]);
    let entries = event(&view)["entries"].as_array().unwrap();
    assert!(entries.iter().all(|e| e["members"].as_array().unwrap().len() == 1), "everyone matched");
    eprintln!("parry.gg: {} entrants, {} sets here, {} called", entries.len(), sets(&view).len(), called(&view).len());
    let view = play_out(&s, &t, &toa, &players).await;
    // parry.gg's bracket is this one.
    let bracket_id = {
        let row: (sqlx::types::Json<Value>,) = sqlx::query_as("SELECT platform FROM tournament_events WHERE code = $1")
            .bind(&code)
            .fetch_one(&s.pool)
            .await
            .unwrap();
        row.0 .0["bracket"].as_str().unwrap().to_string()
    };
    let key = std::fs::read_to_string(std::env::var("PARRY_KEY_FILE").unwrap()).unwrap();
    let client = accounts::tournaments::parry::Client::new("https://grpcweb.parry.gg", Some(key.trim()));
    let bracket = client.bracket(&bracket_id).await.unwrap();
    let mut checked = 0;
    for set in sets(&view) {
        let Some(result) = set["result"].as_object() else { continue };
        let there =
            bracket.matches.iter().find(|m| m.id == set["platformId"].as_str().unwrap()).expect("the match there");
        assert_eq!(there.state, accounts::tournaments::parry::MatchState::Completed, "{}", there.id);
        let winner_slot = result["winner"].as_u64().unwrap() as usize;
        let placed_first = there.slots.iter().find(|slot| slot.placement == 0).map(|slot| slot.slot);
        assert_eq!(placed_first, Some(winner_slot), "{}", there.id);
        checked += 1;
    }
    let room_set = bracket.matches.iter().find(|m| m.match_games.len() >= 3).expect("the room set with its games");
    let characters: Vec<&str> = room_set.match_games[0]
        .slots
        .iter()
        .flat_map(|slot| slot.participants.iter().flat_map(|p| p.characters.iter().map(|c| c.slug.as_str())))
        .collect();
    eprintln!("parry.gg: {checked} matches as here; the room's games' characters: {characters:?}");
    s.shutdown().await;
}
