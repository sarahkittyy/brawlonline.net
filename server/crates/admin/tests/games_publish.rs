//! `admin games publish FILE`, `status` and `withdraw VERSION` (docs/design/mod-releases.md section 11): a table mm
//! would not play, or one not newer than the deployed file and every published one, is refused; a good one is stored
//! and named in `status`, and the audit log has both. Runs the real `admin` executable against a fresh database.

use serde_json::{json, Value};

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

/// The deployed table with `version` and a Cobalt 1.36 (1.35.2 retired).
fn table(version: i64) -> Value {
    let mut t: Value = serde_json::from_str(mm::games::DEFAULT_GAMES).unwrap();
    t["version"] = json!(version);
    let games = t["games"].as_array_mut().unwrap();
    let at = games.iter().position(|g| g["id"] == "cobalt-1.35.2").unwrap();
    let mut new = games[at].clone();
    games[at]["retired"] = json!(true);
    games[at]["catalogRelease"] = json!("1.35.2");
    new["id"] = json!("cobalt-1.36");
    new["name"] = json!("Cobalt 1.36");
    new["codes"] = json!(["55555555555555555555555555555555", "66666666666666666666666666666666"]);
    games.insert(at, new);
    t
}

#[tokio::test]
async fn publish_status_and_withdraw() {
    let (pool, name) = e2e::fresh_db().await.expect("postgres (see server/README.md)");
    let url = e2e::db_url(&name).await.unwrap();
    let dir = std::env::temp_dir().join(format!("pp-admin-games-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |t: &Value, n: &str| {
        let p = dir.join(n);
        std::fs::write(&p, t.to_string()).unwrap();
        p.to_string_lossy().into_owned()
    };
    let deployed = mm::games::Games::parse(mm::games::DEFAULT_GAMES).unwrap().version() as i64;

    // Not newer than the deployed file; a table mm would not play (a mod without codes).
    let (ok, text) = run(&url, &["games", "publish", &file(&table(deployed), "same.json")]).await;
    assert!(!ok && text.contains("not higher than the deployed file"), "{text}");
    let mut bad = table(deployed + 1);
    bad["games"][1]["codes"] = json!([]);
    let (ok, text) = run(&url, &["games", "publish", &file(&bad, "bad.json")]).await;
    assert!(!ok && text.contains("mm would not play this table"), "{text}");

    let good = file(&table(deployed + 1), "good.json");
    let (ok, text) = run(&url, &["games", "publish", &good, "--note", "Cobalt 1.36"]).await;
    assert!(ok, "{text}");
    assert!(text.contains("new: cobalt-1.36") && text.contains("retired: cobalt-1.35.2"), "{text}");
    // Not newer than the published one.
    let (ok, text) = run(&url, &["games", "publish", &good]).await;
    assert!(!ok && text.contains("not higher than the published"), "{text}");

    let (ok, text) = run(&url, &["games", "status"]).await;
    assert!(ok, "{text}");
    assert!(text.contains(&format!("published {}", deployed + 1)) && text.contains("Cobalt 1.36"), "{text}");
    assert!(text.contains(&format!("mm plays version {}", deployed + 1)) && text.contains("cobalt-1.36"), "{text}");
    let (body,): (String,) = sqlx::query_as("SELECT body FROM games_tables").fetch_one(&pool).await.unwrap();
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), table(deployed + 1));

    let (ok, text) = run(&url, &["games", "withdraw", &(deployed + 1).to_string()]).await;
    assert!(ok, "{text}");
    let (ok, text) = run(&url, &["games", "status"]).await;
    assert!(ok && text.contains(&format!("mm plays version {deployed}")), "{text}");
    let (ok, text) = run(&url, &["games", "withdraw", &(deployed + 1).to_string()]).await;
    assert!(!ok && text.contains("no published games table"), "{text}");

    let actions: Vec<(String,)> =
        sqlx::query_as("SELECT action FROM audit_log WHERE action LIKE 'games.%' ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(actions, [("games.publish".to_string(),), ("games.withdraw".to_string(),)]);
    let _ = std::fs::remove_dir_all(&dir);
    e2e::drop_db(&name).await;
}
