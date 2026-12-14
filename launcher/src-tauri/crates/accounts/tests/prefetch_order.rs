//! accounts_manager.ts `prefetchAtStart`: `publicUser`'s `fetch` is called at once and `me`'s after
//! the session's async read, so the server gets the public user's request first. The TypeScript
//! against a TCP server on this PC (accounts_manager.ts with Node's fetch, a new manager and new
//! connections each time): in 40 runs of 40 the public user's connection was accepted first and its
//! request read first.

mod common;

use common::{Reply, Server, TempDir, UID};
use ppo_accounts::client::AccountsHttpClient;
use ppo_accounts::session_store::SessionStore;
use ppo_accounts::AccountsManager;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_public_user_is_asked_for_before_the_account() {
    let dir = TempDir::new();
    let server = Server::start(|_| Reply::json(200, json!({}))).await;
    let store = Arc::new(SessionStore::new(dir.join("s.json"), None));
    store.set(UID, "tok").await.unwrap();
    let mut orders = Vec::new();
    for run in 0..20 {
        // A new manager each time: new connections, as at a start.
        let manager = AccountsManager::new(AccountsHttpClient::new(server.url(), "test"), store.clone());
        manager.prefetch_at_start(UID);
        let started = Instant::now();
        while server.calls().len() < 2 * (run + 1) {
            assert!(started.elapsed() < Duration::from_secs(60), "the requests did not arrive");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let calls = server.calls();
        orders.push(calls[2 * run..].iter().map(|call| call.path().to_owned()).collect::<Vec<_>>());
    }
    let expected = vec![format!("/user/{UID}"), "/v1/me".to_owned()];
    assert!(orders.iter().all(|order| *order == expected), "{orders:?}");
}
