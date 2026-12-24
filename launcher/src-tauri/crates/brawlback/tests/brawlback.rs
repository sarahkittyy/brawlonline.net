//! The manager against the stand-in Brawlback server (testing.rs), with stand-ins for our game,
//! Brawlback's Dolphin and GitHub.
//!
//! The runtime is tokio's current-thread one, so what the cases wait a turn for happens in a fixed
//! order.

mod fake;

use ppo_common::testing::loopback::again_when_held_up;
use futures::future::FutureExt;
use ppo_brawlback::brawlback::*;
use ppo_brawlback::ini_text::read_ini_value;
use ppo_brawlback::install::{ensure_game_card, CardImage2, ReleaseSettings};
use ppo_brawlback::peer_ping::{run_peer_ping, PeerPingRequest, PeerPingResult};
use ppo_brawlback::protocol::{game_hashes, DolphinStatus, LaunchTicket, MatchFound, BRAWLBACK_PPLUS_LAUNCHER};
use ppo_brawlback::r#match::{MatchEnd, MatchGame, MatchRun};
use ppo_brawlback::server_api::{BrawlbackServerApi, BrawlbackSession, NodeHttp};
use ppo_brawlback::testing::{make_zip, save_with_tags, until, FakeBrawlback, TagSpec, ZipSource};
use ppo_brawlback::types::*;
use ppo_brawlback::ws_client::{open_web_socket, WsConnection, WsHandlers};
use ppo_common::abort::AbortSignal;
use ppo_common::fetch_error::JsError;
use ppo_common::node_path::{dirname, join};
use ppo_dolphin_install::error::{InstallError, InstallResult};
use ppo_dolphin_install::fetch::{Body, Fetch, NodeFetch, Request, Response, WithLocalFiles};
use ppo_dolphin_install::BoxFuture;
use ppo_settings::js_value::{JsObject, JsValue};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::oneshot;

const LISTED_DISC: &str = "52ce7160ced2505ad5e397477d0ea4fe";
const OTHER_LISTED_DISC: &str = "d18726e6dfdc8bdbdad540b561051087";
const CODES: &str = "[Gecko]\r\n$Example\r\n04000000 60000000\r\n";
const VBRAWL_CARD: &[u8] = b"vanilla Brawl's card, much smaller here";
const LAUNCHER: &[u8] = b"launcher dol";
const CARD_DATA: &[u8] = b"a small stand-in for the card";
const EXECUTABLE: &str = "Dolphin.exe";
/// Loopback can be slow here, so every wait has a minute.
const WAIT: u64 = 60_000;

fn game_config() -> String {
    json!({
        "schema_version": 2,
        "type": "brawl_mod",
        "name": "Project+",
        "key": "project-plus",
        "game_id": "ID-Project+ Netplay Launcher",
        "revision": 0,
        "launcher": { "bundled": "Project+ Netplay Launcher.dol" },
        "base_disc": ["RSBE01"],
        "frame_boundary": "vi_begin_field",
        "sd_card": { "user_file": "project_plus_sd" },
        "gecko_codes": "codes.ini",
        "known_good_hashes": [OTHER_LISTED_DISC, LISTED_DISC],
        "replay_folder": "Project+",
        "controller_tags": true,
    })
    .to_string()
}

fn vbrawl_config() -> String {
    json!({
        "schema_version": 2,
        "type": "brawl_mod",
        "name": "Super Smash Bros. Brawl",
        "key": "brawl",
        "game_id": "ID-vBrawl Netplay Launcher",
        "revision": 0,
        "launcher": { "bundled": "vBrawl Netplay Launcher.dol" },
        "base_disc": ["RSBE01", "RSBP01"],
        "frame_boundary": "vi_begin_field",
        "sd_card": "vBrawl_V4.raw",
        "gecko_codes": "codes.ini",
        "save": { "type": "wii_nand", "path": "nand" },
        "known_good_hashes": [LISTED_DISC],
        "replay_folder": "Brawl",
    })
    .to_string()
}

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn card() -> CardImage2 {
    CardImage2 { bytes: CARD_DATA.len() as f64, sha256: sha256_hex(CARD_DATA) }
}

/// A Brawlback release zip as the real one is laid out, small.
fn release_zip() -> Vec<u8> {
    let gc = game_config();
    let vc = vbrawl_config();
    make_zip(&[
        ZipSource::new("Brawlback Client/Brawlback Client.exe", b"their client".to_vec()),
        ZipSource::new(&format!("Brawlback Client/Dolphin/{EXECUTABLE}"), b"their dolphin".to_vec()),
        ZipSource::stored("Brawlback Client/Dolphin/Dolphin.pdb", vec![1u8; 5000]),
        ZipSource::new("Brawlback Client/Dolphin/Updater.exe", b"updater".to_vec()),
        ZipSource::new("Brawlback Client/Dolphin/Sys/GameSettings/RSBE01.ini", b"[Core]\n".to_vec()),
        ZipSource::stored(&format!("Brawlback Client/Dolphin/User/Launcher/{BRAWLBACK_PPLUS_LAUNCHER}"), LAUNCHER.to_vec()),
        ZipSource::new("Brawlback Client/Dolphin/User/GameSettings/ID-Project+ Netplay Launcher.ini", b"x".to_vec()),
        ZipSource::new("Brawlback Client/GameConfigs/project-plus/game.json", gc.into_bytes()),
        ZipSource::new("Brawlback Client/GameConfigs/project-plus/codes.ini", CODES.as_bytes().to_vec()),
        ZipSource::new("Brawlback Client/GameConfigs/vbrawl/game.json", vc.into_bytes()),
        ZipSource::new("Brawlback Client/GameConfigs/vbrawl/codes.ini", CODES.as_bytes().to_vec()),
        ZipSource::new("Brawlback Client/GameConfigs/vbrawl/nand/fst.bin", b"fst".to_vec()),
        ZipSource::new("Brawlback Client/GameConfigs/vbrawl/vBrawl_V4.raw", VBRAWL_CARD.to_vec()),
        ZipSource::new("Brawlback Client/GameConfigs/example/game.example.json", b"{}".to_vec()),
    ])
}

/// A v2.0.0 release with Project+ only.
fn newer_zip() -> Vec<u8> {
    make_zip(&[
        ZipSource::new(&format!("Brawlback Client/Dolphin/{EXECUTABLE}"), b"their dolphin, version two".to_vec()),
        ZipSource::stored(&format!("Brawlback Client/Dolphin/User/Launcher/{BRAWLBACK_PPLUS_LAUNCHER}"), LAUNCHER.to_vec()),
        ZipSource::new("Brawlback Client/GameConfigs/project-plus/game.json", game_config().into_bytes()),
        ZipSource::new("Brawlback Client/GameConfigs/project-plus/codes.ini", CODES.as_bytes().to_vec()),
    ])
}

fn file_url(path: &str) -> String {
    url::Url::from_file_path(path).unwrap().to_string()
}

fn release(version: &str, zip: &str) -> ppo_brawlback::install::BrawlbackRelease {
    ppo_brawlback::install::BrawlbackRelease { version: version.into(), url: file_url(zip), size: 0.0 }
}

// ---- fetch stand-ins ----

struct Bytes(Option<Vec<u8>>);

impl Body for Bytes {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move { Ok(self.0.take()) })
    }
}

/// `new Response(text, { status })`.
fn response(status: u16, text: &str) -> Response {
    Response { status, status_text: String::new(), url: String::new(), headers: Vec::new(), body: Some(Box::new(Bytes(Some(text.as_bytes().to_vec())))) }
}

/// GitHub's and the other fetch stand-ins in one: release zips from files unless a field says
/// otherwise.
#[derive(Default, Clone)]
struct TestFetch {
    /// GitHub's latest release: its version and its zip on this computer, and its source files.
    latest: Option<(String, String, HashMap<String, String>)>,
    /// What GitHub was asked: "latest", or a source file.
    asked: Arc<Mutex<Vec<String>>>,
    /// GitHub can't be reached while this is true.
    down: Option<Arc<AtomicBool>>,
    /// Project+'s releases answer with this file.
    pplus_card: Option<String>,
}

impl TestFetch {
    fn latest_asked(&self) -> usize {
        self.asked.lock().unwrap().iter().filter(|w| *w == "latest").count()
    }
}

impl Fetch for TestFetch {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move {
            let url = request.url;
            let local = NodeFetch;
            let local = WithLocalFiles(&local);
            if let Some(down) = &self.down {
                if down.load(Ordering::SeqCst) && (url.starts_with("https://github.com/") || url.starts_with("https://api.github.com/")) {
                    return Err(InstallError::new("getaddrinfo ENOTFOUND github.com"));
                }
            }
            if let Some(card) = self.pplus_card.as_ref().filter(|_| url.contains("/PPlusReleases/")) {
                let to = file_url(card);
                return local.fetch(Request { url: &to, ..request }).await;
            }
            if let Some((version, zip, source)) = &self.latest {
                if url.starts_with("https://api.github.com/") {
                    self.asked.lock().unwrap().push("latest".into());
                    let body = json!({
                        "tag_name": version,
                        "assets": [{
                            "name": "Brawlback-Windows.zip",
                            "size": 1,
                            "browser_download_url": format!("https://github.com/Brawlback-Team/brawlback-client/releases/download/{version}/Brawlback-Windows.zip"),
                        }],
                    });
                    return Ok(response(200, &body.to_string()));
                }
                if url.starts_with("https://github.com/") {
                    let to = file_url(zip);
                    return local.fetch(Request { url: &to, ..request }).await;
                }
                if url.starts_with("https://raw.githubusercontent.com/") {
                    let file = url.split(&format!("/{version}/")).nth(1).unwrap_or("").to_string();
                    self.asked.lock().unwrap().push(file.clone());
                    return Ok(match source.get(&file) {
                        None => response(404, ""),
                        Some(text) => response(200, text),
                    });
                }
            }
            assert!(url.starts_with("file:"), "a test asked the network for {url}");
            local.fetch(request).await
        })
    }
}

// ---- players ----

/// What the stubbed Dolphin of the running match is told to do.
#[derive(Clone)]
struct Dolphin {
    on_status: Option<Arc<dyn Fn(&DolphinStatus) + Send + Sync>>,
    match_id: String,
    sequence: Arc<AtomicU32>,
    exit: Arc<Mutex<Option<oneshot::Sender<MatchEnd>>>>,
}

impl Dolphin {
    fn status(&self, state: &str) {
        self.status_because(state, "");
    }
    fn status_because(&self, state: &str, reason: &str) {
        let status = DolphinStatus {
            match_id: self.match_id.clone(),
            sequence: f64::from(self.sequence.fetch_add(1, Ordering::SeqCst) + 1),
            state: JsValue::String(state.into()),
            reason: reason.into(),
            error_code: None,
            process_id: None,
        };
        if let Some(on_status) = &self.on_status {
            on_status(&status);
        }
    }
    fn exit(&self, end: MatchEnd) {
        if let Some(tx) = self.exit.lock().unwrap().take() {
            let _ = tx.send(end);
        }
    }
}

fn end(result: &str, started: bool, reason: &str, exit_code: Option<i64>) -> MatchEnd {
    MatchEnd { result: result.into(), started, reason: reason.into(), exit_code }
}

#[derive(Default)]
struct Data {
    states: Vec<BrawlbackState>,
    logs: Vec<String>,
    closed: u32,
    started: Vec<MatchFound>,
    games: Vec<Option<MatchGame>>,
    delays: Vec<Option<f64>>,
    dolphin: Option<Dolphin>,
    stopped: u32,
    saved: Vec<Option<BrawlbackSession>>,
    session: Option<BrawlbackSession>,
}

#[derive(Clone)]
struct Player {
    brawlback: Brawlback,
    d: Arc<Mutex<Data>>,
    enabled: Arc<AtomicBool>,
    root: String,
    iso: String,
}

impl Player {
    fn state(&self) -> Value {
        serde_json::to_value(self.brawlback.state()).unwrap()
    }
    fn started(&self) -> usize {
        self.d.lock().unwrap().started.len()
    }
    fn started_at(&self, i: usize) -> Value {
        self.d.lock().unwrap().started[i].to_json()
    }
    fn closed(&self) -> u32 {
        self.d.lock().unwrap().closed
    }
    fn dolphin(&self) -> Dolphin {
        self.d.lock().unwrap().dolphin.clone().expect("a running match")
    }
    fn logs(&self) -> Vec<String> {
        self.d.lock().unwrap().logs.clone()
    }
    fn logged(&self, part: &str) -> bool {
        self.d.lock().unwrap().logs.iter().any(|l| l.contains(part))
    }
    fn job_kinds(&self) -> Vec<String> {
        let mut kinds: Vec<String> = Vec::new();
        for s in &self.d.lock().unwrap().states {
            if let Some(job) = &s.job {
                let kind = serde_json::to_value(job.kind).unwrap().as_str().unwrap().to_string();
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
            }
        }
        kinds.sort();
        kinds
    }
    fn account_id(&self) -> Option<String> {
        self.d.lock().unwrap().session.as_ref().map(|s| s.account.id.clone())
    }
    fn searching(&self, search: OurSearch) {
        self.brawlback.set_our_search(search);
    }
}

type Customize = Box<dyn FnOnce(&mut BrawlbackOptions)>;

struct PlayerOpts {
    fresh: bool,
    signed_in: bool,
    disc_md5: Option<String>,
    options: Option<Customize>,
}

impl Default for PlayerOpts {
    fn default() -> Self {
        PlayerOpts { fresh: false, signed_in: true, disc_md5: None, options: None }
    }
}

fn with(options: impl FnOnce(&mut BrawlbackOptions) + 'static) -> PlayerOpts {
    PlayerOpts { options: Some(Box::new(options)), ..Default::default() }
}

/// `toMatchObject`: every key of `expected` is in `actual` with a matching value; arrays match item by item.
fn like(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(a), Value::Object(e)) => e.iter().all(|(k, v)| a.get(k).is_some_and(|x| like(x, v))),
        (Value::Array(a), Value::Array(e)) => a.len() == e.len() && a.iter().zip(e).all(|(x, y)| like(x, y)),
        (Value::Number(a), Value::Number(e)) => a.as_f64() == e.as_f64(),
        _ => actual == expected,
    }
}

macro_rules! assert_like {
    ($actual:expr, $expected:expr) => {{
        let actual: Value = $actual;
        let expected: Value = $expected;
        assert!(like(&actual, &expected), "{actual:#}\ndoes not match\n{expected:#}");
    }};
}

struct T {
    fake: FakeBrawlback,
    dir: tempfile::TempDir,
    players: Mutex<Vec<Brawlback>>,
    others: Mutex<Vec<Arc<WsConnection>>>,
}

impl T {
    async fn new() -> T {
        T { fake: fake::start().await, dir: tempfile::Builder::new().prefix("brawlback-").tempdir().unwrap(), players: Mutex::default(), others: Mutex::default() }
    }

    fn dir(&self) -> String {
        self.dir.path().to_string_lossy().into_owned()
    }

    fn path(&self, parts: &[&str]) -> String {
        let mut all = vec![self.dir()];
        all.extend(parts.iter().map(|p| p.to_string()));
        join(&all.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// `afterEach`.
    async fn finish(self) {
        let players: Vec<Brawlback> = self.players.lock().unwrap().clone();
        for p in &players {
            p.dispose();
        }
        for socket in self.others.lock().unwrap().iter() {
            socket.close();
        }
        // A set-up in the background (the look for a newer release) has let go of its files by then.
        for p in &players {
            p.settled().await;
        }
        self.fake.close().await;
    }

    fn seen(&self, who: &Player) -> Option<ppo_brawlback::testing::FakePlayer> {
        let id = who.account_id()?;
        self.fake.players().into_iter().find(|p| p.id == id)
    }

    fn seen_queue(&self, who: &Player) -> Option<String> {
        self.seen(who).map(|p| p.queue)
    }

    fn events(&self, name: &str) -> Vec<Value> {
        self.fake.events().into_iter().filter(|e| e["event"] == name).collect()
    }

    async fn session(&self, number: u32) -> BrawlbackSession {
        let http = NodeHttp::default();
        let api = BrawlbackServerApi::new(&self.fake.server_url, &http, None).unwrap();
        api.create_test_session(f64::from(number), None).await.unwrap()
    }

    /// A player with everything in place (unless `fresh`): Dolphin, the card, a disc whose MD5 was
    /// read before, and a session of the stand-in's test player `number`.
    async fn player(&self, number: u32, opts: PlayerOpts) -> Player {
        let p = format!("p{number}");
        let root = self.path(&[&p, "brawlback"]);
        let iso = self.path(&[&p, "brawl.iso"]);
        std::fs::create_dir_all(dirname(&iso)).unwrap();
        std::fs::write(&iso, "RSBE01").unwrap();
        let netplay_user = self.path(&[&p, "User"]);
        std::fs::create_dir_all(join(&[&netplay_user, "Config"])).unwrap();
        let session = if opts.signed_in { Some(self.session(number).await) } else { None };
        let d = Arc::new(Mutex::new(Data { session, ..Default::default() }));
        let enabled = Arc::new(AtomicBool::new(true));
        let zip_file = self.path(&[&p, "Brawlback-Windows.zip"]);
        if !opts.fresh {
            let client = join(&[&root, "client"]);
            let write = |relative: &str, data: &[u8]| {
                let file = join(&[&client, relative]);
                std::fs::create_dir_all(dirname(&file)).unwrap();
                std::fs::write(file, data).unwrap();
            };
            write(&format!("Dolphin/{EXECUTABLE}"), b"their dolphin");
            write(&format!("Dolphin/User/Launcher/{BRAWLBACK_PPLUS_LAUNCHER}"), LAUNCHER);
            write("GameConfigs/project-plus/game.json", game_config().as_bytes());
            write("GameConfigs/project-plus/codes.ini", CODES.as_bytes());
            write("GameConfigs/vbrawl/game.json", vbrawl_config().as_bytes());
            write("GameConfigs/vbrawl/codes.ini", CODES.as_bytes());
            write("GameConfigs/vbrawl/nand/fst.bin", b"fst");
            // The release the install came from: a game's SD card is fetched from it later.
            std::fs::write(&zip_file, release_zip()).unwrap();
            let sd = join(&[&root, "sd.raw"]);
            std::fs::write(&sd, CARD_DATA).unwrap();
            let card = std::fs::metadata(&sd).unwrap();
            let disc = std::fs::metadata(&iso).unwrap();
            let mut discs = serde_json::Map::new();
            discs.insert(
                iso.clone(),
                json!({ "size": disc.len(), "mtimeMs": ppo_common::node_fs::mtime_ms(&disc), "md5": opts.disc_md5.as_deref().unwrap_or(LISTED_DISC) }),
            );
            let state = json!({
                "dolphin": { "version": "v1.0.0", "bytes": 13, "url": file_url(&zip_file) },
                "card": { "size": card.len(), "mtimeMs": ppo_common::node_fs::mtime_ms(&card) },
                "discs": discs,
            });
            std::fs::write(join(&[&root, "state.json"]), state.to_string()).unwrap();
        }
        let mut o = BrawlbackOptions::new(&root, Arc::new(|_: &str| {}), Arc::new(|_| {}));
        o.platform = Some("win32".into());
        o.arch = Some("x64".into());
        o.server_url = Some(self.fake.server_url.clone());
        o.fetch = Some(Arc::new(TestFetch::default()));
        o.open_url = Arc::new(|_| Box::pin(async { Ok(()) }));
        let (load, save) = (d.clone(), d.clone());
        o.load_session = Arc::new(move || {
            let session = load.lock().unwrap().session.clone();
            Box::pin(async move { Ok(session) })
        });
        o.save_session = Arc::new(move |session| {
            let mut data = save.lock().unwrap();
            data.session = session.clone();
            data.saved.push(session);
            Box::pin(async { Ok(()) })
        });
        let iso_path = iso.clone();
        o.iso_path = Arc::new(move || Some(iso_path.clone()));
        o.netplay_user_folder = Arc::new(move || netplay_user.clone());
        o.local_card = Arc::new(|| None);
        let on = enabled.clone();
        o.enabled = Arc::new(move || on.load(Ordering::SeqCst));
        o.save_replays = Arc::new(|| true);
        let closing = d.clone();
        o.close_our_game = Arc::new(move |_| {
            closing.lock().unwrap().closed += 1;
            Box::pin(async { Ok(()) })
        });
        o.card = Some(card());
        // Brawlback's queue at once (the head start has its own test).
        o.head_start_ms = Some(0.0);
        // The latest release is the installed one, from a file: nothing here asks GitHub.
        o.release = Some(release("v1.0.0", &zip_file));
        // The stand-in Dolphin of these tests is a text file: it is not asked about tickets.
        o.validate_ticket = Some(Arc::new(|_, _| Box::pin(async { Ok((true, String::new())) })));
        let logs = d.clone();
        o.log = Arc::new(move |message: &str| logs.lock().unwrap().logs.push(message.to_string()));
        let states = d.clone();
        o.on_change = Arc::new(move |state| states.lock().unwrap().states.push(state));
        let starting = d.clone();
        o.start_match = Some(Arc::new(move |run| {
            let (tx, rx) = oneshot::channel::<MatchEnd>();
            let exit = Arc::new(Mutex::new(Some(tx)));
            {
                let mut data = starting.lock().unwrap();
                data.started.push(run.match_found.clone());
                data.games.push(run.game.clone());
                data.delays.push(run.delay);
                data.dolphin = Some(Dolphin { on_status: run.on_status.clone(), match_id: run.match_found.match_id(), sequence: Arc::default(), exit: exit.clone() });
            }
            let done = async move { rx.await.unwrap_or_else(|_| end("error", false, "", None)) }.boxed().shared();
            let stopping = starting.clone();
            let kill = Box::new(move || {
                stopping.lock().unwrap().stopped += 1;
                if let Some(tx) = exit.lock().unwrap().take() {
                    let _ = tx.send(end("stopped", false, "", None));
                }
            });
            let run = MatchRun::from_parts(LaunchTicket(JsObject::new()), kill, done);
            Box::pin(async move { Ok(run) })
        }));
        if let Some(customize) = opts.options {
            customize(&mut o);
        }
        let brawlback = Brawlback::new(o);
        self.players.lock().unwrap().push(brawlback.clone());
        brawlback.load().await;
        Player { brawlback, d, enabled, root, iso }
    }

    /// A second instance on a player's folder.
    fn options_of(&self, who: &Player) -> BrawlbackOptions {
        let mut o = BrawlbackOptions::new(&who.root, Arc::new(|_: &str| {}), Arc::new(|_| {}));
        o.platform = Some("win32".into());
        o.arch = Some("x64".into());
        o.server_url = Some(self.fake.server_url.clone());
        // As in player(): the latest release is the installed one, from a file, so nothing asks GitHub.
        o.fetch = Some(Arc::new(TestFetch::default()));
        o.release = Some(release("v1.0.0", &join(&[&dirname(&who.iso), "Brawlback-Windows.zip"])));
        // As in player(): the stand-in Dolphin is a text file.
        o.validate_ticket = Some(Arc::new(|_, _| Box::pin(async { Ok((true, String::new())) })));
        let d = who.d.clone();
        o.load_session = Arc::new(move || {
            let session = d.lock().unwrap().session.clone();
            Box::pin(async move { Ok(session) })
        });
        o.save_session = Arc::new(|_| Box::pin(async { Ok(()) }));
        let iso = who.iso.clone();
        o.iso_path = Arc::new(move || Some(iso.clone()));
        let dir = self.dir();
        o.netplay_user_folder = Arc::new(move || dir.clone());
        o.card = Some(card());
        o.head_start_ms = Some(0.0);
        o
    }

    /// A player on Brawlback's own client: hosts rooms on the stand-in.
    async fn other_player(&self, number: u32) -> Other {
        let http = NodeHttp::default();
        let api = BrawlbackServerApi::new(&self.fake.server_url, &http, None).unwrap();
        let session = api.create_test_session(f64::from(number), None).await.unwrap();
        let events = Arc::new(Mutex::new(Vec::<Value>::new()));
        let pushed = events.clone();
        let socket = open_web_socket(
            &api.socket_url(&session.token).await.unwrap(),
            WsHandlers { on_message: Arc::new(move |text| pushed.lock().unwrap().push(serde_json::from_str(&text).unwrap())), on_close: Arc::new(|_| {}) },
            None,
        )
        .await
        .unwrap();
        let socket = Arc::new(socket);
        self.others.lock().unwrap().push(socket.clone());
        Other { number, socket }
    }

    async fn host(&self, other: &Other, game: &str, extra: Value) -> String {
        let before = self.fake.lobbies().len();
        let mut message = json!({
            "action": "game_lobby_create",
            "name": format!("Room {}", other.number),
            "game": game,
            "game_name": game,
            "max_players": 2,
            "password": "",
            "input_delay_mode": "safe",
            "frame_boundary": 1,
            "controller_type": "gamecube",
        });
        for (k, v) in extra.as_object().unwrap() {
            message[k] = v.clone();
        }
        other.send(message);
        until(|| self.fake.lobbies().len() == before + 1, "the room to open", WAIT).await;
        self.fake.lobbies()[before]["id"].as_str().unwrap().to_string()
    }
}

struct Other {
    number: u32,
    socket: Arc<WsConnection>,
}

impl Other {
    fn send(&self, message: Value) {
        self.socket.send(&message.to_string());
    }
    fn start(&self) {
        self.send(json!({ "action": "game_lobby_start" }));
    }
    fn leave(&self) {
        self.send(json!({ "action": "game_lobby_leave" }));
    }
}

async fn sleep(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

fn rooms_len(p: &Player) -> Option<usize> {
    p.brawlback.state().rooms.map(|r| r.len())
}

// ---- the cases ----

#[tokio::test]
async fn is_ready_once_signed_in_with_dolphin_the_card_and_a_listed_disc_in_place() {
    again_when_held_up("is_ready_once_signed_in_with_dolphin_the_card_and_a_listed_disc_in_place", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        assert_like!(
            a.state(),
            json!({
                "status": "ready",
                "account": { "id": "test-player-1", "username": "player1", "displayName": "Player 1" },
                "dolphin": { "installed": { "version": "v1.0.0" } },
                "cardReady": true,
                "cardBytes": 0,
                "disc": { "status": "listed", "md5": LISTED_DISC },
                "connection": "off",
                "queue": "idle",
                "match": null,
            })
        );
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn says_what_is_missing_first_thing_first() {
    again_when_held_up("says_what_is_missing_first_thing_first", || async {
        let t = T::new().await;
        assert_eq!(t.player(1, PlayerOpts { signed_in: false, ..Default::default() }).await.brawlback.state().status, BrawlbackStatus::SignedOut);
        assert_like!(
            t.player(2, PlayerOpts { fresh: true, ..Default::default() }).await.state(),
            json!({ "status": "needsDolphin", "cardReady": false, "cardBytes": CARD_DATA.len() })
        );
        let no_card = t.player(3, PlayerOpts::default()).await;
        std::fs::write(join(&[&no_card.root, "sd.raw"]), "changed since it was checked!!").unwrap();
        no_card.brawlback.dispose();
        let zeros = "0".repeat(32);
        assert_like!(
            t.player(4, PlayerOpts { disc_md5: Some(zeros.clone()), ..Default::default() }).await.state(),
            json!({ "status": "discUnlisted", "disc": { "status": "unlisted", "md5": zeros } })
        );
        let off = t.player(5, PlayerOpts::default()).await;
        off.enabled.store(false, Ordering::SeqCst);
        assert_eq!(off.brawlback.state().status, BrawlbackStatus::Off);
        let mac = t
            .player(
                6,
                with(|o| {
                    o.platform = Some("darwin".into());
                    o.arch = Some("arm64".into());
                }),
            )
            .await;
        assert_eq!(mac.brawlback.state().status, BrawlbackStatus::Unsupported);
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn does_not_trust_a_card_that_changed_since_its_check() {
    again_when_held_up("does_not_trust_a_card_that_changed_since_its_check", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        sleep(20).await;
        std::fs::write(join(&[&a.root, "sd.raw"]), CARD_DATA).unwrap();
        let again = Brawlback::new(t.options_of(&a));
        again.load().await;
        assert_eq!(again.state().status, BrawlbackStatus::NeedsCard);
        again.dispose();
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn searches_brawlbacks_queue_while_ours_searches_and_leaves_when_ours_stops() {
    again_when_held_up("searches_brawlbacks_queue_while_ours_searches_and_leaves_when_ours_stops", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        a.searching(OurSearch::Searching);
        until(|| t.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;
        assert_like!(a.state(), json!({ "connection": "online", "queue": "searching", "online": 1 }));
        // Not to be challenged by Brawlback's players: the launcher shows none of that.
        assert_eq!(t.seen(&a).unwrap().availability, "away");
        let join = t.events("queue_join").remove(0);
        let hashes = game_hashes(LAUNCHER, &card().sha256, Some(LISTED_DISC), &[OTHER_LISTED_DISC.to_string(), LISTED_DISC.to_string()]);
        assert_like!(join, json!({ "game": "project-plus", "game_hash": hashes.game_hash, "accepted": 2 }));

        a.searching(OurSearch::Idle);
        until(|| t.seen(&a).is_none(), "the link to close", WAIT).await;
        assert_like!(a.state(), json!({ "connection": "off", "queue": "idle", "online": null }));
        assert!(!t.events("queue_leave").is_empty());
        assert_eq!(a.closed(), 0);
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn gives_our_own_search_a_head_start_before_brawlbacks_queue_is_joined() {
    again_when_held_up("gives_our_own_search_a_head_start_before_brawlbacks_queue_is_joined", || async {
        let t = T::new().await;
        let a = t.player(1, with(|o| o.head_start_ms = Some(400.0))).await;
        a.searching(OurSearch::Searching);
        sleep(200).await;
        // Still ours alone: not even connected to Brawlback's server.
        assert!(t.seen(&a).is_none());
        assert_like!(a.state(), json!({ "connection": "off", "queue": "idle" }));
        until(|| t.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;

        // Ours matched: Brawlback's queue is left.
        a.searching(OurSearch::Playing);
        until(|| t.seen(&a).is_none(), "the link to close", WAIT).await;
        let joins = || t.events("queue_join").len();
        assert_eq!(joins(), 1);
        // The next search has a head start of its own, and one that ends within it never joins.
        a.searching(OurSearch::Searching);
        sleep(200).await;
        a.searching(OurSearch::Idle);
        sleep(400).await;
        assert_eq!(joins(), 1);
        assert!(t.seen(&a).is_none());
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn leaves_brawlbacks_queue_when_our_own_matchmaking_finds_the_match() {
    again_when_held_up("leaves_brawlbacks_queue_when_our_own_matchmaking_finds_the_match", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        a.searching(OurSearch::Searching);
        until(|| t.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;
        a.searching(OurSearch::Playing);
        until(|| t.seen(&a).is_none(), "the link to close", WAIT).await;
        assert_eq!(a.started(), 0);
        assert_eq!(a.closed(), 0);
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn does_not_search_for_a_player_who_is_not_ready_or_turned_it_off() {
    again_when_held_up("does_not_search_for_a_player_who_is_not_ready_or_turned_it_off", || async {
        let t = T::new().await;
        let unlisted = t.player(1, PlayerOpts { disc_md5: Some("0".repeat(32)), ..Default::default() }).await;
        let off = t.player(2, PlayerOpts::default()).await;
        off.enabled.store(false, Ordering::SeqCst);
        unlisted.searching(OurSearch::Searching);
        off.searching(OurSearch::Searching);
        sleep(150).await;
        assert!(t.fake.players().is_empty());
        // Turned on while our search runs: it joins.
        off.enabled.store(true, Ordering::SeqCst);
        off.brawlback.enabled_changed();
        until(|| t.seen_queue(&off).as_deref() == Some("searching"), "the queue join", WAIT).await;
        off.enabled.store(false, Ordering::SeqCst);
        off.brawlback.enabled_changed();
        until(|| t.seen(&off).is_none(), "the link to close", WAIT).await;
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn plays_a_match_brawlback_finds_first_our_game_closes_its_dolphin_starts() {
    again_when_held_up("plays_a_match_brawlback_finds_first_our_game_closes_its_dolphin_starts", || async {
        let t = T::new().await;
        // Different listed discs pair: each accepts the other's hash.
        let a = t.player(1, PlayerOpts::default()).await;
        let b = t.player(2, PlayerOpts { disc_md5: Some(OTHER_LISTED_DISC.into()), ..Default::default() }).await;
        a.searching(OurSearch::Searching);
        b.searching(OurSearch::Searching);
        until(|| a.started() == 1 && b.started() == 1, "both Dolphins to start", WAIT).await;
        // The connection check ran for real, over this computer's own network.
        let results = t.events("match_probe_result");
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|e| e["accepted"] == true && e["ping_ms"].is_number()));

        assert_eq!(a.closed(), 1);
        assert_eq!(b.closed(), 1);
        assert_like!(a.started_at(0), json!({ "game": "project-plus", "frame_boundary": 1, "input_delay_mode": "safe" }));
        let mut seats = vec![a.started_at(0)["seat"].as_f64().unwrap(), b.started_at(0)["seat"].as_f64().unwrap()];
        seats.sort_by(f64::total_cmp);
        assert_eq!(seats, vec![1.0, 2.0]);
        let match_id = a.started_at(0)["match_id"].clone();
        ppo_common::assert_json_eq!(match_id, b.started_at(0)["match_id"]);
        assert_like!(a.state(), json!({ "queue": "idle", "match": { "id": match_id, "opponents": ["Player 2"], "phase": "starting" } }));
        assert!(a.brawlback.in_match());
        // Our game is gone, so our search is: the link stays for the match all the same.
        a.searching(OurSearch::Idle);
        let dolphin = a.dolphin();
        dolphin.status("connecting");
        assert_eq!(a.brawlback.state().r#match.unwrap().phase, MatchPhase::Connecting);
        dolphin.status("synchronizing");
        assert_eq!(a.brawlback.state().r#match.unwrap().phase, MatchPhase::Synchronizing);
        dolphin.status("started");
        assert_eq!(a.brawlback.state().r#match.unwrap().phase, MatchPhase::Playing);
        assert!(t.seen(&a).is_some());

        dolphin.exit(end("closed", true, "", Some(0)));
        until(|| a.brawlback.state().r#match.is_none(), "the match to end", WAIT).await;
        until(|| t.seen(&a).is_none(), "the link to close", WAIT).await;
        assert_like!(a.state(), json!({ "connection": "off", "queue": "idle", "error": null }));
        assert!(!a.brawlback.in_match());
        assert!(t.fake.events().contains(&json!({ "event": "match_ended", "player": "test-player-1", "match": match_id })));
        t.finish().await;
    })
    .await;
}

/// Our game takes a while to close, as the real one does.
#[derive(Default)]
struct SlowClose {
    asked: AtomicU32,
    finish: Mutex<Option<oneshot::Sender<()>>>,
}

impl SlowClose {
    fn close(self: &Arc<Self>) -> CloseOurGame {
        let me = self.clone();
        Arc::new(move |_| {
            me.asked.fetch_add(1, Ordering::SeqCst);
            let (tx, rx) = oneshot::channel();
            *me.finish.lock().unwrap() = Some(tx);
            Box::pin(async move {
                let _ = rx.await;
                Ok(())
            })
        })
    }
    fn asked(&self) -> u32 {
        self.asked.load(Ordering::SeqCst)
    }
    fn finish(&self) {
        if let Some(tx) = self.finish.lock().unwrap().take() {
            let _ = tx.send(());
        }
    }
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn starts_brawlbacks_dolphin_while_our_game_still_closes_unless_the_controller_is_one_our_game_holds() {
    again_when_held_up("starts_brawlbacks_dolphin_while_our_game_still_closes_unless_the_controller_is_one_our_game_holds", || async {
        let t = T::new().await;
        let ours = Arc::new(SlowClose::default());
        let close = ours.close();
        let a = t.player(1, with(move |o| o.close_our_game = close)).await;
        let b = t.player(2, PlayerOpts { disc_md5: Some(OTHER_LISTED_DISC.into()), ..Default::default() }).await;
        // Player 1 plays on a standard controller (shared between programs).
        std::fs::write(t.path(&["p1", "User", "Config", "Dolphin.ini"]), "[Core]\nSIDevice0 = 6\n").unwrap();
        std::fs::write(t.path(&["p1", "User", "Config", "GCPadNew.ini"]), "[GCPad1]\nDevice = XInput/0/Gamepad\n").unwrap();
        a.searching(OurSearch::Searching);
        b.searching(OurSearch::Searching);
        // Player 1's Dolphin starts though our game has not finished closing.
        until(|| a.started() == 1, "player 1's Dolphin to start", WAIT).await;
        assert_eq!(ours.asked(), 1);
        assert!(a.logs().contains(&"Starting Brawlback's Dolphin while our game closes: the controller is shared".to_string()));
        assert_eq!(a.brawlback.state().r#match.unwrap().phase, MatchPhase::Starting);
        ours.finish();

        // Our default, the adapter: Brawlback's Dolphin waits until our game is gone.
        let theirs = Arc::new(SlowClose::default());
        let close = theirs.close();
        let c = t.player(3, PlayerOpts { disc_md5: Some(OTHER_LISTED_DISC.into()), options: Some(Box::new(move |o| o.close_our_game = close)), ..Default::default() }).await;
        let d = t.player(4, PlayerOpts::default()).await;
        c.searching(OurSearch::Searching);
        d.searching(OurSearch::Searching);
        until(|| theirs.asked() == 1 && d.started() == 1, "player 3's game to be asked to close", WAIT).await;
        sleep(200).await;
        assert_eq!(c.started(), 0);
        assert_eq!(c.brawlback.state().r#match.unwrap().phase, MatchPhase::Closing);
        theirs.finish();
        until(|| c.started() == 1, "player 3's Dolphin to start", WAIT).await;
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn says_why_when_brawlbacks_dolphin_fails_before_the_game() {
    again_when_held_up("says_why_when_brawlbacks_dolphin_fails_before_the_game", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        let b = t.player(2, PlayerOpts::default()).await;
        a.searching(OurSearch::Searching);
        b.searching(OurSearch::Searching);
        until(|| a.started() == 1, "Dolphin to start", WAIT).await;
        let dolphin = a.dolphin();
        dolphin.status("connecting");
        dolphin.exit(end("failed", false, "Brawlback rendezvous failed: Timed out waiting for every matched player to open Dolphin", Some(1)));
        until(|| a.brawlback.state().r#match.is_none(), "the match to end", WAIT).await;
        assert!(a.brawlback.state().error.unwrap().contains("Timed out waiting"));
        t.finish().await;
    })
    .await;
}

/// A connection check for real, then `after` with the manager.
fn ping_then(cell: Arc<OnceLock<Brawlback>>, after: fn(&Arc<OnceLock<Brawlback>>)) -> PeerPingFn {
    Arc::new(move |request: PeerPingRequest, signal: AbortSignal| {
        let cell = cell.clone();
        Box::pin(async move {
            let result = run_peer_ping(&request, Some(&signal)).await;
            after(&cell);
            result
        })
    })
}

#[tokio::test]
async fn gives_up_a_brawlback_match_that_arrives_after_ours() {
    again_when_held_up("gives_up_a_brawlback_match_that_arrives_after_ours", || async {
        let t = T::new().await;
        let b = t.player(2, PlayerOpts::default()).await;
        // A's connection check passes; the moment its answer is out, our own matchmaking has matched.
        let cell = Arc::new(OnceLock::<Brawlback>::new());
        let hook = ping_then(cell.clone(), |cell| {
            let cell = cell.clone();
            // As setOurSearch would record it, without its reconcile: the link is still open when the match arrives.
            tokio::spawn(async move { cell.get().unwrap().set_our_search_field(OurSearch::Playing) });
        });
        let a = t.player(1, with(move |o| o.peer_ping = Some(hook))).await;
        let _ = cell.set(a.brawlback.clone());
        a.searching(OurSearch::Searching);
        b.searching(OurSearch::Searching);
        until(|| b.started() == 1, "the other player's Dolphin", WAIT).await;
        until(|| t.seen(&a).is_none(), "the link to close", WAIT).await;
        assert_eq!(a.started(), 0);
        assert_eq!(a.closed(), 0);
        assert!(a.brawlback.state().r#match.is_none());
        assert!(a.logged("came too late"));
        assert!(t.events("match_ended").iter().any(|e| e["player"] == "test-player-1"));
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn declines_a_candidate_when_our_own_search_is_over_by_the_time_the_check_is_done() {
    again_when_held_up("declines_a_candidate_when_our_own_search_is_over_by_the_time_the_check_is_done", || async {
        let t = T::new().await;
        let b = t.player(2, PlayerOpts::default()).await;
        let cell = Arc::new(OnceLock::<Brawlback>::new());
        let hook = ping_then(cell.clone(), |cell| cell.get().unwrap().set_our_search_field(OurSearch::Playing));
        let a = t.player(1, with(move |o| o.peer_ping = Some(hook))).await;
        let _ = cell.set(a.brawlback.clone());
        a.searching(OurSearch::Searching);
        b.searching(OurSearch::Searching);
        until(|| !t.events("match_declined").is_empty(), "the decline", WAIT).await;
        assert_eq!(a.started(), 0);
        assert_eq!(b.started(), 0);
        until(|| t.seen_queue(&b).as_deref() == Some("searching"), "the other player to search on", WAIT).await;
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn plays_with_the_players_delay_and_buffer_frames_as_brawlbacks_client_does() {
    again_when_held_up("plays_with_the_players_delay_and_buffer_frames_as_brawlbacks_client_does", || async {
        let t = T::new().await;
        // Player 1 picked both; player 2 left them to Brawlback's Dolphin.
        let a = t.player(1, with(|o| o.latency = Some(Arc::new(|| BrawlbackLatency { delay: Some(3.0), buffer: Some(7.0), max_ping: 150.0 })))).await;
        let b = t.player(2, PlayerOpts { disc_md5: Some(OTHER_LISTED_DISC.into()), ..Default::default() }).await;
        a.searching(OurSearch::Searching);
        b.searching(OurSearch::Searching);
        until(|| a.started() == 1 && b.started() == 1, "both Dolphins to start", WAIT).await;
        let joins = t.events("queue_join");
        ppo_common::assert_json_eq!(joins.iter().find(|e| e["player"] == "test-player-1").unwrap()["rollback_window_override"], json!(7));
        ppo_common::assert_json_eq!(joins.iter().find(|e| e["player"] == "test-player-2").unwrap()["rollback_window_override"], Value::Null);
        // The buffer is the match's (the server settles one for everyone: it is fingerprinted); the delay each player's.
        ppo_common::assert_json_eq!(a.started_at(0)["rollback_window_override"], json!(7));
        ppo_common::assert_json_eq!(b.started_at(0)["rollback_window_override"], json!(7));
        assert_eq!(a.d.lock().unwrap().delays, vec![Some(3.0)]);
        assert_eq!(b.d.lock().unwrap().delays, vec![None]);
        t.finish().await;
    })
    .await;
}

fn ping_of(ping_ms: f64) -> PeerPingFn {
    Arc::new(move |request: PeerPingRequest, signal: AbortSignal| {
        Box::pin(async move {
            match run_peer_ping(&request, Some(&signal)).await {
                PeerPingResult::Complete { jitter_ms, loss_percent, .. } => PeerPingResult::Complete { ping_ms, jitter_ms, loss_percent },
                other => other,
            }
        })
    })
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn declines_a_candidate_whose_ping_is_above_the_players_max_ping() {
    again_when_held_up("declines_a_candidate_whose_ping_is_above_the_players_max_ping", || async {
        let t = T::new().await;
        let strict = t.player(1, with(|o| o.peer_ping = Some(ping_of(160.0)))).await;
        let other = t.player(2, with(|o| o.peer_ping = Some(ping_of(160.0)))).await;
        strict.searching(OurSearch::Searching);
        other.searching(OurSearch::Searching);
        // Brawlback's default limit (150 ms) for both: 160 ms is too far.
        until(|| !t.events("match_declined").is_empty(), "the decline", WAIT).await;
        assert_eq!(strict.started(), 0);
        assert!(strict.logged("160 ms (limit 150 ms), declined"));
        strict.searching(OurSearch::Idle);
        other.searching(OurSearch::Idle);
        until(|| t.seen(&strict).is_none() && t.seen(&other).is_none(), "both links to close", WAIT).await;

        // Both allow 200 ms: the same connection plays.
        let lenient = |o: &mut BrawlbackOptions| {
            o.peer_ping = Some(ping_of(160.0));
            o.latency = Some(Arc::new(|| BrawlbackLatency { delay: None, buffer: None, max_ping: 200.0 }));
        };
        let a = t.player(3, with(lenient)).await;
        let b = t.player(4, with(lenient)).await;
        a.searching(OurSearch::Searching);
        b.searching(OurSearch::Searching);
        until(|| a.started() == 1 && b.started() == 1, "both Dolphins to start", WAIT).await;
        assert!(a.started_at(0).get("rollback_window_override").is_none());
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn ends_a_match_the_server_cancels_before_the_game_started() {
    again_when_held_up("ends_a_match_the_server_cancels_before_the_game_started", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        let b = t.player(2, PlayerOpts::default()).await;
        a.searching(OurSearch::Searching);
        b.searching(OurSearch::Searching);
        until(|| a.started() == 1, "Dolphin to start", WAIT).await;
        t.fake.cancel_match(a.started_at(0)["match_id"].as_str().unwrap(), Some("The other player left"));
        until(|| a.d.lock().unwrap().stopped == 1, "Dolphin to be ended", WAIT).await;
        until(|| a.brawlback.state().r#match.is_none(), "the match to end", WAIT).await;
        // A game that already runs is not ended by the server's word.
        until(|| b.brawlback.state().r#match.is_none() || b.started() == 1, "b", WAIT).await;
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn signs_out_when_the_server_no_longer_knows_the_session() {
    again_when_held_up("signs_out_when_the_server_no_longer_knows_the_session", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        {
            let mut data = a.d.lock().unwrap();
            let account = data.session.as_ref().unwrap().account.clone();
            data.session = Some(BrawlbackSession { token: "not a session".into(), account });
        }
        let mut o = t.options_of(&a);
        let d = a.d.clone();
        o.save_session = Arc::new(move |session| {
            d.lock().unwrap().session = session;
            Box::pin(async { Ok(()) })
        });
        let again = Brawlback::new(o);
        again.load().await;
        again.set_our_search(OurSearch::Searching);
        until(|| again.state().status == BrawlbackStatus::SignedOut, "the sign-out", WAIT).await;
        assert!(a.d.lock().unwrap().session.is_none());
        assert_eq!(again.state().connection, BrawlbackConnection::Off);
        again.dispose();
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn connects_an_account_then_gets_dolphin_the_card_and_the_disc_by_itself() {
    again_when_held_up("connects_an_account_then_gets_dolphin_the_card_and_the_disc_by_itself", || async {
        let t = T::new().await;
        let zip_file = t.path(&["Brawlback-Windows.zip"]);
        std::fs::write(&zip_file, release_zip()).unwrap();
        let pplus_zip = t.path(&["pplus.zip"]);
        std::fs::write(&pplus_zip, make_zip(&[ZipSource::new("user/Wii/sd.raw", CARD_DATA.to_vec())])).unwrap();
        let a = t
            .player(
                1,
                PlayerOpts {
                    fresh: true,
                    signed_in: false,
                    options: Some(Box::new(move |o| {
                        o.test_player = Some(7.0);
                        o.release = Some(release("v1.0.0", &zip_file));
                        o.pplus_zip_url = Some(file_url(&pplus_zip));
                    })),
                    ..Default::default()
                },
            )
            .await;
        assert_eq!(a.brawlback.state().status, BrawlbackStatus::SignedOut);
        let state = a.brawlback.connect("sign-in").await.unwrap();
        assert_like!(serde_json::to_value(&state.account).unwrap(), json!({ "id": "test-player-7", "displayName": "Player 7" }));
        assert_eq!(a.d.lock().unwrap().saved.last().unwrap().as_ref().unwrap().account.id, "test-player-7");

        // v1.0.0 pairs by the disc's MD5, read by Brawlback's Dolphin, which this test has none of:
        // the set-up gets that far.
        a.brawlback.set_up(false).await;
        let client = join(&[&a.root, "client"]);
        let exists = |parts: &[&str]| std::path::Path::new(&join(&[&[client.as_str()][..], parts].concat())).exists();
        assert_eq!(std::fs::read_to_string(join(&[&client, "Dolphin", EXECUTABLE])).unwrap(), "their dolphin");
        assert!(!exists(&["Dolphin", "Dolphin.pdb"]));
        assert!(!exists(&["Dolphin", "Updater.exe"]));
        assert!(!exists(&["Brawlback Client.exe"]));
        // The other games' configs come along, without their SD cards.
        assert!(exists(&["GameConfigs", "vbrawl", "game.json"]));
        assert!(!exists(&["GameConfigs", "vbrawl", "vBrawl_V4.raw"]));
        assert_eq!(std::fs::read_to_string(join(&[&client, "GameConfigs", "project-plus", "codes.ini"])).unwrap(), CODES);
        assert_eq!(std::fs::read(join(&[&a.root, "sd.raw"])).unwrap(), CARD_DATA);
        assert_like!(
            a.state(),
            json!({
                "status": "needsDisc",
                "dolphin": { "installed": { "version": "v1.0.0" }, "latest": { "version": "v1.0.0" } },
                "cardReady": true,
                "job": null,
            })
        );
        assert!(a.brawlback.state().error.is_some_and(|e| !e.is_empty()));
        // Every step showed as a job on the way.
        assert_eq!(a.job_kinds(), vec!["card", "disc", "dolphin"]);

        a.brawlback.disconnect().await.unwrap();
        assert_like!(a.state(), json!({ "status": "signedOut", "account": null }));
        assert!(a.d.lock().unwrap().session.is_none());
        // What was downloaded stays until Remove.
        assert!(exists(&["Dolphin", EXECUTABLE]));
        a.brawlback.remove().await.unwrap();
        assert!(!std::path::Path::new(&a.root).exists());
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn takes_the_card_from_the_one_on_this_pc_when_that_is_the_releases() {
    again_when_held_up("takes_the_card_from_the_one_on_this_pc_when_that_is_the_releases", || async {
        let t = T::new().await;
        let zip_file = t.path(&["Brawlback-Windows.zip"]);
        std::fs::write(&zip_file, release_zip()).unwrap();
        let local = t.path(&["installed-sd.raw"]);
        std::fs::write(&local, CARD_DATA).unwrap();
        let missing = t.path(&["missing.zip"]);
        let a = t
            .player(
                1,
                PlayerOpts {
                    fresh: true,
                    options: Some(Box::new(move |o| {
                        o.release = Some(release("v9.9.9", &zip_file));
                        o.local_card = Arc::new(move || Some(local.clone()));
                        // No Project+ download may be needed.
                        o.pplus_zip_url = Some(file_url(&missing));
                    })),
                    ..Default::default()
                },
            )
            .await;
        a.brawlback.set_up(false).await;
        assert_eq!(std::fs::read(join(&[&a.root, "sd.raw"])).unwrap(), CARD_DATA);
        assert!(a.brawlback.state().card_ready);
        let mut phases: Vec<String> = Vec::new();
        for s in &a.d.lock().unwrap().states {
            if let Some(job) = s.job.as_ref().filter(|j| j.kind == JobKind::Card) {
                let phase = serde_json::to_value(job.phase).unwrap().as_str().unwrap().to_string();
                if !phases.contains(&phase) {
                    phases.push(phase);
                }
            }
        }
        phases.sort();
        assert_eq!(phases, vec!["copy", "verify"]);
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn cancels_the_sign_in_pages_wait() {
    again_when_held_up("cancels_the_sign_in_pages_wait", || async {
        let t = T::new().await;
        let a = t
            .player(
                1,
                PlayerOpts {
                    signed_in: false,
                    options: Some(Box::new(|o| {
                        o.sign_in = Some(Arc::new(|opts| {
                            Box::pin(async move {
                                if let Some(signal) = opts.signal {
                                    signal.cancelled().await;
                                } else {
                                    std::future::pending::<()>().await;
                                }
                                // `new (class extends Error {})("Cancelled")`: not the sign-in's own SignInCancelled.
                                Err(ppo_brawlback::auth::SignInError::Failed("Cancelled".into()))
                            })
                        }));
                    })),
                    ..Default::default()
                },
            )
            .await;
        let brawlback = a.brawlback.clone();
        let connecting = tokio::spawn(async move { brawlback.connect("sign-in").await });
        until(|| a.brawlback.state().status == BrawlbackStatus::SigningIn, "the sign-in to start", WAIT).await;
        a.brawlback.cancel_connect();
        assert!(connecting.await.unwrap().is_err());
        assert_eq!(a.brawlback.state().status, BrawlbackStatus::SignedOut);
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn signs_in_on_the_latest_releases_server_when_no_release_is_installed_yet() {
    again_when_held_up("signs_in_on_the_latest_releases_server_when_no_release_is_installed_yet", || async {
        let t = T::new().await;
        // Brawlback v1.0.3 moved its server; a launcher with nothing installed signed in on the old one.
        let zip_file = t.path(&["Brawlback-Windows.zip"]);
        std::fs::write(&zip_file, release_zip()).unwrap();
        let pplus_zip = t.path(&["pplus.zip"]);
        std::fs::write(&pplus_zip, make_zip(&[ZipSource::new("user/Wii/sd.raw", CARD_DATA.to_vec())])).unwrap();
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let server_url = t.fake.server_url.clone();
        let asking = asked.clone();
        let a = t
            .player(
                1,
                PlayerOpts {
                    fresh: true,
                    signed_in: false,
                    options: Some(Box::new(move |o| {
                        // No fixed server: only the release's own settings lead to the stand-in.
                        o.server_url = None;
                        o.test_player = Some(7.0);
                        o.release = Some(release("v1.0.3", &zip_file));
                        o.release_settings = Some(Arc::new(move |version, _| {
                            asking.lock().unwrap().push(version);
                            let server_url = server_url.clone();
                            Box::pin(async move { ReleaseSettings { server_url: Some(server_url), workos_client_id: None, card: None } })
                        }));
                        o.pplus_zip_url = Some(file_url(&pplus_zip));
                    })),
                    ..Default::default()
                },
            )
            .await;
        let state = a.brawlback.connect("sign-in").await.unwrap();
        assert_eq!(state.account.unwrap().id, "test-player-7");
        assert_eq!(*asked.lock().unwrap(), vec!["v1.0.3"]);
        assert!(a.logged("the latest release v1.0.3 has server"));
        // The install that follows reads the same release's settings for itself.
        a.brawlback.set_up(false).await;
        assert_eq!(*asked.lock().unwrap(), vec!["v1.0.3", "v1.0.3"]);
        assert_eq!(a.brawlback.state().account.unwrap().id, "test-player-7");
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn names_a_test_player_after_stagings_account_again_after_a_disconnect() {
    again_when_held_up("names_a_test_player_after_stagings_account_again_after_a_disconnect", || async {
        let t = T::new().await;
        let a = t
            .player(
                1,
                PlayerOpts {
                    fresh: true,
                    signed_in: false,
                    options: Some(Box::new(|o| {
                        o.test_player = Some(3.0);
                        o.test_name = Some("Red".into());
                    })),
                    ..Default::default()
                },
            )
            .await;
        let account = a.brawlback.connect("sign-in").await.unwrap().account.unwrap();
        assert_eq!((account.id.as_str(), account.display_name.as_str()), ("test-player-3", "Red"));
        a.brawlback.disconnect().await.unwrap();
        assert_eq!(a.brawlback.state().status, BrawlbackStatus::SignedOut);
        let account = a.brawlback.connect("sign-in").await.unwrap().account.unwrap();
        assert_eq!((account.id.as_str(), account.display_name.as_str()), ("test-player-3", "Red"));
        t.finish().await;
    })
    .await;
}

// ---- rooms ----

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn lists_brawlbacks_rooms_while_a_page_shows_them_and_says_which_it_can_play() {
    again_when_held_up("lists_brawlbacks_rooms_while_a_page_shows_them_and_says_which_it_can_play", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        let host = t.other_player(2).await;
        let other = t.other_player(3).await;
        let third = t.other_player(4).await;
        t.host(&host, "project-plus", json!({ "name": "P+ friendlies" })).await;
        t.host(&other, "brawl", json!({ "name": "vanilla", "password": "secret", "max_players": 4 })).await;
        t.host(&third, "dolphin:GALE01:2:0:0:1:1", json!({ "game_name": "Super Smash Bros. Melee" })).await;
        assert!(a.brawlback.state().rooms.is_none());
        assert!(t.seen(&a).is_none());

        a.brawlback.watch_rooms(true);
        until(|| rooms_len(&a) == Some(3), "the list", WAIT).await;
        assert_like!(
            a.state()["rooms"].clone(),
            json!([
                { "name": "P+ friendlies", "game": "project-plus", "gameName": "Project+", "players": 1, "maxPlayers": 2, "locked": false, "playable": "yes" },
                // Vanilla Brawl's SD card comes with the join.
                { "name": "vanilla", "gameName": "Super Smash Bros. Brawl", "maxPlayers": 4, "locked": true, "playable": "download" },
                // A disc the launcher has no way to start: named as its host's client named it.
                { "gameName": "Super Smash Bros. Melee", "playable": "no" },
            ])
        );
        // Listed as online there only for this, and not to be challenged.
        assert_eq!(t.seen(&a).unwrap().availability, "away");
        assert_eq!(a.brawlback.state().connection, BrawlbackConnection::Online);

        // A room that closes leaves the list at the next look.
        third.leave();
        until(|| rooms_len(&a) == Some(2), "the list to follow", WAIT).await;
        // The next look finds the same rooms: nothing goes to the page.
        let states = a.d.lock().unwrap().states.len();
        sleep(5500).await;
        assert_eq!(a.d.lock().unwrap().states.len(), states);

        a.brawlback.watch_rooms(false);
        until(|| t.seen(&a).is_none(), "the link to close", WAIT).await;
        assert_like!(a.state(), json!({ "rooms": null, "connection": "off" }));
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn lists_rooms_for_a_player_who_has_not_set_up_as_not_playable_yet() {
    again_when_held_up("lists_rooms_for_a_player_who_has_not_set_up_as_not_playable_yet", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts { fresh: true, ..Default::default() }).await;
        let host = t.other_player(2).await;
        t.host(&host, "project-plus", json!({})).await;
        a.brawlback.watch_rooms(true);
        until(|| rooms_len(&a) == Some(1), "the list", WAIT).await;
        let room = a.brawlback.state().rooms.unwrap().remove(0);
        assert_eq!(room.playable, BrawlbackRoomPlayable::SetUp);
        let err = a.brawlback.join_room(&room.id, "").await.unwrap_err();
        assert!(err.message().contains("not set up"), "{err}");
        // Signed out: nothing is listed and nothing connects.
        let b = t.player(5, PlayerOpts { signed_in: false, ..Default::default() }).await;
        b.brawlback.watch_rooms(true);
        sleep(150).await;
        assert!(b.brawlback.state().rooms.is_none());
        assert!(!t.fake.players().iter().any(|p| p.id == "test-player-5"));
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn joins_a_room_and_plays_when_its_host_starts_our_game_closes_brawlbacks_dolphin_starts() {
    again_when_held_up("joins_a_room_and_plays_when_its_host_starts_our_game_closes_brawlbacks_dolphin_starts", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        let host = t.other_player(2).await;
        let id = t.host(&host, "project-plus", json!({ "name": "P+ friendlies" })).await;
        a.brawlback.watch_rooms(true);
        until(|| rooms_len(&a) == Some(1), "the list", WAIT).await;
        a.brawlback.join_room(&id, "").await.unwrap();
        assert_like!(
            a.state()["room"].clone(),
            json!({
                "id": id,
                "name": "P+ friendlies",
                "gameName": "Project+",
                "players": 2,
                "members": [
                    { "id": "test-player-2", "name": "Player 2", "host": true, "me": false },
                    { "id": "test-player-1", "name": "Player 1", "host": false, "me": true },
                ],
            })
        );
        // One room at a time.
        assert!(a.brawlback.join_room(&id, "").await.unwrap_err().message().contains("Already"));

        host.start();
        until(|| a.started() == 1, "Brawlback's Dolphin to start", WAIT).await;
        assert_eq!(a.closed(), 1);
        assert_like!(a.started_at(0), json!({ "game": "project-plus", "seat": 2 }));
        let game = a.d.lock().unwrap().games[0].clone().unwrap();
        assert_eq!(game.ticket.game_id, "ID-Project+ Netplay Launcher");
        assert_eq!(game.ticket.replay_name, "Project+");
        assert_eq!(game.ticket.card_bytes, Some(CARD_DATA.len() as f64));
        assert_eq!(game.ticket.card_sha256, Some(card().sha256));
        assert_eq!(game.card, join(&[&a.root, "sd.raw"]));
        assert_eq!(game.nand, join(&[&a.root, "nand"]));
        assert_like!(a.state(), json!({ "room": null, "match": { "opponents": ["Player 2"] } }));
        let dolphin = a.dolphin();
        dolphin.status("started");
        dolphin.exit(end("closed", true, "", Some(0)));
        until(|| a.brawlback.state().r#match.is_none(), "the match to end", WAIT).await;
        // The page still lists the rooms: the link stays for that.
        assert!(t.seen(&a).is_some());
        assert_eq!(a.brawlback.state().connection, BrawlbackConnection::Online);
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn plays_a_rooms_match_whatever_the_unranked_switch_says_and_with_our_own_search_over() {
    again_when_held_up("plays_a_rooms_match_whatever_the_unranked_switch_says_and_with_our_own_search_over", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        a.enabled.store(false, Ordering::SeqCst);
        let host = t.other_player(2).await;
        let id = t.host(&host, "project-plus", json!({})).await;
        a.brawlback.watch_rooms(true);
        until(|| rooms_len(&a) == Some(1), "the list", WAIT).await;
        a.brawlback.join_room(&id, "").await.unwrap();
        a.brawlback.watch_rooms(false);
        // In a room: the link stays without the page.
        sleep(100).await;
        assert!(t.seen(&a).is_some());
        host.start();
        until(|| a.started() == 1, "Brawlback's Dolphin to start", WAIT).await;
        a.dolphin().exit(end("closed", true, "", Some(0)));
        until(|| t.seen(&a).is_none(), "the link to close", WAIT).await;
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn shows_the_servers_reason_when_a_join_is_refused() {
    again_when_held_up("shows_the_servers_reason_when_a_join_is_refused", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        let host = t.other_player(2).await;
        let full = t.other_player(3).await;
        let locked = t.host(&host, "project-plus", json!({ "password": "secret" })).await;
        a.brawlback.watch_rooms(true);
        until(|| rooms_len(&a) == Some(1), "the list", WAIT).await;
        assert_eq!(a.brawlback.join_room(&locked, "wrong").await.unwrap_err().message(), "Incorrect lobby password");
        assert_like!(a.state(), json!({ "room": null, "error": null }));
        full.send(json!({ "action": "game_lobby_join", "lobby_id": locked, "password": "secret", "input_delay_mode": "safe", "frame_boundary": 1 }));
        until(|| t.fake.lobbies()[0]["players"] == 2, "the room to fill", WAIT).await;
        assert_eq!(a.brawlback.join_room(&locked, "secret").await.unwrap_err().message(), "Lobby is full");
        assert!(a.brawlback.join_room("no-such-room", "").await.unwrap_err().message().contains("gone"));
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn leaves_a_room_and_is_put_out_of_one_its_host_closes() {
    again_when_held_up("leaves_a_room_and_is_put_out_of_one_its_host_closes", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        let host = t.other_player(2).await;
        let id = t.host(&host, "project-plus", json!({})).await;
        a.brawlback.watch_rooms(true);
        until(|| rooms_len(&a) == Some(1), "the list", WAIT).await;
        a.brawlback.join_room(&id, "").await.unwrap();
        a.brawlback.leave_room();
        assert!(a.brawlback.state().room.is_none());
        until(|| t.fake.lobbies()[0]["players"] == 1, "the server to know", WAIT).await;

        a.brawlback.join_room(&id, "").await.unwrap();
        host.leave();
        until(|| a.brawlback.state().room.is_none(), "the room to close", WAIT).await;
        assert_eq!(a.brawlback.state().error.as_deref(), Some("The host closed the lobby"));
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn gets_vanilla_brawls_sd_card_when_a_room_needs_it_then_joins() {
    again_when_held_up("gets_vanilla_brawls_sd_card_when_a_room_needs_it_then_joins", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        let host = t.other_player(2).await;
        let id = t.host(&host, "brawl", json!({})).await;
        a.brawlback.watch_rooms(true);
        until(|| rooms_len(&a) == Some(1), "the list", WAIT).await;
        assert_eq!(a.brawlback.state().rooms.unwrap()[0].playable, BrawlbackRoomPlayable::Download);
        a.brawlback.join_room(&id, "").await.unwrap();
        let card_file = join(&[&a.root, "client", "GameConfigs", "vbrawl", "vBrawl_V4.raw"]);
        assert_eq!(std::fs::read(&card_file).unwrap(), VBRAWL_CARD);
        assert!(a.job_kinds().contains(&"game".to_string()));
        assert_like!(a.state(), json!({ "job": null, "room": { "gameName": "Super Smash Bros. Brawl", "playable": "yes" } }));

        host.start();
        until(|| a.started() == 1, "Brawlback's Dolphin to start", WAIT).await;
        assert_eq!(a.started_at(0)["game"], "brawl");
        let game = a.d.lock().unwrap().games[0].clone().unwrap();
        assert_eq!(
            game,
            MatchGame {
                // Not Project+'s card: its size is what the players share, no exact image.
                ticket: ppo_brawlback::protocol::TicketGame {
                    game_id: "ID-vBrawl Netplay Launcher".into(),
                    replay_name: "Brawl".into(),
                    card_bytes: Some(VBRAWL_CARD.len() as f64),
                    card_sha256: None,
                },
                launcher: join(&[&a.root, "client", "Dolphin", "User", "Launcher", "vBrawl Netplay Launcher.dol"]),
                card: card_file,
                gecko_codes_file: join(&[&a.root, "client", "GameConfigs", "vbrawl", "codes.ini"]),
                nand: join(&[&a.root, "client", "GameConfigs", "vbrawl", "nand"]),
            }
        );
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn takes_a_room_games_sd_card_from_v1_0_0s_zip_when_the_installed_release_has_none_v1_0_1s() {
    again_when_held_up("takes_a_room_games_sd_card_from_v1_0_0s_zip_when_the_installed_release_has_none_v1_0_1s", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        std::fs::write(t.path(&["p1", "Brawlback-Windows.zip"]), make_zip(&[ZipSource::new("Brawlback Client/GameConfigs/vbrawl/game.json", vbrawl_config().into_bytes())])).unwrap();
        let earlier = t.path(&["earlier.zip"]);
        std::fs::write(&earlier, release_zip()).unwrap();
        let game = a.brawlback.files().read_games().await.into_iter().find(|(k, _)| k == "brawl").unwrap().1;
        let card_file = join(&[&game.folder, "vBrawl_V4.raw"]);
        let fetch = TestFetch::default();
        let err = ensure_game_card(a.brawlback.files(), &game, Some(&fetch), None, None, Some(&[][..])).await.unwrap_err();
        assert_eq!(err.message, "Brawlback's release has no vBrawl_V4.raw for Super Smash Bros. Brawl");
        ensure_game_card(a.brawlback.files(), &game, Some(&fetch), None, None, Some(&[file_url(&earlier)][..])).await.unwrap();
        assert_eq!(std::fs::read(&card_file).unwrap(), VBRAWL_CARD);
        // Once there, it stays in use though no release has it.
        ensure_game_card(a.brawlback.files(), &game, Some(&fetch), None, None, Some(&[][..])).await.unwrap();
        assert_eq!(std::fs::read(&card_file).unwrap(), VBRAWL_CARD);
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn keeps_the_link_for_the_room_list_when_our_search_ends_and_only_leaves_the_queue() {
    again_when_held_up("keeps_the_link_for_the_room_list_when_our_search_ends_and_only_leaves_the_queue", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        a.brawlback.watch_rooms(true);
        a.searching(OurSearch::Searching);
        until(|| t.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;
        a.searching(OurSearch::Idle);
        until(|| t.seen_queue(&a).as_deref() == Some("idle"), "the queue leave", WAIT).await;
        assert_like!(a.state(), json!({ "connection": "online", "queue": "idle", "rooms": [] }));
        a.brawlback.watch_rooms(false);
        until(|| t.seen(&a).is_none(), "the link to close", WAIT).await;
        t.finish().await;
    })
    .await;
}

// ---- Brawlback's own updates ----

/// GitHub as the launcher asks it: the latest release (a zip on this computer).
fn github(version: &str, zip: &str) -> TestFetch {
    TestFetch { latest: Some((version.into(), zip.into(), HashMap::new())), ..Default::default() }
}

#[tokio::test]
async fn looks_for_a_newer_brawlback_release_before_a_search_installs_it_then_searches() {
    again_when_held_up("looks_for_a_newer_brawlback_release_before_a_search_installs_it_then_searches", || async {
        let t = T::new().await;
        let newer = t.path(&["v2.zip"]);
        std::fs::write(&newer, newer_zip()).unwrap();
        let hub = github("v2.0.0", &newer);
        let now = Arc::new(Mutex::new(1_000_000.0));
        let (fetch, clock) = (hub.clone(), now.clone());
        // No fixed release for this player: GitHub (the stand-in above) says what the latest is.
        let a = t
            .player(
                1,
                with(move |o| {
                    o.release = None;
                    o.fetch = Some(Arc::new(fetch));
                    o.now = Some(Arc::new(move || *clock.lock().unwrap()));
                }),
            )
            .await;
        a.searching(OurSearch::Searching);
        until(|| t.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;
        assert_eq!(hub.latest_asked(), 1);
        assert_like!(a.state()["dolphin"].clone(), json!({ "installed": { "version": "v2.0.0" }, "latest": { "version": "v2.0.0" } }));
        assert_eq!(std::fs::read_to_string(join(&[&a.root, "client", "Dolphin", EXECUTABLE])).unwrap(), "their dolphin, version two");
        // The update came before the queue: nobody searched on the old Dolphin.
        let logs = a.logs();
        let installed = logs.iter().position(|l| l.contains("v2.0.0 is installed")).expect("the install's line");
        let joined = logs.iter().position(|l| l.contains("Searching Brawlback's queue")).expect("the join's line");
        assert!(joined > installed);

        // A search right after another (within the minute a look counts for) does not ask again; every later one does.
        a.searching(OurSearch::Idle);
        until(|| t.seen(&a).is_none(), "the link to close", WAIT).await;
        *now.lock().unwrap() += 30_000.0;
        a.searching(OurSearch::Searching);
        until(|| t.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;
        assert_eq!(hub.latest_asked(), 1);
        a.searching(OurSearch::Idle);
        until(|| t.seen(&a).is_none(), "the link to close", WAIT).await;
        *now.lock().unwrap() += 61_000.0;
        a.searching(OurSearch::Searching);
        until(|| t.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;
        assert_eq!(hub.latest_asked(), 2);
        // A long search is not taken out of the queue to look again.
        *now.lock().unwrap() += 10.0 * 60_000.0;
        a.brawlback.enabled_changed();
        sleep(100).await;
        assert_eq!(t.seen_queue(&a).as_deref(), Some("searching"));
        assert_eq!(hub.latest_asked(), 2);
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn does_not_search_brawlback_while_its_latest_release_cant_be_looked_up_and_does_once_it_can() {
    again_when_held_up("does_not_search_brawlback_while_its_latest_release_cant_be_looked_up_and_does_once_it_can", || async {
        let t = T::new().await;
        let down = Arc::new(AtomicBool::new(true));
        let hub = TestFetch { down: Some(down.clone()), ..github("v1.0.0", &t.path(&["p1", "Brawlback-Windows.zip"])) };
        let now = Arc::new(Mutex::new(1_000_000.0));
        let (fetch, clock) = (hub.clone(), now.clone());
        let a = t
            .player(
                1,
                with(move |o| {
                    o.release = None;
                    o.fetch = Some(Arc::new(fetch));
                    o.now = Some(Arc::new(move || *clock.lock().unwrap()));
                }),
            )
            .await;
        assert_eq!(a.brawlback.state().status, BrawlbackStatus::Ready);
        a.searching(OurSearch::Searching);
        sleep(300).await;
        // Ours searches on; Brawlback's queue was never joined, and nothing is shown as broken.
        assert_eq!(t.seen_queue(&a).unwrap_or_else(|| "idle".into()), "idle");
        assert!(t.events("queue_join").is_empty());
        assert_like!(a.state(), json!({ "status": "ready", "queue": "idle" }));
        assert!(a.logged("ENOTFOUND"));
        // The same search, a little later, with GitHub back: it looks again and joins.
        down.store(false, Ordering::SeqCst);
        *now.lock().unwrap() += 16_000.0;
        a.searching(OurSearch::Idle);
        a.searching(OurSearch::Searching);
        until(|| t.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;
        assert_eq!(hub.latest_asked(), 1);
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn shows_an_update_of_an_installed_brawlback_as_an_update_and_joins_a_room_only_after_it() {
    again_when_held_up("shows_an_update_of_an_installed_brawlback_as_an_update_and_joins_a_room_only_after_it", || async {
        let t = T::new().await;
        let newer = t.path(&["v2.zip"]);
        std::fs::write(&newer, newer_zip()).unwrap();
        let down = Arc::new(AtomicBool::new(true));
        let hub = TestFetch { down: Some(down.clone()), ..github("v2.0.0", &newer) };
        let fetch = hub.clone();
        let a = t
            .player(
                1,
                with(move |o| {
                    o.release = None;
                    o.fetch = Some(Arc::new(fetch));
                }),
            )
            .await;
        let host = t.other_player(2).await;
        let id = t.host(&host, "project-plus", json!({})).await;
        a.brawlback.watch_rooms(true);
        until(|| rooms_len(&a) == Some(1), "the list", WAIT).await;
        // No look at the latest release, no room.
        assert_eq!(a.brawlback.join_room(&id, "").await.unwrap_err().message(), "Could not check for a Brawlback update.");
        assert!(a.brawlback.state().room.is_none());
        down.store(false, Ordering::SeqCst);
        a.d.lock().unwrap().states.clear();
        a.brawlback.join_room(&id, "").await.unwrap();
        assert_eq!(a.state()["dolphin"]["installed"]["version"], "v2.0.0");
        assert_eq!(a.brawlback.state().room.unwrap().room.id, id);
        // The download showed as an update, never as the set-up's first download.
        let jobs = a.job_kinds();
        assert!(jobs.contains(&"update".to_string()));
        assert!(!jobs.contains(&"dolphin".to_string()));
        assert!(a.logs().contains(&"Updating Brawlback's Dolphin from v1.0.0 to v2.0.0".to_string()));
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn plays_brawlbacks_match_with_the_players_own_controller_mapping_and_name_tag() {
    again_when_held_up("plays_brawlbacks_match_with_the_players_own_controller_mapping_and_name_tag", || async {
        let t = T::new().await;
        let a = t.player(1, PlayerOpts::default()).await;
        let b = t.player(2, PlayerOpts { disc_md5: Some(OTHER_LISTED_DISC.into()), ..Default::default() }).await;
        // Player 1 plays ours on port 2 (an Xbox controller; port 1 is left on our default, the adapter) with the tag
        // NoTap; player 2 never set anything up.
        let ours = t.path(&["p1", "User"]);
        std::fs::write(join(&[&ours, "Config", "Dolphin.ini"]), "[Core]\nSIDevice1 = 6\n[DSP]\nVolume = 40\n").unwrap();
        std::fs::write(join(&[&ours, "Config", "GCPadNew.ini"]), "[GCPad2]\nDevice = XInput/0/Gamepad\nButtons/A = `Button A`\n").unwrap();
        std::fs::create_dir_all(join(&[&ours, "Online", "css-picks"])).unwrap();
        std::fs::write(join(&[&ours, "Online", "css-picks", "2.ini"]), "[Pick]\n").unwrap();
        std::fs::write(join(&[&ours, "Online", "last-tag.json"]), json!({ "tag": "ＮｏＴａｐ" }).to_string()).unwrap();
        let save = join(&[&ours, "Wii", "title", "00010000", "52534245", "data"]);
        std::fs::create_dir_all(&save).unwrap();
        std::fs::write(join(&[&save, "autosv0.bin"]), save_with_tags(&[TagSpec::named("Ｏｔｈｅｒ"), TagSpec::named("ＮｏＴａｐ")], 0)).unwrap();

        a.searching(OurSearch::Searching);
        b.searching(OurSearch::Searching);
        until(|| a.started() == 1 && b.started() == 1, "both Dolphins to start", WAIT).await;
        // Both players' tickets carry player 1's tag and its controls; player 2 has none.
        for found in [a.started_at(0), b.started_at(0)] {
            let players = found["players"].as_array().unwrap();
            let one = players.iter().find(|p| p["player_id"] == "test-player-1").unwrap();
            assert_eq!(one["controller_type"], "gamecube");
            assert_eq!(one["controller_tag"], "ＮｏＴａｐ");
            let profile = one["controller_profile"].as_str().unwrap();
            assert!(
                profile.len() == 26 + 66 && profile.starts_with("000303040a0b0c000105020270") && profile[26..].bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
                "{profile}"
            );
            let two = players.iter().find(|p| p["player_id"] == "test-player-2").unwrap();
            assert_like!(two.clone(), json!({ "controller_type": "gamecube", "controller_tag": "", "controller_profile": "" }));
        }
        // Brawlback's Dolphin reads port 1 only: player 1's port 2 is its port 1, with its mapping.
        let theirs = |who: &Player, file: &str| std::fs::read_to_string(join(&[&who.brawlback.files().user(), "Config", file])).unwrap();
        let dolphin_ini = theirs(&a, "Dolphin.ini");
        assert_eq!(read_ini_value(&dolphin_ini, "Core", "SIDevice0").as_deref(), Some("6"));
        assert_eq!(read_ini_value(&dolphin_ini, "Core", "SIDevice1").as_deref(), Some("0"));
        assert_eq!(read_ini_value(&dolphin_ini, "DSP", "Volume").as_deref(), Some("40"));
        assert_eq!(read_ini_value(&theirs(&a, "GCPadNew.ini"), "GCPad1", "Device").as_deref(), Some("XInput/0/Gamepad"));
        assert!(a.logs().contains(&"Controls: GameCube port 2 (XInput/0/Gamepad) as Brawlback's port 1".to_string()));
        // Nothing set up: our Dolphin's default (the adapter on port 1), written out for Brawlback's.
        assert_eq!(read_ini_value(&theirs(&b, "Dolphin.ini"), "Core", "SIDevice0").as_deref(), Some("12"));
        assert!(b.logs().contains(&"Controls: GameCube port 1 (the adapter) as Brawlback's port 1".to_string()));
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn turns_crossplay_off_with_dolphins_reason_when_an_updates_dolphin_refuses_this_launchers_tickets() {
    again_when_held_up("turns_crossplay_off_with_dolphins_reason_when_an_updates_dolphin_refuses_this_launchers_tickets", || async {
        let t = T::new().await;
        let takes = Arc::new(AtomicBool::new(false));
        let launcher_version = Arc::new(Mutex::new("0.3.0".to_string()));
        let zip_file = t.path(&["Brawlback-Windows.zip"]);
        std::fs::write(&zip_file, release_zip()).unwrap();
        let options = {
            let (takes, launcher_version, zip_file) = (takes.clone(), launcher_version.clone(), zip_file.clone());
            move |o: &mut BrawlbackOptions| {
                o.release = Some(release("v1.0.0", &zip_file));
                o.launcher_version = Some(launcher_version.lock().unwrap().clone());
                let takes = takes.clone();
                o.validate_ticket = Some(Arc::new(move |_, ticket: LaunchTicket| {
                    assert!(like(&ticket.to_json(), &json!({ "schema_version": 1, "mode": "netplay", "game": "project-plus" })), "{:#}", ticket.to_json());
                    let ok = takes.load(Ordering::SeqCst);
                    Box::pin(async move { Ok(if ok { (true, String::new()) } else { (false, "Unknown managed launch field 'x'".to_string()) }) })
                }));
            }
        };
        let a = t.player(1, with(options.clone())).await;
        a.brawlback.set_up(true).await;
        assert_like!(a.state(), json!({ "status": "outdated", "error": "Unknown managed launch field 'x'" }));
        a.searching(OurSearch::Searching);
        sleep(150).await;
        assert!(t.fake.players().is_empty());
        // Retry asks nothing new of the same Dolphin, and its words stay.
        a.brawlback.set_up(true).await;
        assert_like!(a.state(), json!({ "status": "outdated", "error": "Unknown managed launch field 'x'" }));
        // Its rooms can be looked at, not joined.
        let host = t.other_player(2).await;
        let id = t.host(&host, "project-plus", json!({})).await;
        a.brawlback.watch_rooms(true);
        until(|| rooms_len(&a) == Some(1), "the list", WAIT).await;
        assert_eq!(a.brawlback.state().rooms.unwrap()[0].playable, BrawlbackRoomPlayable::SetUp);
        assert!(a.brawlback.join_room(&id, "").await.unwrap_err().message().contains("not set up"));
        a.brawlback.dispose();

        // The answer is kept: the next start does not ask the same Dolphin again with the same launcher.
        takes.store(true, Ordering::SeqCst);
        let mut o = t.options_of(&a);
        options(&mut o);
        let again = Brawlback::new(o);
        again.set_up(true).await;
        assert_eq!(again.state().status, BrawlbackStatus::Outdated);
        again.dispose();

        // A launcher update asks again.
        *launcher_version.lock().unwrap() = "0.3.1".into();
        let mut o = t.options_of(&a);
        options(&mut o);
        let updated = Brawlback::new(o);
        updated.set_up(true).await;
        assert_eq!(updated.state().status, BrawlbackStatus::Ready);
        updated.dispose();
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn follows_a_release_that_requires_another_project_card() {
    again_when_held_up("follows_a_release_that_requires_another_project_card", || async {
        let t = T::new().await;
        let zip_file = t.path(&["Brawlback-Windows.zip"]);
        std::fs::write(&zip_file, release_zip()).unwrap();
        let next_card: &[u8] = b"the card of Project+'s next release";
        let next = CardImage2 { bytes: next_card.len() as f64, sha256: sha256_hex(next_card) };
        let latest_card = t.path(&["latest-sd.raw"]);
        std::fs::write(&latest_card, next_card).unwrap();
        let no_such = t.path(&["no-such.zip"]);
        let wanted = next.clone();
        let a = t
            .player(
                1,
                with(move |o| {
                    // No fixed card: the release's own requirement decides.
                    o.card = None;
                    o.release = Some(release("v1.1.0", &zip_file));
                    o.release_settings = Some(Arc::new(move |version, _| {
                        assert_eq!(version, "v1.1.0");
                        let card = wanted.clone();
                        Box::pin(async move { ReleaseSettings { server_url: None, workos_client_id: None, card: Some(card) } })
                    }));
                    // Project+'s pinned release has the old card; its current one is the new.
                    o.pplus_zip_url = Some(file_url(&no_such));
                    o.fetch = Some(Arc::new(TestFetch { pplus_card: Some(latest_card), ..Default::default() }));
                }),
            )
            .await;
        a.brawlback.set_up(true).await;
        assert_eq!(std::fs::read(join(&[&a.root, "sd.raw"])).unwrap(), next_card);
        assert_like!(a.state(), json!({ "status": "ready", "cardReady": true }));
        assert!(a.logged("requires another Project+ card"));
        // The queue's game hash is salted with the card the release requires.
        a.searching(OurSearch::Searching);
        until(|| t.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;
        let join = t.events("queue_join").remove(0);
        ppo_common::assert_json_eq!(join["game_hash"], json!(game_hashes(LAUNCHER, &next.sha256, None, &[]).game_hash));
        t.finish().await;
    })
    .await;
}

#[tokio::test]
async fn since_v1_0_1_pairs_any_disc_by_the_launcher_and_its_card_alone_without_reading_the_disc() {
    again_when_held_up("since_v1_0_1_pairs_any_disc_by_the_launcher_and_its_card_alone_without_reading_the_disc", || async {
        let t = T::new().await;
        let zip_file = t.path(&["Brawlback-Windows.zip"]);
        std::fs::write(&zip_file, release_zip()).unwrap();
        let a = t
            .player(1, PlayerOpts { disc_md5: Some("0".repeat(32)), options: Some(Box::new(move |o| o.release = Some(release("v1.0.1", &zip_file)))), ..Default::default() })
            .await;
        assert_eq!(a.brawlback.state().status, BrawlbackStatus::DiscUnlisted);
        a.brawlback.set_up(true).await;
        assert_like!(a.state(), json!({ "status": "ready", "dolphin": { "installed": { "version": "v1.0.1" } } }));
        assert!(!a.job_kinds().contains(&"disc".to_string()));
        a.searching(OurSearch::Searching);
        until(|| t.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;
        let join = t.events("queue_join").remove(0);
        ppo_common::assert_json_eq!(join["game_hash"], json!(game_hashes(LAUNCHER, &card().sha256, None, &[]).game_hash));
        ppo_common::assert_json_eq!(join["accepted"], json!(0));
        t.finish().await;
    })
    .await;
}
