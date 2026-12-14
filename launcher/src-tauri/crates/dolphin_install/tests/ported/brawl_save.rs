//! brawl_save.test.ts

use crate::support::{exists, join, names, read, read_text, write, TempDir};
use ppo_dolphin_install::brawl_save::*;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// A banner.bin of the size the game writes (P+ refuses any other), its text `fill` repeated.
fn banner(fill: &str) -> String {
    let size = BRAWL_BANNER_SIZE as usize;
    fill.repeat(size / fill.len() + 1)[..size].to_owned()
}

fn tmp() -> TempDir {
    TempDir::new("brawl-save-")
}

/// A NAND-shaped template like P+'s Sys/NetplaySave (save files, the TMD, the system menu's setting.txt).
fn make_template(root: &str, files: &[(&str, &str)]) {
    let data = brawl_save_dir(root);
    std::fs::create_dir_all(&data).unwrap();
    for (name, text) in files {
        write(&join(&[&data, name]), text);
    }
    write(&join(&[root, "title", "00010000", "52534245", "content", "title.tmd"]), "tmd");
    write(&join(&[root, "title", "00000001", "00000002", "data", "setting.txt"]), "setting");
}

fn read_dir(dir: &str) -> BTreeMap<String, String> {
    names(dir).into_iter().map(|name| (name.clone(), read_text(&join(&[dir, &name])))).collect()
}

fn map(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

async fn ensure(nand: &str, templates: &[String]) -> BrawlSaveResult {
    ensure_brawl_save(EnsureBrawlSave::new(nand, templates)).await.unwrap()
}

fn removed(result: &BrawlSaveResult) -> Vec<String> {
    match result {
        BrawlSaveResult::Seeded { removed, .. } | BrawlSaveResult::NoTemplate { removed, .. } => removed.clone(),
        BrawlSaveResult::Present { .. } => panic!("present"),
    }
}

// describe("ensureBrawlSave")

#[tokio::test]
async fn seeds_an_empty_nand_with_the_templates_save_files_only() {
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    make_template(&template, &[("advsv0.bin", "adv"), ("autosv0.bin", "auto"), ("collect.vff", "vff")]);
    let nand = tmp.join(&["User", "Wii"]);
    let messages = Mutex::new(Vec::new());
    let log = |m: String| messages.lock().unwrap().push(m);
    let templates = [template];

    let result = ensure_brawl_save(EnsureBrawlSave { log: Some(&log), ..EnsureBrawlSave::new(&nand, &templates) }).await.unwrap();

    assert_eq!(result.action(), "seeded");
    assert_eq!(read_dir(&brawl_save_dir(&nand)), map(&[("advsv0.bin", "adv"), ("autosv0.bin", "auto"), ("collect.vff", "vff")]));
    // Dolphin writes the TMD at the disc boot; the system menu's settings are Dolphin's own.
    assert!(!exists(&join(&[&nand, "title", "00010000", "52534245", "content"])));
    assert!(!exists(&join(&[&nand, "title", "00000001"])));
    assert!(!exists(&format!("{}.seeding", brawl_save_dir(&nand))));
    assert!(messages.lock().unwrap().join("\n").contains("Seeded the Brawl save"));
}

#[tokio::test]
async fn never_touches_a_save_the_game_wrote_and_a_second_play_keeps_it() {
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    make_template(&template, &[("advsv0.bin", "template"), ("autosv0.bin", "template"), ("banner.bin", &banner("template"))]);
    let nand = tmp.join(&["Wii"]);
    let templates = [template];
    assert_eq!(ensure(&nand, &templates).await.action(), "seeded");

    // The game saves (a new name tag, its records): the files change and one is added.
    write(&join(&[&brawl_save_dir(&nand), "autosv0.bin"]), "written by the game");
    write(&join(&[&brawl_save_dir(&nand), "net0.bin"]), "new");

    let again = ensure(&nand, &templates).await;
    assert_eq!(again.action(), "present");
    assert_eq!(
        read_dir(&brawl_save_dir(&nand)),
        map(&[("advsv0.bin", "template"), ("autosv0.bin", "written by the game"), ("banner.bin", &banner("template")), ("net0.bin", "new")])
    );
}

#[tokio::test]
async fn replaces_a_save_without_its_banner_which_brawl_can_only_throw_away() {
    // The user's PC 2026-10-15: what an old machine session left of P+'s save. Brawl deleted its
    // own files, then "There is not enough available space in Wii system memory" on every boot.
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    make_template(&template, &[("banner.bin", &banner("banner")), ("filelist.dat", "template"), ("wc24pubk.mod", "template")]);
    let nand = tmp.join(&["Wii"]);
    write(&join(&[&brawl_save_dir(&nand), "filelist.dat"]), "left");
    write(&join(&[&brawl_save_dir(&nand), "wc24pubk.mod"]), "left");
    let messages = Mutex::new(Vec::new());
    let log = |m: String| messages.lock().unwrap().push(m);
    let templates = [template];

    let result = ensure_brawl_save(EnsureBrawlSave { log: Some(&log), ..EnsureBrawlSave::new(&nand, &templates) }).await.unwrap();
    assert_eq!(result.action(), "seeded");
    assert_eq!(removed(&result), ["filelist.dat", "wc24pubk.mod"]);
    assert_eq!(
        read_dir(&brawl_save_dir(&nand)),
        map(&[("banner.bin", &banner("banner")), ("filelist.dat", "template"), ("wc24pubk.mod", "template")])
    );
    assert!(messages.lock().unwrap().join("\n").contains("Removed a Brawl save without banner.bin"));

    // With no template, the folder is emptied so that the game can make its own save.
    let other = tmp.join(&["other"]);
    write(&join(&[&brawl_save_dir(&other), "filelist.dat"]), "left");
    let none = ensure(&other, &[tmp.join(&["missing"])]).await;
    assert_eq!(none.action(), "no-template");
    assert_eq!(removed(&none), ["filelist.dat"]);
    assert_eq!(read_dir(&brawl_save_dir(&other)), map(&[]));
}

#[tokio::test]
async fn with_broken_only_replaces_only_a_save_without_its_banner_bug_report_212() {
    // Play opening Dolphin without a game: what a refused Other Games join left (every file of
    // P+'s save but banner.bin) is replaced; no save, and another build's banner, stay as they are.
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    make_template(&template, &[("advsv0.bin", "template"), ("banner.bin", &banner("template"))]);
    let templates = [template];
    let broken_only = |nand: &'static str| nand;
    let _ = broken_only;

    let broken = tmp.join(&["broken"]);
    for name in ["advsv0.bin", "autosv0.bin", "collect.vff", "net0.bin"] {
        write(&join(&[&brawl_save_dir(&broken), name]), "left");
    }
    let fixed = ensure_brawl_save(EnsureBrawlSave { broken_only: true, ..EnsureBrawlSave::new(&broken, &templates) }).await.unwrap();
    assert_eq!(fixed.action(), "seeded");
    assert_eq!(removed(&fixed), ["advsv0.bin", "autosv0.bin", "collect.vff", "net0.bin"]);
    assert_eq!(read_dir(&brawl_save_dir(&broken)), map(&[("advsv0.bin", "template"), ("banner.bin", &banner("template"))]));

    let empty = tmp.join(&["empty"]);
    let kept = ensure_brawl_save(EnsureBrawlSave { broken_only: true, ..EnsureBrawlSave::new(&empty, &templates) }).await.unwrap();
    assert_eq!(kept.action(), "present");
    assert!(!exists(&brawl_save_dir(&empty)));

    let other = tmp.join(&["other"]);
    write(&join(&[&brawl_save_dir(&other), "banner.bin"]), "8".repeat(61600));
    let kept = ensure_brawl_save(EnsureBrawlSave { broken_only: true, ..EnsureBrawlSave::new(&other, &templates) }).await.unwrap();
    assert_eq!(kept.action(), "present");
    assert_eq!(read_dir(&brawl_save_dir(&other)), map(&[("banner.bin", &"8".repeat(61600))]));
}

#[tokio::test]
async fn keeps_a_partial_save_as_it_is_the_game_decides_what_to_do_with_it() {
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    make_template(&template, &[("advsv0.bin", "template")]);
    let nand = tmp.join(&["Wii"]);
    write(&join(&[&brawl_save_dir(&nand), "banner.bin"]), banner("mine"));

    assert_eq!(ensure(&nand, &[template]).await.action(), "present");
    assert_eq!(read_dir(&brawl_save_dir(&nand)), map(&[("banner.bin", &banner("mine"))]));
}

#[tokio::test]
async fn moves_away_a_save_whose_banner_p_refuses_and_seeds_the_template_bug_report_138() {
    // A 61600-byte banner (eight icons) in the playback NAND: P+ asked "Create save file for
    // Project+?" at every replay, which the playback Dolphin can't answer.
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    make_template(&template, &[("advsv0.bin", "template"), ("banner.bin", &banner("template"))]);
    let user = tmp.join(&["playback", "User"]);
    let nand = join(&[&user, "Wii"]);
    write(&join(&[&brawl_save_dir(&nand), "advsv0.bin"]), "theirs");
    write(&join(&[&brawl_save_dir(&nand), "banner.bin"]), "8".repeat(61600));
    let messages = Mutex::new(Vec::new());
    let log = |m: String| messages.lock().unwrap().push(m);
    let templates = [template];

    let result = ensure_brawl_save(EnsureBrawlSave { log: Some(&log), ..EnsureBrawlSave::new(&nand, &templates) }).await.unwrap();

    assert_eq!(result.action(), "seeded");
    assert_eq!(removed(&result), Vec::<String>::new());
    assert_eq!(read_dir(&brawl_save_dir(&nand)), map(&[("advsv0.bin", "template"), ("banner.bin", &banner("template"))]));
    let backup_root = join(&[&user, "SaveBackups", "RSBE"]);
    let backups = names(&backup_root);
    assert_eq!(backups.len(), 1);
    let BrawlSaveResult::Seeded { backup, .. } = &result else { panic!() };
    assert_eq!(backup.as_deref(), Some(join(&[&backup_root, &backups[0]]).as_str()));
    assert_eq!(read_dir(&join(&[&backup_root, &backups[0]])), map(&[("advsv0.bin", "theirs"), ("banner.bin", &"8".repeat(61600))]));
    assert!(messages.lock().unwrap().join("\n").contains("61600 bytes"));

    // The seeded save is kept from then on.
    assert_eq!(ensure(&nand, &templates).await.action(), "present");
    assert_eq!(names(&backup_root).len(), 1);
}

#[tokio::test]
async fn never_seeds_from_a_template_whose_banner_p_refuses() {
    let tmp = tmp();
    let bad = tmp.join(&["bad"]);
    make_template(&bad, &[("advsv0.bin", "bad"), ("banner.bin", "short")]);
    let good = tmp.join(&["good"]);
    make_template(&good, &[("advsv0.bin", "good"), ("banner.bin", &banner("good"))]);
    let nand = tmp.join(&["Wii"]);

    let result = ensure(&nand, &[bad, good.clone()]).await;
    let BrawlSaveResult::Seeded { from, .. } = &result else { panic!("{result:?}") };
    assert_eq!(*from, brawl_save_dir(&good));
    assert_eq!(read_dir(&brawl_save_dir(&nand)), map(&[("advsv0.bin", "good"), ("banner.bin", &banner("good"))]));
}

#[tokio::test]
async fn fills_the_empty_save_folder_dolphin_creates_at_a_disc_boot() {
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    make_template(&template, &[("advsv0.bin", "adv")]);
    let nand = tmp.join(&["Wii"]);
    std::fs::create_dir_all(brawl_save_dir(&nand)).unwrap();

    assert_eq!(ensure(&nand, &[template]).await.action(), "seeded");
    assert_eq!(read_dir(&brawl_save_dir(&nand)), map(&[("advsv0.bin", "adv")]));
}

#[tokio::test]
async fn redoes_a_copy_that_was_interrupted_the_staging_folder_is_never_taken_for_a_save() {
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    make_template(&template, &[("advsv0.bin", "adv"), ("collect.vff", "vff")]);
    let nand = tmp.join(&["Wii"]);
    write(&join(&[&format!("{}.seeding", brawl_save_dir(&nand)), "advsv0.bin"]), "ad");

    assert_eq!(ensure(&nand, &[template]).await.action(), "seeded");
    assert_eq!(read_dir(&brawl_save_dir(&nand)), map(&[("advsv0.bin", "adv"), ("collect.vff", "vff")]));
}

#[tokio::test]
async fn takes_the_first_template_that_has_a_save_and_reports_when_there_is_none() {
    let tmp = tmp();
    let missing = tmp.join(&["missing"]);
    let empty = tmp.join(&["empty"]);
    std::fs::create_dir_all(brawl_save_dir(&empty)).unwrap();
    let sys = tmp.join(&["Sys", "NetplaySave"]);
    make_template(&sys, &[("advsv0.bin", "from sys")]);
    let nand = tmp.join(&["Wii"]);

    let result = ensure(&nand, &[missing.clone(), empty.clone(), sys.clone()]).await;
    let BrawlSaveResult::Seeded { from, files, .. } = &result else { panic!("{result:?}") };
    assert_eq!((from.as_str(), *files), (brawl_save_dir(&sys).as_str(), 1));

    let none = ensure(&tmp.join(&["other"]), &[missing, empty]).await;
    assert_eq!(none.action(), "no-template");
    assert!(!exists(&brawl_save_dir(&tmp.join(&["other"]))));
}

// describe("withUnlocks (the playback and render NANDs)")

/// An autosv0/1.bin of 0x400 bytes with `unlocks` at 0x08 and 0x244, `other` everywhere else.
fn autosv(unlocks: u8, other: u8) -> Vec<u8> {
    let mut bytes = vec![other; 0x400];
    bytes[0x08..0x40].fill(unlocks);
    bytes[0x244..0x278].fill(unlocks);
    bytes
}

fn write_save(dir: &str, auto: &[u8]) {
    write(&join(&[dir, "banner.bin"]), banner("save"));
    write(&join(&[dir, "autosv0.bin"]), auto);
    write(&join(&[dir, "autosv1.bin"]), auto);
}

#[tokio::test]
async fn replaces_a_save_the_game_made_nothing_unlocked_with_the_template_keeping_it_in_a_backup() {
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    write_save(&brawl_save_dir(&template), &autosv(0x6d, 0));
    let nand = tmp.join(&["playback", "Wii"]);
    write_save(&brawl_save_dir(&nand), &autosv(0, 0));
    let backup_root = tmp.join(&["backups"]);
    let templates = [template.clone()];

    // Play's NANDs (no withUnlocks) keep it: it may be the player's.
    let kept = ensure_brawl_save(EnsureBrawlSave { backup_root: Some(&backup_root), ..EnsureBrawlSave::new(&nand, &templates) }).await;
    assert_eq!(kept.unwrap().action(), "present");

    let messages = Mutex::new(Vec::new());
    let log = |m: String| messages.lock().unwrap().push(m);
    let result = ensure_brawl_save(EnsureBrawlSave {
        backup_root: Some(&backup_root),
        with_unlocks: true,
        log: Some(&log),
        ..EnsureBrawlSave::new(&nand, &templates)
    })
    .await
    .unwrap();
    let BrawlSaveResult::Seeded { from, .. } = &result else { panic!("{result:?}") };
    assert_eq!(*from, brawl_save_dir(&template));
    assert_eq!(read(&join(&[&brawl_save_dir(&nand), "autosv0.bin"])), autosv(0x6d, 0));
    let backups = names(&backup_root);
    assert_eq!(backups.len(), 1);
    assert_eq!(read(&join(&[&backup_root, &backups[0], "autosv0.bin"])), autosv(0, 0));
    assert!(messages.lock().unwrap().join(" ").contains("without the unlocks"));

    // From then on it stays, also once a session wrote its records.
    write(&join(&[&brawl_save_dir(&nand), "autosv0.bin"]), autosv(0x6d, 0x11));
    let again = ensure_brawl_save(EnsureBrawlSave { backup_root: Some(&backup_root), with_unlocks: true, ..EnsureBrawlSave::new(&nand, &templates) })
        .await
        .unwrap();
    assert_eq!(again.action(), "present");
    assert_eq!(names(&backup_root).len(), 1);
}

#[tokio::test]
async fn keeps_a_save_with_every_unlock_of_the_templates_and_more() {
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    write_save(&brawl_save_dir(&template), &autosv(0x6d, 0));
    let nand = tmp.join(&["Wii"]);
    write_save(&brawl_save_dir(&nand), &autosv(0xff, 0x22));
    let templates = [template];

    let result = ensure_brawl_save(EnsureBrawlSave { with_unlocks: true, ..EnsureBrawlSave::new(&nand, &templates) }).await.unwrap();
    assert_eq!(result.action(), "present");
    assert_eq!(read(&join(&[&brawl_save_dir(&nand), "autosv0.bin"])), autosv(0xff, 0x22));
}

#[tokio::test]
async fn replaces_a_save_when_either_copy_lacks_them() {
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    write_save(&brawl_save_dir(&template), &autosv(0x6d, 0));
    let nand = tmp.join(&["Wii"]);
    write_save(&brawl_save_dir(&nand), &autosv(0x6d, 0));
    write(&join(&[&brawl_save_dir(&nand), "autosv1.bin"]), autosv(0x6c, 0));
    let templates = [template];
    let backup_root = tmp.join(&["backups"]);

    let result = ensure_brawl_save(EnsureBrawlSave { backup_root: Some(&backup_root), with_unlocks: true, ..EnsureBrawlSave::new(&nand, &templates) })
        .await
        .unwrap();
    assert_eq!(result.action(), "seeded");
    assert_eq!(read(&join(&[&brawl_save_dir(&nand), "autosv1.bin"])), autosv(0x6d, 0));
}

#[tokio::test]
async fn keeps_the_save_when_the_template_has_no_autosv_files() {
    let tmp = tmp();
    let template = tmp.join(&["NetplaySave"]);
    make_template(&template, &[("advsv0.bin", "adv"), ("banner.bin", &banner("template"))]);
    let nand = tmp.join(&["Wii"]);
    write_save(&brawl_save_dir(&nand), &autosv(0, 0));
    let templates = [template];

    let result = ensure_brawl_save(EnsureBrawlSave { with_unlocks: true, ..EnsureBrawlSave::new(&nand, &templates) }).await.unwrap();
    assert_eq!(result.action(), "present");
}

// describe("lacksUnlocksOf")

#[test]
fn compares_only_the_unlock_bytes_and_only_the_templates_set_bits() {
    let mut template = vec![0u8; 0x300];
    template[0x08] = 0xb6;
    template[0x260] = 0xff;
    let mut save = vec![0u8; 0x300];
    save[0x08] = 0xff;
    save[0x260] = 0xff;
    save[0x100] = 0x55; // a record between them
    assert!(!lacks_unlocks_of(&save, &template));
    save[0x08] = 0xb4;
    assert!(lacks_unlocks_of(&save, &template));
    save[0x08] = 0xb6;
    save[0x260] = 0xfe;
    assert!(lacks_unlocks_of(&save, &template));
    // A short or missing file lacks them.
    assert!(lacks_unlocks_of(&[], &template));
    assert!(!lacks_unlocks_of(&[], &vec![0u8; 0x300]));
}

// describe("nandRootFor")

#[test]
fn is_user_wii_unless_dolphin_ini_sets_nand_root_path() {
    let tmp = tmp();
    let user = tmp.join(&["User"]);
    assert_eq!(nand_root_for(&user, None), join(&[&user, "Wii"]));
    assert_eq!(nand_root_for(&user, Some("  ")), join(&[&user, "Wii"]));
    let custom = tmp.join(&["nand"]);
    assert_eq!(nand_root_for(&user, Some(&custom)), custom);
}
