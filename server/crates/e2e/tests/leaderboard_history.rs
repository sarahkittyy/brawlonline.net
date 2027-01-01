//! End-to-end: the ranked leaderboard (pages, positions, ties, cursors that stay put while
//! ratings change; players still placing are not on it), the leaderboard position in
//! `/user/{uid}`, a player's match history (Ranked, Unranked, Direct, an abandoned set; filters,
//! fields, pages; a placing player's rating changes hidden), game reports for
//! Unranked and Direct matches (stored, never rated), and the rate limits of both endpoints.

use chrono::{DateTime, Duration, Utc};
use common::ranked::{set_weight, updated, DEFAULT_RATING, PLACEMENT_SETS};
use e2e::{Stack, StackOptions, UserJson};
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

// ---------------------------------------------------------------- leaderboard

/// A rated player written straight to the database (the leaderboard reads only `users` and
/// `ratings`).
async fn rated(pool: &PgPool, n: usize, rating: Option<f64>, sets: i32) -> Uuid {
    let uid = Uuid::new_v4();
    sqlx::query("INSERT INTO users (uid, email, pw_hash, display_name, connect_code) VALUES ($1, $2, 'x', $3, $4)")
        .bind(uid)
        .bind(format!("p{n}@example.test"))
        .bind(format!("player{n}"))
        .bind(format!("P#{n}"))
        .execute(pool)
        .await
        .unwrap();
    if let Some(r) = rating {
        sqlx::query("INSERT INTO ratings (uid, rating, sets_played, wins, losses) VALUES ($1, $2, $3, $4, $5)")
            .bind(uid)
            .bind(r)
            .bind(sets)
            .bind(sets / 2)
            .bind(sets - sets / 2)
            .execute(pool)
            .await
            .unwrap();
    }
    uid
}

/// Every placed player in leaderboard order: rating, highest first, then uid.
async fn expected_order(pool: &PgPool) -> Vec<(Uuid, f64)> {
    let mut rows: Vec<(Uuid, f64)> = sqlx::query_as("SELECT uid, rating FROM ratings WHERE sets_played >= $1")
        .bind(PLACEMENT_SETS as i32)
        .fetch_all(pool)
        .await
        .unwrap();
    rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap().then(a.0.cmp(&b.0)));
    rows
}

async fn board(stack: &Stack, query: &str) -> Value {
    let (st, body) = stack.get(&format!("/v1/ranked/leaderboard{query}"), None).await;
    assert_eq!(st, 200, "{query}: {body}");
    body
}

/// All pages of `limit`, following `next` until null.
async fn all_pages(stack: &Stack, limit: u32) -> (Vec<Value>, usize) {
    let mut entries = vec![];
    let mut pages = 0;
    let mut q = format!("?limit={limit}");
    loop {
        let page = board(stack, &q).await;
        pages += 1;
        let got = page["entries"].as_array().unwrap();
        assert!(got.len() <= limit as usize);
        entries.extend(got.iter().cloned());
        match page["next"].as_str() {
            Some(c) => {
                assert_eq!(got.len(), limit as usize, "a page before the last is full");
                q = format!("?limit={limit}&after={c}");
            }
            None => return (entries, pages),
        }
        assert!(pages < 100);
    }
}

fn uid_of(e: &Value) -> Uuid {
    Uuid::parse_str(e["uid"].as_str().unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leaderboard_pages_positions_and_ties() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    // 25 placed players in groups of three with the same rating, one player whose ratings row
    // has no rated set, one with no row, and one still placing (one set short, rated above
    // everyone): none of those three is on the leaderboard.
    let placed = PLACEMENT_SETS as usize;
    for n in 0..25 {
        rated(&stack.pool, n, Some(1700.0 - (n / 3) as f64 * 12.5), (placed + n % 4) as i32).await;
    }
    let unrated_row = rated(&stack.pool, 100, Some(1400.0), 0).await;
    let no_row = rated(&stack.pool, 101, None, 0).await;
    let placing = rated(&stack.pool, 102, Some(2000.0), placed as i32 - 1).await;
    let want = expected_order(&stack.pool).await;
    assert_eq!(want.len(), 25);

    // Default page size (50) holds everyone.
    let first = board(&stack, "").await;
    assert_eq!(first["total"], 25);
    assert!(first["next"].is_null());
    let e = &first["entries"][0];
    assert_eq!(e["position"], 1);
    for key in ["uid", "displayName", "connectCode", "rating", "setsPlayed", "wins", "losses"] {
        assert!(!e[key].is_null(), "{key} in {e}");
    }
    // The top three share a rating: the lowest uid comes first.
    assert_eq!(uid_of(e), want[0].0);
    assert!(e["connectCode"].as_str().unwrap().starts_with("P#"));
    assert_eq!(e["setsPlayed"].as_u64().unwrap(), e["wins"].as_u64().unwrap() + e["losses"].as_u64().unwrap());

    // Pages of 7: 7 + 7 + 7 + 4, positions 1..=25 strictly increasing across the pages, ties
    // ordered by uid.
    let (entries, pages) = all_pages(&stack, 7).await;
    assert_eq!(pages, 4);
    let got: Vec<(Uuid, f64)> = entries.iter().map(|e| (uid_of(e), e["rating"].as_f64().unwrap())).collect();
    assert_eq!(got, want);
    let positions: Vec<u64> = entries.iter().map(|e| e["position"].as_u64().unwrap()).collect();
    assert_eq!(positions, (1..=25).collect::<Vec<u64>>());
    assert!(!got.iter().any(|(u, _)| [unrated_row, no_row, placing].contains(u)));
    // A page size that divides the total: the last page is full and has no `next`.
    let (entries5, pages5) = all_pages(&stack, 5).await;
    assert_eq!((entries5.len(), pages5), (25, 5));
    // limit is at least 1.
    assert_eq!(board(&stack, "?limit=0").await["entries"].as_array().unwrap().len(), 1);

    // `from`: the page starts at that position, whatever pages came before it; `next` carries on
    // from there; past the end is an empty page with the total; 0 is the top. A cursor or a search
    // goes before it.
    let at = |page: &Value| -> Vec<(u64, Uuid)> {
        page["entries"].as_array().unwrap().iter().map(|e| (e["position"].as_u64().unwrap(), uid_of(e))).collect()
    };
    let rows =
        |range: std::ops::Range<usize>| -> Vec<(u64, Uuid)> { range.map(|i| (i as u64 + 1, want[i].0)).collect() };
    let deep = board(&stack, "?limit=7&from=12").await;
    assert_eq!(at(&deep), rows(11..18));
    assert_eq!(deep["total"], 25);
    let next = deep["next"].as_str().unwrap();
    assert_eq!(at(&board(&stack, &format!("?limit=7&after={next}")).await), rows(18..25));
    assert_eq!(at(&board(&stack, &format!("?limit=7&from=2&after={next}")).await), rows(18..25));
    let end = board(&stack, "?limit=7&from=22").await;
    assert_eq!(at(&end), rows(21..25));
    assert!(end["next"].is_null());
    let past = board(&stack, "?from=26").await;
    assert!(past["entries"].as_array().unwrap().is_empty() && past["next"].is_null(), "{past}");
    assert_eq!(past["total"], 25);
    assert_eq!(at(&board(&stack, "?limit=3&from=0").await), rows(0..3));
    assert_eq!(board(&stack, "?q=player24&from=20").await["entries"].as_array().unwrap().len(), 1);

    // `/user/{uid}` places every player the same way.
    for (i, (uid, _)) in want.iter().enumerate().step_by(4) {
        let (_, u) = stack.get(&format!("/user/{uid}?additionalFields=chatMessages,rank"), None).await;
        assert_eq!(u["rank"]["position"], i as u64 + 1, "{u}");
        assert_eq!(u["rank"]["rankedPlayers"], 25);
        // And gives the leaderboard's set record.
        assert_eq!((&u["rank"]["wins"], &u["rank"]["losses"]), (&entries[i]["wins"], &entries[i]["losses"]), "{u}");
    }
    for uid in [unrated_row, no_row, placing] {
        let (_, u) = stack.get(&format!("/user/{uid}"), None).await;
        assert!(u["rank"]["position"].is_null(), "{u}");
        assert_eq!(u["rank"]["rankedPlayers"], 25);
        // The existing fields are still there.
        assert_eq!(u["rank"]["ratingUpdateCount"], if uid == placing { placed - 1 } else { 0 });
        assert!(u["rank"]["ratingOrdinal"].is_number());
        // The record shows while placing too (`rated` splits the sets half and half).
        let n = if uid == placing { placed as u64 - 1 } else { 0 };
        let (w, l) = (n / 2, n - n / 2);
        assert_eq!((u["rank"]["wins"].as_u64(), u["rank"]["losses"].as_u64()), (Some(w), Some(l)), "{u}");
    }

    // The cursor stays put while ratings change: after page 1, the 20th player jumps to the
    // top and the 2nd drops to the bottom. Page 2 continues right after page 1's last row
    // (rating, uid), so nothing is skipped or repeated relative to that row, and its positions
    // are those of the new order.
    let p1 = board(&stack, "?limit=7").await;
    let cursor = p1["next"].as_str().unwrap().to_string();
    let last = (uid_of(&p1["entries"][6]), p1["entries"][6]["rating"].as_f64().unwrap());
    let (jumper, dropper) = (want[19].0, want[1].0);
    sqlx::query("UPDATE ratings SET rating = 2500 WHERE uid = $1").bind(jumper).execute(&stack.pool).await.unwrap();
    sqlx::query("UPDATE ratings SET rating = 900 WHERE uid = $1").bind(dropper).execute(&stack.pool).await.unwrap();
    let now = expected_order(&stack.pool).await;
    let after: Vec<(usize, Uuid)> = now
        .iter()
        .enumerate()
        .filter(|(_, (u, r))| *r < last.1 || (*r == last.1 && *u > last.0))
        .map(|(i, (u, _))| (i, *u))
        .take(7)
        .collect();
    let p2 = board(&stack, &format!("?limit=7&after={cursor}")).await;
    let p2_rows: Vec<(usize, Uuid)> = p2["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["position"].as_u64().unwrap() as usize - 1, uid_of(e)))
        .collect();
    assert_eq!(p2_rows, after);
    assert!(!p2_rows.iter().any(|(_, u)| *u == jumper));
    // The jumper is now ahead of the cursor, the dropper behind: one each way, so page 2 still
    // starts at position 8.
    assert_eq!(p2_rows[0].0, 7);
    // The same cursor again: the same page.
    assert_eq!(board(&stack, &format!("?limit=7&after={cursor}")).await["entries"], p2["entries"]);

    // Bad cursors.
    for bad in ["nope", "aDE6eA", &cursor[..cursor.len() - 3]] {
        let (st, body) = stack.get(&format!("/v1/ranked/leaderboard?after={bad}"), None).await;
        assert_eq!(st, 400, "{bad}: {body}");
        assert_eq!(body["error"]["code"], "invalid_cursor");
    }
    stack.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leaderboard_search_by_name_or_code() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let placed = PLACEMENT_SETS as i32;
    // player0..player11 (codes P#0..P#11), 1700 down by 10; player12, still placing; and a name
    // with LIKE's wildcards in it.
    for n in 0..12 {
        rated(&stack.pool, n, Some(1700.0 - n as f64 * 10.0), placed).await;
    }
    rated(&stack.pool, 12, Some(2000.0), placed - 1).await;
    let odd = rated(&stack.pool, 13, Some(1000.0), placed).await;
    sqlx::query("UPDATE users SET display_name = 'Mr_100%' WHERE uid = $1")
        .bind(odd)
        .execute(&stack.pool)
        .await
        .unwrap();
    let want = expected_order(&stack.pool).await;
    let position_of = |uid: Uuid| want.iter().position(|(u, _)| *u == uid).unwrap() as u64 + 1;
    let names = |page: &Value| -> Vec<String> {
        page["entries"].as_array().unwrap().iter().map(|e| e["displayName"].as_str().unwrap().to_string()).collect()
    };

    // "PLAYER1" (any case): player1, player10, player11 in leaderboard order, each with its
    // position on the whole board; the placing player12 is not there. `total` is everyone.
    let page = board(&stack, "?q=PLAYER1").await;
    assert_eq!(names(&page), ["player1", "player10", "player11"]);
    assert_eq!(page["total"], 13);
    for e in page["entries"].as_array().unwrap() {
        assert_eq!(e["position"].as_u64().unwrap(), position_of(uid_of(e)), "{e}");
    }
    assert_eq!(page["entries"][1]["position"], 11);
    // Pages of a search: the cursor carries on within the matches.
    let p1 = board(&stack, "?q=player1&limit=2").await;
    assert_eq!(names(&p1), ["player1", "player10"]);
    let next = p1["next"].as_str().unwrap();
    let p2 = board(&stack, &format!("?q=player1&limit=2&after={next}")).await;
    assert_eq!(names(&p2), ["player11"]);
    assert!(p2["next"].is_null());
    assert_eq!(p2["entries"][0]["position"], 12);
    // The connect code, with its '#' (encoded), and spaces around it trimmed.
    assert_eq!(names(&board(&stack, "?q=%20p%237%20").await), ["player7"]);
    // `%` and `_` are plain characters, not LIKE wildcards.
    assert_eq!(names(&board(&stack, "?q=r_1").await), ["Mr_100%"]);
    assert!(names(&board(&stack, "?q=y_r").await).is_empty(), "as a wildcard, y_r matches every playerN");
    assert_eq!(names(&board(&stack, "?q=100%25").await), ["Mr_100%"]);
    assert_eq!(names(&board(&stack, "?q=%25").await), ["Mr_100%"]);
    // No match: an empty page; an empty or blank q is the whole board.
    let none = board(&stack, "?q=nobody").await;
    assert!(none["entries"].as_array().unwrap().is_empty() && none["next"].is_null(), "{none}");
    assert_eq!(board(&stack, "?q=%20%20").await["entries"].as_array().unwrap().len(), 13);
    assert_eq!(board(&stack, "?q=").await["entries"].as_array().unwrap().len(), 13);
    stack.shutdown().await;
}

/// A rated set's rating change for `uid`, `hours` ago: the rating after it and the rated sets
/// before it.
async fn rating_event(pool: &PgPool, uid: Uuid, rating_after: f64, sets_before: i32, hours: f64) {
    let id = format!("lb-{}", Uuid::new_v4());
    sqlx::query("INSERT INTO mm_matches (match_id, mode, players, is_host, status) VALUES ($1, 0, $2, $3, 'COMPLETE')")
        .bind(&id)
        .bind(vec![uid])
        .bind(uid)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO rating_events (uid, match_id, score, rating_before, rating_after, opponent_rating, k,
                                    sets_before, created_at)
         VALUES ($1, $2, 1, $3, $3, 1500, 32, $4, now() - make_interval(secs => $5))",
    )
    .bind(uid)
    .bind(&id)
    .bind(rating_after)
    .bind(sets_before)
    .bind(hours * 3600.0)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leaderboard_position_change_over_a_day() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let placed = PLACEMENT_SETS as i32;
    // A day ago (25 h): a 1600, b 1500, c 1400, e 1300 placed; d one set short.
    // Since (1 h ago): c climbed to 1700, d placed at 1550; a, b and e did not play.
    let a = rated(&stack.pool, 0, Some(1600.0), placed).await;
    let b = rated(&stack.pool, 1, Some(1500.0), placed).await;
    let c = rated(&stack.pool, 2, Some(1700.0), placed + 1).await;
    let d = rated(&stack.pool, 3, Some(1550.0), placed).await;
    let e = rated(&stack.pool, 4, Some(1300.0), placed).await;
    for (uid, rating) in [(a, 1600.0), (b, 1500.0), (c, 1400.0), (e, 1300.0)] {
        rating_event(&stack.pool, uid, rating, placed - 1, 25.0).await;
    }
    rating_event(&stack.pool, d, 1450.0, placed - 2, 25.0).await;
    rating_event(&stack.pool, c, 1700.0, placed, 1.0).await;
    rating_event(&stack.pool, d, 1550.0, placed - 1, 1.0).await;

    // Was a1 b2 c3 e4, now c1 a2 d3 b4 e5; pages of 2 count the same.
    let mut got = vec![];
    let mut after = String::new();
    loop {
        let page = board(&stack, &format!("?limit=2{after}")).await;
        for x in page["entries"].as_array().unwrap() {
            got.push((uid_of(x), x["position"].as_u64().unwrap(), x["positionChange"].as_i64()));
        }
        match page["next"].as_str() {
            Some(n) => after = format!("&after={n}"),
            None => break,
        }
    }
    assert_eq!(
        got,
        vec![(c, 1, Some(2)), (a, 2, Some(-1)), (d, 3, None), (b, 4, Some(-2)), (e, 5, Some(-1))],
        "a {a} b {b} c {c} d {d} e {e}"
    );
    assert!(board(&stack, "").await["entries"][2]["positionChange"].is_null(), "placed since: null, not absent");
    // changes=false (the website): the same rows and positions, no moves; changes=true is the default.
    let without = board(&stack, "?changes=false").await;
    let rows: Vec<_> = without["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| (uid_of(x), x["position"].as_u64().unwrap(), x["positionChange"].as_i64()))
        .collect();
    assert_eq!(rows, vec![(c, 1, None), (a, 2, None), (d, 3, None), (b, 4, None), (e, 5, None)]);
    assert_eq!(board(&stack, "?changes=true").await["entries"][0]["positionChange"], 2);
    stack.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leaderboard_and_history_are_rate_limited() {
    let stack = Stack::start(StackOptions { rate_limits: true, trust_proxy_headers: true, ..Default::default() })
        .await
        .unwrap();
    let get = |ip: String| {
        let req = stack.http.get(stack.url("/v1/ranked/leaderboard")).header("x-forwarded-for", ip);
        async move {
            let resp = req.send().await.unwrap();
            (
                resp.status().as_u16(),
                resp.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<u64>().ok()),
            )
        }
    };
    // 30 a minute per IP.
    for _ in 0..30 {
        assert_eq!(get("203.0.113.5".into()).await.0, 200);
    }
    let (st, retry) = get("203.0.113.5".into()).await;
    assert_eq!(st, 429);
    assert!(retry.is_some_and(|s| (1..=60).contains(&s)), "{retry:?}");
    assert_eq!(get("203.0.113.6".into()).await.0, 200);
    // An IPv6 /64 is one client.
    for i in 0..30 {
        assert_eq!(get(format!("2001:db8:5:6::{:x}", i + 1)).await.0, 200);
    }
    assert_eq!(get("2001:db8:5:6:ffff::1".into()).await.0, 429);
    assert_eq!(get("2001:db8:5:7::1".into()).await.0, 200);

    // Match history: 60 a minute per account.
    let (session, _) = stack.create_player("rl@example.test", "rl", "RL").await;
    for _ in 0..60 {
        assert_eq!(stack.get("/v1/me/matches", Some(&session)).await.0, 200);
    }
    let (st, body) = stack.get("/v1/me/matches", Some(&session)).await;
    assert_eq!(st, 429, "{body}");
    assert_eq!(body["error"]["code"], "rate_limited");
    stack.shutdown().await;
}

// ---------------------------------------------------------------- history

async fn players(stack: &Stack, names: &[&str]) -> Vec<(String, UserJson)> {
    let mut v = vec![];
    for n in names {
        v.push(stack.create_player(&format!("{n}@example.test"), n, &n[..2]).await);
    }
    v
}

fn uuid(u: &UserJson) -> Uuid {
    Uuid::parse_str(&u.uid).unwrap()
}

/// A match as mm records it, made `minutes` after `t0`.
async fn mm_match(stack: &Stack, mode: i16, a: &UserJson, b: &UserJson, t0: DateTime<Utc>, minutes: i64) -> String {
    let kind = ["ranked", "unranked", "direct"][mode as usize];
    let id = format!("mode.{kind}-test-{minutes}-{}", Uuid::new_v4().simple());
    let p = [uuid(a), uuid(b)];
    common::db::insert_match(&stack.pool, &id, mode, &p, p[0], &[], "other", None).await.unwrap();
    sqlx::query("UPDATE mm_matches SET created_at = $2 WHERE match_id = $1")
        .bind(&id)
        .bind(t0 + Duration::minutes(minutes))
        .execute(&stack.pool)
        .await
        .unwrap();
    id
}

async fn report(stack: &Stack, by: &UserJson, id: &str, game: u32, winner: Option<&UserJson>) -> (u16, Value) {
    stack
        .post(
            "/v1/ranked/report-game",
            None,
            json!({
                "uid": by.uid, "playKey": by.play_key, "matchId": id, "gameIndex": game,
                "winner": winner.map(|w| w.uid.clone()), "stageId": 31, "durationFrames": 9000,
                "players": [{"uid": by.uid, "characterId": 9, "stocksRemaining": 2, "damage": 40.5}],
            }),
        )
        .await
}

async fn ok_report(stack: &Stack, by: &UserJson, id: &str, game: u32, winner: Option<&UserJson>) -> Value {
    let (st, body) = report(stack, by, id, game, winner).await;
    assert_eq!(st, 200, "{body}");
    body
}

async fn history(stack: &Stack, session: &str, query: &str) -> Value {
    let (st, body) = stack.get(&format!("/v1/me/matches{query}"), Some(session)).await;
    assert_eq!(st, 200, "{query}: {body}");
    body
}

fn ids(page: &Value) -> Vec<String> {
    page["matches"].as_array().unwrap().iter().map(|m| m["matchId"].as_str().unwrap().to_string()).collect()
}

fn item<'a>(page: &'a Value, id: &str) -> &'a Value {
    page["matches"].as_array().unwrap().iter().find(|m| m["matchId"] == id).unwrap()
}

fn player<'a>(m: &'a Value, u: &UserJson) -> &'a Value {
    m["players"].as_array().unwrap().iter().find(|p| p["uid"] == u.uid.as_str()).unwrap()
}

async fn rating_events(pool: &PgPool, id: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM rating_events WHERE match_id = $1").bind(id).fetch_one(pool).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn match_history_and_unrated_reports() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let u = players(&stack, &["hana", "ivan", "jules"]).await;
    let (sa, a) = (&u[0].0, &u[0].1);
    let (sb, b) = (&u[1].0, &u[1].1);
    let c = &u[2].1;
    let t0 = Utc::now() - Duration::minutes(20);

    // 1. Ranked, a wins 2-0.
    let m1 = mm_match(&stack, 0, a, b, t0, 1).await;
    for g in 1..=2 {
        ok_report(&stack, a, &m1, g, Some(a)).await;
        ok_report(&stack, b, &m1, g, Some(a)).await;
    }
    // 2. Ranked, b leaves before any game: b loses rating, a wins the set.
    let m2 = mm_match(&stack, 0, a, b, t0, 2).await;
    let (st, s) = stack
        .post(
            "/v1/ranked/report-leave",
            None,
            json!({"uid": b.uid, "playKey": b.play_key, "matchId": m2, "kind": "left"}),
        )
        .await;
    assert_eq!((st, s["status"].as_str()), (200, Some("ABANDONED")), "{s}");
    // Two new players' first set: K 200 counted by the opponent's uncertainty (about ±68).
    let swing = updated(DEFAULT_RATING, 0.0, DEFAULT_RATING, 0.0, 1.0) - DEFAULT_RATING;
    let (rating_a, rating_b) = (DEFAULT_RATING + swing, DEFAULT_RATING - swing);

    // 3. Unranked: agreed, lone, drawn, disagreeing and a late (game 15) report.
    let m3 = mm_match(&stack, 1, a, b, t0, 3).await;
    let s = ok_report(&stack, a, &m3, 1, Some(a)).await;
    assert_eq!(s["status"], "ASSIGNED");
    assert_eq!(s["wins"], json!([1, 0]));
    assert!(s["rating"].is_null() && s["winner"].is_null());
    ok_report(&stack, b, &m3, 1, Some(a)).await;
    ok_report(&stack, b, &m3, 2, Some(b)).await;
    ok_report(&stack, a, &m3, 3, None).await;
    ok_report(&stack, a, &m3, 4, Some(a)).await;
    ok_report(&stack, b, &m3, 4, Some(b)).await;
    ok_report(&stack, a, &m3, 15, Some(a)).await;
    let s = ok_report(&stack, b, &m3, 15, Some(a)).await;
    assert_eq!(s["status"], "ASSIGNED");
    assert_eq!(s["players"], json!([a.uid, b.uid]));
    assert_eq!(s["wins"], json!([2, 1]));
    // Same checks as Ranked: idempotent, another winner refused, strangers, bad winners and
    // indexes; leave reports and the result endpoint stay Ranked-only.
    assert_eq!(report(&stack, a, &m3, 1, Some(a)).await.0, 200);
    assert_eq!(report(&stack, a, &m3, 1, Some(b)).await.0, 409);
    assert_eq!(report(&stack, c, &m3, 5, Some(c)).await.0, 404);
    assert_eq!(report(&stack, a, &m3, 5, Some(c)).await.0, 400);
    assert_eq!(report(&stack, a, &m3, 0, Some(a)).await.0, 400);
    assert_eq!(report(&stack, a, &m3, 1000, Some(a)).await.0, 400);
    let mut forged = a.clone();
    forged.play_key = b.play_key.clone();
    assert_eq!(report(&stack, &forged, &m3, 5, Some(a)).await.0, 401);
    let (st, _) = stack
        .post(
            "/v1/ranked/report-leave",
            None,
            json!({"uid": a.uid, "playKey": a.play_key, "matchId": m3, "kind": "left"}),
        )
        .await;
    assert_eq!(st, 404);
    assert_eq!(stack.get(&format!("/v1/ranked/result?matchId={m3}&uid={}", a.uid), None).await.0, 404);

    // 4. Direct, a vs c, one game reported by c only.
    let m4 = mm_match(&stack, 2, a, c, t0, 4).await;
    let s = ok_report(&stack, c, &m4, 1, Some(a)).await;
    assert_eq!(s["wins"], json!([1, 0]));
    // 5. Unranked with no report (a failed connect): not in the history.
    let m5 = mm_match(&stack, 1, a, b, t0, 5).await;
    // 6. Ranked that went silent (ORPHANED, nobody rated, no report): not in the history.
    let m6 = mm_match(&stack, 0, a, b, t0, 6).await;
    sqlx::query("UPDATE mm_matches SET status = 'ORPHANED', ended_at = now() WHERE match_id = $1")
        .bind(&m6)
        .execute(&stack.pool)
        .await
        .unwrap();
    // 6b. Ranked, b cancelled before the stage select (bug report #37), then a's "opponent left":
    // nobody rated, not in the history.
    let m9 = mm_match(&stack, 0, a, b, t0, 9).await;
    let (st, s) = stack
        .post(
            "/v1/ranked/report-leave",
            None,
            json!({"uid": b.uid, "playKey": b.play_key, "matchId": m9, "kind": "left", "beforeStageSelect": true}),
        )
        .await;
    assert_eq!((st, s["status"].as_str()), (200, Some("TERMINATED")), "{s}");
    let (st, _) = stack
        .post(
            "/v1/ranked/report-leave",
            None,
            json!({"uid": a.uid, "playKey": a.play_key, "matchId": m9, "kind": "opponent_left"}),
        )
        .await;
    assert_eq!(st, 200);
    assert_eq!(rating_events(&stack.pool, &m9).await, 0);
    // 7. Ranked, in progress after one game.
    let m7 = mm_match(&stack, 0, b, a, t0, 7).await;
    ok_report(&stack, a, &m7, 1, Some(b)).await;
    ok_report(&stack, b, &m7, 1, Some(b)).await;
    // 8. b vs c: not a's.
    let m8 = mm_match(&stack, 1, b, c, t0, 8).await;
    ok_report(&stack, b, &m8, 1, Some(c)).await;

    // Unranked and Direct reports were never rated, and the sweep leaves them alone.
    for id in [&m3, &m4, &m8] {
        assert_eq!(rating_events(&stack.pool, id).await, 0);
        let status: String = sqlx::query_scalar("SELECT status FROM mm_matches WHERE match_id = $1")
            .bind(id)
            .fetch_one(&stack.pool)
            .await
            .unwrap();
        assert_eq!(status, "ASSIGNED");
    }
    assert_eq!(
        accounts::ranked::sweep(&stack.pool, Utc::now() + Duration::hours(2), Default::default()).await.unwrap(),
        1
    );
    // a and b are still placing (two rated sets each): not on the leaderboard, and their rating
    // changes are hidden in the history (the launcher shows ????).
    for u in [a, b] {
        let (_, pu) = stack.get(&format!("/user/{}", u.uid), None).await;
        assert!(pu["rank"]["position"].is_null(), "{pu}");
        assert_eq!(pu["rank"]["rankedPlayers"], 0);
    }
    assert_eq!(board(&stack, "").await["total"], 0);
    let placing = history(&stack, sa, "").await;
    for (m, u) in [(&m1, a), (&m1, b), (&m2, a), (&m2, b)] {
        let p = player(item(&placing, m), u);
        assert!(p["ratingBefore"].is_null() && p["ratingAfter"].is_null() && p["ratingChange"].is_null(), "{p}");
        assert_eq!(p["ratingHidden"], true, "{p}");
    }
    // Not rated at all: nothing to hide.
    assert_eq!(player(item(&placing, &m3), a)["ratingHidden"], false);
    // Both place.
    sqlx::query("UPDATE ratings SET sets_played = sets_played + $1 WHERE uid = ANY($2)")
        .bind(PLACEMENT_SETS as i32)
        .bind([uuid(a), uuid(b)])
        .execute(&stack.pool)
        .await
        .unwrap();
    let (_, uc) = stack.get(&format!("/user/{}", c.uid), None).await;
    assert_eq!(uc["rank"]["ratingUpdateCount"], 0);
    assert!(uc["rank"]["position"].is_null());
    assert_eq!(uc["rank"]["rankedPlayers"], 2);
    // The sweep closed m7 as ORPHANED after its stale time; it stays in the history (a game
    // was reported). Positions: a first, b second.
    let (_, ua) = stack.get(&format!("/user/{}", a.uid), None).await;
    assert_eq!((ua["rank"]["position"].as_u64(), ua["rank"]["rankedPlayers"].as_u64()), (Some(1), Some(2)));
    let (_, ub) = stack.get(&format!("/user/{}", b.uid), None).await;
    assert_eq!(ub["rank"]["position"], 2);

    // a's history, newest first.
    let all = history(&stack, sa, "").await;
    assert_eq!(ids(&all), vec![m7.clone(), m4.clone(), m3.clone(), m2.clone(), m1.clone()]);
    assert!(all["next"].is_null());
    assert!(!ids(&all).contains(&m5) && !ids(&all).contains(&m6) && !ids(&all).contains(&m8));
    assert!(!ids(&all).contains(&m9));

    let r1 = item(&all, &m1);
    assert_eq!((r1["mode"].as_str(), r1["ranked"].as_bool()), (Some("ranked"), Some(true)));
    assert_eq!(r1["status"], "COMPLETE");
    assert_eq!(r1["winner"], a.uid.as_str());
    assert!(r1["endReason"].is_null());
    let created = DateTime::parse_from_rfc3339(r1["createdAt"].as_str().unwrap()).unwrap();
    assert!((created.with_timezone(&Utc) - (t0 + Duration::minutes(1))).num_milliseconds().abs() < 1);
    let (pa, pb) = (player(r1, a), player(r1, b));
    assert_eq!((pa["wins"].as_u64(), pb["wins"].as_u64()), (Some(2), Some(0)));
    assert_eq!(pa["displayName"], "hana");
    assert_eq!(pa["connectCode"], a.connect_code.as_str());
    assert!(close(pa["ratingBefore"].as_f64().unwrap(), DEFAULT_RATING));
    assert!(close(pa["ratingAfter"].as_f64().unwrap(), rating_a));
    assert!(close(pa["ratingChange"].as_f64().unwrap(), swing));
    assert!(close(pb["ratingChange"].as_f64().unwrap(), -swing));
    assert_eq!((pa["ratingHidden"].as_bool(), pb["ratingHidden"].as_bool()), (Some(false), Some(false)));

    let r2 = item(&all, &m2);
    assert_eq!(r2["status"], "ABANDONED");
    assert_eq!(r2["winner"], a.uid.as_str());
    assert!(r2["endReason"].as_str().unwrap().starts_with("abandoned by"), "{r2}");
    let (pa, pb) = (player(r2, a), player(r2, b));
    assert_eq!((pa["wins"].as_u64(), pb["wins"].as_u64()), (Some(0), Some(0)));
    assert!(close(pa["ratingBefore"].as_f64().unwrap(), rating_a));
    // Each counted the first set, against a new player, as about 0.46 sets' worth.
    let first = set_weight(DEFAULT_RATING, DEFAULT_RATING, 0.0);
    let want = updated(rating_a, first, rating_b, first, 1.0) - rating_a;
    assert!(close(pa["ratingChange"].as_f64().unwrap(), want), "{pa}");
    assert!(close(pb["ratingBefore"].as_f64().unwrap(), rating_b));
    let want = updated(rating_b, first, rating_a, first, 0.0) - rating_b;
    assert!(close(pb["ratingChange"].as_f64().unwrap(), want), "{pb}");

    let r3 = item(&all, &m3);
    assert_eq!((r3["mode"].as_str(), r3["ranked"].as_bool()), (Some("unranked"), Some(false)));
    assert_eq!(r3["status"], "ASSIGNED");
    assert!(r3["winner"].is_null() && r3["endReason"].is_null());
    assert_eq!((player(r3, a)["wins"].as_u64(), player(r3, b)["wins"].as_u64()), (Some(2), Some(1)));
    assert!(player(r3, a)["ratingBefore"].is_null() && player(r3, a)["ratingAfter"].is_null());

    let r4 = item(&all, &m4);
    assert_eq!((r4["mode"].as_str(), r4["ranked"].as_bool()), (Some("direct"), Some(false)));
    assert_eq!((player(r4, a)["wins"].as_u64(), player(r4, c)["wins"].as_u64()), (Some(1), Some(0)));
    assert_eq!(player(r4, c)["displayName"], "jules");

    let r7 = item(&all, &m7);
    assert_eq!(r7["status"], "ORPHANED");
    assert_eq!(r7["players"][0]["uid"], b.uid.as_str(), "the players in mm's order");
    assert_eq!((player(r7, b)["wins"].as_u64(), player(r7, a)["wins"].as_u64()), (Some(1), Some(0)));
    assert!(player(r7, a)["ratingChange"].is_null());

    // Filters: ranked; unranked means Unranked and Direct.
    assert_eq!(ids(&history(&stack, sa, "?mode=ranked").await), vec![m7.clone(), m2.clone(), m1.clone()]);
    assert_eq!(ids(&history(&stack, sa, "?mode=unranked").await), vec![m4.clone(), m3.clone()]);
    assert_eq!(ids(&history(&stack, sa, "?mode=all").await), ids(&all));
    // b's own history.
    assert_eq!(ids(&history(&stack, sb, "").await), vec![m8.clone(), m7.clone(), m3.clone(), m2.clone(), m1.clone()]);

    // Pages of 2, and a match made after page 1 does not move page 2.
    let p1 = history(&stack, sa, "?limit=2").await;
    assert_eq!(ids(&p1), vec![m7.clone(), m4.clone()]);
    let cursor = p1["next"].as_str().unwrap().to_string();
    let newer = mm_match(&stack, 1, a, b, t0, 9).await;
    ok_report(&stack, a, &newer, 1, Some(a)).await;
    let p2 = history(&stack, sa, &format!("?limit=2&before={cursor}")).await;
    assert_eq!(ids(&p2), vec![m3.clone(), m2.clone()]);
    let p3 = history(&stack, sa, &format!("?limit=2&before={}", p2["next"].as_str().unwrap())).await;
    assert_eq!(ids(&p3), vec![m1.clone()]);
    assert!(p3["next"].is_null());
    assert_eq!(ids(&history(&stack, sa, "?limit=1").await), vec![newer]);
    let ranked_p1 = history(&stack, sa, "?mode=ranked&limit=1").await;
    let ranked_p2 =
        history(&stack, sa, &format!("?mode=ranked&limit=2&before={}", ranked_p1["next"].as_str().unwrap())).await;
    assert_eq!(ids(&ranked_p2), vec![m2.clone(), m1.clone()]);
    assert!(ranked_p2["next"].is_null());

    // Session auth, bad parameters.
    assert_eq!(stack.get("/v1/me/matches", None).await.0, 401);
    assert_eq!(stack.get("/v1/me/matches", Some("nope")).await.0, 401);
    let (st, body) = stack.get("/v1/me/matches?mode=teams", Some(sa)).await;
    assert_eq!((st, body["error"]["code"].as_str()), (400, Some("invalid_mode")));
    let (st, body) = stack.get("/v1/me/matches?before=xyz", Some(sa)).await;
    assert_eq!((st, body["error"]["code"].as_str()), (400, Some("invalid_cursor")));
    // A leaderboard cursor is not a history cursor.
    let lb = board(&stack, "?limit=1").await;
    let (st, _) = stack.get(&format!("/v1/me/matches?before={}", lb["next"].as_str().unwrap()), Some(sa)).await;
    assert_eq!(st, 400);
    stack.shutdown().await;
}

// ---------------------------------------------------------------- friends' leaderboard, history with a player

/// Gives an account a ratings row.
async fn set_rating(pool: &PgPool, u: &UserJson, rating: f64, sets: i32) {
    sqlx::query("INSERT INTO ratings (uid, rating, sets_played, wins, losses) VALUES ($1, $2, $3, $3, 0)")
        .bind(uuid(u))
        .bind(rating)
        .bind(sets)
        .execute(pool)
        .await
        .unwrap();
}

async fn befriend(stack: &Stack, sa: &str, sb: &str, a: &UserJson, b: &UserJson) {
    let (st, v) = stack.post("/v1/friends/requests", Some(sa), json!({"to": b.connect_code})).await;
    assert_eq!(st, 200, "{v}");
    let (st, v) = stack.post(&format!("/v1/friends/requests/{}/accept", a.uid), Some(sb), json!({})).await;
    assert_eq!(st, 200, "{v}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn friends_leaderboard_has_the_caller_and_their_friends() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let u = players(&stack, &["kira", "lena", "milo", "nora", "otto"]).await;
    let (sk, k) = (&u[0].0, &u[0].1);
    let placed = PLACEMENT_SETS as i32;
    // kira 1500, lena (a friend) 1700, milo (a friend still placing), nora (not a friend) 1600,
    // otto (a friend who never played Ranked).
    set_rating(&stack.pool, k, 1500.0, placed).await;
    set_rating(&stack.pool, &u[1].1, 1700.0, placed + 3).await;
    set_rating(&stack.pool, &u[2].1, 1800.0, placed - 1).await;
    set_rating(&stack.pool, &u[3].1, 1600.0, placed).await;
    for i in [1, 2, 4] {
        befriend(&stack, sk, &u[i].0, k, &u[i].1).await;
    }

    let (st, body) = stack.get("/v1/me/friends/leaderboard", None).await;
    assert_eq!(st, 401, "{body}");
    let (st, body) = stack.get("/v1/me/friends/leaderboard", Some(sk)).await;
    assert_eq!(st, 200, "{body}");
    let rows: Vec<(String, u64)> = body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["displayName"].as_str().unwrap().to_string(), e["position"].as_u64().unwrap()))
        .collect();
    // Best first, with their places on the whole leaderboard (nora is 2nd there).
    assert_eq!(rows, vec![("lena".to_string(), 1), ("kira".to_string(), 3)]);
    assert_eq!((body["next"].clone(), body["total"].clone()), (Value::Null, json!(2)));
    // The same row as the whole leaderboard's.
    let whole = board(&stack, "").await;
    assert_eq!(body["entries"][0], whole["entries"][0]);
    // A player without friends: their own row.
    let (_, body) = stack.get("/v1/me/friends/leaderboard", Some(&u[3].0)).await;
    assert_eq!(body["entries"].as_array().unwrap().len(), 1);
    assert_eq!(body["entries"][0]["position"], 2);
    stack.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn match_history_with_one_opponent() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let u = players(&stack, &["pia", "quin", "rosa"]).await;
    let (sa, a) = (&u[0].0, &u[0].1);
    let (b, c) = (&u[1].1, &u[2].1);
    let t0 = Utc::now() - Duration::minutes(30);
    // a-b Unranked, a-c Unranked, a-b Direct, b-c Unranked (not a's).
    let m1 = mm_match(&stack, 1, a, b, t0, 1).await;
    let m2 = mm_match(&stack, 1, a, c, t0, 2).await;
    let m3 = mm_match(&stack, 2, a, b, t0, 3).await;
    let m4 = mm_match(&stack, 1, b, c, t0, 4).await;
    for (id, by) in [(&m1, a), (&m2, a), (&m3, a), (&m4, b)] {
        ok_report(&stack, by, id, 1, Some(by)).await;
    }
    assert_eq!(ids(&history(&stack, sa, "").await), vec![m3.clone(), m2.clone(), m1.clone()]);
    assert_eq!(ids(&history(&stack, sa, &format!("?opponent={}", b.uid)).await), vec![m3.clone(), m1.clone()]);
    assert_eq!(ids(&history(&stack, sa, &format!("?opponent={}", c.uid)).await), vec![m2.clone()]);
    // With the mode filter and pages.
    let p = history(&stack, sa, &format!("?opponent={}&mode=all&limit=1", b.uid)).await;
    assert_eq!(ids(&p), vec![m3.clone()]);
    let next = p["next"].as_str().unwrap().to_string();
    let p = history(&stack, sa, &format!("?opponent={}&limit=1&before={next}", b.uid)).await;
    assert_eq!((ids(&p), p["next"].clone()), (vec![m1.clone()], Value::Null));
    // Unranked and Direct are one filter ("unranked"); a and b played no Ranked set.
    assert_eq!(ids(&history(&stack, sa, &format!("?opponent={}&mode=unranked", b.uid)).await).len(), 2);
    assert!(ids(&history(&stack, sa, &format!("?opponent={}&mode=ranked", b.uid)).await).is_empty());
    // Someone a never played, and nonsense.
    assert!(ids(&history(&stack, sa, &format!("?opponent={}", Uuid::new_v4())).await).is_empty());
    let (st, body) = stack.get("/v1/me/matches?opponent=bob", Some(sa)).await;
    assert_eq!((st, body["error"]["code"].as_str()), (400, Some("invalid_opponent")), "{body}");
    // Several players: the matches every one of them played in (a never played b and c at once).
    assert!(ids(&history(&stack, sa, &format!("?opponent={},{}", b.uid, c.uid)).await).is_empty());
    assert_eq!(ids(&history(&stack, sa, &format!("?opponent={},{}", b.uid, b.uid)).await).len(), 2);
    // Matches by id (the character filter): a's own of them alone, with the other filters and the pages.
    let q = format!("?matches={m1},{m2},{m4},nope");
    assert_eq!(ids(&history(&stack, sa, &q).await), vec![m2.clone(), m1.clone()]);
    assert_eq!(ids(&history(&stack, sa, &format!("{q}&opponent={}", b.uid)).await), vec![m1.clone()]);
    let p = history(&stack, sa, &format!("{q}&limit=1")).await;
    let next = p["next"].as_str().unwrap().to_string();
    assert_eq!(ids(&history(&stack, sa, &format!("{q}&limit=1&before={next}")).await), vec![m1.clone()]);
    assert!(ids(&history(&stack, sa, "?matches=").await).is_empty());
    let (st, body) = stack.get(&format!("/v1/me/matches?matches={}", ["m"; 51].join(",")), Some(sa)).await;
    assert_eq!((st, body["error"]["code"].as_str()), (400, Some("invalid_matches")), "{body}");
    // The filter's suggestions: who a played, the most recent first, by name or code.
    let (st, body) = stack.get("/v1/me/opponents", Some(sa)).await;
    assert_eq!(st, 200, "{body}");
    let names: Vec<&str> = body["players"].as_array().unwrap().iter().map(|p| p["displayName"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["quin", "rosa"]);
    let (_, body) = stack.get("/v1/me/opponents?q=ROS", Some(sa)).await;
    let names: Vec<&str> = body["players"].as_array().unwrap().iter().map(|p| p["displayName"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["rosa"]);
    assert_eq!(body["players"][0]["connectCode"], c.connect_code.as_str());
    stack.shutdown().await;
}

/// A room's game as mm records it (mode 3), made `minutes` after `t0`: the players on `ports`,
/// `teams` for a team battle.
async fn room_match(
    stack: &Stack,
    room_mode: &str,
    ps: &[&UserJson],
    ports: &[i16],
    teams: Option<&[i16]>,
    t0: DateTime<Utc>,
    minutes: i64,
) -> String {
    let id = format!("mode.room-ABCD-test-{minutes}-{}", Uuid::new_v4().simple());
    let uids: Vec<Uuid> = ps.iter().map(|u| uuid(u)).collect();
    let room = common::db::MatchRoom {
        code: "ABCD".into(),
        tournament: None,
        mode: room_mode.into(),
        ports: ports.to_vec(),
        teams: teams.map(<[i16]>::to_vec),
        // The 1v1s play a published ruleset (room-rules.md E).
        ruleset: (room_mode == "1v1").then(|| common::db::MatchRuleset {
            code: "BCDFGH".into(),
            name: "Weekly".into(),
            version: 3,
            hash: "ab".repeat(32),
        }),
        set: None,
    };
    common::db::insert_match(&stack.pool, &id, 3, &uids, uids[0], &[], "other", Some(&room)).await.unwrap();
    sqlx::query("UPDATE mm_matches SET created_at = $2 WHERE match_id = $1")
        .bind(&id)
        .bind(t0 + Duration::minutes(minutes))
        .execute(&stack.pool)
        .await
        .unwrap();
    id
}

/// A room game's report as Dolphin sends it: every player's place (None: left the game).
async fn room_report(stack: &Stack, by: &UserJson, id: &str, places: &[(&UserJson, Option<u32>)]) -> Value {
    let winner = places.iter().find(|(_, p)| *p == Some(1)).map(|(u, _)| u.uid.clone());
    let players: Vec<Value> = places
        .iter()
        .enumerate()
        .map(|(i, (u, place))| match place {
            Some(p) => json!({"uid": u.uid, "port": i + 1, "characterId": 9, "stocksRemaining": 1,
                              "damage": 10.0, "place": p, "team": 255}),
            None => json!({"uid": u.uid, "port": i + 1, "left": true}),
        })
        .collect();
    let (st, body) = stack
        .post(
            "/v1/ranked/report-game",
            None,
            json!({"uid": by.uid, "playKey": by.play_key, "matchId": id, "gameIndex": 1, "winner": winner,
                   "stageId": 31, "durationFrames": 9000, "players": players}),
        )
        .await;
    assert_eq!(st, 200, "{body}");
    body
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn room_games_in_the_history() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let u = players(&stack, &["kira", "lena", "milo", "nora", "otto"]).await;
    let s0 = &u[0].0;
    let (a, b, c, d, e) = (&u[0].1, &u[1].1, &u[2].1, &u[3].1, &u[4].1);
    let t0 = Utc::now() - Duration::minutes(20);

    // 1. A free-for-all of four: c first, a second, d third, b left during the game. Three
    //    reports agree; d's disagrees and is outvoted.
    let m1 = room_match(&stack, "ffa", &[a, b, c, d], &[1, 2, 3, 4], None, t0, 1).await;
    let ffa = [(a, Some(2)), (b, None), (c, Some(1)), (d, Some(3))];
    let s = room_report(&stack, a, &m1, &ffa).await;
    assert_eq!(s["status"], "ASSIGNED");
    assert_eq!(s["wins"], json!([0, 0, 1, 0]), "every player's wins, by winner");
    room_report(&stack, b, &m1, &ffa).await;
    room_report(&stack, c, &m1, &ffa).await;
    room_report(&stack, d, &m1, &[(a, Some(1)), (b, None), (c, Some(2)), (d, Some(3))]).await;
    // 2. Teams 2v2 on slots 1-4 (red a and c, blue b and d): blue wins.
    let m2 = room_match(&stack, "teams", &[a, b, c, d], &[1, 2, 3, 4], Some(&[0, 1, 0, 1]), t0, 2).await;
    let teams = [(a, Some(2)), (b, Some(1)), (c, Some(2)), (d, Some(1))];
    for by in [a, b, c, d] {
        room_report(&stack, by, &m2, &teams).await;
    }
    // 3. A room 1v1 on slots 1 and 3, reported by a only: a wins.
    let m3 = room_match(&stack, "1v1", &[a, e], &[1, 3], None, t0, 3).await;
    room_report(&stack, a, &m3, &[(a, Some(1)), (e, Some(2))]).await;
    // ... as game 1 of a Bo3 room set (bug report #387: Match history shows a set as one row).
    sqlx::query("UPDATE mm_matches SET room_set_id = $1, room_set_best_of = 3 WHERE match_id = $1")
        .bind(&m3)
        .execute(&stack.pool)
        .await
        .unwrap();
    // 4. A free-for-all of three whose two reports disagree: no places.
    let m4 = room_match(&stack, "ffa", &[a, b, e], &[1, 2, 3], None, t0, 4).await;
    room_report(&stack, a, &m4, &[(a, Some(1)), (b, Some(2)), (e, Some(3))]).await;
    room_report(&stack, b, &m4, &[(a, Some(2)), (b, Some(1)), (e, Some(3))]).await;
    // 5. A room game whose players never connected: no report, not in the history.
    let m5 = room_match(&stack, "ffa", &[a, b, c], &[1, 2, 3], None, t0, 5).await;
    // 6. An Unranked match, for the filters.
    let m6 = mm_match(&stack, 1, a, b, t0, 6).await;
    ok_report(&stack, a, &m6, 1, Some(a)).await;
    // A stranger cannot report a room game.
    let (st, _) = report(&stack, e, &m1, 1, Some(e)).await;
    assert_eq!(st, 404);

    // Games 3 and 4 were tournament sets' (mm records the set's key with the game): 3 of a
    // tournament that is there, 4 of one that is gone.
    let (st, made) = stack.post("/v1/tournaments", Some(s0), json!({"name": "Catfight 2"})).await;
    assert_eq!(st, 201, "{made}");
    let tournament = made["code"].as_str().unwrap().to_string();
    for (id, key) in [(&m3, format!("{tournament}/1/5")), (&m4, "ZZZZZZ/2/0".to_string())] {
        sqlx::query("UPDATE mm_matches SET tournament = $2 WHERE match_id = $1")
            .bind(id)
            .bind(key)
            .execute(&stack.pool)
            .await
            .unwrap();
    }

    let all = history(&stack, s0, "").await;
    assert_eq!(ids(&all), vec![m6.clone(), m4.clone(), m3.clone(), m2.clone(), m1.clone()]);
    assert!(!ids(&all).contains(&m5));
    // The sets of tournaments are a list of their own, and not among the rooms' games.
    assert_eq!(ids(&history(&stack, s0, "?mode=rooms").await), vec![m2.clone(), m1.clone()]);
    assert_eq!(ids(&history(&stack, s0, "?mode=tournaments").await), vec![m4.clone(), m3.clone()]);
    assert_eq!(ids(&history(&stack, s0, "?mode=unranked").await), vec![m6.clone()]);
    assert!(ids(&history(&stack, s0, "?mode=ranked").await).is_empty());
    assert!(item(&all, &m6)["room"].is_null());
    assert!(player(item(&all, &m6), a)["place"].is_null() && player(item(&all, &m6), a)["port"].is_null());
    // By id, a game of a room set brings the set's other games.
    sqlx::query("UPDATE mm_matches SET room_set_id = $1, room_set_best_of = 3 WHERE match_id = $2")
        .bind(&m3)
        .bind(&m4)
        .execute(&stack.pool)
        .await
        .unwrap();
    let found = history(&stack, s0, &format!("?matches={m4},{m1}")).await;
    assert_eq!(ids(&found), vec![m4.clone(), m3.clone(), m1.clone()]);


    let r1 = item(&all, &m1);
    assert_eq!((r1["mode"].as_str(), r1["ranked"].as_bool()), (Some("room"), Some(false)));
    assert_eq!(r1["room"], json!({"code": "ABCD", "mode": "ffa", "ruleset": null}));
    assert_eq!(r1["status"], "ASSIGNED");
    let got: Vec<(Value, Value, Value, Value)> = [a, b, c, d]
        .iter()
        .map(|u| {
            let p = player(r1, u);
            (p["port"].clone(), p["place"].clone(), p["wins"].clone(), p["team"].clone())
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (json!(1), json!(2), json!(0), Value::Null),
            (json!(2), Value::Null, json!(0), Value::Null),
            (json!(3), json!(1), json!(1), Value::Null),
            (json!(4), json!(3), json!(0), Value::Null),
        ]
    );

    let r2 = item(&all, &m2);
    assert_eq!(r2["room"]["mode"], "teams");
    let got: Vec<(Value, Value, Value)> = [a, b, c, d]
        .iter()
        .map(|u| (player(r2, u)["team"].clone(), player(r2, u)["place"].clone(), player(r2, u)["wins"].clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            (json!(0), json!(2), json!(0)),
            (json!(1), json!(1), json!(1)),
            (json!(0), json!(2), json!(0)),
            (json!(1), json!(1), json!(1))
        ]
    );

    let r3 = item(&all, &m3);
    assert_eq!(r3["room"]["mode"], "1v1");
    // A tournament set's game says whose it was; other rooms' games have no such key.
    assert_eq!(
        r3["room"]["tournament"],
        json!({"code": tournament, "name": "Catfight 2", "event": 1, "eventName": "Singles", "set": 5})
    );
    assert_eq!(
        item(&all, &m4)["room"]["tournament"],
        json!({"code": "ZZZZZZ", "name": "", "event": 2, "eventName": "", "set": 0})
    );
    assert_eq!(
        (r3["room"]["ruleset"]["code"].as_str(), r3["room"]["ruleset"]["name"].as_str()),
        (Some("BCDFGH"), Some("Weekly"))
    );
    assert_eq!(r3["room"]["ruleset"]["version"], 3);
    assert_eq!(r3["room"]["set"], json!({"id": m3, "bestOf": 3}));
    assert!(r3["room"]["ruleset"]["link"].as_str().unwrap().ends_with("/r/BCDFGH"));
    assert_eq!((player(r3, a)["port"].as_u64(), player(r3, e)["port"].as_u64()), (Some(1), Some(3)));
    assert_eq!((player(r3, a)["wins"].as_u64(), player(r3, e)["wins"].as_u64()), (Some(1), Some(0)));
    assert_eq!((player(r3, a)["place"].as_u64(), player(r3, e)["place"].as_u64()), (Some(1), Some(2)));

    let r4 = item(&all, &m4);
    for u in [a, b, e] {
        assert!(player(r4, u)["place"].is_null(), "split reports place nobody");
        assert_eq!(player(r4, u)["wins"], 0);
    }
    // Nothing about a room game is rated.
    for id in [&m1, &m2, &m3, &m4] {
        assert_eq!(rating_events(&stack.pool, id).await, 0);
    }
    stack.shutdown().await;
}
