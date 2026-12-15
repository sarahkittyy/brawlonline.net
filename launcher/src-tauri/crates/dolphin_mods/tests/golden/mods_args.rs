//! mods_args.json.gz: mods_args.

use ppo_common::node_path::process_cwd;
use ppo_common::test_mode::{inactive_test_mode, TestModeOptions};
use ppo_dolphin_mods::card_codes::CardCodesFiles;
use ppo_dolphin_mods::mod_textures::ModTextures;
use ppo_dolphin_mods::mods_args::*;
use serde_json::{json, Value};

use crate::common::{golden_gz, opt_str};

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect()
}

#[test]
fn command_lines() {
    let g = golden_gz(&ppo_common::testing::platform_golden("mods_args.json.gz"));
    let cwd = process_cwd();
    let mask = |t: &str| t.replace(&cwd, "<cwd>");
    for case in g["cases"].as_array().unwrap() {
        let input = &case["input"];
        let user_args = strings(&input["userArgs"]);
        let room: Option<ModsRoomArg> = serde_json::from_value(input["room"].clone()).unwrap();
        // The room's JSON as the golden has it is what Dolphin is to get.
        if let Some(room) = &room {
            assert_eq!(serde_json::to_string(room).unwrap(), serde_json::to_string(&input["room"]).unwrap(), "{case}");
        }
        let textures = input["textures"].as_object().map(|t| ModTextures { load_path: t["loadPath"].as_str().unwrap().to_owned() });
        let card_codes = input["cardCodes"].as_object().map(|c| CardCodesFiles { gct: c["gct"].as_str().unwrap().to_owned(), config: opt_str(&c["config"]).map(str::to_owned) });
        let offline: Option<ModsOfflineSaves> = input.get("offline").map(|o| serde_json::from_value(o.clone()).unwrap());
        let t = &input["testMode"];
        let test_mode = TestModeOptions {
            active: t["active"].as_bool().unwrap(),
            harness_port: t["harnessPort"].as_u64().map(|p| p as u16),
            dolphin_extra_args: strings(&t["dolphinExtraArgs"]),
            ..inactive_test_mode()
        };
        let b = &input["build"];
        let got = build_mods_dolphin_args(&ModsArgsInput {
            user_args: &user_args,
            disc_path: b["discPath"].as_str().unwrap(),
            launcher_path: opt_str(&b["launcherPath"]),
            sd_path: opt_str(&b["sdPath"]),
            textures: textures.as_ref(),
            card_codes: card_codes.as_ref(),
            room: room.as_ref(),
            offline: offline.as_ref(),
            test_mode: &test_mode,
        });
        let got = match got {
            Ok(args) => json!({ "args": args.iter().map(|a| mask(a)).collect::<Vec<_>>() }),
            Err(e) => json!({ "error": mask(&e.message) }),
        };
        let want = if case["error"].is_string() { json!({ "error": case["error"] }) } else { json!({ "args": case["args"] }) };
        ppo_common::assert_json_eq!(got, want, "{case}");
    }
}
