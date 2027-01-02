//! End-to-end: mods on our own server (`accounts::own_mods`, docs/design/own-mods.md): an admin uploads, changes, hides
//! and deletes them; anyone lists and downloads them.

use e2e::{Stack, StackOptions};
use serde_json::{json, Value};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really a picture";

async fn upload(s: &Stack, token: Option<&str>, body: &[u8]) -> (u16, Value) {
    let mut req = s.http.put(s.url("/v1/admin/mods/files")).body(body.to_vec());
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    let r = req.send().await.expect("http");
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

fn file(stored: &Value, online: i32) -> Value {
    json!({ "stored": stored["name"], "name": "Gold Mario.zip", "costumes": 2, "online": online, "offline": 2 - online })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_admin_keeps_mods_that_everyone_downloads() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (admin, _) = stack.create_player("alice@example.test", "alice", "alic").await;
    let (player, _) = stack.create_player("bob@example.test", "bob", "bo").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE email = 'alice@example.test'").execute(&stack.pool).await.unwrap();

    // Only an admin changes anything.
    for token in [None, Some(player.as_str())] {
        let code = if token.is_some() { 403 } else { 401 };
        assert_eq!(upload(&stack, token, b"PK\x03\x04").await.0, code);
        assert_eq!(stack.get("/v1/admin/mods", token).await.0, code);
        assert_eq!(stack.post("/v1/admin/mods", token, json!({})).await.0, code);
        assert_eq!(stack.put("/v1/admin/mods/1", token, json!({ "hidden": true })).await.0, code);
        assert_eq!(stack.delete("/v1/admin/mods/1", token).await.0, code);
    }

    // Files are told by what is in them.
    let (st, body) = upload(&stack, Some(&admin), b"MZ an exe").await;
    assert_eq!((st, body["error"]["code"].as_str()), (415, Some("unsupported_type")), "{body}");
    let first = [b"PK\x03\x04".as_slice(), &vec![7u8; 300_000]].concat();
    let (st, zip) = upload(&stack, Some(&admin), &first).await;
    assert_eq!((st, &zip["picture"], &zip["bytes"]), (200, &json!(false), &json!(300_004)), "{zip}");
    let (_, png) = upload(&stack, Some(&admin), PNG).await;
    assert_eq!(png["picture"], true);

    // It needs a name, a fighter and a file that is there.
    let missing = json!({ "stored": format!("{}.zip", "0".repeat(40)), "name": "a.zip", "costumes": 1, "online": 1, "offline": 0 });
    for (body, code) in [(json!({ "name": "x" }), "invalid"), (json!({ "name": "x", "fighter": 0, "file": missing }), "missing_file")] {
        let (st, got) = stack.post("/v1/admin/mods", Some(&admin), body).await;
        assert_eq!((st, got["error"]["code"].as_str()), (400, Some(code)), "{got}");
    }
    let new = json!({ "name": "Gold Mario", "author": "someone", "fighter": 0, "file": file(&zip, 2), "pictures": [png["name"]] });
    let (st, gold) = stack.post("/v1/admin/mods", Some(&admin), new).await;
    assert_eq!(st, 200, "{gold}");
    let id = gold["id"].as_i64().unwrap();

    // Anyone has it, without an account.
    let (st, list) = stack.get("/v1/mods", None).await;
    assert_eq!((st, &list["mods"]), (200, &json!([gold])));
    let address = stack.url(&format!("/v1/mods/{id}/Gold%20Mario.zip"));
    let got = stack.http.get(&address).send().await.unwrap();
    assert_eq!((got.status().as_u16(), got.bytes().await.unwrap().to_vec()), (200, first.clone()));
    // (The rest of a download that broke off is the same one.)
    let rest = stack.http.get(&address).header("range", "bytes=300000-").send().await.unwrap();
    assert_eq!((rest.status().as_u16(), rest.bytes().await.unwrap().len()), (206, 4));
    let picture = stack.http.get(stack.url(&format!("/v1/mods/pictures/{}", png["name"].as_str().unwrap()))).send().await.unwrap();
    assert_eq!((picture.status().as_u16(), picture.headers()["content-type"].to_str().unwrap()), (200, "image/png"));
    assert_eq!(stack.get("/v1/mods", None).await.1["mods"][0]["downloads"], 1);

    // Marked, renamed, and another file in place of the first: the rest stays.
    let (_, zip2) = upload(&stack, Some(&admin), b"PK\x03\x04 second").await;
    let change = json!({ "name": "Golden Mario", "nsfw": true, "unverified": true, "file": file(&zip2, 1) });
    let (st, changed) = stack.put(&format!("/v1/admin/mods/{id}"), Some(&admin), change).await;
    assert_eq!(st, 200, "{changed}");
    for (k, v) in [("name", json!("Golden Mario")), ("author", json!("someone")), ("nsfw", json!(true)), ("unverified", json!(true)), ("online", json!(1)), ("downloads", json!(1))] {
        assert_eq!(changed[k], v, "{k}");
    }
    assert_eq!(changed["pictures"], gold["pictures"]);
    let got = stack.http.get(&address).send().await.unwrap().bytes().await.unwrap();
    assert_eq!(&got[..], b"PK\x03\x04 second");

    // Hidden: only an admin sees it.
    assert_eq!(stack.put(&format!("/v1/admin/mods/{id}"), Some(&admin), json!({ "hidden": true })).await.0, 200);
    assert_eq!(stack.get("/v1/mods", None).await.1["mods"], json!([]));
    assert_eq!(stack.get("/v1/admin/mods", Some(&admin)).await.1["mods"][0]["hidden"], true);
    assert_eq!(stack.http.get(&address).send().await.unwrap().status().as_u16(), 404);

    // A day later the first file, which no mod has any more, goes; the mod's own stay until it is deleted.
    let dir = std::env::temp_dir().join(format!("pp-e2e-mods-{}", stack.db_name));
    let files = || std::fs::read_dir(&dir).unwrap().count();
    let sweep = || accounts::own_mods::sweep(&stack.pool, &dir);
    assert_eq!((sweep().await.unwrap(), files()), (0, 3));
    let a_day = "UPDATE own_mod_files SET uploaded_at = now() - interval '25 hours'";
    sqlx::query(a_day).execute(&stack.pool).await.unwrap();
    assert_eq!((sweep().await.unwrap(), files()), (1, 2));
    assert_eq!(stack.delete(&format!("/v1/admin/mods/{id}"), Some(&admin)).await.0, 204);
    assert_eq!(stack.delete(&format!("/v1/admin/mods/{id}"), Some(&admin)).await.0, 404);
    assert_eq!((sweep().await.unwrap(), files()), (2, 0));
    let _ = std::fs::remove_dir(&dir);

    let audits: Vec<String> =
        sqlx::query_scalar("SELECT action FROM audit_log WHERE action LIKE 'mod.%' ORDER BY id").fetch_all(&stack.pool).await.unwrap();
    assert_eq!(audits, ["mod.add", "mod.change", "mod.change", "mod.delete"]);
    stack.shutdown().await;
}
