//! `admin skins export` / `import` / `list` / `remove` / `restore` (docs/design/skins-sync.md): the
//! catalog moves from one server's database to another's (staging to production) with its ids, its
//! sources and, with --files, its files; a second import adds nothing; an entry whose files are
//! missing is skipped and named. Runs the real `admin` executable against two fresh databases.

use e2e::Stack;
use serde_json::{json, Value};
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

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

async fn publish(s: &Stack, token: &str, file: &[u8], name: &str) -> Value {
    let put = s
        .http
        .put(s.url(&format!("/v1/admin/skins/files/{}?kind=costume", sha(file))))
        .bearer_auth(token)
        .body(file.to_vec())
        .send()
        .await
        .unwrap();
    assert!(put.status().is_success());
    let manifest = json!({
        "build": "pplus", "fighter": 9, "baseSlot": 1, "name": name,
        "source": { "kind": "brawlMart", "id": 77, "share": "abc" }, "path": "x/FitFox01.pac",
        "files": { "costume": { "sha256": sha(file), "size": file.len() } }
    });
    let (st, item) = s.post("/v1/admin/skins/catalog", Some(token), json!({ "manifest": manifest })).await;
    assert_eq!(st, 200, "{item}");
    item
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn export_then_import_on_another_server() {
    let staging = Stack::start(Default::default()).await.unwrap();
    let prod = Stack::start(Default::default()).await.unwrap();
    let from = e2e::db_url(&staging.db_name).await.unwrap();
    let to = e2e::db_url(&prod.db_name).await.unwrap();
    let (admin, _) = staging.create_player("admin@x.test", "admin", "ADMN").await;
    sqlx::query("UPDATE users SET role = 'admin'").execute(&staging.pool).await.unwrap();
    let a = lz11_literals(&costume(&bones(3), 1));
    let b = lz11_literals(&costume(&bones(3), 2));
    let ia = publish(&staging, &admin, &a, "Blue").await["id"].as_i64().unwrap();
    let ib = publish(&staging, &admin, &b, "Green").await["id"].as_i64().unwrap();
    let (ok, text) = run(&from, &["skins", "remove", &ib.to_string(), "--reason", "test"]).await;
    assert!(ok, "{text}");
    let (ok, text) = run(&from, &["skins", "list", "--all"]).await;
    assert!(ok && text.contains("Blue") && text.contains("removed"), "{text}");

    let dir = std::env::temp_dir().join(format!("skins-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("catalog.json");
    let files = dir.join("files");
    // The sources alone: the backup's list.
    let (ok, text) = run(&from, &["skins", "export", out.to_str().unwrap()]).await;
    assert!(ok, "{text}");
    let export: Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!(export["skins"][0]["manifest"]["source"]["kind"], "brawlMart");
    assert_eq!(export["skins"][0]["manifest"]["path"], "x/FitFox01.pac");
    assert_eq!(export["skins"][1]["status"], "removed");
    assert!(!files.exists());
    // Imported without the files: nothing can be added, each entry is named.
    let (ok, text) = run(&to, &["skins", "import", out.to_str().unwrap()]).await;
    assert!(ok && text.contains("added 0 entries") && text.contains(&format!("entry {ia} skipped")), "{text}");

    let (ok, text) = run(&from, &["skins", "export", out.to_str().unwrap(), "--files", files.to_str().unwrap()]).await;
    assert!(ok && text.contains("2 files"), "{text}");
    let (ok, text) =
        run(&to, &["skins", "import", out.to_str().unwrap(), "--files", files.to_str().unwrap(), "--dry-run"]).await;
    assert!(ok && text.contains("would add 2"), "{text}");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM skin_catalog").fetch_one(&prod.pool).await.unwrap();
    assert_eq!(n, 0, "a dry run changes nothing");
    let (ok, text) = run(&to, &["skins", "import", out.to_str().unwrap(), "--files", files.to_str().unwrap()]).await;
    assert!(ok && text.contains("added 2 entries (2 files)"), "{text}");
    let rows: Vec<(i32, String, String)> =
        sqlx::query_as("SELECT id, name, status FROM skin_catalog ORDER BY id").fetch_all(&prod.pool).await.unwrap();
    assert_eq!(rows, vec![(ia as i32, "Blue".into(), "ok".into()), (ib as i32, "Green".into(), "removed".into())]);
    let data: Vec<u8> = sqlx::query_scalar("SELECT data FROM skin_files WHERE sha256 = $1")
        .bind(sha(&a))
        .fetch_one(&prod.pool)
        .await
        .unwrap();
    assert_eq!(data, a);
    // The next entry published there gets a new id past the imported ones.
    let next: i32 = sqlx::query_scalar("SELECT nextval(pg_get_serial_sequence('skin_catalog', 'id'))::int")
        .fetch_one(&prod.pool)
        .await
        .unwrap();
    assert!(next > ib as i32);
    // Again: all there already.
    let (ok, text) = run(&to, &["skins", "import", out.to_str().unwrap(), "--files", files.to_str().unwrap()]).await;
    assert!(ok && text.contains("added 0 entries") && text.contains("2 already here"), "{text}");
    let (ok, text) = run(&to, &["skins", "restore", &ib.to_string()]).await;
    assert!(ok, "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}
