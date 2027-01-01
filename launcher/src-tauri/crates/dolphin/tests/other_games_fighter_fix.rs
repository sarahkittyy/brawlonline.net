//! A downloaded mod of P+ played by Other Games (a lobby, Play offline) on real FAT cards: its card goes back as it
//! came but for the fighter files of its online files (bug report #772: REX's Master Chief's up-tilt KOd at once in an
//! Other Games room, the moveset as it came relocating the hitbox's SDI and flags).

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern, EmptyFat32};
use ppo_common::node_path::{dirname, join};
use ppo_core::AppInfo;
use ppo_dolphin::manager::{DolphinHost, DolphinManager, MessageBoxOptions, TestHooks};
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_install::sd_card::{sha256, PluginBinary};
use ppo_dolphin_mods::fighter_relocs::{stray_collision_relocs, without_relocs};
use ppo_dolphin_mods::plus_family::{PlusFamilyBuild, PlusFamilyCard};
use ppo_ipc::{Events, RecordedEvents};
use ppo_settings::SettingsManager;
use std::sync::Arc;

struct Host;

impl DolphinHost for Host {
    fn show_message_box(&self, _options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        async { 0 }.boxed()
    }
}

const PLUGIN: &str = "/rex_/pf/plugins/PPOnline.rel";
const CHIEF: &str = "/rex_/pf/Fighter/chief/FitChief.pac";
const MARIO: &str = "/rex_/pf/Fighter/mario/FitMario.pac";

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

/// A fighter file (dolphin_mods' tests/cases/fighter_relocs.rs `fighter`): an ARC whose first file is a moveset with a
/// hitbox event whose SDI and flags values are (`stray`) or are not in the relocation table.
fn fighter(stray: bool) -> Vec<u8> {
    let mut data = vec![0u8; 0x50];
    let mut pair = |at: usize, a: u32, b: u32| {
        put32(&mut data, at, a);
        put32(&mut data, at + 4, b);
    };
    pair(0x00, 0x06000300, 0x10);
    pair(0x10, 0, 0x450000);
    pair(0x18, 1, 0);
    pair(0x20, 0, 0x39033a00);
    pair(0x28, 0x00090100, 0x38);
    pair(0x38, 0, 0x10);
    pair(0x40, 0x06010100, 0x48);
    pair(0x48, 2, 0x00);
    let relocs: &[u32] = if stray { &[0x04, 0x1c, 0x24, 0x2c, 0x3c, 0x44, 0x4c] } else { &[0x04, 0x2c, 0x3c, 0x44, 0x4c] };
    let mut table = vec![0u8; relocs.len() * 4];
    for (i, r) in relocs.iter().enumerate() {
        put32(&mut table, 4 * i, *r);
    }
    let body = [data.clone(), table, vec![0u8; 8], b"data\0".to_vec()].concat();
    let mut head = vec![0u8; 0x20];
    let size = (0x20 + body.len()) as u32;
    put32(&mut head, 0, size);
    put32(&mut head, 4, data.len() as u32);
    put32(&mut head, 8, relocs.len() as u32);
    put32(&mut head, 12, 1);
    let mut arc = vec![0u8; 0x60];
    arc[0..4].copy_from_slice(b"ARC\0");
    arc[0x40..0x42].copy_from_slice(&1u16.to_be_bytes());
    put32(&mut arc, 0x44, size);
    [arc, head, body, vec![0u8; 0x20]].concat()
}

fn fixed_chief() -> Vec<u8> {
    let chief = fighter(true);
    without_relocs(&chief, &stray_collision_relocs(&chief)).into_owned()
}

fn read_on_card(image: &str, sd_path: &str) -> Option<Vec<u8>> {
    let mut fat = FatImage::open(image).unwrap();
    let out = if fat.exists(sd_path).unwrap() { Some(fat.read_file(sd_path).unwrap()) } else { None };
    fat.close().unwrap();
    out
}

fn make_card(file: &str) {
    std::fs::create_dir_all(dirname(file)).unwrap();
    make_empty_fat32_image(file, EmptyFat32 { clusters: 70000, ..EmptyFat32::default() }).unwrap();
    let mut vol = Fat32Volume::open_with(file, true).unwrap();
    vol.write_file(CHIEF, &fighter(true)).unwrap();
    vol.write_file(MARIO, &fighter(false)).unwrap();
    vol.close().unwrap();
}

fn card() -> PlusFamilyCard {
    PlusFamilyCard {
        build: PlusFamilyBuild {
            id: "rex-0.5".into(),
            name: "REX".into(),
            folder: "rex_".into(),
            codes: Vec::new(),
            own_launcher: None,
            offline_boot: None,
            catalog_id: None,
            catalog_release: None,
            retired: None,
        },
        key: String::new(),
        boot_file: String::new(),
    }
}

/// A launcher whose one card of REX (`<netplay>/games/rex/sd.raw`) is as it came.
fn case() -> (tempfile::TempDir, DolphinManager, String) {
    let tmp = tempfile::Builder::new().prefix("other-games-fighters-").tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().into_owned();
    let app = AppInfo::for_tests(&dir);
    let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
    let manager = DolphinManager::new(settings, app, Arc::new(Host));
    manager.set_test_hooks(TestHooks {
        load_plugin: Some(Arc::new(|| {
            async { Ok(PluginBinary { data: pattern(5000, 2), sha256: sha256(&pattern(5000, 2)), source: "PPOnline.rel".into() }) }.boxed()
        })),
        ..TestHooks::default()
    });
    let image = join(&[&manager.netplay_folder(), "games", "rex", "sd.raw"]);
    make_card(&image);
    (tmp, manager, image)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lobby_after_play_keeps_the_fixed_moveset_and_takes_the_plugin_off() {
    let (_tmp, manager, image) = case();
    manager.prepare_plus_family_sd_card(&image, &card(), DolphinLaunchType::Netplay, false, false).await.unwrap();
    assert_eq!(read_on_card(&image, CHIEF), Some(fixed_chief()));
    assert!(read_on_card(&image, PLUGIN).is_some());

    manager.plain_downloaded_card(Some(&image), Vec::new(), Some(&card())).await.unwrap();
    assert_eq!(read_on_card(&image, CHIEF), Some(fixed_chief()));
    assert_eq!(read_on_card(&image, MARIO), Some(fighter(false)));
    assert_eq!(read_on_card(&image, PLUGIN), None);

    // Play again: the plugin back on, the moveset as fixed.
    manager.prepare_plus_family_sd_card(&image, &card(), DolphinLaunchType::Netplay, false, false).await.unwrap();
    assert_eq!(read_on_card(&image, CHIEF), Some(fixed_chief()));
    assert!(read_on_card(&image, PLUGIN).is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_never_played_online_gets_the_fixed_moveset_too() {
    let (_tmp, manager, image) = case();
    manager.plain_downloaded_card(Some(&image), Vec::new(), Some(&card())).await.unwrap();
    assert_eq!(read_on_card(&image, CHIEF), Some(fixed_chief()));
    assert_eq!(read_on_card(&image, PLUGIN), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_game_that_is_no_mod_of_p_plus_goes_back_as_it_came() {
    let (_tmp, manager, image) = case();
    manager.prepare_plus_family_sd_card(&image, &card(), DolphinLaunchType::Netplay, false, false).await.unwrap();
    manager.plain_downloaded_card(Some(&image), Vec::new(), None).await.unwrap();
    assert_eq!(read_on_card(&image, CHIEF), Some(fighter(true)));
    assert_eq!(read_on_card(&image, PLUGIN), None);
}
