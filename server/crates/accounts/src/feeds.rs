//! The lists launchers used to poll, streamed on the social stream instead (`docs/social-protocol.md` §3.5):
//! Home's room list (`rooms`, what `GET /v1/rooms` answers) and Spectate's live games (`live`, what `GET /v1/live`
//! answers). A launcher asks for them with `POST /v1/social/feeds`; it then gets the whole list (`full`), only what
//! changed after it (`patch`), and the whole list again every [`FULL_EVERY`], so a launcher whose copy went wrong
//! somehow is right again within a minute.
//!
//! Before this, every launcher read the room list every 4 s and the live games every 3 s (Spectate, and every 20 s for
//! the sidebar's count): both lists grow with the players online, so the traffic grew with their square. On
//! 2026-12-12, at about 540 online, `/v1/rooms` averaged 129 KB (it carried the live games too, unread) and `/v1/live`
//! 138 KB: about 20 GB an hour.
//!
//! A patch is an object of the top-level fields that changed: a plain field holds its new value (`null`: gone); a
//! keyed list ([`KEYED`]) holds a [`diff_keyed`] object.

use std::time::Duration;

use serde_json::{json, Map, Value};

/// The whole list again this often, whatever changed.
pub const FULL_EVERY: Duration = Duration::from_secs(60);

/// The lists sent as changes by key: (field, the key field of its items).
pub const KEYED: [(&str, &str); 3] = [("rooms", "code"), ("modRooms", "code"), ("games", "id")];

/// Fields only a `full` carries: they change on every snapshot and nothing needs them between two.
pub const FULL_ONLY: [&str; 1] = ["updatedAt"];

fn key_of<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    item.get(key).and_then(Value::as_str)
}

/// What turns list `old` into `new`, items told apart by their `key` field; `None` when they are the same.
///
/// `{"remove": [keys], "update": [items], "insert": [{"at": i, "item": item}], "order": [keys]}`, each only when not
/// empty. Apply in that order: drop `remove`, replace each `update` item in place by its key, then either put every
/// item in `order`'s order (it lists them all, inserted ones too) or, without `order`, insert each `insert` item at its
/// index `at` of the new list, lowest first. `order` comes only when the items kept changed places among themselves.
/// Items without the key, or with one used twice, can't be told apart: the whole list comes as `{"all": [...]}`.
pub fn diff_keyed(old: &[Value], new: &[Value], key: &str) -> Option<Value> {
    if old == new {
        return None;
    }
    let keys = |list: &[Value]| -> Option<Vec<String>> {
        let ks: Vec<String> = list.iter().map(|i| key_of(i, key).map(str::to_string)).collect::<Option<_>>()?;
        let mut sorted: Vec<&String> = ks.iter().collect();
        sorted.sort();
        sorted.dedup();
        (sorted.len() == ks.len()).then_some(ks)
    };
    let (Some(old_keys), Some(new_keys)) = (keys(old), keys(new)) else {
        return Some(json!({ "all": new }));
    };
    let old_at: std::collections::HashMap<&str, usize> =
        old_keys.iter().enumerate().map(|(i, k)| (k.as_str(), i)).collect();
    let new_set: std::collections::HashSet<&str> = new_keys.iter().map(String::as_str).collect();
    let remove: Vec<&str> = old_keys.iter().map(String::as_str).filter(|k| !new_set.contains(k)).collect();
    let mut update = Vec::new();
    let mut insert = Vec::new();
    let mut kept = Vec::new();
    for (i, (k, item)) in new_keys.iter().zip(new).enumerate() {
        match old_at.get(k.as_str()) {
            Some(&j) => {
                kept.push(j);
                if old[j] != *item {
                    update.push(item.clone());
                }
            }
            None => insert.push(json!({ "at": i, "item": item })),
        }
    }
    let mut out = Map::new();
    if !remove.is_empty() {
        out.insert("remove".into(), json!(remove));
    }
    if !update.is_empty() {
        out.insert("update".into(), Value::Array(update));
    }
    if !insert.is_empty() {
        out.insert("insert".into(), Value::Array(insert));
    }
    // The kept items' old places, in their new order: rising unless they moved among themselves.
    if kept.windows(2).any(|w| w[0] > w[1]) {
        out.insert("order".into(), json!(new_keys));
    }
    Some(Value::Object(out))
}

/// The patch from object `old` to object `new` (see the module docs); `None` when nothing a patch carries changed.
pub fn diff(old: &Map<String, Value>, new: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    for (k, v) in new {
        if FULL_ONLY.contains(&k.as_str()) {
            continue;
        }
        let before = old.get(k);
        if before == Some(v) {
            continue;
        }
        let keyed = KEYED.iter().find(|(f, _)| f == k).map(|(_, key)| *key);
        match (keyed, before, v) {
            (Some(key), Some(Value::Array(a)), Value::Array(b)) => {
                if let Some(d) = diff_keyed(a, b, key) {
                    out.insert(k.clone(), d);
                }
            }
            // A keyed list that wasn't one before: the whole of it.
            (Some(_), _, Value::Array(b)) => {
                out.insert(k.clone(), json!({ "all": b }));
            }
            _ => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    for k in old.keys() {
        if !new.contains_key(k) && !FULL_ONLY.contains(&k.as_str()) {
            out.insert(k.clone(), Value::Null);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Applies [`diff`]'s patch to `base`, as a launcher does (the tests check the two agree).
pub fn apply(base: &mut Map<String, Value>, patch: &Map<String, Value>) {
    for (k, v) in patch {
        let keyed = KEYED.iter().find(|(f, _)| f == k).map(|(_, key)| *key);
        match (keyed, v) {
            (_, Value::Null) => {
                base.remove(k);
            }
            (Some(key), Value::Object(d)) => {
                let list = match base.get_mut(k) {
                    Some(Value::Array(a)) => std::mem::take(a),
                    _ => Vec::new(),
                };
                base.insert(k.clone(), Value::Array(apply_keyed(list, d, key)));
            }
            _ => {
                base.insert(k.clone(), v.clone());
            }
        }
    }
}

/// Applies [`diff_keyed`]'s object to `list`.
pub fn apply_keyed(mut list: Vec<Value>, d: &Map<String, Value>, key: &str) -> Vec<Value> {
    if let Some(Value::Array(all)) = d.get("all") {
        return all.clone();
    }
    let arr = |f: &str| d.get(f).and_then(Value::as_array).cloned().unwrap_or_default();
    let remove: Vec<String> = arr("remove").iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
    list.retain(|i| key_of(i, key).is_none_or(|k| !remove.iter().any(|r| r == k)));
    for u in arr("update") {
        if let Some(k) = key_of(&u, key) {
            if let Some(slot) = list.iter_mut().find(|i| key_of(i, key) == Some(k)) {
                *slot = u.clone();
            }
        }
    }
    let inserts: Vec<(usize, Value)> = arr("insert")
        .into_iter()
        .filter_map(|e| Some((e.get("at")?.as_u64()? as usize, e.get("item")?.clone())))
        .collect();
    if let Some(order) = d.get("order").and_then(Value::as_array) {
        let mut items: Vec<Value> = list;
        items.extend(inserts.into_iter().map(|(_, i)| i));
        return order
            .iter()
            .filter_map(|k| {
                let k = k.as_str()?;
                let at = items.iter().position(|i| key_of(i, key) == Some(k))?;
                Some(items.swap_remove(at))
            })
            .collect();
    }
    let mut inserts = inserts;
    inserts.sort_by_key(|(at, _)| *at);
    for (at, item) in inserts {
        let at = at.min(list.len());
        list.insert(at, item);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(code: &str, players: u32) -> Value {
        json!({ "code": code, "players": players })
    }

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    /// `diff` then `apply` gives `new` back (without the full-only fields).
    fn round_trip(old: Value, new: Value) -> Option<Map<String, Value>> {
        let (old, new) = (obj(old), obj(new));
        let patch = diff(&old, &new);
        let mut got = old.clone();
        if let Some(p) = &patch {
            apply(&mut got, p);
        }
        let mut want = new.clone();
        for f in FULL_ONLY {
            got.remove(f);
            want.remove(f);
        }
        assert_eq!(got, want);
        patch
    }

    #[test]
    fn nothing_changed_is_no_patch() {
        let a = json!({ "online": 3, "rooms": [room("AAAA", 2)], "updatedAt": "1" });
        let b = json!({ "online": 3, "rooms": [room("AAAA", 2)], "updatedAt": "2" });
        assert_eq!(round_trip(a, b), None);
    }

    #[test]
    fn plain_fields_and_gone_ones() {
        let p = round_trip(
            json!({ "online": 3, "queues": { "ranked": 1 }, "yourRoom": { "code": "AAAA" } }),
            json!({ "online": 4, "queues": { "ranked": 1 } }),
        )
        .unwrap();
        assert_eq!(Value::Object(p), json!({ "online": 4, "yourRoom": null }));
    }

    #[test]
    fn rooms_change_by_code() {
        let old = json!({ "rooms": [room("AAAA", 1), room("BBBB", 2), room("CCCC", 3)] });
        // BBBB gone, CCCC changed, DDDD new at the front: the kept ones keep their order, so no `order`.
        let new = json!({ "rooms": [room("DDDD", 1), room("AAAA", 1), room("CCCC", 4)] });
        let p = round_trip(old, new).unwrap();
        assert_eq!(
            p["rooms"],
            json!({ "remove": ["BBBB"], "update": [room("CCCC", 4)], "insert": [{ "at": 0, "item": room("DDDD", 1) }] })
        );
    }

    #[test]
    fn moves_send_the_order() {
        let old = json!({ "rooms": [room("AAAA", 1), room("BBBB", 2), room("CCCC", 3)] });
        let new = json!({ "rooms": [room("CCCC", 3), room("EEEE", 0), room("AAAA", 1)] });
        let p = round_trip(old, new).unwrap();
        assert_eq!(p["rooms"]["order"], json!(["CCCC", "EEEE", "AAAA"]));
        assert_eq!(p["rooms"]["remove"], json!(["BBBB"]));
    }

    #[test]
    fn inserts_in_several_places() {
        let old = json!({ "games": [{ "id": "b" }, { "id": "d" }] });
        let new = json!({ "games": [{ "id": "a" }, { "id": "b" }, { "id": "c" }, { "id": "d" }, { "id": "e" }] });
        let p = round_trip(old, new).unwrap();
        assert!(p["games"].get("order").is_none());
    }

    #[test]
    fn a_list_appearing_or_without_keys_comes_whole() {
        let p = round_trip(json!({}), json!({ "modRooms": [room("AAAA", 1)] })).unwrap();
        assert_eq!(p["modRooms"], json!({ "all": [room("AAAA", 1)] }));
        let p = round_trip(json!({ "rooms": [room("AAAA", 1)] }), json!({ "rooms": [{ "players": 2 }] })).unwrap();
        assert_eq!(p["rooms"], json!({ "all": [{ "players": 2 }] }));
        let dup = json!({ "rooms": [room("AAAA", 1), room("AAAA", 2)] });
        let p = round_trip(json!({ "rooms": [room("AAAA", 1)] }), dup).unwrap();
        assert!(p["rooms"].get("all").is_some());
    }

    #[test]
    fn many_random_lists_round_trip() {
        // A small deterministic generator: lists of up to 12 of 16 keys, shuffled, with changed items.
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..2000 {
            let make = |next: &mut dyn FnMut() -> u64| {
                let mut keys: Vec<u64> = (0..16).collect();
                for i in (1..keys.len()).rev() {
                    keys.swap(i, (next() % (i as u64 + 1)) as usize);
                }
                let n = (next() % 13) as usize;
                Value::Array(keys[..n].iter().map(|k| json!({ "id": k.to_string(), "v": next() % 3 })).collect())
            };
            let a = make(&mut next);
            let b = make(&mut next);
            round_trip(json!({ "games": a }), json!({ "games": b }));
        }
    }
}
