//! tests/golden/controls.json.gz: sdl_mapping.ts and controls.ts over many inputs (controls.golden.ts).
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use base64::Engine;
use ppo_brawlback::controls::*;
use ppo_brawlback::sdl_mapping::*;
use serde_json::{json, Value};

fn golden() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/controls.json.gz");
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_string(&mut text).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect()
}

fn set(v: &Value) -> BTreeSet<u32> {
    v.as_array().unwrap().iter().map(|n| n.as_u64().unwrap() as u32).collect()
}

fn node(v: &Value) -> EvdevNode {
    EvdevNode {
        event: v["event"].as_f64().unwrap(),
        name: v["name"].as_str().unwrap().into(),
        uniq: v["uniq"].as_str().unwrap().into(),
        phys: v["phys"].as_str().unwrap().into(),
        vendor: v["vendor"].as_f64().unwrap_or(f64::NAN),
        keys: set(&v["keys"]),
        abs: set(&v["abs"]),
        ff: set(&v["ff"]),
        props: set(&v["props"]),
    }
}

fn entries(c: &Controls) -> Value {
    json!(c.0.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>())
}

#[test]
fn sdl_mapping_as_the_original() {
    let g = golden();
    for (device, expected) in strs(&g["devices"]).iter().zip(g["parsed"].as_array().unwrap()) {
        let got = parse_sdl_device(device).map(|d| json!({ "id": ppo_brawlback::protocol::num(d.id), "name": d.name })).unwrap_or(Value::Null);
        ppo_common::assert_json_eq!(&got, expected, "{device}");
    }
    for (text, expected) in strs(&g["bitmaps"]).iter().zip(g["bitmapResults"].as_array().unwrap()) {
        let got = match parse_bitmap(text) {
            Ok(bits) => json!({ "ok": bits.into_iter().collect::<Vec<_>>() }),
            Err(e) => json!({ "error": e }),
        };
        ppo_common::assert_json_eq!(&got, expected, "{text:?}");
    }
    let nodes: Vec<EvdevNode> = g["nodes"].as_array().unwrap().iter().map(node).collect();
    for (i, n) in nodes.iter().enumerate() {
        ppo_common::assert_json_eq!(entries(&evdev_controls(n)), g["evdev"][i], "node {i}");
    }
    ppo_common::assert_json_eq!(json!(evdev_device_names(&nodes)), g["deviceNames"]);
    let moved = [
        move_sdl_device("SDL/0/Xbox Series X Controller", Some("win32"), None).unwrap().unwrap(),
        move_sdl_device("SDL/0/Nintendo Switch Pro Controller", Some("win32"), None).unwrap().unwrap(),
        MovedDevice { device: "evdev/0/pad".into(), controls: evdev_controls(&nodes[0]) },
    ];
    let expressions = strs(&g["expressions"]);
    let lines = strs(&g["sectionLines"]);
    for (m, mv) in moved.iter().enumerate() {
        ppo_common::assert_json_eq!(json!({ "device": mv.device, "controls": entries(&mv.controls) }), g["movedOut"][m]);
        let renamed: Vec<String> = expressions.iter().map(|e| move_expression(e, "SDL/0/Xbox Series X Controller", mv)).collect();
        ppo_common::assert_json_eq!(json!(renamed), g["renamed"][m], "moved {m}");
        ppo_common::assert_json_eq!(json!(move_section_lines(&lines, "SDL/0/Xbox Series X Controller", mv)), g["sections"][m]);
    }
}

#[test]
fn name_tags_as_the_original() {
    let g = golden();
    let names = strs(&g["tagNames"]);
    for (s, save) in g["saves"].as_array().unwrap().iter().enumerate() {
        let save = base64::engine::general_purpose::STANDARD.decode(save.as_str().unwrap()).unwrap();
        let tags: Vec<Option<ControllerTag>> = names.iter().map(|n| tag_from_save(&save, n)).collect();
        ppo_common::assert_json_eq!(json!(tags), g["tags"][s], "save {s}");
    }
    for case in g["layouts"].as_array().unwrap() {
        let layout = hex::decode(case["layout"].as_str().unwrap()).unwrap();
        assert_eq!(hex::encode(brawlback_layout(&layout)), case["sent"].as_str().unwrap());
    }
}

fn set_time(file: &Path, at: f64) {
    let time = UNIX_EPOCH + Duration::from_secs_f64(at);
    std::fs::File::options().write(true).open(file).unwrap().set_times(std::fs::FileTimes::new().set_accessed(time).set_modified(time)).unwrap();
}

fn kind_of(v: &Value) -> Option<ControllerType> {
    match v.as_str() {
        Some("gamecube") => Some(ControllerType::Gamecube),
        Some("wiimote") => Some(ControllerType::Wiimote),
        _ => None,
    }
}

#[tokio::test]
async fn carried_controls_as_the_original() {
    let g = golden();
    let tmp = tempfile::tempdir().unwrap();
    for (n, folder) in g["folders"].as_array().unwrap().iter().enumerate() {
        let ours = tmp.path().join(n.to_string()).join("ours");
        let theirs = tmp.path().join(n.to_string()).join("theirs");
        std::fs::create_dir_all(ours.join("Config")).unwrap();
        for (name, key) in [("Dolphin.ini", "dolphin"), ("GCPadNew.ini", "gc"), ("WiimoteNew.ini", "wii")] {
            let text = folder[key].as_str().unwrap();
            if !text.is_empty() {
                std::fs::write(ours.join("Config").join(name), text).unwrap();
            }
        }
        for (i, pad) in folder["picks"].as_array().unwrap().iter().enumerate() {
            let file = ours.join("Online").join("css-picks").join(format!("{pad}.ini"));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "[Pick]\n").unwrap();
            set_time(&file, 1000.0 + i as f64 * 1000.0);
        }
        let (ours, theirs) = (ours.to_string_lossy().into_owned(), theirs.to_string_lossy().into_owned());
        for run in folder["runs"].as_array().unwrap() {
            let kind = kind_of(&run["kind"]);
            let release = run["release"].as_str().map(String::from);
            let platform = run["platform"].as_str().unwrap();
            let opts = CarryOptions {
                release: release.clone(),
                platform: Some(platform.into()),
                sys_input: Some(tmp.path().join("nosys")),
            };
            let carried = carry_over_controls(&ours, &theirs, kind, &opts).await.unwrap();
            let ini: serde_json::Map<String, Value> = carried
                .ini
                .iter()
                .map(|(s, keys)| (s.clone(), Value::Object(keys.iter().map(|(k, v)| (k.clone(), json!(v))).collect())))
                .collect();
            let got = json!({ "pad": carried.pad, "ini": ini, "summary": carried.summary });
            assert_eq!(got.to_string(), run["carried"].to_string(), "folder {n} run {run}");
            let files: Vec<Option<String>> = ["GCPadNew.ini", "WiimoteNew.ini"]
                .iter()
                .map(|name| std::fs::read_to_string(Path::new(&theirs).join("Config").join(name)).ok())
                .collect();
            ppo_common::assert_json_eq!(json!(files), run["files"], "folder {n}");
            ppo_common::assert_json_eq!(json!(pad_needs_our_game_to_let_go(&ours, kind, release.as_deref(), Some(platform)).await), run["letGo"]);
            ppo_common::assert_json_eq!(json!(controller_is_held_by_our_game(&ours, kind).await), run["held"]);
            ppo_common::assert_json_eq!(json!(our_pad(&ours, kind).await), run["pad"]);
        }
    }
    let saves: Vec<Vec<u8>> =
        g["saves"].as_array().unwrap().iter().map(|s| base64::engine::general_purpose::STANDARD.decode(s.as_str().unwrap()).unwrap()).collect();
    for (n, case) in g["tagFolders"].as_array().unwrap().iter().enumerate() {
        let ours = tmp.path().join(format!("t{n}")).join("ours");
        std::fs::create_dir_all(ours.join("Online")).unwrap();
        if let Some(kept) = case["kept"].as_str() {
            std::fs::write(ours.join("Online").join("last-tag.json"), kept).unwrap();
        }
        let save = ours.join("Wii").join("title").join("00010000").join("52534245").join("data");
        std::fs::create_dir_all(&save).unwrap();
        std::fs::write(save.join("autosv0.bin"), &saves[0]).unwrap();
        std::fs::write(save.join("autosv1.bin"), &saves[1]).unwrap();
        set_time(&save.join("autosv1.bin"), 5000.0);
        let tag = our_tag(&ours.to_string_lossy()).await.unwrap();
        ppo_common::assert_json_eq!(json!(tag), case["tag"], "{case}");
    }
}
