//! One Brawlback match (match.rs). "Our own search, as Brawlback's queue follows it" (the manager's
//! `our_search_of`) is tested with the manager.

use ppo_brawlback::ini_text::{read_ini_value, set_ini_values};
use ppo_brawlback::install::{install_items, platform_package, BrawlbackFiles, PlatformPackage};
use ppo_brawlback::protocol::{MatchFound, TicketVideo, BRAWLBACK_PPLUS_LAUNCHER};
use ppo_brawlback::r#match::*;
use ppo_common::node_path::{basename, dirname, join};
use ppo_dolphin_install::remote_zip::{RemoteZip, ZipEntry};
use ppo_settings::js_json;
use ppo_settings::js_value::JsValue;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

fn found() -> MatchFound {
    let text = r#"{"type":"match_found","contract_version":1,"match_id":"m/1","player_id":"p:1","seat":1,
      "players":[{"player_id":"p:1","display_name":"One","seat":1,"controller_type":"gamecube","controller_tag":"","controller_profile":""},
                 {"player_id":"p2","display_name":"Two","seat":2,"controller_type":"gamecube","controller_tag":"","controller_profile":""}],
      "rendezvous_addr":"127.0.0.1:9","rendezvous_token":"t","expires_at":"2026-12-03T00:00:00Z","test_solo":false,
      "game":"project-plus","input_delay_mode":"safe","frame_boundary":1}"#;
    match js_json::parse(text).unwrap() {
        JsValue::Object(o) => MatchFound(o),
        _ => unreachable!(),
    }
}

#[test]
fn changes_and_adds_values_and_keeps_the_rest_as_it_was() {
    let before = "[Core]\r\nSIDevice0 = 6\r\nGFXBackend = Vulkan\r\n[DSP]\r\nVolume = 100\r\n";
    let after = set_ini_values(before, &[("Core", &[("SIDevice0", "12"), ("SIDevice1", "0")]), ("Interface", &[("ConfirmStop", "False")])]);
    assert_eq!(after, "[Core]\r\nSIDevice0 = 12\r\nGFXBackend = Vulkan\r\nSIDevice1 = 0\r\n[DSP]\r\nVolume = 100\r\n\r\n[Interface]\r\nConfirmStop = False\r\n");
    assert_eq!(set_ini_values("", &[("Core", &[("A", "1")])]), "[Core]\nA = 1\n");
    assert_eq!(read_ini_value(&after, "core", "sidevice0").as_deref(), Some("12"));
    assert_eq!(read_ini_value(&after, "DSP", "SIDevice0"), None);
    assert_eq!(read_ini_value(&after, "Interface", "ConfirmStop").as_deref(), Some("False"));
}

struct Dir {
    dir: tempfile::TempDir,
    files: BrawlbackFiles,
}

fn set_up() -> Dir {
    let dir = tempfile::Builder::new().prefix("brawlback-match-").tempdir().unwrap();
    let files = BrawlbackFiles::new(join(&[&dir.path().to_string_lossy(), "brawlback"]), "Dolphin.exe");
    std::fs::create_dir_all(dirname(&files.game_config())).unwrap();
    std::fs::write(
        files.game_config(),
        r#"{"key":"project-plus","game_id":"ID-Project+ Netplay Launcher","frame_boundary":"vi_begin_field","gecko_codes":"codes.ini","known_good_hashes":[]}"#,
    )
    .unwrap();
    std::fs::write(join(&[&dirname(&files.game_config()), "codes.ini"]), "[Gecko]\r\n").unwrap();
    Dir { dir, files }
}

/// A stand-in process: the test says what it writes to the status file and when it exits.
struct FakeDolphin {
    args: Arc<Mutex<Vec<String>>>,
    exit: Arc<Mutex<Option<mpsc::UnboundedSender<ChildEvent>>>>,
    killed: Arc<AtomicBool>,
    sequence: AtomicU32,
}

impl FakeDolphin {
    fn new() -> Self {
        FakeDolphin { args: Arc::default(), exit: Arc::default(), killed: Arc::default(), sequence: AtomicU32::new(0) }
    }
    fn spawn_process(&self) -> SpawnProcess {
        let (args, exit, killed) = (self.args.clone(), self.exit.clone(), self.killed.clone());
        Arc::new(move |_program: &str, given: &[String], _env: &[(String, String)]| {
            *args.lock().unwrap() = given.to_vec();
            let (tx, rx) = mpsc::unbounded_channel();
            *exit.lock().unwrap() = Some(tx.clone());
            let killed = killed.clone();
            Spawned {
                events: rx,
                kill: Box::new(move || {
                    killed.store(true, Ordering::SeqCst);
                    let _ = tx.send(ChildEvent::Exit { code: None, signal: None });
                }),
            }
        })
    }
    fn args(&self) -> Vec<String> {
        self.args.lock().unwrap().clone()
    }
    fn ticket_file(&self) -> String {
        let args = self.args();
        args[args.iter().position(|a| a == "--brawlback-ticket").unwrap() + 1].clone()
    }
    fn emit_exit(&self, code: Option<i64>) {
        let _ = self.exit.lock().unwrap().as_ref().unwrap().send(ChildEvent::Exit { code, signal: None });
    }
    fn say(&self, state: &str, reason: &str) {
        let ticket: Value = serde_json::from_str(&std::fs::read_to_string(self.ticket_file()).unwrap()).unwrap();
        let sequence = self.sequence.fetch_add(1, Ordering::SeqCst) + 1;
        let status = serde_json::json!({"schemaVersion": 1, "matchId": ticket["match_id"], "sequence": sequence, "state": state, "reason": reason});
        std::fs::write(ticket["status_path"].as_str().unwrap(), status.to_string()).unwrap();
    }
}

fn video() -> TicketVideo {
    TicketVideo { backend: "D3D".into(), internal_resolution: 2.0, aspect_ratio: 5.0, fullscreen: false }
}

async fn until(check: impl Fn() -> bool, what: &str) {
    let end = Instant::now() + Duration::from_secs(60);
    while !check() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn options(d: &Dir, dolphin: &FakeDolphin, disc: &str, save_replays: bool) -> RunMatch {
    let mut opts = RunMatch::new(d.files.clone(), found(), disc, video(), save_replays);
    opts.spawn_process = Some(dolphin.spawn_process());
    opts
}

fn list(folder: &str) -> Vec<String> {
    std::fs::read_dir(folder).map(|e| e.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

#[tokio::test]
async fn gets_a_one_use_ticket_reports_dolphins_states_and_ends_closed_after_a_started_game() {
    let d = set_up();
    let dolphin = FakeDolphin::new();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut opts = options(&d, &dolphin, "D:\\brawl.iso", true);
    opts.extra_args = vec!["-C".into(), "Dolphin.DSP.Volume=0".into()];
    let s = seen.clone();
    opts.on_status = Some(Arc::new(move |status| s.lock().unwrap().push(ppo_brawlback::jsv::js_string(&status.state))));
    let run = run_match(opts).await.unwrap();
    let args = dolphin.args();
    assert_eq!(args[..4], ["--user".to_string(), d.files.user(), "-C".into(), "Dolphin.DSP.Volume=0".into()]);
    assert_eq!(args[args.len() - 3..args.len() - 1], ["--batch".to_string(), "--brawlback-ticket".into()]);
    // Characters of the server's ids that a file name can't have are replaced.
    let name = basename(&dolphin.ticket_file());
    let rest = name.strip_prefix("m_1-p_1-").unwrap().strip_suffix(".json").unwrap();
    let (pid, time) = rest.split_once('-').unwrap();
    assert!(!pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) && !time.is_empty() && time.bytes().all(|b| b.is_ascii_digit()));
    let ticket: Value = serde_json::from_str(&std::fs::read_to_string(dolphin.ticket_file()).unwrap()).unwrap();
    assert_eq!(ticket["match_id"], "m/1");
    assert_eq!(ticket["seat"], 1);
    assert_eq!(ticket["sd_card_path"], d.files.card().as_str());
    assert_eq!(ticket["game_path"], d.files.launcher().as_str());
    assert_eq!(ticket["base_disc_path"], "D:\\brawl.iso");
    assert_eq!(ticket["wii_nand_path"], d.files.nand().as_str());
    assert_eq!(ticket["internal_resolution"], 2);
    assert_eq!(ticket["replay_output_path"], d.files.replays().as_str());
    assert_eq!(ticket["session_fingerprint"], run.ticket.session_fingerprint().as_str());
    assert!(std::path::Path::new(&d.files.nand()).exists());
    assert_eq!(basename(&d.files.launcher()), BRAWLBACK_PPLUS_LAUNCHER);

    dolphin.say("connecting", "");
    until(|| seen.lock().unwrap().contains(&"connecting".to_string()), "the first state").await;
    dolphin.say("started", "");
    until(|| seen.lock().unwrap().contains(&"started".to_string()), "started").await;
    let ticket_file = dolphin.ticket_file();
    dolphin.emit_exit(Some(0));
    assert_eq!(run.done.clone().await, MatchEnd { result: "closed".into(), started: true, reason: String::new(), exit_code: Some(0) });
    assert_eq!(*seen.lock().unwrap(), vec!["connecting".to_string(), "started".to_string()]);
    assert!(!std::path::Path::new(&ticket_file).exists());
    assert!(list(&d.files.tickets()).is_empty());
    // A clean exit keeps no crash log.
    assert!(list(&join(&[&d.files.user(), "Logs"])).is_empty());
    drop(d.dir);
}

#[tokio::test]
async fn keeps_the_log_of_a_match_that_crashed_bug_report_490() {
    let d = set_up();
    let logs = join(&[&d.files.user(), "Logs"]);
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(join(&[&logs, "dolphin.log"]), "the crash\n").unwrap();
    let dolphin = FakeDolphin::new();
    let run = run_match(options(&d, &dolphin, "d", false)).await.unwrap();
    dolphin.say("started", "");
    dolphin.emit_exit(Some(3221225477));
    let end = run.done.clone().await;
    assert_eq!((end.result.as_str(), end.started, end.exit_code), ("closed", true, Some(3221225477)));
    let kept: Vec<String> = list(&logs).into_iter().filter(|n| n.starts_with("crash-")).collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(std::fs::read_to_string(join(&[&logs, &kept[0]])).unwrap(), "the crash\n");
}

#[tokio::test]
async fn ends_failed_with_dolphins_own_reason_read_even_when_written_right_before_it_exits() {
    let d = set_up();
    let dolphin = FakeDolphin::new();
    let run = run_match(options(&d, &dolphin, "d", false)).await.unwrap();
    dolphin.say("failed", "Brawlback rendezvous failed: Timed out");
    dolphin.emit_exit(Some(1));
    assert_eq!(
        run.done.clone().await,
        MatchEnd { result: "failed".into(), started: false, reason: "Brawlback rendezvous failed: Timed out".into(), exit_code: Some(1) }
    );
}

#[tokio::test]
async fn ends_in_error_when_dolphin_goes_without_a_word_and_stopped_when_the_launcher_ends_it() {
    let d = set_up();
    let silent = FakeDolphin::new();
    let first = run_match(options(&d, &silent, "d", false)).await.unwrap();
    silent.emit_exit(Some(3));
    let end = first.done.clone().await;
    assert_eq!((end.result.as_str(), end.started, end.exit_code), ("error", false, Some(3)));

    let ended = FakeDolphin::new();
    let second = run_match(options(&d, &ended, "d", false)).await.unwrap();
    ended.say("started", "");
    second.stop();
    let end = second.done.clone().await;
    assert_eq!((end.result.as_str(), end.started), ("stopped", true));
    assert!(ended.killed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn plays_with_the_players_own_controls_and_video_settings() {
    let d = set_up();
    let ours = join(&[&d.dir.path().to_string_lossy(), "ours"]);
    std::fs::create_dir_all(join(&[&ours, "Config"])).unwrap();
    std::fs::write(
        join(&[&ours, "Config", "Dolphin.ini"]),
        "[Core]\nSIDevice0 = 12\nSIDevice1 = 0\nGFXBackend = Vulkan\n[DSP]\nVolume = 35\n[Display]\nFullscreen = True\n",
    )
    .unwrap();
    std::fs::write(join(&[&ours, "Config", "GFX.ini"]), "[Settings]\nInternalResolution = 3\n").unwrap();
    std::fs::write(join(&[&ours, "Config", "GCPadNew.ini"]), "[GCPad1]\nDevice = XInput/0/Gamepad\n").unwrap();
    let their_config = join(&[&d.files.user(), "Config"]);
    std::fs::create_dir_all(&their_config).unwrap();
    std::fs::write(join(&[&their_config, "Dolphin.ini"]), "[NetPlay]\nEnableInGameChat = True\n").unwrap();

    let none = CarrySettings::default();
    assert_eq!(
        carry_over_settings(&ours, &d.files.user(), &vec![], &none).await.unwrap(),
        TicketVideo { backend: "Vulkan".into(), internal_resolution: 3.0, aspect_ratio: 5.0, fullscreen: true }
    );
    let theirs = std::fs::read_to_string(join(&[&their_config, "Dolphin.ini"])).unwrap();
    assert_eq!(read_ini_value(&theirs, "Core", "SIDevice0").as_deref(), Some("12"));
    assert_eq!(read_ini_value(&theirs, "DSP", "Volume").as_deref(), Some("35"));
    assert_eq!(read_ini_value(&theirs, "Interface", "ConfirmStop").as_deref(), Some("False"));
    assert_eq!(read_ini_value(&theirs, "NetPlay", "EnableInGameChat").as_deref(), Some("True"));
    // Never exclusive fullscreen: their Dolphin crashes switching it (bug reports #442, #490).
    let gfx = std::fs::read_to_string(join(&[&their_config, "GFX.ini"])).unwrap();
    assert_eq!(read_ini_value(&gfx, "Settings", "BorderlessFullscreen").as_deref(), Some("True"));
    assert!(std::fs::read_to_string(join(&[&their_config, "GCPadNew.ini"])).unwrap().contains("XInput/0/Gamepad"));
    // Its log is on (bug report #427), the last match's kept beside the next one's.
    let logger = std::fs::read_to_string(join(&[&their_config, "Logger.ini"])).unwrap();
    assert_eq!(read_ini_value(&logger, "Options", "WriteToFile").as_deref(), Some("True"));
    assert_eq!(read_ini_value(&logger, "Logs", "NETPLAY").as_deref(), Some("True"));
    let logs = join(&[&d.files.user(), "Logs"]);
    std::fs::write(join(&[&logs, "dolphin.log"]), "the last match\n").unwrap();

    // Nothing of ours to read: Brawlback's defaults, and a backend every PC has.
    let nothing = join(&[&d.dir.path().to_string_lossy(), "nothing"]);
    assert_eq!(carry_over_settings(&nothing, &d.files.user(), &vec![], &none).await.unwrap().internal_resolution, 1.0);
    assert_eq!(std::fs::read_to_string(join(&[&logs, "dolphin.prev.log"])).unwrap(), "the last match\n");
    assert!(!std::path::Path::new(&join(&[&logs, "dolphin.log"])).exists());
}

fn zip(names: &[&str]) -> RemoteZip {
    RemoteZip {
        url: String::new(),
        size: 0,
        entries: names.iter().map(|name| ZipEntry { name: name.to_string(), method: 8, crc32: 0, compressed_size: 1, size: 1, offset: 0 }).collect(),
    }
}

fn release_files() -> BrawlbackFiles {
    BrawlbackFiles::new(join(&["X", "brawlback"]), "Dolphin.exe")
}

#[test]
fn takes_dolphin_and_the_game_configs_and_leaves_symbols_other_programs_and_the_configs_sd_cards() {
    let files = release_files();
    let items = install_items(
        &zip(&[
            "Brawlback Client/",
            "Brawlback Client/Brawlback Client.exe",
            "Brawlback Client/.brawlback-release.json",
            "Brawlback Client/Dolphin/Dolphin.exe",
            "Brawlback Client/Dolphin/Dolphin.pdb",
            "Brawlback Client/Dolphin/DolphinTool.exe",
            "Brawlback Client/Dolphin/Updater.exe",
            "Brawlback Client/Dolphin/brawlback-dolphin-nogui.exe",
            "Brawlback Client/Dolphin/Qt6Core.dll",
            "Brawlback Client/Dolphin/Sys/GameSettings/RSBE01.ini",
            "Brawlback Client/Dolphin/User/Launcher/Project+ Netplay Launcher.dol",
            "Brawlback Client/GameConfigs/project-plus/game.json",
            "Brawlback Client/GameConfigs/vbrawl/game.json",
            "Brawlback Client/GameConfigs/vbrawl/vBrawl_V4.raw",
            "Brawlback Client/Dolphin/../../outside.txt",
            "Elsewhere/Dolphin/Qt6Gui.dll",
        ]),
        &files,
        "Dolphin.exe",
    )
    .unwrap();
    let client = files.client();
    let relative: Vec<String> = items.iter().map(|item| ppo_common::node_path::relative(&client, &item.file).split(std::path::MAIN_SEPARATOR).collect::<Vec<_>>().join("/")).collect();
    assert_eq!(
        relative,
        [
            "Dolphin/Dolphin.exe",
            "Dolphin/Qt6Core.dll",
            "Dolphin/Sys/GameSettings/RSBE01.ini",
            "Dolphin/User/Launcher/Project+ Netplay Launcher.dol",
            "GameConfigs/project-plus/game.json",
            "GameConfigs/vbrawl/game.json",
        ]
    );
}

#[test]
fn refuses_a_release_without_a_dolphin_for_this_computer() {
    assert!(install_items(&zip(&["Brawlback Client/Dolphin/Dolphin.AppImage"]), &release_files(), "Dolphin.exe").is_err());
}

#[test]
fn knows_which_platforms_brawlback_has_a_download_for() {
    assert_eq!(
        platform_package("win32", "x64"),
        Some(PlatformPackage { asset: "Brawlback-Windows.zip".into(), platform: "windows".into(), executable: "Dolphin.exe".into() })
    );
    assert_eq!(platform_package("linux", "x64").map(|p| p.asset).as_deref(), Some("Brawlback-Linux.zip"));
    assert_eq!(platform_package("darwin", "arm64"), None);
    assert_eq!(platform_package("linux", "arm64"), None);
}

// ---- our own search, as Brawlback's queue follows it (ourSearchOf) ----

#[test]
fn is_unranked_1v1_only_and_only_while_the_game_is_open() {
    use ppo_brawlback::brawlback::{our_search_of, OurSearch};
    use ppo_social::types::QueueState;
    let since = "2026-12-01T00:00:00Z".to_string();
    let searching = |mode: &str| QueueState::Searching { mode: mode.into(), since: since.clone(), partner: None };
    assert_eq!(our_search_of(Some(&searching("unranked")), true), OurSearch::Searching);
    assert_eq!(our_search_of(Some(&searching("unranked")), false), OurSearch::Idle);
    assert_eq!(our_search_of(Some(&searching("ranked")), true), OurSearch::Idle);
    assert_eq!(our_search_of(Some(&searching("twos")), true), OurSearch::Idle);
    let playing = QueueState::Playing { mode: "unranked".into(), opponents: vec![], game: 1, wins: [0, 0], live_id: None };
    assert_eq!(our_search_of(Some(&playing), true), OurSearch::Playing);
    // `{ queue: null }` and `{}`.
    assert_eq!(our_search_of(None, true), OurSearch::Idle);
}
