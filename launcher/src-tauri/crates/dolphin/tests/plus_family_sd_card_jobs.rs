//! plus_family_sd_card_jobs.test.ts: DolphinManager's one card of a downloaded mod (install/sd_card_in_place.ts):
//! made ready one job at a time per card, and the game switch snapshots' own (made ahead, `shown` false) not on the
//! Play button.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::node_path::join;
use ppo_core::AppInfo;
use ppo_dolphin::manager::{DolphinHost, DolphinManager, MessageBoxOptions, TestHooks};
use ppo_dolphin_base::types::{DolphinEvent, DolphinEventType, DolphinLaunchType};
use ppo_dolphin_install::sd_card::PluginBinary;
use ppo_dolphin_install::sd_card_in_place::{InPlaceAction, InPlaceResult};
use ppo_dolphin_mods::plus_family::{PlusFamilyBuild, PlusFamilyCard};
use ppo_ipc::{Events, RecordedEvents};
use ppo_settings::SettingsManager;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

/// `dialog.showMessageBox` answers the first button; no window.
struct Host;

impl DolphinHost for Host {
    fn show_message_box(&self, _options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        async { 0 }.boxed()
    }
}

/// Each prepareCardInPlace call: its card and how to end it.
type Calls = Arc<Mutex<Vec<(String, Option<oneshot::Sender<()>>)>>>;

struct Case {
    _tmp: tempfile::TempDir,
    dir: String,
    manager: DolphinManager,
    calls: Calls,
    shown_events: Arc<Mutex<Vec<DolphinEventType>>>,
}

impl Case {
    fn image(&self) -> String {
        join(&[&self.manager.netplay_folder(), "games", "cobalt-x", "sd.raw"])
    }

    fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }

    /// Until the card job has called prepareCardInPlace `n` times (the start reads the disk first), at most a second
    /// as the original's 200 x 5 ms.
    async fn calls(&self, n: usize) {
        for _ in 0..200 {
            if self.count() >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn finish(&self, i: usize) {
        let sender = self.calls.lock().unwrap()[i].1.take().unwrap();
        sender.send(()).unwrap();
    }
}

fn card() -> PlusFamilyCard {
    PlusFamilyCard {
        build: PlusFamilyBuild {
            id: "cobalt-1.35".into(),
            name: "Cobalt 1.35".into(),
            folder: "Cobalt".into(),
            codes: Vec::new(),
            own_launcher: None,
            catalog_id: None,
            catalog_release: None,
            retired: None,
        },
        key: String::new(),
        boot_file: String::new(),
    }
}

fn case() -> Case {
    let tmp = tempfile::Builder::new().prefix("plus-family-sd-").tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().into_owned();
    let app = AppInfo::for_tests(&dir);
    let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
    let manager = DolphinManager::new(settings, app, Arc::new(Host));
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let pushed = calls.clone();
    manager.set_test_hooks(TestHooks {
        load_plugin: Some(Arc::new(|| async { Ok(PluginBinary { data: Vec::new(), sha256: "0".repeat(64), source: String::new() }) }.boxed())),
        card_online_files: Some(Arc::new(|_| async { Ok(Vec::new()) }.boxed())),
        prepare_card_in_place: Some(Arc::new(move |image: String| {
            let (tx, rx) = oneshot::channel();
            pushed.lock().unwrap().push((image.clone(), Some(tx)));
            async move {
                let _ = rx.await;
                Ok(InPlaceResult { image, action: InPlaceAction::Written })
            }
            .boxed()
        })),
        ..TestHooks::default()
    });
    let shown_events = Arc::new(Mutex::new(Vec::new()));
    let shown = shown_events.clone();
    let subscription = manager.subscribe(move |e| match e {
        DolphinEvent::DownloadStart(_) => shown.lock().unwrap().push(DolphinEventType::DownloadStart),
        DolphinEvent::DownloadProgress(_) => shown.lock().unwrap().push(DolphinEventType::DownloadProgress),
        _ => {}
    });
    std::mem::forget(subscription);
    Case { _tmp: tmp, dir, manager, calls, shown_events }
}

/// `_preparePlusFamilySdCard` on its own task (the original's promise runs while the test goes on).
fn prepare(case: &Case, source: String, shown: bool) -> tokio::task::JoinHandle<Result<String, String>> {
    let manager = case.manager.clone();
    tokio::spawn(async move {
        manager.prepare_plus_family_sd_card(&source, &card(), DolphinLaunchType::Netplay, false, shown).await.map_err(|e| e.message)
    })
}

mod a_downloaded_mods_card {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn made_ready_for_a_snapshot_ahead_is_not_on_the_play_button() {
        let case = case();
        let done = prepare(&case, case.image(), false);
        case.calls(1).await;
        case.finish(0);
        assert_eq!(done.await.unwrap(), Ok(case.image()));
        assert_eq!(*case.shown_events.lock().unwrap(), Vec::<DolphinEventType>::new());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn is_made_ready_once_at_a_time_a_play_waits_for_the_snapshots_job_then_checks_the_card_itself() {
        let case = case();
        let ahead = prepare(&case, case.image(), false);
        case.calls(1).await;
        let play = prepare(&case, case.image(), true);
        case.calls(2).await;
        assert_eq!(case.count(), 1);
        case.finish(0);
        ahead.await.unwrap().unwrap();
        case.calls(2).await;
        assert_eq!(case.count(), 2);
        case.finish(1);
        assert_eq!(play.await.unwrap(), Ok(case.image()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn is_never_a_card_the_player_added() {
        let case = case();
        let theirs = join(&[&case.dir, "their REX", "sd.raw"]);
        let err = prepare(&case, theirs, true).await.unwrap().unwrap_err();
        assert!(err.contains("not a game the launcher"), "{err}");
        assert_eq!(case.count(), 0);
    }
}
