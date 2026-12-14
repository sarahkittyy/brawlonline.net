//! rooms.json: search_room and known_builds.

use ppo_dolphin_mods::known_builds::{known_disc_name, known_mod_name};
use ppo_dolphin_mods::search_room::*;
use ppo_dolphin_mods::types::{ModRoom, ModRoomBuild};
use serde_json::{json, Value};

use crate::common::golden;

/// A search's room (`Pick<ModRoomBuild, "hash" | "disc" | "sd">`: the Rust type has a name too).
fn room(v: &Value) -> SearchRoom {
    let mut v = v.clone();
    v["build"]["name"] = json!("");
    serde_json::from_value(v).unwrap()
}

#[test]
fn search_rooms_and_known_names() {
    let g = golden("rooms.json");
    for case in g["moves"].as_array().unwrap() {
        let list: Vec<SearchRoom> = case["list"].as_array().unwrap().iter().map(room).collect();
        let target = search_move_target(&room(&case["own"]), &list).map(|t| list.iter().position(|r| std::ptr::eq(r, t)).unwrap());
        ppo_common::assert_json_eq!(json!(target), case["target"], "{case}");
    }
    for case in g["exact"].as_array().unwrap() {
        let mut b = case["build"].clone();
        b["name"] = json!("");
        let build: ModRoomBuild = serde_json::from_value(b).unwrap();
        let id: SearchIdentity = serde_json::from_value(case["id"].clone()).unwrap();
        assert_eq!(room_is_exact(&build, &id), case["exact"].as_bool().unwrap(), "{case}");
    }
    for case in g["lone"].as_array().unwrap() {
        assert_eq!(is_lone_search_room(case["players"].as_f64().unwrap(), case["open"].as_f64().unwrap()), case["lone"].as_bool().unwrap());
    }
    for case in g["slots"].as_array().unwrap() {
        let mut r = case["room"].clone();
        r["code"] = json!("");
        r["public"] = json!(false);
        r["build"] = json!({ "hash": "", "name": "" });
        let r: ModRoom = serde_json::from_value(r).unwrap();
        ppo_common::assert_json_eq!(json!(search_room_slots_to_close(&r)), case["close"], "{case}");
    }
    for case in g["known"].as_array().unwrap() {
        let k = case["key"].as_str().unwrap();
        ppo_common::assert_json_eq!(json!(known_disc_name(Some(k))), case["disc"], "{case}");
        ppo_common::assert_json_eq!(json!(known_mod_name(Some(k))), case["mod"], "{case}");
    }
    ppo_common::assert_json_eq!(json!([known_disc_name(None), known_mod_name(None)]), g["knownNull"]);
}
