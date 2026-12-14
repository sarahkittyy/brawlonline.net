//! session_store.ts `_save` from two calls at once (a login while another account's session is
//! forgotten). The original's saves are not kept apart: both write the one `sessions.json.tmp`, and
//! the rename that comes second may find it gone. tests/golden/session_race.probe.ts ran the
//! TypeScript `set("a")` + `delete("old")` 200 times in a folder on C: and 200 in one on E: (this
//! PC): both answered in 194 and 166 runs; otherwise exactly one of the two failed with
//! "ENOENT: no such file or directory, rename '<dir>\sessions.json.tmp' -> '<dir>\sessions.json'"
//! (`set` 3 and 16 times, `delete` 3 and 18 times). The file always held `{"a":"plain:ta"}` and
//! nothing but `sessions.json` was left. Which happens is the threads' race, so this checks that
//! every run here is one of those outcomes, and that a failure does come (200 runs, more until one
//! fails, up to 2000): with the port's former one-save-at-a-time lock none ever did.

mod common;

use common::TempDir;
use ppo_accounts::session_store::SessionStore;
use std::collections::BTreeMap;

fn outcome(result: Result<(), String>, dir: &str) -> String {
    match result {
        Ok(()) => "ok".to_owned(),
        Err(message) => message.replace(dir, "<dir>"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_saves_at_once_end_as_the_originals_do() {
    let root = TempDir::new();
    let mut tally: BTreeMap<String, u32> = BTreeMap::new();
    let mut failed = 0;
    for run in 0..2000 {
        if run >= 200 && failed > 0 {
            break;
        }
        let dir = root.join(&run.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sessions.json");
        std::fs::write(&file, r#"{"version":1,"sessions":{"old":"plain:o"}}"#).unwrap();
        let store = std::sync::Arc::new(SessionStore::new(&file, None));
        store.load_sync();
        let (a, b) = (store.clone(), store.clone());
        let set = tokio::spawn(async move { a.set("a", "ta").await });
        let delete = tokio::spawn(async move { b.delete("old").await });
        let (set, delete) = (set.await.unwrap(), delete.await.unwrap());
        failed += usize::from(set.is_err()) + usize::from(delete.is_err());
        let dir_text = dir.to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&file).unwrap();
        let sessions = serde_json::from_str::<serde_json::Value>(&text).unwrap()["sessions"].to_string();
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        let key = format!("set: {} | delete: {} | file: {sessions} | files: {}", outcome(set, &dir_text), outcome(delete, &dir_text), left.join(","));
        *tally.entry(key).or_default() += 1;
    }
    eprintln!("{tally:#?}");
    let rename_failed = if cfg!(windows) {
        "ENOENT: no such file or directory, rename '<dir>\\sessions.json.tmp' -> '<dir>\\sessions.json'"
    } else {
        "ENOENT: no such file or directory, rename '<dir>/sessions.json.tmp' -> '<dir>/sessions.json'"
    };
    let tail = r#" | file: {"a":"plain:ta"} | files: sessions.json"#;
    let allowed = [
        format!("set: ok | delete: ok{tail}"),
        format!("set: {rename_failed} | delete: ok{tail}"),
        format!("set: ok | delete: {rename_failed}{tail}"),
    ];
    for key in tally.keys() {
        assert!(allowed.contains(key), "not an outcome of the original's: {key}\n{tally:#?}");
    }
    assert!(failed > 0, "no save failed: the saves are kept apart");
}
