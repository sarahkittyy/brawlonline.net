//! End-to-end: the skin catalog (`accounts::skins`, docs/design/skins-sync.md, card 2202). An admin
//! uploads a bundle's files and publishes it; players list the catalog and fetch its files; a
//! removed entry is off the list and its files are gone (410) until restored; players' requests are
//! counted once per account, approved by a publish that names them, or rejected.

use e2e::Stack;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use skin_check::fixtures::{bones, costume, lz11_literals};

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn skin(seed: u8) -> Vec<u8> {
    lz11_literals(&costume(&bones(4), seed))
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut p = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    p.extend_from_slice(&w.to_be_bytes());
    p.extend_from_slice(&h.to_be_bytes());
    p.extend_from_slice(b"\x08\x06\0\0\0 rest of a picture");
    p
}

async fn put_file(s: &Stack, token: &str, kind: &str, body: Vec<u8>) -> (u16, Value) {
    let key = sha(&body);
    let resp = s
        .http
        .put(s.url(&format!("/v1/admin/skins/files/{key}?kind={kind}")))
        .bearer_auth(token)
        .body(body)
        .send()
        .await
        .expect("http");
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap_or(Value::Null))
}

async fn get_file(s: &Stack, key: &str, token: &str) -> (u16, Vec<u8>) {
    let resp = s.http.get(s.url(&format!("/v1/skins/files/{key}"))).bearer_auth(token).send().await.expect("http");
    let status = resp.status().as_u16();
    (status, resp.bytes().await.unwrap_or_default().to_vec())
}

fn manifest(file: &[u8], thumb: Option<&[u8]>, fighter: u8, name: &str) -> Value {
    let mut files = json!({ "costume": { "name": "costume.pac", "sha256": sha(file), "size": file.len() } });
    if let Some(t) = thumb {
        files["thumb"] = json!({ "name": "thumb.png", "sha256": sha(t), "size": t.len() });
    }
    json!({
        "v": 1, "type": "costume", "build": "pplus", "fighter": fighter, "baseSlot": 2, "name": name,
        "author": "someone", "source": { "kind": "gamebanana", "modId": 123, "fileId": 456 },
        "path": "Red Mario/FitMario02.pcs", "files": files,
        "check": { "tool": "brawl-pack 1", "report": { "verdict": "safe" } }
    })
}

async fn admin(s: &Stack) -> String {
    let (token, _) = s.create_player("admin@x.test", "admin", "ADMN").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE email = 'admin@x.test'").execute(&s.pool).await.unwrap();
    token
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_admin_publishes_and_players_fetch() {
    let s = Stack::start(Default::default()).await.unwrap();
    let admin = admin(&s).await;
    let (player, _) = s.create_player("p@x.test", "player", "PLAY").await;
    let file = skin(1);
    let thumb = png(192, 240);

    // Players can't upload or publish.
    assert_eq!(put_file(&s, &player, "costume", file.clone()).await.0, 403);
    assert_eq!(
        s.post("/v1/admin/skins/catalog", Some(&player), json!({ "manifest": manifest(&file, None, 0, "Red") }))
            .await
            .0,
        403
    );

    // Publishing before the files are up names the missing one.
    let (st, body) = s
        .post("/v1/admin/skins/catalog", Some(&admin), json!({ "manifest": manifest(&file, Some(&thumb), 0, "Red") }))
        .await;
    assert_eq!((st, body["error"]["code"].as_str()), (400, Some("missing_file")), "{body}");
    assert_eq!(put_file(&s, &admin, "costume", file.clone()).await.0, 201);
    assert_eq!(put_file(&s, &admin, "costume", file.clone()).await.0, 200, "already there");
    assert_eq!(put_file(&s, &admin, "picture", thumb.clone()).await.0, 201);
    // A costume that is not one, a picture that is too large or not a PNG, the costume as a picture.
    let junk = b"PK\x03\x04 a zip, not a costume, long enough to look like something".to_vec();
    assert_eq!(put_file(&s, &admin, "costume", junk).await.0, 400);
    assert_eq!(put_file(&s, &admin, "picture", png(2000, 10)).await.0, 400);
    assert_eq!(put_file(&s, &admin, "picture", b"GIF89a.....".to_vec()).await.0, 400);
    assert_eq!(put_file(&s, &admin, "picture", file.clone()).await.0, 409);

    // A fighter whose memory holds no costume of its own (Pokémon Trainer: skin_check::max_unpacked).
    let (st, body) =
        s.post("/v1/admin/skins/catalog", Some(&admin), json!({ "manifest": manifest(&file, None, 27, "Trainer") })).await;
    assert_eq!((st, body["error"]["code"].as_str()), (400, Some("bad_manifest")), "{body}");

    let (st, item) = s
        .post("/v1/admin/skins/catalog", Some(&admin), json!({ "manifest": manifest(&file, Some(&thumb), 0, "Red") }))
        .await;
    assert_eq!(st, 200, "{item}");
    let id = item["id"].as_i64().unwrap();
    assert!(id >= 1);
    assert_eq!(item["costume"]["sha256"], sha(&file));
    assert_eq!(item["pictures"]["thumb"], sha(&thumb));
    assert_eq!(item["baseSlot"], 2);
    // The same costume twice.
    let (st, body) =
        s.post("/v1/admin/skins/catalog", Some(&admin), json!({ "manifest": manifest(&file, None, 0, "Again") })).await;
    assert_eq!((st, body["error"]["code"].as_str()), (409, Some("already_in_catalog")), "{body}");

    // Listed and fetched by a player; a fighter filter; no login, no list.
    let (st, page) = s.get("/v1/skins/catalog?build=pplus", Some(&player)).await;
    assert_eq!(st, 200, "{page}");
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["name"], "Red");
    assert_eq!(page["items"][0]["source"]["modId"], 123);
    assert_eq!(page["more"], false);
    assert!(page["items"][0].get("status").is_none());
    let (_, other) = s.get("/v1/skins/catalog?build=pplus&fighter=5", Some(&player)).await;
    assert_eq!(other["items"].as_array().unwrap().len(), 0);
    assert_eq!(s.get("/v1/skins/catalog?build=pplus", None).await.0, 401);
    assert_eq!(get_file(&s, &sha(&file), &player).await, (200, file.clone()));
    assert_eq!(get_file(&s, &sha(&thumb), &player).await, (200, thumb.clone()));
    assert_eq!(get_file(&s, &"0".repeat(64), &player).await.0, 404);

    // Removed: off the list, its files gone for players (an admin still gets them); restored.
    let (st, body) = s.delete(&format!("/v1/admin/skins/catalog/{id}?reason=stolen"), Some(&admin)).await;
    assert_eq!((st, body["status"].as_str()), (200, Some("removed")), "{body}");
    let (_, page) = s.get("/v1/skins/catalog?build=pplus", Some(&player)).await;
    assert_eq!(page["items"].as_array().unwrap().len(), 0);
    assert_eq!(get_file(&s, &sha(&file), &player).await.0, 410);
    assert_eq!(get_file(&s, &sha(&file), &admin).await.0, 200);
    let (st, body) = s.post(&format!("/v1/admin/skins/catalog/{id}/restore"), Some(&admin), json!({})).await;
    assert_eq!((st, body["status"].as_str()), (200, Some("ok")), "{body}");
    assert_eq!(get_file(&s, &sha(&file), &player).await.0, 200);
    let audit: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action LIKE 'skin.%'")
        .fetch_one(&s.pool)
        .await
        .unwrap();
    assert_eq!(audit, 3, "publish, remove, restore");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn requests_count_each_account_once_and_are_decided() {
    let s = Stack::start(Default::default()).await.unwrap();
    let admin = admin(&s).await;
    let (a, _) = s.create_player("a@x.test", "a", "AAAA").await;
    let (b, _) = s.create_player("b@x.test", "b", "BBBB").await;
    let url = "https://gamebanana.com/mods/123";

    let (st, r1) = s.post("/v1/skins/requests", Some(&a), json!({ "url": url, "fighter": 0 })).await;
    assert_eq!(st, 200, "{r1}");
    let (_, r2) = s.post("/v1/skins/requests", Some(&a), json!({ "url": url })).await;
    let (_, r3) = s.post("/v1/skins/requests", Some(&b), json!({ "url": format!("  {url} ") })).await;
    assert_eq!(r1["id"], r2["id"]);
    assert_eq!(r1["id"], r3["id"]);
    assert_eq!(s.post("/v1/skins/requests", Some(&a), json!({ "url": "not a link" })).await.0, 400);
    assert_eq!(s.post("/v1/skins/requests", None, json!({ "url": url })).await.0, 401);
    assert_eq!(s.get("/v1/admin/skins/requests", Some(&a)).await.0, 403);

    let (_, open) = s.get("/v1/admin/skins/requests", Some(&admin)).await;
    assert_eq!(open[0]["count"], 2, "{open}");
    assert_eq!(open[0]["fighter"], 0);
    assert_eq!(open[0]["status"], "open");

    // Approved by the publish that names it (a pack may give several skins).
    let file = skin(7);
    assert_eq!(put_file(&s, &admin, "costume", file.clone()).await.0, 201);
    let rid = r1["id"].as_i64().unwrap();
    let (st, item) = s
        .post(
            "/v1/admin/skins/catalog",
            Some(&admin),
            json!({ "manifest": manifest(&file, None, 0, "Asked"), "requestId": rid }),
        )
        .await;
    assert_eq!(st, 200, "{item}");
    let (_, all) = s.get("/v1/admin/skins/requests?status=all", Some(&admin)).await;
    assert_eq!(all[0]["status"], "approved");
    assert_eq!(all[0]["catalogIds"], json!([item["id"]]));

    let (_, other) = s.post("/v1/skins/requests", Some(&b), json!({ "url": "https://brawlm.art/s/1" })).await;
    let oid = other["id"].as_i64().unwrap();
    assert_eq!(s.post(&format!("/v1/admin/skins/requests/{oid}/reject"), Some(&admin), json!({})).await.0, 204);
    let (_, open) = s.get("/v1/admin/skins/requests", Some(&admin)).await;
    assert_eq!(open.as_array().unwrap().len(), 0, "{open}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn launchers_say_which_skins_they_have_on_and_read_the_counts() {
    let s = Stack::start(Default::default()).await.unwrap();
    let admin = admin(&s).await;
    let mut ids = Vec::new();
    for (n, name) in [(1u8, "Red"), (2, "Blue"), (3, "Green")] {
        let file = skin(n);
        assert_eq!(put_file(&s, &admin, "costume", file.clone()).await.0, 201);
        let (st, item) =
            s.post("/v1/admin/skins/catalog", Some(&admin), json!({ "manifest": manifest(&file, None, 0, name) })).await;
        assert_eq!(st, 200, "{item}");
        ids.push(item["id"].as_i64().unwrap());
    }
    let (a, _) = s.create_player("a@x.test", "alpha", "ALPH").await;
    let (b, _) = s.create_player("b@x.test", "bravo", "BRAV").await;

    // Two accounts have the first on, one the second; an id not in the catalog is left out.
    let (st, body) = s.put("/v1/me/skins", Some(&a), json!({ "build": "pplus", "ids": [ids[0], ids[1], 999_999] })).await;
    assert_eq!((st, body["count"].as_u64()), (200, Some(2)), "{body}");
    let (st, _) = s.put("/v1/me/skins", Some(&b), json!({ "build": "pplus", "ids": [ids[0], ids[0]] })).await;
    assert_eq!(st, 200);
    let (st, body) = s.get("/v1/skins/in-use?build=pplus", Some(&a)).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body["items"], json!([{ "id": ids[0], "players": 2 }, { "id": ids[1], "players": 1 }]));

    // Saying it again replaces what was said; a word older than a day no longer counts; a removed
    // entry is not counted.
    assert_eq!(s.put("/v1/me/skins", Some(&a), json!({ "build": "pplus", "ids": [ids[2]] })).await.0, 200);
    sqlx::query("UPDATE skin_use SET seen_at = now() - interval '25 hours' WHERE catalog_id = $1")
        .bind(ids[2] as i32)
        .execute(&s.pool)
        .await
        .unwrap();
    let (_, body) = s.get("/v1/skins/in-use?build=pplus", Some(&b)).await;
    assert_eq!(body["items"], json!([{ "id": ids[0], "players": 1 }]));
    assert_eq!(s.delete(&format!("/v1/admin/skins/catalog/{}?reason=x", ids[0]), Some(&admin)).await.0, 200);
    let (_, body) = s.get("/v1/skins/in-use?build=pplus", Some(&b)).await;
    assert_eq!(body["items"], json!([]));

    // Too many, not ids, no login.
    let many: Vec<i64> = (1..=65).collect();
    assert_eq!(s.put("/v1/me/skins", Some(&a), json!({ "ids": many })).await.0, 400);
    assert_eq!(s.put("/v1/me/skins", Some(&a), json!({ "ids": [0] })).await.0, 400);
    assert_eq!(s.put("/v1/me/skins", None, json!({ "ids": [] })).await.0, 401);
    assert_eq!(s.get("/v1/skins/in-use", None).await.0, 401);
}
