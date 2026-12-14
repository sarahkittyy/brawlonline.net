//! The Dolphin manager as the other modules' setups take it (src/for_others.rs): every trait is
//! implemented, and its methods answer what the manager's own do.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::node_path::join;
use ppo_core::AppInfo;
use ppo_dolphin::manager::{DolphinHost, DolphinManager, MessageBoxOptions};
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_ipc::{Events, RecordedEvents};
use ppo_settings::SettingsManager;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn assert_impl_mods<T: ppo_dolphin_mods::mods_manager::ModsDolphin>() {}
fn assert_impl_mods_setup<T: ppo_dolphin_mods::setup::ModsDolphinSetup>() {}
fn assert_impl_games<T: ppo_dolphin_games::setup::GamesDolphin>() {}
fn assert_impl_brawlback<T: ppo_brawlback::setup::BrawlbackDolphin>() {}
fn assert_impl_emissary<T: ppo_emissary::setup::EmissaryDolphin>() {}
fn assert_impl_game_assets<T: ppo_game_assets::setup::DolphinManagerForGameAssets>() {}
fn assert_impl_game_data<T: ppo_main::check_iso::GameDataDolphin>() {}
fn assert_impl_main<T: ppo_main::setup::DolphinManagerForMain>() {}
fn assert_impl_punch<T: ppo_project_punch::setup::PunchDolphin>() {}
fn assert_impl_settings<T: ppo_settings::DolphinManagerForSettings>() {}
fn assert_impl_settings_installation<T: ppo_settings::DolphinInstallationForSettings>() {}
fn assert_impl_spectate<T: ppo_spectate::setup::SpectateDolphin>() {}

#[test]
fn the_manager_is_what_every_setup_takes() {
    assert_impl_mods::<DolphinManager>();
    assert_impl_mods_setup::<DolphinManager>();
    assert_impl_games::<DolphinManager>();
    assert_impl_brawlback::<DolphinManager>();
    assert_impl_emissary::<DolphinManager>();
    assert_impl_game_assets::<DolphinManager>();
    assert_impl_game_data::<DolphinManager>();
    assert_impl_main::<DolphinManager>();
    assert_impl_punch::<DolphinManager>();
    assert_impl_settings::<DolphinManager>();
    assert_impl_settings_installation::<ppo_dolphin::for_others::SettingsInstallation>();
    assert_impl_spectate::<DolphinManager>();
}

#[derive(Default)]
struct Host {
    env: Mutex<HashMap<String, String>>,
}

impl DolphinHost for Host {
    fn env(&self, name: &str) -> Option<String> {
        self.env.lock().unwrap().get(name).cloned()
    }

    fn show_message_box(&self, _options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        async { 0 }.boxed()
    }
}

struct Case {
    _tmp: tempfile::TempDir,
    dir: String,
    host: Arc<Host>,
    manager: DolphinManager,
}

fn case() -> Case {
    let tmp = tempfile::Builder::new().prefix("for-others-").tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().into_owned();
    let app = AppInfo::for_tests(&dir);
    let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
    let host = Arc::new(Host::default());
    let manager = DolphinManager::new(settings, app, host.clone());
    Case { _tmp: tmp, dir, host, manager }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_folders_are_the_managers() {
    use ppo_main::setup::DolphinManagerForMain;
    let c = case();
    let m = &c.manager;
    let netplay = m.netplay_folder();
    assert_eq!(ppo_dolphin_games::setup::GamesDolphin::netplay_folder(m), netplay);
    assert_eq!(ppo_emissary::setup::EmissaryDolphin::netplay_folder(m), netplay);
    assert_eq!(ppo_project_punch::setup::PunchDolphin::netplay_folder(m), netplay);
    assert_eq!(ppo_brawlback::setup::BrawlbackDolphin::netplay_user_folder(m), m.netplay_user_folder());
    assert_eq!(ppo_brawlback::setup::BrawlbackDolphin::plain_sd_card_image(m), Some(m.plain_sd_card_image()));
    assert_eq!(ppo_dolphin_mods::mods_manager::ModsDolphin::netplay_online_dir(m), m.netplay_online_dir());
    assert_eq!(ppo_spectate::setup::SpectateDolphin::spectate_dir(m).unwrap(), m.spectate_dir());
    assert_eq!(
        ppo_game_assets::setup::DolphinManagerForGameAssets::netplay_sd_card_image(m),
        join(&[&m.netplay_user_folder(), "Wii", "sd.raw"])
    );
    assert_eq!(m.brawlback_user_folder().unwrap(), join(&[&netplay, "brawlback", "client", "Dolphin", "User"]));
    assert_eq!(m.emissary_user_data(false).unwrap(), join(&[&netplay, "emissary-recomp", "UserData"]));
    assert_eq!(m.emissary_user_data(true).unwrap(), join(&[&netplay, "emissary-recomp", "playback", "UserData"]));
    assert_eq!(DolphinManagerForMain::user_folder(m, DolphinLaunchType::Playback).unwrap(), join(&[&c.dir, "userData", "playback", "User"]));
    let installation = ppo_settings::DolphinManagerForSettings::get_installation(m, DolphinLaunchType::Netplay);
    assert_eq!(installation.user_folder(), m.netplay_user_folder());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_build_that_is_not_one_and_the_card_migration() {
    use ppo_dolphin_mods::setup::ModsDolphinSetup;
    let c = case();
    let err = ModsDolphinSetup::launch_plus_family_dolphin(&c.manager, json!(5)).await.unwrap_err();
    assert_eq!(err.name, "TypeError");
    // Nothing to migrate: the promise answers.
    assert_eq!(ppo_dolphin_games::setup::GamesDolphin::start_card_migration(&c.manager).await, Ok(()));
    // Nothing open.
    assert!(!ppo_spectate::setup::SpectateDolphin::is_playback_open(&c.manager, "playback"));
    assert_eq!(ppo_spectate::setup::SpectateDolphin::playback_status(&c.manager, "playback").await, None);
    assert!(!ppo_brawlback::setup::BrawlbackDolphin::running_other_game(&c.manager));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_punchs_removal_keeps_its_own_error() {
    use ppo_project_punch::error::PpError;
    use ppo_project_punch::setup::PunchDolphin;
    let c = case();
    let card = join(&[&c.dir, "punch", "sd.raw"]);
    let failed = PunchDolphin::remove_card_with_emissary_links(&c.manager, card.clone(), Box::new(|| async { Err(PpError::punch("Cannot remove it")) }.boxed()))
        .await
        .unwrap_err();
    assert_eq!(failed.js_string(), "Error: Cannot remove it");
    let ran = Arc::new(AtomicUsize::new(0));
    let r = ran.clone();
    PunchDolphin::remove_card_with_emissary_links(
        &c.manager,
        card,
        Box::new(move || {
            r.fetch_add(1, Ordering::SeqCst);
            async { Ok(()) }.boxed()
        }),
    )
    .await
    .unwrap();
    assert_eq!(ran.load(Ordering::SeqCst), 1);
}

/// Configure through the mods manager's trait (the stand-in as the netplay Dolphin): its close
/// callback and Brawlback's listener of the netplay Dolphin's CLOSED event are called.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn configure_for_the_mods_manager_and_brawlbacks_closed_listener() {
    use ppo_brawlback::setup::BrawlbackDolphin;
    use ppo_dolphin_mods::mods_manager::ModsDolphin;
    let c = case();
    let bin = join(&[&c.dir, "bin"]);
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_ppo-dolphin-stand-in"), join(&[&bin, "Dolphin.exe"])).unwrap();
    c.host.env.lock().unwrap().insert("PPO_DOLPHIN_PATH".into(), join(&[&bin, "Dolphin.exe"]));
    let out = join(&[&c.dir, "started.json"]);
    std::fs::write(join(&[&bin, "stand-in.args"]), format!("--out\n{out}")).unwrap();

    let closed = Arc::new(AtomicUsize::new(0));
    let heard = Arc::new(AtomicUsize::new(0));
    let h = heard.clone();
    BrawlbackDolphin::on_netplay_closed(&c.manager, Arc::new(move || {
        h.fetch_add(1, Ordering::SeqCst);
    }));
    let cl = closed.clone();
    ModsDolphin::configure_netplay_dolphin(
        &c.manager,
        vec!["-e".into(), "game.dol".into()],
        Arc::new(move || {
            cl.fetch_add(1, Ordering::SeqCst);
        }),
    )
    .await
    .unwrap();
    for _ in 0..2400 {
        if closed.load(Ordering::SeqCst) > 0 && heard.load(Ordering::SeqCst) > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(closed.load(Ordering::SeqCst), 1);
    assert_eq!(heard.load(Ordering::SeqCst), 1);
    let started: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(Path::new(&out)).unwrap()).unwrap();
    let argv: Vec<String> = serde_json::from_value(started["argv"].clone()).unwrap();
    assert!(argv.windows(2).any(|w| w == ["-e", "game.dol"]), "{argv:?}");
}
