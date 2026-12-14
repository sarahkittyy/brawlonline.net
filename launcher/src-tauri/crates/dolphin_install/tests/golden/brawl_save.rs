//! brawl_save.json (made by brawl_save.golden.ts): ensureBrawlSave from the same saves and
//! templates, with the same clock, must leave the same files and answer and log the same; the pure
//! functions must answer the same over the same inputs.

use crate::support::{join, TempDir};
use crate::{base64, golden};
use ppo_dolphin_install::brawl_save::*;
use ppo_dolphin_install::clock;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

fn bytes(n: usize, seed: u32) -> Vec<u8> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            (s >> 24) as u8
        })
        .collect()
}

fn autosv(seed: u32, unlocked: bool, size: usize) -> Vec<u8> {
    let mut b = bytes(size, seed);
    for (from, to) in SAVE_UNLOCK_BYTES {
        for i in from..to.min(size) {
            b[i] = if unlocked { b[i] | 0x5a } else { b[i] & 0xa5 };
        }
    }
    b
}

type Files = Vec<(&'static str, Vec<u8>)>;

fn good_save(seed: u32, unlocked: bool) -> Files {
    vec![
        ("banner.bin", bytes(BRAWL_BANNER_SIZE as usize, seed)),
        ("autosv0.bin", autosv(seed + 1, unlocked, 0x2000)),
        ("autosv1.bin", autosv(seed + 2, unlocked, 0x2000)),
        ("filelist.dat", bytes(64, seed + 3)),
    ]
}

/// `{ ...files, [name]: data }`: replaces in place, or adds at the end.
fn with(mut files: Files, name: &'static str, data: Vec<u8>) -> Files {
    match files.iter_mut().find(|(n, _)| *n == name) {
        Some(slot) => slot.1 = data,
        None => files.push((name, data)),
    }
    files
}

fn without(files: Files, name: &str) -> Files {
    files.into_iter().filter(|(n, _)| *n != name).collect()
}

fn write_files(dir: &str, files: &Files) {
    std::fs::create_dir_all(dir).unwrap();
    for (name, data) in files {
        std::fs::write(join(&[dir, name]), data).unwrap();
    }
}

struct Ctx {
    root: TempDir,
}

impl Ctx {
    fn masked(&self, text: &str) -> String {
        text.replace(&self.root.str(), "<root>")
    }

    fn at(&self, parts: &[&str]) -> String {
        self.root.join(parts)
    }

    fn tree(&self, dir: &str) -> Value {
        if !std::path::Path::new(dir).exists() {
            return Value::Null;
        }
        let mut out = Vec::new();
        walk(dir, "", &mut out);
        Value::Array(out)
    }

    fn result(&self, r: &BrawlSaveResult) -> Value {
        let m = |s: &str| self.masked(s);
        let mb = |b: &Option<String>| b.as_deref().map(m);
        match r {
            BrawlSaveResult::Present { dir } => json!({ "action": "present", "dir": m(dir) }),
            BrawlSaveResult::Seeded { dir, from, files, bytes, removed, backup } => {
                json!({ "action": "seeded", "dir": m(dir), "from": m(from), "files": files, "bytes": bytes, "removed": removed, "backup": mb(backup) })
            }
            BrawlSaveResult::NoTemplate { dir, removed, backup } => {
                json!({ "action": "no-template", "dir": m(dir), "removed": removed, "backup": mb(backup) })
            }
        }
    }
}

fn walk(at: &str, rel: &str, out: &mut Vec<Value>) {
    let mut names: Vec<String> = std::fs::read_dir(at).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort_by(|a, b| ppo_common::js::compare(a, b));
    for name in names {
        let p = join(&[at, &name]);
        let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        if std::fs::metadata(&p).unwrap().is_dir() {
            out.push(json!({ "path": r, "kind": "dir" }));
            walk(&p, &r, out);
        } else {
            let data = std::fs::read(&p).unwrap();
            out.push(json!({ "path": r, "kind": "file", "size": data.len(), "sha256": ppo_dolphin_install::sd_card::sha256(&data) }));
        }
    }
}

#[tokio::test]
async fn brawl_save_matches_the_typescript() {
    let _clock = crate::CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let expected = golden("brawl_save.json");
    clock::fix_for_tests(Some(expected["clock"].as_i64().unwrap()));
    let c = Ctx { root: TempDir::new("brawl-save-") };
    let mut steps: Vec<Value> = Vec::new();

    let t = |name: &str| c.at(&["templates", name]);
    write_files(&brawl_save_dir(&t("good")), &good_save(100, true));
    write_files(&brawl_save_dir(&t("big-banner")), &with(good_save(200, true), "banner.bin", bytes(61600, 201)));
    std::fs::create_dir_all(brawl_save_dir(&t("empty"))).unwrap();
    write_files(&brawl_save_dir(&t("no-banner")), &vec![("autosv0.bin", autosv(300, true, 0x2000)), ("Ünïcödé.dat", bytes(10, 301))]);
    write_files(&brawl_save_dir(&t("half")), &with(good_save(400, true), "autosv1.bin", autosv(401, true, 0x250)));
    steps.push(json!({ "name": "templates", "tree": c.tree(&c.at(&["templates"])) }));

    enum Start {
        None,
        Folder,
        Files(Files),
    }
    let banner_upper = {
        let s = good_save(8, true);
        let banner = s[0].1.clone();
        without(with(s, "BANNER.BIN", banner), "banner.bin")
    };
    let starts: Vec<(&str, Start)> = vec![
        ("none", Start::None),
        ("empty folder", Start::Folder),
        ("good", Start::Files(good_save(1, true))),
        ("good, no unlocks", Start::Files(good_save(2, false))),
        ("good, short autosv", Start::Files(with(good_save(3, true), "autosv0.bin", autosv(4, true, 0x30)))),
        ("good, no autosv1", Start::Files(without(good_save(5, true), "autosv1.bin"))),
        ("banner too big", Start::Files(with(good_save(6, true), "banner.bin", bytes(61600, 7)))),
        ("BANNER.BIN", Start::Files(banner_upper)),
        ("no banner", Start::Files(vec![("filelist.dat", bytes(64, 9)), ("wc24pubk.mod", bytes(32, 10)), ("zz last.bin", bytes(5, 11))])),
    ];
    let template_sets: Vec<(&str, Vec<String>)> = vec![
        ("good", vec![t("good")]),
        ("missing, empty, then good", vec![t("missing"), t("empty"), t("good")]),
        ("big banner, then no banner", vec![t("big-banner"), t("no-banner")]),
        ("half", vec![t("half")]),
        ("none", vec![]),
    ];
    let mut n = 0;
    for (start_name, start) in &starts {
        for (set_name, roots) in &template_sets {
            for opt_name in ["default", "brokenOnly", "withUnlocks"] {
                let case_dir = c.at(&["cases", &n.to_string()]);
                n += 1;
                let nand_root = join(&[&case_dir, "Wii"]);
                match start {
                    Start::None => {}
                    Start::Folder => std::fs::create_dir_all(brawl_save_dir(&nand_root)).unwrap(),
                    Start::Files(files) => write_files(&brawl_save_dir(&nand_root), files),
                }
                let logs: Arc<Mutex<Vec<String>>> = Arc::default();
                let l = logs.clone();
                let log = move |m: String| l.lock().unwrap().push(m);
                let r = ensure_brawl_save(EnsureBrawlSave {
                    broken_only: opt_name == "brokenOnly",
                    with_unlocks: opt_name == "withUnlocks",
                    log: Some(&log),
                    ..EnsureBrawlSave::new(&nand_root, roots)
                })
                .await;
                let mut s = json!({ "name": format!("{start_name} / {set_name} / {opt_name}") });
                match r {
                    Ok(r) => s["result"] = c.result(&r),
                    Err(err) => s["error"] = json!(c.masked(&err.message)),
                }
                s["logs"] = json!(logs.lock().unwrap().iter().map(|l| c.masked(l)).collect::<Vec<_>>());
                s["tree"] = c.tree(&case_dir);
                steps.push(s);
            }
        }
    }

    let case_dir = c.at(&["cases", "backups"]);
    let nand_root = join(&[&case_dir, "Wii"]);
    let stamp = clock::iso_now().replace([':', '.'], "-");
    let given = join(&[&case_dir, "elsewhere", "Bäckups"]);
    for (name, backup_root) in [("taken backup names", None), ("a backup folder given", Some(given.as_str()))] {
        write_files(&brawl_save_dir(&nand_root), &good_save(50, false));
        std::fs::create_dir_all(join(&[&case_dir, "SaveBackups", "RSBE", &stamp])).unwrap();
        std::fs::create_dir_all(join(&[&case_dir, "SaveBackups", "RSBE", &format!("{stamp}-1")])).unwrap();
        let logs: Arc<Mutex<Vec<String>>> = Arc::default();
        let l = logs.clone();
        let log = move |m: String| l.lock().unwrap().push(m);
        let roots = [t("good")];
        let r = ensure_brawl_save(EnsureBrawlSave { with_unlocks: true, backup_root, log: Some(&log), ..EnsureBrawlSave::new(&nand_root, &roots) })
            .await
            .unwrap();
        let lines: Vec<String> = logs.lock().unwrap().iter().map(|l| c.masked(l)).collect();
        steps.push(json!({ "name": name, "result": c.result(&r), "logs": lines, "tree": c.tree(&case_dir) }));
    }
    clock::fix_for_tests(None);

    // The pure functions, over the script's inputs.
    let want: Vec<Value> = expected["steps"].as_array().unwrap().clone();
    let pure = |name: &str| want.iter().find(|s| s["name"] == name).unwrap().clone();
    let mut lacks = pure("lacksUnlocksOf");
    for case in lacks["cases"].as_array_mut().unwrap() {
        let (s, tpl) = (base64(case["save"].as_str().unwrap()), base64(case["template"].as_str().unwrap()));
        case["lacks"] = json!(lacks_unlocks_of(&s, &tpl));
    }
    steps.push(lacks);
    let mut usable = pure("isUsableBrawlSave");
    for case in usable["cases"].as_array_mut().unwrap() {
        let files: Vec<BrawlSaveFile> = case["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| BrawlSaveFile { name: f["name"].as_str().unwrap().to_owned(), size: f["size"].as_i64().unwrap() })
            .collect();
        case["usable"] = json!(is_usable_brawl_save(&files));
    }
    steps.push(usable);
    let mut roots = pure("nandRootFor");
    for case in roots["cases"].as_array_mut().unwrap() {
        case["root"] = json!(c.masked(&nand_root_for(case["user"].as_str().unwrap(), case["configured"].as_str())));
    }
    steps.push(roots);
    let mut dirs = pure("brawlSaveDir");
    for case in dirs["cases"].as_array_mut().unwrap() {
        case["dir"] = json!(brawl_save_dir(case["root"].as_str().unwrap()));
    }
    steps.push(dirs);

    for (i, w) in want.iter().enumerate().filter(|(_, w)| !crate::windows_answer(w)) {
        ppo_common::assert_json_eq!(steps.get(i), Some(w), "step {}", w["name"]);
    }
    assert_eq!(steps.len(), want.len());
}
