//! `admin skins remove SHA256`, `restore` and `reports` (docs/design/skins-sync.md): a taken-down
//! skin is gone for every player (410), drops out of its sharers' lists as mm reads them, and the
//! sharers count as changed accounts for mm's poll; `restore` undoes it; both are audit-logged.
//! Runs the real `admin` executable against a fresh database.

use e2e::Stack;
use sha2::{Digest, Sha256};
use skin_check::fixtures::{bones, costume, lz11_literals};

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn remove_restore_and_reports() {
    let s = Stack::start(Default::default()).await.unwrap();
    let url = e2e::db_url(&s.db_name).await.unwrap();
    let (alice, alice_user) = s.create_player("alice@x.test", "alice", "ALIC").await;
    let (bob, _) = s.create_player("bob@x.test", "bob", "BOB").await;
    let file = lz11_literals(&costume(&bones(3), 5));
    let key: String = Sha256::digest(&file).iter().map(|b| format!("{b:02x}")).collect();
    let put = s.http.put(s.url(&format!("/v1/skins/{key}"))).bearer_auth(&alice).body(file).send().await.unwrap();
    assert_eq!(put.status().as_u16(), 201);
    let list = serde_json::json!({ "skins": [{ "sha256": key, "game": "", "fighter": 2, "baseSlot": 1 }] });
    assert_eq!(s.put("/v1/me/skins", Some(&alice), list).await.0, 200);
    assert_eq!(
        s.post(&format!("/v1/skins/{key}/report"), Some(&bob), serde_json::json!({ "reason": "stolen" })).await.0,
        204
    );
    let uid: uuid::Uuid = alice_user.uid.parse().unwrap();
    let shared = |pool: sqlx::PgPool| async move {
        common::db::fetch_mm_user(&pool, uid).await.unwrap().unwrap().shared_skins.0.len()
    };
    assert_eq!(shared(s.pool.clone()).await, 1);

    let (ok, text) = run(&url, &["skins", "reports"]).await;
    assert!(ok && text.contains(&key) && text.contains("stolen") && text.contains("ok"), "{text}");

    let before: chrono::DateTime<chrono::Utc> = sqlx::query_scalar("SELECT now()").fetch_one(&s.pool).await.unwrap();
    let (ok, text) = run(&url, &["skins", "remove", &key, "--reason", "stolen art"]).await;
    assert!(ok, "{text}");
    let get = |token: String| {
        let req = s.http.get(s.url(&format!("/v1/skins/{key}"))).bearer_auth(token);
        async move { req.send().await.unwrap().status().as_u16() }
    };
    assert_eq!(get(bob.clone()).await, 410);
    assert_eq!(shared(s.pool.clone()).await, 0, "mm no longer passes it");
    let (changed, _) = common::db::changed_users(&s.pool, before).await.unwrap();
    assert!(changed.iter().any(|u| u.uid == uid), "the sharer is a changed account for mm's poll");
    let (ok, text) = run(&url, &["skins", "remove", &key]).await;
    assert!(!ok && text.contains("already removed"), "{text}");
    let reason: Option<String> = sqlx::query_scalar("SELECT removed_reason FROM skins WHERE sha256 = $1")
        .bind(&key)
        .fetch_one(&s.pool)
        .await
        .unwrap();
    assert_eq!(reason.as_deref(), Some("stolen art"));

    let (ok, text) = run(&url, &["skins", "restore", &key]).await;
    assert!(ok, "{text}");
    assert_eq!(get(bob).await, 200);
    assert_eq!(shared(s.pool.clone()).await, 1);
    let actions: Vec<String> = sqlx::query_scalar("SELECT action FROM audit_log WHERE target = $1 ORDER BY id")
        .bind(&key)
        .fetch_all(&s.pool)
        .await
        .unwrap();
    assert_eq!(actions, vec!["skin.remove", "skin.restore"]);
}
