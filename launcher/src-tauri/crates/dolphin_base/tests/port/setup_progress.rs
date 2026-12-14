//! setup_progress.test.ts

use ppo_dolphin_base::setup_progress::{create_progress_throttle, run_with_progress, ProgressEvents};
use ppo_dolphin_base::types::{DolphinLaunchType, DolphinSetupPhase};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

fn clock() -> (Arc<AtomicI64>, Option<Box<dyn Fn() -> f64 + Send + Sync>>) {
    let now = Arc::new(AtomicI64::new(0));
    let read = now.clone();
    (now, Some(Box::new(move || read.load(Ordering::SeqCst) as f64)))
}

// describe("createProgressThrottle")

#[test]
fn sends_the_first_the_last_and_one_value_per_interval_per_launch_type() {
    let (now, read) = clock();
    let mut send = create_progress_throttle(100.0, read);
    let mut sent: Vec<i32> = Vec::new();
    for i in 0..=20 {
        if send.send(DolphinLaunchType::Netplay, i as f64, 20.0, Some(DolphinSetupPhase::PrepareSdCard)) {
            sent.push(i);
        }
        now.fetch_add(25, Ordering::SeqCst);
    }
    assert_eq!(sent, vec![0, 4, 8, 12, 16, 20]);
    // Another launch type has its own clock.
    assert!(send.send(DolphinLaunchType::Playback, 5.0, 20.0, Some(DolphinSetupPhase::InstallDolphin)));
}

#[test]
fn always_sends_the_first_value_of_a_new_phase() {
    let (now, read) = clock();
    let mut send = create_progress_throttle(100.0, read);
    assert!(send.send(DolphinLaunchType::Netplay, 10.0, 100.0, Some(DolphinSetupPhase::DownloadProjectPlus)));
    now.fetch_add(1, Ordering::SeqCst);
    assert!(!send.send(DolphinLaunchType::Netplay, 20.0, 100.0, Some(DolphinSetupPhase::DownloadProjectPlus)));
    assert!(send.send(DolphinLaunchType::Netplay, 3.0, 100.0, Some(DolphinSetupPhase::VerifyProjectPlus)));
    assert!(!send.send(DolphinLaunchType::Netplay, 4.0, 100.0, Some(DolphinSetupPhase::VerifyProjectPlus)));
    assert!(send.send(DolphinLaunchType::Netplay, 100.0, 100.0, Some(DolphinSetupPhase::VerifyProjectPlus)));
}

// describe("runWithProgress")

fn recorder() -> (Arc<Mutex<Vec<String>>>, ProgressEvents) {
    let events: Arc<Mutex<Vec<String>>> = Arc::default();
    let (a, b, c) = (events.clone(), events.clone(), events.clone());
    let handlers = ProgressEvents {
        start: Box::new(move || a.lock().unwrap().push("start".into())),
        progress: Box::new(move |current, total| b.lock().unwrap().push(format!("{current}/{total}"))),
        complete: Box::new(move || c.lock().unwrap().push("complete".into())),
    };
    (events, handlers)
}

#[tokio::test]
async fn shows_a_step_from_its_first_report_until_it_ends() {
    let (events, handlers) = recorder();
    let result = run_with_progress(
        |on_progress| async move {
            on_progress(0.0, 2.0);
            on_progress(1.0, 2.0);
            on_progress(2.0, 2.0);
            "done"
        },
        handlers,
    )
    .await;
    assert_eq!(result, "done");
    assert_eq!(*events.lock().unwrap(), vec!["start", "0/2", "1/2", "2/2", "complete"]);
}

#[tokio::test]
async fn leaves_the_button_alone_when_the_step_has_nothing_to_do() {
    let (events, handlers) = recorder();
    run_with_progress(|_on_progress| async { "unchanged" }, handlers).await;
    assert!(events.lock().unwrap().is_empty());
}

#[tokio::test]
async fn makes_the_button_ready_again_when_the_step_fails() {
    let (events, handlers) = recorder();
    let result: Result<(), String> = run_with_progress(
        |on_progress| async move {
            on_progress(0.0, 10.0);
            Err("disk full".to_string())
        },
        handlers,
    )
    .await;
    assert_eq!(result, Err("disk full".to_string()));
    assert_eq!(*events.lock().unwrap(), vec!["start", "0/10", "complete"]);
}
