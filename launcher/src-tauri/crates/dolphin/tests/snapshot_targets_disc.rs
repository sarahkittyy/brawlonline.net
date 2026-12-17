//! The game switch snapshots made ahead need the Settings disc (bug report #769): a hidden Dolphin boots the game from
//! it, so with no disc image set no game is set up for one (no card job, no target); once one is set, they are.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::node_path::join;
use ppo_core::AppInfo;
use ppo_dolphin::manager::{DolphinHost, DolphinManager, MessageBoxOptions, TestHooks};
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_install::sd_card::PluginBinary;
use ppo_dolphin_install::sd_card_in_place::{InPlaceAction, InPlaceResult};
use ppo_ipc::{Events, RecordedEvents};
use ppo_settings::SettingsManager;
use std::sync::{Arc, Mutex};

struct Host;

impl DolphinHost for Host {
    fn show_message_box(&self, _options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        async { 0 }.boxed()
    }
}

struct Case {
    _tmp: tempfile::TempDir,
    dir: String,
    settings: SettingsManager,
    manager: DolphinManager,
    /// The cards prepareCardInPlace was asked for.
    cards: Arc<Mutex<Vec<String>>>,
}

/// A manager whose P+ card is there (its plugin written by a hook that only records the card).
fn case() -> Case {
    let tmp = tempfile::Builder::new().prefix("snapshot-targets-disc-").tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().into_owned();
    let app = AppInfo::for_tests(&dir);
    let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
    let manager = DolphinManager::new(settings.clone(), app, Arc::new(Host));
    let cards = Arc::new(Mutex::new(Vec::new()));
    let pushed = cards.clone();
    manager.set_test_hooks(TestHooks {
        load_plugin: Some(Arc::new(|| async { Ok(PluginBinary { data: Vec::new(), sha256: "0".repeat(64), source: String::new() }) }.boxed())),
        card_online_files: Some(Arc::new(|_| async { Ok(Vec::new()) }.boxed())),
        prepare_card_in_place: Some(Arc::new(move |image: String| {
            pushed.lock().unwrap().push(image.clone());
            async move { Ok(InPlaceResult { image, action: InPlaceAction::Unchanged }) }.boxed()
        })),
        ..TestHooks::default()
    });
    let card = manager.get_installation(DolphinLaunchType::Netplay).sd_card_image();
    std::fs::create_dir_all(ppo_common::node_path::dirname(&card)).unwrap();
    std::fs::write(&card, "card").unwrap();
    Case { _tmp: tmp, dir, settings, manager, cards }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_disc_image_set_no_game_is_set_up_for_a_snapshot() {
    let case = case();
    assert_eq!(case.manager.snapshot_targets().await.unwrap().len(), 0);
    assert_eq!(*case.cards.lock().unwrap(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_a_disc_image_set_that_is_not_there_no_game_is_set_up_either() {
    let case = case();
    let _ = case.settings.update_setting("isoPath", join(&[&case.dir, "gone.iso"]));
    case.manager.snapshot_targets().await.unwrap();
    assert_eq!(*case.cards.lock().unwrap(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_a_disc_image_set_project_plus_is_set_up() {
    let case = case();
    let iso = join(&[&case.dir, "brawl.iso"]);
    std::fs::write(&iso, "disc").unwrap();
    let _ = case.settings.update_setting("isoPath", &iso);
    // (Its key is read from a real card's codesets: this card has none, so no target, but its card was set up.)
    case.manager.snapshot_targets().await.unwrap();
    let card = case.manager.get_installation(DolphinLaunchType::Netplay).sd_card_image();
    assert_eq!(*case.cards.lock().unwrap(), vec![card]);
}
