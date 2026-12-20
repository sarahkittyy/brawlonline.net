//! mm's queries work as production's `pp_mm` role, with only the privileges the migrations grant
//! it (0005_mm_grants.sql and the later migrations' grants). A migration that adds something mm reads without granting it fails
//! here instead of in production ("Matchmaking unavailable", 2026-10-09).

use common::db;
use common::ranked::DEFAULT_RATING;
use e2e::{Stack, StackOptions};
use sqlx::postgres::PgPoolOptions;
use sqlx::{Executor, PgPool};
use uuid::Uuid;

/// Creates the cluster-wide role `pp_mm` (as production has it) if it is missing. Must run before
/// the database is migrated, since the grants only happen where the role exists.
async fn ensure_mm_role() {
    let admin = PgPool::connect(&e2e::ensure_postgres().await.unwrap()).await.unwrap();
    // Tests run in parallel: a concurrent CREATE ROLE can fail with unique_violation.
    admin
        .execute(
            "DO $$ BEGIN CREATE ROLE pp_mm NOLOGIN;
             EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$",
        )
        .await
        .unwrap();
    admin.close().await;
}

/// A pool on the stack's database whose connections act as `pp_mm`.
async fn mm_pool(stack: &Stack) -> PgPool {
    PgPoolOptions::new()
        .max_connections(1)
        .after_connect(|conn, _| {
            Box::pin(async move {
                conn.execute("SET ROLE pp_mm").await?;
                Ok(())
            })
        })
        .connect(&e2e::db_url(&stack.db_name).await.unwrap())
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mm_queries_work_as_pp_mm() {
    ensure_mm_role().await;
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (alice_session, alice) = stack.create_player("alice@example.test", "alice", "alic").await;
    let (_, bob) = stack.create_player("bob@example.test", "bob", "bo").await;
    let a: Uuid = alice.uid.parse().unwrap();
    let b: Uuid = bob.uid.parse().unwrap();
    // Bob has a ratings row, Alice none.
    sqlx::query("INSERT INTO ratings (uid, rating, sets_played) VALUES ($1, 1234.5, 3)")
        .bind(b)
        .execute(&stack.pool)
        .await
        .unwrap();

    let pool = mm_pool(&stack).await;
    let role: String = sqlx::query_scalar("SELECT current_user::text").fetch_one(&pool).await.unwrap();
    assert_eq!(role, "pp_mm");

    let ua = db::fetch_mm_user(&pool, a).await.unwrap().unwrap();
    assert_eq!(ua.connect_code.as_deref(), Some(alice.connect_code.as_str()));
    assert_eq!(ua.rating, DEFAULT_RATING);
    let ub = db::fetch_mm_user(&pool, b).await.unwrap().unwrap();
    assert_eq!(ub.rating, 1234.5);
    assert_eq!(ub.ranked_sets, 3);
    // The hidden Unranked rating (0028_unranked_ratings.sql): the Ranked one until it has a row.
    assert_eq!((ua.unranked_rating, ub.unranked_rating), (DEFAULT_RATING, 1234.5));
    sqlx::query("INSERT INTO unranked_ratings (uid, rating, games) VALUES ($1, 1500.25, 4)")
        .bind(b)
        .execute(&stack.pool)
        .await
        .unwrap();
    assert_eq!(db::fetch_mm_user(&pool, b).await.unwrap().unwrap().unranked_rating, 1500.25);

    // A mute and the changed-accounts look (0017_chat_mute.sql).
    let before: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT now()").fetch_one(&stack.pool).await.unwrap();
    accounts::store::set_muted(&stack.pool, b, true).await.unwrap();
    assert!(db::fetch_mm_user(&pool, b).await.unwrap().unwrap().chat_muted);
    let (changed, _) = db::changed_users(&pool, before).await.unwrap();
    assert_eq!(changed.iter().map(|u| (u.uid, u.chat_muted)).collect::<Vec<_>>(), vec![(b, true)]);

    // Shared skins (0066_skins.sql): mm reads each account's list with the account, only files not
    // taken down, and never a file's bytes.
    let sha = "ab".repeat(32);
    sqlx::query("INSERT INTO skins (sha256, data, size, unpacked, skeleton) VALUES ($1, '\\x00', 1234, 2000, '')")
        .bind(&sha)
        .execute(&stack.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO account_skins (uid, sha256, game, fighter, base_slot, position) VALUES ($1, $2, '', 9, 3, 0)")
        .bind(b)
        .bind(&sha)
        .execute(&stack.pool)
        .await
        .unwrap();
    let skins = db::fetch_mm_user(&pool, b).await.unwrap().unwrap().shared_skins.0;
    assert_eq!(
        skins,
        vec![common::skins::AccountSkin { sha256: sha.clone(), game: String::new(), fighter: 9, base_slot: 3, size: 1234 }]
    );
    assert!(db::fetch_mm_user(&pool, a).await.unwrap().unwrap().shared_skins.0.is_empty());
    sqlx::query("UPDATE skins SET status = 'removed' WHERE sha256 = $1").bind(&sha).execute(&stack.pool).await.unwrap();
    assert!(db::fetch_mm_user(&pool, b).await.unwrap().unwrap().shared_skins.0.is_empty());
    let err = sqlx::query("SELECT data FROM skins").execute(&pool).await.unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");

    let id = format!("mode.ranked-grants-{}", Uuid::new_v4());
    db::insert_match(&pool, &id, 0, &[a, b], a, &[1, 2], "test", None).await.unwrap();
    // A second insert of the same match is a no-op (ON CONFLICT needs SELECT (match_id)).
    db::insert_match(&pool, &id, 0, &[a, b], a, &[1, 2], "test", None).await.unwrap();
    // A room's game (0007_room_matches.sql): the room's columns too.
    let id = format!("mode.room-ABCD-grants-{}", Uuid::new_v4());
    let room = db::MatchRoom {
        code: "ABCD".into(),
        mode: "teams".into(),
        ports: vec![1, 3],
        teams: Some(vec![0, 1]),
        ruleset: Some(db::MatchRuleset {
            code: "BCDFGH".into(),
            name: "Weekly".into(),
            version: 2,
            hash: "00".repeat(32),
        }),
        set: Some(db::MatchRoomSet { id: id.clone(), best_of: 3 }),
    };
    db::insert_match(&pool, &id, 3, &[a, b], a, &[1, 2], "test", Some(&room)).await.unwrap();
    let row: (String, String, Vec<i16>, Option<Vec<i16>>) =
        sqlx::query_as("SELECT room_code, room_mode, ports, teams FROM mm_matches WHERE match_id = $1")
            .bind(&id)
            .fetch_one(&stack.pool)
            .await
            .unwrap();
    assert_eq!(row, ("ABCD".into(), "teams".into(), vec![1, 3], Some(vec![0, 1])));
    let set: (Option<String>, Option<i16>) =
        sqlx::query_as("SELECT room_set_id, room_set_best_of FROM mm_matches WHERE match_id = $1")
            .bind(&id)
            .fetch_one(&stack.pool)
            .await
            .unwrap();
    assert_eq!(set, (Some(id.clone()), Some(3)));
    // mm reads its recent matches back when it starts (0020_mm_reads_matches.sql).
    let recent = db::recent_matches(&pool, std::time::Duration::from_secs(6 * 3600)).await.unwrap();
    let room_game = recent.iter().find(|m| m.match_id == id).expect("the room's game");
    assert_eq!((room_game.mode, room_game.is_host), (3, a));
    assert_eq!((room_game.players.as_slice(), room_game.room_code.as_deref()), (&[a, b][..], Some("ABCD")));
    assert!((0..60_000).contains(&room_game.age_ms), "{}", room_game.age_ms);
    // (with its build of the game: 0055_mm_reads_match_game.sql; P+'s is empty)
    assert_eq!(room_game.game, "");
    assert!(recent.iter().any(|m| m.match_id.starts_with("mode.ranked-grants-") && m.room_code.is_none()));

    // Chat (0006_chat.sql): identity keys recorded (again, and pruned past 20), read, a report
    // stored, also one about a uid that is no account.
    for i in 0..22u8 {
        db::record_chat_key(&pool, a, &[i; 32]).await.unwrap();
    }
    db::record_chat_key(&pool, a, &[21; 32]).await.unwrap();
    let keys = db::fetch_chat_keys(&pool, a).await.unwrap();
    assert_eq!(keys.len(), db::CHAT_KEYS_KEPT as usize);
    assert_eq!(keys[0], [21; 32]);
    assert!(!keys.contains(&[0; 32]) && !keys.contains(&[1; 32]));
    let report = db::NewChatReport {
        reporter: a,
        reported: b,
        group_id: "room-KFQB-1".into(),
        reason: "spam".into(),
        messages: serde_json::json!([{"seq": 1, "text": "hi", "raw": "6869", "sig": "00", "verified": false}]),
        verified: 0,
        total: 1,
    };
    db::insert_chat_report(&pool, &report).await.unwrap();
    db::insert_chat_report(&pool, &db::NewChatReport { reported: Uuid::new_v4(), ..report }).await.unwrap();
    let rows: Vec<(Option<Uuid>, Option<Uuid>)> =
        sqlx::query_as("SELECT reporter, reported FROM chat_reports ORDER BY id").fetch_all(&stack.pool).await.unwrap();
    assert_eq!(rows, vec![(Some(a), Some(b)), (Some(a), None)]);
    // Reports are write-only for mm.
    let err = sqlx::query("SELECT reason FROM chat_reports").execute(&pool).await.unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");

    // Rulesets (0008_rulesets.sql): mm reads published ones and reads and writes the remembered
    // ruleset and the recent list (in-game Create Room, the RULES screen's Ruleset line).
    let (st, published) = stack
        .post(
            "/v1/rulesets",
            Some(&alice_session),
            serde_json::json!({"ruleset": {"name": "Weekly", "bestOf": 3, "strikes": [1, 2, 1]}}),
        )
        .await;
    assert_eq!(st, 201, "{published}");
    let code = published["code"].as_str().unwrap();
    let p = db::fetch_ruleset(&pool, code).await.unwrap().unwrap();
    assert_eq!((p.ruleset.name.as_str(), p.ruleset.by.as_str(), p.ruleset.version), ("Weekly", "alice", 1));
    assert_eq!(p.hash, published["hash"].as_str().unwrap());
    db::set_remembered_ruleset(&pool, b, Some(code)).await.unwrap();
    assert_eq!(db::remembered_ruleset(&pool, b).await.unwrap().unwrap().code, code);
    assert_eq!(db::recent_rulesets(&pool, b).await.unwrap().len(), 1);
    db::set_remembered_ruleset(&pool, b, None).await.unwrap();
    assert!(db::remembered_ruleset(&pool, b).await.unwrap().is_none());
    assert!(db::newer_ruleset_version(&pool, p.lineage, 1).await.unwrap().is_none());
    // mm counts a game played with it (0014_ruleset_plays.sql), and only that.
    assert_eq!(p.games, 0);
    db::count_ruleset_game(&pool, code).await.unwrap();
    assert_eq!(db::fetch_ruleset(&pool, code).await.unwrap().unwrap().games, 1);
    let err = sqlx::query("DELETE FROM ruleset_plays").execute(&pool).await.unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");
    // Drafts are not mm's, and mm can't publish or hide.
    let err = sqlx::query("SELECT json FROM ruleset_drafts").execute(&pool).await.unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");
    let err = sqlx::query("UPDATE rulesets SET hidden = true").execute(&pool).await.unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");

    // A Ranked set's presence (0016, 0018) with a frozen game's stalled_since (0021), written again
    // (the upsert reads the row), and how a game ended.
    let id = format!("mode.ranked-grants-seen-{}", Uuid::new_v4());
    let t = chrono::Utc::now();
    db::record_ranked_presence(&pool, &id, a, true, None, t).await.unwrap();
    db::record_ranked_presence(&pool, &id, a, true, Some(t), t + chrono::Duration::seconds(30)).await.unwrap();
    let stalled: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT stalled_since FROM ranked_presence WHERE match_id = $1 AND uid = $2")
            .bind(&id)
            .bind(a)
            .fetch_one(&stack.pool)
            .await
            .unwrap();
    assert!(stalled.is_some_and(|s| (s - t).num_milliseconds().abs() < 1), "{stalled:?}");
    db::record_ranked_game_result(&pool, &id, 1, a, Some(a), "game").await.unwrap();
    // Trouble on a player's own connection (0027), and the cooldown in the account query, which
    // reads mm_matches.fault and ended_at.
    db::record_ranked_net_event(&pool, &id, a, db::NetEventKind::Lag, t, t, Some(400), Some(40)).await.unwrap();
    sqlx::query("UPDATE mm_matches SET fault = $1, ended_at = now() WHERE match_id LIKE 'mode.ranked-grants-%'")
        .bind(a)
        .execute(&stack.pool)
        .await
        .unwrap();
    assert_eq!(db::fetch_mm_user(&pool, a).await.unwrap().unwrap().ranked_cooldown_until, None, "one fault");
    let err = sqlx::query("SELECT kind FROM ranked_net_events").execute(&pool).await.unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");

    // The rooms mm saves when it stops and takes back when it starts (0025), saved twice (the
    // upsert), taken once; and none from longer ago than asked.
    let rooms = serde_json::json!([{"code": "ABCD"}]);
    db::save_rooms(&pool, &serde_json::json!([])).await.unwrap();
    db::save_rooms(&pool, &rooms).await.unwrap();
    let within = std::time::Duration::from_secs(300);
    assert_eq!(db::take_saved_rooms(&pool, within).await.unwrap(), Some(rooms.clone()));
    assert_eq!(db::take_saved_rooms(&pool, within).await.unwrap(), None);
    db::save_rooms(&pool, &rooms).await.unwrap();
    sqlx::query("UPDATE mm_saved_rooms SET saved_at = now() - interval '10 minutes'")
        .execute(&stack.pool)
        .await
        .unwrap();
    assert_eq!(db::take_saved_rooms(&pool, within).await.unwrap(), None);

    // A queue search that ended (0031, `pp-admin stats`), with its game (0060): written, never
    // read back.
    let search = db::QueueSearchRecord {
        uid: a,
        mode: "unranked",
        waited_ms: 20_000,
        matched: true,
        requeue: false,
        game: "cobalt-1.34".into(),
        ladder: "cobalt".into(),
    };
    db::record_queue_search(&pool, &search).await.unwrap();
    let err = sqlx::query("SELECT waited_ms FROM queue_searches").execute(&pool).await.unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");

    // A game's speed and a waiting-room check, with the engine that ran it (0019, 0044).
    let perf = common::speed::GamePerf {
        frames: 7000,
        fps: 59.9,
        own_late: 0.0,
        followed: 0.0,
        peer_fps: None,
        slow: false,
        peer_slow: false,
        delay: None,
    };
    let speed = db::SpeedReportRecord {
        uid: a,
        match_id: id.clone(),
        mode: "ranked".into(),
        game_uid: "00112233445566778899aabbccddeeff".into(),
        set_game: Some(1),
        end_method: "desync".into(),
        perf,
        app_version: "0.2.5".into(),
        platform: "win".into(),
        engine: "emissary".into(),
        engine_version: "0.7.0".into(),
    };
    db::record_speed_report(&pool, &speed).await.unwrap();
    db::record_speed_report(&pool, &speed).await.unwrap(); // ON CONFLICT reads the conflict columns
    let check =
        common::speed::SpeedCheck { mode: "ranked".into(), windows: vec![59.9], gaps: 0, backend: "Vulkan".into() };
    let check = db::SpeedCheckRecord {
        uid: a,
        check,
        app_version: "0.2.5".into(),
        platform: "win".into(),
        engine: "emissary".into(),
        engine_version: "0.7.0".into(),
    };
    db::record_speed_check(&pool, &check).await.unwrap();
    let engines: Vec<(String, String)> = sqlx::query_as(
        "SELECT engine, engine_version FROM speed_reports UNION ALL SELECT engine, engine_version FROM speed_checks",
    )
    .fetch_all(&stack.pool)
    .await
    .unwrap();
    assert_eq!(engines, vec![("emissary".to_string(), "0.7.0".to_string()); 2]);

    // The published games tables mm plays (0063, granted in 0064): read, never written.
    assert_eq!(db::latest_games_table(&pool).await.unwrap(), None);
    sqlx::query("INSERT INTO games_tables (version, body) VALUES (7, '{}'), (9, '{\"version\": 9}')")
        .execute(&stack.pool)
        .await
        .unwrap();
    assert_eq!(db::latest_games_table(&pool).await.unwrap(), Some((9, "{\"version\": 9}".to_string())));
    let err = sqlx::query("INSERT INTO games_tables (version, body) VALUES (10, '{}')").execute(&pool).await.unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");

    // And nothing else: no password hashes or emails.
    let err = sqlx::query("SELECT email FROM users LIMIT 1").execute(&pool).await.unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");

    pool.close().await;
    stack.shutdown().await;
}
