//! saves.json: save_import.

use ppo_brawl_assets::testing::fat_image::pattern;
use ppo_dolphin_mods::hash::sha256_hex;
use ppo_dolphin_mods::save_import::*;
use serde_json::{json, Value};

use crate::common::save::{make_data_bin, BinFile};
use crate::common::{golden, rt, TempDir};

fn pat(v: &Value) -> Vec<u8> {
    pattern(v[0].as_u64().unwrap() as usize, v[1].as_u64().unwrap() as u32)
}

fn build(spec: &Value) -> Vec<u8> {
    let files: Vec<BinFile> = spec["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| BinFile { name: f[0].as_str().unwrap().to_owned(), data: if f[1].is_null() { None } else { Some(pat(&f[1])) } })
        .collect();
    let mut bin = make_data_bin(spec["titleId"].as_str().unwrap(), &pat(&spec["banner"]), &files);
    for p in spec["patches"].as_array().unwrap() {
        bin[p[0].as_u64().unwrap() as usize] = p[1].as_u64().unwrap() as u8;
    }
    if let Some(cut) = spec["cut"].as_u64() {
        bin.truncate(cut as usize);
    }
    bin
}

fn err_obj(message: String) -> Value {
    json!({ "error": message })
}

#[test]
fn data_bins_names_and_titles() {
    let g = golden("saves.json");
    for case in g["bins"].as_array().unwrap() {
        let result = match read_data_bin(&build(&case["spec"])) {
            Ok(save) => json!({
                "titleId": save.title_id,
                "entries": save.entries.iter().map(|e| json!([e.path, e.data.as_ref().map(|d| sha256_hex(d))])).collect::<Vec<_>>(),
            }),
            Err(e) => err_obj(e.message),
        };
        ppo_common::assert_json_eq!(result, case["result"], "{}", case["spec"]);
    }
    for (n, want) in [0usize, 100, 0xf0c0, 0xf0c0 + 0x7f].iter().zip(g["smallBins"].as_array().unwrap()) {
        ppo_common::assert_json_eq!(json!(read_data_bin(&vec![3u8; *n]).unwrap_err().message), *want);
    }
    for case in g["escape"].as_array().unwrap() {
        assert_eq!(escape_nand_name(case["name"].as_str().unwrap()), case["escaped"].as_str().unwrap(), "{case}");
    }
    for case in g["titles"].as_array().unwrap() {
        let t = case["titleId"].as_str().unwrap();
        let game = title_game_id(t).map(Value::from).unwrap_or_else(|e| err_obj(e.message));
        ppo_common::assert_json_eq!(game, case["gameId"], "{case}");
        #[cfg(windows)]
        ppo_common::assert_json_eq!(title_data_dir("S", t).map(Value::from).unwrap_or_else(|e| err_obj(e.message)), case["dataDir"], "{case}");
    }
    for case in g["titleIdHex"].as_array().unwrap() {
        assert_eq!(title_id_hex(case["id"].as_f64().unwrap()).unwrap(), case["hex"].as_str().unwrap());
    }
    #[cfg(windows)]
    {
        let dirs: Vec<String> =
            ["14E34197D0329E2E".to_owned() + &"0".repeat(48), "abc".into(), "".into(), "日本語のハッシュ値ですよ十六文字超".into()].iter().map(|h| save_store_dir("U", h)).collect();
        ppo_common::assert_json_eq!(json!(dirs), g["storeDirs"]);
    }
}

#[cfg(windows)]
#[test]
fn finds_and_imports() {
    let g = golden("saves.json");
    let root = TempDir::new("mods-saves-");
    let mask = |s: &str| s.replace(&root.str(), "<root>");
    for l in g["layouts"].as_array().unwrap() {
        std::fs::create_dir_all(root.path().join("nand").join(l.as_str().unwrap())).unwrap();
    }
    let rt = rt();
    for case in g["finds"].as_array().unwrap() {
        let folder = ppo_common::node_path::join(&[&root.join(&["nand"]), case["pick"].as_str().unwrap()]);
        let found = match rt.block_on(find_nand_save(&folder, case["titleId"].as_str().unwrap())) {
            Ok(f) => json!(mask(&f)),
            Err(e) => err_obj(mask(&e.message)),
        };
        ppo_common::assert_json_eq!(found, case["found"], "{case}");
    }
    let user = root.join(&["User"]);
    std::fs::create_dir_all(&user).unwrap();
    fn list_tree(dir: &std::path::Path, rel: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries {
            let e = e.unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if e.file_type().unwrap().is_dir() {
                out.push(format!("{r}/"));
                list_tree(&e.path(), &r, out);
            } else {
                out.push(format!("{r} {}", sha256_hex(&std::fs::read(e.path()).unwrap())));
            }
        }
    }
    for (n, case) in g["imports"].as_array().unwrap().iter().enumerate() {
        let source = root.join(&[&format!("src{n}")]);
        let src = &case["source"];
        match src["kind"].as_str().unwrap() {
            "bin" => std::fs::write(&source, build(&src["spec"])).unwrap(),
            "tree" => {
                for (rel, spec) in src["tree"].as_object().unwrap() {
                    let p = std::path::Path::new(&source).join(rel);
                    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                    std::fs::write(p, pat(spec)).unwrap();
                }
            }
            _ => {}
        }
        let options = ImportSaveOptions {
            source,
            title_id: "00010000534d4e45".into(),
            user_folder: user.clone(),
            build_hash: format!("ABCDEF0123456789{}", "0".repeat(48)),
            now: case["now"].as_f64(),
        };
        let result = match rt.block_on(import_save(options)) {
            Ok(r) => {
                // As serialized: whole numbers without ".0".
                let save = serde_json::to_value(&r.save).unwrap();
                json!({ "files": save["files"], "bytes": save["bytes"], "folder": mask(&r.save.folder), "backup": r.backup.map(|b| mask(&b)) })
            }
            Err(e) => err_obj(mask(&e.message)),
        };
        ppo_common::assert_json_eq!(result, case["result"], "{n}");
        let mut tree = Vec::new();
        list_tree(std::path::Path::new(&user), "", &mut tree);
        tree.sort();
        ppo_common::assert_json_eq!(json!(tree), case["tree"], "{n}");
    }
}
