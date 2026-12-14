//! pplus_cards.json (made by pplus_cards.golden.ts from pplus_card_update.ts and pplus_builds.ts):
//! the same card updates on the same cards, with the same clock, must leave the same bytes and give
//! the same answers, errors, log lines, progress and beforeWrite calls; the release checks and the
//! version functions must answer the same.

use crate::golden;
use crate::support::{join, TempDir};
use ppo_brawl_assets::testing::fat_image::{build_fat, make_empty_fat32_image, pattern, BuildFat, EmptyFat32, Node};
use ppo_dolphin_install::error::ErrorKind;
use ppo_dolphin_install::pplus_builds::*;
use ppo_dolphin_install::pplus_card_update::*;
use ppo_dolphin_install::sd_card::sha256;
use ppo_dolphin_install::{clock, BoxFuture, InstallError, InstallResult};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};

fn write_on_card(image: &str, sd_path: &str, data: &[u8]) {
    let mut vol = clock::open_writable(image).unwrap();
    vol.write_file(sd_path, data).unwrap();
    vol.flush().unwrap();
    vol.close().unwrap();
}

fn tree(dir: &str) -> Value {
    if !std::path::Path::new(dir).exists() {
        return Value::Null;
    }
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort_by(|a, b| ppo_common::js::compare(a, b));
    Value::Array(
        names
            .iter()
            .map(|n| {
                let data = std::fs::read(join(&[dir, n])).unwrap();
                json!({ "path": n, "size": data.len(), "sha256": sha256(&data) })
            })
            .collect(),
    )
}

fn class(err: &InstallError) -> &'static str {
    match err.kind {
        ErrorKind::Fat => "FatError",
        _ => "Error",
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Before {
    None,
    Record,
    Fail,
}

#[tokio::test]
async fn pplus_cards_match_the_typescript() {
    let _globals = crate::CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let expected = golden("pplus_cards.json");
    let want = expected["steps"].as_array().unwrap();
    clock::fix_for_tests(Some(expected["clock"].as_i64().unwrap()));
    let root = TempDir::new("pplus-cards-");
    let masked = |text: &str| text.replace(&root.str(), "<root>");
    let mut steps: Vec<Value> = Vec::new();

    let cards = root.join(&["cards"]);
    std::fs::create_dir_all(&cards).unwrap();
    let gct_from = pattern(3000, 1);
    let gct_to = pattern(3100, 2);
    let changed = "/Project+/pf/fighter/mario/FitMario00.pac";
    let added = "/Project+/pf/stage/Nouvelle scène/Ünïcode Stâge.pac";
    let old = join(&[&cards, "old.raw"]);
    make_empty_fat32_image(&old, EmptyFat32::default()).unwrap();
    write_on_card(&old, "/Project+/NETPLAY.GCT", &gct_from);
    write_on_card(&old, changed, &pattern(9000, 3));
    write_on_card(&old, "/Project+/pf/sound/old song.brstm", &pattern(4000, 4));
    write_on_card(&old, "/Project+/codes/RSBE01.gct", &pattern(500, 5));
    write_on_card(&old, "/Project+/mine/my own file.txt", &pattern(100, 6));
    let fresh = join(&[&cards, "new.raw"]);
    make_empty_fat32_image(&fresh, EmptyFat32 { partitioned: true, ..EmptyFat32::default() }).unwrap();
    write_on_card(&fresh, "/Project+/NETPLAY.GCT", &gct_to);
    write_on_card(&fresh, changed, &pattern(12000, 7));
    write_on_card(&fresh, added, &pattern(2500, 8));
    write_on_card(&fresh, "/Project+/codes/RSBE01.gct", &pattern(600, 9));
    let other = join(&[&cards, "other.raw"]);
    make_empty_fat32_image(&other, EmptyFat32::default()).unwrap();
    write_on_card(&other, "/Project+/NETPLAY.GCT", &pattern(3000, 10));
    let garbage = join(&[&cards, "garbage.raw"]);
    std::fs::write(&garbage, pattern(4096, 11)).unwrap();
    let full = join(&[&cards, "full.raw"]);
    let full_tree = vec![Node::file("big.bin", pattern(512 * 65960, 12)), Node::dir("Project+", vec![Node::file("NETPLAY.GCT", gct_from.clone())])];
    std::fs::write(&full, build_fat(&BuildFat { fat: 32, partitioned: false, tree: full_tree })).unwrap();
    steps.push(json!({ "name": "cards", "tree": tree(&cards) }));

    // The updates as the script made them (their hashes are checked by the steps after).
    let updates = &want[1];
    let update: PPlusCardUpdate = serde_json::from_value(updates["update"].clone()).unwrap();
    let wrong_hash: PPlusCardUpdate = serde_json::from_value(updates["wrongHash"].clone()).unwrap();
    let missing_file: PPlusCardUpdate = serde_json::from_value(updates["missingFile"].clone()).unwrap();
    assert_eq!(update.probe.from, sha256(&gct_from));
    steps.push(updates.clone());

    let none_raw = join(&[&cards, "none.raw"]);
    let runs: Vec<(&str, &str, Option<&str>, &PPlusCardUpdate, Before, Option<&str>)> = vec![
        ("updated", &old, None, &update, Before::Record, None),
        ("already current", &old, None, &update, Before::None, Some("updated")),
        ("on neither", &other, None, &update, Before::None, None),
        ("unreadable", &garbage, None, &update, Before::None, None),
        ("no card", &old, None, &update, Before::None, Some("")),
        ("beforeWrite fails", &old, None, &update, Before::Fail, None),
        ("a wrong source file", &old, None, &wrong_hash, Before::None, None),
        ("a file the source lacks", &old, None, &missing_file, Before::None, None),
        ("no source card", &old, Some(&none_raw), &update, Before::None, None),
        ("source unreadable", &old, Some(&garbage), &update, Before::None, None),
        ("a full card", &full, None, &update, Before::None, None),
    ];
    let dir_of = |name: &str| {
        let slug: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        // `name.replace(/[^a-z0-9]+/gi, "-")`: runs of other characters are one dash.
        let mut out = String::new();
        for c in slug.chars() {
            if !(c == '-' && out.ends_with('-')) {
                out.push(c);
            }
        }
        root.join(&["runs", &out])
    };
    for (name, card, new_card, upd, before, copy_from) in runs {
        let dir = dir_of(name);
        std::fs::create_dir_all(&dir).unwrap();
        let target = join(&[&dir, "sd.raw"]);
        match copy_from {
            Some("") => {}
            Some(from) => {
                std::fs::copy(join(&[&dir_of(from), "sd.raw"]), &target).unwrap();
            }
            None => {
                std::fs::copy(card, &target).unwrap();
            }
        }
        let logs: Arc<Mutex<Vec<String>>> = Arc::default();
        let l = logs.clone();
        let log = move |m: String| l.lock().unwrap().push(m);
        let progress: Arc<Mutex<Vec<Value>>> = Arc::default();
        let p = progress.clone();
        let mut on_progress = move |d: u64, t: u64| -> InstallResult<()> {
            p.lock().unwrap().push(json!([d, t]));
            Ok(())
        };
        let calls: Arc<Mutex<Vec<Value>>> = Arc::default();
        let calls2 = calls.clone();
        let root_s = root.str();
        let before_fn: Box<BeforeCardWrite> = Box::new(move |c, paths, u| {
            calls2.lock().unwrap().push(json!({
                "card": c.replace(&root_s, "<root>"),
                "paths": paths,
                "update": { "from": u.from, "to": u.to },
                "cardSha256": sha256(&std::fs::read(c).unwrap()),
            }));
            let out: BoxFuture<'_, InstallResult<()>> =
                Box::pin(async move { if before == Before::Fail { Err(InstallError::new("could not keep them")) } else { Ok(()) } });
            out
        });
        let result = update_project_plus_card(UpdateProjectPlusCard {
            before_write: if before == Before::None { None } else { Some(&*before_fn) },
            on_progress: Some(&mut on_progress),
            log: Some(&log),
            ..UpdateProjectPlusCard::new(&target, new_card.unwrap_or(&fresh), upd)
        })
        .await;
        let mut s = Map::new();
        s.insert("name".into(), json!(name));
        match result {
            Ok(r) => {
                s.insert("result".into(), json!(r.as_str()));
            }
            Err(err) => {
                s.insert("error".into(), json!({ "class": class(&err), "message": masked(&err.message), "code": err.code }));
            }
        }
        s.insert("logs".into(), json!(logs.lock().unwrap().iter().map(|l| masked(l)).collect::<Vec<_>>()));
        s.insert("progress".into(), Value::Array(progress.lock().unwrap().clone()));
        s.insert("beforeWrite".into(), Value::Array(calls.lock().unwrap().clone()));
        s.insert("tree".into(), tree(&dir));
        s.insert("release".into(), json!(card_release(&target, upd).await.as_str()));
        steps.push(Value::Object(s));
    }
    for card in [&old, &fresh, &other, &garbage, &full, &none_raw] {
        let name = format!("cardRelease {}", ppo_dolphin_base::node_path::basename(card));
        steps.push(json!({ "name": name, "release": card_release(card, &update).await.as_str() }));
    }
    let real = card_update_to("v3.2.1").map(|r| {
        json!({ "from": r.from, "to": r.to, "probe": { "path": r.probe.path, "from": r.probe.from, "to": r.probe.to }, "write": r.write.len(), "remove": r.remove })
    });
    steps.push(json!({ "name": "cardUpdateTo", "real": real, "none": card_update_to("v9.9.9").map(|_| 1), "count": pplus_card_updates().len() }));
    clock::fix_for_tests(None);

    // pplus_builds
    let gcts = [pattern(2000, 20), pattern(2000, 21), pattern(2000, 22)];
    let made_up_value = want.iter().find(|s| s["name"] == "made-up builds").unwrap()["builds"].clone();
    let made_up: Vec<PPlusBuild> = serde_json::from_value(made_up_value.clone()).unwrap();
    assert_eq!(made_up[0].netplay_gct, sha256(&gcts[0]));
    steps.push(json!({ "name": "made-up builds", "builds": made_up_value }));
    let build_cards: Vec<(&str, Option<Vec<u8>>, Option<&str>)> = vec![
        ("a release's own, older", Some(gcts[0].clone()), None),
        ("the release's own", Some(gcts[2].clone()), Some("<version>9.9</version>")),
        ("another release's", Some(gcts[1].clone()), None),
        ("own codes, info older", Some(pattern(2000, 23)), Some("<info><Version> 3.1 </Version></info>")),
        ("own codes, info same", Some(pattern(2000, 24)), Some("<version>3.2</version>")),
        ("own codes, info newer", Some(pattern(2000, 25)), Some("<version>v3.3.0</version>")),
        ("own codes, info with v", Some(pattern(2000, 26)), Some("<version>V3.0.5</version>")),
        ("own codes, no info", Some(pattern(2000, 27)), None),
        ("own codes, info without version", Some(pattern(2000, 28)), Some("<info>nothing</info>")),
        ("no NETPLAY.GCT", None, Some("<version>1.0</version>")),
    ];
    let bdir = root.join(&["builds"]);
    std::fs::create_dir_all(&bdir).unwrap();
    for (i, (name, gct, info)) in build_cards.into_iter().enumerate() {
        let card = join(&[&bdir, &format!("{i}.raw")]);
        let mut children = Vec::new();
        if let Some(gct) = gct {
            children.push(Node::file("NETPLAY.GCT", gct));
        }
        if let Some(info) = info {
            children.push(Node::file("info.xml", info.as_bytes().to_vec()));
        }
        std::fs::write(&card, build_fat(&BuildFat { fat: 32, partitioned: i % 2 == 1, tree: vec![Node::dir("Project+", children)] })).unwrap();
        for release in ["v3.2.1", "v2.0.0", "v9.9.9"] {
            let result = other_project_plus_build(&card, release, Some(&made_up)).await;
            steps.push(json!({ "name": format!("otherProjectPlusBuild {name} {release}"), "card": i, "release": release, "result": result }));
        }
        let result = other_project_plus_build(&card, "v3.2.1", None).await;
        steps.push(json!({ "name": format!("otherProjectPlusBuild {name}, real builds"), "card": i, "result": result }));
    }
    let result = other_project_plus_build(&garbage, "v3.2.1", Some(&made_up)).await;
    steps.push(json!({ "name": "otherProjectPlusBuild unreadable", "result": result }));
    let all = pplus_builds();
    let build_json = |b: &PPlusBuild| json!({ "release": b.release, "publishedAt": b.published_at, "netplayGct": b.netplay_gct, "infoVersion": b.info_version });
    steps.push(json!({ "name": "PPLUS_BUILDS", "count": all.len(), "first": build_json(&all[0]), "last": build_json(all.last().unwrap()) }));
    let mut infos = want.iter().find(|s| s["name"] == "readInfoVersion").unwrap().clone();
    for case in infos["cases"].as_array_mut().unwrap() {
        case["version"] = json!(read_info_version(case["xml"].as_str().unwrap().as_bytes()));
    }
    steps.push(infos);
    let mut orders = want.iter().find(|s| s["name"] == "compareVersions").unwrap().clone();
    for case in orders["cases"].as_array_mut().unwrap() {
        case["order"] = json!(compare_versions(case["a"].as_str().unwrap(), case["b"].as_str().unwrap()));
    }
    steps.push(orders);

    for (i, w) in want.iter().enumerate().filter(|(_, w)| !crate::windows_answer(w)) {
        ppo_common::assert_json_eq!(steps.get(i), Some(w), "step {}", w["name"]);
    }
    assert_eq!(steps.len(), want.len());
}
