//! room_match.json.gz: room_match.

use std::collections::HashMap;

use ppo_dolphin_mods::room_match::*;
use ppo_dolphin_mods::types::{ModBuild, ModRoomBuild};
use serde_json::{json, Value};

use crate::common::{golden_gz, opt_str};

#[test]
fn matches_and_labels() {
    let g = golden_gz("room_match.json.gz");
    for case in g["cases"].as_array().unwrap() {
        let room: ModRoomBuild = serde_json::from_value(case["room"].clone()).unwrap();
        let builds: Vec<ModBuild> = serde_json::from_value(case["builds"].clone()).unwrap();
        let map: Option<HashMap<String, String>> = serde_json::from_value(case["discAlone"].clone()).unwrap();
        let alone = |d: &str| map.as_ref().and_then(|m| m.get(d).cloned());
        let m = match_room(&room, &builds, map.as_ref().map(|_| &alone as DiscAloneHash), opt_str(&case["chosenId"]));
        let got = json!({
            "build": m.build.map(|b| b.id.clone()),
            "joinable": m.joinable,
            "disc": m.disc,
            "sd": m.sd,
            "hasParts": m.has_parts,
            "discOnly": m.disc_only.map_or(json!("absent"), Value::from),
            "choices": m.choices.iter().map(|b| b.id.clone()).collect::<Vec<_>>(),
            "sure": m.sure,
        });
        ppo_common::assert_json_eq!(got, case["match"], "{case}");
    }
    for case in g["labels"].as_array().unwrap() {
        let b: ModBuild = serde_json::from_value(case["build"].clone()).unwrap();
        ppo_common::assert_json_eq!(json!(disc_label(&b)), case["label"], "{case}");
    }
}
