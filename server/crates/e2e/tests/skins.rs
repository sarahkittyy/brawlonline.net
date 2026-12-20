//! End-to-end: skins online (`accounts::skins`, docs/design/skins-sync.md, card 2202). A skin is
//! stored once under its SHA-256 after skin_check's checks and fetched by another player; an
//! account shares at most 5; reports are kept; mm's match found carries each player's shared skins
//! of the match's build, never a taken-down one.

use e2e::{creds, Stack, StackOptions};
use mmclient::{SearchOptions, Status};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use skin_check::fixtures::{bones, costume, lz11_literals};

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A costume that passes the checks, different for each `seed`, and its key.
fn skin(seed: u8) -> (Vec<u8>, String) {
    let file = lz11_literals(&costume(&bones(4), seed));
    let key = sha(&file);
    (file, key)
}

async fn put_skin(s: &Stack, key: &str, token: Option<&str>, body: Vec<u8>) -> (u16, Value) {
    let mut req = s.http.put(s.url(&format!("/v1/skins/{key}"))).body(body);
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    let resp = req.send().await.expect("http");
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap_or(Value::Null))
}

async fn get_skin(s: &Stack, key: &str, token: Option<&str>) -> (u16, Vec<u8>, String) {
    let mut req = s.http.get(s.url(&format!("/v1/skins/{key}")));
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    let resp = req.send().await.expect("http");
    let status = resp.status().as_u16();
    let cache = resp.headers().get("cache-control").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    (status, resp.bytes().await.unwrap_or_default().to_vec(), cache)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_skin_is_stored_once_and_fetched() {
    let s = Stack::start(Default::default()).await.unwrap();
    let (alice, _) = s.create_player("alice@x.test", "alice", "ALIC").await;
    let (bob, _) = s.create_player("bob@x.test", "bob", "BOB").await;
    let (file, key) = skin(1);

    assert_eq!(get_skin(&s, &key, Some(&bob)).await.0, 404, "nothing yet");
    assert_eq!(put_skin(&s, &key, Some(&alice), file.clone()).await.0, 201);
    assert_eq!(put_skin(&s, &key, Some(&bob), file.clone()).await.0, 200, "already there");
    let (status, got, cache) = get_skin(&s, &key, Some(&bob)).await;
    assert_eq!(status, 200);
    assert_eq!(got, file);
    assert!(cache.contains("immutable"), "{cache}");
    let (size, unpacked, skeleton): (i32, i32, String) =
        sqlx::query_as("SELECT size, unpacked, skeleton FROM skins WHERE sha256 = $1")
            .bind(&key)
            .fetch_one(&s.pool)
            .await
            .unwrap();
    assert_eq!(size as usize, file.len());
    assert!(unpacked as usize > 0 && unpacked as usize <= file.len());
    assert_eq!(skeleton.len(), 64);

    // Other bytes under the key, a file that is not a costume, a bad key, too large, no login.
    let (other, other_key) = skin(2);
    let (st, body) = put_skin(&s, &key, Some(&alice), other.clone()).await;
    assert_eq!((st, body["error"]["code"].as_str()), (400, Some("bad_skin")), "{body}");
    let junk = b"PK\x03\x04 a zip, not a costume, long enough to look like something".to_vec();
    let (st, body) = put_skin(&s, &sha(&junk), Some(&alice), junk).await;
    assert_eq!(st, 400);
    assert!(body["error"]["message"].as_str().unwrap_or("").contains("not a costume"), "{body}");
    let mut bones_loop = costume(&bones(3), 9);
    // (the root's parent offset pointed at the last bone: a loop)
    let first_bone = bones_loop.windows(4).position(|w| w == b"MDL0").unwrap() + 0x10 + 11 * 4 + 4 + 0x40 + 8 + 4 * 16;
    let to_last = (2 * 0xD0) as u32;
    bones_loop[first_bone + 0x5C..first_bone + 0x60].copy_from_slice(&to_last.to_be_bytes());
    let (st, body) = put_skin(&s, &sha(&bones_loop), Some(&alice), bones_loop).await;
    assert_eq!(st, 400, "{body}");
    assert!(body["error"]["message"].as_str().unwrap_or("").contains("loop"), "{body}");
    assert_eq!(put_skin(&s, "NOTHEX", Some(&alice), other.clone()).await.0, 400);
    let big = vec![0x11u8; skin_check::MAX_STORED + 1];
    assert_eq!(put_skin(&s, &sha(&big), Some(&alice), big).await.0, 413);
    assert_eq!(put_skin(&s, &other_key, None, other.clone()).await.0, 401);
    assert_eq!(get_skin(&s, &key, None).await.0, 401);
    assert_eq!(get_skin(&s, &other_key, Some(&bob)).await.0, 404);

    // Taken down: gone for everyone, and never stored again.
    sqlx::query("UPDATE skins SET status = 'removed' WHERE sha256 = $1").bind(&key).execute(&s.pool).await.unwrap();
    assert_eq!(get_skin(&s, &key, Some(&bob)).await.0, 410);
    assert_eq!(put_skin(&s, &key, Some(&alice), file).await.0, 410);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_shares_at_most_five_and_skins_can_be_reported() {
    let s = Stack::start(Default::default()).await.unwrap();
    let (alice, _) = s.create_player("alice@x.test", "alice", "ALIC").await;
    let (bob, _) = s.create_player("bob@x.test", "bob", "BOB").await;
    let mut keys = Vec::new();
    for seed in 1..=6 {
        let (file, key) = skin(seed);
        assert_eq!(put_skin(&s, &key, Some(&alice), file).await.0, 201);
        keys.push(key);
    }
    let entry = |k: &str, fighter: u8| json!({ "sha256": k, "game": "", "fighter": fighter, "baseSlot": 2 });
    let six: Vec<Value> = keys.iter().enumerate().map(|(i, k)| entry(k, i as u8)).collect();
    let (st, body) = s.put("/v1/me/skins", Some(&alice), json!({ "skins": six })).await;
    assert_eq!((st, body["error"]["code"].as_str()), (400, Some("too_many_skins")), "{body}");
    let five: Vec<Value> = six[..5].iter().rev().cloned().collect();
    let (st, body) = s.put("/v1/me/skins", Some(&alice), json!({ "skins": five })).await;
    assert_eq!(st, 200, "{body}");
    let got: Vec<&str> = body["skins"].as_array().unwrap().iter().map(|e| e["sha256"].as_str().unwrap()).collect();
    assert_eq!(got, keys[..5].iter().rev().map(String::as_str).collect::<Vec<_>>(), "in the order given");
    assert!(body["skins"][0]["size"].as_i64().unwrap() > 0);
    let (st, mine) = s.get("/v1/me/skins", Some(&alice)).await;
    assert_eq!((st, &mine), (200, &body));
    assert_eq!(s.get("/v1/me/skins", Some(&bob)).await.1, json!({ "skins": [] }));

    // A file the server lacks, one listed twice, a fighter out of range: refused, the list kept.
    let unknown = "0".repeat(64);
    let (st, body) = s.put("/v1/me/skins", Some(&alice), json!({ "skins": [entry(&unknown, 1)] })).await;
    assert_eq!((st, body["error"]["code"].as_str()), (400, Some("unknown_skin")), "{body}");
    let (st, _) =
        s.put("/v1/me/skins", Some(&alice), json!({ "skins": [entry(&keys[0], 1), entry(&keys[0], 2)] })).await;
    assert_eq!(st, 400);
    let (st, _) = s.put("/v1/me/skins", Some(&alice), json!({ "skins": [entry(&keys[0], 200)] })).await;
    assert_eq!(st, 400);
    assert_eq!(s.get("/v1/me/skins", Some(&alice)).await.1["skins"].as_array().unwrap().len(), 5);

    // Reports: one per account and file.
    let report = |k: &str| format!("/v1/skins/{k}/report");
    assert_eq!(s.post(&report(&keys[0]), Some(&bob), json!({ "reason": "  " })).await.0, 400);
    assert_eq!(s.post(&report(&keys[0]), Some(&bob), json!({ "reason": "offensive" })).await.0, 204);
    assert_eq!(s.post(&report(&keys[0]), Some(&bob), json!({ "reason": "again" })).await.0, 204);
    assert_eq!(s.post(&report(&unknown), Some(&bob), json!({ "reason": "x" })).await.0, 404);
    assert_eq!(s.post(&report(&keys[0]), None, json!({ "reason": "x" })).await.0, 401);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM skin_reports").fetch_one(&s.pool).await.unwrap();
    assert_eq!(n, 1);
}

async fn direct_match(stack: &Stack, a: &e2e::UserJson, b: &e2e::UserJson) -> Vec<common::proto::Player> {
    let oa = SearchOptions::direct(stack.mm_addr, creds(a), &b.connect_code);
    let ob = SearchOptions::direct(stack.mm_addr, creds(b), &a.connect_code);
    let (ra, rb) = tokio::join!(
        tokio::task::spawn_blocking(move || mmclient::search(&oa)),
        tokio::task::spawn_blocking(move || mmclient::search(&ob))
    );
    let (ra, rb) = (ra.unwrap().unwrap(), rb.unwrap().unwrap());
    assert_eq!(ra.status, Status::Matched, "{ra:?}");
    assert_eq!(rb.status, Status::Matched, "{rb:?}");
    let pa = ra.ticket_response.unwrap().players.unwrap();
    let pb = rb.ticket_response.unwrap().players.unwrap();
    for (x, y) in pa.iter().zip(&pb) {
        assert_eq!(x.skins, y.skins, "both players get the same lists");
    }
    pa
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn match_found_carries_the_shared_skins_of_the_build() {
    // (two searches in a row by one account: no ticket interval)
    let engine = mm::engine::EngineConfig { ticket_interval: std::time::Duration::ZERO, ..Default::default() };
    let stack = Stack::start(StackOptions { engine, ..Default::default() }).await.unwrap();
    let (alice_token, alice) = stack.create_player("alice@x.test", "alice", "ALIC").await;
    let (_, bob) = stack.create_player("bob@x.test", "bob", "BOB").await;
    let (mut keys, mut sizes) = (Vec::new(), Vec::new());
    for seed in 1..=3 {
        let (file, key) = skin(seed);
        assert_eq!(put_skin(&stack, &key, Some(&alice_token), file.clone()).await.0, 201);
        keys.push(key);
        sizes.push(file.len() as u32);
    }
    let list = json!({ "skins": [
        { "sha256": keys[0], "game": "", "fighter": 9, "baseSlot": 0 },
        { "sha256": keys[1], "game": "cobalt-1.34", "fighter": 9, "baseSlot": 1 },
        { "sha256": keys[2], "game": "", "fighter": 21, "baseSlot": 4 },
    ] });
    assert_eq!(stack.put("/v1/me/skins", Some(&alice_token), list).await.0, 200);

    let players = direct_match(&stack, &alice, &bob).await;
    let of = |uid: &str| players.iter().find(|p| p.uid == uid).unwrap().skins.clone();
    let pplus = vec![
        common::skins::SharedSkin { sha256: keys[0].clone(), fighter: 9, base_slot: 0, size: sizes[0] },
        common::skins::SharedSkin { sha256: keys[2].clone(), fighter: 21, base_slot: 4, size: sizes[2] },
    ];
    assert_eq!(of(&alice.uid), pplus, "P+'s two, not Cobalt's");
    assert!(of(&bob.uid).is_empty());

    // Taken down: no later match names it.
    sqlx::query("UPDATE skins SET status = 'removed' WHERE sha256 = $1")
        .bind(&keys[0])
        .execute(&stack.pool)
        .await
        .unwrap();
    let players = direct_match(&stack, &alice, &bob).await;
    let alice_skins = players.iter().find(|p| p.uid == alice.uid).unwrap().skins.clone();
    assert_eq!(alice_skins, pplus[1..].to_vec());
    stack.shutdown().await;
}
