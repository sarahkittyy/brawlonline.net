//! End-to-end: which game a tournament's events play (`docs/design/tournaments.md` §22), and a player who wants out
//! after the start. The list says each event's game; an event made on a mod's retired release is played on its current
//! one, in a room of that game; Spectate names the tournament. Postgres + accounts + mm.

use std::time::{Duration, Instant};

use common::rooms::RoomRequest;
use common::spectate::encode_chunk;
use e2e::{creds, Stack, StackOptions, UserJson};
use mm::engine::EngineConfig;
use mm::live::{LiveConfig, SpectateMode};
use mm::ruleset::Rulesets;
use mmclient::room::OnlineClient;
use serde_json::{json, Value};

const COBALT: &str = "Cobalt:ebd84436bb4cfa166beb80d998d6f602";
const WAIT: Duration = Duration::from_secs(5);

/// A request, and its answer when it is `status`.
async fn call(s: &Stack, method: &str, path: &str, session: &str, body: Value, status: u16) -> Value {
    let (got, answer) = match method {
        "GET" => s.get(path, Some(session)).await,
        "POST" => s.post(path, Some(session), body).await,
        _ => panic!("{method}"),
    };
    assert!(got == status || (status == 200 && got == 201), "{method} {path}: {got} {answer}");
    answer
}

/// A published tournament's code, with these events, made by `toa`.
async fn open(s: &Stack, toa: &str, name: &str, events: Value) -> String {
    let made = call(s, "POST", "/v1/tournaments", toa, json!({"name": name, "events": events}), 200).await;
    let code = made["code"].as_str().unwrap().to_string();
    call(s, "POST", &format!("/v1/tournaments/{code}/state"), toa, json!({"to": "open"}), 200).await;
    code
}

/// A player's own action in event 1.
async fn act(s: &Stack, code: &str, who: &(String, UserJson), body: Value, status: u16) -> Value {
    call(s, "POST", &format!("/v1/tournaments/{code}/events/1/players/{}", who.1.uid), &who.0, body, status).await
}

/// The tournament as `session` sees it, read until `pred` holds.
async fn until(s: &Stack, code: &str, session: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let view = call(s, "GET", &format!("/v1/tournaments/{code}"), session, json!({}), 200).await;
        if pred(&view) {
            return view;
        }
        assert!(Instant::now() < deadline, "the tournament never got there: {}", view["events"][0]);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mods_event_is_played_in_that_mods_room() {
    let engine = EngineConfig {
        rulesets: Rulesets::load(None).unwrap(),
        live: LiveConfig { mode: SpectateMode::On, ..Default::default() },
        ..Default::default()
    };
    let s = Stack::start(StackOptions { engine, ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let amy = s.create_player("amy@x.test", "amy", "amy").await;
    let bo = s.create_player("bo@x.test", "bo", "bo").await;
    let settings = json!({
        "format": {"type": "single-elimination", "thirdPlace": false}, "bestOf": 3, "finalsFrom": 0,
        "pluginGame": "cobalt-1.34",
    });
    let build = json!({"hash": "ab".repeat(32), "name": "REX 0.5", "disc": "cd".repeat(20), "discLabel": "RSBE01 Rev 1"});
    let events = json!([
        {"name": "Cobalt singles", "settings": settings},
        {"name": "P+ singles", "settings": {}},
        {"name": "Side event", "settings": {"game": {"build": build, "codes": []}}},
    ]);
    let code = open(&s, &toa, "cobalt weekly", events).await;
    // The list says what each plays: the retired release is stored as the one after it.
    let list = call(&s, "GET", "/v1/tournaments", &toa, json!({}), 200).await;
    let item = list["mine"].as_array().unwrap().iter().find(|t| t["code"] == code.as_str()).unwrap();
    let games: Vec<(&Value, &Value)> =
        item["events"].as_array().unwrap().iter().map(|e| (&e["pluginGame"], &e["game"])).collect();
    assert_eq!(
        games,
        [(&json!("cobalt-1.35.2"), &Value::Null), (&json!(""), &Value::Null), (&json!(""), &json!("REX 0.5"))]
    );

    act(&s, &code, &amy, json!({"do": "enter"}), 200).await;
    act(&s, &code, &bo, json!({"do": "enter"}), 200).await;
    // An event from before Cobalt's release was retired, as it would be in the database now.
    sqlx::query(
        "UPDATE tournament_events SET settings = jsonb_set(settings, '{pluginGame}', '\"cobalt-1.34\"') WHERE code = $1 AND event = 1",
    )
    .bind(&code)
    .execute(&s.pool)
    .await
    .unwrap();
    call(&s, "POST", &format!("/v1/tournaments/{code}/events/1/state"), &toa, json!({"to": "running"}), 200).await;
    let room = |view: &Value| view["events"][0]["you"]["set"]["room"].as_str().map(str::to_string);
    let room = room(&until(&s, &code, &amy.0, |view| room(view).is_some()).await).unwrap();

    // Project+ is not let in; today's Cobalt is, and the set's game starts.
    let (mut pplus, _) = OnlineClient::connect(s.mm_addr, &creds(&amy.1), "0.1.0").unwrap();
    pplus.send(&RoomRequest::Join { code: room.clone() });
    let no = pplus.wait_for(WAIT, |m| m["type"] == "room-error").unwrap();
    assert_eq!(no["error"], mm::messages::ROOM_OTHER_GAME);
    pplus.close();
    let cobalt = |user: &UserJson| OnlineClient::connect_as_game(s.mm_addr, &creds(user), "0.1.0", COBALT).unwrap().0;
    let (mut a, mut b) = (cobalt(&amy.1), cobalt(&bo.1));
    for client in [&mut a, &mut b] {
        client.send(&RoomRequest::Join { code: room.clone() });
        let state = client.wait_for(WAIT, |m| m["type"] == "room-state" || m["type"] == "room-error").unwrap();
        assert_eq!(state["kind"], "tournament", "{state}");
    }
    let ready = RoomRequest::Ready { ready: true, character: Some(7), costume: Some(0), skin: None, stocks: None, hp: None };
    a.send(&ready);
    b.send(&ready);
    let start = a.wait_for(WAIT, |m| m["type"] == "room-start").expect("room-start");
    b.wait_for(WAIT, |m| m["type"] == "room-start").expect("room-start");
    let tickets: Vec<_> = [&amy.1, &bo.1]
        .into_iter()
        .map(|user| {
            let mut options = mmclient::room::room_ticket_options(s.mm_addr, creds(user), &room);
            options.game = COBALT.into();
            tokio::task::spawn_blocking(move || mmclient::search(&options))
        })
        .collect();
    for ticket in tickets {
        let result = ticket.await.unwrap().unwrap();
        assert_eq!(result.status, mmclient::Status::Matched, "{result:?}");
    }

    // Spectate lists it as the tournament's set.
    let match_id = start["matchId"].as_str().unwrap();
    a.send_json(&json!({"type": "spectate-offer", "matchId": match_id, "gameUid": "ab".repeat(16), "game": 1}));
    let role = a.wait_for(WAIT, |m| m["type"] == "spectate-role").unwrap();
    let slot = role["slot"].as_u64().unwrap() as u32;
    let player = |port: u8, user: &UserJson| json!({"port": port, "uid": user.uid, "displayName": "x", "connectCode": user.connect_code, "characterId": 7, "costume": 0});
    let info = json!({
        "matchId": match_id, "gameIndex": 1, "stageId": 7, "isTeams": false,
        "players": [player(1, &amy.1), player(2, &bo.1)],
    });
    a.upload_chunk(slot, 0, &encode_chunk(b"INFO", info.to_string().as_bytes(), false));
    a.upload_chunk(slot, 1, &encode_chunk(b"SETP", b"{\"setup\":1}", true));
    // 60 frames from the first one, both players.
    let mut frames = [&120u32.to_le_bytes()[..], &60u16.to_le_bytes()[..], &[0b11, 0]].concat();
    frames.resize(frames.len() + 2 * 60 * 0x40 + 60 * 4 + 2, 0);
    a.upload_chunk(slot, 2, &encode_chunk(b"FRMS", &frames, true));
    let deadline = Instant::now() + Duration::from_secs(10);
    let game = loop {
        a.pump();
        b.pump();
        let live = call(&s, "GET", "/v1/live?builds=1", &toa, json!({}), 200).await;
        if let Some(game) = live["games"].get(0).filter(|g| !g["tournament"].is_null()) {
            break game.clone();
        }
        assert!(Instant::now() < deadline, "not listed as the tournament's: {live}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    assert_eq!(
        game["tournament"],
        json!({"code": code, "name": "cobalt weekly", "event": 1, "eventName": "Cobalt singles", "set": 0})
    );
    a.close();
    b.close();
    s.shutdown().await;
}

/// A player leaves once the event runs: their side is out as staff would put it out, for good unless staff take it
/// back; nobody else can do it for them, and somebody with nothing left to play has nothing to leave.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_player_leaves_after_the_start() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let mut players = vec![];
    for name in ["amy", "bo", "cy", "dee"] {
        players.push(s.create_player(&format!("{name}@x.test"), name, name).await);
    }
    let settings = json!({"players": 2, "format": {"type": "single-elimination", "thirdPlace": false}});
    let code = open(&s, &toa, "doubles", json!([{"name": "Doubles", "settings": settings}])).await;
    // Asked before they entered, a player is in no entry: who asked still reads their name.
    for (one, two) in [(0, 1), (2, 3)] {
        let partner = players[two].1.uid.to_string();
        let view = act(&s, &code, &players[one], json!({"do": "enter", "partner": partner}), 200).await;
        let asked = json!([{"uid": partner, "displayName": players[two].1.display_name}]);
        assert_eq!(view["events"][0]["you"]["asked"], asked);
        let partner = players[one].1.uid.to_string();
        let view = act(&s, &code, &players[two], json!({"do": "enter", "partner": partner}), 200).await;
        assert_eq!(view["events"][0]["you"]["asked"], json!([]));
    }
    let state = format!("/v1/tournaments/{code}/events/1/state");
    call(&s, "POST", &state, &toa, json!({"to": "running"}), 200).await;

    // Staff disqualify instead, and another player cannot.
    let amys = format!("/v1/tournaments/{code}/events/1/players/{}", players[0].1.uid);
    call(&s, "POST", &amys, &toa, json!({"do": "leave"}), 409).await;
    call(&s, "POST", &amys, &players[2].0, json!({"do": "leave"}), 403).await;
    let left = act(&s, &code, &players[0], json!({"do": "leave"}), 200).await;
    let out = |view: &Value| -> Vec<bool> {
        let entries = view["events"][0]["entries"].as_array().unwrap();
        let of = |name: &str| entries.iter().find(|e| e["members"].to_string().contains(&format!("\"{name}\""))).unwrap();
        ["amy", "cy"].iter().map(|name| of(name)["out"].as_bool().unwrap()).collect()
    };
    assert_eq!(out(&left), [true, false]);
    assert_eq!(left["events"][0]["state"], "complete", "the other team has it");
    // Their partner is told, and neither has anything left to leave.
    let list = call(&s, "GET", "/v1/tournaments", &players[1].0, json!({}), 200).await;
    assert_eq!(list["mine"][0]["events"][0]["you"]["out"], true, "{list}");
    act(&s, &code, &players[1], json!({"do": "leave"}), 409).await;
    act(&s, &code, &players[2], json!({"do": "leave"}), 409).await;
    s.shutdown().await;
}

/// The lists of played games name the tournament of a set, its round and the bracket's own result, in the match
/// history (which has the sets as a list of their own) and by match id alone, also once the event is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn played_games_say_which_set_they_were() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let mut players = vec![];
    for name in ["amy", "bo", "cy", "dee"] {
        players.push(s.create_player(&format!("{name}@x.test"), name, name).await);
    }
    let settings = json!({"format": {"type": "double-elimination", "grandFinalReset": true}, "bestOf": 5, "finalsFrom": 0});
    let code = open(&s, &toa, "weekly", json!([{"name": "Singles", "settings": settings}])).await;
    for player in &players {
        act(&s, &code, player, json!({"do": "enter"}), 200).await;
    }
    let state = format!("/v1/tournaments/{code}/events/1/state");
    let mut view = call(&s, "POST", &state, &toa, json!({"to": "running"}), 200).await;

    // Whose set it is: the uid in a slot.
    let uid_in = |view: &Value, set: usize, slot: usize| -> String {
        let event = &view["events"][0];
        let entry = event["entries"].as_array().unwrap().iter().find(|e| e["id"] == event["bracket"]["sets"][set]["entries"][slot]);
        entry.unwrap()["members"][0]["uid"].as_str().unwrap().to_string()
    };
    let (won, lost) = (uid_in(&view, 0, 1), uid_in(&view, 0, 0));
    let winner = players.iter().find(|p| p.1.uid == won).unwrap();
    let loser = players.iter().find(|p| p.1.uid == lost).unwrap();
    // Two of its games as mm records them (the second its players replayed in another session), and a room's own.
    let (one, two, other) = ("mode.room-ABCD-one", "mode.room-ABCD-two", "mode.room-WXYZ-other");
    for (id, room, key) in
        [(one, "ABCD", Some(format!("{code}/1/0"))), (two, "ABCD", Some(format!("{code}/1/0"))), (other, "WXYZ", None)]
    {
        let uids: Vec<uuid::Uuid> = [&won, &lost].iter().map(|u| u.parse().unwrap()).collect();
        let room = common::db::MatchRoom {
            code: room.into(),
            tournament: key,
            mode: "1v1".into(),
            ports: vec![1, 2],
            teams: None,
            ruleset: None,
            set: None,
        };
        common::db::insert_match(&s.pool, id, 3, &uids, uids[0], &[], "other", Some(&room)).await.unwrap();
        let report = json!({"uid": winner.1.uid, "playKey": winner.1.play_key, "matchId": id, "gameIndex": 1,
            "winner": won, "stageId": 31, "durationFrames": 9000,
            "players": [{"uid": won, "port": 1, "characterId": 9, "place": 1}, {"uid": lost, "port": 2, "characterId": 9, "place": 2}]});
        let (st, body) = s.post("/v1/ranked/report-game", None, report).await;
        assert_eq!(st, 200, "{body}");
    }
    let expected = |result: Option<Value>| {
        let mut set = json!({"code": code, "name": "weekly", "event": 1, "eventName": "Singles", "set": 0,
            "round": {"side": "winners", "number": 1, "of": 2, "double": true}});
        if let Some(result) = result {
            set["result"] = result;
        }
        set
    };
    let ids = |page: &Value| -> Vec<String> {
        let mut ids: Vec<String> =
            page["matches"].as_array().unwrap().iter().map(|m| m["matchId"].as_str().unwrap().to_string()).collect();
        ids.sort();
        ids
    };
    let path = "/v1/me/matches?mode=tournaments";
    let page = call(&s, "GET", path, &loser.0, json!({}), 200).await;
    assert_eq!(ids(&page), [one, two]);
    assert_eq!(page["matches"][0]["room"]["tournament"], expected(None));
    assert_eq!(ids(&call(&s, "GET", "/v1/me/matches?mode=rooms", &loser.0, json!({}), 200).await), [other]);
    assert_eq!(ids(&call(&s, "GET", "/v1/me/matches", &loser.0, json!({}), 200).await).len(), 3);
    // One of a set's games asked for brings the others.
    assert_eq!(ids(&call(&s, "GET", &format!("{path}&matches={one}"), &loser.0, json!({}), 200).await), [one, two]);

    // The bracket's word: staff counted games no report has.
    let set = |id: usize| format!("/v1/tournaments/{code}/events/1/sets/{id}");
    view = call(&s, "POST", &set(0), &toa, json!({"do": "report", "winner": 1, "score": [1, 3]}), 200).await;
    let result = json!({"winners": [won], "score": [3, 1]});
    let page = call(&s, "GET", path, &loser.0, json!({}), 200).await;
    assert_eq!(page["matches"][0]["room"]["tournament"], expected(Some(result.clone())));
    // By match id, for a replay of somebody else's set: with no session too.
    let asked = json!({"matches": [one, other, "nope"]});
    let (st, body) = s.post("/v1/tournaments/matches", None, asked.clone()).await;
    assert_eq!((st, &body), (200, &json!({"matches": {one: expected(Some(result.clone()))}})));
    let (st, _) = s.post("/v1/tournaments/matches", None, json!({"matches": vec!["m"; 501]})).await;
    assert_eq!(st, 400);

    // Played to its end: the set is still named, and its tournament still opens with the bracket.
    while view["events"][0]["state"] != "complete" {
        let sets = view["events"][0]["bracket"]["sets"].as_array().unwrap();
        let ready = sets.iter().position(|set| set["status"] == "ready").expect("a set to play");
        view = call(&s, "POST", &set(ready), &toa, json!({"do": "report", "winner": 0, "score": [3, 0]}), 200).await;
    }
    let page = call(&s, "GET", path, &loser.0, json!({}), 200).await;
    assert_eq!(page["matches"][0]["room"]["tournament"], expected(Some(result)));
    let later = call(&s, "GET", &format!("/v1/tournaments/{code}"), &loser.0, json!({}), 200).await;
    assert_eq!(later["events"][0]["bracket"]["sets"][0]["result"]["score"], json!([1, 3]));

    // While tournaments are hidden from a player, a match id says nothing.
    sqlx::query("UPDATE tournament_access SET testers_only = true").execute(&s.pool).await.unwrap();
    assert_eq!(s.post("/v1/tournaments/matches", None, asked.clone()).await.0, 404);
    sqlx::query("UPDATE tournament_access SET testers_only = false").execute(&s.pool).await.unwrap();

    // Deleted: still a tournament's set, of no name.
    let (st, body) = s.delete(&format!("/v1/tournaments/{code}"), Some(&toa)).await;
    assert_eq!(st, 204, "{body}");
    let page = call(&s, "GET", path, &loser.0, json!({}), 200).await;
    assert_eq!(
        page["matches"][0]["room"]["tournament"],
        json!({"code": code, "name": "", "event": 1, "eventName": "", "set": 0})
    );
    s.shutdown().await;
}
