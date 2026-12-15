//! hashes.json: build_hash_text, build_hash, code_keys, sd_hash's progress lines, wad.

use std::sync::{Arc, Mutex};

use ppo_dolphin_mods::build_hash::*;
use ppo_dolphin_mods::build_hash_text::card_codes_part;
use ppo_dolphin_mods::code_keys::{code_key, room_codes_from_lists};
use ppo_dolphin_mods::hash::sha256_hex;
use ppo_dolphin_mods::sd_hash::parse_sd_hash_progress;
use ppo_dolphin_mods::types::{CardCodeset, ModBuildParts, ModCodeKind};
use ppo_dolphin_mods::wad::*;
use serde_json::{json, Value};

use crate::common::wad::{make_wad, Content, WadOptions};
use ppo_common::testing::platform_golden;
use crate::common::{golden, opt_str, rt, TempDir};

fn hashes() -> Value {
    golden(&platform_golden("hashes.json"))
}

#[test]
fn build_hashes_and_code_keys() {
    let g = hashes();
    for case in g["combineBuildHash"].as_array().unwrap() {
        let parts: ModBuildParts = serde_json::from_value(case["parts"].clone()).unwrap();
        assert_eq!(combine_build_hash(&parts), case["hash"].as_str().unwrap(), "{case}");
    }
    for case in g["cardCodesPart"].as_array().unwrap() {
        let codes: CardCodeset = serde_json::from_value(case["codes"].clone()).unwrap();
        assert_eq!(card_codes_part(&codes), case["part"].as_str().unwrap());
    }
    for case in g["shortHash"].as_array().unwrap() {
        assert_eq!(short_hash(case["hash"].as_str().unwrap()), case["short"].as_str().unwrap());
    }
    let code = |v: &Value| -> (ModCodeKind, Vec<String>) { (serde_json::from_value(v["kind"].clone()).unwrap(), serde_json::from_value(v["lines"].clone()).unwrap()) };
    for case in g["codeKey"].as_array().unwrap() {
        let (kind, lines) = code(&case["code"]);
        assert_eq!(code_key(kind, &lines), case["key"].as_str().unwrap(), "{case}");
    }
    for case in g["roomCodes"].as_array().unwrap() {
        let names: Option<Vec<String>> = serde_json::from_value(case["names"].clone()).unwrap();
        let keys: Option<Vec<String>> = serde_json::from_value(case["keys"].clone()).unwrap();
        let lists: Vec<(ModCodeKind, Vec<String>)> = case["lists"].as_array().unwrap().iter().map(code).collect();
        let refs: Vec<(ModCodeKind, &[String])> = lists.iter().map(|(k, l)| (*k, l.as_slice())).collect();
        let got = room_codes_from_lists(names.as_deref(), keys.as_deref(), &refs);
        ppo_common::assert_json_eq!(serde_json::to_value(got).unwrap(), case["codes"], "{case}");
    }
    for case in g["sdHashProgress"].as_array().unwrap() {
        let got = parse_sd_hash_progress(case["line"].as_str().unwrap()).map(|p| json!({ "done": p.done, "total": p.total }));
        let want = &case["progress"];
        match (got, want) {
            (None, Value::Null) => {}
            (Some(g), w) => assert_eq!(g["done"].as_f64(), w["done"].as_f64(), "{case}"),
            (None, w) => panic!("{case}: {w}"),
        }
    }
}

fn options(i: u64) -> WadOptions {
    match i {
        0 => WadOptions::default(),
        1 => WadOptions { cert_fill: 9, ticket_fill: 8, tmd_signature_fill: 0, tmd_padding: 0x1234, footer: vec![5; 0x40], ..WadOptions::default() },
        2 => WadOptions { title_version: 3, ..WadOptions::default() },
        3 => WadOptions { ios: 0x0000000100000038, ..WadOptions::default() },
        4 => WadOptions { title_id: 0x000100014e414c4a, ..WadOptions::default() },
        5 => WadOptions { contents: Some(vec![]), ..WadOptions::default() },
        6 => WadOptions {
            contents: Some(
                (0..5u32)
                    .map(|i| Content { id: i * 3, index: i as u16, kind: if i == 0 { 1 } else { 0x4001 }, data: vec![(i + 1) as u8; 10 + i as usize * 70] })
                    .collect(),
            ),
            ..WadOptions::default()
        },
        _ => unreachable!(),
    }
}

#[test]
fn wads() {
    let g = hashes();
    let dir = TempDir::new("mods-hashes-");
    let rt = rt();
    for (n, case) in g["wads"].as_array().unwrap().iter().enumerate() {
        let mut wad = make_wad(options(case["options"].as_u64().unwrap()));
        for patch in case["patches"].as_array().unwrap() {
            wad[patch[0].as_u64().unwrap() as usize] = patch[1].as_u64().unwrap() as u8;
        }
        if let Some(cut) = case["cut"].as_u64() {
            wad.truncate(cut as usize);
        }
        let file = dir.join(&[&format!("w{n}.wad")]);
        std::fs::write(&file, &wad).unwrap();
        let (mut tmd, mut identity, mut error) = (Value::Null, Value::Null, Value::Null);
        match rt.block_on(read_wad_tmd(&file)) {
            Ok(t) => {
                tmd = json!(sha256_hex(&t));
                match rt.block_on(wad_identity(&file)) {
                    Ok(i) => identity = json!(i),
                    Err(e) => error = json!(e.message),
                }
            }
            Err(e) => error = json!(e.message),
        }
        assert_eq!((tmd, identity, error), (case["tmd"].clone(), case["identity"].clone(), case["error"].clone()), "{case}");
    }
    let mask = |s: String| s.replace(&dir.str(), "<root>");
    ppo_common::assert_json_eq!(json!(mask(rt.block_on(wad_identity(&dir.join(&["missing.wad"]))).unwrap_err().message)), g["wadMissing"]);
    #[cfg(windows)]
    ppo_common::assert_json_eq!(json!(mask(rt.block_on(wad_identity(&dir.str())).unwrap_err().message)), g["wadFolder"]);
    for case in g["tmdIdentity"].as_array().unwrap() {
        let n = case["length"].as_u64().unwrap() as usize;
        let mut t: Vec<u8> = (0..n).map(|i| ((i * 7 + 3) & 0xff) as u8).collect();
        if n >= 0x1e0 {
            t[0x1de..0x1e0].copy_from_slice(&3u16.to_be_bytes());
        }
        match wad_identity_of_tmd(&t) {
            Ok(i) => ppo_common::assert_json_eq!(json!(i), case["identity"]),
            Err(e) => ppo_common::assert_json_eq!(json!(e.message), case["error"]),
        }
    }
    for case in g["isWadPath"].as_array().unwrap() {
        assert_eq!(is_wad_path(case["path"].as_str().unwrap()), case["wad"].as_bool().unwrap(), "{case}");
    }
}

fn set_mtime(p: &str, secs: f64) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(secs);
    let f = std::fs::File::options().write(true).open(p).unwrap();
    f.set_times(std::fs::FileTimes::new().set_accessed(t).set_modified(t)).unwrap();
}

#[cfg(windows)]
#[test]
fn hash_keys_and_parts() {
    let g = hashes();
    let dir = TempDir::new("mods-hashes-");
    for f in g["files"].as_array().unwrap() {
        let p = dir.join(&[f["name"].as_str().unwrap()]);
        std::fs::write(&p, vec![0x61u8; f["size"].as_u64().unwrap() as usize]).unwrap();
        set_mtime(&p, f["mtime"].as_f64().unwrap());
    }
    let rt = rt();
    let mask = |s: String| s.replace(&dir.str(), "<root>");
    let full = |v: &Value| opt_str(v).map(|s| if s.is_empty() { String::new() } else { dir.join(&[s]) });
    for case in g["hashKeys"].as_array().unwrap() {
        let build = BuildPaths { disc_path: dir.join(&[case["disc"].as_str().unwrap()]), launcher_path: full(&case["launcher"]), sd_path: full(&case["sd"]) };
        let key = rt.block_on(build_hash_key(&build)).unwrap_or_else(|e| format!("error: {}", mask(e.message)));
        let sd_key = rt.block_on(sd_hash_key(build.sd_path.as_deref())).unwrap_or_else(|e| format!("error: {}", mask(e.message)));
        ppo_common::assert_json_eq!((json!(key), json!(sd_key)), (case["key"].clone(), case["sdKey"].clone()), "{case}");
    }
    let reports = g["reports"].clone();
    for case in g["computeBuildParts"].as_array().unwrap() {
        let report: Vec<(f64, f64)> =
            reports[case["report"].as_u64().unwrap() as usize].as_array().unwrap().iter().map(|r| (r[0].as_f64().unwrap(), r[1].as_f64().unwrap())).collect();
        let digest: DiscDigest = Arc::new(move |p: String, on_progress: Option<Progress>| {
            let report = report.clone();
            Box::pin(async move {
                if let Some(on_progress) = on_progress {
                    for (done, of) in report {
                        on_progress(done, of);
                    }
                }
                Ok(format!("digest-of-{}", ppo_common::node_path::basename(&p)))
            })
        });
        let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
        let s = seen.clone();
        let progress: Progress = Arc::new(move |done, total| s.lock().unwrap().push(json!([done, total])));
        let build = BuildPaths {
            disc_path: dir.join(&[case["disc"].as_str().unwrap()]),
            launcher_path: opt_str(&case["launcher"]).map(|l| dir.join(&[l])),
            sd_path: if case["sd"].as_bool().unwrap() { Some("x".to_owned()) } else { None },
        };
        let result = match rt.block_on(compute_build_parts(&build, &digest, Some(progress))) {
            Ok(parts) => serde_json::to_value(parts).unwrap(),
            Err(e) => json!({ "error": mask(e.message) }),
        };
        ppo_common::assert_json_eq!(result, case["result"], "{case}");
        let seen: Vec<Value> = seen.lock().unwrap().clone();
        let want: Vec<(f64, f64)> = case["seen"].as_array().unwrap().iter().map(|r| (r[0].as_f64().unwrap(), r[1].as_f64().unwrap())).collect();
        let got: Vec<(f64, f64)> = seen.iter().map(|r| (r[0].as_f64().unwrap(), r[1].as_f64().unwrap())).collect();
        assert_eq!(got, want, "{case}");
    }
}
