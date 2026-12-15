//! social/state_changes.ts: the parts of the social state that changed since the state sent
//! before, which the page puts over the state it has (`social_stateChanged`).
//!
//! The whole state went to the page on every change: with hundreds of players online, every
//! player's coming or going sent the global chat and every conversation again (about 1 MB with 20
//! conversations), and the page compared all of it (5 ms a change, measured).
//!
//! The TypeScript compares the values (`sameValue`, which skips what is the same object); here the
//! state as the page gets it is compared, which is the same thing.

use ppo_ipc::js;
use serde_json::{Map, Value};

/// `stateChanges`: every field when nothing was sent yet; a field that is gone is there as
/// `undefined`.
pub fn state_changes(before: Option<&Map<String, Value>>, now: &Map<String, Value>) -> Map<String, Value> {
    let Some(before) = before else { return now.clone() };
    let mut changes = Map::new();
    for (key, value) in now {
        if before.get(key) != Some(value) {
            changes.insert(key.clone(), value.clone());
        }
    }
    for key in before.keys() {
        if !now.contains_key(key) {
            changes.insert(key.clone(), js::undefined());
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn the_whole_state_when_nothing_was_sent_yet() {
        let now = map(json!({ "status": "online", "online": [{ "uid": "a" }] }));
        assert_eq!(state_changes(None, &now), now);
    }

    #[test]
    fn only_the_parts_whose_value_changed() {
        let before = map(json!({ "status": "online", "online": [{ "uid": "a" }], "invites": [], "conversations": {} }));
        let now = map(json!({ "status": "online", "online": [{ "uid": "a" }, { "uid": "b" }], "invites": [], "conversations": {} }));
        assert_eq!(Value::Object(state_changes(Some(&before), &now)), json!({ "online": [{ "uid": "a" }, { "uid": "b" }] }));
        assert!(state_changes(Some(&now), &now.clone()).is_empty());
    }

    #[test]
    fn a_part_that_is_gone_is_undefined() {
        let before = map(json!({ "status": "online", "modsRoom": null }));
        let now = map(json!({ "status": "online" }));
        let changes = state_changes(Some(&before), &now);
        assert_eq!(changes.keys().collect::<Vec<_>>(), ["modsRoom"]);
        assert!(js::is_undefined(&changes["modsRoom"]));
    }
}
