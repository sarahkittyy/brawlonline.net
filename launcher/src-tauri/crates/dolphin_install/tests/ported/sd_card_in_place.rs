//! sd_card_in_place.test.ts

use crate::support::{delete_on_card, exists, names, read_on_card, size, write, write_on_card, TempDir};
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern, EmptyFat32};
use ppo_dolphin_base::node_path;
use ppo_dolphin_install::sd_card::{sha256, SdFile, SdFileHash};
use ppo_dolphin_install::sd_card_in_place::*;
use ppo_dolphin_install::{BoxFuture, InstallError, InstallResult};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const PLUGIN: &str = "/Cobalt/pf/plugins/PPOnline.rel";
const MENU: &str = "/Cobalt/pf/menu3/data.cmnu";
const STAND_IN: &str = "/Cobalt/pf/stage/melee/STGX_05.pac";

fn menu() -> Vec<u8> {
    pattern(3000, 1)
}

fn plugin() -> Vec<u8> {
    pattern(5000, 2)
}

fn file(sd_path: &str, data: Vec<u8>) -> SdFile {
    SdFile { sd_path: sd_path.to_owned(), data }
}

/// The `beforeEach`: the folder and the card in it.
fn card() -> (TempDir, String) {
    let dir = TempDir::new("card-in-place-");
    let card = dir.join(&["games", "cobalt-x", "sd.raw"]);
    std::fs::create_dir_all(node_path::dirname(&card)).unwrap();
    make_empty_fat32_image(&card, EmptyFat32 { clusters: 70000, ..Default::default() }).unwrap();
    write_on_card(&card, MENU, &menu());
    (dir, card)
}

async fn prepare(card: &str, files: &[SdFile]) -> InPlaceAction {
    prepare_card_in_place(InPlaceOptions::new(card, files)).await.unwrap().action
}

// describe("prepareCardInPlace")

#[tokio::test]
async fn writes_ours_into_the_one_card_keeps_the_cards_own_beside_it_and_puts_it_back_as_it_came() {
    let (_dir, card) = card();
    let fixed_menu = pattern(2900, 3);
    let stand_in = pattern(4000, 4);
    let files = vec![file(PLUGIN, plugin()), file(MENU, fixed_menu.clone()), file(STAND_IN, stand_in.clone())];
    let card_size = size(&card);
    assert_eq!(prepare(&card, &files).await, InPlaceAction::Written);
    assert_eq!(read_on_card(&card, PLUGIN), Some(plugin()));
    assert_eq!(read_on_card(&card, MENU), Some(fixed_menu.clone()));
    assert_eq!(read_on_card(&card, STAND_IN), Some(stand_in));
    // No copy of the card: the folder has the card and what is kept beside it.
    assert_eq!(names(&node_path::dirname(&card)), ["sd.raw", "sd.raw.online"]);
    assert_eq!(size(&card), card_size);

    // Again: nothing to write.
    assert_eq!(prepare(&card, &files).await, InPlaceAction::Unchanged);

    // Play offline: the card as it came.
    assert_eq!(prepare(&card, &[]).await, InPlaceAction::Restored);
    assert_eq!(read_on_card(&card, PLUGIN), None);
    assert_eq!(read_on_card(&card, MENU), Some(menu()));
    assert_eq!(read_on_card(&card, STAND_IN), None);
    assert_eq!(read_in_place_state(&card).await.unwrap().originals, []);

    // And online again.
    assert_eq!(prepare(&card, &files).await, InPlaceAction::Written);
    assert_eq!(read_on_card(&card, MENU), Some(fixed_menu));
}

#[tokio::test]
async fn a_new_plugin_replaces_ours_and_a_file_no_longer_listed_gets_the_cards_own_back() {
    let (_dir, card) = card();
    let fixed_menu = pattern(2900, 3);
    prepare(&card, &[file(PLUGIN, plugin()), file(MENU, fixed_menu)]).await;
    let plugin2 = pattern(6000, 9);
    prepare(&card, &[file(PLUGIN, plugin2.clone())]).await;
    assert_eq!(read_on_card(&card, PLUGIN), Some(plugin2));
    assert_eq!(read_on_card(&card, MENU), Some(menu()));
    // The card's own file of the plugin's path (none) is still the one kept: off, the card has no plugin.
    prepare(&card, &[]).await;
    assert_eq!(read_on_card(&card, PLUGIN), None);
}

#[tokio::test]
async fn writes_the_plugin_back_when_the_card_lost_it_and_refuses_a_change_while_another_game_has_the_card_open() {
    let (_dir, card) = card();
    let files = [file(PLUGIN, plugin())];
    prepare(&card, &files).await;
    delete_on_card(&card, PLUGIN);
    let refused = prepare_card_in_place(InPlaceOptions { in_use: true, ..InPlaceOptions::new(&card, &files) }).await.unwrap_err();
    assert!(refused.is_sd_card_in_use_error());
    assert_eq!(prepare(&card, &files).await, InPlaceAction::Written);
    assert_eq!(read_on_card(&card, PLUGIN), Some(plugin()));
    // In use and already right: used as it is.
    assert_eq!(
        prepare_card_in_place(InPlaceOptions { in_use: true, ..InPlaceOptions::new(&card, &files) }).await.unwrap().action,
        InPlaceAction::Unchanged
    );
}

#[tokio::test]
async fn never_puts_back_a_file_the_card_no_longer_has_as_we_wrote_it_a_new_release_in_its_place() {
    let (_dir, card) = card();
    let fixed_menu = pattern(2900, 3);
    prepare(&card, &[file(MENU, fixed_menu)]).await;
    // The next release's card, without forgetCardInPlace: its own menu.
    let next_menu = pattern(3100, 7);
    write_on_card(&card, MENU, &next_menu);
    prepare(&card, &[]).await;
    assert_eq!(read_on_card(&card, MENU), Some(next_menu));
}

#[tokio::test]
async fn starts_over_after_forget_card_in_place() {
    let (_dir, card) = card();
    prepare(&card, &[file(PLUGIN, plugin())]).await;
    forget_card_in_place(&card).await.unwrap();
    assert!(!exists(&in_place_state_dir(&card)));
    assert_eq!(read_in_place_state(&card).await, None);
}

// describe("recordCardInPlace")

#[tokio::test]
async fn takes_a_card_that_already_has_ours_on_it_with_the_cards_own_files_from_the_card_as_it_came() {
    let (dir, card) = card();
    // The old launcher's copy: the card with the plugin and a fixed menu.
    let copy = dir.join(&["pponline-sd-cobalt-1.35", "sd.raw"]);
    std::fs::create_dir_all(node_path::dirname(&copy)).unwrap();
    std::fs::copy(&card, &copy).unwrap();
    let fixed_menu = pattern(2900, 3);
    write_on_card(&copy, PLUGIN, &plugin());
    write_on_card(&copy, MENU, &fixed_menu);
    record_card_in_place(
        &card,
        &card,
        &[
            SdFileHash { sd_path: PLUGIN.to_owned(), sha256: sha256(&plugin()) },
            SdFileHash { sd_path: MENU.to_owned(), sha256: sha256(&fixed_menu) },
        ],
    )
    .await
    .unwrap();
    std::fs::rename(&copy, &card).unwrap();
    assert_eq!(prepare(&card, &[file(PLUGIN, plugin()), file(MENU, fixed_menu)]).await, InPlaceAction::Unchanged);
    prepare(&card, &[]).await;
    assert_eq!(read_on_card(&card, PLUGIN), None);
    assert_eq!(read_on_card(&card, MENU), Some(menu()));
}

// describe("cardOnlineFiles")

#[tokio::test]
async fn makes_the_files_from_the_card_as_it_came_once_per_key() {
    let (_dir, card) = card();
    let made = AtomicU32::new(0);
    let make = || async {
        made.fetch_add(1, Ordering::SeqCst);
        // What a fix reads: the card's own menu, never ours.
        let mut own = read_on_card(&card, MENU).unwrap();
        own.extend_from_slice(b"fixed");
        Ok(vec![file(MENU, own)])
    };
    let files = card_online_files(&card, "a", make, CardOnlineFiles::default()).await.unwrap();
    let mut all = vec![file(PLUGIN, plugin())];
    all.extend(files.iter().cloned());
    prepare(&card, &all).await;
    assert_eq!(card_online_files(&card, "a", make, CardOnlineFiles::default()).await.unwrap(), files);
    assert_eq!(made.load(Ordering::SeqCst), 1);
    // Another launcher: made again, from the card's own menu (ours came off first).
    let again = card_online_files(&card, "b", make, CardOnlineFiles::default()).await.unwrap();
    assert_eq!(made.load(Ordering::SeqCst), 2);
    assert_eq!(again, files);
}

// describe("a card another program holds without sharing it (bug report #670)")

fn busy() -> InstallError {
    InstallError::new("EBUSY: resource busy or locked").with_code("EBUSY")
}

#[tokio::test]
async fn is_waited_for_until_it_can_be_opened() {
    let tmp = TempDir::new("card-busy-");
    let image = tmp.join(&["sd.raw"]);
    write(&image, "card");
    let refused = Arc::new(AtomicU32::new(0));
    let count = refused.clone();
    let open = move |image: &str| -> BoxFuture<'static, InstallResult<()>> {
        let (count, image) = (count.clone(), image.to_owned());
        Box::pin(async move {
            if count.load(Ordering::SeqCst) < 3 {
                count.fetch_add(1, Ordering::SeqCst);
                return Err(busy());
            }
            std::fs::File::open(&image).map(|_| ()).map_err(|err| InstallError::io(&err, "open", &image))
        })
    };
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let lines = said.clone();
    let log = move |m: String| lines.lock().unwrap().push(m);
    wait_for_card_using(&image, WaitForCard { retry_ms: Some(1.0), log: Some(&log), ..Default::default() }, &open).await.unwrap();
    assert_eq!(refused.load(Ordering::SeqCst), 3);
    assert_eq!(said.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn throws_the_error_once_the_wait_is_over_and_at_once_for_another_error() {
    let tmp = TempDir::new("card-busy-");
    let image = tmp.join(&["sd.raw"]);
    write(&image, "card");
    let calls = Arc::new(AtomicU32::new(0));
    let count = calls.clone();
    let open = move |_image: &str| -> BoxFuture<'static, InstallResult<()>> {
        count.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(busy()) })
    };
    let err = wait_for_card_using(&image, WaitForCard { wait_ms: Some(20.0), retry_ms: Some(5.0), ..Default::default() }, &open)
        .await
        .unwrap_err();
    assert_eq!(err.code(), "EBUSY");
    assert!(calls.load(Ordering::SeqCst) > 1);
    let err = wait_for_card(&tmp.join(&["none.raw"]), WaitForCard { wait_ms: Some(10_000.0), ..Default::default() }).await.unwrap_err();
    assert_eq!(err.code(), "ENOENT");
}
