//! The update engine's rules against electron-updater 6.8.9's own (golden/update_engine.json,
//! recorded from its code): semver, js-yaml, the staging id, the decision, the feed's URLs and
//! files, the error texts, the progress events and the install commands.

use ppo_main::app_updater::{EngineConfig, UpdateEngine, UpdaterLog};
use ppo_main::update_engine::install::{self, InstallEvents, InstallOps};
use ppo_main::update_engine::js_value::JsValue;
use ppo_main::update_engine::rules::{self, CodedError, ProgressCallbackTransform};
use ppo_main::update_engine::semver::{self, Identifier, SemVer};
use ppo_main::update_engine::{yaml, AutoUpdater, EngineApp, EngineEnv};
use serde_json::Value;
use std::sync::{Arc, Mutex};

fn golden() -> Value {
    serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/update_engine.json")).unwrap()).unwrap()
}

/// The golden's typed value (see `enc` in the script).
fn dec(v: &Value) -> JsValue {
    match v {
        Value::Null => JsValue::Null,
        Value::Bool(b) => JsValue::Bool(*b),
        Value::String(s) => JsValue::String(s.clone()),
        Value::Object(o) => {
            if o.contains_key("u") {
                JsValue::Undefined
            } else if let Some(n) = o.get("n") {
                JsValue::Number(match n.as_str().unwrap() {
                    "NaN" => f64::NAN,
                    "Infinity" => f64::INFINITY,
                    "-Infinity" => f64::NEG_INFINITY,
                    "-0" => -0.0,
                    t => t.parse().unwrap(),
                })
            } else if let Some(d) = o.get("d") {
                JsValue::Date(d.as_str().unwrap().parse().unwrap())
            } else if let Some(a) = o.get("a") {
                JsValue::Array(a.as_array().unwrap().iter().map(dec).collect())
            } else if let Some(entries) = o.get("o") {
                let mut obj = ppo_main::update_engine::js_value::JsObject::default();
                for e in entries.as_array().unwrap() {
                    obj.set(e[0].as_str().unwrap(), dec(&e[1]));
                }
                JsValue::Object(obj)
            } else {
                panic!("unknown {v}")
            }
        }
        _ => panic!("unknown {v}"),
    }
}

/// The value as the golden writes it.
fn enc(v: &JsValue) -> Value {
    use serde_json::json;
    match v {
        JsValue::Undefined => json!({ "u": 1 }),
        JsValue::Null => Value::Null,
        JsValue::Bool(b) => json!(b),
        JsValue::String(s) => json!(s),
        JsValue::Number(n) => json!({ "n": if *n == 0.0 && n.is_sign_negative() { "-0".to_string() } else { ppo_common::js::number_to_string(*n) } }),
        JsValue::Date(t) => json!({ "d": ppo_common::js::number_to_string(*t) }),
        JsValue::Array(a) => json!({ "a": a.iter().map(enc).collect::<Vec<_>>() }),
        JsValue::Object(o) => json!({ "o": o.entries().into_iter().map(|(k, v)| json!([k, enc(v)])).collect::<Vec<_>>() }),
    }
}

#[test]
fn semver_parse_and_compare() {
    let g = golden();
    let versions = g["semver"]["versions"].as_array().unwrap();
    let mut valid = Vec::new();
    for row in versions {
        let text = row[0].as_str().unwrap();
        let parsed = SemVer::from_str(text);
        match (&parsed, row[3].as_str()) {
            (Err(m), Some(thrown)) => assert_eq!(m, thrown, "{text:?}"),
            (Ok(v), None) => {
                assert_eq!(v.version, row[1].as_str().unwrap(), "{text:?}");
                let pre: Vec<Value> = v
                    .prerelease
                    .iter()
                    .map(|i| match i {
                        Identifier::Number(n) => enc(&JsValue::Number(*n)),
                        Identifier::Text(t) => Value::String(t.clone()),
                    })
                    .collect();
                ppo_common::assert_json_eq!(Value::Array(pre), row[2], "{text:?}");
                valid.push(v.clone());
            }
            (p, t) => panic!("{text:?}: {p:?} vs {t:?}"),
        }
    }
    let compare = g["semver"]["compare"].as_array().unwrap();
    let mut k = 0;
    for a in &valid {
        for b in &valid {
            let expected = compare[k].as_i64().unwrap();
            k += 1;
            assert_eq!(a.compare(b) as i64, expected, "{} vs {}", a.version, b.version);
        }
    }
    assert_eq!(k, compare.len());
    for row in g["semver"]["lt"].as_array().unwrap() {
        let answer = semver::lt(&JsValue::String(row[0].as_str().unwrap().into()), &dec(&row[1]));
        match answer {
            Ok(b) => ppo_common::assert_json_eq!(Value::Bool(b), row[2], "{row}"),
            Err(m) => assert_eq!(m, row[2]["error"].as_str().unwrap_or("?"), "{row}"),
        }
    }
}

#[test]
fn yaml_reads_as_js_yaml() {
    let g = golden();
    let mut differ = Vec::new();
    for row in g["yaml"].as_array().unwrap() {
        let text = row[0].as_str().unwrap();
        let mine = yaml::load(text);
        match (&mine, row[1].get("error")) {
            (Err(_), Some(_)) => {}
            (Ok(v), None) => {
                if !ppo_common::testing::same_json(&enc(v), &row[1]) {
                    differ.push(format!("{text:?}: {} vs {}", enc(v), row[1]));
                }
            }
            (m, _) => differ.push(format!("{text:?}: {m:?} vs {}", row[1])),
        }
    }
    assert!(differ.is_empty(), "{} differ:\n{}", differ.len(), differ.join("\n"));
}

/// mulberry32, as the script's `rng`.
fn rng(seed: u32) -> impl FnMut() -> f64 {
    let mut a = seed;
    move || {
        a = a.wrapping_add(0x6d2b79f5);
        let mut t = a;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }
}

#[test]
fn staging_id() {
    let g = golden();
    for row in g["uuid"]["check"].as_array().unwrap() {
        assert_eq!(rules::uuid_check(row[0].as_str().unwrap()), row[1].as_bool().unwrap(), "{row}");
    }
    for row in g["uuid"]["share"].as_array().unwrap() {
        let b = rules::uuid_parse(row[0].as_str().unwrap());
        assert_eq!(u32::from_be_bytes([b[12], b[13], b[14], b[15]]) as u64, row[1].as_u64().unwrap(), "{row}");
    }
    let mut r = rng(7);
    for (i, row) in g["uuid"]["v5"].as_array().unwrap().iter().enumerate() {
        let len = if i == 0 { 0 } else { 4096 - i * 3 };
        let bytes: Vec<u8> = (0..len).map(|_| (r() * 256.0).floor() as u8).collect();
        assert_eq!(row[0].as_u64().unwrap() as usize, len);
        assert_eq!(rules::uuid_v5(&bytes), row[1].as_str().unwrap());
    }
}

type Lines = Arc<Mutex<Vec<(String, String)>>>;

fn logger(lines: &Lines) -> UpdaterLog {
    let at = |level: &'static str| {
        let lines = lines.clone();
        Arc::new(move |m: &str| lines.lock().unwrap().push((level.to_string(), m.to_string()))) as Arc<dyn Fn(&str) + Send + Sync>
    };
    // The engine's own lines as electron-updater gives them to its logger (info, not app_updater's warn).
    UpdaterLog { debug: at("debug"), info: at("info"), warn: at("info-as-warn"), error: at("error") }
}

struct NoApp;
impl EngineApp for NoApp {
    fn before_quit_for_update(&self) {}
    fn quit(&self) {}
    fn show_notification(&self, _: &str, _: &str) {}
}

pub fn engine_env(version: &str, platform: &str, user_data: &str, os_release: &str, lines: &Lines) -> EngineEnv {
    EngineEnv {
        platform: platform.into(),
        arch: "x64".into(),
        version: version.into(),
        app_name: "Brawl Online".into(),
        is_packaged: true,
        user_data: user_data.into(),
        base_cache_path: user_data.into(),
        app_update_config_path: format!("{user_data}/app-update.yml"),
        resources_path: user_data.into(),
        os_release: os_release.into(),
        accept_language: "en-US".into(),
        now: Arc::new(|| 1797000000000.0),
        random_bytes: Arc::new(|n| vec![7; n]),
        log: logger(lines),
    }
}

#[test]
fn the_decision() {
    let g = golden();
    let scratch = std::env::temp_dir().join(format!("ppo-update-decide-{}", std::process::id()));
    for (i, row) in g["decide"].as_array().unwrap().iter().enumerate() {
        let dir = scratch.join(i.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".updaterId"), row["stagingId"].as_str().unwrap()).unwrap();
        let lines: Lines = Arc::default();
        let env = engine_env(row["current"].as_str().unwrap(), "win32", dir.to_str().unwrap(), row["osRelease"].as_str().unwrap(), &lines);
        // The engine's info lines go to `info` of the logger here (engine_info sends some to warn).
        let updater = AutoUpdater::new(env, Arc::new(NoApp), Arc::new(install::SystemOps), None);
        let answer = match updater.is_update_available(&dec(&row["info"])) {
            Ok(b) => Value::Bool(b),
            Err(e) => serde_json::json!({ "error": { "name": e.name, "message": e.message, "code": e.code } }),
        };
        let expected = if row["answer"].get("error").is_some() {
            let mut e = row["answer"].clone();
            if e["error"]["code"].is_null() {
                e["error"]["code"] = Value::Null;
            }
            e
        } else {
            row["answer"].clone()
        };
        ppo_common::assert_json_eq!(answer, expected, "row {i}: {row}");
        let logs: Vec<Value> = lines
            .lock()
            .unwrap()
            .iter()
            .map(|(l, m)| serde_json::json!([if l == "info-as-warn" { "warn" } else { l.as_str() }, m]))
            .collect();
        ppo_common::assert_json_eq!(Value::Array(logs), row["logs"], "row {i}");
    }
    let _ = std::fs::remove_dir_all(&scratch);
}

fn resolved(names: &[Value]) -> Vec<rules::ResolvedFile> {
    names
        .iter()
        .map(|n| {
            let n = n.as_str().unwrap();
            let mut info = ppo_main::update_engine::js_value::JsObject::default();
            info.set("url", JsValue::String(n.into()));
            rules::ResolvedFile { url: url::Url::parse("https://h/d/").unwrap().join(n).unwrap(), info: JsValue::Object(info), package_info: None }
        })
        .collect()
}

#[test]
fn urls_and_files() {
    let g = golden();
    // electron-updater has one feed for every Mac (the recorded answer); Intel Macs have their own here.
    assert_eq!(rules::channel_name("darwin", "x64"), "latest-mac-x64");
    for row in g["urls"]["channel"].as_array().unwrap() {
        if row[0] == "darwin" && row[1] == "x64" {
            continue;
        }
        assert_eq!(rules::channel_name(row[0].as_str().unwrap(), row[1].as_str().unwrap()), row[2].as_str().unwrap());
    }
    for row in g["urls"]["base"].as_array().unwrap() {
        let base = rules::new_base_url(row[0].as_str().unwrap()).unwrap();
        let now = row[2].as_f64().unwrap();
        assert_eq!(rules::new_url_from_base(row[1].as_str().unwrap(), &base, true, now).unwrap().as_str(), row[3].as_str().unwrap(), "{row}");
        assert_eq!(rules::new_url_from_base(row[1].as_str().unwrap(), &base, false, now).unwrap().as_str(), row[4].as_str().unwrap(), "{row}");
    }
    let base = rules::new_base_url("https://brawlonline.net/updates/launcher").unwrap();
    for row in g["urls"]["files"].as_array().unwrap() {
        let answer = match rules::resolve_files(&dec(&row[0]), &base, "x64") {
            Ok(files) => Value::Array(
                files
                    .iter()
                    .map(|f| serde_json::json!([f.url.as_str(), enc(&f.info), f.package_info.as_ref().map(enc).unwrap_or(Value::Null)]))
                    .collect(),
            ),
            Err(e) => serde_json::json!({ "error": { "name": e.name, "message": e.message, "code": e.code } }),
        };
        ppo_common::assert_json_eq!(answer, row[1], "{}", row[0]);
    }
    for row in g["urls"]["findFile"].as_array().unwrap() {
        let arch = row[0].as_str().unwrap();
        let files = resolved(row[1].as_array().unwrap());
        let kind = row[2].as_str().unwrap();
        let answer = if let Some(arm) = kind.strip_prefix("mac-") {
            Value::Array(
                rules::filter_files_for_arch(&files, arm == "true").iter().map(|f| Value::String(f.info.get("url").to_js_string())).collect(),
            )
        } else {
            let not: Option<&[&str]> = match kind {
                "AppImage" => Some(&["rpm", "deb", "pacman"]),
                "zip" => Some(&["pkg", "dmg"]),
                _ => None,
            };
            match rules::find_file(&files, kind, not, arch) {
                Ok(Some(f)) => Value::String(f.info.get("url").to_js_string()),
                Ok(None) => Value::Null,
                Err(e) => serde_json::json!({ "error": { "name": e.name, "message": e.message, "code": e.code } }),
            }
        };
        ppo_common::assert_json_eq!(answer, row[3], "{row}");
    }
}

#[test]
fn progress_events() {
    let g = golden();
    for row in g["progress"].as_array().unwrap() {
        let total = match dec(&row["total"]) {
            JsValue::Number(n) => n,
            _ => unreachable!(),
        };
        let steps = row["steps"].as_array().unwrap();
        let start = steps.first().map(|s| s[0].as_f64().unwrap()).unwrap();
        // The transform was made at a time before the first step; the script's clock is known
        // only through the steps, so its start is found from the first event if there is one.
        let mut events = Vec::new();
        let expected = row["events"].as_array().unwrap();
        let mut found = None;
        // Find the start the script used: try every millisecond in the second before the first step.
        for s in (start as i64 - 1000)..=(start as i64) {
            let mut t = ProgressCallbackTransform::new(total, s as f64);
            let mut out = Vec::new();
            for step in steps {
                let now = step[0].as_f64().unwrap();
                if step[1].is_string() {
                    out.push(t.flush(now));
                } else {
                    let len = step[1].as_i64().unwrap().max(0) as usize;
                    if let Some(p) = t.transform(len, now) {
                        out.push(p);
                    }
                }
            }
            let encoded: Vec<Value> = out.iter().map(progress_enc).collect();
            if encoded.len() == expected.len() && encoded.iter().zip(expected).all(|(a, b)| ppo_common::testing::same_json(a, b)) {
                found = Some(s);
                events = encoded;
                break;
            }
        }
        assert!(found.is_some(), "{row}: {events:?}");
    }
}

fn progress_enc(p: &rules::DownloadProgress) -> Value {
    let mut o = ppo_main::update_engine::js_value::JsObject::default();
    o.set("total", JsValue::Number(p.total));
    o.set("delta", JsValue::Number(p.delta));
    o.set("transferred", JsValue::Number(p.transferred));
    o.set("percent", JsValue::Number(p.percent));
    o.set("bytesPerSecond", JsValue::Number(p.bytes_per_second));
    enc(&JsValue::Object(o))
}

#[test]
fn texts_and_errors() {
    let g = golden();
    for row in g["texts"]["notification"].as_array().unwrap() {
        let (title, body) = rules::format_download_notification(row[0].as_str().unwrap(), "Brawl Online");
        assert_eq!(title, row[1]["title"].as_str().unwrap());
        assert_eq!(body, row[1]["body"].as_str().unwrap());
    }
    let cases: Vec<(u16, &str, Value, Option<JsValue>)> = vec![
        (404, "Not Found", serde_json::json!({ "content-type": "text/html", "content-length": "5" }), Some(JsValue::String("method: GET url: https://h/x\n\nPlease".into()))),
        (500, "Internal Server Error", serde_json::json!({ "set-cookie": ["a=1", "b=2"], "authorization": "Bearer x", "x-api-key": 7 }), Some(JsValue::String("Data:\n x".into()))),
        (503, "", serde_json::json!({}), None),
        (418, "I'm a teapot", serde_json::json!({ "content-type": "application/json" }), Some(JsValue::from_json(&serde_json::json!({ "a": 1, "token": "t" })))),
    ];
    for ((status, message, headers, description), row) in cases.into_iter().zip(g["texts"]["httpError"].as_array().unwrap()) {
        let e = rules::create_http_error(status, message, &JsValue::from_json(&headers), description.as_ref());
        assert_eq!(e.name, row[1].as_str().unwrap());
        assert_eq!(e.message, row[2].as_str().unwrap());
        assert_eq!(e.code.as_deref(), row[3].as_str());
    }
    let mut nested = ppo_main::update_engine::js_value::JsObject::default();
    nested.set("secretKey", JsValue::from_json(&serde_json::json!({ "x": 1 })));
    nested.set("list", JsValue::from_json(&serde_json::json!([{ "password": "p" }])));
    let mut first = ppo_main::update_engine::js_value::JsObject::default();
    first.set("a", JsValue::Number(1.0));
    first.set("token", JsValue::String("t".into()));
    first.set("nested", JsValue::Object(nested));
    first.set("b", JsValue::Undefined);
    first.set("c", JsValue::Number(f64::NAN));
    first.set("d", JsValue::Date(0.0));
    first.set("x-auth", JsValue::Number(1.0));
    first.set("monkey", JsValue::String("m".into()));
    first.set("key", JsValue::Number(2.0));
    let values = [JsValue::Object(first), JsValue::String("plain".into()), JsValue::from_json(&serde_json::json!([1, "two", null]))];
    for (v, row) in values.iter().zip(g["texts"]["safeStringify"].as_array().unwrap()) {
        assert_eq!(rules::safe_stringify_json(v), row.as_str().unwrap());
    }
}

/// A record of what an install asks of the system.
#[derive(Default)]
struct Record {
    calls: Mutex<Vec<Value>>,
    env: Vec<(String, String)>,
}

fn appimage_keys(env: &[(String, String)]) -> Value {
    let mut keys: Vec<(String, String)> = env.iter().filter(|(k, _)| k.starts_with("APPIMAGE")).cloned().collect();
    keys.sort();
    Value::Array(keys.into_iter().map(|(k, v)| serde_json::json!([k, v])).collect())
}

impl InstallOps for Record {
    fn spawn_detached(&self, cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError> {
        self.calls.lock().unwrap().push(serde_json::json!(["spawnLog", cmd, args, env.as_deref().map(appimage_keys)]));
        Ok(())
    }
    fn unlink_sync(&self, path: &str) -> Result<(), CodedError> {
        self.calls.lock().unwrap().push(serde_json::json!(["unlink", path]));
        Ok(())
    }
    fn rename_sync(&self, from: &str, to: &str) -> Result<(), CodedError> {
        self.calls.lock().unwrap().push(serde_json::json!(["rename", from, to]));
        Ok(())
    }
    fn exec_file_sync(&self, cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError> {
        self.calls.lock().unwrap().push(serde_json::json!(["execFileSync", cmd, args, env.as_deref().map(appimage_keys)]));
        Ok(())
    }
    fn open_path(&self, path: &str) {
        self.calls.lock().unwrap().push(serde_json::json!(["openPath", path]));
    }
    fn env(&self) -> Vec<(String, String)> {
        self.env.clone()
    }
}

#[cfg(windows)]
#[test]
fn nsis_install_commands() {
    let g = golden();
    let rows = g["installs"]["nsis"].as_array().unwrap();
    // The recording's elevate.exe is in the resources folder of the runtime it ran in.
    let elevate = rows.iter().find_map(|r| r["spawned"][0][0].as_str().filter(|c| c.ends_with("elevate.exe"))).unwrap();
    let resources = elevate.trim_end_matches("\\elevate.exe");
    for row in rows {
        let record = Record::default();
        let logs: Mutex<Vec<Value>> = Mutex::default();
        let info = |m: &str| logs.lock().unwrap().push(serde_json::json!(["info", m]));
        let warn = |m: &str| logs.lock().unwrap().push(serde_json::json!(["warn", m]));
        let error = |e: &CodedError| logs.lock().unwrap().push(serde_json::json!(["error", e.message]));
        let renamed = |_: &str| {};
        let events = InstallEvents { info: &info, warn: &warn, error: &error, appimage_filename_updated: &renamed };
        let o = row["options"].as_array().unwrap();
        let answer = install::nsis_do_install(
            &record,
            &events,
            Some("C:\\Users\\p\\AppData\\Local\\brawl-online-launcher-updater\\pending\\Brawl-Online-Setup-0.2.41.exe"),
            None,
            resources,
            o[0].as_bool().unwrap(),
            o[1].as_bool().unwrap(),
            dec(&o[2]).truthy(),
        );
        ppo_common::assert_json_eq!(Value::Bool(answer), row["answer"]);
        let spawned: Vec<Value> = record.calls.lock().unwrap().iter().map(|c| serde_json::json!([c[1], c[2]])).collect();
        ppo_common::assert_json_eq!(Value::Array(spawned), row["spawned"], "{row}");
        ppo_common::assert_json_eq!(Value::Array(logs.into_inner().unwrap()), row["logs"], "{row}");
    }
}

#[test]
fn appimage_install_commands() {
    let g = golden();
    for row in g["installs"]["appimage"].as_array().unwrap() {
        let mut env = vec![("HOME".to_string(), "/home/p".to_string())];
        if let JsValue::String(a) = dec(&row["appImage"]) {
            // An environment variable ends at a NUL (the script's process.env did the same).
            env.push(("APPIMAGE".into(), a.split('\0').next().unwrap_or_default().to_string()));
        }
        let record = Record { env, ..Record::default() };
        let logs: Mutex<Vec<Value>> = Mutex::default();
        let info = |m: &str| {
            // The script's spawnLog stand-in did not log.
            if !m.starts_with("Executing: ") {
                logs.lock().unwrap().push(serde_json::json!(["info", m]))
            }
        };
        let warn = |m: &str| logs.lock().unwrap().push(serde_json::json!(["warn", m]));
        let error = |e: &CodedError| {
            // dispatchError: the event, and AppUpdater's own listener's line (without the stack's frames).
            record.calls.lock().unwrap().push(serde_json::json!(["error", e.message]));
            logs.lock().unwrap().push(serde_json::json!(["error", format!("Error: {}", e.stack())]));
        };
        let renamed = |p: &str| record.calls.lock().unwrap().push(serde_json::json!(["appimage-filename-updated", p]));
        let events = InstallEvents { info: &info, warn: &warn, error: &error, appimage_filename_updated: &renamed };
        let answer = match install::appimage_do_install(&record, &events, row["installer"].as_str(), row["isForceRunAfter"].as_bool().unwrap()) {
            Ok(b) => Value::Bool(b),
            Err(e) => serde_json::json!({ "error": { "name": e.name, "message": e.message, "code": e.code } }),
        };
        ppo_common::assert_json_eq!(answer, row["answer"], "{row}");
        let calls: Vec<Value> = record
            .calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| if c[0] == "spawnLog" { serde_json::json!(["spawnLog", c[1], c[2], c[3]]) } else { c.clone() })
            .collect();
        ppo_common::assert_json_eq!(Value::Array(calls), row["calls"], "{row}");
        ppo_common::assert_json_eq!(Value::Array(logs.into_inner().unwrap()), without_frames(&row["logs"]), "{row}");
    }
}

/// Log lines without the JavaScript frames of a stack.
fn without_frames(logs: &Value) -> Value {
    Value::Array(
        logs.as_array()
            .unwrap()
            .iter()
            .map(|l| serde_json::json!([l[0], l[1].as_str().unwrap().split("\n    at ").next().unwrap()]))
            .collect(),
    )
}

#[test]
fn an_unpackaged_launcher_does_not_check() {
    let lines: Lines = Arc::default();
    let mut env = engine_env("0.2.40", "win32", "unused", "10.0.22631", &lines);
    env.is_packaged = false;
    let updater = AutoUpdater::new(env, Arc::new(NoApp), Arc::new(install::SystemOps), None);
    updater.configure(EngineConfig {
        auto_install_on_app_quit: true,
        auto_download: true,
        disable_web_installer: true,
        disable_differential_download: true,
        feed_url: "http://127.0.0.1:9/never".into(),
        force_dev_update_config: false,
    });
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let answer = rt.block_on(updater.check_for_updates()).unwrap();
    assert!(answer.is_none());
    assert_eq!(
        lines.lock().unwrap().clone(),
        vec![("info".to_string(), "Skip checkForUpdates because application is not packed and dev update config is not forced".to_string())]
    );
}
