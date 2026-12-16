//! textures.json: mod_textures.

use ppo_common::node_path::{dirname, join};
use ppo_dolphin_mods::mod_textures::*;
use serde_json::{json, Value};

use ppo_common::testing::platform_golden;
use crate::common::{golden, TempDir};

#[test]
fn texture_ids() {
    let g = golden(&platform_golden("textures.json"));
    for case in g["ids"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(texture_game_ids(case["game"].as_str().unwrap(), case["launcher"].as_str())), case["ids"], "{case}");
    }
}

#[cfg(windows)]
#[test]
fn switches_packs_and_load_folders() {
    let g = golden(&platform_golden("textures.json"));
    let root = TempDir::new("golden-textures-");
    let r = root.str();
    let mask = |t: &str| t.replace(&r, "<root>");
    let put = |rel: &str, data: &[u8]| {
        let p = join(&[&r, rel]);
        std::fs::create_dir_all(dirname(&p)).unwrap();
        std::fs::write(&p, data).unwrap();
    };
    let switches = g["switches"].as_array().unwrap();
    let inis = switches.iter().filter(|s| s["ini"].is_string()).count();
    for (i, case) in switches[..inis].iter().enumerate() {
        put(&format!("ini\\{i}\\Config\\GFX.ini"), case["ini"].as_str().unwrap().as_bytes());
        let user = join(&[&r, "ini", &i.to_string()]);
        ppo_common::assert_json_eq!(json!(read_hires_textures_setting_sync(&user)), case["hires"], "{case}");
        ppo_common::assert_json_eq!(json!(read_cache_hires_textures_setting_sync(&user)), case["cache"], "{case}");
    }
    put("ini\\bad\\Config\\GFX.ini", &[0x5b, 0xff, 0x5d, 0x0a]);
    ppo_common::assert_json_eq!(json!(read_hires_textures_setting_sync(&join(&[&r, "ini", "bad"]))), switches[inis]["hires"]);
    ppo_common::assert_json_eq!(json!(read_hires_textures_setting_sync(&join(&[&r, "ini", "none"]))), switches[inis + 1]["hires"]);

    for f in g["packFiles"].as_array().unwrap() {
        put(f.as_str().unwrap(), b"x");
    }
    for case in g["packs"].as_array().unwrap() {
        let launcher = case["launcher"].as_str().map(|l| l.replace("<root>", &r));
        let has = has_texture_pack_sync(&join(&[&r, "p", case["dir"].as_str().unwrap()]), case["game"].as_str().unwrap(), launcher.as_deref());
        ppo_common::assert_json_eq!(json!(has), case["has"], "{case}");
    }

    let netplay = join(&[&r, "m", "Brawl Online", "Game Files", "User"]);
    std::fs::create_dir_all(&netplay).unwrap();
    for f in [
        "m/REX/User/Load/Textures/RSBE01/t.png",
        "m/REX/User/Launcher/rex.elf",
        "m/REX/User/Wii/sd.raw",
        "m/Minus/user/Load/Textures/RSB/t.png",
        "m/Minus/Launcher/minus.dol",
        "m/Cobalt/User/Load/Textures/RMCE01/t.png",
        "m/Cobalt/User/Launcher/cobalt.dol",
        "m/Off/User/Load/Textures/RSBE01/t.png",
        "m/Off/User/Config/GFX.ini",
        "m/Off/User/Launcher/a/b/off.elf",
        "m/Deep/Load/Textures/all.txt",
        "m/Deep/a/b/c/d.elf",
        "m/Deep/a/b/e.elf",
        "m/Brawl Online/Game Files/User/Load/Textures/RSBE01/t.png",
        "m/Brawl Online/Game Files/User/Wii/sd.raw",
        "m/Two/Load/Textures/RMCE01/t.png",
        "m/Two/sd/sd.raw",
        "m/Two/User/Load/Textures/ID-two-RSBE01/t.png",
        "m/Two/two.elf",
    ] {
        put(f, if f.ends_with("GFX.ini") { b"[Settings]\nHiresTextures = False\n" } else { b"x" });
    }
    for case in g["found"].as_array().unwrap() {
        let un = |v: &Value| v.as_str().map(|p| p.replace("<root>", &r));
        let (l, s) = (un(&case["launcherPath"]), un(&case["sdPath"]));
        let found = find_mod_textures_sync(l.as_deref(), s.as_deref(), case["gameId"].as_str(), &netplay);
        ppo_common::assert_json_eq!(json!(found.map(|f| json!({ "loadPath": mask(&f.load_path) }))), case["found"], "{case}");
    }
}
