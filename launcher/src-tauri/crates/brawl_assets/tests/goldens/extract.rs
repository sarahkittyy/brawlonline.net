//! catalog, sources, sounds, items, stages and extract against tests/golden/extract.json.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use ppo_brawl_assets::catalog::{
    font_roles, parse_stock_texture_name, stock_file, stock_texture_name, texture_roles, Origin, BRSAR_FILE,
    SOUND_ROLES, STOCK_CHARACTERS,
};
use ppo_brawl_assets::extract::{
    extract_brawl_assets, extract_missing_sounds, keep_sd_files, read_manifest, sounds_outdated, DiscInput,
    ExtractOptions, KeepSdFilesOptions, MissingSoundsOptions,
};
use ppo_brawl_assets::items::{extract_item_icons, item_icon_texture, Icons, ITEM_ICON_ARCHIVE};
use ppo_brawl_assets::node_path;
use ppo_brawl_assets::sources::{
    read_layered, resolve_disc_root, sd_name_variants, DiscFolderSource, DiscIsoOptions, DiscIsoSource, ExecError,
    ExecOutput, GameFileSource, SdSource, PPLUS_ROOT,
};
use ppo_brawl_assets::stages::{extract_stage_icons, extract_stage_icons_of, STAGE_ICON_ARCHIVE};
use ppo_brawl_assets::testing::fat_image::{build_fat, BuildFat, Node};
use ppo_brawl_assets::{Error, Result};
use ppo_common::stages::StageInfo;
use serde_json::{json, Value};

use crate::common::{canon, first_difference, run_cases, sha256, FakeSource, Fixtures, TempDir};

const FIXED: &str = "2026-12-15T10:30:44.000Z";

/// The scratch folder of a run, and its `at`, `scrub` and `message` as the recording has them.
struct Scratch {
    dir: TempDir,
    path: String,
}

impl Scratch {
    fn new() -> Scratch {
        let dir = TempDir::new("brawl-extract-golden-");
        let path = dir.path().to_string_lossy().into_owned();
        Scratch { dir, path }
    }

    fn at(&self, rel: &str) -> String {
        let mut parts = vec![self.path.as_str()];
        parts.extend(rel.split('/').filter(|s| !s.is_empty()));
        node_path::join(&parts)
    }

    fn escaped(&self) -> String {
        serde_json::to_string(&self.path).unwrap().trim_matches('"').to_string()
    }

    /// A text with the scratch folder's path taken out, as it is written and as JSON has it. The golden file was
    /// made on Windows: elsewhere the rest of such a path is given its separators.
    fn scrub(&self, s: &str) -> String {
        let escaped = self.escaped();
        if cfg!(windows) {
            return s.replace(&escaped, "<tmp>").replace(&self.path, "<tmp>");
        }
        let mut out = String::new();
        let mut rest = s;
        while let Some(at) = rest.find(&self.path) {
            out.push_str(&rest[..at]);
            out.push_str("<tmp>");
            rest = &rest[at + self.path.len()..];
            let end = rest.find(['"', '\'', ',', ' ', '\n']).unwrap_or(rest.len());
            // In a JSON text (a manifest's) a backslash is two.
            let sep = if s.trim_start().starts_with('{') { "\\\\" } else { "\\" };
            out.push_str(&rest[..end].replace('/', sep));
            rest = &rest[end..];
        }
        out.push_str(rest);
        out
    }

    fn unscrub(&self, s: &str) -> String {
        s.replace("<tmp>", &self.escaped())
    }

    fn tried<T>(&self, r: Result<T>, ok: impl FnOnce(T) -> Value) -> Value {
        match r {
            Ok(v) => json!({ "ok": ok(v) }),
            Err(e) => json!({ "error": self.scrub(&e.message) }),
        }
    }
}

/// The script's `long`: the text, or its SHA-256 where the golden file holds that.
fn long(expected: &Value, text: &str) -> Value {
    if expected.is_object() {
        json!({ "sha256": sha256(text.as_bytes()), "size": text.encode_utf16().count() })
    } else {
        json!(text)
    }
}

fn bytes(b: Option<&[u8]>) -> Value {
    match b {
        Some(b) => json!({ "sha256": sha256(b), "size": b.len() }),
        None => Value::Null,
    }
}

fn write(file: &str, data: &[u8]) {
    std::fs::create_dir_all(node_path::dirname(file)).unwrap();
    std::fs::write(file, data).unwrap();
}

/// Every file under a folder: [path with slashes, SHA-256, size], in the order of the paths.
fn listing(dir: &str) -> Value {
    fn walk(d: &Path, rel: &str, out: &mut Vec<(String, String, usize)>) {
        for e in std::fs::read_dir(d).unwrap() {
            let e = e.unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            let p = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            if e.file_type().unwrap().is_dir() {
                walk(&e.path(), &p, out);
            } else if p == "manifest.json" {
                // (The manifest has the scratch folder's path in it: its text is looked at apart.)
                out.push((p, String::new(), 0));
            } else {
                let b = std::fs::read(e.path()).unwrap();
                out.push((p, sha256(&b), b.len()));
            }
        }
    }
    if !Path::new(dir).exists() {
        return Value::Null;
    }
    let mut out = Vec::new();
    walk(Path::new(dir), "", &mut out);
    out.sort();
    json!(out)
}

fn files_of<'a>(fx: &Fixtures, list: &'a Value) -> Vec<(&'a str, Vec<u8>)> {
    list.as_array().unwrap().iter().map(|f| (f[0].as_str().unwrap(), fx.build(&f[1]))).collect()
}

/// The card's tree for build_fat: folders in the order their first file comes.
fn fat_tree(files: &[(&str, Vec<u8>)]) -> Vec<Node> {
    let mut root: Vec<Node> = Vec::new();
    for (rel, data) in files {
        let parts: Vec<&str> = PPLUS_ROOT.split('/').filter(|s| !s.is_empty()).chain(rel.split('/')).collect();
        let mut level = &mut root;
        for name in &parts[..parts.len() - 1] {
            let at = match level.iter().position(|n| n.name == *name && n.children.is_some()) {
                Some(at) => at,
                None => {
                    level.push(Node::dir(name, Vec::new()));
                    level.len() - 1
                }
            };
            level = level[at].children.as_mut().unwrap();
        }
        level.push(Node::file(parts[parts.len() - 1], data.clone()));
    }
    root
}

fn sub(root: &str, parts: &[&str], rel: &str) -> String {
    let mut all = vec![root];
    all.extend(parts.iter().flat_map(|p| p.split('/')).filter(|s| !s.is_empty()));
    all.extend(rel.split('/'));
    node_path::join(&all)
}

/// Writes a world under a folder of the scratch one: the disc's folder, and the card's folder or image.
fn materialise(fx: &Fixtures, tmp: &Scratch, w: &Value, dir: &str) -> (String, Option<String>) {
    let disc_path = tmp.at(&format!("{dir}/disc"));
    let layout = w["layout"].as_str().unwrap();
    std::fs::create_dir_all(sub(&disc_path, &[layout], "system")).unwrap();
    let disc = files_of(fx, &w["disc"]);
    for (rel, data) in &disc {
        write(&sub(&disc_path, &[layout], rel), data);
    }
    if w["sd"].is_null() {
        return (disc_path, None);
    }
    let sd = files_of(fx, &w["sd"]);
    let kind = w["sdKind"].as_str().unwrap();
    if kind == "folder" {
        let sd_path = tmp.at(&format!("{dir}/sd"));
        std::fs::create_dir_all(&sd_path).unwrap();
        for (rel, data) in &sd {
            write(&sub(&sd_path, &[PPLUS_ROOT], rel), data);
        }
        return (disc_path, Some(sd_path));
    }
    let sd_path = tmp.at(&format!("{dir}/sd.raw"));
    let image = build_fat(&BuildFat {
        fat: if kind == "fat32" { 32 } else { 16 },
        partitioned: (disc.len() + sd.len()) % 2 == 0,
        tree: fat_tree(&sd),
    });
    write(&sd_path, &image);
    (disc_path, Some(sd_path))
}

thread_local! {
    /// While re-recording (`record_the_catalog_and_extraction_answers`): every answer given, in order.
    static RECORDED: RefCell<Option<Vec<Value>>> = const { RefCell::new(None) };
}

fn compare(got: Value, want: &Value) -> Option<String> {
    let recording = RECORDED.with(|r| r.borrow_mut().as_mut().map(|answers| answers.push(got.clone())).is_some());
    if recording {
        return None;
    }
    let (got, want) = (canon(&got), canon(want));
    (got != want).then(|| first_difference(&got, &want))
}

fn extraction(fx: &Fixtures, case: &Value, number: usize) -> Option<String> {
    let tmp = Scratch::new();
    let dir = format!("w{number}");
    let w = &case["in"];
    let (disc_path, sd_path) = materialise(fx, &tmp, w, &dir);
    let disc = DiscInput::Folder { path: disc_path };
    let cache_dir = tmp.at(&format!("{dir}/cache"));
    let manifest_file = node_path::join(&[&cache_dir, "manifest.json"]);
    let want = &case["out"];
    let mut progress: Vec<String> = Vec::new();
    let mut on_progress = |done: u32, total: u32, label: &str| progress.push(format!("{done}/{total} {label}"));
    let result = extract_brawl_assets(ExtractOptions {
        disc: Some(disc.clone()),
        sd_raw_path: sd_path.clone(),
        cache_dir: cache_dir.clone(),
        on_progress: Some(&mut on_progress),
        all_costumes: case["allCostumes"].as_bool().unwrap(),
        tmp_dir: None,
    });
    let mut out = match result {
        Ok(manifest) => {
            // The time of the extraction is the golden file's from here on.
            let at = manifest["extractedAt"].as_str().unwrap().to_string();
            let shape: String = at.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
            assert_eq!(shape, "0000-00-00T00:00:00.000Z", "extractedAt as toISOString writes it");
            let written = std::fs::read_to_string(&manifest_file).unwrap();
            let returned = manifest.to_json_pretty() == written;
            let text = written.replace(&at, FIXED);
            std::fs::write(&manifest_file, &text).unwrap();
            json!({
                "manifest": long(&want["manifest"], &tmp.scrub(&text)),
                "returned": returned,
                "readBack": read_manifest(&cache_dir).map(|m| m.to_json_pretty()) == Some(text),
                "outdated": sounds_outdated(&manifest.0).unwrap(),
            })
        }
        Err(e) => json!({ "error": tmp.scrub(&e.message) }),
    };
    out["progress"] = long(&want["progress"], &progress.join("\n"));
    out["files"] = listing(&cache_dir);
    if let Some(why) = compare(out, want) {
        return Some(format!("the extraction {why}"));
    }

    // The card's files kept, with the disc or without.
    if let Some(keep) = case.get("keep") {
        let dest_dir = tmp.at(&format!("{dir}/kept"));
        if !keep["had"].is_null() {
            write(&node_path::join(&[&dest_dir, "old", "file.bin"]), b"old");
        }
        if !keep["partial"].is_null() {
            write(&node_path::join(&[&format!("{dest_dir}.partial"), "left.bin"]), b"left");
        }
        let kept = keep_sd_files(&KeepSdFilesOptions {
            disc: keep["withDisc"].as_bool().unwrap().then(|| disc.clone()),
            sd_raw_path: sd_path.clone().unwrap(),
            dest_dir: dest_dir.clone(),
            tmp_dir: None,
        });
        let got = json!({
            "out": tmp.tried(kept, |k| json!({ "files": k.files, "bytes": k.bytes })),
            "files": listing(&dest_dir),
            "left": Path::new(&format!("{dest_dir}.partial")).exists(),
        });
        let want = json!({ "out": keep["out"], "files": keep["files"], "left": keep["left"] });
        if let Some(why) = compare(got, &want) {
            return Some(format!("the kept files {why}"));
        }
    }

    // The manifest changed by hand, and filled in again.
    for (n, step) in case["again"].as_array().unwrap().iter().enumerate() {
        let before = step["text"].as_str().map(|t| tmp.unscrub(t));
        match &before {
            None => {
                let _ = std::fs::remove_file(&manifest_file);
            }
            Some(text) => std::fs::write(&manifest_file, text).unwrap(),
        }
        for d in step["rm"].as_array().unwrap() {
            let _ = std::fs::remove_dir_all(node_path::join(&[&cache_dir, d.as_str().unwrap()]));
        }
        // What sounds_outdated says of it, when it is an object at all.
        let outdated = match before.as_deref().map(serde_json::from_str::<Value>) {
            Some(Ok(Value::Object(m))) => tmp.tried(sounds_outdated(&m), Value::Bool),
            _ => Value::Null,
        };
        let result = extract_missing_sounds(&MissingSoundsOptions {
            disc: disc.clone(),
            sd_raw_path: if step["noSd"].as_bool().unwrap() { None } else { sd_path.clone() },
            cache_dir: cache_dir.clone(),
            tmp_dir: None,
        });
        let got = json!({
            "outdated": outdated,
            "out": tmp.tried(result, |m| match m {
                Some(m) => long(&step["out"]["ok"], &tmp.scrub(&m.to_json_pretty())),
                None => Value::Null,
            }),
            "written": match std::fs::read_to_string(&manifest_file) {
                Ok(text) => long(&step["written"], &tmp.scrub(&text)),
                Err(_) => Value::Null,
            },
            "files": listing(&cache_dir),
        });
        let want =
            json!({ "outdated": step["outdated"], "out": step["out"], "written": step["written"], "files": step["files"] });
        if let Some(why) = compare(got, &want) {
            return Some(format!("step {n} of filling in again {why}"));
        }
    }
    drop(tmp.dir);
    None
}

fn icons_json(key: &str, icons: &Icons, missing: &[String]) -> Value {
    let mut map = serde_json::Map::new();
    for (number, icon) in icons {
        map.insert(number.to_string(), json!({ "file": icon.file, "name": icon.name }));
    }
    json!({ key: map, "missing": missing })
}

fn icons(fx: &Fixtures, case: &Value) -> Option<String> {
    let tmp = Scratch::new();
    let files = files_of(fx, &case["in"]);
    let fails = case["fails"].as_bool().unwrap();
    let mut got = serde_json::Map::new();
    for kind in ["items", "stages"] {
        let mut sd = FakeSource::sd("fake-sd", &files);
        let sd = case["sd"].as_bool().unwrap().then_some(&mut sd as &mut dyn GameFileSource);
        let mut written: Vec<Value> = Vec::new();
        let mut write_file = |rel: &str, data: &[u8]| {
            if fails && written.len() == 2 {
                return Err(Error::new("the disk is full"));
            }
            written.push(json!([rel, bytes(Some(data))]));
            Ok(())
        };
        let out = if kind == "items" {
            tmp.tried(extract_item_icons(sd, &mut write_file), |r| icons_json("items", &r.items, &r.missing))
        } else {
            tmp.tried(extract_stage_icons(sd, &mut write_file), |r| icons_json("stages", &r.stages, &r.missing))
        };
        got.insert(kind.to_string(), json!({ "out": out, "written": written }));
    }
    compare(Value::Object(got), &json!({ "items": case["items"], "stages": case["stages"] }))
}

fn stage_list(fx: &Fixtures, case: &Value) -> Option<String> {
    let tmp = Scratch::new();
    let list: Vec<StageInfo> = case["list"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| StageInfo {
            id: s["id"].as_u64().unwrap() as u32,
            name: Box::leak(s["name"].as_str().unwrap().to_string().into_boxed_str()),
            icon: s["icon"].as_u64().unwrap() as u32,
        })
        .collect();
    let mut sd = FakeSource::sd("s", &[(STAGE_ICON_ARCHIVE, fx.build(&case["in"]))]);
    let mut written: Vec<Value> = Vec::new();
    let result = extract_stage_icons_of(
        Some(&mut sd as &mut dyn GameFileSource),
        &mut |rel, data| {
            written.push(json!([rel, bytes(Some(data))]));
            Ok(())
        },
        &list,
        case["dir"].as_str().unwrap(),
    );
    let out = tmp.tried(result, |r| icons_json("stages", &r.stages, &r.missing));
    compare(json!({ "out": out, "written": written }), &json!({ "out": case["out"], "written": case["written"] }))
}

/// The folders and images the recorded source cases read, made once.
fn source_files(fx: &Fixtures, tmp: &Scratch) {
    let small: Vec<(&str, Vec<u8>)> = vec![
        ("menu2/a.pac", fx.build(&json!({ "gen": [3, 700, 5] }))),
        ("menu2/long name of a file.pac", fx.build(&json!({ "gen": [3, 1300, 6] }))),
        ("x_en.bin", vec![1, 2]),
        ("empty.bin", Vec::new()),
    ];
    write(&tmp.at("s/a/DATA/files/system/x.bin"), b"x");
    write(&tmp.at("s/a/DATA/files/menu2/a_en.pac"), b"disc a_en");
    write(&tmp.at("s/a/DATA/files/menu2/a.pac"), b"disc a");
    write(&tmp.at("s/a/DATA/files/x_en.bin"), b"disc x");
    std::fs::create_dir_all(tmp.at("s/a/DATA/files/dir")).unwrap();
    write(&tmp.at("s/b/files/system/x.bin"), b"x");
    write(&tmp.at("s/b/files/menu2/b.pac"), b"b");
    write(&tmp.at("s/c/system/x.bin"), b"x");
    write(&tmp.at("s/c/menu2/a.pac"), b"c");
    std::fs::create_dir_all(tmp.at("s/d")).unwrap();
    write(&tmp.at("s/e/system"), b"a file");
    write(&tmp.at("s/e/files/system"), b"a file");
    for (rel, data) in &small {
        write(&tmp.at(&format!("s/sd/Project+/pf/{rel}")), data);
        write(&tmp.at(&format!("s/sd/other/{rel}")), data);
    }
    write(&tmp.at("s/sd16.raw"), &build_fat(&BuildFat { fat: 16, partitioned: true, tree: fat_tree(&small) }));
    write(&tmp.at("s/sd32.raw"), &build_fat(&BuildFat { fat: 32, partitioned: false, tree: fat_tree(&small) }));
    write(&tmp.at("s/not.raw"), &[7u8; 4096]);
}

fn reads(tmp: &Scratch, src: &mut dyn GameFileSource, rels: &Value) -> Value {
    let mut out = vec![json!(src.kind().as_str()), json!(tmp.scrub(&src.label()))];
    for rel in rels.as_array().unwrap() {
        out.push(tmp.tried(src.read(rel.as_str().unwrap()), |d| bytes(d.as_deref().map(Vec::as_slice))));
    }
    out.push(tmp.tried(src.close(), |()| Value::Null));
    Value::Array(out)
}

fn source(tmp: &Scratch, case: &Value) -> Option<String> {
    let op = &case["in"];
    let path = tmp.at(op[1].as_str().unwrap());
    let result: Result<Value> = match op[0].as_str().unwrap() {
        "root" => resolve_disc_root(&path).map(|root| json!(tmp.scrub(&root))),
        "disc" => DiscFolderSource::open(&path).map(|mut src| reads(tmp, &mut src, &op[2])),
        "sd" => match op[2].as_str() {
            None => SdSource::open(&path),
            Some(root) => SdSource::open_at(&path, root),
        }
        .map(|mut src| reads(tmp, &mut src, &op[3])),
        _ => (|| {
            let mut disc = DiscFolderSource::open(&path)?;
            let mut sd = match op[2].as_str() {
                Some(sd) => Some(SdSource::open(&tmp.at(sd))?),
                None => None,
            };
            let hits = read_layered(&mut disc, sd.as_mut().map(|s| s as &mut dyn GameFileSource), op[3].as_str().unwrap());
            if let Some(sd) = &mut sd {
                sd.close()?;
            }
            Ok(json!(hits?.iter().map(|h| json!([h.origin.as_str(), h.path, bytes(Some(&h.data))])).collect::<Vec<_>>()))
        })(),
    };
    compare(tmp.tried(result, |v| v), &case["out"])
}

fn iso(tmp: &Scratch, case: &Value) -> Option<String> {
    let input = &case["in"];
    let plan = input["plan"].as_array().unwrap().clone();
    let own_tmp = input["tmpDir"].is_null();
    let calls: Rc<RefCell<Vec<Value>>> = Rc::default();
    let out_dir: Rc<RefCell<String>> = Rc::default();
    let exec = {
        let (calls, out_dir, plan) = (Rc::clone(&calls), Rc::clone(&out_dir), plan.clone());
        let (path, escaped) = (tmp.path.clone(), tmp.escaped());
        move |file: &str, args: &[String]| {
            let scrub = |s: &str| s.replace(&escaped, "<tmp>").replace(&path, "<tmp>");
            *out_dir.borrow_mut() = args[4].clone();
            let parent = node_path::dirname(&args[4]);
            let name = Path::new(&parent).file_name().unwrap().to_string_lossy().into_owned();
            let own = name.starts_with("brawl-assets-") && name.chars().count() == 19;
            let shown: Vec<String> = args
                .iter()
                .enumerate()
                .map(|(n, a)| if n == 4 && own_tmp { own.to_string() } else { scrub(a) })
                .collect();
            calls.borrow_mut().push(json!([scrub(file), shown]));
            let text = |v: &Value| v.as_str().map(str::to_string);
            let planned = plan.iter().find(|p| {
                format!("/{}", p["rel"].as_str().unwrap().replace('\\', "/").trim_start_matches('/')) == args[8]
            });
            let Some(p) = planned else {
                return Err(ExecError {
                    message: "not in the plan".to_string(),
                    stdout: Some(String::new()),
                    stderr: Some(String::new()),
                });
            };
            if let Some(fail) = p.get("fail") {
                return Err(ExecError {
                    message: text(&fail["message"]).unwrap(),
                    stdout: text(&fail["stdout"]),
                    stderr: text(&fail["stderr"]),
                });
            }
            if let Some(at) = p["at"].as_str() {
                let mut parts = vec![args[4].as_str()];
                parts.extend(at.split('/').chain(args[8].split('/')).filter(|s| !s.is_empty()));
                write(&node_path::join(&parts), format!("content of {}", args[8]).as_bytes());
            }
            Ok(ExecOutput::default())
        }
    };
    let opened = DiscIsoSource::open(DiscIsoOptions {
        iso_path: tmp.at(input["iso"].as_str().unwrap()),
        dolphin_tool_path: tmp.at(input["tool"].as_str().unwrap()),
        tmp_dir: input["tmpDir"].as_str().map(|d| tmp.at(d)),
        exec: Some(Box::new(exec)),
    });
    let result = opened.and_then(|mut src| {
        let mut reads = vec![json!(src.kind().as_str()), json!(tmp.scrub(&src.label()))];
        for n in input["order"].as_array().unwrap() {
            let rel = plan.get(n.as_u64().unwrap() as usize).map_or("not/planned.bin", |p| p["rel"].as_str().unwrap());
            reads.push(tmp.tried(src.read(rel), |d| bytes(d.as_deref().map(Vec::as_slice))));
        }
        let out_dir = out_dir.borrow().clone();
        let called = !out_dir.is_empty();
        let left_before = if called { listing(&out_dir) } else { Value::Null };
        src.close()?;
        let exists = |p: &str| if called { json!(Path::new(p).exists()) } else { Value::Null };
        Ok(json!({
            "reads": reads,
            "leftBefore": left_before,
            "outLeft": exists(&out_dir),
            "tmpLeft": exists(&node_path::dirname(&out_dir)),
        }))
    });
    let got = json!({ "out": tmp.tried(result, |v| v), "calls": *calls.borrow() });
    compare(got, &json!({ "out": case["out"], "calls": case["calls"] }))
}

fn catalog() -> Value {
    let stock_files = |o: Origin| json!({ "file": stock_file(o).file, "entry": stock_file(o).entry });
    json!({
        "textures": texture_roles().iter().map(|t| json!({
            "role": t.role,
            "description": t.description,
            "optional": t.optional,
            "slice": t.slice.map(|s| json!({ "top": s.top, "right": s.right, "bottom": s.bottom, "left": s.left })),
            "candidates": t.candidates.iter().map(|c| json!({
                "origin": c.origin.as_str(),
                "file": c.file,
                "entry": c.entry,
                "texture": c.texture,
                "width": c.width,
                "height": c.height,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "fonts": font_roles().iter().map(|f| json!({
            "role": f.role,
            "description": f.description,
            "family": f.family,
            "weightClass": f.weight_class,
            "optional": f.optional,
            "candidates": f.candidates.iter().map(|c| json!({
                "origin": c.origin.as_str(),
                "file": c.file,
                "entry": c.entry,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "sounds": SOUND_ROLES.iter().map(|s| json!({
            "role": s.role,
            "description": s.description,
            "optional": s.optional,
            "candidates": s.candidates.iter().map(|c| json!({ "origin": c.origin.as_str(), "sound": c.sound })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "stocks": STOCK_CHARACTERS.iter().map(|s| json!({
            "key": s.key,
            "name": s.name,
            "id": s.id,
            "pplusOnly": s.pplus_only,
            "discOnly": s.disc_only,
        })).collect::<Vec<_>>(),
        "stockFiles": { "sd": stock_files(Origin::Sd), "disc": stock_files(Origin::Disc) },
        "brsar": BRSAR_FILE,
        "itemArchive": ITEM_ICON_ARCHIVE,
        "stageArchive": STAGE_ICON_ARCHIVE,
        "pplusRoot": PPLUS_ROOT,
        "itemTextures": (0..110).map(item_icon_texture).collect::<Vec<_>>(),
    })
}

fn origin(v: &Value) -> Origin {
    if v == "sd" {
        Origin::Sd
    } else {
        Origin::Disc
    }
}

#[test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
fn the_look_is_extracted_as_recorded() {
    let sources = Scratch::new();
    let mut made = false;
    let mut number = 0;
    run_cases("extract.json", |fx, case| run_case(fx, case, &sources, &mut made, &mut number));
}

/// Writes this machine's answers into tests/golden/extract.json for the catalog's case and the extractions (their
/// manifests, files, progress and filling in again), after a change to the catalog's roles that changes them (bug
/// report #950 added the match-found sound). Only with `PPO_GOLDEN_RECORD=1`, and on Windows, where the file was
/// recorded: `cargo test -p ppo-brawl-assets --test goldens -- --ignored record_the_catalog`. The other cases, and
/// the hand-changed manifests the extractions are filled in from, stay as recorded from the TypeScript.
#[test]
#[ignore = "writes the golden file: PPO_GOLDEN_RECORD=1 after a change to the catalog's roles"]
fn record_the_catalog_and_extraction_answers() {
    if std::env::var_os("PPO_GOLDEN_RECORD").is_none() || !cfg!(windows) {
        return;
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join("extract.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut golden: Value = serde_json::from_str(&text).unwrap();
    let fx = Fixtures { list: golden["fixtures"].as_array().cloned().unwrap_or_default() };
    let first = lines.iter().position(|l| l.ends_with("\"cases\":[")).unwrap() + 1;
    let (sources, mut made, mut number) = (Scratch::new(), false, 0);
    for (i, case) in golden["cases"].as_array_mut().unwrap().iter_mut().enumerate() {
        RECORDED.with(|r| *r.borrow_mut() = Some(Vec::new()));
        let why = run_case(&fx, case, &sources, &mut made, &mut number);
        let answers = RECORDED.with(|r| r.borrow_mut().take()).unwrap();
        assert!(why.is_none(), "case {i}: {why:?}");
        let mut answers = answers.into_iter();
        let mut next = || answers.next().expect("an answer for each comparison");
        match case["fn"].as_str().unwrap() {
            "catalog" => case["out"] = next(),
            "extract" => {
                case["out"] = next();
                if case.get("keep").is_some() {
                    let kept = next();
                    for field in ["out", "files", "left"] {
                        case["keep"][field] = kept[field].clone();
                    }
                }
                for step in case["again"].as_array_mut().unwrap() {
                    let filled = next();
                    for field in ["outdated", "out", "written", "files"] {
                        step[field] = filled[field].clone();
                    }
                }
            }
            _ => continue,
        }
        let line = &mut lines[first + i];
        let comma = if line.ends_with(',') { "," } else { "" };
        *line = format!("{}{comma}", canon(case));
    }
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
}

fn run_case(fx: &Fixtures, case: &Value, sources: &Scratch, made: &mut bool, number: &mut usize) -> Option<String> {
    match case["fn"].as_str().unwrap() {
        "catalog" => compare(catalog(), &case["out"]),
        "stockTextureName" => {
            let rows = case["out"].as_array().unwrap();
            let got: Vec<Value> = rows
                .iter()
                .map(|row| {
                    let (id, costume) = (row[1].as_u64().unwrap() as u32, row[2].as_u64().unwrap() as u32);
                    json!([row[0], id, costume, stock_texture_name(origin(&row[0]), id, costume)])
                })
                .collect();
            compare(json!(got), &case["out"])
        }
        "parseStockTextureName" => {
            let parsed = |o: Origin, name: &str| match parse_stock_texture_name(o, name) {
                Some((id, costume)) => json!({ "id": id, "costume": costume }),
                None => Value::Null,
            };
            let got: Vec<Value> = case["in"]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| json!([parsed(Origin::Sd, n.as_str().unwrap()), parsed(Origin::Disc, n.as_str().unwrap())]))
                .collect();
            compare(json!(got), &case["out"])
        }
        "sdNameVariants" => {
            let got: Vec<Value> =
                case["in"].as_array().unwrap().iter().map(|p| json!(sd_name_variants(p.as_str().unwrap()))).collect();
            compare(json!(got), &case["out"])
        }
        "extract" => {
            *number += 1;
            extraction(fx, case, *number - 1)
        }
        "icons" => icons(fx, case),
        "stageList" => stage_list(fx, case),
        "source" | "iso" => {
            if !*made {
                source_files(fx, sources);
                write(&sources.at("i/game.iso"), b"iso");
                write(&sources.at("i/DolphinTool.exe"), b"");
                std::fs::create_dir_all(sources.at("i/folder")).unwrap();
                *made = true;
            }
            if case["fn"] == "source" {
                // The case rules of the file system: a name asked in capitals ("MENU2/A.PAC") is the
                // file on Windows and macOS, and no file on Linux (packaging/linux/README.md).
                let other_case = case["in"].to_string().contains("MENU2/A.PAC");
                source(sources, case).filter(|_| {
                    let windows = cfg!(target_os = "linux") && other_case;
                    if windows {
                        eprintln!("not compared on this system (Windows' answer): source {}", case["in"][1]);
                    }
                    !windows
                })
            } else {
                iso(sources, case).filter(|_| !crate::common::windows_answer(case, &case["out"]))
            }
        }
        other => Some(format!("a case of no known kind: {other}")),
    }
}

/// What Node says when a file is where the cache folder (or a folder above it) is to be made, as seen on Windows
/// (`fs.promises.mkdir(path, { recursive: true })`).
#[test]
fn a_file_in_the_way_of_the_cache_folder_is_told_as_node_tells_it() {
    let tmp = Scratch::new();
    write(&tmp.at("disc/system/x.bin"), b"x");
    write(&tmp.at("f"), b"x");
    let run = |cache: &str| {
        extract_brawl_assets(ExtractOptions {
            disc: Some(DiscInput::Folder { path: tmp.at("disc") }),
            cache_dir: tmp.at(cache),
            ..Default::default()
        })
        .unwrap_err()
    };
    let file = tmp.at("f");
    let err = run("f");
    assert_eq!((err.code(), err.message.clone()), (Some("EEXIST"), format!("EEXIST: file already exists, mkdir '{file}'")));
    for cache in ["f/a", "f/a/b"] {
        let err = run(cache);
        assert_eq!((err.code(), err.message.clone()), (Some("ENOTDIR"), format!("ENOTDIR: not a directory, mkdir '{file}'")));
    }
}
