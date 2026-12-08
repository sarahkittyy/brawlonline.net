//! End-to-end: a lobby's save (`accounts::room_saves`, docs/design/room-lobby.md decision 5). A
//! host's pack is stored once under its SHA-256 and fetched by a starter; bytes under another key,
//! a pack carrying collect.vff, a bad key and a logged-out call are refused.

use e2e::Stack;

/// A pack of `files` (name, size), its deflated part a stand-in, and its key in hex.
fn pack(files: &[(&str, u32)], seed: u8) -> (Vec<u8>, String) {
    use sha2::{Digest, Sha256};
    let mut out = b"BOSV\x01".to_vec();
    out.push(files.len() as u8);
    for (name, size) in files {
        out.push(name.len() as u8);
        out.extend(name.as_bytes());
        out.extend(size.to_le_bytes());
    }
    out.extend([0x03, 0x00, seed]);
    let key = Sha256::digest(&out).iter().map(|b| format!("{b:02x}")).collect();
    (out, key)
}

async fn put(s: &Stack, key: &str, token: Option<&str>, body: Vec<u8>) -> u16 {
    let mut req = s.http.put(s.url(&format!("/v1/room-saves/{key}"))).body(body);
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    req.send().await.expect("http").status().as_u16()
}

async fn fetch(s: &Stack, key: &str, token: Option<&str>) -> (u16, Vec<u8>) {
    let mut req = s.http.get(s.url(&format!("/v1/room-saves/{key}")));
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    let resp = req.send().await.expect("http");
    let status = resp.status().as_u16();
    (status, resp.bytes().await.unwrap_or_default().to_vec())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn host_uploads_starter_fetches() {
    let s = Stack::start(Default::default()).await.unwrap();
    let (host, _) = s.create_player("host@x.test", "host", "HOST").await;
    let (starter, _) = s.create_player("starter@x.test", "starter", "STRT").await;
    let (body, key) = pack(&[("autosv0.bin", 50_816), ("banner.bin", 29_344)], 1);

    assert_eq!(fetch(&s, &key, Some(&starter)).await.0, 404, "nothing yet");
    assert_eq!(put(&s, &key, Some(&host), body.clone()).await, 201);
    assert_eq!(put(&s, &key, Some(&starter), body.clone()).await, 200, "already there");
    let (st, got) = fetch(&s, &key, Some(&starter)).await;
    assert_eq!(st, 200);
    assert_eq!(got, body);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM room_saves").fetch_one(&s.pool).await.unwrap();
    assert_eq!(rows, 1);

    // Other bytes under this key, a pack with collect.vff, a bad key, no login.
    let (other, other_key) = pack(&[("autosv0.bin", 10)], 2);
    assert_eq!(put(&s, &key, Some(&host), other.clone()).await, 400);
    let (vff, vff_key) = pack(&[("autosv0.bin", 10), ("collect.vff", 14_630_912)], 3);
    assert_eq!(put(&s, &vff_key, Some(&host), vff).await, 400);
    assert_eq!(put(&s, "NOTHEX", Some(&host), other.clone()).await, 400);
    assert_eq!(put(&s, &other_key, None, other.clone()).await, 401);
    assert_eq!(fetch(&s, &key, None).await.0, 401);
    assert_eq!(fetch(&s, &other_key, Some(&starter)).await.0, 404);
}
