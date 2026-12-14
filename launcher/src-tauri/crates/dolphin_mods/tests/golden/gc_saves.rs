//! gc_saves.json: gc_save and template_saves.

use ppo_brawl_assets::testing::fat_image::pattern;
use ppo_dolphin_mods::gc_save::*;
use ppo_dolphin_mods::hash::sha256_hex;
use ppo_dolphin_mods::template_saves::clear_template_seeded_saves_sync;
use serde_json::{json, Value};

use crate::common::gc::{card_of, gci, gci_of, save_of};
use crate::common::{golden, TempDir};

fn summary(s: &GciSave) -> Value {
    json!({ "gameCode": s.game_code, "maker": s.maker, "fileName": s.file_name, "modified": s.modified, "data": sha256_hex(&s.data) })
}

fn err(message: String) -> Value {
    json!({ "error": message })
}

/// A file of a layout or a source: a `.gci`, a card, or pattern bytes.
fn file_bytes(f: &Value) -> Vec<u8> {
    if !f["gci"].is_null() {
        gci(&save_of(&f["gci"]))
    } else if !f["card"].is_null() {
        card_of(&f["card"])
    } else {
        pattern(f["bytes"][0].as_u64().unwrap() as usize, f["bytes"][1].as_u64().unwrap() as u32)
    }
}

fn write(path: &str, data: &[u8]) {
    std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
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

#[test]
fn gci_files_and_cards() {
    let g = golden("gc_saves.json");
    for case in g["gcis"].as_array().unwrap() {
        let result = read_gci(&gci_of(&case["spec"])).map(|s| summary(&s)).unwrap_or_else(|e| err(e.message));
        ppo_common::assert_json_eq!(result, case["result"], "{}", case["spec"]);
    }
    for case in g["cards"].as_array().unwrap() {
        let result = read_card_image(&card_of(&case["spec"])).map(|s| json!(s.iter().map(summary).collect::<Vec<_>>())).unwrap_or_else(|e| err(e.message));
        ppo_common::assert_json_eq!(result, case["result"], "{}", case["spec"]);
    }
    ppo_common::assert_json_eq!(json!(read_card_image(&vec![0u8; 2049 * GC_BLOCK_SIZE]).unwrap_err().message), g["bigCard"]);
    for case in g["names"].as_array().unwrap() {
        assert_eq!(gci_file_name(case["maker"].as_str().unwrap(), case["game"].as_str().unwrap(), case["file"].as_str().unwrap()), case["name"].as_str().unwrap());
    }
}

#[cfg(windows)]
#[test]
fn saves_found_in_folders_and_imported() {
    let g = golden("gc_saves.json");
    let root = TempDir::new("mods-gc-");
    let mask = |t: &str| t.replace(&root.str(), "<root>");
    for (l, layout) in g["layouts"].as_array().unwrap().iter().enumerate() {
        std::fs::create_dir_all(root.join(&[&format!("layout{l}")])).unwrap();
        for (rel, f) in layout.as_object().unwrap() {
            write(&root.join(&[&format!("layout{l}"), rel]), &file_bytes(f));
        }
    }
    for case in g["finds"].as_array().unwrap() {
        let base = format!("layout{}", case["layout"]);
        let p = root.join(&[&base, case["pick"].as_str().unwrap()]);
        let result = read_gc_saves_sync(&p, case["id"].as_str().unwrap())
            .map(|s| json!(s.iter().map(summary).collect::<Vec<_>>()))
            .unwrap_or_else(|e| err(mask(&e.message)));
        ppo_common::assert_json_eq!(result, case["result"], "{case}");
    }

    let user = root.join(&["netplay"]);
    for (n, case) in g["imports"].as_array().unwrap().iter().enumerate() {
        let ext = if case["source"]["card"].is_null() { "gci" } else { "raw" };
        let source = root.join(&[&format!("src{n}.{ext}")]);
        write(&source, &file_bytes(&case["source"]));
        let options = ImportGcSaveOptions {
            source,
            game_id: "GALE01".into(),
            user_folder: user.clone(),
            build_hash: format!("14E34197D0329E2E{}", "0".repeat(48)),
            now: case["now"].as_f64(),
        };
        let result = match import_gc_save_sync(&options) {
            // As serialized: whole numbers without ".0".
            Ok(r) => json!({
                "files": serde_json::to_value(&r.save).unwrap()["files"],
                "bytes": serde_json::to_value(&r.save).unwrap()["bytes"],
                "folder": mask(&r.save.folder),
                "modified": r.save.modified.is_some(),
                "backup": r.backup.map(|b| mask(&b)),
            }),
            Err(e) => err(mask(&e.message)),
        };
        ppo_common::assert_json_eq!(result, case["result"], "{}", case["source"]);
        ppo_common::assert_json_eq!(json!(list_tree(&user)), case["tree"], "{}", case["source"]);
    }
}

#[test]
fn template_saves_cleared() {
    let g = golden("gc_saves.json");
    let root = TempDir::new("mods-tpl-");
    for (l, case) in g["templates"].as_array().unwrap().iter().enumerate() {
        let u = root.join(&[&format!("tpl{l}")]);
        for rel in case["layout"].as_array().unwrap() {
            let rel = rel.as_str().unwrap();
            let p = ppo_common::node_path::join(&[&u, "Saves", rel]);
            if rel.ends_with('/') || !rel.contains('.') {
                std::fs::create_dir_all(&p).unwrap();
            } else {
                write(&p, b"x");
            }
        }
        let logs = std::sync::Mutex::new(Vec::<String>::new());
        let log = |m: &str| logs.lock().unwrap().push(m.to_owned());
        let cleared = clear_template_seeded_saves_sync(&u, &log).unwrap();
        let tree: Vec<String> = list_tree(&u)
            .into_iter()
            .map(|line| if line.starts_with("Saves/.pplus-template-saves-cleared ") { "Saves/.pplus-template-saves-cleared".to_owned() } else { line })
            .collect();
        let marker = std::fs::read_to_string(ppo_common::node_path::join(&[&u, "Saves", ".pplus-template-saves-cleared"])).unwrap();
        let again = clear_template_seeded_saves_sync(&u, &log).unwrap();
        let b = marker.as_bytes();
        let iso = b.len() == 25 && b[4] == b'-' && b[10] == b'T' && b[19] == b'.' && b[23] == b'Z' && b[24] == b'\n';
        ppo_common::assert_json_eq!(json!(cleared), case["cleared"]);
        ppo_common::assert_json_eq!(json!(again), case["again"]);
        ppo_common::assert_json_eq!(json!(*logs.lock().unwrap()), case["logs"]);
        ppo_common::assert_json_eq!(json!(tree), case["tree"]);
        ppo_common::assert_json_eq!(json!(iso || marker == "x"), case["marker"]);
    }
}
