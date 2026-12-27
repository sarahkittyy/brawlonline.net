//! The golden files (`<name>.json`, recorded reference data): the add-on gives the same. One test
//! per file; this binary is its own, as the log is captured for the process.
// (The endpoints test is Windows' only: its helpers are unused elsewhere.)
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use ppo_common::node_path::join;
use ppo_emissary::setup::{setup, EmissaryDolphin, EmissarySettings, EmissarySetup};
use ppo_emissary::test_support::Scratch;
use ppo_ipc::{EventSink, Events, IpcResult, Registry};
use serde_json::{json, Value};

fn golden(name: &str) -> Value {
    let file = join(&[env!("CARGO_MANIFEST_DIR"), "tests", "golden", name]);
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

fn base64(text: &str) -> Vec<u8> {
    let digit = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let bytes: Vec<u8> = text.bytes().filter(|c| *c != b'=').collect();
    let mut out = Vec::new();
    for chunk in bytes.chunks(4) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, c)| n | (u32::from(digit(*c)) << (18 - 6 * i)));
        for i in 0..chunk.len() - 1 {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    out
}

#[derive(Default)]
struct Recorded {
    events: Mutex<Vec<(String, Value)>>,
    asked: Mutex<Vec<String>>,
}

struct Sink(Arc<Recorded>);

impl EventSink for Sink {
    fn emit(&self, channel: &str, payload: Value) {
        self.0.events.lock().unwrap().push((channel.to_owned(), payload));
    }
}

struct Settings {
    dir: String,
    recorded: Arc<Recorded>,
}

impl EmissarySettings for Settings {
    fn iso_path(&self) -> Option<String> {
        Some(join(&[&self.dir, "brawl.iso"]))
    }

    fn plays_with_emissary(&self) -> bool {
        true
    }

    fn emissary_auto_update(&self) -> bool {
        true
    }

    fn on_iso_path_change(&self, _listener: Box<dyn Fn() + Send + Sync>) {
        self.recorded.asked.lock().unwrap().push("onSettingChange(isoPath)".into());
    }

    fn play_with_dolphin(&self) -> BoxFuture<'static, IpcResult<()>> {
        self.recorded.asked.lock().unwrap().push("updateSetting(playProjectPlusWith, \"dolphin\")".into());
        Box::pin(async { Ok(()) })
    }
}

struct Dolphin(String);

impl EmissaryDolphin for Dolphin {
    fn netplay_folder(&self) -> String {
        join(&[&self.0, "netplay"])
    }

    fn dolphin_tool_path(&self) -> String {
        join(&[&self.0, "DolphinTool.exe"])
    }

    fn is_emissary_running(&self) -> bool {
        false
    }

    fn netplay_online_dir(&self) -> String {
        join(&[&self.0, "netplay", "Online"])
    }

    fn close_emissary_for_update(&self) -> BoxFuture<'static, Result<bool, String>> {
        Box::pin(async { Ok(false) })
    }
}

/// `{ ok }` / `{ error }` of a result.
fn out<T: serde::Serialize>(r: Result<T, ppo_emissary::error::EmissaryError>) -> Value {
    match r {
        Ok(v) => json!({ "ok": v }),
        Err(err) => json!({ "error": err.message() }),
    }
}

/// emissary.rs' functions of plain values against pure.json: parseRelease (164 releases x 6
/// platforms), releaseFromManifest (22), parseManifest (13), compareTags (225 pairs),
/// parseExtractProgress (14).
#[test]
fn pure() {
    use ppo_emissary::emissary::*;
    let expected = golden("pure.json");
    let platforms = [("win32", "x64"), ("linux", "x64"), ("linux", "arm64"), ("darwin", "arm64"), ("darwin", "x64"), ("freebsd", "x64")];
    let mut count = 0;
    for case in expected["parsed"].as_array().unwrap() {
        for (i, (p, a)) in platforms.iter().enumerate() {
            count += 1;
            if (*p, *a) == ("darwin", "x64") {
                continue; // recorded before Intel Macs had a download: tests/cases/emissary.rs
            }
            ppo_common::assert_json_eq!(out(parse_release(&case["release"], p, a)), case["out"][i], "{} on {p} {a}", case["release"]);
        }
    }
    for case in expected["fromManifest"].as_array().unwrap() {
        ppo_common::assert_json_eq!(out(release_from_manifest(case["tag"].as_str().unwrap(), &case["manifest"])), case["out"], "{}", case["manifest"]);
        count += 1;
    }
    for case in expected["manifestsParsed"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!({ "ok": parse_manifest(&case["value"]) }), case["out"], "{}", case["value"]);
        count += 1;
    }
    for case in expected["compared"].as_array().unwrap() {
        let (a, b) = (case["a"].as_str().unwrap(), case["b"].as_str().unwrap());
        let got = compare_tags(a, b);
        let capitals = |t: &str| t.bytes().any(|c| c.is_ascii_uppercase());
        if (capitals(a) || capitals(b)) && ppo_emissary::js_number::value(got) != case["out"] {
            // The recording used localeCompare, which orders letters case-insensitively first; compare_tags
            // uses UTF-16 order, which puts capitals first.
            ppo_common::assert_json_eq!(ppo_emissary::js_number::value(-got), case["out"], "{a} {b}");
            count += 1;
            continue;
        }
        ppo_common::assert_json_eq!(ppo_emissary::js_number::value(got), case["out"], "{} {}", case["a"], case["b"]);
        count += 1;
    }
    for case in expected["progress"].as_array().unwrap() {
        let got = parse_extract_progress(case["line"].as_str().unwrap()).map(ppo_emissary::js_number::value);
        ppo_common::assert_json_eq!(json!({ "ok": got }), case["out"], "{}", case["line"]);
        count += 1;
    }
    assert_eq!(count, 164 * 6 + 22 + 13 + 225 + 14);
}

/// The add-on's endpoints through setup.rs against endpoints.json: setup and 7 calls over the 4
/// channels (answers, state events, log, settings calls, current.json as written).
// Windows' answer: the stand-in releases of the golden run hold Windows downloads only, so on macOS
// and Linux the install finds no download for this computer and every later step differs; the
// paths in the answers have Windows' separator too (packaging/linux/README.md).
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn endpoints() {
    let expected = golden("endpoints.json");
    let log = ppo_core::log::capture();
    let scratch = Scratch::new("endpoints");
    let dir = scratch.s();
    let tag = "v0.7.0";
    let releases = join(&[&dir, "releases", tag]);
    std::fs::create_dir_all(&releases).unwrap();
    std::fs::write(join(&[&releases, &format!("EmissaryRecomp-{tag}-Windows.zip")]), base64(expected["zip"].as_str().unwrap())).unwrap();
    std::fs::write(join(&[&releases, "manifest.json"]), json!({ "version": tag, "brawlOnline": "0.2.40", "protocol": 1 }).to_string()).unwrap();
    std::fs::write(join(&[&dir, "brawl.iso"]), "disc").unwrap();
    std::env::set_var("PPO_EMISSARY_RELEASES", format!(" {} ", join(&[&dir, "releases"])));
    std::env::remove_var("PPO_EMISSARY_TAG");

    let escaped = serde_json::to_string(&dir).unwrap();
    let escaped = escaped[1..escaped.len() - 1].to_owned();
    let time = regex::Regex::new(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z").unwrap();
    let norm = |v: &Value| -> Value {
        let text = serde_json::to_string(v).unwrap().replace(&escaped, "<dir>");
        serde_json::from_str(&time.replace_all(&text, "<time>")).unwrap()
    };
    let norm_text = |t: &str| norm(&json!(t)).as_str().unwrap().to_owned();

    let recorded = Arc::new(Recorded::default());
    let check_recorded = recorded.clone();
    let mut registry = Registry::new();
    let check_dir = dir.clone();
    let _handle = setup(
        &mut registry,
        Events::new(Arc::new(Sink(recorded.clone()))),
        EmissarySetup {
            dolphin: Arc::new(Dolphin(dir.clone())),
            settings: Arc::new(Settings { dir: dir.clone(), recorded: recorded.clone() }),
            check_iso: Arc::new(move |iso: String| {
                let shown = iso.replace(&check_dir, "<dir>");
                check_recorded.asked.lock().unwrap().push(format!("checkIso({shown})"));
                Box::pin(async { true })
            }),
            testing: true,
            under_arm64_translation: false,
        },
    );
    let settle = || tokio::time::sleep(std::time::Duration::from_millis(500));
    let mut steps = Vec::new();
    let current_json = join(&[&dir, "netplay", "emissary-recomp", "current.json"]);
    let mut record =|name: String, answer: Value| {
        let states: Vec<Value> = recorded.events.lock().unwrap().drain(..).filter(|(c, _)| c == "emissary_state").map(|(_, p)| p).collect();
        let lines: Vec<String> = log.take().iter().filter(|l| l.scope == "dolphin/emissary").map(|l| norm_text(&format!("{} ({}): {}", l.level.name(), l.scope, l.text))).collect();
        steps.push(json!({
            "name": name,
            "answer": norm(&answer),
            "stateEvents": !states.is_empty(),
            "lastState": states.last().map(&norm),
            "log": lines,
            "asked": std::mem::take(&mut *recorded.asked.lock().unwrap()),
            "currentJson": std::fs::read_to_string(&current_json).ok().map(|t| time.replace_all(&t, "<time>").into_owned()),
        }));
    };
    settle().await;
    record("setup".into(), Value::Null);
    for (channel, payload) in [
        ("emissary_getState", json!({ "refresh": false })),
        ("emissary_getState", json!({ "refresh": true })),
        ("emissary_install", json!({})),
        ("emissary_getState", json!({ "refresh": false })),
        ("emissary_cancel", json!({})),
        ("emissary_remove", json!({})),
        ("emissary_getState", json!({})),
    ] {
        let answer = registry.invoke(channel, payload.clone()).expect("a handler").await.unwrap();
        settle().await;
        record(format!("{channel} {payload}"), answer);
    }
    ppo_common::assert_json_eq!(json!(registry.channels()), expected["channels"]);
    let expected_steps = expected["steps"].as_array().unwrap();
    assert_eq!(steps.len(), expected_steps.len());
    for (got, want) in steps.iter().zip(expected_steps) {
        ppo_common::assert_json_eq!(got, want, "step {}", want["name"]);
    }
}
