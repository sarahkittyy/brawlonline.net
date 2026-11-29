//! `admin cooldown list/add/remove` against a fresh database (Sarah's board, card 1012: "a generic
//! cooldown manager, like sudo pp-admin cooldown (list,add,remove) ... formatted in human time,
//! like 12h or 24h or 5h30m or 60s"). Runs the real `admin` executable; mm's account query reads
//! what it wrote.

use accounts::store;
use common::cooldown;
use common::db;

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

#[tokio::test]
async fn add_list_and_remove() {
    let (pool, name) = e2e::fresh_db().await.expect("postgres (see server/README.md)");
    let url = e2e::db_url(&name).await.unwrap();
    let alice = store::create_user(&pool, "zz-cool-a@example.test", "x", "alice").await.unwrap();
    let bob = store::create_user(&pool, "zz-cool-b@example.test", "x", "bob").await.unwrap();
    let now = chrono::Utc::now();
    let left = |u| {
        let pool = pool.clone();
        async move { db::fetch_mm_user(&pool, u).await.unwrap().unwrap().ranked_cooldown(chrono::Utc::now()) }
    };

    let (ok, text) = run(&url, &["cooldown", "list"]).await;
    assert!(ok && text.contains("0 cooldown(s) running"), "{text}");
    let (ok, text) = run(&url, &["cooldown", "add", "zz-cool-a@example.test", "5h30x"]).await;
    assert!(!ok && text.contains("is not a duration"), "{text}");

    // Alice for 5h30m; bob for 60s, which the server's own desync rule then outlasts.
    let (ok, text) = run(&url, &["cooldown", "add", "zz-cool-a@example.test", "5h30m", "--note", "testing"]).await;
    assert!(ok && text.contains("may not search Ranked for 5h30m"), "{text}");
    let l = left(alice.uid).await.expect("alice's cooldown");
    assert!((5 * 3600 + 1790..=5 * 3600 + 1800).contains(&l.num_seconds()), "{l:?}");
    let (ok, _) = run(&url, &["cooldown", "add", "zz-cool-b@example.test", "60s"]).await;
    assert!(ok);
    let server = cooldown::add(
        &pool,
        bob.uid,
        "ranked",
        cooldown::REASON_DESYNC,
        "",
        now,
        chrono::Duration::hours(12),
        "server",
        true,
    )
    .await
    .unwrap();
    let b = db::fetch_mm_user(&pool, bob.uid).await.unwrap().unwrap();
    assert_eq!(b.ranked_cooldown_reason.as_deref(), Some(cooldown::REASON_DESYNC));

    let (ok, text) = run(&url, &["cooldown", "list"]).await;
    assert!(ok && text.contains("3 cooldown(s) running"), "{text}");
    assert!(text.contains("alice") && text.contains("5h29m") && text.contains("testing"), "{text}");
    assert!(text.contains("11h59m") && text.contains("[popup pending]"), "{text}");
    let (ok, text) = run(&url, &["cooldown", "list", "zz-cool-a@example.test"]).await;
    assert!(ok && text.contains("1 cooldown(s) running") && !text.contains("bob"), "{text}");

    // By id: only that one ends (its popup with it); by player: all of theirs.
    let (ok, text) = run(&url, &["cooldown", "remove", &format!("#{server}")]).await;
    assert!(ok && text.contains(&format!("ended #{server}")), "{text}");
    assert!(cooldown::pending_notice(&pool, bob.uid, chrono::Utc::now()).await.unwrap().is_none());
    let b = db::fetch_mm_user(&pool, bob.uid).await.unwrap().unwrap();
    assert_eq!(b.ranked_cooldown_reason.as_deref(), Some(cooldown::REASON_ADMIN));
    let (ok, text) = run(&url, &["cooldown", "remove", "zz-cool-b@example.test"]).await;
    assert!(ok && text.contains("ended #"), "{text}");
    assert_eq!(left(bob.uid).await, None);
    assert!(left(alice.uid).await.is_some());
    let (ok, text) = run(&url, &["cooldown", "remove", "zz-cool-b@example.test"]).await;
    assert!(ok && text.contains("no running cooldown"), "{text}");
    let (ok, text) = run(&url, &["cooldown", "list", "--ended"]).await;
    assert!(ok && text.contains("3 cooldown(s)") && text.contains("ended"), "{text}");

    let audit: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action LIKE 'cooldown.%'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(audit, 4, "2 adds, 2 ends");
    pool.close().await;
    e2e::drop_db(&name).await;
}
