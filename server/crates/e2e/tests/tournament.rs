//! End-to-end: the tournament API (`GET /v1/t/games`, docs/tournament-api.md). Off without a token;
//! wrong tokens refused and limited per address; the matches among the named players with every
//! report as stored (a Direct set with a dispute, a doubles room game); `since`'s window, its
//! boundary, overlap polling and paging; which named players are in a room.

use std::time::{Duration, Instant};

use common::db::{MatchRoom, MatchRoomSet, MatchRuleset};
use common::rooms::RoomRequest;
use e2e::{creds, Stack, StackOptions, UserJson};
use mmclient::room::OnlineClient;
use serde_json::{json, Value};
use uuid::Uuid;

const TOKEN: &str = "tournament-test-token-0123456789";

async fn stack(token: Option<&str>) -> Stack {
    Stack::start(StackOptions { tournament_api_token: token.map(String::from), ..Default::default() }).await.unwrap()
}

fn codes(us: &[&UserJson]) -> String {
    us.iter().map(|u| u.connect_code.replace('#', "%23")).collect::<Vec<_>>().join(",")
}

fn rfc(t: chrono::DateTime<chrono::Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}

fn path(us: &[&UserJson], since: chrono::DateTime<chrono::Utc>) -> String {
    format!("/v1/t/games?codes={}&since={}", codes(us), rfc(since))
}

fn hour_ago() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now() - chrono::Duration::hours(1)
}

/// A match mm made: mode 0 ranked, 1 unranked, 2 direct, 3 a room's game; `teams` makes it a team battle.
async fn mm_match(stack: &Stack, mode: i16, players: &[&UserJson], teams: Option<Vec<i16>>) -> String {
    let id = format!("mode.{mode}-test-{}", Uuid::new_v4().simple());
    let p: Vec<Uuid> = players.iter().map(|u| Uuid::parse_str(&u.uid).unwrap()).collect();
    let room = (mode == 3).then(|| MatchRoom {
        code: "ROOMAA".into(),
        mode: if teams.is_some() { "teams" } else { "1v1" }.into(),
        ports: (1..=p.len() as i16).collect(),
        teams,
        ruleset: Some(MatchRuleset { code: "RULEAA".into(), name: "Doubles".into(), version: 2, hash: "h".into() }),
        set: Some(MatchRoomSet { id: format!("{id}-set"), best_of: 3 }),
    });
    common::db::insert_match_of(&stack.pool, &id, mode, &p, p[0], &[], "other", room.as_ref(), "", "").await.unwrap();
    id
}

async fn report(stack: &Stack, by: &UserJson, id: &str, game: u32, winner: Option<&UserJson>, players: Value) {
    let body = json!({
        "uid": by.uid, "playKey": by.play_key, "matchId": id, "gameIndex": game,
        "winner": winner.map(|w| w.uid.clone()), "stageId": 33, "durationFrames": 7200, "players": players,
    });
    let (st, body) = stack.post("/v1/ranked/report-game", None, body).await;
    assert_eq!(st, 200, "report: {body}");
}

fn stats(a: &UserJson, b: &UserJson) -> Value {
    json!([{"uid": a.uid, "characterId": 7, "stocksRemaining": 2}, {"uid": b.uid, "characterId": 21, "stocksRemaining": 0}])
}

async fn sql(stack: &Stack, q: &str, id: &str, at: chrono::DateTime<chrono::Utc>) {
    sqlx::query(q).bind(id).bind(at).execute(&stack.pool).await.unwrap();
}

fn find<'a>(body: &'a Value, id: &str) -> &'a Value {
    body["matches"].as_array().unwrap().iter().find(|m| m["matchId"] == json!(id)).unwrap_or(&Value::Null)
}

#[tokio::test]
async fn off_without_a_token_and_wrong_tokens_are_refused() {
    let off = stack(None).await;
    assert_eq!(off.get("/v1/t/games?codes=A%231", Some(TOKEN)).await.0, 404, "off: the right token finds nothing");
    assert_eq!(off.get("/v1/t/games", None).await.0, 404, "a broken request too");
    off.shutdown().await;

    let on = stack(Some(TOKEN)).await;
    let (session, a) = on.create_player("a@example.test", "ann", "annn").await;
    let p = path(&[&a], hour_ago());
    assert_eq!(on.get(&p, None).await.0, 401, "no token");
    assert_eq!(on.get(&p, Some("wrong")).await.0, 401);
    assert_eq!(on.get(&p, Some(&TOKEN[..31])).await.0, 401, "a prefix of the token");
    assert_eq!(on.get(&p, Some(&session)).await.0, 401, "a player's session");
    assert_eq!(on.get("/v1/t/games?since=x", None).await.0, 401, "the token comes before the query");
    assert_eq!(on.get(&p, Some(TOKEN)).await.0, 200);
    on.shutdown().await;

    let limited = Stack::start(StackOptions {
        tournament_api_token: Some(TOKEN.into()),
        rate_limits: true,
        trust_proxy_headers: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let get = |ip: &'static str, token: &'static str| {
        let s = &limited;
        async move {
            let url = s.url(&format!("/v1/t/games?since={}", rfc(hour_ago())));
            let resp = s.http.get(url).header("x-forwarded-for", ip).bearer_auth(token).send().await.unwrap();
            (resp.status().as_u16(), resp.headers().get("retry-after").is_some())
        }
    };
    for i in 0..5 {
        assert_eq!(get("198.51.100.7", "wrong").await.0, 401, "guess {i}");
    }
    assert_eq!(get("198.51.100.7", "wrong").await, (429, true), "the sixth guess in a minute");
    assert_eq!(get("198.51.100.8", "wrong").await.0, 401, "another address has its own count");
    assert_eq!(get("198.51.100.7", TOKEN).await.0, 200, "the real token is never locked out");
    limited.shutdown().await;
}

#[tokio::test]
async fn a_direct_set_with_a_dispute_among_the_named_players() {
    let s = stack(Some(TOKEN)).await;
    let (_, a) = s.create_player("a@example.test", "ann", "annn").await;
    let (_, b) = s.create_player("b@example.test", "ben", "benn").await;
    let (_, c) = s.create_player("c@example.test", "cat", "catt").await;
    let (_, d) = s.create_player("d@example.test", "dee", "deee").await;
    let m = mm_match(&s, 2, &[&a, &b], None).await;
    let paired = mm_match(&s, 2, &[&a, &c], None).await; // found each other, nothing played yet
    let outsider = mm_match(&s, 2, &[&a, &d], None).await; // dee is not named: never listed
    let ranked = mm_match(&s, 0, &[&a, &b], None).await; // never listed
    let unranked = mm_match(&s, 1, &[&a, &b], None).await; // never listed
                                                           // Game 1: both say ann. Game 2: they disagree. Game 3: only ben has reported.
    report(&s, &a, &m, 1, Some(&a), stats(&a, &b)).await;
    report(&s, &b, &m, 1, Some(&a), stats(&a, &b)).await;
    report(&s, &a, &m, 2, Some(&a), stats(&a, &b)).await;
    report(&s, &b, &m, 2, Some(&b), stats(&a, &b)).await;
    report(&s, &b, &m, 3, Some(&b), stats(&a, &b)).await;
    for id in [&outsider, &ranked, &unranked] {
        report(&s, &a, id, 1, Some(&a), stats(&a, &b)).await;
    }

    let p = format!("/v1/t/games?codes={},NOPE%23999&since={}", codes(&[&a, &b, &c]), rfc(hour_ago()));
    let (st, body) = s.get(&p, Some(TOKEN)).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body["unknownCodes"], json!(["NOPE#999"]));
    let ids: Vec<&str> = body["matches"].as_array().unwrap().iter().map(|m| m["matchId"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 2, "{body}");
    assert!(ids.contains(&m.as_str()) && ids.contains(&paired.as_str()));
    assert_eq!(find(&body, &paired)["games"], json!([]), "paired, not played");
    assert!(body["inRooms"].is_array(), "mm's status was read: {body}");

    let set = find(&body, &m);
    assert_eq!((&set["mode"], &set["room"], &set["game"]), (&json!("direct"), &Value::Null, &Value::Null));
    assert_eq!(set["codes"], json!([a.connect_code, b.connect_code]));
    let games = set["games"].as_array().unwrap();
    assert_eq!(games.iter().map(|g| g["id"].clone()).collect::<Vec<_>>(), [1, 2, 3].map(|i| json!(format!("{m}/{i}"))));
    let g1 = &games[0];
    assert_eq!(g1["winnerCodes"], json!([a.connect_code]));
    assert_eq!(
        g1["reports"][0],
        json!({"by": a.connect_code, "at": g1["reports"][0]["at"], "winnerCode": a.connect_code, "stageId": 33,
               "durationFrames": 7200, "players": [
                   {"connectCode": a.connect_code, "characterId": 7, "stocksRemaining": 2},
                   {"connectCode": b.connect_code, "characterId": 21, "stocksRemaining": 0}]}),
        "the report as stored, uids as codes"
    );
    let said = |g: &Value| -> Vec<Value> {
        g["reports"].as_array().unwrap().iter().map(|r| r["winnerCode"].clone()).collect()
    };
    assert_eq!(said(&games[1]), [json!(a.connect_code), json!(b.connect_code)], "who said what");
    assert_eq!(games[1]["winnerCodes"], json!([]), "disagreeing reports have no winner");
    assert_eq!((said(&games[2]).len(), &games[2]["winnerCodes"]), (1, &json!([b.connect_code])), "one report so far");
    s.shutdown().await;
}

#[tokio::test]
async fn a_doubles_room_game_with_its_teams() {
    let s = stack(Some(TOKEN)).await;
    let (_, a1) = s.create_player("a1@example.test", "amy", "amyy").await;
    let (_, a2) = s.create_player("a2@example.test", "abe", "abee").await;
    let (_, b1) = s.create_player("b1@example.test", "bea", "beaa").await;
    let (_, b2) = s.create_player("b2@example.test", "bob", "bobb").await;
    let m = mm_match(&s, 3, &[&a1, &a2, &b1, &b2], Some(vec![0, 0, 1, 1])).await;
    let placed = |winning_team: u8, gone: Option<&UserJson>| {
        let players: Vec<Value> = [(&a1, 1, 0), (&a2, 2, 0), (&b1, 3, 1), (&b2, 4, 1)]
            .iter()
            .map(|(u, port, team)| match gone.is_some_and(|g| g.uid == u.uid) {
                true => json!({"uid": u.uid, "port": port, "left": true}),
                false => {
                    json!({"uid": u.uid, "port": port, "team": team, "place": if *team == winning_team { 1 } else { 2 }})
                }
            })
            .collect();
        Value::Array(players)
    };
    // Game 1: a red and a blue player both say blue won. Game 2: red won after red's amy left.
    report(&s, &a1, &m, 1, None, placed(1, None)).await;
    report(&s, &b2, &m, 1, None, placed(1, None)).await;
    report(&s, &a2, &m, 2, None, placed(0, Some(&a1))).await;
    report(&s, &b1, &m, 2, None, placed(0, Some(&a1))).await;

    let (st, body) = s.get(&path(&[&a1, &a2, &b1, &b2], hour_ago()), Some(TOKEN)).await;
    assert_eq!(st, 200, "{body}");
    let r = find(&body, &m);
    assert_eq!((&r["mode"], &r["teams"], &r["ports"]), (&json!("room"), &json!([0, 0, 1, 1]), &json!([1, 2, 3, 4])));
    assert_eq!(r["codes"], json!([a1.connect_code, a2.connect_code, b1.connect_code, b2.connect_code]));
    assert_eq!(
        r["room"],
        json!({"code": "ROOMAA", "mode": "teams", "set": {"id": format!("{m}-set"), "bestOf": 3},
               "ruleset": {"code": "RULEAA", "name": "Doubles", "version": 2, "link": format!("{}/r/RULEAA", s.base)}})
    );
    let games = r["games"].as_array().unwrap();
    assert_eq!(games[0]["winnerCodes"], json!([b1.connect_code, b2.connect_code]));
    assert_eq!(
        games[0]["reports"][0]["players"][2],
        json!({"connectCode": b1.connect_code, "port": 3, "team": 1, "place": 1})
    );
    // The teammate who left has no place, so the history does not count the game for them.
    assert_eq!(games[1]["winnerCodes"], json!([a2.connect_code]));
    assert_eq!(games[1]["reports"][0]["players"][0], json!({"connectCode": a1.connect_code, "port": 1, "left": true}));
    // Three of the four named: a 4-player match is not theirs alone.
    assert_eq!(s.get(&path(&[&a1, &a2, &b1], hour_ago()), Some(TOKEN)).await.1["matches"], json!([]));
    s.shutdown().await;
}

#[tokio::test]
async fn since_its_boundary_overlap_polling_and_paging() {
    let s = stack(Some(TOKEN)).await;
    let (_, a) = s.create_player("a@example.test", "ann", "annn").await;
    let (_, b) = s.create_player("b@example.test", "ben", "benn").await;
    let base = format!("/v1/t/games?codes={}", codes(&[&a, &b]));
    assert_eq!(s.get(&base, Some(TOKEN)).await.1["error"]["code"], "invalid_since");
    let old = rfc(chrono::Utc::now() - chrono::Duration::hours(49));
    assert_eq!(s.get(&format!("{base}&since={old}"), Some(TOKEN)).await.1["error"]["code"], "since_too_old");

    // A match made two hours ago whose only report is exactly at `since`: listed (since is inclusive).
    let t = hour_ago();
    let m = mm_match(&s, 2, &[&a, &b], None).await;
    report(&s, &a, &m, 1, Some(&a), stats(&a, &b)).await;
    sql(&s, "UPDATE mm_matches SET created_at = $2 - interval '1 hour' WHERE match_id = $1", &m, t).await;
    sql(&s, "UPDATE game_reports SET created_at = $2 WHERE match_id = $1", &m, t).await;
    let (_, body) = s.get(&path(&[&a, &b], t), Some(TOKEN)).await;
    assert_eq!(find(&body, &m)["updatedAt"], json!(rfc(t)), "{body}");
    let later = t + chrono::Duration::microseconds(1);
    assert_eq!(s.get(&path(&[&a, &b], later), Some(TOKEN)).await.1["matches"], json!([]));

    // Overlap polling: the next poll asks from the last asOf minus a minute, so a report stamped
    // before the last poll (its transaction began earlier, committed later) still comes.
    let as_of: chrono::DateTime<chrono::Utc> = body["asOf"].as_str().unwrap().parse().unwrap();
    report(&s, &b, &m, 1, Some(&a), stats(&a, &b)).await;
    let stamp = "UPDATE game_reports SET created_at = $2 WHERE match_id = $1 AND created_at > $2";
    sql(&s, stamp, &m, as_of - chrono::Duration::seconds(5)).await;
    let (_, again) = s.get(&path(&[&a, &b], as_of - chrono::Duration::seconds(60)), Some(TOKEN)).await;
    assert_eq!(find(&again, &m)["games"][0]["reports"].as_array().unwrap().len(), 2, "{again}");

    // 201 matches made at the same moment: pages are cut by match, never at a time.
    let (_, c) = s.create_player("c@example.test", "cat", "catt").await;
    let (_, d) = s.create_player("d@example.test", "dee", "deee").await;
    let same = chrono::Utc::now() - chrono::Duration::minutes(10);
    for _ in 0..201 {
        let id = mm_match(&s, 2, &[&c, &d], None).await;
        sql(&s, "UPDATE mm_matches SET created_at = $2 WHERE match_id = $1", &id, same).await;
    }
    let p = path(&[&c, &d], hour_ago());
    let (_, page1) = s.get(&p, Some(TOKEN)).await;
    let cursor = page1["nextCursor"].as_str().expect("more to come").to_string();
    let (_, page2) = s.get(&format!("{p}&cursor={cursor}"), Some(TOKEN)).await;
    let (one, two) = (page1["matches"].as_array().unwrap(), page2["matches"].as_array().unwrap());
    assert_eq!((one.len(), two.len(), &page2["nextCursor"]), (200, 1, &Value::Null));
    let mut ids: Vec<&str> = one.iter().chain(two).map(|m| m["matchId"].as_str().unwrap()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 201, "every match once");
    assert_eq!(s.get(&format!("{p}&cursor=nonsense"), Some(TOKEN)).await.1["error"]["code"], "invalid_cursor");
    s.shutdown().await;
}

/// Which named players are in a room: the host and a joiner, never a player not named.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn named_players_in_rooms() {
    let s = stack(Some(TOKEN)).await;
    let (_, alice) = s.create_player("alice@example.test", "alice", "alic").await;
    let (_, bob) = s.create_player("bob@example.test", "bob", "bobb").await;
    let (_, carol) = s.create_player("carol@example.test", "carol", "caro").await;
    let online = |u: &UserJson| OnlineClient::connect(s.mm_addr, &creds(u), "0.1.0").expect("connect").0;
    let (mut a, mut b) = (online(&alice), online(&bob));
    let wait = Duration::from_secs(5);
    a.send(&RoomRequest::Create { public: false, ruleset: None, remembered: false });
    let room = a.wait_for(wait, |m| m["type"] == "room-state").unwrap()["code"].as_str().unwrap().to_string();
    b.send(&RoomRequest::Join { code: room.clone() });
    b.wait_for(wait, |m| m["type"] == "room-state").unwrap();

    let p = path(&[&alice, &carol], hour_ago());
    let deadline = Instant::now() + Duration::from_secs(8);
    let body = loop {
        a.pump();
        b.pump();
        let (st, body) = s.get(&p, Some(TOKEN)).await;
        assert_eq!(st, 200, "{body}");
        if body["inRooms"].as_array().is_some_and(|r| !r.is_empty()) || Instant::now() > deadline {
            break body;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    assert_eq!(
        body["inRooms"],
        json!([{"connectCode": alice.connect_code, "roomCode": room, "status": "waiting", "host": true}]),
        "bob is in the room but not named; carol is named but in no room"
    );
    s.shutdown().await;
}
