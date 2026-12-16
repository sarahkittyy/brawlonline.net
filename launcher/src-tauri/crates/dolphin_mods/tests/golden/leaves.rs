//! leaves.json: plus_family, controllers, online_release and types.

use ppo_dolphin_mods::controllers::{default_controller_kind, device_label, read_dolphin_controllers};
use ppo_dolphin_mods::online_release::{catalog_games_first, on_newest_release, CatalogNewest};
use ppo_dolphin_mods::plus_family::*;
use ppo_dolphin_mods::types::{default_controller, is_virtual_console, DiscPlatform, ModBuild};
use serde_json::{json, Value};

use crate::common::{golden, make_card_from_spec, opt_str, rt, TempDir};

fn leaves() -> Value {
    golden("leaves.json")
}

#[test]
fn builds_are_the_tables() {
    ppo_common::assert_json_eq!(serde_json::to_value(plus_family_builds()).unwrap(), leaves()["builds"]);
}

#[test]
fn game_keys() {
    for case in leaves()["gameKey"].as_array().unwrap() {
        let codes: Vec<Option<&str>> = case["codes"].as_array().unwrap().iter().map(opt_str).collect();
        assert_eq!(game_key(case["folder"].as_str().unwrap(), opt_str(&case["boot"]), &codes), case["key"].as_str().unwrap(), "{case}");
    }
}

#[test]
fn names_folders_and_replays() {
    let g = leaves();
    for case in g["codeFolders"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(code_folders(case["folder"].as_str().unwrap())), case["folders"], "{case}");
    }
    for case in g["plainBuildName"].as_array().unwrap() {
        assert_eq!(plain_build_name(case["name"].as_str().unwrap(), opt_str(&case["catalogId"])), case["plain"].as_str().unwrap(), "{case}");
    }
    for case in g["replays"].as_array().unwrap() {
        let build = opt_str(&case["gameBuild"]);
        ppo_common::assert_json_eq!(json!(replay_mod_build(build).map(|b| b.id.clone())), case["modBuild"], "{case}");
        ppo_common::assert_json_eq!(json!(replay_mod_name(build)), case["modName"], "{case}");
        ppo_common::assert_json_eq!(serde_json::to_value(replay_plays_on(build, opt_str(&case["pplusRelease"]), "v3.2.1")).unwrap(), case["playsOn"], "{case}");
    }
    for case in g["releases"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(mod_id_from_release(opt_str(&case["release"]))), case["id"], "{case}");
    }
    let keys: Vec<String> = ["cobalt-1.34", "", "日本"].iter().map(|id| mod_release_key(id)).collect();
    ppo_common::assert_json_eq!(json!(keys), g["releaseKeys"]);
    for case in g["paths"].as_array().unwrap() {
        let folder = case["folder"].as_str().unwrap();
        assert_eq!(plus_family_plugin_path(folder), case["plugin"].as_str().unwrap());
        #[cfg(windows)]
        assert_eq!(plus_family_sd_card_folder("C:\\n\\Netplay", folder), case["sd"].as_str().unwrap());
    }
    for case in g["ids"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(plus_family_build(case["id"].as_str().unwrap()).map(|b| b.id.clone())), case["build"]);
    }
    #[cfg(windows)]
    for case in g["gameSettings"].as_array().unwrap() {
        let build = plus_family_build(case["id"].as_str().unwrap()).unwrap().clone();
        let card = PlusFamilyCard { build, key: String::new(), boot_file: case["bootFile"].as_str().unwrap().to_owned() };
        ppo_common::assert_json_eq!(serde_json::to_value(plus_family_game_settings(&card)).unwrap(), case["settings"], "{case}");
    }
}

#[test]
fn card_keys_and_identified_cards() {
    let g = leaves();
    let dir = TempDir::new("mods-leaves-");
    for card in g["cards"].as_array().unwrap() {
        make_card_from_spec(&dir.join(&[&format!("{}.raw", card["name"].as_str().unwrap())]), &card["files"]);
    }
    for (name, spec) in g["boots"].as_object().unwrap() {
        let data = ppo_brawl_assets::testing::fat_image::pattern(spec[0].as_u64().unwrap() as usize, spec[1].as_u64().unwrap() as u32);
        std::fs::write(dir.join(&[name]), data).unwrap();
    }
    let card_path = |name: &str| dir.join(&[&format!("{name}.raw")]);
    for case in g["cardKeys"].as_array().unwrap() {
        let key = card_key_sync(&card_path(case["card"].as_str().unwrap()), case["folder"].as_str().unwrap(), &dir.join(&[case["boot"].as_str().unwrap()]));
        ppo_common::assert_json_eq!(json!(key), case["key"], "{case}");
    }
    let rt = rt();
    let rel = |p: &str| p.strip_prefix(&format!("{}{}", dir.str(), std::path::MAIN_SEPARATOR)).unwrap().to_owned();
    let found = |c: Option<PlusFamilyCard>| match c {
        Some(c) => json!({ "id": c.build.id, "key": c.key, "bootFile": rel(&c.boot_file) }),
        None => Value::Null,
    };
    for case in g["identify"].as_array().unwrap() {
        let card = case["card"].as_str().unwrap();
        let sd_path = if card == "boot-as-card" { dir.join(&["pplus.dol"]) } else { card_path(card) };
        let game = PlusFamilyGame { sd_path: Some(sd_path.clone()), launcher_path: opt_str(&case["launcher"]).map(|l| dir.join(&[l])) };
        let pplus_boot = dir.join(&[case["pplusBoot"].as_str().unwrap()]);
        ppo_common::assert_json_eq!(found(rt.block_on(identify_plus_family_card(&game, &pplus_boot))), case["real"], "{case}");
        let mut as_if = serde_json::Map::new();
        for (i, build) in plus_family_builds().iter().enumerate() {
            let boot_file = if build.own_launcher() { game.launcher_path.clone() } else { Some(pplus_boot.clone()) };
            let Some(key) = boot_file.and_then(|b| card_key_sync(&sd_path, &build.folder, &b)) else { continue };
            let mut builds = plus_family_builds().to_vec();
            builds[i].codes = vec!["0".repeat(32), key.split(':').nth(1).unwrap().to_owned()];
            let c = rt.block_on(identify_plus_family_card_in(&builds, &game, &pplus_boot));
            as_if.insert(build.id.clone(), found(c));
        }
        ppo_common::assert_json_eq!(Value::Object(as_if), case["asIf"], "{case}");
    }
    assert_eq!(rt.block_on(identify_plus_family_card(&PlusFamilyGame::default(), "x")), None);
}

#[test]
fn controllers() {
    let g = leaves();
    for case in g["deviceLabel"].as_array().unwrap() {
        assert_eq!(device_label(case["device"].as_str().unwrap()), case["label"].as_str().unwrap(), "{case}");
    }
    let rt = rt();
    for (i, case) in g["controllers"].as_array().unwrap().iter().enumerate() {
        let dir = TempDir::new(&format!("mods-ctl{i}-"));
        std::fs::create_dir_all(dir.path().join("Config")).unwrap();
        for (name, text) in case["files"].as_object().unwrap() {
            std::fs::write(dir.path().join("Config").join(name), text.as_str().unwrap()).unwrap();
        }
        let controllers = rt.block_on(read_dolphin_controllers(&dir.str()));
        ppo_common::assert_json_eq!(serde_json::to_value(&controllers).unwrap(), case["controllers"], "{case}");
        ppo_common::assert_json_eq!(json!(default_controller_kind(&controllers)), case["kind"]);
    }
}

#[test]
fn online_release_and_types() {
    let g = leaves();
    for case in g["onNewestRelease"].as_array().unwrap() {
        let build: ModBuild = serde_json::from_value(json!({
            "id": "", "name": "", "discPath": "", "launcherPath": null, "sdPath": null, "hash": null, "hashKey": null,
            "catalogId": case["build"]["catalogId"], "catalogRelease": case["build"]["catalogRelease"], "parts": case["build"]["parts"],
        }))
        .unwrap();
        let newest: Option<CatalogNewest> = serde_json::from_value(case["newest"].clone()).unwrap();
        assert_eq!(on_newest_release(&build, "cobalt-x", newest.as_ref()), case["plays"].as_bool().unwrap(), "{case}");
    }
    let list = g["catalogGamesFirst"]["list"].as_array().unwrap().clone();
    let order: Vec<Value> = catalog_games_first(&list, |b| b["catalogId"].as_str()).iter().map(|b| b["id"].clone()).collect();
    ppo_common::assert_json_eq!(Value::Array(order), g["catalogGamesFirst"]["order"]);
    for case in g["types"].as_array().unwrap() {
        let platform: Option<DiscPlatform> = serde_json::from_value(case["platform"].clone()).unwrap();
        let (game_id, title_id) = (opt_str(&case["gameId"]), opt_str(&case["titleId"]));
        assert_eq!(is_virtual_console(game_id, title_id), case["vc"].as_bool().unwrap(), "{case}");
        ppo_common::assert_json_eq!(json!(default_controller(game_id, platform, title_id)), case["controller"], "{case}");
    }
}
