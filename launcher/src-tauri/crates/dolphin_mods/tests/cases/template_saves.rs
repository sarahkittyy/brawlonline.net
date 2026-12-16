//! Cases of src/template_saves.rs.

use ppo_dolphin_mods::template_saves::*;

use crate::common::TempDir;

const BRAWL: &str = "aaaaaaaaaaaaaaaa";
const NSMB: &str = "bbbbbbbbbbbbbbbb";

fn store(user: &TempDir, hash: &str, title: &str) {
    let data = user.join(&["Saves", hash, "title", "00010000", title, "data"]);
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(std::path::Path::new(&data).join("advsv0.bin"), "save").unwrap();
    std::fs::write(user.join(&["Saves", hash, "fst.bin"]), "meta").unwrap();
}

fn names(dir: &str) -> Vec<String> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

#[tokio::test]
async fn deletes_the_stores_with_a_brawl_save_keeps_other_games_and_other_files_once() {
    let user = TempDir::new("template-saves-");
    store(&user, BRAWL, "52534245");
    store(&user, NSMB, "534d4e45");
    std::fs::create_dir_all(user.join(&["Saves", "not-a-build"])).unwrap();
    assert_eq!(clear_template_seeded_saves(&user.str(), |_| {}).await.unwrap(), vec![BRAWL.to_owned()]);
    let mut got = names(&user.join(&["Saves"]));
    got.sort();
    let mut want = vec![NSMB.to_owned(), TEMPLATE_SAVES_CLEARED.to_owned(), "not-a-build".to_owned()];
    want.sort();
    assert_eq!(got, want);

    // A save the fixed Dolphin made afterwards stays.
    store(&user, BRAWL, "52534245");
    assert_eq!(clear_template_seeded_saves(&user.str(), |_| {}).await.unwrap(), Vec::<String>::new());
    assert!(names(&user.join(&["Saves", BRAWL])).contains(&"title".to_owned()));
}

#[tokio::test]
async fn with_no_saves_yet_marks_the_cleanup_done_so_later_saves_are_kept() {
    let user = TempDir::new("template-saves-");
    assert_eq!(clear_template_seeded_saves(&user.str(), |_| {}).await.unwrap(), Vec::<String>::new());
    assert_eq!(names(&user.join(&["Saves"])), vec![TEMPLATE_SAVES_CLEARED.to_owned()]);
    store(&user, BRAWL, "52534245");
    assert_eq!(clear_template_seeded_saves(&user.str(), |_| {}).await.unwrap(), Vec::<String>::new());
}
