//! paths.json (made by paths.golden.ts on Windows): every function of paths.rs must answer what the
//! TypeScript answered for the same inputs and platform flavour.

use crate::golden;
use ppo_core::Platform;
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_install::paths::*;
use serde_json::{json, Value};

fn platform(v: &Value) -> Option<Platform> {
    match v.as_str() {
        None => None,
        Some("win32") => Some(Platform::Windows),
        Some("darwin") => Some(Platform::Mac),
        Some("linux") => Some(Platform::Linux),
        Some(other) => panic!("platform {other}"),
    }
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn location(l: PluginLocation) -> Value {
    json!({ "binary": l.binary, "manifest": l.manifest })
}

#[cfg(windows)]
#[test]
fn paths_match_the_typescript() {
    let want = golden("paths.json");
    let mut got = want.clone();
    got["constants"] = json!({ "pluginFileName": PLUGIN_FILE_NAME, "pluginSdPath": PLUGIN_SD_PATH });
    for e in got["executables"].as_array_mut().unwrap() {
        let p = platform(&e["platform"]).unwrap_or_else(Platform::current);
        e["name"] = json!(dolphin_executable_name(p));
        e["installed"] = json!(installed_dolphin_executable(p));
    }
    for t in got["launchTypes"].as_array_mut().unwrap() {
        let launch = if t["type"] == "netplay" { DolphinLaunchType::Netplay } else { DolphinLaunchType::Playback };
        t["folder"] = json!(launch_type_folder(launch));
    }
    for c in got["cases"].as_array_mut().unwrap() {
        let (variable, value) = (text(&c["variable"]).to_owned(), c["value"].as_str().map(str::to_owned));
        let env = move |name: &str| if name == variable { value.clone() } else { None };
        let ctx = DolphinPathEnv {
            env: &env,
            is_development: c["isDevelopment"].as_bool().unwrap(),
            dev_repo_root: text(&c["devRepoRoot"]),
            netplay_folder: text(&c["netplayFolder"]),
            platform: platform(&c["platform"]),
        };
        let dolphin = default_dolphin_executable(DolphinLaunchType::Netplay, &ctx);
        let playback = default_dolphin_executable(DolphinLaunchType::Playback, &ctx);
        let template = default_user_template(&ctx);
        let plugin = location(default_plugin_location(&ctx, text(&c["resourcesPath"])));
        c["dolphin"] = json!(dolphin);
        c["playback"] = json!(playback);
        c["template"] = json!(template);
        c["plugin"] = plugin;
    }
    for c in got["installFolders"].as_array_mut().unwrap() {
        let folder = launcher_install_folder(platform(&c["platform"]).unwrap(), c["isPackaged"].as_bool().unwrap(), text(&c["exePath"]));
        c["folder"] = json!(folder);
    }
    for c in got["folders"].as_array_mut().unwrap() {
        c["netplay"] = json!(netplay_folder(text(&c["userData"]), c["gameFiles"].as_str()));
    }
    for c in got["singles"].as_array_mut().unwrap() {
        let dir = text(&c["dir"]).to_owned();
        c["defaultNetplay"] = json!(default_netplay_folder(&dir));
        c["patchedSd"] = json!(patched_sd_card_folder(&dir));
        c["pplusStore"] = json!(project_plus_store_folder(&dir));
    }
    for key in ["constants", "executables", "launchTypes", "installFolders", "folders", "singles"] {
        ppo_common::assert_json_eq!(got[key], want[key], "{key}");
    }
    for (g, w) in got["cases"].as_array().unwrap().iter().zip(want["cases"].as_array().unwrap()) {
        ppo_common::assert_json_eq!(g, w);
    }
}
