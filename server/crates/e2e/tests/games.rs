//! End-to-end: the builds of the game (`docs/design/pplus-mods.md`, `mm::games`). Postgres +
//! accounts (HTTP) + mm (ENet/UDP) + fake game clients that name the build their Dolphin runs
//! (`hello.game`, a ticket's `game`): a mod of P+ meets only its own build in the queue and in
//! rooms, plays its own stage list, is recorded with its build, and leaves P+'s hidden Unranked
//! rating alone.

use std::time::Duration;

use common::rooms::RoomRequest;
use e2e::{creds, Stack, StackOptions, UserJson};
use mm::engine::EngineConfig;
use mm::messages as msg;
use mm::ruleset::Rulesets;
use mmclient::room::OnlineClient;
use mmclient::{SearchOptions, SearchResult, Status};
use serde_json::{json, Value};

const COBALT: &str = "Cobalt:ebd84436bb4cfa166beb80d998d6f602";
/// Cobalt's casual stages (`config/games.json` Unranked): its own default random stage switch (bug report #583).
const COBALT_STAGES: [u16; 29] = [42, 25, 71, 73, 19, 21, 70, 24, 7, 23, 82, 35, 2, 12, 30, 76, 41, 37, 9, 33, 1, 46, 74, 31, 51, 22, 34, 79, 80];
const WAIT: Duration = Duration::from_secs(5);

async fn search(opts: SearchOptions) -> SearchResult {
    tokio::task::spawn_blocking(move || mmclient::search(&opts)).await.unwrap().unwrap()
}

fn engine() -> EngineConfig {
    EngineConfig { rulesets: Rulesets::load(None).unwrap(), ..Default::default() }
}

fn unranked(stack: &Stack, u: &UserJson, game: &str, timeout_secs: u64) -> SearchOptions {
    let mut o = SearchOptions::unranked(stack.mm_addr, creds(u));
    o.game = game.into();
    o.match_timeout = Some(Duration::from_secs(timeout_secs));
    o
}

async fn players(stack: &Stack, names: &[&str]) -> Vec<(String, UserJson)> {
    let mut v = vec![];
    for n in names {
        v.push(stack.create_player(&format!("{n}@example.test"), n, &n[..2]).await);
    }
    v
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mod_meets_only_its_own_build_in_unranked() {
    let stack = Stack::start(StackOptions { engine: engine(), ..Default::default() }).await.unwrap();
    let u = players(&stack, &["anna", "boris", "clara"]).await;

    // Cobalt and P+ search at once: neither finds the other.
    let (ra, rb) = tokio::join!(search(unranked(&stack, &u[0].1, COBALT, 3)), search(unranked(&stack, &u[1].1, "", 3)));
    assert_eq!(ra.status, Status::MatchTimeout, "{ra:?}");
    assert_eq!(rb.status, Status::MatchTimeout, "{rb:?}");

    // Two Cobalt players: matched, on Cobalt's stages.
    let (ra, rc) =
        tokio::join!(search(unranked(&stack, &u[0].1, COBALT, 20)), search(unranked(&stack, &u[2].1, COBALT, 20)));
    assert_eq!(ra.status, Status::Matched, "{ra:?}");
    assert_eq!(rc.status, Status::Matched, "{rc:?}");
    let ta = ra.ticket_response.as_ref().unwrap();
    let match_id = ta.match_id.clone().unwrap();
    assert_eq!(ta.stages.as_deref(), Some(&COBALT_STAGES[..]));
    assert_eq!(rc.ticket_response.as_ref().unwrap().stages, ta.stages);

    // Recorded with its build.
    let mut row = None;
    for _ in 0..50 {
        row = sqlx::query_as::<_, (i16, Vec<i16>, String)>(
            "SELECT mode, stages, game FROM mm_matches WHERE match_id = $1",
        )
        .bind(&match_id)
        .fetch_optional(&stack.pool)
        .await
        .unwrap();
        if row.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (mode, stages, game) = row.expect("match recorded");
    assert_eq!((mode, game.as_str()), (1, "cobalt-1.35.2"));
    assert_eq!(stages, COBALT_STAGES.iter().map(|s| *s as i16).collect::<Vec<_>>());

    // Its games are reported and in the history with the build, and move no Unranked rating.
    for by in [&u[0].1, &u[2].1] {
        let (st, body) = stack
            .post(
                "/v1/ranked/report-game",
                None,
                json!({
                    "uid": by.uid, "playKey": by.play_key, "matchId": match_id, "gameIndex": 1,
                    "winner": u[0].1.uid, "stageId": 74, "durationFrames": 9000,
                    "players": [{"uid": by.uid, "characterId": 0x3F, "stocksRemaining": 2, "damage": 40.5}],
                }),
            )
            .await;
        assert_eq!(st, 200, "{body}");
    }
    let rated: i64 =
        sqlx::query_scalar("SELECT count(*) FROM unranked_rated_games").fetch_one(&stack.pool).await.unwrap();
    let ratings: i64 =
        sqlx::query_scalar("SELECT count(*) FROM unranked_ratings").fetch_one(&stack.pool).await.unwrap();
    assert_eq!((rated, ratings), (0, 0));
    let (st, page) = stack.get("/v1/me/matches", Some(&u[0].0)).await;
    assert_eq!(st, 200, "{page}");
    let m = &page["matches"][0];
    assert_eq!(
        (m["matchId"].as_str(), m["mode"].as_str(), m["game"].as_str()),
        (Some(match_id.as_str()), Some("unranked"), Some("cobalt-1.35.2"))
    );

    // A build mm does not know: refused with what to do. (A mode a game's switch has off is mm's engine
    // test a_build_mm_does_not_know_and_a_mode_a_mod_does_not_play_are_refused: every game of the
    // repo's table plays every mode since 2026-12-07, docs/design/every-game.md.)
    let other = search(unranked(&stack, &u[1].1, "Cobalt:00000000000000000000000000000000", 3)).await;
    assert_eq!(other.status, Status::CreateError, "{other:?}");
    assert_eq!(other.error.as_deref(), Some("This version of Cobalt\ncan't play online here yet."));
    stack.shutdown().await;
}

async fn report(stack: &Stack, by: &UserJson, id: &str, game: u32, winner: &UserJson) -> Value {
    let (st, body) = stack
        .post(
            "/v1/ranked/report-game",
            None,
            json!({
                "uid": by.uid, "playKey": by.play_key, "matchId": id, "gameIndex": game,
                "winner": winner.uid, "stageId": 1, "durationFrames": 9000,
                "players": [{"uid": by.uid, "characterId": 9, "stocksRemaining": 2, "damage": 40.5}],
            }),
        )
        .await;
    assert_eq!(st, 200, "{body}");
    body
}

/// Cobalt's Ranked (docs/design/pplus-mods.md §8): a set rates the players' Cobalt ratings, which
/// are on Cobalt's leaderboard and profile rank only; P+'s stay where they were.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mods_ranked_set_rates_its_own_leaderboard() {
    let stack = Stack::start(StackOptions { engine: engine(), ..Default::default() }).await.unwrap();
    let u = players(&stack, &["dora", "emil"]).await;
    let (a, b) = (&u[0].1, &u[1].1);
    let ranked = |x: &UserJson| {
        let mut o = unranked(&stack, x, COBALT, 20);
        o.mode = 0;
        o
    };
    let (ra, rb) = tokio::join!(search(ranked(a)), search(ranked(b)));
    assert_eq!(ra.status, Status::Matched, "{ra:?}");
    assert_eq!(rb.status, Status::Matched, "{rb:?}");
    let t = ra.ticket_response.as_ref().unwrap();
    let id = t.match_id.clone().unwrap();
    assert!(id.starts_with("mode.ranked-"), "{id}");
    assert_eq!(t.starters.as_deref(), Some(&[25, 33, 1, 46, 74][..]), "Cobalt's starters");
    let mut recorded = false;
    for _ in 0..50 {
        let game: Option<String> = sqlx::query_scalar("SELECT game FROM mm_matches WHERE match_id = $1")
            .bind(&id)
            .fetch_optional(&stack.pool)
            .await
            .unwrap();
        if let Some(game) = game {
            assert_eq!(game, "cobalt-1.35.2");
            recorded = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(recorded, "match {id} was not recorded");
    for g in 1..=2 {
        report(&stack, a, &id, g, a).await;
        let s = report(&stack, b, &id, g, a).await;
        if g == 2 {
            assert_eq!(s["status"], "COMPLETE", "{s}");
        }
    }

    // Cobalt's rating moved, P+'s did not. Cobalt 1.35.2 plays on its first release's ladder (games.json `ladder`):
    // its ratings, events and leaderboard are cobalt-1.34's.
    let rank = |game: &'static str, x: &UserJson| {
        let path = format!("/user/{}?additionalFields=rank{game}", x.uid);
        let stack = &stack;
        async move {
            let (st, body) = stack.get(&path, None).await;
            assert_eq!(st, 200, "{body}");
            (body["rank"]["ratingOrdinal"].as_f64().unwrap(), body["rank"]["ratingUpdateCount"].as_u64().unwrap())
        }
    };
    let (cobalt_a, sets_a) = rank("&game=cobalt-1.34", a).await;
    assert!(cobalt_a > common::ranked::DEFAULT_RATING && sets_a == 1, "{cobalt_a} {sets_a}");
    assert_eq!(rank("", a).await, (common::ranked::DEFAULT_RATING, 0));
    let mod_rows: i64 = sqlx::query_scalar("SELECT count(*) FROM rating_events WHERE match_id = $1 AND game = 'cobalt-1.34'")
        .bind(&id)
        .fetch_one(&stack.pool)
        .await
        .unwrap();
    assert_eq!(mod_rows, 2);

    // Both still placing: on neither leaderboard yet, Cobalt's counts nobody either; the profile
    // asked for Cobalt has the set, P+'s none. A bad game id is a 400.
    let (st, board) = stack.get("/v1/ranked/leaderboard?game=cobalt-1.34", None).await;
    assert_eq!((st, board["total"].as_u64()), (200, Some(0)), "{board}");
    let (st, prof) = stack.get(&format!("/v1/profiles/{}?game=cobalt-1.34", a.uid), None).await;
    assert_eq!(st, 200, "{prof}");
    assert_eq!((prof["ranked"]["setsPlayed"].as_u64(), prof["ranked"]["wins"].as_u64()), (Some(1), Some(1)));
    let (_, prof) = stack.get(&format!("/v1/profiles/{}", a.uid), None).await;
    assert_eq!(prof["ranked"]["setsPlayed"].as_u64(), Some(0));
    let (st, _) = stack.get("/v1/ranked/leaderboard?game=Bad%20Game", None).await;
    assert_eq!(st, 400);

    // Placed in Cobalt (rows as five sets would leave them): on Cobalt's leaderboard, not P+'s.
    sqlx::query("UPDATE ratings SET sets_played = 5 WHERE game = 'cobalt-1.34'").execute(&stack.pool).await.unwrap();
    let (_, board) = stack.get("/v1/ranked/leaderboard?game=cobalt-1.34", None).await;
    assert_eq!(board["total"].as_u64(), Some(2), "{board}");
    assert_eq!(board["entries"][0]["uid"], json!(a.uid));
    let (_, board) = stack.get("/v1/ranked/leaderboard", None).await;
    assert_eq!(board["total"].as_u64(), Some(0), "{board}");
    stack.shutdown().await;
}

/// Cobalt 1.34's netplay key: retired since Cobalt 1.35 (`config/games.json`), kept for its replays.
const COBALT_1_34: &str = "Cobalt:fe22b89a8cf4cdaac89bc39227111c9f";

/// A new release of Cobalt (`cobalt-1.35.2`, its own key) on 1.34's ladder, 1.34 kept retired for its replays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_release_of_a_mod_rates_on_its_older_releases_ladder() {
    let stack = Stack::start(StackOptions { engine: engine(), ..Default::default() }).await.unwrap();
    let u = players(&stack, &["fern", "gus"]).await;
    let (a, b) = (&u[0].1, &u[1].1);
    let ranked = |x: &UserJson, game: &str| {
        let mut o = unranked(&stack, x, game, 20);
        o.mode = 0;
        o
    };
    // The retired release no longer plays.
    let old = search(ranked(a, COBALT_1_34)).await;
    assert_ne!(old.status, Status::Matched, "{old:?}");
    let (ra, rb) = tokio::join!(search(ranked(a, COBALT)), search(ranked(b, COBALT)));
    assert_eq!(ra.status, Status::Matched, "{ra:?}");
    assert_eq!(rb.status, Status::Matched, "{rb:?}");
    let id = ra.ticket_response.as_ref().unwrap().match_id.clone().unwrap();
    let mut recorded = None;
    for _ in 0..50 {
        recorded = sqlx::query_as::<_, (String, String)>("SELECT game, ladder FROM mm_matches WHERE match_id = $1")
            .bind(&id)
            .fetch_optional(&stack.pool)
            .await
            .unwrap();
        if recorded.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(recorded, Some(("cobalt-1.35.2".into(), "cobalt-1.34".into())));
    for g in 1..=2 {
        report(&stack, a, &id, g, a).await;
        report(&stack, b, &id, g, a).await;
    }
    // The set moved 1.34's ratings (its ladder), and made none of 1.35.2's own.
    let ladders: Vec<String> = sqlx::query_scalar("SELECT DISTINCT game FROM ratings WHERE uid::text = ANY($1)")
        .bind(vec![a.uid.clone(), b.uid.clone()])
        .fetch_all(&stack.pool)
        .await
        .unwrap();
    assert_eq!(ladders, vec!["cobalt-1.34".to_string()]);
    let (st, prof) = stack.get(&format!("/v1/profiles/{}?game=cobalt-1.34", a.uid), None).await;
    assert_eq!((st, prof["ranked"]["wins"].as_u64()), (200, Some(1)), "{prof}");
    stack.shutdown().await;
}

fn room_state(c: &mut OnlineClient) -> Value {
    c.wait_for(WAIT, |m| m["type"] == "room-state").expect("room-state")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_room_takes_only_its_own_build() {
    let stack = Stack::start(StackOptions { engine: engine(), ..Default::default() }).await.unwrap();
    let u = players(&stack, &["dana", "emil", "fred"]).await;
    let (mut a, hello) = OnlineClient::connect_as_game(stack.mm_addr, &creds(&u[0].1), "0.1.0", COBALT).unwrap();
    // (Cobalt's place for the stage select's turn line; a P+ game is told none.)
    assert_eq!(hello["type"], "hello-resp");
    assert_eq!(hello["gameAlive"], true);
    // Cobalt's own places: the turn line in the header strip, Brawl's own cards, the room's ruleset
    // line as a column under the host's lines (its grid covers P+'s place).
    assert_eq!(hello["layout"]["sssLine"][0], 276.0);
    assert_eq!(hello["layout"]["cardPlates"].as_array().map(Vec::len), Some(3));
    assert_eq!(hello["layout"]["cssText"][3], 1.0);
    let (mut b, hello) = OnlineClient::connect(stack.mm_addr, &creds(&u[1].1), "0.1.0").unwrap();
    assert_eq!(hello, json!({"type": "hello-resp", "gameAlive": true}));
    let (mut c, _) = OnlineClient::connect_as_game(stack.mm_addr, &creds(&u[2].1), "0.1.0", COBALT).unwrap();

    a.send(&RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: false });
    let code = room_state(&mut a)["code"].as_str().unwrap().to_string();
    // P+ can't join a Cobalt room; Cobalt can.
    b.send(&RoomRequest::Join { code: code.clone() });
    let err = b.wait_for(WAIT, |m| m["type"] == "room-error").expect("room-error");
    assert_eq!(err["error"], msg::ROOM_OTHER_GAME);
    c.send(&RoomRequest::Join { code: code.clone() });
    let s = a.wait_for(WAIT, |m| m["type"] == "room-state" && m["slots"][1]["player"].is_object()).expect("joined");
    assert_eq!(s["slots"][1]["player"]["connectCode"], u[2].1.connect_code);

    // The launcher's room list names the build of a mod's room.
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        let (st, body) = stack.get("/v1/rooms", Some(&u[1].0)).await;
        assert_eq!(st, 200, "{body}");
        if let Some(r) = body["rooms"].as_array().and_then(|rs| rs.iter().find(|r| r["code"] == code.as_str())) {
            assert_eq!((r["game"].as_str(), r["gameName"].as_str()), (Some("cobalt-1.35.2"), Some("Cobalt 1.35.2")), "{r}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "the room never listed: {body}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    // A ruleset says which build its stage ids are of (`game`): the Cobalt room plays a Cobalt
    // ruleset, not a P+ one, and the P+ room the other way round.
    let weekly = |name: &str, game: Option<&str>| {
        let mut r = json!({
            "format": 1, "name": name, "rules": {"stocks": 3, "timeMinutes": 7},
            "stages": {"starters": [1, 46, 33, 25, 74], "counterpicks": [19, 2]},
            "bestOf": 3, "strikes": [1, 2, 1], "bans": 0, "dsr": false
        });
        if let Some(g) = game {
            r["game"] = json!(g);
        }
        json!({ "ruleset": r })
    };
    let (st, own) = stack.post("/v1/rulesets", Some(&u[0].0), weekly("Cobalt Weekly", Some("cobalt-1.35.2"))).await;
    assert_eq!((st, own["ruleset"]["game"].as_str()), (201, Some("cobalt-1.35.2")), "{own}");
    let (st, pplus) = stack.post("/v1/rulesets", Some(&u[0].0), weekly("P+ Weekly", None)).await;
    assert_eq!(st, 201, "{pplus}");
    assert!(pplus["ruleset"].get("game").is_none(), "{pplus}");
    let (own, pplus) = (own["code"].as_str().unwrap().to_string(), pplus["code"].as_str().unwrap().to_string());
    a.send(&RoomRequest::Ruleset { code: Some(pplus.clone()) });
    let err = a.wait_for(WAIT, |m| m["type"] == "room-error").expect("room-error");
    assert_eq!(err["error"], msg::RULESET_OTHER_GAME);
    a.send(&RoomRequest::Ruleset { code: Some(own.clone()) });
    let s = a.wait_for(WAIT, |m| m["type"] == "room-state" && m["ruleset"]["code"] == own.as_str()).expect("played");
    assert_eq!(s["ruleset"]["name"], "Cobalt Weekly");
    // The game's Ruleset line offers only the room's build's rulesets: the Cobalt room lists the
    // Cobalt one and not the account's own P+ one.
    let listed = |m: &serde_json::Value| -> Vec<String> {
        m["rulesets"].as_array().unwrap().iter().map(|r| r["code"].as_str().unwrap().to_string()).collect()
    };
    a.send(&RoomRequest::RulesetList);
    let list = a.wait_for(WAIT, |m| m["type"] == "ruleset-list").expect("ruleset-list");
    assert_eq!(listed(&list), vec![own.clone()], "{list}");
    // It is now the account's remembered ruleset, for Cobalt's rooms: the same account's P+ game
    // creates a room as its own Create Room does and gets P+'s default, and its Cobalt game the
    // remembered one.
    a.close();
    let (mut a, _) = OnlineClient::connect(stack.mm_addr, &creds(&u[0].1), "0.1.0").unwrap();
    a.send(&RoomRequest::Create { public: false, friends: false, invite: false, ruleset: None, remembered: true });
    let s = room_state(&mut a);
    assert!(s["ruleset"]["code"].is_null(), "{s}");
    assert!(a.wait_for(Duration::from_millis(1500), |m| m["type"] == "room-state" && !m["ruleset"]["code"].is_null())
        .is_err());
    // ... and its P+ room's Ruleset line the P+ one, not the recent Cobalt one.
    a.send(&RoomRequest::RulesetList);
    let list = a.wait_for(WAIT, |m| m["type"] == "ruleset-list").expect("ruleset-list");
    assert_eq!(listed(&list), vec![pplus.clone()], "{list}");
    a.send(&RoomRequest::Ruleset { code: Some(own.clone()) });
    let err = a.wait_for(WAIT, |m| m["type"] == "room-error").expect("room-error");
    assert_eq!(err["error"], msg::RULESET_OTHER_GAME);
    a.close();
    let (mut a, _) = OnlineClient::connect_as_game(stack.mm_addr, &creds(&u[0].1), "0.1.0", COBALT).unwrap();
    a.send(&RoomRequest::Create { public: false, friends: false, invite: false, ruleset: None, remembered: true });
    let s = a.wait_for(WAIT, |m| m["type"] == "room-state" && m["ruleset"]["code"] == own.as_str()).expect("remembered");
    assert_eq!(s["ruleset"]["name"], "Cobalt Weekly");

    // A build mm does not know can't open the online connection at all.
    let (_, hello) =
        OnlineClient::connect_as_game(stack.mm_addr, &creds(&u[1].1), "0.1.0", "REX:812d2df3a26681ce57c335c54e675a8a")
            .unwrap();
    assert_eq!(hello["error"], "This version of REX\ncan't play online here yet.");
    a.close();
    b.close();
    c.close();
    stack.shutdown().await;
}

/// `GET /v1/games` (docs/design/mod-releases.md section 11): the games table mm plays, for the launcher, which reads it
/// in place of the copy it was built with; public.
#[tokio::test]
async fn the_launcher_reads_the_games_table_mm_plays() {
    let stack = Stack::start(StackOptions { engine: engine(), ..Default::default() }).await.unwrap();
    let (st, body) = stack.get("/v1/games", None).await;
    assert_eq!(st, 200, "{body}");
    let file: Value = serde_json::from_str(mm::games::DEFAULT_GAMES).unwrap();
    assert_eq!(body, file);
    let cobalt = body["games"].as_array().unwrap().iter().find(|g| g["id"] == "cobalt-1.35.2").unwrap();
    assert_eq!(cobalt["tables"], "cobalt-1.35");
}

/// `pp-admin games publish` while mm runs (migrations/0063_games_tables.sql): mm plays the newer table within its
/// poll and launchers get it from `GET /v1/games`, with no deploy; withdrawn, mm goes back to its own.
#[tokio::test]
async fn a_games_table_published_in_the_database_plays_without_a_deploy() {
    let mut cfg = engine();
    cfg.published_games_poll = Duration::from_millis(100);
    let stack = Stack::start(StackOptions { engine: cfg, ..Default::default() }).await.unwrap();
    let status = stack.mm.as_ref().unwrap().status_addr.unwrap();
    let mm_games = || async move {
        let text = reqwest::get(format!("http://{status}/games")).await.unwrap().text().await.unwrap();
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let own: Value = serde_json::from_str(mm::games::DEFAULT_GAMES).unwrap();
    assert_eq!(mm_games().await, own);

    let version = own["version"].as_i64().unwrap();
    let mut table = own.clone();
    table["version"] = json!(version + 1);
    let mut new = table["games"].as_array().unwrap().iter().find(|g| g["id"] == "cobalt-1.35.2").unwrap().clone();
    new["id"] = json!("cobalt-1.36");
    new["codes"] = json!(["44444444444444444444444444444444"]);
    table["games"].as_array_mut().unwrap().insert(1, new);
    let insert = |version: i64, body: String| {
        sqlx::query("INSERT INTO games_tables (version, body) VALUES ($1, $2)").bind(version).bind(body)
    };
    // An older one than mm's own is not played.
    insert(version, table.to_string()).execute(&stack.pool).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(mm_games().await, own);

    insert(version + 1, table.to_string()).execute(&stack.pool).await.unwrap();
    let t0 = std::time::Instant::now();
    while mm_games().await != table {
        assert!(t0.elapsed() < WAIT, "mm did not take the published table");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (st, body) = stack.get("/v1/games", None).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body, table);
    // Two players on the new release's card: matched.
    let u = players(&stack, &["fred", "gina"]).await;
    const NEW: &str = "Cobalt:44444444444444444444444444444444";
    let (ra, rb) = tokio::join!(search(unranked(&stack, &u[0].1, NEW, 20)), search(unranked(&stack, &u[1].1, NEW, 20)));
    assert_eq!(ra.status, Status::Matched, "{ra:?}");
    assert_eq!(rb.status, Status::Matched, "{rb:?}");

    sqlx::query("DELETE FROM games_tables WHERE version = $1").bind(version + 1).execute(&stack.pool).await.unwrap();
    let t0 = std::time::Instant::now();
    while mm_games().await != own {
        assert!(t0.elapsed() < WAIT, "mm did not go back to its own table");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
