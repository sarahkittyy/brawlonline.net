//! Cases of src/room_files.rs (its fifth case tests the manager's `normalize_room_code`).

use ppo_common::js_value::JsValue;
use ppo_dolphin_mods::room_files::*;
use ppo_dolphin_mods::types::ModRoomRequest;

use crate::common::TempDir;

fn names(dir: &str) -> Vec<String> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

#[tokio::test]
async fn writes_a_version_1_request_with_an_id_and_no_temporary_file_is_left() {
    let dir = TempDir::new("mods-files-");
    let id = write_mod_room_request(&dir.str(), ModRoomRequest::Kick { slot: 3 }).await.unwrap();
    let body: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(&[MODS_REQUEST_FILE])).unwrap()).unwrap();
    assert_eq!(body["version"], 1);
    assert_eq!(body["id"], id.as_str());
    assert_eq!(body["op"], "kick");
    assert_eq!(body["slot"], 3);
    assert!(body["createdAt"].is_string());
    assert_eq!(names(&dir.str()), vec![MODS_REQUEST_FILE]);
}

#[tokio::test]
async fn reads_dolphins_status_and_nothing_for_a_missing_broken_or_other_version_file() {
    let dir = TempDir::new("mods-files-");
    assert_eq!(read_mod_room_status(&dir.str()).await, None);
    std::fs::write(dir.join(&[MODS_STATUS_FILE]), "{not json").unwrap();
    assert_eq!(read_mod_room_status(&dir.str()).await, None);
    std::fs::write(dir.join(&[MODS_STATUS_FILE]), r#"{"version":2}"#).unwrap();
    assert_eq!(read_mod_room_status(&dir.str()).await, None);
    let now = ppo_common::js_date::to_iso_string(ppo_common::js::date_now()).unwrap();
    let status = serde_json::json!({
        "version": 1,
        "kind": "host",
        "state": "in",
        "error": "",
        "room": { "code": "KFQB", "public": true, "build": { "hash": "ab", "name": "x" }, "host": 1, "you": 1, "slots": [] },
        "session": { "phase": "running", "players": 1 },
        "lastRequest": null,
        "pid": 7,
        "updatedAt": now,
    });
    std::fs::write(dir.join(&[MODS_STATUS_FILE]), status.to_string()).unwrap();
    // (in its order: JsValue's own == takes an object as a map)
    ppo_common::assert_json_eq!(read_mod_room_status(&dir.str()).await, Some(JsValue::from_wire(&status)));
}

#[test]
fn calls_a_status_fresh_for_15_s() {
    let tz = chrono_tz::Tz::UTC;
    let now = ppo_common::js_date::date_parse("2026-10-12T20:00:20Z", &tz);
    assert!(is_fresh_status("2026-10-12T20:00:10Z", now, &tz));
    assert!(!is_fresh_status("2026-10-12T20:00:00Z", now, &tz));
    assert!(!is_fresh_status("not a date", now, &tz));
}

#[tokio::test]
async fn clears_both_files() {
    let dir = TempDir::new("mods-files-");
    std::fs::write(dir.join(&[MODS_STATUS_FILE]), "{}").unwrap();
    std::fs::write(dir.join(&[MODS_REQUEST_FILE]), "{}").unwrap();
    clear_mod_room_files(&dir.str()).await;
    assert_eq!(names(&dir.str()), Vec::<String>::new());
    clear_mod_room_files(&dir.str()).await;
}

mod normalize_room_code {
    use ppo_dolphin_mods::mods_manager::normalize_room_code;

    #[test]
    fn takes_letters_and_digits_in_any_case_and_nothing_else() {
        assert_eq!(normalize_room_code(" kfqb ").as_deref(), Some("KFQB"));
        assert_eq!(normalize_room_code("K"), None);
        assert_eq!(normalize_room_code("KF QB"), None);
        assert_eq!(normalize_room_code("ABCD#1"), None);
    }
}
