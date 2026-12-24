//! `admin stats` against a fresh database, with searches written by mm's own
//! `record_queue_search`, and a stand-in for mm's status listener. Runs the real `admin`
//! executable.

use common::db::{self, QueueSearchRecord};
use common::rooms::{MmStatus, QueueCounts};

async fn run(url: &str, args: &[&str]) -> (bool, String) {
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_admin"))
        .args(args)
        .current_dir(std::env::temp_dir())
        .env("DATABASE_URL", url)
        .output()
        .await
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

/// A Project+ search of `mode` that ended `end_secs` after 03:00 UTC yesterday.
async fn search(pool: &sqlx::PgPool, uid: uuid::Uuid, mode: &'static str, waited_s: u32, matched: bool, end_secs: i32) {
    search_in(pool, "", uid, mode, waited_s, matched, end_secs).await
}

/// [`search`] in the game `game` (mm's id of a build; its own ladder).
async fn search_in(
    pool: &sqlx::PgPool,
    game: &str,
    uid: uuid::Uuid,
    mode: &'static str,
    waited_s: u32,
    matched: bool,
    end_secs: i32,
) {
    let r = QueueSearchRecord {
        uid,
        mode,
        waited_ms: waited_s * 1000,
        matched,
        requeue: false,
        game: game.to_string(),
        ladder: game.to_string(),
        area: "",
    };
    db::record_queue_search(pool, &r).await.unwrap();
    sqlx::query(
        "UPDATE queue_searches
            SET ended_at = (date_trunc('day', now() AT TIME ZONE 'UTC') - interval '1 day' + interval '3 hours'
                            + make_interval(secs => $1)) AT TIME ZONE 'UTC'
          WHERE id = (SELECT max(id) FROM queue_searches)",
    )
    .bind(end_secs as f64)
    .execute(pool)
    .await
    .unwrap();
}

/// The table's line for an hour of the day (UTC).
fn hour_line(text: &str, h: u32) -> String {
    let h = format!("{h:02} ");
    text.lines().find(|l| l.len() > 3 && l[1..].starts_with(&h)).unwrap_or_else(|| panic!("no {h}: {text}")).to_string()
}

#[tokio::test]
async fn counts_and_estimated_waits() {
    let (pool, name) = e2e::fresh_db().await.expect("postgres (see server/README.md)");
    let url = e2e::db_url(&name).await.unwrap();

    // mm's status listener.
    let status = MmStatus {
        online: 40,
        queues: QueueCounts { unranked: 3, ranked: 1, twos: 0 },
        playing: QueueCounts { unranked: 14, ranked: 6, twos: 4 },
        ..Default::default()
    };
    let app = axum::Router::new().route("/status", axum::routing::get(move || async move { axum::Json(status) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mm = format!("http://{}/status", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let (ok, text) = run(&url, &["stats", "--mm-status-url", &mm]).await;
    assert!(ok, "{text}");
    assert!(text.contains(" 40 online"), "{text}");
    assert!(text.contains("  Unranked     3 in queue    14 in game"), "{text}");
    assert!(text.contains("  Ranked       1 in queue     6 in game"), "{text}");
    assert!(text.contains("  2v2          0 in queue     4 in game"), "{text}");
    assert!(text.contains("last 14 days, 0 searches"), "{text}");

    // Unranked at 03 UTC: matched after 10, 20, 30 and 40 s; one given up after 50 s; and one
    // whose first match failed its connect (matched after 25 s, searched again 9 s later and
    // matched 15 s after that): one search of 49 s.
    let one = uuid::Uuid::new_v4;
    for (w, end) in [(10, 600), (20, 700), (30, 800), (40, 900)] {
        search(&pool, one(), "unranked", w, true, end).await;
    }
    search(&pool, one(), "unranked", 50, false, 1000).await;
    let retry = one();
    search(&pool, retry, "unranked", 25, true, 1100).await;
    search(&pool, retry, "unranked", 15, true, 1124).await;
    // Ranked at 03: too few searches for an estimate.
    search(&pool, one(), "ranked", 30, true, 600).await;
    // Cobalt at 03: five long Unranked searches of its own, none of them in P+'s numbers.
    for end in [600, 700, 800, 900, 1000] {
        search_in(&pool, "cobalt-1.34", one(), "unranked", 300, true, end).await;
    }

    let (ok, text) = run(&url, &["stats", "--days", "7", "--mm-status-url", &mm]).await;
    assert!(ok, "{text}");
    // Recorded since yesterday 03:09 (the first search): searches a day over the day or two since.
    assert!(text.contains("pplus: estimated wait by hour of day, last 7 days, recorded since "), "{text}");
    assert!(text.contains(" 03:09 UTC, 7 searches"), "{text}");
    assert!(text.contains("searches by game, last 7 days: pplus 7, cobalt-1.34 5"), "{text}");
    // Half matched by 30 s, 3 in 4 by 49 s (the given-up one still waiting at 50 s); Ranked: too
    // few for an estimate; 03 UTC is 22 at UTC-5.
    let line = hour_line(&text, 3);
    assert!(line.contains("     22 | ") && line.contains("   0:30   0:49|"), "{line}");
    assert!(line.ends_with("      -      -|   0.0      -      -"), "{line}");
    assert!(hour_line(&text, 4).contains("|   0.0      -      -|"), "{text}");

    // Cobalt's own table: its five searches, 5:00 each.
    let (ok, text) = run(&url, &["stats", "--days", "7", "--game", "cobalt-1.34", "--mm-status-url", &mm]).await;
    assert!(ok, "{text}");
    assert!(text.contains("cobalt-1.34: estimated wait by hour of day") && text.contains(", 5 searches"), "{text}");
    assert!(hour_line(&text, 3).contains("   5:00   5:00|"), "{text}");

    // accounts' `queueEta` (GET /v1/rooms) reads the same rows the same way, P+'s alone: at 03 UTC
    // Unranked's is the median, 30 s (Cobalt's 5:00s left out); Ranked's null (under 5 searches);
    // at 04 neither has any.
    let cache = accounts::queue_stats::EtaCache::default();
    cache.refresh(&pool).await.unwrap();
    let at = |h: u32| {
        use chrono::TimeZone;
        cache.now(&uuid::Uuid::nil(), chrono::Utc.with_ymd_and_hms(2026, 11, 14, h, 30, 0).unwrap()).unwrap()
    };
    assert_eq!(at(3), common::rooms::QueueEta { unranked: Some(30), ranked: None });
    assert_eq!(at(4), common::rooms::QueueEta { unranked: None, ranked: None });

    // A player's area is their newest search's that has one, and their older searches count for it.
    for (area, id) in [("eu", "min"), ("oceania", "max")] {
        let q = format!(
            "UPDATE queue_searches SET area = $1 WHERE id = (SELECT {id}(id) FROM queue_searches WHERE uid = $2)"
        );
        sqlx::query(&q).bind(area).bind(retry).execute(&pool).await.unwrap();
    }
    let areas = accounts::queue_stats::player_areas(&pool, 14).await.unwrap();
    assert_eq!(areas, [(retry, "oceania".to_string())].into());

    // mm not answering: the estimates still come.
    let (ok, text) = run(&url, &["stats", "--offset", "1", "--mm-status-url", "http://127.0.0.1:9/status"]).await;
    assert!(ok, "{text}");
    assert!(text.contains("mm's counts: not available"), "{text}");
    assert!(hour_line(&text, 3).contains("     04 |"), "{text}");

    pool.close().await;
    e2e::drop_db(&name).await;
}
