//! The session store's save from several calls at once (logins while another account's session is
//! forgotten). Saves go one at a time: every call answers, `sessions.json` holds every change, and
//! nothing else is left in the folder. Without that they write the one `sessions.json.tmp`
//! together, and depending on the threads the file was cut off wrong (not JSON: every account
//! signed out at the next start) or a rename failed. Eight logins at once, so that some of them
//! meet on any computer.

mod common;

use common::TempDir;
use ppo_accounts::session_store::SessionStore;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saves_at_once_all_succeed_and_the_file_holds_them_all() {
    let root = TempDir::new();
    for run in 0..100 {
        let dir = root.join(&run.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sessions.json");
        std::fs::write(&file, r#"{"version":1,"sessions":{"old":"plain:o"}}"#).unwrap();
        let store = std::sync::Arc::new(SessionStore::new(&file, None));
        store.load_sync();
        let deleting = store.clone();
        let mut saves = vec![tokio::spawn(async move { deleting.delete("old").await })];
        for i in 0..8 {
            let store = store.clone();
            saves.push(tokio::spawn(async move { store.set(&format!("a{i}"), &format!("t{i}")).await }));
        }
        for save in saves {
            assert_eq!(save.await.unwrap(), Ok(()), "run {run}");
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let data: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|err| panic!("run {run}: {err}\n{text}"));
        let sessions = data["sessions"].as_object().unwrap();
        assert_eq!(sessions.len(), 8, "run {run}: {text}");
        for i in 0..8 {
            assert_eq!(sessions[&format!("a{i}")], format!("plain:t{i}"), "run {run}");
        }
        let left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, ["sessions.json"], "run {run}");
    }
}
