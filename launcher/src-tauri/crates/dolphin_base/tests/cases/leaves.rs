//! The golden file of tests/golden/leaves.json: the hand-off files' text, the codes they take,
//! Dolphin's command lines and the messages for a Dolphin that cannot be used, as recorded.

use crate::support::{assert_json, golden, list, number, read, strings, write, TempDir};
use ppo_core::Platform;
use ppo_dolphin_base::brawl_online_build::{
    is_brawl_online_dolphin_version, is_older_release_dolphin, not_brawl_online_dolphin_message, older_release_dolphin_message,
};
use ppo_dolphin_base::crash_log::is_abnormal_exit;
use ppo_dolphin_base::hand_off_target::{correct_room_code, is_queue_target, queue_of};
use ppo_dolphin_base::input_delay_handoff::{write_input_delay_request, InputDelayChange, INPUT_DELAY_REQUEST_FILE};
use ppo_dolphin_base::last_online_delay::online_delay_of;
use ppo_dolphin_base::netplay_args::{
    build_netplay_dolphin_args, build_playback_dolphin_args, build_render_dolphin_args, render_internal_resolution,
    NetplayArgsInput, NetplayTestMode, PlaybackArgsInput, RenderDolphinSettings,
};
use ppo_dolphin_base::playback_textures::PlaybackTextures;
use ppo_dolphin_base::quit_if_idle::{close_if_idle, QuitIfIdleOptions, QUIT_IF_IDLE_FILE};
use ppo_dolphin_base::repeat_play::{repeats_start, NetplayStart};
use ppo_dolphin_base::room_handoff::{
    is_connect_code, is_hand_off_code, is_room_code, is_ruleset_code, read_game_status, request_path, status_path,
    write_room_request, RoomVisibility,
};
use ppo_dolphin_base::spawn_refused::{spawn_refused_error, SpawnFailure};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

/// The request's text with its random id as the golden file has it.
fn without_id(text: &str, id: &str) -> String {
    text.replace(id, "ID")
}

/// The golden file's paths are the platform's it was made on.
fn same_platform(g: &Value) -> bool {
    let made_on = match g["platform"].as_str().unwrap() {
        "win32" => Platform::Windows,
        "darwin" => Platform::Mac,
        _ => Platform::Linux,
    };
    made_on == Platform::current()
}

#[test]
fn golden_codes() {
    let g = golden("leaves");
    let codes = g["codes"].as_array().unwrap();
    assert!(codes.len() > 100);
    for case in codes {
        let code = case["code"].as_str().unwrap();
        assert_eq!(is_room_code(code), case["room"], "{code}");
        assert_eq!(is_connect_code(code), case["connect"], "{code}");
        assert_eq!(is_ruleset_code(code), case["ruleset"], "{code}");
        assert_eq!(is_hand_off_code(code), case["handOff"], "{code}");
        assert_eq!(is_queue_target(code), case["queueTarget"], "{code}");
        // (queueOf's type takes queue targets; any other code comes back as the queue.)
        let queue = queue_of(code);
        assert_json(&json!({ "queue": queue.queue, "paired": queue.paired }), &case["queueOf"], code);
        assert_eq!(correct_room_code(code), case["corrected"].as_str().unwrap(), "{code}");
    }
}

#[tokio::test]
async fn golden_room_requests() {
    let g = golden("leaves");
    let tmp = TempDir::new("leaves-golden-");
    let dir = tmp.str();
    let cases = g["roomRequests"].as_array().unwrap();
    assert!(cases.len() > 1000);
    let mut written = 0;
    for case in cases {
        let _ = std::fs::remove_file(request_path(&dir));
        let code = case["code"].as_str().unwrap();
        // (Recorded when a create was public or private.)
        let visibility = case["isPrivate"].as_bool().map(|p| if p { RoomVisibility::Private } else { RoomVisibility::Public });
        let result =
            write_room_request(&dir, code, case["at"].as_i64().unwrap(), case["ruleset"].as_str(), visibility).await;
        match result {
            Ok(req) => {
                assert_eq!(without_id(&read(&request_path(&dir)), &req.id), case["text"].as_str().unwrap_or("(an error)"), "{case}");
                let mut returned = serde_json::to_value(&req).unwrap();
                returned["id"] = json!("ID");
                assert_eq!(returned, case["returned"], "{case}");
                written += 1;
            }
            Err(err) => assert_eq!(err.message, case["error"].as_str().unwrap_or("(no error)"), "{case}"),
        }
        assert_eq!(list(&dir), strings(&case["left"]), "{case}");
    }
    assert!(written >= 40, "{written}");
}

#[tokio::test]
async fn golden_game_status() {
    let g = golden("leaves");
    let tmp = TempDir::new("leaves-golden-");
    let dir = tmp.str();
    for case in g["statusReads"].as_array().unwrap() {
        write(&status_path(&dir), case["text"].as_str().unwrap());
        let read = read_game_status(&dir, case["now"].as_i64().unwrap()).await;
        assert_eq!(read.kind(), case["kind"].as_str().unwrap(), "{case}");
        assert_json(&read.status().map(|s| s.value()).unwrap_or(Value::Null), &case["status"], case);
    }
}

#[tokio::test]
async fn golden_input_delay_requests() {
    let g = golden("leaves");
    let tmp = TempDir::new("leaves-golden-");
    let dir = tmp.str();
    let file = tmp.join(&[INPUT_DELAY_REQUEST_FILE]);
    let at = ppo_dolphin_base::js::date_parse("2026-10-20T12:00:00.000Z") as i64;
    let cases = g["inputDelays"].as_array().unwrap();
    assert!(cases.len() > 150);
    for case in cases {
        let _ = std::fs::remove_file(&file);
        let change = InputDelayChange {
            input_delay: case["hasInput"].as_bool().unwrap().then(|| number(&case["inputDelay"])),
            offline_delay: case["hasOffline"].as_bool().unwrap().then(|| number(&case["offlineDelay"])),
        };
        match write_input_delay_request(&dir, change, at).await {
            Ok(req) => assert_eq!(without_id(&read(&file), &req.id), case["text"].as_str().unwrap_or("(an error)"), "{case}"),
            Err(err) => assert_eq!(err.message, case["error"].as_str().unwrap_or("(no error)"), "{case}"),
        }
    }
}

#[tokio::test]
async fn golden_quit_if_idle_requests() {
    let g = golden("leaves");
    for case in g["quitRequests"].as_array().unwrap() {
        let tmp = TempDir::new("leaves-golden-");
        let dir = tmp.str();
        let text: Arc<Mutex<Option<String>>> = Arc::default();
        let clock = Arc::new(AtomicI64::new(1793527200000));
        let logs: Arc<Mutex<Vec<String>>> = Arc::default();
        let opts = QuitIfIdleOptions {
            force: case["force"].as_bool(),
            answer_timeout_ms: Some(300),
            now: Some({
                let clock = clock.clone();
                Arc::new(move || clock.load(Ordering::SeqCst))
            }),
            log: Some({
                let logs = logs.clone();
                Arc::new(move |line: &str| logs.lock().unwrap().push(line.to_string()))
            }),
            sleep: Some({
                let (clock, text, file) = (clock.clone(), text.clone(), tmp.join(&[QUIT_IF_IDLE_FILE]));
                Arc::new(move |ms| {
                    clock.fetch_add(ms as i64, Ordering::SeqCst);
                    let mut text = text.lock().unwrap();
                    if text.is_none() {
                        *text = std::fs::read_to_string(&file).ok();
                    }
                    Box::pin(async {})
                })
            }),
            ..Default::default()
        };
        let closed = close_if_idle(&dir, &|| true, opts).await.unwrap();
        let text = text.lock().unwrap().clone().expect("the request");
        let id: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(without_id(&text, id["id"].as_str().unwrap()), case["text"].as_str().unwrap(), "{case}");
        assert_eq!(closed, case["closed"], "{case}");
        assert_eq!(*logs.lock().unwrap(), strings(&case["logs"]), "{case}");
        assert_eq!(list(&dir), strings(&case["left"]), "{case}");
    }
}

#[test]
fn golden_dolphin_versions() {
    let g = golden("leaves");
    let mut checked = 0;
    for case in g["builds"].as_array().unwrap() {
        let version = case["version"].as_str();
        assert_eq!(is_brawl_online_dolphin_version(version), case["ours"], "{case}");
        assert_eq!(
            not_brawl_online_dolphin_message("C:\\Games\\Dolphin\\Dolphin.exe", version.unwrap_or("")),
            case["notOursMessage"].as_str().unwrap()
        );
        for older in case["older"].as_array().unwrap() {
            let launcher = older["launcher"].as_str().unwrap();
            assert_eq!(is_older_release_dolphin(version, launcher), older["is"], "{version:?} under {launcher}");
            assert_eq!(
                older_release_dolphin_message("/opt/dolphin/dolphin-emu", version.unwrap_or(""), launcher),
                older["message"].as_str().unwrap()
            );
            checked += 1;
        }
    }
    assert!(checked > 200, "{checked}");
}

#[test]
fn golden_refused_starts() {
    let g = golden("leaves");
    if !same_platform(&g) {
        return;
    }
    for case in g["spawns"].as_array().unwrap() {
        let failure =
            SpawnFailure { code: case["code"].as_str().map(str::to_string), message: case["detail"].as_str().unwrap().to_string() };
        let platform = match case["platform"].as_str().unwrap() {
            "win32" => Platform::Windows,
            "darwin" => Platform::Mac,
            _ => Platform::Linux,
        };
        let message = spawn_refused_error(&failure, case["exe"].as_str().unwrap(), platform).map(|err| err.message);
        assert_eq!(message.as_deref(), case["message"].as_str(), "{case}");
    }
}

#[test]
fn golden_command_lines() {
    let g = golden("leaves");
    for case in g["renders"].as_array().unwrap() {
        let resolution = case["resolution"].as_u64().unwrap() as u32;
        assert_eq!(render_internal_resolution(resolution) as u64, case["internal"].as_u64().unwrap());
        let args = build_render_dolphin_args(RenderDolphinSettings { music: case["music"].as_bool().unwrap(), resolution });
        assert_eq!(args, strings(&case["args"]), "{case}");
    }
    if !same_platform(&g) {
        return;
    }
    let cwd = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let expected = |value: &Value| -> Vec<String> { strings(value).iter().map(|arg| arg.replace("<CWD>", &cwd)).collect() };
    let cases = g["netplayArgs"].as_array().unwrap();
    assert!(cases.len() > 150);
    for case in cases {
        let input = NetplayArgsInput {
            user_args: strings(&case["userArgs"]),
            sd_card_image: case["sdCardImage"].as_str().map(str::to_string),
            boot_file: case["bootFile"].as_str().map(str::to_string),
            test_mode: NetplayTestMode {
                active: case["testMode"]["active"].as_bool().unwrap(),
                harness_port: case["testMode"]["harnessPort"].as_u64().map(|port| port as u32),
                dolphin_extra_args: strings(&case["testMode"]["dolphinExtraArgs"]),
            },
        };
        match build_netplay_dolphin_args(&input) {
            Ok(args) => assert_eq!(args, expected(&case["netplay"]), "{case}"),
            Err(err) => assert_eq!(err.message, case["netplayError"].as_str().unwrap_or("(no error)"), "{case}"),
        }
        let textures = case["textures"].as_object().map(|t| PlaybackTextures {
            load_path: t["loadPath"].as_str().unwrap().to_string(),
            prefetch: t.get("prefetch").and_then(Value::as_bool),
        });
        match build_playback_dolphin_args(&PlaybackArgsInput { input, textures }) {
            Ok(args) => assert_eq!(args, expected(&case["playback"]), "{case}"),
            Err(err) => assert_eq!(err.message, case["playbackError"].as_str().unwrap_or("(no error)"), "{case}"),
        }
    }
}

#[test]
fn golden_small_answers() {
    let g = golden("leaves");
    for case in g["abnormal"].as_array().unwrap() {
        assert_eq!(is_abnormal_exit(case["code"].as_i64(), case["signal"].as_str()), case["out"], "{case}");
    }
    for case in g["onlineDelays"].as_array().unwrap() {
        assert_eq!(online_delay_of(&case["status"]).map(i64::from), case["out"].as_i64(), "{case}");
    }
    for case in g["repeats"].as_array().unwrap() {
        let start = case["start"].as_object().map(|s| NetplayStart { boots_game: s["bootsGame"].as_bool().unwrap(), at: s["at"].as_i64().unwrap() });
        let out = repeats_start(start.as_ref(), case["bootsGame"].as_bool().unwrap(), case["now"].as_i64().unwrap());
        assert_eq!(out, case["out"], "{case}");
    }
}
