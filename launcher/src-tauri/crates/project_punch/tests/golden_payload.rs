//! tests/golden/payload.json (made by golden/payload.golden.ts from setup.ts): the 5 endpoints given
//! payloads of every wrong shape, with GitHub answering 404 and no P+ card to copy: the same
//! answers as the bridge sends them or the rejection's text, events, calls of the Dolphin manager,
//! URLs fetched and log lines.
//!
//! Two things the golden file has that the port cannot give, each compared as named here:
//! - a null payload arrives as the bridge sends it, which is the same as no payload (ppo_ipc's
//!   `plain`): that step is compared with the step of no payload;
//! - a Date's text names its zone by the IANA name (V8: ICU's long name).
//!
//! (A test binary of its own: it captures the log and sets TZ.)

use ppo_common::download::{Body, FetchResponse, Transport};
use ppo_common::fetch_error::JsError;
use ppo_ipc::{Events, IpcError, RecordedEvents, Registry};
use ppo_project_punch::setup::{setup, PunchDolphin, PunchSetup};
use ppo_project_punch::PpResult;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Shared {
    netplay: String,
    source: String,
    calls: Vec<Value>,
    fetched: Vec<String>,
}

type State = Arc<Mutex<Shared>>;

struct Bytes(Option<Vec<u8>>);

impl Body for Bytes {
    fn chunk(&mut self) -> ppo_common::download::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        let p = self.0.take();
        Box::pin(async move { Ok(p) })
    }
}

/// Every URL answers 404 with `{}`.
struct NotFound(State);

impl Transport for NotFound {
    fn fetch<'a>(&'a self, url: &'a str, _headers: &'a [(&'static str, String)]) -> ppo_common::download::BoxFuture<'a, Result<FetchResponse, JsError>> {
        self.0.lock().unwrap().fetched.push(url.to_owned());
        Box::pin(async { Ok(FetchResponse { status: 404, status_text: String::new(), headers: vec![], body: Some(Box::new(Bytes(Some(b"{}".to_vec())))) }) })
    }
}

struct Dolphin(State);

impl PunchDolphin for Dolphin {
    fn netplay_folder(&self) -> String {
        self.0.lock().unwrap().netplay.clone()
    }
    fn plain_sd_card_image(&self) -> String {
        self.0.lock().unwrap().source.clone()
    }
    fn pplus_release_version(&self) -> String {
        "3.1.5".to_owned()
    }
    fn remove_card_with_emissary_links(&self, card: String, remove: Box<dyn FnOnce() -> futures::future::BoxFuture<'static, PpResult<()>> + Send>) -> futures::future::BoxFuture<'static, Result<(), IpcError>> {
        self.0.lock().unwrap().calls.push(json!(["removeCardWithEmissaryLinks", card]));
        Box::pin(async move { remove().await.map_err(|e| IpcError::named(e.name.clone(), e.message.clone())) })
    }
    fn launch_project_punch(&self, card: String, _on_closed: Box<dyn FnOnce() + Send>) -> futures::future::BoxFuture<'static, Result<Value, IpcError>> {
        self.0.lock().unwrap().calls.push(json!(["launchProjectPunch", card]));
        Box::pin(async { Ok(json!({})) })
    }
}

/// A Date's text without its zone's name: "GMT+0100 (...)" is "GMT+0100 (zone)".
fn without_zone_names(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("GMT") {
        out.push_str(&rest[..at + 3]);
        rest = &rest[at + 3..];
        let b = rest.as_bytes();
        let offset = b.len() > 7 && (b[0] == b'+' || b[0] == b'-') && b[1..5].iter().all(u8::is_ascii_digit) && &rest[5..7] == " (";
        if let (true, Some(close)) = (offset, rest.find(')')) {
            out.push_str(&rest[..5]);
            out.push_str(" (zone)");
            rest = &rest[close + 1..];
        }
    }
    out.push_str(rest);
    out
}

fn norm(v: Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.into_iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, norm(v))).collect()),
        other => other,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_endpoints_take_any_payload_as_the_original_did() {
    let g: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/payload.json")).unwrap()).unwrap();
    // (The golden file's dates are in its zone.)
    std::env::set_var("TZ", g["zone"].as_str().unwrap());
    let captured = ppo_core::log::capture();
    let tmp = std::env::temp_dir().join(format!("project-punch-payload-golden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    struct Gone(std::path::PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _gone = Gone(tmp.clone());
    let dir = tmp.to_string_lossy().into_owned();
    let shared: State = Arc::default();
    {
        let mut s = shared.lock().unwrap();
        s.netplay = tmp.join("netplay").to_string_lossy().into_owned();
        s.source = tmp.join("no card.raw").to_string_lossy().into_owned();
    }
    let recorded = RecordedEvents::new();
    let mut registry = Registry::new();
    let _handle = setup(
        &mut registry,
        Events::new(recorded.clone()),
        PunchSetup {
            dolphin: Arc::new(Dolphin(shared.clone())),
            env: Arc::new(|_| None),
            is_packaged: true,
            fetch: Some(Arc::new(NotFound(shared.clone()))),
            other_pplus_build: None,
        },
    );
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    {
        let mut s = shared.lock().unwrap();
        s.calls.clear();
        s.fetched.clear();
    }
    recorded.take();
    captured.take();

    let steps = g["steps"].as_array().unwrap();
    let of = |channel: &str, name: &str| -> &Value {
        steps.iter().find(|s| s["channel"] == channel && s["name"] == name).unwrap_or_else(|| panic!("no step {channel} {name}"))
    };
    let mut wrong = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let channel = step["channel"].as_str().unwrap();
        let name = step["name"].as_str().unwrap();
        let mut got = match registry.invoke(channel, step["payload"].clone()).unwrap_or_else(|| panic!("no handler of {channel}")).await {
            Ok(answer) => json!({ "result": answer }),
            Err(err) => json!({ "error": err.js_string() }),
        };
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let mut s = shared.lock().unwrap();
        got["events"] = Value::Array(recorded.take().into_iter().map(|(channel, payload)| json!([channel, payload])).collect());
        got["calls"] = Value::Array(std::mem::take(&mut s.calls));
        let mut fetched = std::mem::take(&mut s.fetched);
        fetched.sort();
        got["fetched"] = json!(fetched);
        drop(s);
        got["log"] =
            json!(captured.take().iter().map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text)).filter(|l| !l.starts_with("error (ipc)")).collect::<Vec<_>>());
        let escaped = serde_json::to_string(&dir).unwrap();
        let got: Value = serde_json::from_str(&got.to_string().replace(&escaped[1..escaped.len() - 1], "<dir>")).unwrap();

        // What the step's payload arrives as.
        let theirs = if name == "payload null" { of(channel, "payload no payload") } else { step };
        let mut want = json!({});
        for key in ["result", "error", "events", "calls", "fetched", "log"] {
            if let Some(v) = theirs.get(key) {
                want[key] = v.clone();
            }
        }
        let (got, want) = (without_zone_names(&norm(got).to_string()), without_zone_names(&norm(want).to_string()));
        if got != want {
            wrong.push(format!("step {i} {channel} {name}:\n   got: {got}\n  want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), steps.len(), wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}
