//! last_online_delay.test.ts

use ppo_dolphin_base::last_online_delay::online_delay_of;
use serde_json::json;

// describe("onlineDelayOf")

#[test]
fn reads_the_running_online_games_delay_from_game_status_json() {
    assert_eq!(online_delay_of(&json!({ "state": "busy", "inputDelay": { "setting": 0, "current": 2, "offline": 1 } })), Some(2));
    assert_eq!(online_delay_of(&json!({ "state": "busy", "inputDelay": { "setting": -3, "current": 0 } })), Some(0));
}

#[test]
fn is_null_outside_an_online_game_and_for_anything_odd() {
    assert_eq!(online_delay_of(&json!({ "state": "idle", "inputDelay": { "setting": 0, "current": null } })), None);
    assert_eq!(online_delay_of(&json!({ "state": "idle" })), None);
    assert_eq!(online_delay_of(&json!(null)), None);
    for current in [json!(-1), json!(10), json!(1.5), json!("2")] {
        assert_eq!(online_delay_of(&json!({ "inputDelay": { "current": current } })), None);
    }
}
