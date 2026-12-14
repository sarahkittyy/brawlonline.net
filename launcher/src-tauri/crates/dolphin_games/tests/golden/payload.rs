//! tests/golden/payload.json (made by payload.golden.ts from setup.ts): the 8 endpoints given payloads of every
//! wrong shape, with the catalog down and no game on disk: the same answers as the bridge sends
//! them or the rejection's text, events, calls of the managers, URLs fetched, folders opened and
//! log lines.
//!
//! Two things the golden file has that the port cannot give, each compared as named here:
//! - a null payload arrives as the bridge sends it, which is the same as no payload (ppo_ipc's
//!   `plain`): that step is compared with the step of no payload;
//! - a Date's text names its zone by the IANA name (V8: ICU's long name).
//!
//! The `games_install` steps in `NOT_PORTED` are not compared: their state event differs with a
//! text id too (PORT_NOTES.md).

use crate::common::{response, TempDir};
use futures::future::BoxFuture;
use ppo_dolphin_games::games::GamesOptions;
use ppo_dolphin_games::setup::{setup, CatalogNewestHook, GameReleasesHook, GamesDolphin, GamesMods, GamesSetup};
use ppo_dolphin_games::types::InstalledGame;
use ppo_dolphin_games::GamesResult;
use ppo_dolphin_install::fetch::{Fetch, Request, Response};
use ppo_dolphin_install::{BoxFuture as InstallFuture, InstallResult};
use ppo_ipc::{Events, RecordedEvents, Registry};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// `games_install` with an id that is not undefined or null: the original's state event, sent while
/// the download waits its turn, has the id in `queued` (its emit reads the state before the queue is
/// spliced, and keeps the id as the page sent it); the port's is sent after.
const NOT_PORTED: [&str; 17] = [
    "extra field",
    "extra BigInt",
    "id 5",
    "id -1.5",
    "id NaN",
    "id \"x\"",
    "id \"\"",
    "id \"5\"",
    "id \"Alpha\"",
    "id true",
    "id false",
    "id []",
    "id [\"x\"]",
    "id {}",
    "id {a: 1}",
    "id 1n",
    "id Date",
];

#[derive(Default)]
struct Shared {
    netplay: String,
    calls: Vec<Value>,
    fetched: Vec<String>,
    opened: Vec<String>,
}

type State = Arc<Mutex<Shared>>;

/// Every URL answers 500.
struct Down(State);

impl Fetch for Down {
    fn fetch<'a>(&'a self, request: Request<'a>) -> InstallFuture<'a, InstallResult<Response>> {
        self.0.lock().unwrap().fetched.push(request.url.to_owned());
        Box::pin(async { Ok(response(500, vec![], b"no".to_vec())) })
    }
}

struct Dolphin(State);

impl GamesDolphin for Dolphin {
    fn netplay_folder(&self) -> String {
        self.0.lock().unwrap().netplay.clone()
    }
    fn running_catalog_id(&self) -> Option<String> {
        self.0.lock().unwrap().calls.push(json!(["dolphin.runningCatalogId"]));
        None
    }
    fn set_game_releases(&self, _hook: GameReleasesHook) {}
    fn start_card_migration(&self) -> BoxFuture<'static, Result<(), String>> {
        self.0.lock().unwrap().calls.push(json!(["startCardMigration"]));
        Box::pin(async { Ok(()) })
    }
}

struct Mods(State);

impl GamesMods for Mods {
    fn set_catalog_games(&self, list: Vec<InstalledGame>, removed: Option<String>) -> BoxFuture<'static, GamesResult<()>> {
        let mut call = vec![json!("setCatalogGames"), serde_json::to_value(&list).unwrap()];
        call.extend(removed.map(Value::String));
        self.0.lock().unwrap().calls.push(Value::Array(call));
        Box::pin(async { Ok(()) })
    }
    fn player_cards_of(&self, _card_root: Option<String>, _launcher_sha256: Option<String>) -> BoxFuture<'static, GamesResult<Vec<String>>> {
        self.0.lock().unwrap().calls.push(json!(["playerCardsOf"]));
        Box::pin(async { Ok(Vec::new()) })
    }
    fn running_catalog_id(&self) -> Option<String> {
        self.0.lock().unwrap().calls.push(json!(["mods.runningCatalogId"]));
        None
    }
    fn set_catalog_newest(&self, _hook: CatalogNewestHook) {}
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

#[tokio::test(flavor = "multi_thread")]
async fn the_endpoints_take_any_payload_as_the_original_did() {
    let g: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/payload.json")).unwrap()).unwrap();
    // (The golden file's dates are in its zone.)
    std::env::set_var("TZ", g["zone"].as_str().unwrap());
    let captured = ppo_core::log::capture();
    let tmp = TempDir::new("games-payload-golden-");
    let dir = tmp.root();
    let shared: State = Arc::default();
    shared.lock().unwrap().netplay = tmp.path("netplay");
    let recorded = RecordedEvents::new();
    let mut registry = Registry::new();
    let mut base = GamesOptions::new(String::new, "");
    base.fetch = Some(Arc::new(Down(shared.clone())));
    base.free_bytes = Some(Arc::new(|_| Box::pin(async { Some(100.0 * 1024f64.powi(3)) })));
    let sh = shared.clone();
    let _handle = setup(
        &mut registry,
        Events::new(recorded.clone()),
        GamesSetup {
            dolphin: Arc::new(Dolphin(shared.clone())),
            mods: Arc::new(Mods(shared.clone())),
            site: g["site"].as_str().unwrap().to_owned(),
            open_path: Arc::new(move |p| {
                sh.lock().unwrap().opened.push(p);
                Box::pin(async { String::new() })
            }),
            env: Arc::new(|_| None),
            is_packaged: true,
            base: Some(base),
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
        // (A refresh tells the mods manager the list once the games are read: its call is waited for.)
        let refreshed = step["calls"].as_array().unwrap().iter().any(|c| c[0] == "setCatalogGames") && channel == "games_getState";
        for _ in 0..300 {
            if !refreshed || shared.lock().unwrap().calls.iter().any(|c| c[0] == "setCatalogGames") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let mut s = shared.lock().unwrap();
        got["events"] = Value::Array(recorded.take().into_iter().map(|(channel, payload)| json!([channel, payload])).collect());
        got["calls"] = Value::Array(std::mem::take(&mut s.calls));
        let mut fetched = std::mem::take(&mut s.fetched);
        fetched.sort();
        got["fetched"] = json!(fetched);
        got["opened"] = json!(std::mem::take(&mut s.opened));
        drop(s);
        got["log"] =
            json!(captured.take().iter().map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text)).filter(|l| !l.starts_with("error (ipc)")).collect::<Vec<_>>());
        let escaped = serde_json::to_string(&dir).unwrap();
        let got = got.to_string().replace(&escaped[1..escaped.len() - 1], "<dir>");

        // What the step's payload arrives as.
        let theirs = if name == "payload null" { of(channel, "payload no payload") } else { step };
        let mut want = json!({});
        for key in ["result", "error", "events", "calls", "fetched", "opened", "log"] {
            if let Some(v) = theirs.get(key) {
                want[key] = v.clone();
            }
        }
        if channel == "games_install" && NOT_PORTED.contains(&name) {
            continue;
        }
        let (got, want) = (without_zone_names(&got), without_zone_names(&want.to_string()));
        if got != want {
            wrong.push(format!("step {i} {channel} {name}:\n   got: {got}\n  want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), steps.len(), wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}
