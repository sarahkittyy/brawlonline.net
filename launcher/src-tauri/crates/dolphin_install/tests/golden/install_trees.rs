//! install_trees.json (the bundled Dolphin, the game files' moves, the main folder and a local
//! installation, recorded): the same steps on the same scratch folders must give the recorded
//! answers, progress calls, log lines and trees.

use crate::{golden, js_number, whole_numbers};
use crate::support::{join, write, TempDir};
use ppo_core::Platform;
use ppo_dolphin_install::bundled_dolphin::*;
use ppo_dolphin_install::error::ErrorKind;
use ppo_dolphin_install::local_installation::{LocalDolphinInstallation, SeedProgress};
use ppo_dolphin_install::main_folder::{choose_main_folder, rebase_settings, try_rebase_settings, FolderMove, RebaseSettingsInput};
use ppo_dolphin_install::move_game_files::*;
use ppo_dolphin_install::{BoxFuture, InstallError, InstallResult};
use ppo_dolphin_base::types::DolphinLaunchType;
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};

struct Ctx {
    root: TempDir,
    steps: Vec<Value>,
}

impl Ctx {
    fn s(&self) -> String {
        self.root.str()
    }

    fn masked(&self, text: &str) -> String {
        text.replace(&self.s(), "<root>")
    }

    fn p(&self, rel: &str) -> String {
        let mut parts = vec![self.s()];
        parts.extend(rel.split('/').map(str::to_owned));
        let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
        join(&refs)
    }

    fn tree(&self, dir: &str) -> Value {
        if !std::path::Path::new(dir).exists() {
            return Value::Null;
        }
        let mut out = Vec::new();
        self.walk(dir, "", &mut out);
        Value::Array(out)
    }

    fn walk(&self, at: &str, rel: &str, out: &mut Vec<Value>) {
        let mut names: Vec<String> = std::fs::read_dir(at).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort_by(|a, b| ppo_common::js::compare(a, b));
        for name in names {
            let p = join(&[at, &name]);
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            // (A failed install leaves the old build's folder, named by the time.)
            let shown = match r.strip_prefix(".old-dolphin/") {
                Some(rest) => {
                    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                    if digits > 0 { format!(".old-dolphin/<time>{}", &rest[digits..]) } else { r.clone() }
                }
                None => r.clone(),
            };
            let meta = std::fs::symlink_metadata(&p).unwrap();
            if meta.file_type().is_symlink() {
                out.push(json!({ "path": shown, "kind": "link", "target": self.masked(&std::fs::read_link(&p).unwrap().to_string_lossy()) }));
            } else if meta.is_dir() {
                out.push(json!({ "path": shown, "kind": "dir" }));
                self.walk(&p, &r, out);
            } else {
                let data = std::fs::read(&p).unwrap();
                out.push(json!({ "path": shown, "kind": "file", "size": data.len(), "sha256": ppo_dolphin_install::sd_card::sha256(&data) }));
            }
        }
    }

    fn error_of(&self, err: &InstallError) -> Value {
        let class = match err.kind {
            ErrorKind::DiskSpace => "DiskSpaceError",
            ErrorKind::GameFilesMove => "GameFilesMoveError",
            ErrorKind::MainFolder => "MainFolderError",
            ErrorKind::Type => "TypeError",
            ErrorKind::System => "NodeError",
            _ => "Error",
        };
        // The disk space message names the scratch folder's drive, which differs between runs.
        let drive = format!(" {}", &self.s()[..2]);
        let message = self.masked(&err.message).replace(&drive, " <drive>");
        json!({ "class": class, "message": message, "code": err.code })
    }

    fn push(&mut self, name: &str, mut fields: Map<String, Value>, result: InstallResult<Value>) {
        let mut step = Map::new();
        step.insert("name".into(), json!(name));
        step.append(&mut fields);
        match result {
            Ok(value) => {
                step.insert("result".into(), value);
            }
            Err(err) => {
                step.insert("error".into(), self.error_of(&err));
            }
        }
        self.steps.push(Value::Object(step));
    }
}

/// The recording's `makeBundle`.
fn make_bundle(dir: &str, version: &str, files: &[(&str, &str)], extra: Value) {
    let mut size = 0;
    for (rel, content) in files {
        let mut parts = vec![dir];
        parts.extend(rel.split('/'));
        write(&join(&parts), content);
        size += content.len();
    }
    let mut entries: Vec<&str> = Vec::new();
    for (rel, _) in files {
        let first = rel.split('/').next().unwrap();
        if !entries.contains(&first) {
            entries.push(first);
        }
    }
    entries.sort();
    let mut manifest = json!({ "version": version, "executable": "Dolphin.exe", "entries": entries, "files": files.len(), "size": size });
    for (key, value) in extra.as_object().unwrap() {
        manifest[key] = value.clone();
    }
    write(&join(&[dir, "dolphin.json"]), serde_json::to_string(&manifest).unwrap());
}

fn roomy(_: &str) -> BoxFuture<'static, Option<f64>> {
    Box::pin(async { Some(100.0 * 1024.0 * 1024.0 * 1024.0) })
}

async fn install(c: &mut Ctx, name: &str, source: &str, dest: &str, launcher_version: Option<&str>, platform: Platform, free: &FreeFn) {
    let progress: Arc<Mutex<Vec<Value>>> = Arc::default();
    let logs: Arc<Mutex<Vec<String>>> = Arc::default();
    let (p, l) = (progress.clone(), logs.clone());
    let mut on_progress = move |cur: f64, total: f64| p.lock().unwrap().push(json!([js_number(cur), js_number(total)]));
    let log = move |m: String| l.lock().unwrap().push(m);
    let result = install_bundled_dolphin(InstallBundledDolphin {
        launcher_version,
        platform,
        on_progress: Some(&mut on_progress),
        log: Some(&log),
        free_bytes: Some(free),
        ..InstallBundledDolphin::new(source, dest)
    })
    .await;
    let mut fields = Map::new();
    fields.insert("progress".into(), Value::Array(progress.lock().unwrap().clone()));
    fields.insert("logs".into(), json!(logs.lock().unwrap().iter().map(|m| c.masked(m)).collect::<Vec<_>>()));
    fields.insert("tree".into(), c.tree(dest));
    let manifest_file = join(&[dest, "dolphin.json"]);
    fields.insert("manifestText".into(), std::fs::read_to_string(&manifest_file).map(Value::String).unwrap_or(Value::Null));
    let result = result.map(|r| json!({ "action": r.action.as_str(), "manifest": serde_json::to_value(&r.manifest).unwrap() }));
    c.push(name, fields, result);
}

type FreeFn = dyn Fn(&str) -> BoxFuture<'static, Option<f64>> + Send + Sync;

fn make_netplay(netplay: &str) {
    write(&join(&[netplay, "Dolphin.exe"]), "exe");
    write(&join(&[netplay, "Sys", "GameSettings", "x.ini"]), "sys");
    write(&join(&[netplay, "dolphin.json"]), r#"{"version":"1","executable":"Dolphin.exe","entries":["Dolphin.exe","Sys"],"files":2,"size":6}"#);
    write(&join(&[netplay, "User", "Wii", "sd.raw"]), vec![7u8; 300_000]);
    write(&join(&[netplay, "User", "Config", "Dolphin.ini"]), "[General]\n");
    write(&join(&[netplay, "pplus", "pplus.json"]), "{}");
    write(&join(&[netplay, "games", "a", "b.bin"]), vec![3u8; 5000]);
    write(&join(&[netplay, "mine.txt"]), "player's");
}

fn mtime_ms(p: &str) -> f64 {
    let since = std::fs::metadata(p).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap();
    since.as_secs() as f64 * 1e3 + f64::from(since.subsec_nanos()) / 1e6
}

async fn move_step(c: &mut Ctx, name: &str, from: &str, to: &str, rename: Option<&RenameFn>) {
    make_netplay(from);
    let progress: Arc<Mutex<Vec<Value>>> = Arc::default();
    let logs: Arc<Mutex<Vec<String>>> = Arc::default();
    let (p, l) = (progress.clone(), logs.clone());
    let mut on_progress = move |d: u64, t: u64| -> InstallResult<()> {
        p.lock().unwrap().push(json!([d, t]));
        Ok(())
    };
    let log = move |m: String| l.lock().unwrap().push(m);
    let result = move_game_files(MoveGameFiles { rename, on_progress: Some(&mut on_progress), log: Some(&log), ..MoveGameFiles::new(from, to) }).await;
    let mut fields = Map::new();
    if result.is_ok() && std::path::Path::new(&join(&[from, "games", "a", "b.bin"])).exists() {
        let whole = ppo_common::js::math_round(mtime_ms(&join(&[from, "games", "a", "b.bin"]))) == mtime_ms(&join(&[to, "games", "a", "b.bin"]));
        fields.insert("copiedMtimeIsWholeMs".into(), json!(whole));
    }
    fields.insert("progress".into(), Value::Array(progress.lock().unwrap().clone()));
    fields.insert("logs".into(), json!(logs.lock().unwrap().iter().map(|m| c.masked(m)).collect::<Vec<_>>()));
    fields.insert("from".into(), c.tree(from));
    fields.insert("to".into(), c.tree(to));
    c.push(name, fields, result.map(|r| serde_json::to_value(r).unwrap()));
}

#[cfg(windows)]
#[tokio::test]
async fn install_trees_as_recorded() {
    let _globals = crate::CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = Ctx { root: TempDir::new("install-trees-"), steps: Vec::new() };
    let b = |c: &Ctx, name: &str| c.p(&format!("bundles/{name}"));
    let d = |c: &Ctx, name: &str| c.p(&format!("dest/{name}/netplay"));
    let roomy: &FreeFn = &roomy;
    let win = Platform::Windows;

    // bundled_dolphin
    let png = "png".repeat(1000);
    let dll = "x".repeat(70000);
    let files1 = [
        ("Dolphin.exe", "exe-1"),
        ("Sys/GameSettings/RSBE01.ini", "ini-1"),
        ("Sys/Rollback/gp-v22.json", "{}"),
        ("Sys/Resources/a.png", png.as_str()),
        ("dll/one.dll", dll.as_str()),
    ];
    make_bundle(&b(&c, "v1"), "0.1.1", &files1, json!({ "built": "2026-10-01", "files": 5 }));
    let (v1, da) = (b(&c, "v1"), d(&c, "a"));
    install(&mut c, "fresh install", &v1, &da, None, win, roomy).await;
    install(&mut c, "same version again", &v1, &da, None, win, roomy).await;
    std::fs::remove_file(join(&[&da, "Sys", "Rollback", "gp-v22.json"])).unwrap();
    install(&mut c, "a file went missing", &v1, &da, None, win, roomy).await;
    std::fs::write(join(&[&da, "Sys", "GameSettings", "RSBE01.ini"]), "changed").unwrap();
    install(&mut c, "a file changed size", &v1, &da, None, win, roomy).await;
    write(&join(&[&da, "User", "Wii", "sd.raw"]), "card");
    write(&join(&[&da, "pplus-versions", "x"]), "kept");
    write(&join(&[&da, "Sys", "NetplaySave", "x"]), "gone");
    let v2 = b(&c, "v2");
    make_bundle(&v2, "0.1.2", &[("Dolphin.exe", "exe-2"), ("Sys/new.txt", "new"), ("plugins/p.dll", "p")], json!({}));
    install(&mut c, "update", &v2, &da, None, win, roomy).await;
    install(&mut c, "other launcher version", &v2, &da, Some("0.2.0"), win, roomy).await;
    let v020 = b(&c, "v020");
    make_bundle(&v020, "0.2.0-staging.abc", &[("Dolphin.exe", "exe-20")], json!({}));
    install(&mut c, "staging of the launcher's version", &v020, &da, Some("0.2.0"), win, roomy).await;
    install(&mut c, "old bundle, own install kept", &v2, &da, Some("0.2.0"), win, roomy).await;
    let (short, db) = (b(&c, "short"), d(&c, "b"));
    make_bundle(&short, "0.1.3", &[("Dolphin.exe", "exe-3"), ("Sys/a.ini", "ini")], json!({}));
    std::fs::remove_file(join(&[&short, "Sys", "a.ini"])).unwrap();
    install(&mut c, "short bundle", &short, &db, None, win, roomy).await;
    let noexe = b(&c, "noexe");
    make_bundle(&noexe, "0.1.4", &[("Dolphin.exe", "exe-4"), ("Sys/a.ini", "ini")], json!({}));
    std::fs::remove_file(join(&[&noexe, "Dolphin.exe"])).unwrap();
    install(&mut c, "bundle without its executable (win32)", &noexe, &db, None, win, roomy).await;
    install(&mut c, "bundle without its executable (linux)", &noexe, &db, None, Platform::Linux, roomy).await;
    let bad = b(&c, "bad");
    make_bundle(&bad, "0.1.5", &[("Dolphin.exe", "x"), ("games/evil", "x")], json!({}));
    install(&mut c, "bad entry", &bad, &db, None, win, roomy).await;
    let none = b(&c, "none");
    std::fs::create_dir_all(&none).unwrap();
    install(&mut c, "no manifest", &none, &db, None, win, roomy).await;
    let (nototals, dc) = (b(&c, "nototals"), d(&c, "c"));
    make_bundle(&nototals, "0.1.6", &[("Dolphin.exe", "exe-6")], json!({ "files": 0, "size": 6.0, "note": "x" }));
    install(&mut c, "manifest without totals", &nototals, &dc, None, win, roomy).await;
    let tiny: &FreeFn = &|_: &str| -> BoxFuture<'static, Option<f64>> { Box::pin(async { Some(1024.0 * 1024.0) }) };
    let de = d(&c, "e");
    install(&mut c, "no room", &v1, &de, None, win, tiny).await;
    // Hand-edited manifests whose entries are not all texts (CI writes texts only).
    let odd_bundle = |dir: &str, entries: Value, version: &str| {
        write(&join(&[dir, "Dolphin.exe"]), "exe-7");
        let manifest = json!({ "version": version, "executable": "Dolphin.exe", "entries": entries, "files": 1, "size": 5 });
        write(&join(&[dir, "dolphin.json"]), serde_json::to_string(&manifest).unwrap());
    };
    let odd_entries = [
        ("0", json!([0])),
        ("false", json!([false])),
        ("null", json!(["Dolphin.exe", null])),
        ("5", json!([5])),
        ("true", json!([true])),
        ("object", json!([{ "a": 1 }])),
        ("array with a slash", json!([["a", "/"]])),
        ("array with a backslash", json!([["x", "\\"]])),
        ("array", json!(["Dolphin.exe", ["a"]])),
        ("nested", json!([[null, 1.5, ["x", "/"]], "/"])),
    ];
    let df = d(&c, "f");
    for (name, entries) in odd_entries {
        let dir = b(&c, &format!("odd-{name}"));
        odd_bundle(&dir, entries, "0.1.7");
        install(&mut c, &format!("bundle entries: {name}"), &dir, &df, None, win, roomy).await;
    }
    let good = b(&c, "odd-good");
    odd_bundle(&good, json!(["Dolphin.exe"]), "0.1.7");
    let installed_with = |dest: &str, entries: Value, version: &str| {
        write(&join(&[dest, "Dolphin.exe"]), "exe-0");
        write(&join(&[dest, "Sys", "x.ini"]), "x");
        let manifest = json!({ "version": version, "executable": "Dolphin.exe", "entries": entries, "files": 1, "size": 5 });
        write(&join(&[dest, "dolphin.json"]), serde_json::to_string(&manifest).unwrap());
    };
    let dg = d(&c, "g");
    installed_with(&dg, json!([5, "Dolphin.exe"]), "0.1.7");
    install(&mut c, "installed entries: same version", &good, &dg, None, win, roomy).await;
    for (name, slug, entries) in [
        ("null", "null", json!(["Sys", null])),
        ("array", "array", json!([["Sys"]])),
        ("skipped array, then an object", "skipped-array-then-an-object", json!([["/"], { "a": 1 }])),
        ("skipped arrays", "skipped-arrays", json!([["/"], ["\\"], 7, 7])),
        ("numbers", "numbers", json!([7, 7])),
    ] {
        let dest = d(&c, &format!("h-{slug}"));
        installed_with(&dest, entries, "0.1.0");
        install(&mut c, &format!("installed entries: {name}"), &good, &dest, None, win, roomy).await;
    }
    let di = d(&c, "i");
    installed_with(&di, json!(["Dolphin.exe", 9]), "0.2.0");
    install(&mut c, "installed entries: launcher's own", &good, &di, Some("0.2.0"), win, roomy).await;
    let totals = bundle_totals(&v1, &["Dolphin.exe".into(), "Sys".into(), "dll".into(), "missing".into()]).await;
    c.push("bundleTotals", Map::new(), totals.map(|t| json!({ "files": t.files, "size": t.size })));
    let first = first_missing_file(&v1, &dc, &["Dolphin.exe".into(), "Sys".into()]).await;
    let first = first.map(|m| json!(c.masked(&m.unwrap_or_else(|| "null".into()))));
    c.push("firstMissingFile", Map::new(), first);
    let env_of = |value: Option<&'static str>| move |name: &str| (name == "PPO_BUNDLED_DOLPHIN").then(|| value.map(str::to_owned)).flatten();
    let sources = json!([
        bundled_dolphin_source(&BundledDolphinSourceCtx { env: &env_of(None), is_packaged: true, resources_path: "C:\\app\\resources" }),
        bundled_dolphin_source(&BundledDolphinSourceCtx { env: &env_of(Some("  ")), is_packaged: false, resources_path: "x" }),
        bundled_dolphin_source(&BundledDolphinSourceCtx { env: &env_of(Some("\u{a0}D:\\b\u{2028}")), is_packaged: false, resources_path: "x" }),
    ]);
    c.push("bundledDolphinSource", Map::new(), Ok(sources));
    let others: Vec<bool> = [("0.2.26", "0.2.30"), ("v0.2.30-rc", " 0.2.30+meta "), ("Dolphin 1.2.3.4", "1.2.3"), ("", "0.0.1")]
        .iter()
        .map(|(a, l)| is_other_release_dolphin(Some(a), l))
        .collect();
    c.push("isOtherReleaseDolphin", Map::new(), Ok(json!(others)));
    let messages = json!([
        other_release_dolphin_message("C:\\Users\\a\\OneDrive - X\\BO\\resources\\dolphin", "0.2.26", "0.2.30-staging.1"),
        other_release_dolphin_message("C:\\BO\\resources\\dolphin", "0.2.26", "0.2.30"),
    ]);
    c.push("otherReleaseDolphinMessage", Map::new(), Ok(messages));
    let one_drive: Vec<bool> =
        ["C:\\onedrive\\x", "C:\\OneDrive -\\x", "/home/a/OneDrive - Org/x", "C:\\OneDriveX\\y"].iter().map(|p| in_one_drive_folder(p)).collect();
    c.push("inOneDriveFolder", Map::new(), Ok(json!(one_drive)));

    // move_game_files
    let exdev: Box<RenameFn> = Box::new(|_: String, _: String| -> BoxFuture<'static, InstallResult<()>> {
        Box::pin(async { Err(InstallError::new("cross-device link not permitted").with_code("EXDEV")) })
    });
    let (m1f, m1t) = (c.p("m1/netplay"), c.p("m1/D/BO"));
    move_step(&mut c, "move by rename", &m1f, &m1t, None).await;
    let (m2f, m2t) = (c.p("m2/netplay"), c.p("m2/D/BO"));
    move_step(&mut c, "move by copy", &m2f, &m2t, Some(&*exdev)).await;
    let removed = remove_game_files(&m2f).await;
    let mut fields = Map::new();
    fields.insert("tree".into(), c.tree(&m2f));
    // (The recording sets `tree` inside the step and answers undefined: no `result` key.)
    match removed {
        Ok(()) => {
            let mut step = Map::new();
            step.insert("name".into(), json!("removeGameFiles"));
            step.append(&mut fields);
            c.steps.push(Value::Object(step));
        }
        Err(err) => c.push("removeGameFiles", fields, Err(err)),
    }
    let calls = Arc::new(Mutex::new(0));
    let flaky: Box<RenameFn> = Box::new(move |a: String, b: String| -> BoxFuture<'static, InstallResult<()>> {
        let call = {
            let mut calls = calls.lock().unwrap();
            *calls += 1;
            *calls
        };
        Box::pin(async move {
            if call == 3 {
                return Err(InstallError::new("in use").with_code("EBUSY"));
            }
            std::fs::rename(&a, &b).map_err(|err| InstallError::io_dest(&err, "rename", &a, &b))
        })
    });
    let (m3f, m3t) = (c.p("m3/netplay"), c.p("m3/D/BO"));
    move_step(&mut c, "a failed move is put back", &m3f, &m3t, Some(&*flaky)).await;
    for (name, picked, current, install_folder) in [
        ("target: empty", "t1/new", "t1/netplay", None),
        ("target: copy of the game files", "m1/D/BO", "t2/netplay", None),
        ("target: in use", "t3/netplay", "t3/netplay", None),
        ("target: inside", "t4/netplay/sub", "t4/netplay", None),
        ("target: install folder", "t5/BO/game", "t5/netplay", Some("t5/BO")),
        ("target: has other things", "m2", "t6/netplay", None),
    ] {
        let install_folder = install_folder.map(|i| c.p(i));
        let target = choose_game_files_target(&c.p(picked), &c.p(current), "Brawl Online", install_folder.as_deref()).await;
        let target = target.map(|t| json!({ "folder": c.masked(&t.folder), "kind": serde_json::to_value(t.kind).unwrap() }));
        c.push(name, Map::new(), target);
    }

    // main_folder
    write(&c.p("mf/bo/Game Files/x"), "x");
    write(&c.p("mf/bo/THUMBS.DB"), "x");
    write(&c.p("mf/full/x.txt"), "x");
    write(&c.p("mf/full/Brawl Online/y.txt"), "x");
    write(&c.p("mf/file"), "x");
    for picked in ["mf/bo", "mf/new", "mf/full", "mf/file", "mf/m"] {
        let chosen = choose_main_folder(&c.p(picked), "Brawl Online").await.map(|f| json!(c.masked(&f)));
        c.push(&format!("chooseMainFolder {picked}"), Map::new(), chosen);
    }
    let from = c.p("Docs/BO");
    let to = c.p("New/Replays");
    let extra = [from.clone(), join(&[&from, "x"]), c.p("other")];
    let clips_folder = join(&[&from, "..", "BO", "Clips"]);
    let favorites = [format!("{from}\\a|b.brep|combo|1"), "no-bars".to_owned(), "x|y".to_owned(), format!("{from}/c.brep|k|2")];
    let clips = [json!({ "path": join(&[&from, "c.brep"]), "startFrame": 1, "extra": true }), json!({ "startFrame": 2, "path": "elsewhere" })];
    let updates = rebase_settings(
        RebaseSettingsInput { extra_slp_paths: &extra, clips_folder: Some(&clips_folder), favorite_highlights: &favorites, favorite_replays: &[], manual_clips: &clips, removed_hotkey_clips: &[] },
        &[FolderMove { from: from.clone(), to: to.clone() }, FolderMove { from: to.clone(), to: c.p("Final") }],
    );
    let text = serde_json::to_string(&updates).unwrap();
    let escaped = serde_json::to_string(&c.s()).unwrap();
    let updates: Value = serde_json::from_str(&text.replace(&escaped[1..escaped.len() - 1], "<root>")).unwrap();
    c.push("rebaseSettings", Map::new(), Ok(updates));
    // Hand-edited manual clips (the settings file is not checked).
    let odd_clips = [
        ("null", json!([{ "path": "a" }, null]), true),
        ("null, no move", json!([null]), false),
        ("no path", json!([{ "startFrame": 1 }]), true),
        ("no path, no move", json!([{ "startFrame": 1 }]), false),
        ("a number", json!([{ "path": 5 }]), true),
        ("an array", json!([{ "path": ["x"] }]), true),
        ("an object", json!([{ "path": { "a": 1 } }]), true),
        ("null path", json!([{ "path": null }]), true),
        ("a text", json!(["clip"]), true),
        ("true", json!([{ "path": true }]), true),
    ];
    for (name, clips, moved) in odd_clips {
        let clips = clips.as_array().unwrap().clone();
        let moves = if moved { vec![FolderMove { from: "C:\\a".into(), to: "D:\\b".into() }] } else { Vec::new() };
        let updates = try_rebase_settings(
            RebaseSettingsInput { extra_slp_paths: &[], clips_folder: None, favorite_highlights: &[], favorite_replays: &[], manual_clips: &clips, removed_hotkey_clips: &[] },
            &moves,
        );
        c.push(&format!("rebaseSettings: clips {name}"), Map::new(), updates.map(|u| serde_json::to_value(u).unwrap()));
    }

    // local_installation's seed from a template
    let template = c.p("seed/template");
    write(&join(&[&template, "Launcher", "Project+ Netplay Launcher.dol"]), vec![1u8; 3000]);
    write(&join(&[&template, "Wii", "sd.raw"]), vec![2u8; 3 * 1024 * 1024 + 5]);
    write(&join(&[&template, "Wii", "title", "data.bin"]), vec![3u8; 500]);
    write(&join(&[&template, "Cache", "x"]), "skip");
    write(&join(&[&template, "Load", "Textures", "x"]), "skip");
    write(&join(&[&template, "Config", "Dolphin.ini"]), "[Core]\n");
    let inst = LocalDolphinInstallation::new(DolphinLaunchType::Netplay, &c.p("seed/Dolphin.exe"), &c.p("seed/data"), Some(&template), false);
    write(&join(&[inst.user_folder(), "Config", "Dolphin.ini"]), "mine");
    let progress: Arc<Mutex<Vec<Value>>> = Arc::default();
    let p = progress.clone();
    let listener: SeedProgress = Arc::new(move |d, t| p.lock().unwrap().push(json!([d, t])));
    let captured = ppo_core::log::capture();
    inst.ensure_user_folder(Some(listener)).await.unwrap();
    let lines: Vec<String> = captured
        .take()
        .into_iter()
        .filter(|line| line.scope == "dolphin/localInstallation")
        .map(|line| format!("{} [{}] {}", line.level.name(), line.scope, line.text))
        .collect();
    let mut fields = Map::new();
    fields.insert("progress".into(), Value::Array(progress.lock().unwrap().clone()));
    let time = regex::Regex::new(r" in \d+\.\d s$").unwrap();
    fields.insert(
        "logs".into(),
        json!(lines.iter().map(|l| time.replace(&c.masked(l), " in <time> s").into_owned()).collect::<Vec<_>>()),
    );
    fields.insert("tree".into(), c.tree(inst.user_folder()));
    c.push("seed", fields, Ok(Value::Null));

    // local_installation's importConfig (fs.promises.cp with recursive and force)
    fn link(target: &str, p: &str, dir: bool) {
        std::fs::create_dir_all(std::path::Path::new(p).parent().unwrap()).unwrap();
        if dir {
            std::os::windows::fs::symlink_dir(target, p).unwrap();
        } else {
            std::os::windows::fs::symlink_file(target, p).unwrap();
        }
    }
    type Prepare<'p> = &'p dyn Fn(&str, &str);
    let cases: Vec<(&str, &str, &str, Prepare<'_>)> = vec![
        ("over a User folder", "imp/a", "imp/old-a", &|user: &str, old: &str| {
            write(&join(&[old, "Config", "Dolphin.ini"]), "[Core]\nnew");
            write(&join(&[old, "Wii", "title", "x.bin"]), vec![1u8; 100]);
            write(&join(&[old, "Cache", "y"]), "stale");
            link(&join(&["Config", "Dolphin.ini"]), &join(&[old, "ini-link"]), false);
            link("Wii", &join(&[old, "wii-link"]), true);
            write(&join(&[user, "Config", "Dolphin.ini"]), "old");
            write(&join(&[user, "keep.txt"]), "mine");
            link("keep.txt", &join(&[user, "ini-link"]), false);
        }),
        ("into a new folder", "imp/b", "imp/old-a", &|_: &str, _: &str| {}),
        ("no User folder", "imp/c", "imp/nothing", &|_: &str, _: &str| {}),
        ("the same folder", "imp/d", "imp/d", &|user: &str, _: &str| write(&join(&[user, "x"]), "x")),
        ("into itself", "imp/e/User/inside", "imp/e", &|_: &str, old: &str| write(&join(&[old, "x"]), "x")),
        ("a folder over a file", "imp/f", "imp/old-f", &|user: &str, old: &str| {
            write(&join(&[old, "Config", "Dolphin.ini"]), "new");
            write(&join(&[user, "Config"]), "a file");
        }),
        ("a file over a folder", "imp/g", "imp/old-g", &|user: &str, old: &str| {
            write(&join(&[old, "Wii"]), "a file");
            write(&join(&[user, "Wii", "x"]), "x");
        }),
        ("a link over a file", "imp/h", "imp/old-h", &|user: &str, old: &str| {
            write(&join(&[old, "target.txt"]), "t");
            link("target.txt", &join(&[old, "l"]), false);
            write(&join(&[user, "l"]), "a file");
        }),
        ("a link over a link inside its target", "imp/i", "imp/old-i", &|user: &str, old: &str| {
            write(&join(&[old, "Wii", "x"]), "x");
            link(&join(&[user, "Wii", "deeper"]), &join(&[old, "Wii-link"]), true);
            write(&join(&[user, "Wii", "deeper", "y"]), "y");
            link(&join(&[user, "Wii"]), &join(&[user, "Wii-link"]), true);
        }),
        ("a folder link over a link to a folder inside it", "imp/j", "imp/old-j", &|user: &str, _old: &str| {
            write(&join(&[user, "Wii", "deeper", "y"]), "y");
            link(&join(&[user, "Wii"]), &join(&[_old, "Wii-link"]), true);
            link(&join(&[user, "Wii", "deeper"]), &join(&[user, "Wii-link"]), true);
        }),
    ];
    for (name, data, from, prepare) in cases {
        let inst = LocalDolphinInstallation::new(DolphinLaunchType::Netplay, &c.p("imp/Dolphin.exe"), &c.p(data), None, false);
        prepare(inst.user_folder(), &join(&[&c.p(from), "User"]));
        let result = inst.import_config(&c.p(from)).await.map(|_| Value::Null);
        let mut fields = Map::new();
        fields.insert("tree".into(), c.tree(&c.p(data)));
        c.push(&format!("importConfig: {name}"), fields, result);
    }

    let expected = golden("install_trees.json");
    let expected = expected["steps"].as_array().unwrap();
    assert_eq!(c.steps.len(), expected.len());
    for (got, want) in c.steps.iter().zip(expected) {
        ppo_common::assert_json_eq!(whole_numbers(got.clone()), whole_numbers(want.clone()), "step {}", want["name"]);
    }
}
