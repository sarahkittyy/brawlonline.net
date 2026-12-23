//! tests/golden/service.json: the module as the launcher runs it, recorded with the app, the
//! settings manager and the Dolphin manager stood in for, over a made-up disc folder and SD card
//! images. 11 runs: 8 places of the cache (`PPO_ASSET_CACHE` set, blank, relative, padded;
//! `PPO_USER_DATA_DIR` set and blank; packaged or not; a failing `ensureUserFolder`), one over a disc
//! folder and SD card (100 steps), one with the disc as an image (12), one in development with the
//! repository's disc copy (2); and 13 cases of the manager by itself. The same files are made here,
//! `setup` is given the same stand-ins, the steps are replayed and each one's outcome compared: the answer or the rejection's text, the events in
//! order, the log's lines, what was asked of the managers, the cache folder's files. Then the
//! manager by itself with an extraction that is a description.
//!
//! Windows only: the golden file's paths and stamps are a Windows launcher's.
#![cfg(windows)]

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use futures::future::{BoxFuture, FutureExt};
use ppo_brawl_assets::node_path::dirname;
use ppo_brawl_assets::testing::fat_image::{build_fat, BuildFat, Node};
use ppo_common::types::IsoValidity;
use ppo_core::log::Captured;
use ppo_dolphin_base::types::{
    DolphinDownloadCompleteEvent, DolphinDownloadStartEvent, DolphinEvent, DolphinLaunchType,
};
use ppo_dolphin_base::{DolphinError, DolphinResult};
use ppo_game_assets::game_assets_manager::{
    extract_fn, fill_missing_fn, source_resolver, DiscSource, ExtractOptions, FillMissingOptions, GameAssetsManager, NeedsFill,
    Sources,
};
use ppo_game_assets::game_stage_icons::{find_card_fn, GameCard};
use ppo_game_assets::js;
use ppo_game_assets::setup::{setup, DolphinManagerForGameAssets, GameAssets, GameAssetsSetup};
use ppo_ipc::{Events, IpcError, RecordedEvents, Registry};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::common::{golden, join, node, Scratch};

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn base64(text: &str) -> Vec<u8> {
    ppo_ipc::js::base64_decode(text).unwrap()
}

/// The scratch folder of this run, and the script's `real`, `given`, `scrub` and `told`.
struct World {
    scratch: Scratch,
    tmp: String,
    /// The folder's path as a JSON text has it.
    escaped: String,
    fixed: String,
}

impl World {
    fn new(golden: &Value) -> Self {
        let scratch = Scratch::new("ppo-assets-service-");
        let tmp = scratch.dir();
        let escaped = serde_json::to_string(&tmp).unwrap().trim_matches('"').to_string();
        let world = Self { scratch, tmp, escaped, fixed: golden["fixed"].as_str().unwrap().to_string() };
        for file in golden["world"]["files"].as_array().unwrap() {
            let path = world.real(file["rel"].as_str().unwrap());
            write(&path, &base64(file["base64"].as_str().unwrap()));
            set_mtime(&path, file["mtimeNs"].as_str().unwrap());
        }
        for image in golden["world"]["images"].as_array().unwrap() {
            let files: Vec<(String, Vec<u8>)> = image["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| (f[0].as_str().unwrap().to_string(), base64(f[1].as_str().unwrap())))
                .collect();
            let path = world.real(image["rel"].as_str().unwrap());
            let bytes = build_fat(&BuildFat {
                fat: image["fat"].as_u64().unwrap() as u8,
                partitioned: image["partitioned"].as_bool().unwrap(),
                tree: fat_tree(&files),
            });
            write(&path, &bytes);
            set_mtime(&path, image["mtimeNs"].as_str().unwrap());
        }
        std::fs::create_dir_all(world.real("cwd")).unwrap();
        world
    }

    /// `path.join(dir, ...rel.split("/"))`.
    fn real(&self, rel: &str) -> String {
        let mut parts = vec![self.tmp.as_str()];
        parts.extend(rel.split('/').filter(|part| !part.is_empty()));
        join(&parts)
    }

    /// A text of a step with the folder in it.
    fn given(&self, text: &str) -> String {
        text.replace("<tmp>", &self.tmp)
    }

    fn scrub(&self, text: &str) -> String {
        text.replace(&self.escaped, "<tmp>").replace(&self.tmp, "<tmp>")
    }

    /// An outcome as the golden file writes it: the folder as "<tmp>", a time taken as "N".
    fn told(&self, value: &Value) -> Value {
        serde_json::from_str(&times_taken(&self.scrub(&js::json_stringify(value)))).unwrap()
    }

    /// A manifest as the golden file has it: the time of the extraction the script's, a long one as the
    /// SHA-256 of its text.
    fn manifest_ref(&self, manifest: &Value) -> Value {
        let Value::Object(fields) = manifest else {
            return manifest.clone();
        };
        let mut fields = fields.clone();
        if let Some(Value::String(at)) = fields.get_mut("extractedAt") {
            let shape: String = at.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
            if shape == "0000-00-00T00:00:00.000Z" {
                *at = self.fixed.clone();
            }
        }
        let text = self.scrub(&js::json_stringify(&Value::Object(fields)));
        if text.encode_utf16().count() < 200 {
            return serde_json::from_str(&text).unwrap();
        }
        json!({ "<manifest>": sha256(text.as_bytes()) })
    }

    /// `{ state }` with the state's manifest as a reference.
    fn state_told(&self, value: &Value) -> Value {
        let mut value = value.clone();
        if let Some(manifest) = value.get_mut("state").and_then(|state| state.get_mut("manifest")) {
            *manifest = self.manifest_ref(manifest);
        }
        value
    }

    /// Every file under a folder: [path, SHA-256, size]; a .json file as its text (a manifest as its reference).
    fn listing(&self, folder: &str) -> Value {
        fn walk(world: &World, dir: &std::path::Path, rel: &str, out: &mut Vec<(String, Value)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
                if entry.file_type().unwrap().is_dir() {
                    walk(world, &entry.path(), &path, out);
                    continue;
                }
                let bytes = std::fs::read(entry.path()).unwrap();
                let text = String::from_utf8_lossy(&bytes).into_owned();
                let told = if name == "manifest.json" {
                    let parsed = match js::json_parse(&text) {
                        Some(manifest) => world.manifest_ref(&manifest),
                        None => json!({ "no JSON": world.scrub(&text) }),
                    };
                    json!([path, "manifest", parsed])
                } else if name.ends_with(".json") {
                    json!([path, "text", world.scrub(&text)])
                } else {
                    json!([path, sha256(&bytes), bytes.len()])
                };
                out.push((path, told));
            }
        }
        if !std::path::Path::new(folder).exists() {
            return Value::Null;
        }
        let mut out = Vec::new();
        walk(self, std::path::Path::new(folder), "", &mut out);
        out.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
        Value::Array(out.into_iter().map(|(_, told)| told).collect())
    }
}

/// The script's `.replace(/\b\d+(\.\d)? s\b/g, "N s").replace(/\b\d+ ms\b/g, "N ms")`.
fn times_taken(text: &str) -> String {
    fn pass(text: &str, unit: &str, fraction: bool) -> String {
        let bytes = text.as_bytes();
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        let mut out = String::with_capacity(text.len());
        let mut copied = 0;
        let mut at = 0;
        while at < bytes.len() {
            if !bytes[at].is_ascii_digit() || (at > 0 && word(bytes[at - 1])) {
                at += 1;
                continue;
            }
            let mut end = at;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let digits = end;
            // The longer reading first: with the fraction.
            let mut ends = Vec::new();
            if fraction && end + 1 < bytes.len() && bytes[end] == b'.' && bytes[end + 1].is_ascii_digit() {
                ends.push(end + 2);
            }
            ends.push(digits);
            let matched = ends.into_iter().find_map(|end| {
                let after = end + unit.len();
                (text[end..].starts_with(unit) && (after == bytes.len() || !word(bytes[after]))).then_some(after)
            });
            match matched {
                Some(after) => {
                    out.push_str(&text[copied..at]);
                    out.push('N');
                    out.push_str(unit);
                    copied = after;
                    at = after;
                }
                None => at = digits,
            }
        }
        out.push_str(&text[copied..]);
        out
    }
    pass(&pass(text, " s", true), " ms", false)
}

fn write(file: &str, bytes: &[u8]) {
    std::fs::create_dir_all(dirname(file)).unwrap();
    std::fs::write(file, bytes).unwrap_or_else(|err| panic!("{file}: {err}"));
}

/// A file's or a folder's time: nanoseconds since 1970, as the script read it back from Node.
fn set_mtime(path: &str, ns: &str) {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
    let opened = std::fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .unwrap_or_else(|err| panic!("{path}: {err}"));
    opened.set_modified(UNIX_EPOCH + Duration::from_nanos(ns.parse().unwrap())).unwrap();
}

/// A card's tree for build_fat: folders in the order their first file comes.
fn fat_tree(files: &[(String, Vec<u8>)]) -> Vec<Node> {
    let mut root: Vec<Node> = Vec::new();
    for (rel, data) in files {
        let parts: Vec<&str> = rel.split('/').collect();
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

/// What the stand-ins are asked and what they answer.
#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<String>>,
    iso_path: Mutex<Option<String>>,
    validity: Mutex<Option<IsoValidity>>,
    sd_card_image: String,
    tool: String,
    ensure_fails: AtomicBool,
    ready_fails: AtomicBool,
    cards: Mutex<BTreeMap<String, GameCard>>,
}

impl Fake {
    fn called(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }
}

impl DolphinManagerForGameAssets for Fake {
    fn netplay_sd_card_image(&self) -> String {
        self.sd_card_image.clone()
    }

    fn ensure_netplay_user_folder(&self) -> BoxFuture<'static, DolphinResult<()>> {
        self.called("ensureUserFolder netplay".to_string());
        let fails = self.ensure_fails.load(Ordering::SeqCst);
        async move { if fails { Err(DolphinError::new("no User folder")) } else { Ok(()) } }.boxed()
    }

    fn bundled_dolphin_ready(&self) -> BoxFuture<'static, DolphinResult<()>> {
        self.called("bundledDolphinReady".to_string());
        let fails = self.ready_fails.load(Ordering::SeqCst);
        async move { if fails { Err(DolphinError::new("the bundled Dolphin is not installed")) } else { Ok(()) } }.boxed()
    }

    fn dolphin_tool_path(&self) -> String {
        self.tool.clone()
    }
}

fn validity_of(name: &str) -> IsoValidity {
    match name {
        "VALID" => IsoValidity::Valid,
        "UNKNOWN" => IsoValidity::Unknown,
        "INVALID" => IsoValidity::Invalid,
        other => panic!("{other}"),
    }
}

fn log_lines(captured: &Captured) -> Vec<Value> {
    captured.take().iter().map(|line| json!(format!("{} ({}): {}", line.level.name(), line.scope, line.text))).collect()
}

struct Run {
    fake: Arc<Fake>,
    registry: Registry,
    recorded: Arc<RecordedEvents>,
    game_assets: GameAssets,
}

async fn sleep(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

/// `setup` under a configuration; resolves when its first look at the cache is over. The log's lines
/// until then are added to `log`.
async fn set_up(world: &World, config: &Value, validity: IsoValidity, captured: &Captured, log: &mut Vec<Value>) -> Run {
    let env: BTreeMap<String, String> =
        config["env"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), world.given(v.as_str().unwrap()))).collect();
    let fake = Arc::new(Fake {
        iso_path: Mutex::new(config.get("isoPath").and_then(Value::as_str).map(|path| world.given(path))),
        validity: Mutex::new(Some(validity)),
        sd_card_image: world.real("User/Wii/sd.raw"),
        tool: world.real("Dolphin/DolphinTool.exe"),
        ensure_fails: AtomicBool::new(config.get("ensureFails").and_then(Value::as_bool).unwrap_or(false)),
        ..Fake::default()
    });
    let mut registry = Registry::new();
    let recorded = RecordedEvents::new();
    let game_assets = setup(
        &mut registry,
        Events::new(recorded.clone()),
        GameAssetsSetup {
            is_packaged: config["packaged"].as_bool().unwrap(),
            cwd: world.real("cwd"),
            user_data: world.real("userData"),
            env: Arc::new(move |name| env.get(name).cloned()),
            when_ready: futures::future::ready(()).boxed(),
            iso_path: {
                let fake = fake.clone();
                Arc::new(move || fake.iso_path.lock().unwrap().clone())
            },
            dolphin_manager: fake.clone(),
            check_iso: {
                let fake = fake.clone();
                Arc::new(move |iso_path| {
                    fake.called(format!("checkIso {iso_path}"));
                    let validity = fake.validity.lock().unwrap().unwrap();
                    async move { validity }.boxed()
                })
            },
            find_game_card: {
                let fake = fake.clone();
                find_card_fn(move |game: Value| {
                    // (`findGameCard ${game}` and `fake.cards[game]`: the game's text.)
                    let game = ppo_game_assets::game_stage_icons::string_of(&ppo_common::js_value::JsValue::from_wire(&game));
                    fake.called(format!("findGameCard {game}"));
                    let card = fake.cards.lock().unwrap().get(&game).cloned();
                    async move { Ok(card) }
                })
            },
        },
    );
    // Its first look starts once the app is ready: when the cache's place is in the log.
    for _ in 0..400 {
        log.extend(log_lines(captured));
        if log.iter().any(|line| line.as_str().unwrap().contains("Game asset cache: ")) {
            break;
        }
        sleep(5).await;
    }
    sleep(30).await;
    game_assets.game_assets_manager.idle().await;
    sleep(5).await;
    log.extend(log_lines(captured));
    Run { fake, registry, recorded, game_assets }
}

fn events_told(world: &World, recorded: &RecordedEvents) -> Value {
    Value::Array(recorded.take().into_iter().map(|(channel, payload)| json!([channel, world.state_told(&payload)])).collect())
}

fn calls_told(fake: &Fake) -> Value {
    json!(std::mem::take(&mut *fake.calls.lock().unwrap()))
}

fn failed(err: IpcError) -> Value {
    json!({ "error": err.js_string() })
}

/// The first place two texts differ at, with what is around it.
fn difference(got: &str, want: &str) -> String {
    let at = got.bytes().zip(want.bytes()).position(|(a, b)| a != b).unwrap_or(got.len().min(want.len()));
    let around = |text: &str| {
        let (mut from, mut to) = (at.saturating_sub(200), (at + 300).min(text.len()));
        while !text.is_char_boundary(from) {
            from -= 1;
        }
        while !text.is_char_boundary(to) {
            to += 1;
        }
        text[from..to].to_string()
    };
    format!("at {at}:\n   got:  {}\n   want: {}", around(got), around(want))
}

/// Compares the parts of a step's outcome, each as its JSON text (the keys' order is part of it).
/// While recording ([`record_the_service_answers`]): the answers that differ, by the address of the golden's value.
static RECORDED: Mutex<Option<HashMap<usize, Value>>> = Mutex::new(None);

fn compare(what: &str, got: &Value, want: &Value, keys: &[&str], wrong: &mut Vec<String>) {
    for key in keys {
        let (answer, expected) = (&got[*key], want.get(*key));
        let (got, want) = (js::json_stringify(answer), js::json_stringify(&want[*key]));
        if got != want {
            if let (Some(recorded), Some(expected)) = (RECORDED.lock().unwrap().as_mut(), expected) {
                recorded.insert(std::ptr::from_ref(expected) as usize, answer.clone());
                continue;
            }
            wrong.push(format!("{what}: {key} differs {}", difference(&got, &want)));
        }
    }
}

/// A file of JSON changed as the script's `edit` changes it: keys taken out, keys set.
fn edit(file: &str, step: &Value) {
    let mut value = js::json_parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    let fields = value.as_object_mut().unwrap();
    for key in step.get("remove").and_then(Value::as_array).into_iter().flatten() {
        fields.shift_remove(key.as_str().unwrap());
    }
    for (key, set) in step.get("set").and_then(Value::as_object).into_iter().flatten() {
        fields.insert(key.clone(), set.clone());
    }
    std::fs::write(file, js::json_stringify_pretty(&js::js_order(value))).unwrap();
}

async fn run_steps(world: &World, run: &Run, cache_root: &str, steps: &[Value], captured: &Captured, name: &str, wrong: &mut Vec<String>) {
    let fake = &run.fake;
    let mut before = js::json_stringify(&world.listing(cache_root));
    for (index, step) in steps.iter().enumerate() {
        let text = |key: &str| step[key].as_str().unwrap();
        let mut output = Value::Null;
        match text("op") {
            "invoke" => {
                let answered = run.registry.invoke(text("channel"), step["payload"].clone()).expect("a handler").await;
                output = match answered {
                    Ok(answer) => world.state_told(&answer),
                    Err(err) => failed(err),
                };
            }
            "iso" => {
                *fake.iso_path.lock().unwrap() = step["path"].as_str().map(|path| world.given(path));
                if let Some(validity) = step.get("validity").and_then(Value::as_str) {
                    *fake.validity.lock().unwrap() = Some(validity_of(validity));
                }
                if let Err(err) = run.game_assets.on_iso_path_changed().await {
                    output = failed(err);
                }
            }
            "dolphinEvent" => {
                let dolphin_type = match step["event"]["dolphinType"].as_str().unwrap() {
                    "netplay" => DolphinLaunchType::Netplay,
                    "playback" => DolphinLaunchType::Playback,
                    other => panic!("{other}"),
                };
                let event = match step["event"]["type"].as_str().unwrap() {
                    "DOWNLOAD_COMPLETE" => {
                        DolphinEvent::DownloadComplete(DolphinDownloadCompleteEvent { dolphin_type: dolphin_type.into(), dolphin_version: None })
                    }
                    "DOWNLOAD_START" => DolphinEvent::DownloadStart(DolphinDownloadStartEvent { dolphin_type: dolphin_type.into() }),
                    other => panic!("{other}"),
                };
                run.game_assets.on_dolphin_event(&event);
                sleep(20).await;
                run.game_assets.game_assets_manager.idle().await;
                sleep(5).await;
            }
            "keep" => {
                if let Err(err) = run.game_assets.project_plus_look_keep(&world.given(text("card"))).await {
                    output = failed(err);
                }
            }
            "lookRefresh" => {
                if let Err(err) = run.game_assets.project_plus_look_refresh().await {
                    output = failed(err);
                }
            }
            "write" => write(&world.real(text("rel")), text("text").replace("<tmp>", &world.escaped).as_bytes()),
            "edit" => edit(&world.real(text("rel")), step),
            "touch" => set_mtime(&world.real(text("rel")), text("mtimeNs")),
            "rename" => std::fs::rename(world.real(text("from")), world.real(text("to"))).unwrap(),
            "card" => {
                let mut cards = fake.cards.lock().unwrap();
                match step["card"].as_object() {
                    Some(card) => cards.insert(
                        text("game").to_string(),
                        GameCard {
                            sd_path: world.given(card["sdPath"].as_str().unwrap()),
                            folder: card["folder"].as_str().unwrap().to_string(),
                        },
                    ),
                    None => cards.remove(text("game")),
                };
            }
            "fail" => fake.ready_fails.store(step["fails"].as_bool().unwrap(), Ordering::SeqCst),
            other => panic!("{other}"),
        }
        let after = js::json_stringify(&world.listing(cache_root));
        let got = world.told(&json!({
            "output": output,
            "events": events_told(world, &run.recorded),
            "log": log_lines(captured),
            "calls": calls_told(fake),
            "files": if after == before { json!("same") } else { serde_json::from_str(&after).unwrap() },
        }));
        before = after;
        let keys: &[&str] = &["output", "events", "log", "calls", "files"];
        compare(&format!("{name}, step {index} {}", js::json_stringify(&step["op"])), &got, step, keys, wrong);
    }
}

/// The manager by itself: a case's stand-ins for the extraction and the fill, and its steps.
async fn manager_case(world: &World, index: usize, case: &Value, captured: &Captured, wrong: &mut Vec<String>) {
    let cache_dir = world.real(&format!("manager/{index}"));
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let disc = {
        let path = world.given(case["disc"]["path"].as_str().unwrap());
        match case["disc"]["kind"].as_str().unwrap() {
            "iso" => DiscSource::Iso { path, dolphin_tool_path: "tool".to_string() },
            _ => DiscSource::Folder { path },
        }
    };
    let disc_told = |disc: &DiscSource| match disc {
        DiscSource::Folder { path } => json!({ "kind": "folder", "path": path }),
        DiscSource::Iso { path, dolphin_tool_path } => json!({ "kind": "iso", "path": path, "dolphinToolPath": dolphin_tool_path }),
    };
    let sources = (!case.get("none").and_then(Value::as_bool).unwrap_or(false))
        .then(|| Sources { disc, sd_raw_path: case.get("sd").and_then(Value::as_str).map(|sd| world.given(sd)) });

    let extractions: Vec<Value> = case.get("extractions").and_then(Value::as_array).cloned().unwrap_or_default();
    let extract = {
        let (seen, count) = (seen.clone(), Arc::new(AtomicUsize::new(0)));
        extract_fn(move |opts: ExtractOptions| {
            let how = extractions[count.fetch_add(1, Ordering::SeqCst).min(extractions.len() - 1)].clone();
            let mut told = Map::new();
            told.insert("disc".into(), disc_told(&opts.disc));
            if let Some(sd) = &opts.sd_raw_path {
                told.insert("sdRawPath".into(), json!(sd));
            }
            told.insert("cacheDir".into(), json!(opts.cache_dir));
            told.insert("onProgress".into(), json!(if opts.on_progress.is_some() { "function" } else { "undefined" }));
            seen.lock().unwrap().push(json!({ "extract": told }));
            async move {
                for step in how.get("progress").and_then(Value::as_array).into_iter().flatten() {
                    (opts.on_progress.as_ref().unwrap())(step[0].as_u64().unwrap() as u32, step[1].as_u64().unwrap() as u32, step[2].as_str().unwrap());
                }
                if let Some(message) = how.get("throws").and_then(Value::as_str) {
                    return Err(IpcError::new(message));
                }
                let manifest = how["manifest"].clone();
                if how.get("writes").and_then(Value::as_bool).unwrap_or(false) {
                    std::fs::write(join(&[&opts.cache_dir, "manifest.json"]), js::json_stringify_pretty(&manifest)).unwrap();
                }
                Ok(manifest)
            }
        })
    };
    let fill = case.get("fills").and_then(Value::as_array).cloned().map(|fills| {
        let (seen, count) = (seen.clone(), Arc::new(AtomicUsize::new(0)));
        fill_missing_fn(move |opts: FillMissingOptions| {
            let how = fills[count.fetch_add(1, Ordering::SeqCst).min(fills.len() - 1)].clone();
            let mut told = Map::new();
            told.insert("disc".into(), disc_told(&opts.disc));
            if let Some(sd) = &opts.sd_raw_path {
                told.insert("sdRawPath".into(), json!(sd));
            }
            told.insert("cacheDir".into(), json!(opts.cache_dir));
            seen.lock().unwrap().push(json!({ "fill": told }));
            async move {
                if how.is_null() {
                    return Ok(None);
                }
                if let Some(message) = how.get("throws").and_then(Value::as_str) {
                    return Err(IpcError::new(message));
                }
                Ok(Some(how["manifest"].clone()))
            }
        })
    });
    let needs_fill: Option<NeedsFill> = match case.get("needsFill").and_then(Value::as_str) {
        Some("always") => Some(Arc::new(|_| Ok(true))),
        Some("never") => Some(Arc::new(|_| Ok(false))),
        _ => None,
    };
    let manager = GameAssetsManager::new(
        cache_dir.clone(),
        source_resolver(move || {
            let sources = sources.clone();
            async move { Ok(sources) }
        }),
        extract,
        fill,
        needs_fill,
    );
    let states: Arc<Mutex<Vec<Value>>> = Arc::default();
    let _ = manager.on_state_change({
        let states = states.clone();
        move |state| states.lock().unwrap().push(serde_json::to_value(state).unwrap())
    });
    let state_of = |state| serde_json::to_value(state).unwrap();

    for (at, step) in case["steps"].as_array().unwrap().iter().enumerate() {
        let text = |key: &str| step[key].as_str().unwrap();
        let mut output = Value::Null;
        match text("op") {
            "refresh" => {
                // (No `force` given is a call without options.)
                let force = step.get("force").and_then(Value::as_bool).unwrap_or(false);
                output = match manager.refresh(force).await {
                    Ok(state) => state_of(state),
                    Err(err) => failed(err),
                };
            }
            "both" => {
                let (a, b) = (manager.refresh(step["force"][0].as_bool().unwrap()), manager.refresh(step["force"][1].as_bool().unwrap()));
                let (a, b) = (a.await.unwrap(), b.await.unwrap());
                output = json!({ "same": a == b, "state": state_of(a) });
            }
            "write" => write(&join(&[&cache_dir, text("rel")]), text("text").replace("<tmp>", &world.escaped).as_bytes()),
            "touch" => set_mtime(&world.real(text("rel")), text("mtimeNs")),
            "state" => output = state_of(manager.get_state()),
            other => panic!("{other}"),
        }
        let got = world.told(&json!({
            "output": output,
            "states": std::mem::take(&mut *states.lock().unwrap()),
            "log": log_lines(captured),
            "seen": std::mem::take(&mut *seen.lock().unwrap()),
            "files": world.listing(&cache_dir),
        }));
        let name = format!("the manager, {:?}, step {at} {}", case["name"].as_str().unwrap(), js::json_stringify(&step["op"]));
        compare(&name, &got, step, &["output", "states", "log", "seen", "files"], wrong);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_service_does_what_the_typescript_does() {
    replay(&golden("service")).await;
}

/// Rewrites the recorded answers that differ with this crate's, after a change to the catalog's roles (its first use:
/// the sounds of bug report #950). Only with `PPO_GOLDEN_RECORD=1`, in a process of its own (the logs have one sink):
/// `cargo test -p ppo-game-assets --test goldens -- --ignored record_the_service_answers`. Read the diff: it is
/// whatever the service does now.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "writes the golden file: PPO_GOLDEN_RECORD=1 after a change to the catalog's roles"]
async fn record_the_service_answers() {
    if std::env::var_os("PPO_GOLDEN_RECORD").is_none() {
        return;
    }
    let golden = golden("service");
    *RECORDED.lock().unwrap() = Some(HashMap::new());
    replay(&golden).await;
    let recorded = RECORDED.lock().unwrap().take().unwrap();
    let mut out = golden.clone();
    put_recorded(&golden, &mut out, &recorded);
    let mut text = Vec::new();
    let pretty = serde_json::ser::PrettyFormatter::with_indent(b" ");
    serde::Serialize::serialize(&out, &mut serde_json::Serializer::with_formatter(&mut text, pretty)).unwrap();
    text.push(b'\n');
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join("service.json");
    std::fs::write(&path, text).unwrap();
    println!("{} answers rewritten in {}", recorded.len(), path.display());
}

/// `out` (a copy of `golden`) with the recorded answers in the places their addresses in `golden` say.
fn put_recorded(golden: &Value, out: &mut Value, recorded: &HashMap<usize, Value>) {
    if let Some(answer) = recorded.get(&(std::ptr::from_ref(golden) as usize)) {
        *out = answer.clone();
        return;
    }
    match (golden, out) {
        (Value::Array(from), Value::Array(to)) => from.iter().zip(to).for_each(|(f, t)| put_recorded(f, t, recorded)),
        (Value::Object(from), Value::Object(to)) => from.iter().for_each(|(k, f)| put_recorded(f, &mut to[k], recorded)),
        _ => {}
    }
}

async fn replay(golden: &Value) {
    let world = World::new(golden);
    // (One sink for the process: this is the only test of this binary that logs.)
    let captured = ppo_core::log::capture();
    let mut wrong = Vec::new();
    let mut steps = 0;

    let mut validity = IsoValidity::Valid;
    for (index, run) in golden["runs"].as_array().unwrap().iter().enumerate() {
        let name = format!("run {index}");
        let config = &run["config"];
        // (The development run reads the disc's files from the repository's copy: an empty folder here.)
        let dev = world.real("game/rev1-extract/DATA/files");
        if index + 1 == golden["runs"].as_array().unwrap().len() {
            std::fs::create_dir_all(&dev).unwrap();
        }
        // (The script's stand-in keeps the last answer of its `checkIso` from one run to the next, and
        // is set to VALID for the runs that start with a disc.)
        if config.get("isoPath").is_some() {
            validity = IsoValidity::Valid;
        }
        let mut log = Vec::new();
        let set = set_up(&world, config, validity, &captured, &mut log).await;
        let got = world.told(&json!({ "events": events_told(&world, &set.recorded), "log": log, "calls": calls_told(&set.fake) }));
        compare(&format!("{name}, setup"), &got, &run["setup"], &["events", "log", "calls"], &mut wrong);
        let cache_root = config["env"]["PPO_ASSET_CACHE"].as_str().map(|root| world.given(root)).unwrap_or_default();
        let run_steps_of = run["steps"].as_array().unwrap();
        steps += run_steps_of.len();
        run_steps(&world, &set, &cache_root, run_steps_of, &captured, &name, &mut wrong).await;
        validity = set.fake.validity.lock().unwrap().unwrap();
    }

    for (index, case) in golden["manager"].as_array().unwrap().iter().enumerate() {
        steps += case["steps"].as_array().unwrap().len();
        manager_case(&world, index, case, &captured, &mut wrong).await;
    }

    println!("{steps} steps replayed in {}", world.scratch.dir());
    assert!(wrong.is_empty(), "{} outcomes differ:\n{}", wrong.len(), wrong[..wrong.len().min(12)].join("\n"));
    assert!(steps > 150, "{steps}");
}

#[test]
fn a_time_taken_is_told_as_the_script_tells_it() {
    assert_eq!(times_taken("in 0.3 s"), "in N s");
    assert_eq!(times_taken("in 12 s, 3 stage icons of x in 45 ms (7 ms)"), "in N s, 3 stage icons of x in N ms (N ms)");
    assert_eq!(times_taken("x1 s, 1.25 s, 5 seconds, a 5 s\""), "x1 s, 1.N s, 5 seconds, a N s\"");
}

/// A stamp's numbers (`size`, `mtimeMs`) against Node's `fs.statSync`, for a file with a time
/// between two milliseconds and for folders. Skipped where `node` is not on PATH.
#[test]
fn a_stamps_numbers_are_nodes() {
    let Some(node) = node() else {
        eprintln!("skipped: no node on PATH");
        return;
    };
    let scratch = Scratch::new("ppo-assets-stat-");
    let file = scratch.path(&["a file.bin"]);
    write(&file, &[7u8; 1234]);
    set_mtime(&file, "1765000000123456700");
    let old = scratch.path(&["old.bin"]);
    write(&old, b"");
    set_mtime(&old, "999999999999999900");
    let folder = scratch.path(&["folder"]);
    std::fs::create_dir_all(join(&[&folder, "inside"])).unwrap();
    let mut paths = vec![file, old, folder, scratch.dir()];
    if cfg!(windows) {
        let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        paths.extend([join(&[&windows, "System32"]), join(&[&windows, "win.ini"])]);
    }
    let script = "const fs = require('fs'); console.log(JSON.stringify(JSON.parse(process.argv[1]).map((p) => { const s = fs.statSync(p); return [s.size, s.mtimeMs]; })));";
    let output = std::process::Command::new(node)
        .args(["-e", script, &serde_json::to_string(&paths).unwrap()])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let nodes = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let ours: Vec<Value> = paths
        .iter()
        .map(|path| {
            let stats = js::stat_sync(path).unwrap();
            json!([js::json_number(stats.size), js::json_number(stats.mtime_ms)])
        })
        .collect();
    assert_eq!(js::json_stringify(&Value::Array(ours)), nodes);
    assert!(nodes.starts_with("[[1234,1765000000123.4568],[0,999999999999.9999],[0,"), "{nodes}");
}
