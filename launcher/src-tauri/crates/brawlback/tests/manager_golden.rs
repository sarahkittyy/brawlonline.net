//! tests/golden/manager.json, recorded reference data: the Brawlback manager run for real, against the
//! stand-in server, with stand-ins for our game, Brawlback's Dolphin, the connection check, GitHub and
//! the clock. Each scenario's log, the states the page was sent, what the server saw and what each
//! step answered are as recorded.

mod fake;

use ppo_common::testing::loopback::checked_again_when_held_up;
use futures::future::FutureExt;
use ppo_brawlback::brawlback::*;
use ppo_brawlback::install::CardImage2;
use ppo_brawlback::peer_ping::PeerPingResult;
use ppo_brawlback::protocol::{LaunchTicket, MatchFound, BRAWLBACK_PPLUS_LAUNCHER};
use ppo_brawlback::r#match::{MatchEnd, MatchRun};
use ppo_brawlback::server_api::{BrawlbackServerApi, BrawlbackSession, NodeHttp};
use ppo_brawlback::testing::{make_zip, until, FakeBrawlback, ZipSource};
use ppo_brawlback::types::*;
use ppo_brawlback::ws_client::{open_web_socket, WsConnection, WsHandlers};
use ppo_common::fetch_error::JsError;
use ppo_common::node_path::{dirname, join};
use ppo_dolphin_install::error::{InstallError, InstallResult};
use ppo_dolphin_install::fetch::{Body, Fetch, NodeFetch, Request, Response, WithLocalFiles};
use ppo_dolphin_install::BoxFuture;
use ppo_brawlback::protocol::DolphinStatus;
use ppo_settings::js_value::{JsObject, JsValue};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::oneshot;

const WAIT: u64 = 60_000;
const LISTED_DISC: &str = "52ce7160ced2505ad5e397477d0ea4fe";
const OTHER_LISTED_DISC: &str = "d18726e6dfdc8bdbdad540b561051087";
const CODES: &str = "[Gecko]\r\n$Example\r\n04000000 60000000\r\n";
const VBRAWL_CARD: &[u8] = b"vanilla Brawl's card, much smaller here";
const LAUNCHER: &[u8] = b"launcher dol";
const CARD_DATA: &[u8] = b"a small stand-in for the card";
const EXECUTABLE: &str = "Dolphin.exe";

fn game_config() -> String {
    json!({
        "schema_version": 2, "type": "brawl_mod", "name": "Project+", "key": "project-plus",
        "game_id": "ID-Project+ Netplay Launcher", "revision": 0,
        "launcher": { "bundled": "Project+ Netplay Launcher.dol" }, "base_disc": ["RSBE01"],
        "frame_boundary": "vi_begin_field", "sd_card": { "user_file": "project_plus_sd" }, "gecko_codes": "codes.ini",
        "known_good_hashes": [OTHER_LISTED_DISC, LISTED_DISC], "replay_folder": "Project+", "controller_tags": true,
    })
    .to_string()
}

fn vbrawl_config() -> String {
    json!({
        "schema_version": 2, "type": "brawl_mod", "name": "Super Smash Bros. Brawl", "key": "brawl",
        "game_id": "ID-vBrawl Netplay Launcher", "revision": 0,
        "launcher": { "bundled": "vBrawl Netplay Launcher.dol" }, "base_disc": ["RSBE01", "RSBP01"],
        "frame_boundary": "vi_begin_field", "sd_card": "vBrawl_V4.raw", "gecko_codes": "codes.ini",
        "save": { "type": "wii_nand", "path": "nand" }, "known_good_hashes": [LISTED_DISC], "replay_folder": "Brawl",
    })
    .to_string()
}

fn card() -> CardImage2 {
    CardImage2 { bytes: CARD_DATA.len() as f64, sha256: hex::encode(Sha256::digest(CARD_DATA)) }
}

fn release_zip() -> Vec<u8> {
    make_zip(&[
        ZipSource::stored("Brawlback Client/Brawlback Client.exe", b"their client".to_vec()),
        ZipSource::stored(&format!("Brawlback Client/Dolphin/{EXECUTABLE}"), b"their dolphin".to_vec()),
        ZipSource::stored("Brawlback Client/Dolphin/Dolphin.pdb", vec![1u8; 5000]),
        ZipSource::stored("Brawlback Client/Dolphin/Sys/GameSettings/RSBE01.ini", b"[Core]\n".to_vec()),
        ZipSource::stored(&format!("Brawlback Client/Dolphin/User/Launcher/{BRAWLBACK_PPLUS_LAUNCHER}"), LAUNCHER.to_vec()),
        ZipSource::stored("Brawlback Client/GameConfigs/project-plus/game.json", game_config().into_bytes()),
        ZipSource::stored("Brawlback Client/GameConfigs/project-plus/codes.ini", CODES.as_bytes().to_vec()),
        ZipSource::stored("Brawlback Client/GameConfigs/vbrawl/game.json", vbrawl_config().into_bytes()),
        ZipSource::stored("Brawlback Client/GameConfigs/vbrawl/codes.ini", CODES.as_bytes().to_vec()),
        ZipSource::stored("Brawlback Client/GameConfigs/vbrawl/nand/fst.bin", b"fst".to_vec()),
        ZipSource::stored("Brawlback Client/GameConfigs/vbrawl/vBrawl_V4.raw", VBRAWL_CARD.to_vec()),
    ])
}

fn newer_zip() -> Vec<u8> {
    make_zip(&[
        ZipSource::stored(&format!("Brawlback Client/Dolphin/{EXECUTABLE}"), b"their dolphin, version two".to_vec()),
        ZipSource::stored(&format!("Brawlback Client/Dolphin/User/Launcher/{BRAWLBACK_PPLUS_LAUNCHER}"), LAUNCHER.to_vec()),
        ZipSource::stored("Brawlback Client/GameConfigs/project-plus/game.json", game_config().into_bytes()),
        ZipSource::stored("Brawlback Client/GameConfigs/project-plus/codes.ini", CODES.as_bytes().to_vec()),
    ])
}

fn file_url(path: &str) -> String {
    url::Url::from_file_path(path).unwrap().to_string()
}

fn release(version: &str, zip: &str) -> ppo_brawlback::install::BrawlbackRelease {
    ppo_brawlback::install::BrawlbackRelease { version: version.into(), url: file_url(zip), size: 0.0 }
}

// ---- fetch stand-ins (local files only, and GitHub) ----

struct Bytes(Option<Vec<u8>>);

impl Body for Bytes {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move { Ok(self.0.take()) })
    }
}

fn response(status: u16, text: &str) -> Response {
    Response { status, status_text: String::new(), url: String::new(), headers: Vec::new(), body: Some(Box::new(Bytes(Some(text.as_bytes().to_vec())))) }
}

#[derive(Default, Clone)]
struct ScriptFetch {
    /// GitHub's latest release and its zip; "latest" and source files asked are pushed to `asked`.
    latest: Option<(String, String)>,
    asked: Arc<Mutex<Vec<String>>>,
    down: Option<Arc<AtomicBool>>,
}

impl Fetch for ScriptFetch {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move {
            let url = request.url;
            let node = NodeFetch;
            let local = WithLocalFiles(&node);
            if let Some((version, zip)) = &self.latest {
                if self.down.as_ref().is_some_and(|d| d.load(Ordering::SeqCst)) && (url.starts_with("https://github.com/") || url.starts_with("https://api.github.com/")) {
                    return Err(InstallError::new("getaddrinfo ENOTFOUND github.com"));
                }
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
                    self.asked.lock().unwrap().push(url.split(&format!("/{version}/")).nth(1).unwrap_or("").to_string());
                    return Ok(response(404, ""));
                }
            }
            if !url.starts_with("file:") && !url.starts_with("http://127.0.0.1:") {
                return Err(InstallError::new(format!("the script asked the network for {url}")));
            }
            local.fetch(request).await
        })
    }
}

// ---- the harness ----

/// The state as recorded: the job without its byte counts, no room list.
fn shown(state: &BrawlbackState) -> Value {
    let mut copy = serde_json::to_value(state).unwrap();
    let o = copy.as_object_mut().unwrap();
    let job = o["job"].clone();
    o["job"] = if job.is_null() { Value::Null } else { json!({ "kind": job["kind"], "phase": job["phase"] }) };
    o.shift_remove("rooms");
    copy
}

/// Every file under `root`: its path from there with "/", and its size (none for state.json).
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

#[derive(Clone)]
struct Dolphin {
    on_status: Option<Arc<dyn Fn(&DolphinStatus) + Send + Sync>>,
    match_id: String,
    sequence: Arc<AtomicU32>,
    exit: Arc<Mutex<Option<oneshot::Sender<MatchEnd>>>>,
}

impl Dolphin {
    fn status(&self, state: &str) {
        let status = DolphinStatus {
            match_id: self.match_id.clone(),
            sequence: f64::from(self.sequence.fetch_add(1, Ordering::SeqCst) + 1),
            state: JsValue::String(state.into()),
            reason: String::new(),
            error_code: None,
            process_id: None,
        };
        if let Some(on_status) = &self.on_status {
            on_status(&status);
        }
    }
    fn exit(&self, result: &str, started: bool, reason: &str, exit_code: Option<i64>) {
        if let Some(tx) = self.exit.lock().unwrap().take() {
            let _ = tx.send(MatchEnd { result: result.into(), started, reason: reason.into(), exit_code });
        }
    }
}

#[derive(Default)]
struct Data {
    logs: Vec<String>,
    states: Vec<Value>,
    closed: u32,
    started: Vec<MatchFound>,
    dolphin: Option<Dolphin>,
    stopped: u32,
    session: Option<BrawlbackSession>,
}

#[derive(Clone)]
struct Player {
    brawlback: Brawlback,
    d: Arc<Mutex<Data>>,
    root: String,
}

impl Player {
    fn started(&self) -> usize {
        self.d.lock().unwrap().started.len()
    }
    fn dolphin(&self) -> Dolphin {
        self.d.lock().unwrap().dolphin.clone().expect("a running match")
    }
    fn id(&self) -> Option<String> {
        self.d.lock().unwrap().session.as_ref().map(|s| s.account.id.clone())
    }
}

#[derive(Default)]
struct PlayerOpts {
    fresh: bool,
    signed_out: bool,
    bad_token: bool,
    options: Option<Box<dyn FnOnce(&mut BrawlbackOptions)>>,
}

fn with(options: impl FnOnce(&mut BrawlbackOptions) + 'static) -> PlayerOpts {
    PlayerOpts { options: Some(Box::new(options)), ..Default::default() }
}

struct Peer {
    number: u32,
    socket: Arc<WsConnection>,
    messages: Arc<Mutex<Vec<Value>>>,
}

impl Peer {
    fn send(&self, message: Value) {
        self.socket.send(&message.to_string());
    }
    async fn next(&self, kind: &str) -> Value {
        until(|| self.messages.lock().unwrap().iter().any(|m| m["type"] == kind), &format!("a {kind}"), WAIT).await;
        self.messages.lock().unwrap().iter().find(|m| m["type"] == kind).unwrap().clone()
    }
}

struct H {
    fake: FakeBrawlback,
    dir: String,
    notes: Arc<Mutex<Vec<Value>>>,
    players: Mutex<Vec<Player>>,
    sockets: Mutex<Vec<Arc<WsConnection>>>,
}

impl H {
    fn note(&self, step: &str, value: Value) {
        self.notes.lock().unwrap().push(json!([step, value]));
    }

    fn seen(&self, who: &Player) -> Option<ppo_brawlback::testing::FakePlayer> {
        let id = who.id()?;
        self.fake.players().into_iter().find(|p| p.id == id)
    }

    fn seen_queue(&self, who: &Player) -> Option<String> {
        self.seen(who).map(|p| p.queue)
    }

    fn path(&self, parts: &[&str]) -> String {
        let mut all = vec![self.dir.as_str()];
        all.extend_from_slice(parts);
        join(&all)
    }

    async fn player(&self, number: u32, opts: PlayerOpts) -> Player {
        let p = format!("p{number}");
        let root = self.path(&[&p, "brawlback"]);
        let iso = self.path(&[&p, "brawl.iso"]);
        std::fs::create_dir_all(dirname(&iso)).unwrap();
        std::fs::write(&iso, "RSBE01").unwrap();
        let netplay_user = self.path(&[&p, "User"]);
        std::fs::create_dir_all(join(&[&netplay_user, "Config"])).unwrap();
        let mut session = None;
        if !opts.signed_out {
            let http = NodeHttp::default();
            let api = BrawlbackServerApi::new(&self.fake.server_url, &http, None).unwrap();
            let mut s = api.create_test_session(f64::from(number), None).await.unwrap();
            if opts.bad_token {
                s.token = "not a session".into();
            }
            session = Some(s);
        }
        let d = Arc::new(Mutex::new(Data { session, ..Default::default() }));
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
            std::fs::write(&zip_file, release_zip()).unwrap();
            let sd = join(&[&root, "sd.raw"]);
            std::fs::write(&sd, CARD_DATA).unwrap();
            let card = std::fs::metadata(&sd).unwrap();
            let disc = std::fs::metadata(&iso).unwrap();
            let mut discs = Map::new();
            discs.insert(iso.clone(), json!({ "size": disc.len(), "mtimeMs": ppo_common::node_fs::mtime_ms(&disc), "md5": LISTED_DISC }));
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
        o.fetch = Some(Arc::new(ScriptFetch::default()));
        let (load, save) = (d.clone(), d.clone());
        o.load_session = Arc::new(move || {
            let session = load.lock().unwrap().session.clone();
            Box::pin(async move { Ok(session) })
        });
        o.save_session = Arc::new(move |session| {
            save.lock().unwrap().session = session;
            Box::pin(async { Ok(()) })
        });
        o.iso_path = Arc::new(move || Some(iso.clone()));
        o.netplay_user_folder = Arc::new(move || netplay_user.clone());
        o.local_card = Arc::new(|| None);
        o.enabled = Arc::new(|| true);
        o.save_replays = Arc::new(|| true);
        let (closing, notes) = (d.clone(), self.notes.clone());
        o.close_our_game = Arc::new(move |patient| {
            closing.lock().unwrap().closed += 1;
            notes.lock().unwrap().push(json!(["our game closes", { "patient": patient }]));
            Box::pin(async { Ok(()) })
        });
        o.card = Some(card());
        o.head_start_ms = Some(0.0);
        o.release = Some(release("v1.0.0", &zip_file));
        let notes = self.notes.clone();
        o.validate_ticket = Some(Arc::new(move |_, ticket: LaunchTicket| {
            notes.lock().unwrap().push(json!(["ticket asked about", ticket.to_json()]));
            Box::pin(async { Ok((true, String::new())) })
        }));
        o.peer_ping = Some(Arc::new(|_, _| Box::pin(async { PeerPingResult::Complete { ping_ms: 42.0, jitter_ms: 1.5, loss_percent: 0.0 } })));
        let logs = d.clone();
        o.log = Arc::new(move |message: &str| logs.lock().unwrap().logs.push(message.to_string()));
        let states = d.clone();
        o.on_change = Arc::new(move |state| {
            let next = shown(&state);
            let mut data = states.lock().unwrap();
            if data.states.last() != Some(&next) {
                data.states.push(next);
            }
        });
        let (starting, notes) = (d.clone(), self.notes.clone());
        o.start_match = Some(Arc::new(move |run| {
            let game = run.game.as_ref().map(|g| {
                json!({
                    "ticket": {
                        "gameId": g.ticket.game_id,
                        "replayName": g.ticket.replay_name,
                        "cardBytes": g.ticket.card_bytes.map(ppo_brawlback::protocol::num),
                        "cardSha256": g.ticket.card_sha256,
                    },
                    "launcher": g.launcher,
                    "card": g.card,
                    "geckoCodesFile": g.gecko_codes_file,
                    "nand": g.nand,
                })
            });
            let mut started = Map::new();
            started.insert("match".into(), run.match_found.to_json());
            if let Some(game) = game {
                started.insert("game".into(), game);
            }
            started.insert("disc".into(), json!(run.disc));
            started.insert(
                "video".into(),
                json!({
                    "backend": run.video.backend,
                    "internalResolution": ppo_brawlback::protocol::num(run.video.internal_resolution),
                    "aspectRatio": ppo_brawlback::protocol::num(run.video.aspect_ratio),
                    "fullscreen": run.video.fullscreen,
                }),
            );
            started.insert("saveReplays".into(), json!(run.save_replays));
            if let Some(music) = run.music {
                started.insert("music".into(), json!(music));
            }
            started.insert("delay".into(), run.delay.map_or(Value::Null, ppo_brawlback::protocol::num));
            if let Some(release) = &run.release {
                started.insert("release".into(), json!(release));
            }
            // `extraArgs: this.opts.dolphinArgs`: undefined (left out of the JSON) when there are none.
            if !run.extra_args.is_empty() {
                started.insert("extraArgs".into(), json!(run.extra_args));
            }
            notes.lock().unwrap().push(json!(["Dolphin starts", Value::Object(started)]));
            let (tx, rx) = oneshot::channel::<MatchEnd>();
            let exit = Arc::new(Mutex::new(Some(tx)));
            {
                let mut data = starting.lock().unwrap();
                data.started.push(run.match_found.clone());
                data.dolphin = Some(Dolphin { on_status: run.on_status.clone(), match_id: run.match_found.match_id(), sequence: Arc::default(), exit: exit.clone() });
            }
            let done = async move { rx.await.unwrap_or(MatchEnd { result: "error".into(), started: false, reason: String::new(), exit_code: None }) }.boxed().shared();
            let stopping = starting.clone();
            let kill = Box::new(move || {
                stopping.lock().unwrap().stopped += 1;
                if let Some(tx) = exit.lock().unwrap().take() {
                    let _ = tx.send(MatchEnd { result: "stopped".into(), started: false, reason: String::new(), exit_code: None });
                }
            });
            let run = MatchRun::from_parts(LaunchTicket(JsObject::new()), kill, done);
            Box::pin(async move { Ok(run) })
        }));
        if let Some(customize) = opts.options {
            customize(&mut o);
        }
        let brawlback = Brawlback::new(o);
        let player = Player { brawlback: brawlback.clone(), d, root };
        self.players.lock().unwrap().push(player.clone());
        brawlback.load().await;
        player
    }

    async fn peer(&self, number: u32) -> Peer {
        let http = NodeHttp::default();
        let api = BrawlbackServerApi::new(&self.fake.server_url, &http, None).unwrap();
        let session = api.create_test_session(f64::from(number), None).await.unwrap();
        let messages = Arc::new(Mutex::new(Vec::<Value>::new()));
        let pushed = messages.clone();
        let socket = open_web_socket(
            &api.socket_url(&session.token).await.unwrap(),
            WsHandlers { on_message: Arc::new(move |text| pushed.lock().unwrap().push(serde_json::from_str(&text).unwrap())), on_close: Arc::new(|_| {}) },
            None,
        )
        .await
        .unwrap();
        let socket = Arc::new(socket);
        self.sockets.lock().unwrap().push(socket.clone());
        Peer { number, socket, messages }
    }

    async fn host(&self, peer: &Peer, game: &str, extra: Value) -> String {
        let before = self.fake.lobbies().len();
        let mut message = json!({
            "action": "game_lobby_create", "name": format!("Room {}", peer.number), "game": game, "game_name": game,
            "max_players": 2, "password": "", "input_delay_mode": "safe", "frame_boundary": 1, "controller_type": "gamecube",
        });
        for (k, v) in extra.as_object().unwrap() {
            message[k] = v.clone();
        }
        peer.send(message);
        until(|| self.fake.lobbies().len() == before + 1, "the room to open", WAIT).await;
        self.fake.lobbies()[before]["id"].as_str().unwrap().to_string()
    }

    /// The other side of a queue match: joins with `who`'s game hash and accepts the candidate.
    async fn queue_match(&self, who: &Player, peer: &Peer) {
        who.brawlback.set_our_search(OurSearch::Searching);
        until(|| self.seen_queue(who).as_deref() == Some("searching"), "the queue join", WAIT).await;
        let join = self.fake.events().into_iter().find(|e| e["event"] == "queue_join").unwrap();
        peer.send(json!({
            "action": "queue_join", "mode": "unranked", "players": 2, "game": "project-plus", "game_hash": join["game_hash"],
            "accepted_game_hashes": [], "input_delay_mode": "safe", "frame_boundary": 1, "controller_type": "gamecube",
        }));
        let probe = peer.next("match_probe").await;
        let id = who.id();
        until(
            || self.fake.events().iter().any(|e| e["event"] == "match_probe_result" && e["player"].as_str() == id.as_deref()),
            "the connection check's answer",
            WAIT,
        )
        .await;
        peer.send(json!({ "action": "match_probe_result", "candidate_id": probe["candidate_id"], "accepted": true, "ping_ms": 40, "jitter_ms": 1, "loss_percent": 0 }));
    }
}

fn err_text<T>(result: Result<T, BrawlbackError>) -> Value {
    match result {
        Ok(_) => json!("joined"),
        Err(e) => json!(e.message()),
    }
}

async fn sleep(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

async fn run_scenario(name: &str, h: &H) {
    match name {
        "connects, sets up and is removed" => {
            let zip_file = h.path(&["Brawlback-Windows.zip"]);
            std::fs::write(&zip_file, release_zip()).unwrap();
            let pplus_zip = h.path(&["pplus.zip"]);
            std::fs::write(&pplus_zip, make_zip(&[ZipSource::stored("user/Wii/sd.raw", CARD_DATA.to_vec())])).unwrap();
            let a = h
                .player(
                    1,
                    PlayerOpts {
                        fresh: true,
                        signed_out: true,
                        options: Some(Box::new(move |o| {
                            o.test_player = Some(7.0);
                            o.release = Some(release("v1.0.1", &zip_file));
                            o.pplus_zip_url = Some(file_url(&pplus_zip));
                        })),
                        ..Default::default()
                    },
                )
                .await;
            h.note("before", shown(&a.brawlback.state()));
            h.note("connected", shown(&a.brawlback.connect("sign-in").await.unwrap()));
            a.brawlback.set_up(false).await;
            h.note("set up", shown(&a.brawlback.state()));
            h.note("files", files_of(&a.root));
            let state_text = std::fs::read_to_string(join(&[&a.root, "state.json"])).unwrap();
            // The golden has the value it reads as; its text must be JSON.stringify(value, null, 2)'s.
            assert!(ppo_common::js_json::is_stringify_text(&state_text, 2), "state.json is not written as JSON.stringify writes it:\n{state_text}");
            h.note("state.json", serde_json::from_str(&state_text).unwrap());
            a.brawlback.disconnect().await.unwrap();
            h.note("disconnected", shown(&a.brawlback.state()));
            a.brawlback.remove().await.unwrap();
            h.note("removed", json!(Path::new(&a.root).exists()));
        }
        "a set-up whose card can't be had" => {
            let zip_file = h.path(&["Brawlback-Windows.zip"]);
            std::fs::write(&zip_file, release_zip()).unwrap();
            let missing = h.path(&["missing.zip"]);
            let a = h
                .player(
                    1,
                    PlayerOpts {
                        fresh: true,
                        options: Some(Box::new(move |o| {
                            o.release = Some(release("v1.0.1", &zip_file));
                            o.pplus_zip_url = Some(file_url(&missing));
                        })),
                        ..Default::default()
                    },
                )
                .await;
            a.brawlback.set_up(false).await;
            h.note("state", shown(&a.brawlback.state()));
        }
        "searches, is matched and plays" => {
            let a = h.player(1, PlayerOpts::default()).await;
            let peer = h.peer(2).await;
            h.queue_match(&a, &peer).await;
            until(|| a.started() == 1, "Dolphin to start", WAIT).await;
            h.note("in match", json!(a.brawlback.in_match()));
            let dolphin = a.dolphin();
            dolphin.status("connecting");
            dolphin.status("synchronizing");
            dolphin.status("started");
            a.brawlback.set_our_search(OurSearch::Idle);
            h.note("still linked", json!(h.seen(&a).is_some()));
            dolphin.exit("closed", true, "", Some(0));
            until(|| a.brawlback.state().r#match.is_none(), "the match to end", WAIT).await;
            until(|| h.seen(&a).is_none(), "the link to close", WAIT).await;
            h.note("closed", json!(a.d.lock().unwrap().closed));
            h.note("in match", json!(a.brawlback.in_match()));
        }
        "a match the server cancels before the game" => {
            let a = h.player(1, PlayerOpts::default()).await;
            let peer = h.peer(2).await;
            h.queue_match(&a, &peer).await;
            until(|| a.started() == 1, "Dolphin to start", WAIT).await;
            a.dolphin().status("connecting");
            let match_id = a.d.lock().unwrap().started[0].match_id();
            h.fake.cancel_match(&match_id, Some("The other player left"));
            until(|| a.brawlback.state().r#match.is_none(), "the match to end", WAIT).await;
            a.brawlback.set_our_search(OurSearch::Idle);
            until(|| h.seen(&a).is_none(), "the link to close", WAIT).await;
            h.note("stopped", json!(a.d.lock().unwrap().stopped));
        }
        "Brawlback's Dolphin fails before the game" => {
            let a = h.player(1, PlayerOpts::default()).await;
            let peer = h.peer(2).await;
            h.queue_match(&a, &peer).await;
            until(|| a.started() == 1, "Dolphin to start", WAIT).await;
            let dolphin = a.dolphin();
            dolphin.status("connecting");
            dolphin.exit("failed", false, "Brawlback rendezvous failed: Timed out", Some(1));
            until(|| a.brawlback.state().r#match.is_none(), "the match to end", WAIT).await;
            h.note("error", json!(a.brawlback.state().error));
            a.brawlback.set_our_search(OurSearch::Idle);
            until(|| h.seen(&a).is_none(), "the link to close", WAIT).await;
        }
        "a candidate declined when our search is over" => {
            let cell = Arc::new(OnceLock::<Brawlback>::new());
            let held = cell.clone();
            let a = h
                .player(
                    1,
                    with(move |o| {
                        o.peer_ping = Some(Arc::new(move |_, _| {
                            held.get().unwrap().set_our_search_field(OurSearch::Playing);
                            Box::pin(async { PeerPingResult::Complete { ping_ms: 42.0, jitter_ms: 1.5, loss_percent: 0.0 } })
                        }));
                    }),
                )
                .await;
            let _ = cell.set(a.brawlback.clone());
            let peer = h.peer(2).await;
            h.queue_match(&a, &peer).await;
            until(|| h.fake.events().iter().any(|e| e["event"] == "match_declined"), "the decline", WAIT).await;
            h.note("started", json!(a.started()));
            a.brawlback.set_our_search(OurSearch::Idle);
            until(|| h.seen(&a).is_none(), "the link to close", WAIT).await;
        }
        "a match that comes after ours" => {
            let cell = Arc::new(OnceLock::<Brawlback>::new());
            let held = cell.clone();
            let a = h
                .player(
                    1,
                    with(move |o| {
                        o.peer_ping = Some(Arc::new(move |_, _| {
                            let held = held.clone();
                            Box::pin(async move {
                                // `setImmediate`: after the answer is out.
                                tokio::spawn(async move { held.get().unwrap().set_our_search_field(OurSearch::Playing) });
                                PeerPingResult::Complete { ping_ms: 42.0, jitter_ms: 1.5, loss_percent: 0.0 }
                            })
                        }));
                    }),
                )
                .await;
            let _ = cell.set(a.brawlback.clone());
            let peer = h.peer(2).await;
            h.queue_match(&a, &peer).await;
            until(|| h.seen(&a).is_none(), "the link to close", WAIT).await;
            h.note("started", json!(a.started()));
            h.note("closed", json!(a.d.lock().unwrap().closed));
        }
        "a session the server no longer knows" => {
            let a = h.player(1, PlayerOpts { bad_token: true, ..Default::default() }).await;
            a.brawlback.set_our_search(OurSearch::Searching);
            until(|| a.brawlback.state().status == BrawlbackStatus::SignedOut, "the sign-out", WAIT).await;
            let session = a.d.lock().unwrap().session.clone();
            h.note("session", session.map_or(Value::Null, |s| json!({ "token": s.token, "account": s.account })));
        }
        "rooms: listed, refused, joined, left and closed" => {
            let a = h.player(1, PlayerOpts::default()).await;
            let host = h.peer(2).await;
            let other = h.peer(3).await;
            let id = h.host(&host, "project-plus", json!({ "name": "P+ friendlies" })).await;
            let locked = h.host(&other, "brawl", json!({ "name": "vanilla", "password": "secret", "max_players": 4 })).await;
            a.brawlback.watch_rooms(true);
            until(|| a.brawlback.state().rooms.is_some_and(|r| r.len() == 2), "the list", WAIT).await;
            // The look for an update runs beside the link, and asks about a ticket: the list can be there first.
            a.brawlback.settled().await;
            h.note("rooms", serde_json::to_value(a.brawlback.state().rooms).unwrap());
            h.note("wrong password", err_text(a.brawlback.join_room(&locked, "wrong").await));
            h.note("gone", err_text(a.brawlback.join_room("no-such-room", "").await));
            a.brawlback.join_room(&id, "").await.unwrap();
            h.note("room", serde_json::to_value(a.brawlback.state().room).unwrap());
            h.note("again", err_text(a.brawlback.join_room(&id, "").await));
            a.brawlback.leave_room();
            until(|| h.fake.lobbies().iter().find(|l| l["id"] == id.as_str()).is_some_and(|l| l["players"] == 1), "the server to know", WAIT).await;
            a.brawlback.join_room(&id, "").await.unwrap();
            host.send(json!({ "action": "game_lobby_leave" }));
            until(|| a.brawlback.state().room.is_none(), "the room to close", WAIT).await;
            h.note("error", json!(a.brawlback.state().error));
            a.brawlback.watch_rooms(false);
            until(|| h.seen(&a).is_none(), "the link to close", WAIT).await;
        }
        "a room's match" => {
            let a = h.player(1, PlayerOpts::default()).await;
            let host = h.peer(2).await;
            let id = h.host(&host, "project-plus", json!({ "name": "P+ friendlies" })).await;
            a.brawlback.watch_rooms(true);
            until(|| a.brawlback.state().rooms.is_some_and(|r| r.len() == 1), "the list", WAIT).await;
            a.brawlback.join_room(&id, "").await.unwrap();
            host.send(json!({ "action": "game_lobby_start" }));
            until(|| a.started() == 1, "Dolphin to start", WAIT).await;
            let dolphin = a.dolphin();
            dolphin.status("started");
            dolphin.exit("closed", true, "", Some(0));
            until(|| a.brawlback.state().r#match.is_none(), "the match to end", WAIT).await;
            h.note("linked", json!(h.seen(&a).is_some()));
            a.brawlback.watch_rooms(false);
            until(|| h.seen(&a).is_none(), "the link to close", WAIT).await;
        }
        "an update before a search" => {
            let newer = h.path(&["v2.zip"]);
            std::fs::write(&newer, newer_zip()).unwrap();
            let hub = ScriptFetch { latest: Some(("v2.0.0".into(), newer)), ..Default::default() };
            let fetch = hub.clone();
            let a = h
                .player(
                    1,
                    with(move |o| {
                        o.release = None;
                        o.fetch = Some(Arc::new(fetch));
                        o.now = Some(Arc::new(|| 1_000_000.0));
                    }),
                )
                .await;
            a.brawlback.set_our_search(OurSearch::Searching);
            until(|| h.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;
            h.note("asked", json!(*hub.asked.lock().unwrap()));
            h.note("files", files_of(&join(&[&a.root, "client"])));
            a.brawlback.set_our_search(OurSearch::Idle);
            until(|| h.seen(&a).is_none(), "the link to close", WAIT).await;
        }
        "GitHub down, then back" => {
            let down = Arc::new(AtomicBool::new(true));
            let now = Arc::new(Mutex::new(1_000_000.0));
            let hub = ScriptFetch { latest: Some(("v1.0.0".into(), h.path(&["p1", "Brawlback-Windows.zip"]))), down: Some(down.clone()), ..Default::default() };
            let (fetch, clock) = (hub.clone(), now.clone());
            let a = h
                .player(
                    1,
                    with(move |o| {
                        o.release = None;
                        o.fetch = Some(Arc::new(fetch));
                        o.now = Some(Arc::new(move || *clock.lock().unwrap()));
                    }),
                )
                .await;
            a.brawlback.set_our_search(OurSearch::Searching);
            until(|| a.d.lock().unwrap().logs.iter().any(|l| l.contains("ENOTFOUND")), "the failed look", WAIT).await;
            a.brawlback.settled().await;
            // The link opens once the failed look is over, in a task of its own: stopped before it is up, the
            // search has no server to leave, and neither side records one.
            until(|| a.d.lock().unwrap().states.last().is_some_and(|s| s["connection"] == "online"), "the link", WAIT).await;
            until(|| h.fake.events().iter().any(|e| e["event"] == "availability"), "the server to know the player is away", WAIT).await;
            h.note("joined", json!(h.fake.events().iter().any(|e| e["event"] == "queue_join")));
            down.store(false, Ordering::SeqCst);
            *now.lock().unwrap() += 16_000.0;
            a.brawlback.set_our_search(OurSearch::Idle);
            a.brawlback.set_our_search(OurSearch::Searching);
            until(|| h.seen_queue(&a).as_deref() == Some("searching"), "the queue join", WAIT).await;
            h.note("asked", json!(*hub.asked.lock().unwrap()));
            a.brawlback.set_our_search(OurSearch::Idle);
            until(|| h.seen(&a).is_none(), "the link to close", WAIT).await;
        }
        "tickets refused" => {
            let a = h
                .player(
                    1,
                    with(|o| {
                        o.launcher_version = Some("0.3.0".into());
                        o.validate_ticket = Some(Arc::new(|_, _| Box::pin(async { Ok((false, "Unknown managed launch field 'x'".to_string())) })));
                    }),
                )
                .await;
            a.brawlback.set_up(true).await;
            h.note("state", shown(&a.brawlback.state()));
            a.brawlback.set_our_search(OurSearch::Searching);
            sleep(150).await;
            h.note("online there", json!(h.fake.players().len()));
        }
        other => panic!("no scenario {other}"),
    }
}

// ---- masking and comparing ----

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The script's `mask`: the temporary folder, the ports, the server's random ids, times.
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
        // \d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z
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
        // \b[0-9a-f]{24}\b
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

/// Equal as JSON values, numbers by their text: the record holds state.json and the messages the
/// server got as they read, and a launcher that wrote 1 as `1.0` there (which JavaScript reads as
/// the same number, but a server that reads an integer refuses) must not pass.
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

/// One scenario run against a stand-in server of its own: its differences from the record.
async fn scenario(name: &str, want: &Value) -> Vec<String> {
    let fake = fake::start().await;
    let dir = tempfile::Builder::new().prefix("bbgold-").tempdir().unwrap();
    let h = H { fake, dir: dir.path().to_string_lossy().into_owned(), notes: Arc::default(), players: Mutex::default(), sockets: Mutex::default() };
    // (A step that panics, such as a wait that gave up, is a failure of this scenario: caught so that the
    // scenario can be run again, and the others still run.)
    let outcome = std::panic::AssertUnwindSafe(tokio::time::timeout(Duration::from_secs(300), run_scenario(name, &h))).catch_unwind().await;
    let mut failures = Vec::new();
    let error = match outcome {
        Ok(Ok(())) => Value::Null,
        Ok(Err(_)) => json!("the scenario did not end in 5 minutes"),
        Err(panic) => {
            let text = panic.downcast_ref::<&str>().map(|s| (*s).to_owned()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_default();
            failures.push(format!("{name}: {text}"));
            Value::Null
        }
    };
    let players: Vec<Value> = h
        .players
        .lock()
        .unwrap()
        .iter()
        .map(|p| {
            let d = p.d.lock().unwrap();
            json!({ "logs": d.logs, "states": d.states })
        })
        .collect();
    let record = json!({ "name": name, "error": error, "notes": *h.notes.lock().unwrap(), "players": players, "events": h.fake.events() });
    let got: Value = serde_json::from_str(&mask(&record.to_string(), &h.dir)).unwrap();
    if failures.is_empty() {
        if let Some(difference) = first_difference(name, &got, want) {
            failures.push(difference);
        }
    }
    let not_javascripts = h.fake.messages_not_as_javascript_writes();
    if !not_javascripts.is_empty() {
        failures.push(format!("{name}: messages to the server not written as JSON.stringify writes them: {not_javascripts:?}"));
    }
    let players: Vec<Player> = h.players.lock().unwrap().clone();
    for p in &players {
        p.brawlback.dispose();
    }
    for s in h.sockets.lock().unwrap().iter() {
        s.close();
    }
    for p in &players {
        p.brawlback.settled().await;
    }
    h.fake.close().await;
    failures
}

#[tokio::test]
async fn the_manager_does_what_was_recorded_in_each_scenario() {
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(ppo_common::testing::platform_golden("manager.json"))).unwrap()).unwrap();
    let mut failures = Vec::new();
    for want in golden.as_array().unwrap() {
        let name = want["name"].as_str().unwrap();
        // The players reach the stand-in over TCP (Brawlback's WebSocket is Node's http, which has no
        // socketPath here): a scenario is run again only when connections to 127.0.0.1 did not get through.
        let found = checked_again_when_held_up(name, || scenario(name, want), |found: &Vec<String>| found.first().cloned()).await;
        failures.extend(found);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
