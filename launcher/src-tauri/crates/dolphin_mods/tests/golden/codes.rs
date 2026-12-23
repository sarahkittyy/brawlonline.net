//! codes.json.gz: code_rules, codes and card_codes.

use ppo_brawl_assets::fat32::{BufferReader, FatImage};
use ppo_brawl_assets::testing::fat_image::{build_fat, BuildFat, Node};
use ppo_dolphin_mods::card_codes::*;
use ppo_dolphin_mods::code_rules::*;
use ppo_dolphin_mods::codes::*;
use ppo_dolphin_mods::hash::sha256_hex;
use ppo_dolphin_mods::types::{CardCodeset, ModBuildCodes, ModCode, ModCodeKind};
use serde::Serialize;
use serde_json::{json, Value};

use crate::common::{golden_gz, TempDir};

/// JSON text, keys in order: what JSON.stringify wrote.
fn text<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap()
}

fn kind(v: &Value) -> ModCodeKind {
    if v == "ar" {
        ModCodeKind::Ar
    } else {
        ModCodeKind::Gecko
    }
}

fn ini_json(c: &IniCodes) -> Value {
    json!({ "codes": c.codes, "enabled": c.enabled, "disabled": c.disabled })
}

fn codes_of(v: &Value) -> Vec<ModCode> {
    serde_json::from_value(v.clone()).unwrap()
}

#[test]
fn code_rules() {
    let g = golden_gz("codes.json.gz");
    for case in g["normalize"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(normalize_line(case["line"].as_str().unwrap(), kind(&case["kind"]))), case["out"], "{case}");
    }
    for case in g["pasted"].as_array().unwrap() {
        let t = case["text"].as_str().unwrap();
        let got = parse_pasted_code(t, kind(&case["kind"])).map(|p| json!({ "kind": p.kind, "lines": p.lines }));
        ppo_common::assert_json_eq!(json!(got), case["out"], "{case}");
        ppo_common::assert_json_eq!(json!(looks_like_action_replay(t)), case["ar"], "{case}");
    }
    for case in g["rooms"].as_array().unwrap() {
        let codes = codes_of(&case["codes"]);
        ppo_common::assert_json_eq!(json!(fits_room(&codes)), case["fits"]);
        ppo_common::assert_json_eq!(json!(gecko_lines(&codes)), case["gecko"]);
        ppo_common::assert_json_eq!(json!(codes.iter().map(|c| is_runnable(c.kind, &c.lines)).collect::<Vec<_>>()), case["runnable"]);
    }
    let on: ModBuildCodes = serde_json::from_value(json!({ "on": [{ "name": "n", "kind": "ar", "lines": ["a"], "author": "x", "notes": "y", "source": "own" }], "yours": [] })).unwrap();
    assert_eq!(text(&[room_codes(None), room_codes(Some(&on))]), text(&g["roomCodes"]));
    for case in g["iniNames"].as_array().unwrap() {
        let names = game_ini_names(case["id"].as_str().unwrap(), case["revision"].as_f64());
        ppo_common::assert_json_eq!(json!(names), case["names"], "{case}");
    }
}

#[test]
fn inis_and_tables() {
    let g = golden_gz("codes.json.gz");
    for case in g["inis"].as_array().unwrap() {
        assert_eq!(text(&ini_json(&parse_ini_codes(case["text"].as_str().unwrap()))), text(&case["parsed"]), "{}", case["text"]);
    }
    for case in g["dolphin"].as_array().unwrap() {
        let d = dolphin_codes(case["id"].as_str().unwrap(), case["revision"].as_f64());
        ppo_common::assert_json_eq!(json!(d.codes.len()), case["n"]);
        ppo_common::assert_json_eq!(json!(sha256_hex(text(&ini_json(&d)).as_bytes())), case["hash"], "{case}");
    }
    for case in g["dolphinShort"].as_array().unwrap() {
        assert_eq!(text(&ini_json(&dolphin_codes(case["id"].as_str().unwrap(), None))), text(&case["parsed"]));
    }
    for case in g["recommended"].as_array().unwrap() {
        let r = recommended_codes(case["id"].as_str().unwrap(), None, recommended_table());
        assert_eq!(text(&r), text(&case["codes"]));
        ppo_common::assert_json_eq!(json!(recommended_key(&r)), case["key"]);
    }
    for case in g["customRecommended"].as_array().unwrap() {
        let r = recommended_codes("X", None, &case["table"]);
        assert_eq!(text(&r), text(&case["codes"]));
        ppo_common::assert_json_eq!(json!(recommended_key(&r)), case["key"]);
    }
    for case in g["dbs"].as_array().unwrap() {
        assert_eq!(text(&parse_database_codes(case["text"].as_str().unwrap())), text(&case["codes"]), "{}", case["text"]);
    }
}

#[cfg(windows)]
#[test]
fn own_inis() {
    let g = golden_gz("codes.json.gz");
    let root = TempDir::new("mods-codes-");
    std::fs::create_dir_all(root.join(&["own1", "GameSettings"])).unwrap();
    std::fs::create_dir_all(root.join(&["own2", "GameSettings"])).unwrap();
    for (rel, t) in g["ownFiles"].as_object().unwrap() {
        std::fs::write(std::path::Path::new(&root.str()).join(rel), t.as_str().unwrap()).unwrap();
    }
    std::fs::write(
        root.join(&["own2", "GameSettings", "GAL.ini"]),
        [0x5b, 0x47, 0x65, 0x63, 0x6b, 0x6f, 0x5d, 0x0a, 0x24, 0xff, 0x0a, 0x30, 0x34, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x20, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x31],
    )
    .unwrap();
    let mask = |t: &str| t.replace(&root.str(), "<root>");
    for case in g["own"].as_array().unwrap() {
        let folders: Vec<String> = case["folders"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().replace("<root>", &root.str())).collect();
        let o = own_dolphin_codes_sync(&folders, case["id"].as_str().unwrap(), case["revision"].as_f64());
        assert_eq!(text(&o.ini.codes), text(&case["codes"]));
        ppo_common::assert_json_eq!(json!(o.ini.enabled), case["enabled"]);
        ppo_common::assert_json_eq!(json!(o.ini.disabled), case["disabled"]);
        ppo_common::assert_json_eq!(json!(o.files.iter().map(|f| mask(f)).collect::<Vec<_>>()), case["files"]);
    }
}

#[test]
fn lists_starts_updates_and_checks() {
    let g = golden_gz("codes.json.gz");
    let custom = g["customRecommended"].as_array().unwrap();
    let recs: Vec<Vec<IniCode>> = vec![
        vec![],
        recommended_codes("X", None, &custom[0]["table"]),
        recommended_codes("X", None, &custom[1]["table"]),
        recommended_codes("STKE08", None, recommended_table()),
        recommended_codes("RSBE01", None, recommended_table()),
    ];
    for case in g["combos"].as_array().unwrap() {
        let own = parse_ini_codes(case["ownText"].as_str().unwrap());
        let dolphin = parse_ini_codes(case["dolphinText"].as_str().unwrap());
        let rec = &recs[case["recIndex"].as_u64().unwrap() as usize];
        let yours = codes_of(&case["yours"]);
        let lists = code_lists(&OwnCodes { ini: own.clone(), files: vec!["f.ini".into()] }, &dolphin, &yours, rec);
        assert_eq!(text(&lists), text(&case["lists"]), "{case}");
        let start = starting_codes(&own, &dolphin, rec);
        assert_eq!(text(&start), text(&case["start"]));
        for (r, want) in recs.iter().zip(case["updates"].as_array().unwrap()) {
            let got = match update_recommended(&start, r) {
                None => json!("same"),
                Some(u) => serde_json::to_value(&u).unwrap(),
            };
            assert_eq!(text(&got), text(want));
        }
        let next = &recs[(case["recIndex"].as_u64().unwrap() as usize + 1) % recs.len()];
        for v in case["changedVariants"].as_array().unwrap() {
            let codes: ModBuildCodes = serde_json::from_value(v["codes"].clone()).unwrap();
            let got = match update_recommended(&codes, next) {
                None => json!("same"),
                Some(u) => serde_json::to_value(&u).unwrap(),
            };
            assert_eq!(text(&got), text(&v["update"]), "{v}");
        }
    }
    for case in g["cleans"].as_array().unwrap() {
        let input: ModBuildCodes = serde_json::from_value(case["input"].clone()).unwrap();
        assert_eq!(text(&clean_codes(&input)), text(&case["out"]), "{}", case["input"]);
    }
}

fn node(v: &Value) -> Node {
    let name = v["name"].as_str().unwrap();
    let n = match v["children"].as_array() {
        Some(children) => Node::dir(name, children.iter().map(node).collect()),
        None => Node::file(name, v["text"].as_str().unwrap_or("x").as_bytes().to_vec()),
    };
    if v["lowerCase"] == true {
        n.lower_case()
    } else {
        n
    }
}

fn set_of(v: &Value) -> Option<CardCodeset> {
    serde_json::from_value(v.clone()).ok()
}

#[cfg(windows)]
#[test]
fn card_codesets() {
    let g = golden_gz("codes.json.gz");
    let root = TempDir::new("mods-card-codes-");
    let mask = |t: &str| t.replace(&root.str(), "<root>");
    for (i, case) in g["cards"].as_array().unwrap().iter().enumerate() {
        let tree: Vec<Node> = case["tree"].as_array().unwrap().iter().map(node).collect();
        let bytes = build_fat(&BuildFat { fat: 32, partitioned: true, tree });
        let mut img = FatImage::from_reader(BufferReader::new(bytes.clone())).unwrap();
        let file = root.join(&[&format!("card{i}.raw")]);
        std::fs::write(&file, &bytes).unwrap();
        ppo_common::assert_json_eq!(json!(find_card_codesets(&mut img, "RSBE01")), case["found"], "{}", case["tree"]);
        ppo_common::assert_json_eq!(json!(read_card_codesets_sync(&file, Some("RSBE01")).unwrap()), case["viaFile"]);
        ppo_common::assert_json_eq!(json!(read_card_codesets_sync(&file, Some("SMNE01")).unwrap()), case["other"]);
        for (n, e) in case["extracted"].as_array().unwrap().iter().enumerate() {
            let set: CardCodeset = serde_json::from_value(e["set"].clone()).unwrap();
            let dir = root.join(&[&format!("extract{i}-{n}")]);
            let got = match extract_card_codes_sync(&file, &set, &dir) {
                Ok(f) => json!({
                    "set": e["set"],
                    "gct": mask(&f.gct),
                    "gctSha": sha256_hex(&std::fs::read(&f.gct).unwrap()),
                    "config": f.config.as_deref().map(|c| mask(c)),
                    "configSha": f.config.as_deref().map(|c| sha256_hex(&std::fs::read(c).unwrap())),
                }),
                Err(err) => {
                    let left: Option<Vec<String>> = std::fs::read_dir(&dir).ok().map(|d| d.map(|x| x.unwrap().file_name().to_string_lossy().into_owned()).collect());
                    json!({ "set": e["set"], "error": mask(&err.message), "left": left })
                }
            };
            ppo_common::assert_json_eq!(got, *e);
        }
    }
    ppo_common::assert_json_eq!(json!(mask(&read_card_codesets_sync(&root.join(&["missing.raw"]), Some("RSBE01")).unwrap_err().message)), g["cardMissing"]);
    for case in g["cardGames"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(is_card_codes_game(case[0].as_str())), case[1], "{case}");
    }
    for case in g["sameSets"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(same_card_codeset(set_of(&case[0]).as_ref(), set_of(&case[1]).as_ref())), case[2], "{case}");
    }
    for case in g["cardBuilds"].as_array().unwrap() {
        let codes = set_of(&case["cardCodes"]);
        let (l, s) = (case["launcherPath"].as_str(), case["sdPath"].as_str());
        ppo_common::assert_json_eq!(json!(active_card_codes(l, s, codes.as_ref())), case["active"], "{case}");
        ppo_common::assert_json_eq!(json!(card_codes_key(l, s, codes.as_ref())), case["key"], "{case}");
    }
}
