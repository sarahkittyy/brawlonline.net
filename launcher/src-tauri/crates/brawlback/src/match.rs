//! One Brawlback match in Brawlback's Dolphin: the launch ticket, the process, and what it
//! reports through the ticket's status file while it connects to the other player and starts the game
//! (Brawlback's client: src-tauri/src/lib.rs launch_dolphin).

use crate::controls::{carry_over_controls, CarryOptions, ControllerType};
use crate::ini_text::{read_ini_value, set_ini_values};
use crate::install::{dolphin_env, this_platform, BrawlbackFiles};
use crate::jsv;
use crate::protocol::{codes_hashing, launch_ticket, parse_dolphin_status, pplus_ticket_game, DolphinStatus, LaunchTicket, LaunchTicketInput, MatchFound, TicketGame, TicketPaths, TicketVideo};
use crate::qt_geometry::{our_game_geometry, write_qt_geometry};
use crate::BoxFuture;
use futures::future::{FutureExt, Shared};
use ppo_common::js;
use ppo_common::node_path::join;
use ppo_dolphin_base::crash_log::{is_abnormal_exit, keep_crash_log};
use ppo_dolphin_install::error::{InstallError, InstallResult};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

/// How a match's Dolphin ended. `failed`: it said why before the game started (`reason`: the other
/// player never arrived, a ticket it refused). `closed`: it exited after the game had started
/// (someone left, or its window was closed). `error`: it exited without starting and without a
/// reason, or with an error code. `stopped`: the launcher ended it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchEnd {
    /// "closed" | "failed" | "error" | "stopped"
    pub result: String,
    /// The game had started.
    pub started: bool,
    pub reason: String,
    pub exit_code: Option<i64>,
}

/// What a started child process tells: Node's `error` (it did not start: the message) or `exit`.
#[derive(Debug, Clone, PartialEq)]
pub enum ChildEvent {
    Error(String),
    Exit { code: Option<i64>, signal: Option<String> },
}

/// A started child process: its events, and `child.kill()`.
pub struct Spawned {
    pub events: mpsc::UnboundedReceiver<ChildEvent>,
    pub kill: Box<dyn FnMut() + Send>,
}

/// `spawnProcess(program, args, env)`: how a match's Dolphin is started (tests hand in a stand-in).
pub type SpawnProcess = Arc<dyn Fn(&str, &[String], &[(String, String)]) -> Spawned + Send + Sync>;

/// `spawn(program, args, { env, stdio: "ignore", windowsHide: false })`, as Node starts it
/// (ppo-common's node_spawn); `kill` is `child.kill()` (SIGTERM: on Windows the exit then has no
/// code and the signal's name, as libuv reports it).
pub fn node_spawn(program: &str, args: &[String], env: &[(String, String)]) -> Spawned {
    use ppo_common::node_spawn as ns;
    let (tx, rx) = mpsc::unbounded_channel();
    let options = ns::NodeSpawnOptions { env: Some(env.to_vec()), stdio: [ns::NodeStdio::Ignore; 3], windows_hide: false, ..Default::default() };
    match ns::spawn(program, args, &options) {
        Err(err) => {
            let code = ppo_common::node_error::code_of(&err);
            // (A code Node throws from spawn itself, a batch file's EINVAL, is `spawn EINVAL`.)
            let message = if code.is_empty() || ns::spawn_error_is_emitted(code) { format!("spawn {program} {code}") } else { format!("spawn {code}") };
            let _ = tx.send(ChildEvent::Error(message));
            Spawned { events: rx, kill: Box::new(|| {}) }
        }
        Ok(child) => {
            let killer = child.killer();
            tokio::spawn(async move {
                let event = match child.wait_exit().await {
                    Ok(exit) => ChildEvent::Exit { code: exit.code, signal: exit.signal },
                    Err(err) => ChildEvent::Error(err.to_string()),
                };
                let _ = tx.send(event);
            });
            Spawned { events: rx, kill: Box::new(move || {
                killer.kill();
            }) }
        }
    }
}

/// One running match.
pub struct MatchRun {
    pub ticket: LaunchTicket,
    stopped: Arc<AtomicBool>,
    kill: Arc<Mutex<Box<dyn FnMut() + Send>>>,
    /// Settles when Dolphin has exited.
    pub done: Shared<BoxFuture<'static, MatchEnd>>,
}

impl MatchRun {
    /// A run of another making (the manager's tests' stand-in Dolphin): `stop()` calls `kill`.
    pub fn from_parts(ticket: LaunchTicket, kill: Box<dyn FnMut() + Send>, done: Shared<BoxFuture<'static, MatchEnd>>) -> Self {
        MatchRun { ticket, stopped: Arc::new(AtomicBool::new(false)), kill: Arc::new(Mutex::new(kill)), done }
    }

    /// Ends Dolphin (the launcher is quitting, or the match was cancelled).
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        (self.kill.lock().unwrap())();
    }
}

const STATUS_POLL_MS: u64 = 100;

/// `fs.promises.readFile(file, "utf8").catch(() => "")`.
async fn read_text(file: &str) -> String {
    tokio::fs::read(file).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

async fn write_text(file: &str, text: &str) -> InstallResult<()> {
    tokio::fs::write(file, text).await.map_err(|e| InstallError::io(&e, "open", file))
}

/// Ini sections in their order, each its keys in order (an object of objects).
type Sections = Vec<(String, Vec<(String, String)>)>;

fn set_key(sections: &mut Sections, section: &str, key: &str, value: &str) {
    let at = match sections.iter().position(|(s, _)| s == section) {
        Some(at) => at,
        None => {
            sections.push((section.into(), Vec::new()));
            sections.len() - 1
        }
    };
    let keys = &mut sections[at].1;
    match keys.iter_mut().find(|(k, _)| k == key) {
        Some(entry) => entry.1 = value.into(),
        None => keys.push((key.into(), value.into())),
    }
}

fn set_ini(contents: &str, sections: &Sections) -> String {
    let keys: Vec<Vec<(&str, &str)>> = sections.iter().map(|(_, keys)| keys.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()).collect();
    let values: Vec<(&str, &[(&str, &str)])> = sections.iter().zip(&keys).map(|((s, _), k)| (s.as_str(), k.as_slice())).collect();
    set_ini_values(contents, &values)
}

/// `carryOverSettings`' controls argument.
#[derive(Clone, Default)]
pub struct CarrySettings {
    /// The controller kind the match was made with (the roster's), when known.
    pub kind: Option<ControllerType>,
    pub log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    pub carry: CarryOptions,
}

/// Brawlback's Dolphin plays with the player's own controls (controls.rs: the controller they play
/// ours with as its port 1, with its mapping) and at the player's volume: read from the netplay
/// Dolphin's User folder and written into its own before each match. Returns the video settings the
/// ticket carries, read from the same place. `overrides`: settings written last, over everything else
/// (tests and staging: no sound).
pub async fn carry_over_settings(our_user: &str, their_user: &str, overrides: &Sections, controls: &CarrySettings) -> InstallResult<TicketVideo> {
    carry_over_settings_on(our_user, their_user, overrides, controls, this_platform()).await
}

/// `carry_over_settings` as on `platform` (its fallback video backend).
pub async fn carry_over_settings_on(our_user: &str, their_user: &str, overrides: &Sections, controls: &CarrySettings, platform: &str) -> InstallResult<TicketVideo> {
    let our_config = join(&[our_user, "Config"]);
    let their_config = join(&[their_user, "Config"]);
    let carried_controls = carry_over_controls(our_user, their_user, controls.kind, &controls.carry).await.map_err(|e| InstallError::new(e.to_string()))?;
    if let Some(log) = &controls.log {
        log(&format!("Controls: {}", carried_controls.summary));
    }
    let ours = read_text(&join(&[&our_config, "Dolphin.ini"])).await;
    let mut carried: Sections = vec![("DSP".into(), vec![]), ("Interface".into(), vec![]), ("Analytics".into(), vec![])];
    for (section, keys) in &carried_controls.ini {
        // `...carriedControls.ini`: a section of its replaces ours whole, in our place.
        match carried.iter_mut().find(|(s, _)| s == section) {
            Some(entry) => entry.1 = keys.clone(),
            None => carried.push((section.clone(), keys.clone())),
        }
    }
    if let Some(volume) = read_ini_value(&ours, "DSP", "Volume") {
        set_key(&mut carried, "DSP", "Volume", &volume);
    }
    // Its window opens where our game's was, at its size, and its fullscreen on that screen
    // (qt_geometry.rs): the player's eyes stay where they were. Without it Brawlback's Dolphin picks
    // a screen itself, not always the game's.
    if let Some(geometry) = our_game_geometry(&read_text(&join(&[&our_config, "Qt.ini"])).await, &ours) {
        let their_qt = join(&[&their_config, "Qt.ini"]);
        write_text(&their_qt, &write_qt_geometry(&read_text(&their_qt).await, "renderwidget", &geometry)).await?;
    }
    // The game closes when its window does, without asking; and no questions at the first start.
    set_key(&mut carried, "Interface", "ConfirmStop", "False");
    set_key(&mut carried, "Analytics", "PermissionAsked", "True");
    for (section, values) in overrides {
        for (key, value) in values {
            set_key(&mut carried, section, key, value);
        }
    }
    let their_ini = join(&[&their_config, "Dolphin.ini"]);
    write_text(&their_ini, &set_ini(&read_text(&their_ini).await, &carried)).await?;
    // Its fullscreen is a borderless window, never exclusive fullscreen. Their Dolphin switches
    // exclusive fullscreen on the UI thread (Gfx::SetFullscreen runs CheckForSwapChainChanges there,
    // from Alt+Enter and from every focus change while fullscreen) while the video thread keeps
    // presenting, and exits 0xC0000005 (bug reports #442, #490: Alt+Enter mid-match). Borderless,
    // the window's resize reaches the swap chain on the video thread only.
    let their_gfx = join(&[&their_config, "GFX.ini"]);
    write_text(&their_gfx, &set_ini_values(&read_text(&their_gfx).await, &[("Settings", &[("BorderlessFullscreen", "True")])])).await?;
    keep_match_log(their_user).await?;

    let fallback = if platform == "win32" { "D3D" } else { "Vulkan" };
    let scale = read_ini_value(&read_text(&join(&[&our_config, "GFX.ini"])).await, "Settings", "InternalResolution").map_or(0.0, |v| js::string_to_number(&v));
    let backend = match read_ini_value(&ours, "Core", "GFXBackend").as_deref() {
        Some(b @ ("D3D" | "D3D12" | "Vulkan" | "OGL")) => b.to_string(),
        _ => fallback.to_string(),
    };
    Ok(TicketVideo {
        backend,
        internal_resolution: if js::is_integer(scale) && (1.0..=12.0).contains(&scale) { scale } else { 1.0 },
        aspect_ratio: 5.0,
        fullscreen: crate::text::lower(&read_ini_value(&ours, "Display", "Fullscreen").unwrap_or_default()) == "true",
    })
}

/// The log categories Brawlback's Dolphin writes to User/Logs/dolphin.log in a match: the ticket,
/// its rendezvous and the game's start and end (bug report #427: a match that never connected left
/// no trace, their release ships with WriteToFile off). Info, not Debug: no per-frame lines. "CI" is
/// the controllers' ("Added device: SDL/0/..."): whether it found the device its port 1 names
/// (bug report #484).
pub const MATCH_LOG_CATEGORIES: [&str; 8] = ["NETPLAY", "CORE", "BOOT", "COMMON", "CI", "Brawlback", "Rollback", "GekkoNet"];

/// Turns on that log and keeps the last match's as dolphin.prev.log (the bug report sends both).
async fn keep_match_log(their_user: &str) -> InstallResult<()> {
    let logger_ini = join(&[their_user, "Config", "Logger.ini"]);
    let logs: Vec<(&str, &str)> = MATCH_LOG_CATEGORIES.iter().map(|name| (*name, "True")).collect();
    let text = set_ini_values(&read_text(&logger_ini).await, &[("Options", &[("WriteToFile", "True"), ("Verbosity", "4")]), ("Logs", &logs)]);
    write_text(&logger_ini, &text).await?;
    let folder = join(&[their_user, "Logs"]);
    ppo_common::fs_stat::create_dir_all_async(&folder).await.map_err(|e| InstallError::io(&e, "mkdir", &folder))?;
    let _ = ppo_common::node_fs::rename(join(&[&folder, "dolphin.log"]), join(&[&folder, "dolphin.prev.log"])).await;
    Ok(())
}

/// The game a match plays: what its ticket names.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchGame {
    pub ticket: TicketGame,
    /// The launcher DOL Dolphin boots.
    pub launcher: String,
    /// Its SD card image, "" without one.
    pub card: String,
    /// Its Gecko codes file, "" without one.
    pub gecko_codes_file: String,
    /// Its Wii NAND folder.
    pub nand: String,
}

/// Project+, as the queue plays it.
pub async fn pplus_match_game(files: &BrawlbackFiles) -> InstallResult<MatchGame> {
    let (_, gecko_codes_file) = files.read_game_config().await?;
    Ok(MatchGame { ticket: pplus_ticket_game(), launcher: files.launcher(), card: files.card(), gecko_codes_file, nand: files.nand() })
}

/// `runMatch`'s options.
#[derive(Clone)]
pub struct RunMatch {
    pub files: BrawlbackFiles,
    pub match_found: MatchFound,
    /// The game it plays (Project+ when not given).
    pub game: Option<MatchGame>,
    /// The Brawl disc image.
    pub disc: String,
    pub video: TicketVideo,
    pub save_replays: bool,
    /// The launcher's Music setting (on when not given).
    pub music: Option<bool>,
    /// Settings `brawlbackDelay` (their Dolphin's own when not given).
    pub delay: Option<f64>,
    /// The installed Brawlback release (its tag): how its client fingerprints the codes file.
    pub release: Option<String>,
    /// Extra Dolphin arguments (tests: window place, sound off).
    pub extra_args: Vec<String>,
    pub on_status: Option<Arc<dyn Fn(&DolphinStatus) + Send + Sync>>,
    pub log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    /// Test hook.
    pub spawn_process: Option<SpawnProcess>,
}

impl RunMatch {
    pub fn new(files: BrawlbackFiles, match_found: MatchFound, disc: &str, video: TicketVideo, save_replays: bool) -> Self {
        RunMatch {
            files,
            match_found,
            game: None,
            disc: disc.into(),
            video,
            save_replays,
            music: None,
            delay: None,
            release: None,
            extra_args: Vec::new(),
            on_status: None,
            log: None,
            spawn_process: None,
        }
    }
}

/// `.replace(/[^A-Za-z0-9._-]/g, "_")`, one "_" per UTF-16 unit.
fn file_safe(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c.to_string() } else { "_".repeat(c.len_utf16()) }).collect()
}

/// Starts Brawlback's Dolphin on the match. Resolves once the process is running; `done` settles when
/// it has exited. `on_status` gets each new state Dolphin reports.
pub async fn run_match(opts: RunMatch) -> InstallResult<MatchRun> {
    let files = opts.files.clone();
    let m = opts.match_found.clone();
    let log: Arc<dyn Fn(&str) + Send + Sync> = opts.log.clone().unwrap_or_else(|| Arc::new(|_: &str| {}));
    let game = match &opts.game {
        Some(game) => game.clone(),
        None => pplus_match_game(&files).await?,
    };
    let gecko_codes = if game.gecko_codes_file.is_empty() {
        None
    } else {
        Some(tokio::fs::read(&game.gecko_codes_file).await.map_err(|e| InstallError::from(ppo_common::node_error::NodeError::from_io_read_file(&e, &game.gecko_codes_file)))?)
    };
    for folder in [files.tickets(), files.replays(), game.nand.clone()] {
        ppo_common::fs_stat::create_dir_all_async(&folder).await.map_err(|e| InstallError::io(&e, "mkdir", &folder))?;
    }
    let match_id = m.match_id();
    // One-use files, named so that two matches (or two players on one PC) never share one.
    let name = file_safe(&format!("{}-{}-{}-{}", match_id, m.player_id(), std::process::id(), js::number_to_string(js::date_now())));
    let ticket_file = join(&[&files.tickets(), &format!("{name}.json")]);
    let status_file = join(&[&files.tickets(), &format!("{name}.status.json")]);
    let paths = TicketPaths {
        gecko_codes: game.gecko_codes_file.clone(),
        card: game.card.clone(),
        launcher: game.launcher.clone(),
        disc: opts.disc.clone(),
        nand: game.nand.clone(),
        status: status_file.clone(),
        replays: files.replays(),
    };
    let ticket = launch_ticket(&LaunchTicketInput {
        match_found: &m,
        paths: &paths,
        video: &opts.video,
        gecko_codes: gecko_codes.as_deref(),
        codes_hashing: codes_hashing(opts.release.as_deref()),
        save_replays: opts.save_replays,
        music: opts.music,
        delay: opts.delay,
        game: Some(&game.ticket),
    });
    let _ = ppo_common::node_fs::unlink_path(&status_file).await;
    write_private(&ticket_file, &jsv::stringify(&ticket.to_js()).unwrap_or_default()).await?;

    let mut args = vec!["--user".to_string(), files.user()];
    args.extend(opts.extra_args.iter().cloned());
    args.extend(["--batch".to_string(), "--brawlback-ticket".to_string(), ticket_file.clone()]);
    let env = dolphin_env(this_platform());
    log(&format!("Brawlback match {match_id}: starting {} as seat {} of {}", files.dolphin(), js::number_to_string(m.seat() as f64), m.players().len()));
    // The launcher's controller mode lets go of the GameCube adapter first, and stays off it until the match closed.
    let game_open = ppo_common::controller_gate::CONTROLLERS.before_game().await;
    let spawned = match &opts.spawn_process {
        Some(spawn) => spawn(&files.dolphin(), &args, &env),
        None => node_spawn(&files.dolphin(), &args, &env),
    };
    let Spawned { mut events, kill } = spawned;

    let stopped = Arc::new(AtomicBool::new(false));
    let last: Arc<Mutex<Option<DolphinStatus>>> = Arc::default();
    let read_status = {
        let (status_file, match_id, last, log, on_status) = (status_file.clone(), match_id.clone(), last.clone(), log.clone(), opts.on_status.clone());
        move || {
            let (status_file, match_id, last, log, on_status) = (status_file.clone(), match_id.clone(), last.clone(), log.clone(), on_status.clone());
            async move {
                let Some(status) = parse_dolphin_status(&read_text(&status_file).await, &match_id) else { return };
                {
                    let mut held = last.lock().unwrap();
                    if status.sequence <= held.as_ref().map_or(0.0, |l| l.sequence) {
                        return;
                    }
                    *held = Some(status.clone());
                }
                let reason = if status.reason.is_empty() { String::new() } else { format!(" ({})", status.reason) };
                log(&format!("Brawlback match {match_id}: Dolphin says {}{reason}", jsv::js_string(&status.state)));
                if let Some(on_status) = &on_status {
                    on_status(&status);
                }
            }
        }
    };
    let poll = {
        let read_status = read_status.clone();
        tokio::spawn(async move {
            let mut timer = tokio::time::interval(Duration::from_millis(STATUS_POLL_MS));
            timer.tick().await;
            loop {
                timer.tick().await;
                read_status().await;
            }
        })
    };

    let done: BoxFuture<'static, MatchEnd> = {
        let (stopped, files, match_id, last, log) = (stopped.clone(), files.clone(), match_id.clone(), last.clone(), log.clone());
        Box::pin(async move {
            let (exit_code, failure, signal) = match events.recv().await {
                Some(ChildEvent::Error(message)) => (None, Some(message), None),
                Some(ChildEvent::Exit { code, signal }) => (code, None, signal),
                None => (None, Some("the process was lost".to_string()), None),
            };
            drop(game_open);
            poll.abort();
            let was_stopped = stopped.load(Ordering::SeqCst);
            // A crash's log would be rotated away by the next two matches (bug report #490 lost the
            // first of its two crashes): kept as crash-<time>.log, which the bug report sends.
            if !was_stopped && failure.is_none() && is_abnormal_exit(exit_code, signal.as_deref()) {
                if let Some(kept) = keep_crash_log(&join(&[&files.user(), "Logs"]), None).await {
                    log(&format!("Brawlback match {match_id}: kept its log as {kept}"));
                }
            }
            // Dolphin can write its last word and exit between two polls.
            read_status().await;
            let _ = ppo_common::node_fs::unlink_path(&ticket_file).await;
            let _ = ppo_common::node_fs::unlink_path(&status_file).await;
            let status = last.lock().unwrap().clone();
            let started = status.as_ref().is_some_and(|s| s.state_is("started") || s.state_is("stopped"));
            let end = if stopped.load(Ordering::SeqCst) {
                MatchEnd { result: "stopped".into(), started, reason: String::new(), exit_code }
            } else if status.as_ref().is_some_and(|s| s.state_is("failed")) {
                MatchEnd { result: "failed".into(), started: false, reason: status.unwrap().reason, exit_code }
            } else if started {
                MatchEnd { result: "closed".into(), started: true, reason: status.map(|s| s.reason).unwrap_or_default(), exit_code }
            } else {
                MatchEnd { result: "error".into(), started: false, reason: failure.unwrap_or_else(|| "Dolphin closed before the game started".into()), exit_code }
            };
            log(&format!(
                "Brawlback match {match_id}: ended {} (exit code {}) {}",
                end.result,
                exit_code.map_or("none".to_string(), |c| c.to_string()),
                end.reason
            ));
            end
        })
    };
    let done = done.shared();
    // The run goes on whether or not anyone waits for it.
    tokio::spawn(done.clone());
    Ok(MatchRun { ticket, stopped, kill: Arc::new(Mutex::new(kill)), done })
}

/// `fs.promises.writeFile(file, text, { mode: 0o600 })`.
async fn write_private(file: &str, text: &str) -> InstallResult<()> {
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    options.mode(0o600);
    use tokio::io::AsyncWriteExt;
    let mut out = options.open(file).await.map_err(|e| InstallError::io(&e, "open", file))?;
    out.write_all(text.as_bytes()).await.map_err(|e| InstallError::io_call(&e, "write"))?;
    // tokio's File hands the bytes to a thread of its own: write_all can return before they are
    // in the file. fs.promises.writeFile resolves when they are (Dolphin reads the ticket at once).
    out.flush().await.map_err(|e| InstallError::io_call(&e, "write"))?;
    Ok(())
}
