//! input_delay_handoff.test.ts

use crate::support::{list, read, TempDir};
use ppo_dolphin_base::input_delay_handoff::{
    clear_input_delay_request, input_delay_request_path, write_input_delay_request, InputDelayChange,
    INPUT_DELAY_REQUEST_FILE,
};
use ppo_dolphin_base::js::{date_now, date_parse};
use serde_json::{json, Value};

fn change(input_delay: Option<f64>, offline_delay: Option<f64>) -> InputDelayChange {
    InputDelayChange { input_delay, offline_delay }
}

fn on_disk(dir: &str) -> Value {
    serde_json::from_str(&read(&input_delay_request_path(dir))).unwrap()
}

// describe("input delay hand-off")

#[tokio::test]
async fn writes_the_request_the_game_reads_and_a_newer_one_replaces_it() {
    let tmp = TempDir::new("input-delay-");
    let dir = tmp.str();
    let now = date_parse("2026-10-20T12:00:00.000Z") as i64;
    let first = write_input_delay_request(&dir, change(Some(4.0), None), now).await.unwrap();
    let second = write_input_delay_request(&dir, change(Some(0.0), None), now).await.unwrap();
    assert_ne!(second.id, first.id);
    assert_eq!(
        on_disk(&dir),
        json!({ "version": 1, "id": second.id, "inputDelay": 0, "createdAt": "2026-10-20T12:00:00.000Z" })
    );
    // No temporary file is left behind.
    assert_eq!(list(&dir), vec![INPUT_DELAY_REQUEST_FILE]);
}

#[tokio::test]
async fn refuses_what_the_game_would_ignore() {
    let tmp = TempDir::new("input-delay-");
    let dir = tmp.str();
    for bad in [-4.0, 10.0, 2.5, f64::NAN] {
        assert!(write_input_delay_request(&dir, change(Some(bad), None), date_now()).await.is_err());
        assert!(write_input_delay_request(&dir, change(None, Some(bad)), date_now()).await.is_err());
    }
    for bad in [-1.0, 2.5] {
        assert!(write_input_delay_request(&dir, change(Some(2.0), Some(bad)), date_now()).await.is_err());
    }
    assert!(write_input_delay_request(&dir, change(None, None), date_now()).await.is_err());
    assert!(list(&dir).is_empty());
}

#[tokio::test]
async fn sends_the_offline_delay_alone_or_with_the_online_one() {
    let tmp = TempDir::new("input-delay-");
    let dir = tmp.str();
    let now = date_parse("2026-12-07T12:00:00.000Z") as i64;
    let alone = write_input_delay_request(&dir, change(None, Some(1.0)), now).await.unwrap();
    assert_eq!(
        on_disk(&dir),
        json!({ "version": 1, "id": alone.id, "offlineDelay": 1, "createdAt": "2026-12-07T12:00:00.000Z" })
    );
    let both = write_input_delay_request(&dir, change(Some(3.0), Some(2.0)), now).await.unwrap();
    assert_eq!(
        on_disk(&dir),
        json!({
            "version": 1,
            "id": both.id,
            "inputDelay": 3,
            "offlineDelay": 2,
            "createdAt": "2026-12-07T12:00:00.000Z",
        })
    );
}

#[tokio::test]
async fn takes_the_profiles_minus_1_aggressive_0_normal_minus_2_smooth_and_0_frames_minus_3() {
    let tmp = TempDir::new("input-delay-");
    let dir = tmp.str();
    for profile in [-1.0, 0.0, -2.0, -3.0] {
        let req = write_input_delay_request(&dir, change(Some(profile), None), date_now()).await.unwrap();
        assert_eq!(on_disk(&dir)["inputDelay"], json!(profile as i64));
        assert_eq!(req.input_delay.map(|n| n.get()), Some(profile));
    }
}

#[tokio::test]
async fn clears_a_request_and_nothing_when_there_is_none() {
    let tmp = TempDir::new("input-delay-");
    let dir = tmp.str();
    write_input_delay_request(&dir, change(Some(2.0), None), date_now()).await.unwrap();
    clear_input_delay_request(&dir).await;
    clear_input_delay_request(&dir).await;
    assert!(list(&dir).is_empty());
}
