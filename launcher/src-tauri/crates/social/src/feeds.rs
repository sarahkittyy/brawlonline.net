//! social/feeds.ts.
//!
//! The lists the launcher used to poll, streamed on the social stream instead (docs/social-protocol.md §3.5): Home's
//! room list (`rooms`, what `GET /v1/rooms` answers) and Spectate's live games (`live`, `GET /v1/live?builds=1`). The
//! launcher asks for them (`POST /v1/social/feeds`) and gets the whole list (`full`), then only what changed (`patch`),
//! and the whole list again every minute. The server's side is accounts' `feeds.rs`; this applies its patches the same
//! way (its `apply`).

use serde_json::{Map, Value};

pub type Obj = Map<String, Value>;

/// The lists sent as changes by key: field -> the key field of its items.
///
/// `KEYED[k]` in the TypeScript is a read of a plain object, so it also finds what every object
/// inherits: for a field named `toString` (or `constructor`, `__proto__`, ...) with an object as its
/// value the patch is applied as a keyed list too, by a key no item has (the function as a string).
/// Kept, so that the same patch gives the same list.
pub fn keyed(field: &str) -> Option<String> {
    match field {
        "rooms" | "modRooms" => Some("code".into()),
        "games" => Some("id".into()),
        "__proto__" => Some("[object Object]".into()),
        "constructor" => Some("function Object() { [native code] }".into()),
        "__defineGetter__" | "__defineSetter__" | "hasOwnProperty" | "__lookupGetter__" | "__lookupSetter__"
        | "isPrototypeOf" | "propertyIsEnumerable" | "toString" | "valueOf" | "toLocaleString" => {
            Some(format!("function {field}() {{ [native code] }}"))
        }
        _ => None,
    }
}

fn key_of<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    item.as_object()?.get(key)?.as_str()
}

/// Applies a keyed list's changes: `{all}` replaces it; otherwise drop `remove`, replace each `update` item in place by
/// its key, then put every item in `order`'s order when it comes (it lists them all), or else insert each `insert` item
/// at its index `at`, lowest first.
pub fn apply_keyed(list: &[Value], d: &Obj, key: &str) -> Vec<Value> {
    if let Some(all) = d.get("all").and_then(Value::as_array) {
        return all.clone();
    }
    let arr = |f: &str| d.get(f).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let remove: Vec<&str> = arr("remove").iter().filter_map(Value::as_str).collect();
    let mut out: Vec<Value> = list.iter().filter(|i| key_of(i, key).is_none_or(|k| !remove.contains(&k))).cloned().collect();
    for u in arr("update") {
        let Some(k) = key_of(u, key) else { continue };
        if let Some(at) = out.iter().position(|i| key_of(i, key) == Some(k)) {
            out[at] = u.clone();
        }
    }
    let mut inserts: Vec<(f64, &Value)> = arr("insert")
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|e| {
            let at = e.get("at")?.as_f64().filter(|at| at.fract() == 0.0 && *at >= 0.0)?;
            Some((at, e.get("item")?))
        })
        .collect();
    if let Some(order) = d.get("order").and_then(Value::as_array) {
        let mut by_key: Vec<(&str, &Value)> = Vec::new();
        for i in out.iter().chain(inserts.iter().map(|(_, item)| *item)) {
            if let Some(k) = key_of(i, key) {
                match by_key.iter_mut().find(|(had, _)| *had == k) {
                    Some(entry) => entry.1 = i,
                    None => by_key.push((k, i)),
                }
            }
        }
        let mut ordered = Vec::new();
        for k in order.iter().filter_map(Value::as_str) {
            if let Some(at) = by_key.iter().position(|(had, _)| *had == k) {
                ordered.push(by_key.remove(at).1.clone());
            }
        }
        return ordered;
    }
    inserts.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (at, item) in inserts {
        let at = if at < out.len() as f64 { at as usize } else { out.len() };
        out.insert(at, item.clone());
    }
    out
}

/// Applies a patch to `base` (a new object): a field's new value, `null` for gone, a keyed list's changes.
pub fn apply_patch(base: &Obj, patch: &Obj) -> Obj {
    let mut out = base.clone();
    for (k, v) in patch {
        // `out.__proto__ = v` on a JavaScript object that has no such key of its own sets what it
        // inherits from, which nobody sees: nothing changes.
        if k == "__proto__" && !out.contains_key(k) {
            continue;
        }
        let key = keyed(k);
        if v.is_null() {
            out.shift_remove(k);
        } else if let (Some(key), Some(d)) = (key, v.as_object()) {
            let list = out.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            let next = apply_keyed(list, d, &key);
            out.insert(k.clone(), Value::Array(next));
        } else {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

/// A feed event's list: `full` replaces the copy, `patch` changes it; `None` for anything else.
pub fn apply_feed_event(copy: Option<&Obj>, ev: &Value) -> Option<Obj> {
    let ev = ev.as_object()?;
    if let Some(full) = ev.get("full").and_then(Value::as_object) {
        return Some(full.clone());
    }
    match (ev.get("patch").and_then(Value::as_object), copy) {
        (Some(patch), Some(copy)) => Some(apply_patch(copy, patch)),
        _ => None,
    }
}

/// The room list as `GET /v1/rooms` answers it, from the feed's copy: the friends-only rooms the player may see go
/// first, as the server puts them.
pub fn room_list_of(copy: &Obj) -> Obj {
    let mut rest = copy.clone();
    let friend_rooms = rest.shift_remove("friendRooms");
    let mut all: Vec<Value> = friend_rooms.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
    all.extend(rest.get("rooms").and_then(Value::as_array).cloned().unwrap_or_default());
    rest.insert("rooms".into(), Value::Array(all));
    rest
}

#[cfg(test)]
mod tests {
    //! social/feeds.test.ts
    use super::*;
    use serde_json::json;

    fn room(code: &str, players: u32) -> Value {
        json!({ "code": code, "players": players })
    }

    fn obj(v: Value) -> Obj {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn applies_plain_fields_and_gone_ones() {
        let base = obj(json!({ "online": 3, "queues": { "ranked": 1 }, "yourRoom": { "code": "AAAA" } }));
        ppo_common::assert_json_eq!(
            Value::Object(apply_patch(&base, &obj(json!({ "online": 4, "yourRoom": null })))),
            json!({ "online": 4, "queues": { "ranked": 1 } })
        );
        assert_eq!(base["online"], 3);
    }

    // The server's own patches (accounts feeds.rs tests).
    #[test]
    fn applies_removes_updates_and_inserts_by_code() {
        let base = obj(json!({ "rooms": [room("AAAA", 1), room("BBBB", 2), room("CCCC", 3)] }));
        let patch = obj(json!({
            "rooms": { "remove": ["BBBB"], "update": [room("CCCC", 4)], "insert": [{ "at": 0, "item": room("DDDD", 1) }] },
        }));
        ppo_common::assert_json_eq!(apply_patch(&base, &patch)["rooms"], json!([room("DDDD", 1), room("AAAA", 1), room("CCCC", 4)]));
    }

    #[test]
    fn follows_the_order_when_one_comes() {
        let base = obj(json!({ "rooms": [room("AAAA", 1), room("BBBB", 2), room("CCCC", 3)] }));
        let patch = obj(json!({
            "rooms": { "remove": ["BBBB"], "insert": [{ "at": 1, "item": room("EEEE", 0) }], "order": ["CCCC", "EEEE", "AAAA"] },
        }));
        ppo_common::assert_json_eq!(apply_patch(&base, &patch)["rooms"], json!([room("CCCC", 3), room("EEEE", 0), room("AAAA", 1)]));
    }

    #[test]
    fn takes_a_whole_list() {
        ppo_common::assert_json_eq!(
            Value::Object(apply_patch(&Obj::new(), &obj(json!({ "modRooms": { "all": [room("AAAA", 1)] } })))),
            json!({ "modRooms": [room("AAAA", 1)] })
        );
    }

    /// A port of the server's diff_keyed, to check every kind of change applies back to the new list.
    fn diff_keyed(old: &[Value], next: &[Value]) -> Obj {
        let id = |i: &Value| i["id"].as_str().unwrap().to_owned();
        let mut d = Obj::new();
        let remove: Vec<Value> = old.iter().filter(|i| !next.iter().any(|n| id(n) == id(i))).map(|i| i["id"].clone()).collect();
        let mut update = Vec::new();
        let mut insert = Vec::new();
        let mut kept: Vec<usize> = Vec::new();
        for (at, item) in next.iter().enumerate() {
            match old.iter().position(|o| id(o) == id(item)) {
                None => insert.push(json!({ "at": at, "item": item })),
                Some(j) => {
                    kept.push(j);
                    if &old[j] != item {
                        update.push(item.clone());
                    }
                }
            }
        }
        if !remove.is_empty() {
            d.insert("remove".into(), Value::Array(remove));
        }
        if !update.is_empty() {
            d.insert("update".into(), Value::Array(update));
        }
        if !insert.is_empty() {
            d.insert("insert".into(), Value::Array(insert));
        }
        if kept.windows(2).any(|w| w[0] > w[1]) {
            d.insert("order".into(), Value::Array(next.iter().map(|i| i["id"].clone()).collect()));
        }
        d
    }

    #[test]
    fn rebuilds_many_random_lists() {
        // JavaScript's numbers: the product passes 2^53 and loses its low bits there as here.
        let mut seed: f64 = 12345.0;
        let mut rand = move |n: usize| {
            seed = (seed * 1103515245.0 + 12345.0) % 2147483648.0;
            (seed % n as f64) as usize
        };
        let mut make = move || {
            let mut ids: Vec<String> = (0..16).map(|i| i.to_string()).collect();
            for i in (1..ids.len()).rev() {
                let j = rand(i + 1);
                ids.swap(i, j);
            }
            let n = rand(13);
            ids[..n].iter().map(|id| json!({ "id": id, "v": rand(3) })).collect::<Vec<Value>>()
        };
        for _ in 0..2000 {
            let a = make();
            let b = make();
            ppo_common::assert_json_eq!(apply_keyed(&a, &diff_keyed(&a, &b), "id"), b);
        }
    }

    #[test]
    fn reads_full_and_patch_events() {
        let full = apply_feed_event(None, &json!({ "type": "rooms", "full": { "online": 1, "rooms": [] } }));
        ppo_common::assert_json_eq!(full.clone().map(Value::Object), Some(json!({ "online": 1, "rooms": [] })));
        assert_eq!(apply_feed_event(None, &json!({ "type": "rooms", "patch": { "online": 2 } })), None);
        ppo_common::assert_json_eq!(
            apply_feed_event(full.as_ref(), &json!({ "type": "rooms", "patch": { "online": 2 } })).map(Value::Object),
            Some(json!({ "online": 2, "rooms": [] }))
        );
    }

    #[test]
    fn puts_the_friends_rooms_first() {
        let list = room_list_of(&obj(json!({ "online": 2, "rooms": [room("BBBB", 1)], "friendRooms": [room("FFFF", 2)] })));
        ppo_common::assert_json_eq!(Value::Object(list), json!({ "online": 2, "rooms": [room("FFFF", 2), room("BBBB", 1)] }));
    }
}
