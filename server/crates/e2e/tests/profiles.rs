//! End-to-end: player profiles (docs/design/profiles.md). `GET /v1/profiles/<id>` by uid and by
//! connect code (as the page address writes it and as typed), a placing player's hidden rating,
//! banned and unknown accounts; the `/profile/<code>` web page (its link preview tags, the
//! redirects to its one address, the 404 page); and the rank beside each name in the match
//! history, as it was when the match was made.

use chrono::{Duration, Utc};
use common::ranked::PLACEMENT_SETS;
use e2e::{Stack, StackOptions, UserJson};
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

fn uuid(u: &UserJson) -> Uuid {
    Uuid::parse_str(&u.uid).unwrap()
}

/// Sets the player's stored standing (the profile reads `ratings`).
async fn set_rating(pool: &PgPool, uid: Uuid, rating: f64, sets: i32, rank: Option<i16>) {
    sqlx::query(
        "INSERT INTO ratings (uid, rating, sets_played, wins, losses, rank) VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (uid, game) DO UPDATE SET rating = $2, sets_played = $3, wins = $4, losses = $5, rank = $6",
    )
    .bind(uid)
    .bind(rating)
    .bind(sets)
    .bind(sets - sets / 3)
    .bind(sets / 3)
    .bind(rank)
    .execute(pool)
    .await
    .unwrap();
}

async fn profile(stack: &Stack, id: &str) -> (u16, Value) {
    stack.get(&format!("/v1/profiles/{id}"), None).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn profiles_by_uid_and_code_and_their_page() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (_, a) = stack.create_player("prof-a@example.test", "Sonder<Meaning>", "SOND").await;
    let (_, b) = stack.create_player("prof-b@example.test", "newbie", "NEWB").await;
    let (_, c) = stack.create_player("prof-c@example.test", "banned one", "BANN").await;
    let placed = PLACEMENT_SETS as i32;
    // a: Gold 2 (rank index 7), placed; b: placing, 2 sets.
    set_rating(&stack.pool, uuid(&a), 1523.44, placed + 4, Some(7)).await;
    set_rating(&stack.pool, uuid(&b), 1460.0, 2, None).await;
    sqlx::query("UPDATE users SET banned_until = now() + interval '1 day' WHERE uid = $1")
        .bind(uuid(&c))
        .execute(&stack.pool)
        .await
        .unwrap();
    let slug = a.connect_code.replace('#', "-").to_lowercase();

    // The same profile by uid, by the page's address, by the code as typed (any case, '#' encoded).
    let (st, by_uid) = profile(&stack, &a.uid).await;
    assert_eq!(st, 200, "{by_uid}");
    for id in [slug.clone(), slug.to_uppercase(), a.connect_code.replace('#', "%23").to_lowercase()] {
        let (st, p) = profile(&stack, &id).await;
        assert_eq!((st, &p), (200, &by_uid), "{id}");
    }
    assert_eq!(by_uid["displayName"], "Sonder<Meaning>");
    assert_eq!(by_uid["connectCode"], a.connect_code);
    assert_eq!(by_uid["link"].as_str().unwrap(), stack.url(&format!("/profile/{slug}")));
    let r = &by_uid["ranked"];
    assert_eq!(r["rank"], json!({"tier": "gold", "division": 2}));
    assert!((r["rating"].as_f64().unwrap() - 1523.44).abs() < 1e-9);
    assert_eq!((r["setsPlayed"].as_u64(), r["setsToPlace"].as_u64()), (Some(placed as u64 + 4), Some(0)));
    assert_eq!((r["wins"].as_u64(), r["losses"].as_u64()), (Some(6), Some(3)));
    assert_eq!((r["position"].as_u64(), r["rankedPlayers"].as_u64()), (Some(1), Some(1)));

    // Placing: no rating, rank or position.
    let (st, p) = profile(&stack, &b.uid).await;
    assert_eq!(st, 200);
    let r = &p["ranked"];
    assert!(r["rating"].is_null() && r["rank"].is_null() && r["position"].is_null(), "{p}");
    assert_eq!(r["setsToPlace"].as_u64(), Some(PLACEMENT_SETS as u64 - 2));

    // Banned, unknown, and not an address at all.
    let banned_slug = c.connect_code.replace('#', "-");
    for id in [c.uid.as_str(), banned_slug.as_str(), "zzzz-9999", &Uuid::new_v4().to_string(), "not a code"] {
        assert_eq!(profile(&stack, id).await.0, 404, "{id}");
    }

    // The web page, without following redirects.
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let resp = http.get(stack.url(&format!("/profile/{slug}"))).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    assert!(resp.headers()["content-type"].to_str().unwrap().starts_with("text/html"));
    assert!(resp.headers()["content-security-policy"].to_str().unwrap().contains("default-src 'none'"));
    let html = resp.text().await.unwrap();
    assert!(html.contains("<h1 class=\"name\">Sonder&lt;Meaning&gt;</h1>"), "{html}");
    assert!(
        html.contains(&format!("<meta property=\"og:title\" content=\"Sonder&lt;Meaning&gt; ({})\">", a.connect_code))
    );
    assert!(html.contains("content=\"Gold 2 · Rating 1523.4 · #1 of 1 · 6W-3L\""), "{html}");
    assert!(html.contains("/assets/ranks/gold-2.png"));
    // Other spellings of the address go to the one address; unknown and banned ones are 404 pages.
    for other in [slug.to_uppercase(), a.uid.clone(), a.connect_code.replace('#', "-0")] {
        let resp = http.get(stack.url(&format!("/profile/{other}"))).send().await.unwrap();
        assert_eq!(resp.status().as_u16(), 308, "{other}");
        assert_eq!(resp.headers()["location"], format!("/profile/{slug}").as_str(), "{other}");
    }
    for missing in ["zzzz-9999", banned_slug.to_lowercase().as_str(), "x"] {
        let resp = http.get(stack.url(&format!("/profile/{missing}"))).send().await.unwrap();
        assert_eq!(resp.status().as_u16(), 404, "{missing}");
        assert!(resp.text().await.unwrap().contains("noindex"));
    }
    stack.shutdown().await;
}

/// A rating change for `uid` at `at`, leaving them at `rank_after` (a `common::ranked::Rank`
/// index; None while placing).
async fn rating_event(pool: &PgPool, uid: Uuid, at: chrono::DateTime<Utc>, rank_after: Option<i16>) {
    let id = format!("prof-{}", Uuid::new_v4());
    sqlx::query("INSERT INTO mm_matches (match_id, mode, players, is_host, status) VALUES ($1, 0, $2, $3, 'COMPLETE')")
        .bind(&id)
        .bind(vec![uid])
        .bind(uid)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO rating_events (uid, match_id, score, rating_before, rating_after, opponent_rating, k,
                                    sets_before, created_at, rank_after)
         VALUES ($1, $2, 1, 1400, 1450, 1400, 32, 10, $3, $4)",
    )
    .bind(uid)
    .bind(&id)
    .bind(at)
    .bind(rank_after)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_profile_shows_the_highest_rank_held_when_it_is_above_the_rank() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (_, a) = stack.create_player("peak-a@example.test", "alpha", "ALPH").await;
    let placed = PLACEMENT_SETS as i32;
    let t0 = Utc::now() - Duration::hours(3);
    let peak = |p: &Value| p["ranked"]["peakRank"].clone();
    // Placing: none.
    rating_event(&stack.pool, uuid(&a), t0, None).await;
    set_rating(&stack.pool, uuid(&a), 1400.0, 1, None).await;
    assert!(peak(&profile(&stack, &a.uid).await.1).is_null());
    // Placed at Diamond 3, the highest: nothing above the rank.
    rating_event(&stack.pool, uuid(&a), t0 + Duration::minutes(1), Some(12)).await;
    set_rating(&stack.pool, uuid(&a), 1640.0, placed, Some(12)).await;
    assert!(peak(&profile(&stack, &a.uid).await.1).is_null());
    // Down to Gold 1: the first placement counts.
    rating_event(&stack.pool, uuid(&a), t0 + Duration::minutes(2), Some(8)).await;
    set_rating(&stack.pool, uuid(&a), 1418.2, placed + 9, Some(8)).await;
    let (_, p) = profile(&stack, &a.uid).await;
    assert_eq!(p["ranked"]["rank"], json!({"tier": "gold", "division": 1}));
    assert_eq!(peak(&p), json!({"tier": "diamond", "division": 3}));
    // Another game's Ranked has its own.
    let (_, other) = stack.get(&format!("/v1/profiles/{}?game=vbrawl-v4", a.uid), None).await;
    assert!(peak(&other).is_null(), "{other}");
    stack.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn match_history_shows_each_players_rank_then() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (sa, a) = stack.create_player("hist-a@example.test", "alpha", "ALPH").await;
    let (_, b) = stack.create_player("hist-b@example.test", "bravo", "BRAV").await;
    let t0 = Utc::now() - Duration::hours(3);
    // a: Silver 1 two hours before the first match, Diamond 3 between the two; b never ranked.
    rating_event(&stack.pool, uuid(&a), t0 - Duration::hours(2), Some(5)).await;
    rating_event(&stack.pool, uuid(&a), t0 + Duration::minutes(30), Some(12)).await;
    let mut ids = vec![];
    for minutes in [0, 60] {
        let id = format!("mode.unranked-prof-{minutes}-{}", Uuid::new_v4().simple());
        let p = [uuid(&a), uuid(&b)];
        common::db::insert_match(&stack.pool, &id, 1, &p, p[0], &[], "other", None).await.unwrap();
        sqlx::query("UPDATE mm_matches SET created_at = $2 WHERE match_id = $1")
            .bind(&id)
            .bind(t0 + Duration::minutes(minutes))
            .execute(&stack.pool)
            .await
            .unwrap();
        let (st, body) = stack
            .post(
                "/v1/ranked/report-game",
                None,
                json!({
                    "uid": a.uid, "playKey": a.play_key, "matchId": id, "gameIndex": 1,
                    "winner": a.uid, "stageId": 31, "durationFrames": 9000,
                    "players": [{"uid": a.uid, "characterId": 9, "stocksRemaining": 2, "damage": 40.5}],
                }),
            )
            .await;
        assert_eq!(st, 200, "{body}");
        ids.push(id);
    }
    let (st, page) = stack.get("/v1/me/matches?mode=unranked", Some(&sa)).await;
    assert_eq!(st, 200, "{page}");
    let rank_of = |id: &str, u: &UserJson| -> Value {
        let m = page["matches"].as_array().unwrap().iter().find(|m| m["matchId"] == id).unwrap();
        m["players"].as_array().unwrap().iter().find(|p| p["uid"] == u.uid.as_str()).unwrap()["rank"].clone()
    };
    assert_eq!(rank_of(&ids[0], &a), json!({"tier": "silver", "division": 1}));
    assert_eq!(rank_of(&ids[1], &a), json!({"tier": "diamond", "division": 3}));
    assert!(rank_of(&ids[0], &b).is_null() && rank_of(&ids[1], &b).is_null());
    stack.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn players_set_their_mains_country_and_socials() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (session, a) = stack.create_player("edit-a@example.test", "editor", "EDIT").await;
    // Nothing set: empty lists, no country.
    let (st, p) = profile(&stack, &a.uid).await;
    assert_eq!(st, 200);
    assert_eq!((&p["mains"], &p["country"], &p["socials"]), (&json!([]), &Value::Null, &json!([])));

    // Everything at once: mains in order (the primary first), a country in any case, socials as
    // usernames, @names and links. A typed Twitch handle is kept but never shown: only a connected
    // Twitch account is (docs/design/twitch-live.md, tests/twitch.rs).
    let body = json!({
        "mains": ["marth", "random", "sheik"],
        "country": "GB-ENG",
        "socials": {"twitch": "https://www.twitch.tv/SarahKitty/", "discord": "SarahKittyy", "youtube": "@sarah"},
    });
    let (st, p) = stack.put("/v1/me/profile", Some(&session), body).await;
    assert_eq!(st, 200, "{p}");
    assert_eq!(p["mains"], json!(["marth", "random", "sheik"]));
    assert_eq!(p["country"], "gb-eng");
    assert_eq!(
        p["socials"],
        json!([
            {"platform": "discord", "handle": "sarahkittyy", "display": "sarahkittyy", "url": null, "unverified": true},
            {"platform": "youtube", "handle": "@sarah", "display": "@sarah", "url": "https://youtube.com/@sarah"},
        ])
    );
    assert_eq!(profile(&stack, &a.uid).await.1, p, "the public profile has the same");
    assert_eq!(stack.get("/v1/me/twitch", Some(&session)).await.1["handle"], "sarahkitty", "the hint to connect");

    // A field left out stays; null clears the country; a blank social removes it.
    let (st, p) = stack.put("/v1/me/profile", Some(&session), json!({"mains": ["fox"]})).await;
    assert_eq!(st, 200, "{p}");
    assert_eq!((p["mains"].clone(), p["country"].clone()), (json!(["fox"]), json!("gb-eng")));
    assert_eq!(p["socials"].as_array().unwrap().len(), 2);
    let (st, p) = stack
        .put("/v1/me/profile", Some(&session), json!({"country": null, "socials": {"discord": "", "youtube": null}}))
        .await;
    assert_eq!(st, 200, "{p}");
    assert!(p["country"].is_null());
    assert_eq!(p["socials"], json!([]));

    // Refused, with a message for the player, and nothing changed.
    for bad in [
        json!({"mains": ["marth", "giga_bowser"]}),
        json!({"mains": ["marth", "marth"]}),
        json!({"country": "zz"}),
        json!({"socials": {"twitch": "https://evil.example/x"}}),
        json!({"socials": {"myspace": "tom"}}),
    ] {
        let (st, body) = stack.put("/v1/me/profile", Some(&session), bad.clone()).await;
        assert_eq!((st, body["error"]["code"].as_str()), (400, Some("invalid_profile")), "{bad}: {body}");
        assert!(!body["error"]["message"].as_str().unwrap().is_empty());
    }
    let too_many: Vec<&str> = common::profile::CHARACTERS.iter().map(|(k, _)| *k).collect();
    assert_eq!(stack.put("/v1/me/profile", Some(&session), json!({"mains": too_many})).await.0, 400);
    assert_eq!(profile(&stack, &a.uid).await.1["mains"], json!(["fox"]));
    assert_eq!(stack.put("/v1/me/profile", None, json!({"mains": []})).await.0, 401);

    // The web page shows them.
    let slug = a.connect_code.replace('#', "-").to_lowercase();
    let html = stack.http.get(stack.url(&format!("/profile/{slug}"))).send().await.unwrap().text().await.unwrap();
    assert!(html.contains("<li class=\"main primary\" title=\"Primary\">Fox</li>"), "{html}");
    assert!(!html.contains("twitch.tv"), "a typed Twitch handle is never shown");
    stack.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_leaderboard_shows_flags_and_mains_players_show_next_to_their_name() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (session, a) = stack.create_player("tags-a@example.test", "tagged", "TAGS").await;
    let (_, b) = stack.create_player("tags-b@example.test", "plain", "PLAN").await;
    let placed = PLACEMENT_SETS as i32;
    set_rating(&stack.pool, uuid(&a), 1600.0, placed, Some(9)).await;
    set_rating(&stack.pool, uuid(&b), 1500.0, placed, Some(8)).await;
    let body = json!({"mains": ["random", "fox"], "country": "us"});
    let (st, p) = stack.put("/v1/me/profile", Some(&session), body).await;
    assert_eq!(st, 200, "{p}");
    assert_eq!((&p["showCountry"], &p["showMain"]), (&json!(true), &json!(true)), "on until turned off");
    let entry = |page: &Value, u: &UserJson| -> Value {
        page["entries"].as_array().unwrap().iter().find(|e| e["uid"] == u.uid.as_str()).unwrap().clone()
    };
    let board = || async { stack.get("/v1/ranked/leaderboard", None).await.1 };
    let page = board().await;
    assert_eq!((&entry(&page, &a)["country"], &entry(&page, &a)["main"]), (&json!("us"), &json!("random")));
    let other = entry(&page, &b);
    assert!(other.get("country").is_none() && other.get("main").is_none(), "{other}");

    // Each one hidden on its own; the profile keeps both.
    stack.put("/v1/me/profile", Some(&session), json!({"showMain": false})).await;
    let e = entry(&board().await, &a);
    assert_eq!((&e["country"], e.get("main")), (&json!("us"), None), "{e}");
    let (_, p) = stack.put("/v1/me/profile", Some(&session), json!({"showCountry": false, "showMain": true})).await;
    let e = entry(&board().await, &a);
    assert_eq!((e.get("country"), &e["main"]), (None, &json!("random")), "{e}");
    assert_eq!((&p["country"], &p["mains"][0], &p["showCountry"]), (&json!("us"), &json!("random"), &json!(false)));
    stack.shutdown().await;
}

/// The game a profile shows first (docs/design/profiles.md §11): Project+ until the player picks
/// another in edit mode; `primaryRanked` is that game's standing whatever game the profile was asked
/// for, and `ranked` stays the one asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_primary_game_is_pplus_until_picked_and_its_standing_comes_with_every_profile() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (session, a) = stack.create_player("prim-a@example.test", "primary", "PRIM").await;
    let placed = PLACEMENT_SETS as i32;
    // Gold 2 (rank index 7) on P+, Diamond 3 (index 12) on Brawl's ladder.
    set_rating(&stack.pool, uuid(&a), 1523.0, placed + 4, Some(7)).await;
    sqlx::query(
        "INSERT INTO ratings (uid, game, rating, sets_played, wins, losses, rank) VALUES ($1, 'vbrawl-v4', 1641, $2, 7, 2, 12)",
    )
    .bind(uuid(&a))
    .bind(placed + 4)
    .execute(&stack.pool)
    .await
    .unwrap();

    let (st, p) = profile(&stack, &a.uid).await;
    assert_eq!(st, 200, "{p}");
    assert_eq!(p["primaryGame"], "", "Project+ until picked");
    assert_eq!(p["primaryRanked"], p["ranked"]);
    assert_eq!(p["ranked"]["rank"], json!({"tier": "gold", "division": 2}));

    let (st, p) = stack.put("/v1/me/profile", Some(&session), json!({"primaryGame": "vbrawl-v4"})).await;
    assert_eq!(st, 200, "{p}");
    assert_eq!(p["primaryGame"], "vbrawl-v4");
    assert_eq!(p["ranked"]["rank"], json!({"tier": "gold", "division": 2}), "the answer is P+'s, as the PUT's always was");
    assert_eq!(p["primaryRanked"]["rank"], json!({"tier": "diamond", "division": 3}));
    assert!((p["primaryRanked"]["rating"].as_f64().unwrap() - 1641.0).abs() < 1e-9);

    // Asked for P+ (the launcher's hover card, the dialog), or for the picked game.
    let (_, p) = profile(&stack, &a.uid).await;
    assert_eq!((&p["primaryGame"], &p["primaryRanked"]["rank"]["tier"]), (&json!("vbrawl-v4"), &json!("diamond")));
    assert_eq!(p["ranked"]["rank"]["tier"], "gold");
    let (_, p) = profile(&stack, &format!("{}?game=vbrawl-v4", a.uid)).await;
    assert_eq!(p["primaryRanked"], p["ranked"]);
    assert_eq!(p["ranked"]["rank"]["tier"], "diamond");
    // A game the player never played Ranked: no rank in it.
    let (_, p) = stack.put("/v1/me/profile", Some(&session), json!({"primaryGame": "rex-0.5"})).await;
    assert_eq!((&p["primaryGame"], &p["primaryRanked"]["rank"], &p["primaryRanked"]["setsPlayed"]), (&json!("rex-0.5"), &Value::Null, &json!(0)));

    // Project+ again, by the launcher's id of it or by none; a malformed game is refused and changes nothing.
    let (_, p) = stack.put("/v1/me/profile", Some(&session), json!({"primaryGame": "pplus"})).await;
    assert_eq!(p["primaryGame"], "");
    stack.put("/v1/me/profile", Some(&session), json!({"primaryGame": "cobalt-1.34"})).await;
    let (st, err) = stack.put("/v1/me/profile", Some(&session), json!({"primaryGame": "Not A Game!"})).await;
    assert_eq!(st, 400, "{err}");
    let (_, p) = profile(&stack, &a.uid).await;
    assert_eq!(p["primaryGame"], "cobalt-1.34");
    // Other edits leave it.
    let (_, p) = stack.put("/v1/me/profile", Some(&session), json!({"country": "se"})).await;
    assert_eq!(p["primaryGame"], "cobalt-1.34");
    let (_, p) = stack.put("/v1/me/profile", Some(&session), json!({"primaryGame": ""})).await;
    assert_eq!(p["primaryGame"], "");
    stack.shutdown().await;
}

/// A PNG `common::badges::check_png` takes (a header and an end; enough for the server, which
/// never decodes it). `tag` makes each one a different file.
fn png(tag: u8) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    v.extend(64u32.to_be_bytes());
    v.extend(64u32.to_be_bytes());
    v.extend([8, 6, 0, 0, 0, tag, 0, 0, 0]);
    v.extend(b"\0\0\0\0IEND\xaeB`\x82");
    v
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn admins_give_badges_and_main_icons_that_show_whatever_the_player_chose() {
    use accounts::icons;
    use common::badges::Place;
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (session, a) = stack.create_player("badge-a@example.test", "badged", "BADG").await;
    let (_, b) = stack.create_player("badge-b@example.test", "plain", "PLAI").await;
    let placed = PLACEMENT_SETS as i32;
    set_rating(&stack.pool, uuid(&a), 1600.0, placed, Some(9)).await;
    set_rating(&stack.pool, uuid(&b), 1500.0, placed, Some(8)).await;
    let pool = &stack.pool;

    let (dev, new) = icons::add_icon(pool, "dev", &png(1), "test").await.unwrap();
    assert!(new);
    assert_eq!(icons::add_icon(pool, "dev", &png(1), "test").await.unwrap(), (dev.clone(), false));
    assert!(icons::add_icon(pool, "dev2", &png(1), "test").await.is_err(), "the same file twice");
    assert!(icons::add_icon(pool, "dev", &png(2), "test").await.is_err(), "a taken name");
    assert!(icons::add_icon(pool, "Bad Name", &png(3), "test").await.is_err());
    assert!(icons::add_icon(pool, "gif", b"GIF89a", "test").await.is_err());
    let (crown, _) = icons::add_icon(pool, "crown", &png(4), "test").await.unwrap();
    let (star, _) = icons::add_icon(pool, "star", &png(5), "test").await.unwrap();

    // The file: cached for good; unknown ids and names 404.
    let resp = stack.http.get(stack.url(&format!("/v1/icons/{dev}.png"))).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()["content-type"], "image/png");
    assert!(resp.headers()["cache-control"].to_str().unwrap().contains("immutable"));
    assert_eq!(resp.bytes().await.unwrap().to_vec(), png(1));
    for bad in ["00000000000000000000.png", "dev.png", &format!("{dev}.gif"), &dev] {
        let st = stack.http.get(stack.url(&format!("/v1/icons/{bad}"))).send().await.unwrap().status();
        assert_eq!(st, 404, "{bad}");
    }

    // Badges in order (a new one last, --pos moves it), places, hover text; the main icon.
    let ua = uuid(&a);
    icons::set_badge(pool, ua, &dev, Some("Dev"), None, None).await.unwrap();
    icons::set_badge(pool, ua, &crown, Some("Champion"), Some(Some(vec![Place::Profile, Place::Chat])), None)
        .await
        .unwrap();
    icons::set_badge(pool, ua, &star, None, None, Some(1)).await.unwrap();
    // Changing one keeps what isn't given (its hover text, its place).
    icons::set_badge(pool, ua, &dev, None, Some(None), None).await.unwrap();
    icons::set_main_icon(pool, ua, Some((&star, "Star"))).await.unwrap();
    let names: Vec<String> = icons::badges_of(pool, ua).await.unwrap().into_iter().map(|b| b.name).collect();
    assert_eq!(names, ["star", "dev", "crown"]);

    let want = json!([
        {"icon": star},
        {"icon": dev, "label": "Dev"},
        {"icon": crown, "label": "Champion", "places": ["profile", "chat"]},
    ]);
    let (_, p) = profile(&stack, &a.uid).await;
    assert_eq!((&p["badges"], &p["mainIcon"], &p["mainIconLabel"]), (&want, &json!(star), &json!("Star")), "{p}");
    let (_, p) = profile(&stack, &b.uid).await;
    assert_eq!((&p["badges"], &p["mainIcon"]), (&json!([]), &Value::Null), "{p}");

    // Beside the name in the lists too, even with the player's own switches off (and no main).
    stack.put("/v1/me/profile", Some(&session), json!({"showMain": false, "showCountry": false})).await;
    let page = stack.get("/v1/ranked/leaderboard", None).await.1;
    let entry = |u: &UserJson| page["entries"].as_array().unwrap().iter().find(|e| e["uid"] == u.uid.as_str()).cloned();
    let e = entry(&a).unwrap();
    assert_eq!((&e["badges"], &e["mainIcon"], e.get("main")), (&want, &json!(star), None), "{e}");
    assert_eq!(e["mainIconLabel"], "Star", "{e}");
    let e = entry(&b).unwrap();
    assert!(e.get("badges").is_none() && e.get("mainIcon").is_none(), "{e}");

    // The web page: the profile's badges before the name, the main icon after it.
    let slug = a.connect_code.replace('#', "-").to_lowercase();
    let html = stack.http.get(stack.url(&format!("/profile/{slug}"))).send().await.unwrap().text().await.unwrap();
    let h1 = html.split("<h1 class=\"name\">").nth(1).unwrap().split("</h1>").next().unwrap().to_string();
    let order: Vec<usize> =
        [&star, &dev, &crown].iter().map(|id| h1.find(&format!("/v1/icons/{id}.png")).unwrap()).collect();
    assert!(order[0] < order[1] && order[1] < order[2] && h1.contains("title=\"Champion\""), "{h1}");
    // The main icon is the first of the mains (the player has none of their own here), not by the name.
    assert!(h1.ends_with("badged"), "{h1}");
    let mains = format!(
        "<ul class=\"mains\"><li class=\"main primary main-icon\" title=\"Star (primary)\"><img src=\"/v1/icons/{star}.png\" alt=\"Star\""
    );
    assert!(html.contains(&mains), "{html}");

    // Taking them off; an icon in use is only removed with force (and leaves everyone).
    assert!(icons::remove_badge(pool, ua, &dev).await.unwrap());
    assert!(!icons::remove_badge(pool, ua, &dev).await.unwrap());
    assert!(icons::remove_icon(pool, &crown, false).await.is_err());
    assert_eq!(icons::remove_icon(pool, &star, true).await.unwrap(), vec![ua]);
    icons::set_main_icon(pool, ua, None).await.unwrap();
    let (_, p) = profile(&stack, &a.uid).await;
    assert_eq!(
        (&p["badges"], &p["mainIcon"]),
        (&json!([{"icon": crown, "label": "Champion", "places": ["profile", "chat"]}]), &Value::Null),
        "{p}"
    );
    stack.shutdown().await;
}
