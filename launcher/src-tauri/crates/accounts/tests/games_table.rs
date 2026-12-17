//! games_table against a server on this computer: the server's table goes in place and into the profile, an answer
//! the launcher can't play from leaves the table in place, and the kept copy is in place at the next start. In a test
//! program of its own: the table is the whole program's.

mod common;

use common::{Reply, Server, TempDir};
use ppo_accounts::games_table::{ask, load_kept, Asked, CACHE_FILE};
use ppo_common::games_catalog::{current_json, tables_of, BUILT_IN};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// The built-in table with a Cobalt 1.36 on 1.35's tables.
fn with_a_new_cobalt(name: &str) -> String {
    let mut table: Value = serde_json::from_str(BUILT_IN).unwrap();
    let games = table["games"].as_array_mut().unwrap();
    let at = games.iter().position(|g| g["id"] == "cobalt-1.35.2").unwrap();
    let mut new = games[at].clone();
    new["id"] = json!("cobalt-1.36");
    new["name"] = json!(name);
    new["tables"] = json!("cobalt-1.35");
    games.insert(at, new);
    table.to_string()
}

#[tokio::test]
async fn takes_the_servers_table_and_keeps_it_for_the_next_start() {
    let answer: Arc<Mutex<Reply>> = Arc::new(Mutex::new(Reply::not_found()));
    let serving = answer.clone();
    let server = Server::start(move |call| {
        assert_eq!((call.method.as_str(), call.path()), ("GET", "/v1/games"));
        match &*serving.lock().unwrap() {
            Reply::Bytes(status, body, kind) => Reply::Bytes(*status, body.clone(), *kind),
            _ => Reply::not_found(),
        }
    })
    .await;
    let client = server.client("test");
    let dir = TempDir::new();
    let set = |json: &str| *answer.lock().unwrap() = Reply::Bytes(200, json.as_bytes().to_vec(), "application/json");

    // An older server (no /v1/games): the built-in table stays, nothing is kept.
    assert_eq!(ask(&client, &dir.0).await, Asked::Failed);
    assert_eq!(current_json(), BUILT_IN);
    assert!(!dir.join(CACHE_FILE).exists());

    let table = with_a_new_cobalt("Cobalt 1.36");
    set(&table);
    assert_eq!(ask(&client, &dir.0).await, Asked::Changed);
    assert_eq!(tables_of("cobalt-1.36"), "cobalt-1.35");
    assert_eq!(std::fs::read_to_string(dir.join(CACHE_FILE)).unwrap(), table);
    assert_eq!(ask(&client, &dir.0).await, Asked::Same);

    // A table it can't play from (Project+ not first): the one in place and the kept copy stay.
    let mut bad: Value = serde_json::from_str(&table).unwrap();
    bad["games"].as_array_mut().unwrap().remove(0);
    set(&bad.to_string());
    assert_eq!(ask(&client, &dir.0).await, Asked::Failed);
    set("<html>502</html>");
    assert_eq!(ask(&client, &dir.0).await, Asked::Failed);
    assert_eq!(current_json(), table);
    assert_eq!(std::fs::read_to_string(dir.join(CACHE_FILE)).unwrap(), table);

    // The next start, before the server answers: the kept copy (here a changed one, to see it go in place).
    let kept = with_a_new_cobalt("Cobalt 1.36 (kept)");
    std::fs::write(dir.join(CACHE_FILE), &kept).unwrap();
    load_kept(&dir.0);
    assert_eq!(current_json(), kept);
}
