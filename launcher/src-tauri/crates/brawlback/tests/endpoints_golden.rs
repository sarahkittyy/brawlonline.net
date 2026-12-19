//! tests/golden/endpoints.json, recorded reference data: Brawlback's endpoints as the page calls them:
//! setup.rs with the Dolphin manager, the settings manager, the social client and the app's parts
//! stood in for, against the stand-in Brawlback server as a test set-up has it. Each step's answer,
//! the states sent to the page, the calls made of the stand-ins, the log, what the server saw and the
//! files are as recorded. The steps are read from the file.

use ppo_common::testing::loopback::again_when_held_up;
use ppo_accounts::session_store::Cipher;
use ppo_brawlback::setup::{setup, BrawlbackDolphin, BrawlbackSettings, BrawlbackSetup, BrawlbackSocial};
use ppo_brawlback::testing::FakeBrawlback;
use ppo_brawlback::transition_window::{HandOverWindow, HandOverWindows, WindowPlace, WorkArea};
use ppo_brawlback::BoxFuture;
use ppo_common::node_path::join;
use ppo_ipc::{Events, RecordedEvents, Registry};
use ppo_settings::SettingsSchema;
use ppo_social::types::QueueState;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WAIT: u64 = 60_000;
const SETTLE_MS: u64 = 300;
const STALE_TOKEN: &str = "stale-token";

fn reverse(text: &str) -> String {
    text.chars().rev().collect()
}

/// safeStorage's stand-in: the text's characters backwards.
struct Backwards;

impl Cipher for Backwards {
    fn is_encryption_available(&self) -> bool {
        true
    }
    fn encrypt_string(&self, plain: &str) -> Result<Vec<u8>, String> {
        Ok(reverse(plain).into_bytes())
    }
    fn decrypt_string(&self, encrypted: &[u8]) -> Result<String, String> {
        Ok(reverse(&String::from_utf8_lossy(encrypted)))
    }
}

struct NoWindows;

impl HandOverWindows for NoWindows {
    fn work_area_near(&self, _: Option<(f64, f64)>) -> Result<WorkArea, String> {
        Err("the test asked for the screen".into())
    }
    fn open(&self, _: WindowPlace) -> Result<Arc<dyn HandOverWindow>, String> {
        Err("the test opened a window".into())
    }
}

type Calls = Arc<Mutex<Vec<Value>>>;

struct Dolphin {
    calls: Calls,
    netplay: Mutex<String>,
    running: Mutex<bool>,
    in_match: Mutex<Option<Arc<dyn Fn() -> bool + Send + Sync>>>,
    closed: Mutex<Vec<Arc<dyn Fn() + Send + Sync>>>,
}

impl BrawlbackDolphin for Dolphin {
    fn netplay_folder(&self) -> String {
        self.netplay.lock().unwrap().clone()
    }
    fn netplay_user_folder(&self) -> String {
        join(&[&self.netplay_folder(), "User"])
    }
    fn plain_sd_card_image(&self) -> Option<String> {
        None
    }
    fn close_netplay_for_brawlback(&self, patient_ms: Option<u64>) -> BoxFuture<'static, Result<(), String>> {
        self.calls.lock().unwrap().push(json!(["closeNetplayForBrawlback", patient_ms]));
        Box::pin(async { Ok(()) })
    }
    fn is_netplay_running(&self) -> bool {
        *self.running.lock().unwrap()
    }
    fn running_other_game(&self) -> bool {
        false
    }
    fn set_brawlback_match(&self, in_match: Arc<dyn Fn() -> bool + Send + Sync>) {
        self.calls.lock().unwrap().push(json!(["setBrawlbackMatch"]));
        *self.in_match.lock().unwrap() = Some(in_match);
    }
    fn on_netplay_closed(&self, listener: Arc<dyn Fn() + Send + Sync>) {
        self.closed.lock().unwrap().push(listener);
    }
}

struct Settings {
    calls: Calls,
    settings: Mutex<SettingsSchema>,
    listeners: Mutex<Vec<(String, Arc<dyn Fn() + Send + Sync>)>>,
}

impl Settings {
    fn change(&self, key: &str, value: &Value) {
        {
            let mut s = self.settings.lock().unwrap();
            match key {
                "isoPath" => s.iso_path = value.as_str().map(str::to_owned),
                "brawlbackCrossplay" => s.brawlback_crossplay = value.as_bool().unwrap(),
                other => panic!("no setting {other} here"),
            }
        }
        let listeners: Vec<_> = self.listeners.lock().unwrap().iter().filter(|(k, _)| k == key).map(|(_, l)| l.clone()).collect();
        for listener in listeners {
            listener();
        }
    }
}

impl BrawlbackSettings for Settings {
    fn settings(&self) -> SettingsSchema {
        self.settings.lock().unwrap().clone()
    }
    fn turn_crossplay_on(&self) -> BoxFuture<'static, Result<(), String>> {
        self.calls.lock().unwrap().push(json!(["updateSettings", [{ "key": "brawlbackCrossplay", "value": true }]]));
        self.change("brawlbackCrossplay", &json!(true));
        Box::pin(async { Ok(()) })
    }
    fn on_setting_change(&self, key: &str, listener: Arc<dyn Fn() + Send + Sync>) {
        self.calls.lock().unwrap().push(json!(["onSettingChange", key]));
        self.listeners.lock().unwrap().push((key.to_owned(), listener));
    }
}

#[derive(Default)]
struct Social {
    queue: Mutex<Option<QueueState>>,
    listeners: Mutex<Vec<Arc<dyn Fn(Option<QueueState>) + Send + Sync>>>,
}

impl BrawlbackSocial for Social {
    fn queue(&self) -> Option<QueueState> {
        self.queue.lock().unwrap().clone()
    }
    fn on_state(&self, listener: Arc<dyn Fn(Option<QueueState>) + Send + Sync>) {
        self.listeners.lock().unwrap().push(listener);
    }
}

/// The state as recorded: the job without its byte counts, no room list.
fn shown(state: &Value) -> Value {
    let mut copy = state.clone();
    let o = copy.as_object_mut().unwrap();
    let job = o["job"].clone();
    o["job"] = if job.is_null() { Value::Null } else { json!({ "kind": job["kind"], "phase": job["phase"] }) };
    o.shift_remove("rooms");
    copy
}

fn files_of(root: &str) -> Value {
    fn walk(folder: &Path, prefix: &str, out: &mut Vec<(String, Value)>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            let meta = std::fs::metadata(entry.path()).unwrap();
            if meta.is_dir() {
                walk(&entry.path(), &relative, out);
            } else {
                out.push((relative, if name == "state.json" { Value::Null } else { json!(meta.len()) }));
            }
        }
    }
    let mut out = Vec::new();
    if Path::new(root).exists() {
        walk(Path::new(root), "", &mut out);
    }
    out.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    Value::Array(out.into_iter().map(|(p, s)| json!([p, s])).collect())
}

fn user_data_files(user_data: &str) -> Value {
    let read = |name: &str| std::fs::read_to_string(join(&[user_data, name])).ok();
    let sessions = match read("brawlback-session.json") {
        None => Value::Null,
        Some(text) => {
            // The golden has the value it reads as; its text must be JSON.stringify's.
            let js = |indent| ppo_common::js_json::is_stringify_text(&text, indent);
            assert!(js(0) || js(2), "brawlback-session.json is not written as JSON.stringify writes it:\n{text}");
            let parsed: Value = serde_json::from_str(&text).unwrap();
            let mut tokens = Map::new();
            for (key, stored) in parsed["sessions"].as_object().unwrap() {
                let stored = stored.as_str().unwrap();
                let token = if let Some(encoded) = stored.strip_prefix("enc:") {
                    use base64::Engine;
                    reverse(&String::from_utf8_lossy(&base64::engine::general_purpose::STANDARD.decode(encoded).unwrap()))
                } else {
                    format!("plain {}", &stored[6..])
                };
                tokens.insert(key.clone(), json!(if token == STALE_TOKEN { token } else { format!("{}<token>", &stored[..4]) }));
            }
            json!({ "version": parsed["version"], "sessions": tokens })
        }
    };
    json!({ "account": read("brawlback-account.json"), "sessions": sessions })
}

fn file_url(path: &str) -> String {
    url::Url::from_file_path(path).unwrap().to_string()
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The script's `mask` (manager_golden.rs).
fn mask(text: &str, dir: &str) -> String {
    let escaped = serde_json::to_string(dir).unwrap();
    let escaped = &escaped[1..escaped.len() - 1];
    let text = text.replace(escaped, "<dir>").replace(&file_url(dir), "<dir-url>");
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    while i < b.len() {
        let rest = &text[i..];
        if rest.starts_with("127.0.0.1:") && digits(i + 10) > 0 {
            out.push_str("127.0.0.1:<port>");
            i += 10 + digits(i + 10);
            continue;
        }
        if rest.starts_with("connection check ") && b.len() >= i + 26 && b[i + 17..i + 25].iter().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c)) && b[i + 25] == b':' {
            out.push_str("connection check <id>:");
            i += 26;
            continue;
        }
        if rest.starts_with("\"mtimeMs\":") {
            let n = b[i + 10..].iter().take_while(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'+' | b'-')).count();
            out.push_str("\"mtimeMs\":0");
            i += 10 + n;
            continue;
        }
        let shape = b"dddd-dd-ddTdd:dd:dd";
        if b.len() >= i + shape.len() && shape.iter().zip(&b[i..]).all(|(s, c)| if *s == b'd' { c.is_ascii_digit() } else { s == c }) {
            let mut j = i + shape.len();
            if b.get(j) == Some(&b'.') && b.get(j + 1).is_some_and(u8::is_ascii_digit) {
                j += 1 + digits(j + 1);
            }
            if b.get(j) == Some(&b'Z') {
                out.push_str("<date>");
                i = j + 1;
                continue;
            }
        }
        if (i == 0 || !is_word(b[i - 1])) && b.len() >= i + 24 && b[i..i + 24].iter().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c)) && b.get(i + 24).is_none_or(|c| !is_word(*c)) {
            out.push_str("<id>");
            i += 24;
            continue;
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Equal as JSON values, numbers by their text (`1.0` is not `1`: the record holds the files and the
/// messages the server got as they read).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.to_string() == y.to_string(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().zip(y).all(|((k1, v1), (k2, v2))| k1 == k2 && same(v1, v2)),
        _ => a == b,
    }
}

fn first_difference(path: &str, got: &Value, want: &Value) -> Option<String> {
    match (got, want) {
        (Value::Array(x), Value::Array(y)) => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                if let Some(d) = first_difference(&format!("{path}[{i}]"), p, q) {
                    return Some(d);
                }
            }
            (x.len() != y.len()).then(|| format!("{path}: {} items, expected {}\n got {got:#}\nwant {want:#}", x.len(), y.len()))
        }
        (Value::Object(x), Value::Object(y)) => {
            let (kx, ky): (Vec<_>, Vec<_>) = (x.keys().collect(), y.keys().collect());
            if kx != ky {
                return Some(format!("{path}: keys {kx:?}, expected {ky:?}"));
            }
            x.iter().find_map(|(k, v)| first_difference(&format!("{path}.{k}"), v, &y[k]))
        }
        _ => (!same(got, want)).then(|| format!("{path}: {got} where {want} was expected")),
    }
}

/// What the steps wait for, by name (the recording's conditions), over the states sent in the step.
fn holds(condition: &str, states: &[Value]) -> bool {
    match condition {
        "signedOut" => states.iter().any(|s| s["account"].is_null()),
        "setUpFailed" => states.iter().any(|s| !s["error"].is_null() && s["job"].is_null()),
        "discUnknown" => states.iter().any(|s| s["disc"]["status"] == "unknown"),
        "disabled" => states.iter().any(|s| s["enabled"] == false),
        "roomsListed" => states.iter().any(|s| !s["rooms"].is_null()),
        other => panic!("no condition {other}"),
    }
}

/// The page's side: what was sent, and the record's state list (a state equal to the one before dropped).
struct Page {
    events: Arc<RecordedEvents>,
    sent: Mutex<Vec<(String, Value)>>,
    last: Mutex<Value>,
}

impl Page {
    /// Moves what the events recorder has into `sent`; the states of `sent[from..]`.
    fn states_since(&self, from: usize) -> Vec<Value> {
        let mut sent = self.sent.lock().unwrap();
        sent.extend(self.events.take());
        sent[from..].iter().filter(|(c, _)| c == "brawlback_state").map(|(_, p)| p.clone()).collect()
    }
    fn len(&self) -> usize {
        self.states_since(0);
        self.sent.lock().unwrap().len()
    }
    fn recorded(&self) -> Vec<Value> {
        self.states_since(0);
        let mut out = Vec::new();
        let mut last = self.last.lock().unwrap();
        for (channel, payload) in std::mem::take(&mut *self.sent.lock().unwrap()) {
            if channel != "brawlback_state" {
                out.push(json!([channel, payload]));
                continue;
            }
            let s = shown(&payload);
            if s != *last {
                out.push(s.clone());
                *last = s;
            }
        }
        out
    }
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn the_endpoints_do_what_was_recorded() {
    again_when_held_up("the_endpoints_do_what_was_recorded", || async {
        // The answers depend on the platform and arch (paths; no Brawlback release off Windows and x64
        // Linux): the file made on this system. endpoints.linux.json was made on arm64 Linux, where
        // the state is "unsupported"; x64 Linux (CI's) has its own, endpoints.linux-x64.json.
        let name = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            "endpoints.linux-x64.json".to_owned()
        } else {
            ppo_common::testing::platform_golden("endpoints.json")
        };
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name);
        let golden: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let captured = ppo_core::log::capture();
        let fake = FakeBrawlback::start().await;
        let temp = tempfile::Builder::new().prefix("bbends-").tempdir().unwrap();
        let dir = temp.path().to_string_lossy().into_owned();
        let user_data = join(&[&dir, "userData"]);
        std::fs::create_dir_all(&user_data).unwrap();
        std::fs::write(join(&[&dir, "brawlback.zip"]), "not a zip at all").unwrap();
        std::fs::write(join(&[&dir, "pplus.zip"]), "not one either").unwrap();
        std::fs::write(join(&[&dir, "disc.iso"]), "a disc").unwrap();
        {
            use base64::Engine;
            let stored = format!("enc:{}", base64::engine::general_purpose::STANDARD.encode(reverse(STALE_TOKEN)));
            std::fs::write(join(&[&user_data, "brawlback-session.json"]), json!({ "version": 1, "sessions": { "brawlback": stored } }).to_string()).unwrap();
        }
        std::fs::write(
            join(&[&user_data, "brawlback-account.json"]),
            r#"{"id":"stale-account","username":"stale","display_name":"Stale Player","avatar_url":"https://avatars.test/a.png"}"#,
        )
        .unwrap();
        let env: HashMap<String, String> = [
            ("PPO_BRAWLBACK_SERVER", format!("  {}  ", fake.server_url)),
            ("PPO_BRAWLBACK_TEST_PLAYER", "1".into()),
            ("PPO_BRAWLBACK_TEST_NAME", "Endpoint Tester".into()),
            ("PPO_BRAWLBACK_ZIP", join(&[&dir, "brawlback.zip"])),
            ("PPO_BRAWLBACK_PPLUS_ZIP", join(&[&dir, "pplus.zip"])),
            ("PPO_BRAWLBACK_DOLPHIN_ARGS", "not json".into()),
            ("PPO_BRAWLBACK_DOLPHIN_INI", "{".into()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();

        let calls: Calls = Arc::default();
        let dolphin = Arc::new(Dolphin { calls: calls.clone(), netplay: Mutex::new(join(&[&dir, "netplay"])), running: Mutex::new(false), in_match: Mutex::new(None), closed: Mutex::default() });
        let mut schema = ppo_settings::default_settings::default_app_settings_at(dir.clone()).settings;
        schema.iso_path = None;
        schema.enable_netplay_replays = true;
        schema.brawlback_crossplay = false;
        schema.brawlback_delay = None;
        schema.brawlback_buffer = Some(2.0);
        schema.brawlback_max_ping = 150.0;
        schema.enable_music = false;
        schema.theme_color = Some("#123456".into());
        let settings = Arc::new(Settings { calls: calls.clone(), settings: Mutex::new(schema), listeners: Mutex::default() });
        let social = Arc::new(Social::default());
        let opened: Arc<Mutex<Vec<String>>> = Arc::default();

        let events = RecordedEvents::new();
        let page = Page { events: events.clone(), sent: Mutex::default(), last: Mutex::new(Value::Null) };
        let mut registry = Registry::new();
        let opened2 = opened.clone();
        let handle = setup(
            &mut registry,
            Events::new(events.clone()),
            BrawlbackSetup {
                dolphin: dolphin.clone(),
                settings: settings.clone(),
                social: social.clone(),
                windows: Arc::new(NoWindows),
                user_data: user_data.clone(),
                is_packaged: false,
                when_ready: Arc::new(|| Box::pin(async {})),
                safe_storage: Some(Arc::new(Backwards)),
                open_external: Arc::new(move |url| {
                    opened2.lock().unwrap().push(url);
                    Box::pin(async { Ok(()) })
                }),
                env: Arc::new(move |name| env.get(name).cloned()),
                platform: ppo_common::testing::PLATFORM.into(),
            },
        );

        let mut events_seen = 0;
        let mut told = |extra: Vec<(&str, Value)>, page: &Page| -> Value {
            let server = fake.events();
            let new_events: Vec<Value> = server[events_seen..].to_vec();
            events_seen = server.len();
            let mut o = Map::new();
            for (k, v) in extra {
                o.insert(k.into(), v);
            }
            o.insert("states".into(), Value::Array(page.recorded()));
            o.insert("calls".into(), Value::Array(std::mem::take(&mut *calls.lock().unwrap())));
            let log: Vec<Value> = captured
                .take()
                .iter()
                .map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text))
                .filter(|line| !line.starts_with("error (ipc)"))
                .map(Value::String)
                .collect();
            o.insert("log".into(), Value::Array(log));
            o.insert("opened".into(), json!(std::mem::take(&mut *opened.lock().unwrap())));
            o.insert("server".into(), Value::Array(new_events));
            o.insert("userData".into(), user_data_files(&user_data));
            o.insert("netplay".into(), files_of(&dolphin.netplay_folder()));
            serde_json::from_str(&mask(&Value::Object(o).to_string(), &dir)).unwrap()
        };

        let mut failures = Vec::new();
        // (The recorded channels are in the order they were registered; the registry lists them sorted.)
        let mut want_channels: Vec<String> = golden["setup"]["channels"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_owned()).collect();
        want_channels.sort();
        let got_setup = told(vec![("channels", json!(want_channels.clone())), ("returned", json!("function")), ("quitListeners", json!(1))], &page);
        if registry.channels() != want_channels {
            failures.push(format!("channels {:?}, expected {want_channels:?}", registry.channels()));
        }
        let mut want_setup = golden["setup"].clone();
        want_setup["channels"] = json!(want_channels);
        if let Some(d) = first_difference("setup", &got_setup, &want_setup) {
            failures.push(d);
        }

        for (step, want) in golden["stepsRun"].as_array().unwrap().iter().zip(golden["steps"].as_array().unwrap()) {
            let name = step["name"].as_str().unwrap();
            let from = page.len();
            let mut answer = Value::Null;
            let mut rooms: Option<Value> = None;
            let op = step["op"].as_str().unwrap();
            let run = async {
                match op {
                    "invoke" => {
                        let channel = step["channel"].as_str().unwrap();
                        match registry.invoke(channel, step["payload"].clone()).expect("a handler").await {
                            Ok(mut value) => {
                                if channel == "brawlback_getState" {
                                    value = shown(&value);
                                } else if value.get("state").is_some_and(|s| !s.is_null()) {
                                    value["state"] = shown(&value["state"]);
                                }
                                answer = value;
                            }
                            Err(err) => answer = json!({ "thrown": err.js_string() }),
                        }
                    }
                    "wait" => {}
                    "setting" => {
                        let key = step["key"].as_str().unwrap();
                        let value = if key == "isoPath" { json!(join(&[&dir, step["value"].as_str().unwrap()])) } else { step["value"].clone() };
                        settings.change(key, &value);
                    }
                    "netplay" => *dolphin.running.lock().unwrap() = step["running"].as_bool().unwrap(),
                    "social" => {
                        let q = &step["queue"];
                        assert_eq!(q["state"], "searching");
                        let queue = QueueState::Searching { mode: q["mode"].as_str().unwrap().into(), since: q["since"].as_str().unwrap().into(), partner: None };
                        *social.queue.lock().unwrap() = Some(queue.clone());
                        let listeners: Vec<_> = social.listeners.lock().unwrap().clone();
                        for listener in listeners {
                            listener(Some(queue.clone()));
                        }
                    }
                    "netplayClosed" => {
                        *dolphin.running.lock().unwrap() = false;
                        let listeners: Vec<_> = dolphin.closed.lock().unwrap().clone();
                        for listener in listeners {
                            listener();
                        }
                    }
                    "inMatch" => {
                        let hook = dolphin.in_match.lock().unwrap().clone().expect("the match hook");
                        answer = json!(hook());
                    }
                    "folder" => *dolphin.netplay.lock().unwrap() = join(&[&dir, step["folder"].as_str().unwrap()]),
                    "quit" => handle.quit(),
                    other => panic!("no op {other}"),
                }
                // A wait that runs out makes the step's answer that error (its settle and rooms
                // skipped): on a computer Brawlback has no
                // release for (macOS, arm64 Linux) the set-up never runs and its waits time out.
                if let Some(condition) = step["until"].as_str() {
                    let end = std::time::Instant::now() + Duration::from_millis(WAIT);
                    while !holds(condition, &page.states_since(from)) {
                        if std::time::Instant::now() > end {
                            answer = json!({ "thrown": format!("Error: Timed out waiting for {condition}") });
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                }
                tokio::time::sleep(Duration::from_millis(SETTLE_MS)).await;
                if step["until"] == "roomsListed" {
                    rooms = page.states_since(from).into_iter().find(|s| !s["rooms"].is_null()).map(|s| s["rooms"].clone());
                }
            };
            run.await;
            let mut extra = vec![("step", json!(name)), ("answer", answer)];
            if let Some(rooms) = rooms {
                extra.push(("rooms", rooms));
            }
            let got = told(extra, &page);
            if let Some(d) = first_difference(name, &got, want) {
                failures.push(d);
            }
        }
        let not_javascripts = fake.messages_not_as_javascript_writes();
        if !not_javascripts.is_empty() {
            failures.push(format!("messages to the server not written as JSON.stringify writes them: {not_javascripts:?}"));
        }
        fake.close().await;
        assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    })
    .await;
}
