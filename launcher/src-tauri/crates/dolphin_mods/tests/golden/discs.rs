//! discs.json: disc_info.

use std::sync::{Arc, Mutex};

use ppo_common::node_path::join;
use ppo_dolphin_base::dolphin_tool::ExecFn;
use ppo_dolphin_base::error::DolphinError;
use ppo_dolphin_base::game_data::{ByteProgress, DiscPlatform, GameData};
use ppo_dolphin_base::js::JsNumber;
use ppo_dolphin_mods::disc_info::*;
use serde_json::{json, Value};

use ppo_common::testing::platform_golden;
use crate::common::{golden, opt_str, rt, TempDir};

/// JSON numbers as JavaScript writes them: a whole float is an integer, -0 is 0. Only for what
/// the test itself records (the progress calls), never for what the crate serializes.
fn js_numbers(v: Value) -> Value {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(x) if n.is_f64() && x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 => json!(x as i64),
            _ => Value::Number(n),
        },
        Value::Array(a) => Value::Array(a.into_iter().map(js_numbers).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, js_numbers(v))).collect()),
        v => v,
    }
}

fn info_json(r: Result<DiscInfo, ppo_common::node_error::NodeError>) -> (Value, Option<String>) {
    match r {
        // As serialized: `revision` must be written `1`, not `1.0`.
        Ok(info) => (json!(info), None),
        Err(e) => (Value::Null, Some(e.message)),
    }
}

/// An exec that records its calls (the scratch User folder masked) and answers `out`.
fn recording_exec(out: Option<String>) -> (ExecFn, Arc<Mutex<Vec<Value>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let c = calls.clone();
    let exec: ExecFn = Arc::new(move |file: String, args: Vec<String>, timeout: u64| {
        let mut call = vec![file];
        for (i, a) in args.iter().enumerate() {
            call.push(if i > 0 && args[i - 1] == "-u" { "<user>".to_owned() } else { a.clone() });
        }
        call.push(timeout.to_string());
        c.lock().unwrap().push(json!(call));
        let out = out.clone();
        Box::pin(async move { out.ok_or(DolphinError { message: "spawn tool ENOENT".into(), code: Some("ENOENT"), name: None }) })
    });
    (exec, calls)
}

#[test]
fn headers() {
    let g = golden(&platform_golden("discs.json"));
    for case in g["headers"].as_array().unwrap() {
        let (info, error) = info_json(parse_header_json(case["text"].as_str().unwrap()));
        if case["error"].is_string() {
            assert_eq!(error.as_deref(), case["error"].as_str(), "{case}");
        } else {
            ppo_common::assert_json_eq!(info, case["info"], "{case}");
        }
    }
}

#[test]
fn brawl_ids() {
    let g = golden(&platform_golden("discs.json"));
    for case in g["brawl"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(is_brawl_game_id(opt_str(&case["id"]))), case["brawl"], "{case}");
    }
}

#[test]
fn reads_and_hashes() {
    let g = golden(&platform_golden("discs.json"));
    let rt = rt();
    for case in g["infos"].as_array().unwrap() {
        let (exec, calls) = recording_exec(Some(case["text"].as_str().unwrap().to_owned()));
        let (info, error) = info_json(rt.block_on(read_disc_info("tool", "D:\\x y\\disc.wbfs", Some(exec))));
        if case["error"].is_string() {
            assert_eq!(error.as_deref(), case["error"].as_str(), "{case}");
        } else {
            ppo_common::assert_json_eq!(info, case["info"], "{case}");
        }
        ppo_common::assert_json_eq!(json!(*calls.lock().unwrap()), case["calls"], "{case}");
    }
    for case in g["sha1s"].as_array().unwrap() {
        let out = case["out"].as_str().map(str::to_owned);
        let disc = if out.is_some() { "C:/Games/My Games (USA)/Brawl.rvz" } else { "d.rvz" };
        let (exec, calls) = recording_exec(out.clone());
        match rt.block_on(disc_content_sha1("tool", disc, Some(exec))) {
            Ok(hash) => assert_eq!(Some(hash.as_str()), case["hash"].as_str(), "{case}"),
            Err(e) => {
                assert_eq!(Some(e.message.as_str()), case["error"].as_str(), "{case}");
                if case["code"].is_string() {
                    assert_eq!(Some(e.code.as_str()), case["code"].as_str(), "{case}");
                }
            }
        }
        if out.is_some() {
            ppo_common::assert_json_eq!(json!(*calls.lock().unwrap()), case["calls"], "{case}");
        }
    }
}

#[test]
fn plain_images_and_identities() {
    let g = golden(&platform_golden("discs.json"));
    let rt = rt();
    let root = TempDir::new("golden-discs-");
    let r = root.str();
    let mask = |t: &str| t.replace(&r, "<root>");
    for f in g["files"].as_array().unwrap() {
        let h = f[1].as_str().unwrap();
        let mut data: Vec<u8> = (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect();
        data.resize(data.len() + f[2].as_u64().unwrap() as usize, 9);
        std::fs::write(join(&[&r, f[0].as_str().unwrap()]), data).unwrap();
    }
    std::fs::create_dir(join(&[&r, "folder.iso"])).unwrap();
    for case in g["plain"].as_array().unwrap() {
        match rt.block_on(is_plain_disc_image(&join(&[&r, case["name"].as_str().unwrap()]))) {
            Ok(plain) => ppo_common::assert_json_eq!(json!(plain), case["plain"], "{case}"),
            Err(e) => {
                assert_eq!(mask(&e.message), case["error"].as_str().unwrap(), "{case}");
                assert_eq!(e.code, case["code"].as_str().unwrap(), "{case}");
            }
        }
    }

    for case in g["progress"].as_array().unwrap() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        let progress: ByteProgress = Arc::new(move |d, t| s.lock().unwrap().push(json!([d, t])));
        let (exec, calls) = recording_exec(Some("0E95949AC585F357E79FCD34B20670B5DCA97AC2\n".into()));
        let hash = rt.block_on(disc_content_sha1_with_progress("tool", &join(&[&r, case["name"].as_str().unwrap()]), Some(progress), Some(exec))).unwrap();
        ppo_common::assert_json_eq!(json!(hash), case["hash"], "{case}");
        ppo_common::assert_json_eq!(js_numbers(json!(*seen.lock().unwrap())), case["seen"], "{case}");
        let verbs: Vec<Value> = calls.lock().unwrap().iter().map(|c| c[1].clone()).collect();
        ppo_common::assert_json_eq!(json!(verbs), case["calls"], "{case}");
    }

    for case in g["identities"].as_array().unwrap() {
        let disc = case["disc"].as_str().unwrap();
        let calls = Arc::new(Mutex::new(Vec::<String>::new()));
        let got = match &case["gameData"] {
            Value::String(s) if s == "throws" || s == "wad" => {
                let read: ReadGameDataFn = Arc::new(|_, _, _| Box::pin(async { Err(ppo_common::node_error::NodeError::plain("DolphinTool gamedata failed")) }));
                let path = if s == "wad" {
                    if disc == "bad.Wad" {
                        std::fs::write(join(&[&r, disc]), "not a wad").unwrap();
                    }
                    join(&[&r, disc])
                } else {
                    disc.to_owned()
                };
                rt.block_on(disc_identity("tool", &path, None, Some(read), None))
            }
            game_data => {
                let game_data = game_data.as_str().map(str::to_owned);
                let (c1, c2) = (calls.clone(), calls.clone());
                let read: ReadGameDataFn = Arc::new(move |tool, d, _| {
                    c1.lock().unwrap().push(format!("read {tool} {d}"));
                    let game_data = game_data.clone();
                    Box::pin(async move {
                        Ok(GameData {
                            game_id: "RSBE01".into(),
                            revision: JsNumber(1.0),
                            platform: DiscPlatform::Wii,
                            data_offset: Some(JsNumber(0.0)),
                            tmd_sha1: None,
                            h3_ok: true,
                            used_block_errors: Some(JsNumber(0.0)),
                            unused_block_errors: Some(JsNumber(0.0)),
                            game_data,
                        })
                    })
                });
                let contents: ContentSha1Fn = Arc::new(move |tool, d, _| {
                    c2.lock().unwrap().push(format!("contents {tool} {d}"));
                    Box::pin(async { Ok("c".repeat(40)) })
                });
                rt.block_on(disc_identity("tool", disc, None, Some(read), Some(contents)))
            }
        };
        match got {
            Ok(id) => ppo_common::assert_json_eq!(json!(id), case["identity"], "{case}"),
            Err(e) => assert_eq!(mask(&e.message), case["error"].as_str().unwrap(), "{case}"),
        }
        ppo_common::assert_json_eq!(json!(*calls.lock().unwrap()), case["calls"], "{case}");
    }
}
