//! The Dolphin instance: its cases, and checks of how the process is started, ended and heard.

use futures::FutureExt;
use ppo_dolphin::instance::{DolphinInstance, PlaybackDolphinInstance, SpawnOptions};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::Duration;
use tokio::sync::oneshot;

const STAND_IN: &str = env!("CARGO_BIN_EXE_ppo-dolphin-stand-in");

/// A stand-in program that writes its arguments, environment and folder to `out` (the rest of the
/// arguments are the launcher's).
fn reporter(out: &Path) -> Vec<String> {
    vec!["--out".into(), out.to_string_lossy().into_owned(), "--".into()]
}

fn read(out: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(out).unwrap()).unwrap()
}

fn env_of(got: &Value, name: &str) -> Option<String> {
    got["env"].as_array().unwrap().iter().find(|pair| pair[0] == name).map(|pair| pair[1].as_str().unwrap().to_owned())
}

fn closed(instance: &DolphinInstance) -> oneshot::Receiver<(Option<i64>, Option<String>)> {
    let (tx, rx) = oneshot::channel();
    let tx = std::sync::Mutex::new(Some(tx));
    instance.once_close(move |code, signal| {
        if let Some(tx) = tx.lock().unwrap().take() {
            let _ = tx.send((code, signal));
        }
        async {}.boxed()
    });
    rx
}

async fn run(instance: &PlaybackDolphinInstance) {
    let closed = closed(instance.instance());
    let request: Map<String, Value> = json!({ "mode": "normal", "replay": "a.brep", "commandId": "c1" }).as_object().unwrap().clone();
    instance.play(request).await.unwrap();
    tokio::time::timeout(Duration::from_secs(60), closed).await.unwrap().unwrap();
}

fn basename(p: &str) -> String {
    Path::new(p).file_name().unwrap().to_string_lossy().into_owned()
}

fn is_comm_file(name: &str) -> bool {
    name.starts_with("playback-comms-") && name.ends_with(".json")
}

mod playback_dolphin_instance {
    use super::*;

    #[tokio::test]
    async fn gives_dolphin_the_comm_file_with_i() {
        let user_data = tempfile::tempdir().unwrap();
        let out = user_data.path().join("dolphin.json");
        let user = user_data.path().to_string_lossy().into_owned();
        run(&PlaybackDolphinInstance::new(&user, STAND_IN, reporter(&out), SpawnOptions::default(), None)).await;
        let got = read(&out);
        assert_eq!(env_of(&got, "BRAWL_ONLINE_REPLAY_COMM"), None);
        let argv: Vec<&str> = got["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        assert_eq!(argv[argv.len() - 2], "-i");
        assert!(is_comm_file(&basename(argv[argv.len() - 1])));
    }

    #[tokio::test]
    async fn gives_emissary_recomp_the_comm_file_in_brawl_online_replay_comm_with_its_environment_and_folder() {
        let user_data = tempfile::tempdir().unwrap();
        let out = user_data.path().join("recomp.json");
        let user = user_data.path().to_string_lossy().into_owned();
        let instance = PlaybackDolphinInstance::new(
            &user,
            STAND_IN,
            reporter(&out),
            SpawnOptions { env: Some(vec![("BRAWL_ONLINE_CORE".into(), "core".into())]), cwd: Some(user.clone()), ignore_output: false, below_normal: false },
            Some("BRAWL_ONLINE_REPLAY_COMM".into()),
        );
        run(&instance).await;
        let got = read(&out);
        assert!(!got["argv"].as_array().unwrap().iter().any(|a| a == "-i"));
        assert!(is_comm_file(&basename(&env_of(&got, "BRAWL_ONLINE_REPLAY_COMM").unwrap())));
        assert_eq!(
            std::fs::canonicalize(got["cwd"].as_str().unwrap()).unwrap(),
            std::fs::canonicalize(user_data.path()).unwrap()
        );
    }
}

// How the process is started, ended and heard.

#[tokio::test]
async fn the_child_gets_the_launchers_environment_with_its_own_added_and_its_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("env.json");
    let mut params = vec!["--exit".to_owned(), "3".to_owned()];
    params.extend(reporter(&out));
    let instance = DolphinInstance::new(STAND_IN, params, SpawnOptions { env: Some(vec![("PPO_EXTRA".into(), "x".into())]), ..Default::default() });
    let closed = closed(&instance);
    instance.start(Some(vec!["-u".into(), "a b".into(), "".into(), "q\"x".into()])).await.unwrap();
    assert!(instance.pid().is_some());
    let (code, signal) = tokio::time::timeout(Duration::from_secs(60), closed).await.unwrap().unwrap();
    assert_eq!((code, signal), (Some(3), None));
    let got = read(&out);
    let argv: Vec<&str> = got["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    assert_eq!(&argv[argv.len() - 4..], &["-u", "a b", "", "q\"x"]);
    assert_eq!(env_of(&got, "PPO_EXTRA").as_deref(), Some("x"));
    assert_eq!(env_of(&got, "PATH").or(env_of(&got, "Path")), std::env::var("PATH").ok());
}

#[tokio::test]
async fn stop_ends_it_as_node_reports_a_kill() {
    let dir = tempfile::tempdir().unwrap();
    let linger = dir.path().join("never");
    let instance = DolphinInstance::new(STAND_IN, vec!["--linger".into(), linger.to_string_lossy().into_owned()], SpawnOptions::default());
    let closed = closed(&instance);
    instance.start(None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    instance.stop();
    let (code, signal) = tokio::time::timeout(Duration::from_secs(60), closed).await.unwrap().unwrap();
    assert_eq!((code, signal.as_deref()), (None, Some("SIGTERM")));
}

#[tokio::test]
async fn a_missing_program_is_nodes_spawn_error() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("Dolphin.exe").to_string_lossy().into_owned();
    let instance = DolphinInstance::new(&exe, vec![], SpawnOptions::default());
    let err = instance.start(None).await.unwrap_err();
    assert_eq!(err.message(), format!("spawn {exe} ENOENT"));
    assert_eq!(instance.pid(), None);
}

#[tokio::test]
async fn a_skin_previews_next_fighter_is_asked_for_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().to_string_lossy().into_owned();
    let instance = PlaybackDolphinInstance::new(&user, STAND_IN, vec!["--sleep".into(), "300".into(), "--".into()], SpawnOptions::default(), None);
    let pick = |n: u32| json!({ "mode": "normal", "preview": true, "commandId": "p", "previewFighter": n }).as_object().unwrap().clone();
    instance.play(pick(1)).await.unwrap();
    // (A replay's next request waits until a second after the last.)
    let asked = std::time::Instant::now();
    instance.play(pick(2)).await.unwrap();
    assert!(asked.elapsed() < Duration::from_millis(500), "{:?}", asked.elapsed());
}

#[tokio::test]
async fn the_playback_files_go_when_it_closes() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().to_string_lossy().into_owned();
    let instance = PlaybackDolphinInstance::new(&user, STAND_IN, vec!["--sleep".into(), "300".into(), "--".into()], SpawnOptions::default(), None);
    let comm = instance.comm_path().to_owned();
    instance.write_chat(Some(&json!({ "lines": [] }))).await.unwrap();
    assert!(Path::new(&format!("{comm}.chat.json")).exists());
    let closed = closed(instance.instance());
    let request: Map<String, Value> = json!({ "mode": "highlights" }).as_object().unwrap().clone();
    instance.play(request).await.unwrap();
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&comm).unwrap()).unwrap();
    assert_eq!(written["mode"], "highlights");
    assert_eq!(written["commandId"].as_str().unwrap().len(), 11);
    tokio::time::timeout(Duration::from_secs(60), closed).await.unwrap().unwrap();
    // (The instance's own listener, added first, deletes them; give it its turn.)
    for _ in 0..100 {
        if !Path::new(&comm).exists() && !Path::new(&format!("{comm}.chat.json")).exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!Path::new(&comm).exists());
    assert!(!Path::new(&format!("{comm}.chat.json")).exists());
}
