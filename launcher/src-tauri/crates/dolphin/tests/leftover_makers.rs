//! The leftover snapshot makers: the module's cases, its recorded answers (tests/golden/leftover_makers.json:
//! parsePs, leftoverMakers and deleteOversizedLogs), and endLeftoverMakers with a real process.

use ppo_common::node_path;
use ppo_dolphin::leftover_makers::{delete_oversized_logs, end_leftover_makers, leftover_makers, parse_ps, LogRoot, ProcessInfo};
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const STAND_IN: &str = env!("CARGO_BIN_EXE_ppo-dolphin-stand-in");

fn process(pid: f64, command: String) -> ProcessInfo {
    ProcessInfo { pid, command }
}

fn pids(found: &[ProcessInfo]) -> Vec<f64> {
    found.iter().map(|p| p.pid).collect()
}

mod leftover_snapshot_makers {
    use super::*;

    #[test]
    fn finds_the_recomps_and_dolphins_makers_and_nothing_else() {
        let netplay = node_path::resolve(&["/home/p/.config/Brawl Online/netplay"]);
        let dolphin_maker = node_path::join(&[&netplay, "snapshot-maker"]);
        let emissary_maker = node_path::join(&[&netplay, "emissary-recomp", "snapshot-maker"]);
        let folders = vec![dolphin_maker.clone(), emissary_maker.clone()];
        let processes = vec![
            process(10.0, format!("{} ", node_path::join(&[&emissary_maker, "program", "WiiCompiled"]))),
            process(11.0, format!("/opt/dolphin/dolphin-emu -u {} -b", node_path::join(&[&dolphin_maker, "User"]))),
            // The player's own game, its Dolphin, and folders that only start alike.
            process(12.0, format!("{} ", node_path::join(&[&netplay, "emissary-recomp", "program", "WiiCompiled"]))),
            process(13.0, format!("/opt/dolphin/dolphin-emu -u {}", node_path::join(&[&netplay, "User"]))),
            process(14.0, format!("/usr/bin/cat {dolphin_maker}-old/x")),
            process(15.0, format!("/usr/bin/vim {}", node_path::join(&[&emissary_maker, "UserData", "Config.toml"]))),
        ];
        assert_eq!(pids(&leftover_makers(&processes, &folders, 99.0)), [10.0, 11.0, 15.0]);
        assert_eq!(pids(&leftover_makers(&processes, &folders, 10.0)), [11.0, 15.0]);
    }

    #[test]
    fn reads_ps_output() {
        assert_eq!(
            parse_ps("  123 /Applications/x y/Emissary --flag\n4 /bin/zsh\n\n"),
            [process(123.0, "/Applications/x y/Emissary --flag".into()), process(4.0, "/bin/zsh".into())]
        );
    }
}

/// `fs.writeFileSync(p, ""); fs.truncateSync(p, size)`, and its times set to `mtime_ms` (both, as `utimesSync`).
fn file(root: &Path, rel: &str, size: u64, mtime_ms: Option<f64>) -> String {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let f = std::fs::File::create(&p).unwrap();
    f.set_len(size).unwrap();
    if let Some(ms) = mtime_ms {
        let at = UNIX_EPOCH + Duration::from_secs_f64(ms / 1000.0);
        f.set_times(std::fs::FileTimes::new().set_accessed(at).set_modified(at)).unwrap();
    }
    p.to_string_lossy().into_owned()
}

fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as f64
}

fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

mod oversized_logs {
    use super::*;

    #[tokio::test]
    async fn deletes_the_files_over_the_limit_in_logs_and_its_run_folders_the_players_only_when_not_just_written() {
        let dir = tempfile::Builder::new().prefix("leftover-logs-").tempdir().unwrap();
        let root = dir.path();
        let now = now_ms();
        let old = now - 10.0 * 60_000.0;
        let maker_big = file(root, "maker/Logs/brawl_1_pid2/console.log", 2000, Some(now));
        let maker_small = file(root, "maker/Logs/brawl_3_pid4/console.log", 1000, Some(old));
        let own_big = file(root, "own/Logs/brawl_5_pid6/console.log", 5000, Some(old));
        let own_busy = file(root, "own/Logs/brawl_7_pid8/console.log", 5000, Some(now));
        let flat = file(root, "own/Logs/old.log", 3000, Some(old));
        let deep = file(root, "maker/Logs/brawl_1_pid2/sub/deeper.log", 9000, Some(old));
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let into = lines.clone();
        let at = |p: &[&str]| node_path::join(&[&[root.to_string_lossy().as_ref()], p].concat());
        let freed = delete_oversized_logs(
            &[
                LogRoot { folder: at(&["maker", "Logs"]), own: false },
                LogRoot { folder: at(&["own", "Logs"]), own: true },
                LogRoot { folder: at(&["missing", "Logs"]), own: true },
            ],
            &move |m: &str| into.lock().unwrap().push(m.to_owned()),
            1000,
            now,
        )
        .await;
        assert_eq!(freed, 2000 + 5000 + 3000);
        assert!(!exists(&maker_big));
        assert!(!exists(&own_big));
        assert!(!exists(&flat));
        assert!(exists(&maker_small));
        assert!(exists(&own_busy));
        assert!(exists(&deep));
        assert_eq!(lines.lock().unwrap().len(), 3);
    }
}

/// The golden file: the recorded answers.
fn golden() -> Value {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/leftover_makers.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn processes_of(v: &Value) -> Vec<ProcessInfo> {
    v.as_array().unwrap().iter().map(|p| process(p["pid"].as_f64().unwrap(), p["command"].as_str().unwrap().to_owned())).collect()
}

mod golden_cases {
    use super::*;

    #[test]
    fn ps_output_is_read_as_recorded() {
        let g = golden();
        let cases = g["parsePs"].as_array().unwrap();
        assert!(cases.len() > 100);
        for case in cases {
            let input = case["input"].as_str().unwrap();
            let want = processes_of(&case["output"]);
            assert_eq!(parse_ps(input), want, "parsePs({input:?})");
        }
    }

    /// leftoverMakers on Windows' paths (path.resolve and path.sep are the system's; recorded on Windows).
    #[cfg(windows)]
    #[test]
    fn the_processes_taken_for_makers() {
        let g = golden();
        let cases = g["leftoverMakers"].as_array().unwrap();
        assert!(cases.len() > 10);
        for case in cases {
            let processes = processes_of(&case["processes"]);
            let folders: Vec<String> = case["folders"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_owned()).collect();
            let me = case["self"].as_f64().unwrap();
            let want: Vec<f64> = case["found"].as_array().unwrap().iter().map(|p| p.as_f64().unwrap()).collect();
            assert_eq!(pids(&leftover_makers(&processes, &folders, me)), want, "{}", case["name"]);
        }
    }

    /// deleteOversizedLogs on the recorded tree: the files that go, the lines and the bytes freed (the scratch folder
    /// is `<root>` in both).
    #[tokio::test]
    async fn the_logs_deleted_and_the_lines_logged() {
        let g = golden();
        let case = &g["deleteOversizedLogs"];
        let dir = tempfile::Builder::new().prefix("leftover-logs-").tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let now = case["now"].as_f64().unwrap();
        for f in case["files"].as_array().unwrap() {
            let rel = f["rel"].as_str().unwrap();
            file(dir.path(), rel, f["size"].as_u64().unwrap(), Some(now - f["age"].as_f64().unwrap()));
        }
        let roots: Vec<LogRoot> = case["roots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| LogRoot { folder: node_path::join(&[&root, r["folder"].as_str().unwrap()]), own: r["own"].as_bool().unwrap() })
            .collect();
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let into = lines.clone();
        let freed = delete_oversized_logs(&roots, &move |m: &str| into.lock().unwrap().push(m.to_owned()), case["limit"].as_u64().unwrap(), now).await;
        assert_eq!(freed, case["freed"].as_u64().unwrap());
        let got: Vec<String> = lines.lock().unwrap().iter().map(|l| l.replace(&root, "<root>")).collect();
        let want: Vec<String> = case["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_owned()).collect();
        if cfg!(windows) {
            assert_eq!(got, want);
        } else {
            // (The script ran on Windows: its separators are `\`.)
            assert_eq!(got.len(), want.len());
        }
        for f in case["left"].as_array().unwrap() {
            let rel = f["rel"].as_str().unwrap();
            assert_eq!(exists(&node_path::join(&[&root, rel])), f["there"].as_bool().unwrap(), "{rel}");
        }
    }
}

/// endLeftoverMakers with the stand-in as a leftover maker (the list given, as the test's own
/// `list` parameter allows): it is killed, the line logged, and the answer is how many there were.
#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn a_leftover_maker_is_killed_and_logged() {
    let dir = tempfile::Builder::new().prefix("leftover-makers-").tempdir().unwrap();
    let folder = node_path::join(&[&dir.path().to_string_lossy(), "snapshot-maker"]);
    let options = ppo_common::node_spawn::NodeSpawnOptions {
        stdio: [ppo_common::node_spawn::NodeStdio::Ignore; 3],
        windows_hide: true,
        ..Default::default()
    };
    let child = ppo_common::node_spawn::spawn(STAND_IN, &["--sleep".into(), "60000".into(), "--".into()], &options).unwrap();
    let pid = child.id();
    let command = format!("{} -u {} ", STAND_IN, node_path::join(&[&folder, "User"]));
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let into = lines.clone();
    let listed = vec![process(pid as f64, command.clone()), process(std::process::id() as f64, command.clone())];
    let found = end_leftover_makers(&[folder], &move |m: &str| into.lock().unwrap().push(m.to_owned()), async move { Ok(listed) }).await.unwrap();
    assert_eq!(found, 1);
    let status = tokio::time::timeout(Duration::from_secs(60), child.wait()).await.expect("the stand-in ended").unwrap();
    assert!(!status.success());
    assert_eq!(
        *lines.lock().unwrap(),
        [format!("A game switch snapshot maker an earlier launcher left running (pid {pid}): killed ({})", command.trim())]
    );
}
