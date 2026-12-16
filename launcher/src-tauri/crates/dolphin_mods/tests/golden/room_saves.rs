//! room_saves.json: room_save and room_files.

use ppo_brawl_assets::testing::fat_image::pattern;
use ppo_dolphin_mods::hash::sha256_hex;
use ppo_dolphin_mods::room_files::*;
use ppo_dolphin_mods::room_save::*;
use ppo_dolphin_mods::types::ModRoomRequest;
use serde_json::{json, Value};

use crate::common::{golden, TempDir};

/// A file's bytes as room_saves.json's `spec` describes them.
fn bytes(spec: &Value) -> Vec<u8> {
    let (size, seed, kind) = (spec[0].as_u64().unwrap() as usize, spec[1].as_u64().unwrap() as u32, spec[2].as_u64().unwrap());
    match kind {
        0 => pattern(size, seed),
        1 => {
            // (`subarray(0, size)` of a text that can be shorter.)
            let mut t = format!("save {seed} ").repeat(size.div_ceil(8) + 1).into_bytes();
            t.truncate(size);
            t
        }
        _ => {
            let p = pattern(64, seed);
            (0..size).map(|i| if (i >> 9) % 3 == 0 { p[i % 64] } else { (i % 7) as u8 }).collect()
        }
    }
}

fn make_tree(dir: &str, tree: &Value) {
    std::fs::create_dir_all(dir).unwrap();
    for (rel, b) in tree.as_object().unwrap() {
        let p = std::path::Path::new(dir).join(rel);
        if b.is_null() {
            std::fs::create_dir_all(&p).unwrap();
        } else {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, bytes(b)).unwrap();
        }
    }
}

fn list_tree(dir: &str) -> Vec<String> {
    fn walk(d: &std::path::Path, rel: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(d) else { return };
        for e in entries {
            let e = e.unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if e.file_type().unwrap().is_dir() {
                out.push(format!("{r}/"));
                walk(&e.path(), &r, out);
            } else {
                out.push(format!("{r} {}", sha256_hex(&std::fs::read(e.path()).unwrap())));
            }
        }
    }
    let mut out = Vec::new();
    walk(std::path::Path::new(dir), "", &mut out);
    out.sort();
    out
}

fn message(e: &RoomSaveFailure) -> String {
    match e {
        RoomSaveFailure::RoomSave(m) => format!("RoomSaveError: {m}"),
        RoomSaveFailure::Other(e) => format!("Error: {}", e.message),
    }
}

fn unpack_result(buf: &[u8], key: Option<&str>) -> Value {
    let key = key.map(str::to_owned).unwrap_or_else(|| sha256_hex(buf));
    match unpack_room_save(buf, &key) {
        Ok(files) => json!(files.iter().map(|f| json!([f.name, sha256_hex(&f.bytes), f.dir])).collect::<Vec<_>>()),
        Err(e) => json!({ "error": message(&e) }),
    }
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[cfg(windows)]
#[test]
fn saves_packed_unpacked_and_written() {
    let g = golden("room_saves.json");
    let root = TempDir::new("mods-room-save-");
    let mask = |t: &str| t.replace(&root.str(), "<root>");
    let labels = ["many", "v1max", "v2max", "big"];
    let mut good: Vec<RoomSavePack> = Vec::new();
    let packs = g["packs"].as_array().unwrap();
    for (i, case) in packs.iter().enumerate() {
        let name = if i < packs.len() - labels.len() { format!("save{i}") } else { labels[i + labels.len() - packs.len()].to_owned() };
        let dir = root.join(&[&name]);
        make_tree(&dir, &case["tree"]);
        let kind = if case["kind"] == "gamecube" { RoomSaveKind::Gamecube } else { RoomSaveKind::Wii };
        let result = match pack_room_save_sync(&dir, kind) {
            Ok(Some(p)) => {
                let r = json!({ "key": p.key, "length": p.pack.len(), "version": p.pack[4] });
                if name != "big" {
                    good.push(p);
                }
                r
            }
            Ok(None) => Value::Null,
            Err(e) => json!({ "error": message(&e) }),
        };
        ppo_common::assert_json_eq!(result, case["result"], "{name}: {}", case["tree"]);
    }
    assert_eq!(pack_room_save_sync(&root.join(&["nothing"]), RoomSaveKind::Wii).unwrap(), None);
    assert!(g["missing"].is_null());

    for (case, p) in g["unpacks"].as_array().unwrap().iter().zip(&good) {
        ppo_common::assert_json_eq!(json!(p.key), case["key"]);
        ppo_common::assert_json_eq!(unpack_result(&p.pack, Some(&p.key)), case["result"]);
    }
    for case in g["damaged"].as_array().unwrap().iter().chain(g["headers"].as_array().unwrap()) {
        ppo_common::assert_json_eq!(unpack_result(&hex(case["pack"].as_str().unwrap()), None), case["result"], "{case}");
    }

    let user = root.join(&["User"]);
    let vff = root.join(&["empty.vff"]);
    std::fs::write(&vff, "empty").unwrap();
    let online = root.join(&["User", "Online"]);
    let mut starts = g["starts"].as_array().unwrap().iter();
    for p in good.iter().take(6) {
        for v in [Some(vff.as_str()), None] {
            let case = starts.next().unwrap();
            let result = match write_start_save_sync(&user, &p.pack, &p.key, v) {
                Ok(d) => json!(mask(&d)),
                Err(e) => json!({ "error": message(&e) }),
            };
            ppo_common::assert_json_eq!(result, case["result"]);
            ppo_common::assert_json_eq!(json!(list_tree(&online)), case["tree"]);
        }
    }
    clear_start_saves_sync(&user, Some(&root.join(&["User", "Online", "room-saves", &good[0].key[..16]])));
    ppo_common::assert_json_eq!(json!(list_tree(&online)), g["afterClear"]);
    clear_start_saves_sync(&user, None);
    ppo_common::assert_json_eq!(json!(list_tree(&online)), g["afterClearAll"]);
    ppo_common::assert_json_eq!(json!(message(&write_start_save_sync(&user, &good[0].pack, &"0".repeat(64), None).unwrap_err())), g["wrongKey"]);
}

#[cfg(windows)]
#[test]
fn collect_vff_titles_requests_and_statuses() {
    let g = golden("room_saves.json");
    let root = TempDir::new("mods-room-files-");
    let mask = |t: &str| t.replace(&root.str(), "<root>");
    let vff_user = root.join(&["vffUser"]);
    let vff_dir = root.join(&["vffUser", "NetplaySave", "title", "00010000", "52534245", "data"]);
    let vff = ppo_common::node_path::join(&[&vff_dir, "collect.vff"]);
    let x = sha256_hex(b"x");
    let mut vffs = vec![empty_collect_vff_sync(&vff_user, &x).unwrap()];
    std::fs::create_dir_all(&vff).unwrap();
    vffs.push(empty_collect_vff_sync(&vff_user, &x).unwrap());
    std::fs::remove_dir(&vff).unwrap();
    std::fs::write(&vff, "x").unwrap();
    vffs.push(empty_collect_vff_sync(&vff_user, &x).unwrap());
    vffs.push(empty_collect_vff_sync(&vff_user, &x).unwrap());
    vffs.push(empty_collect_vff_sync(&vff_user, EMPTY_COLLECT_VFF_SHA256).unwrap());
    vffs.push(empty_collect_vff_sync(&vff_user, &sha256_hex(b"y")).unwrap());
    ppo_common::assert_json_eq!(json!(vffs.iter().map(|v| v.as_deref().map(mask)).collect::<Vec<_>>()), g["vffs"]);

    for case in g["brawlTitles"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(is_brawl_title(case[0].as_str())), case[1], "{case}");
    }

    let online = root.join(&["Online"]);
    std::fs::create_dir_all(&online).unwrap();
    for case in g["requests"].as_array().unwrap() {
        let request: ModRoomRequest = serde_json::from_value(case["request"].clone()).unwrap();
        let id = write_mod_room_request_sync(&online, &request).unwrap();
        let text = std::fs::read_to_string(ppo_common::node_path::join(&[&online, MODS_REQUEST_FILE])).unwrap();
        let created: Value = serde_json::from_str(&text).unwrap();
        let masked = text.replacen(&id, "<id>", 1).replacen(created["createdAt"].as_str().unwrap(), "<createdAt>", 1);
        ppo_common::assert_json_eq!(json!(masked), case["text"]);
        let files: Vec<String> = std::fs::read_dir(&online).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        ppo_common::assert_json_eq!(json!(files), case["files"]);
    }
    let status_file = ppo_common::node_path::join(&[&online, MODS_STATUS_FILE]);
    for case in g["statuses"].as_array().unwrap() {
        match case["text"].as_str() {
            Some(t) => std::fs::write(&status_file, t).unwrap(),
            None => std::fs::write(&status_file, hex(case["bytes"].as_str().unwrap())).unwrap(),
        }
        let got = read_mod_room_status_sync(&online).map(|v| v.to_wire());
        assert_eq!(serde_json::to_string(&got).unwrap(), serde_json::to_string(&case["status"]).unwrap(), "{case}");
    }
    clear_mod_room_files_sync(&online);
    ppo_common::assert_json_eq!(json!(std::fs::read_dir(&online).unwrap().count()), json!(g["cleared"].as_array().unwrap().len()));
    clear_mod_room_files_sync(&root.join(&["no-such"]));

    let tz: chrono_tz::Tz = "America/New_York".parse().unwrap();
    let now = g["freshNow"].as_f64().unwrap();
    for case in g["fresh"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(is_fresh_status(case["date"].as_str().unwrap(), now, &tz)), case["fresh"], "{case}");
    }
}
