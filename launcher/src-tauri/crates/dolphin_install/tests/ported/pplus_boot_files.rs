//! pplus_boot_files.test.ts: describe("Project+'s files a mod needs, read out of its release zip").

use crate::support::{exists, join, names, read, read_text, write, TempDir};
use crate::zip::{file_url, make_zip, source, Recorder};
use ppo_brawl_assets::testing::fat_image::pattern;
use ppo_dolphin_base::node_path;
use ppo_dolphin_install::pplus_boot_files::*;
use ppo_dolphin_install::pplus_release::{launcher_dol_path, netplay_save_store, read_marker, PPlusInstallResult, PPlusRelease, PPlusTarget, PPLUS_LAUNCHER_DOL_ENTRIES};
use ppo_dolphin_install::sd_card::sha256;
use std::collections::HashMap;

fn netplay() -> Vec<u8> {
    pattern(40_000, 1)
}
fn offline() -> Vec<u8> {
    pattern(41_000, 2)
}
fn save() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("title/00010000/52534245/data/advsv0.bin", pattern(9_000, 3)),
        ("title/00010000/52534245/content/title.tmd", pattern(500, 4)),
        ("title/00000001/00000002/data/setting.txt", b"AREA=USA\n".to_vec()),
    ]
}
const CARD_LENGTH: u64 = 3_000_000;

/// The `beforeEach`.
struct Case {
    _dir: TempDir,
    target: PPlusTarget,
    release: PPlusRelease,
    pinned: PPlusBootFiles,
    fetch: Recorder,
}

impl Case {
    fn new() -> Case {
        let dir = TempDir::new("pplus-boot-");
        let mut files = vec![
            source("user/Wii/sd.raw", pattern(CARD_LENGTH as usize, 5), true),
            source(PPLUS_LAUNCHER_DOL_ENTRIES[0], netplay(), false),
            source(PPLUS_LAUNCHER_DOL_ENTRIES[1], offline(), false),
        ];
        files.extend(save().into_iter().map(|(name, data)| source(&format!("Sys/NetplaySave/{name}"), data, false)));
        let zip = make_zip(&files);
        let zip_file = dir.join(&["release.zip"]);
        write(&zip_file, &zip);
        let release = PPlusRelease { version: "v9.9".to_owned(), url: file_url(&zip_file), size: zip.len() as u64, sha256: sha256(&zip), unpacked_size: None };
        let mut lines: Vec<String> = save().iter().map(|(name, data)| format!("{name}={}\n", sha256(data))).collect();
        lines.sort();
        let pinned = PPlusBootFiles {
            launchers: HashMap::from([
                (PPLUS_LAUNCHER_DOL_ENTRIES[0].to_owned(), sha256(&netplay())),
                (PPLUS_LAUNCHER_DOL_ENTRIES[1].to_owned(), sha256(&offline())),
            ]),
            save_template: sha256(lines.concat().as_bytes()),
        };
        let target = PPlusTarget::new(dir.join(&["User"]), dir.join(&["pplus"]), dir.join(&["pplus", "downloads"]));
        Case { _dir: dir, target, release, pinned, fetch: Recorder::default() }
    }

    fn options<'a>(&'a self, pinned: &'a PPlusBootFiles) -> InstallProjectPlusBootFiles<'a> {
        InstallProjectPlusBootFiles { release: Some(&self.release), pinned: Some(pinned), fetch: Some(&self.fetch), ..InstallProjectPlusBootFiles::new(&self.target) }
    }
}

#[tokio::test]
async fn gets_the_launcher_files_and_the_save_template_not_the_card_and_marks_the_release() {
    let c = Case::new();
    assert_eq!(
        missing_project_plus_boot_files(&c.target, Some(&c.release)).await,
        ["Launcher/Project+ Netplay Launcher.dol", "Launcher/Project+ Offline Launcher.dol", "NetplaySave"]
    );
    let mut progress: Vec<(u64, u64)> = Vec::new();
    let mut on_progress = |current: u64, total: u64| progress.push((current, total));
    let result = install_project_plus_boot_files(InstallProjectPlusBootFiles { on_progress: Some(&mut on_progress), ..c.options(&c.pinned) }).await.unwrap();
    assert_eq!(result, PPlusInstallResult::Installed);
    assert!(read(&launcher_dol_path(&c.target.user_folder, PPLUS_LAUNCHER_DOL_ENTRIES[0])) == netplay());
    assert!(read(&launcher_dol_path(&c.target.user_folder, PPLUS_LAUNCHER_DOL_ENTRIES[1])) == offline());
    assert_eq!(save_template_digest(&netplay_save_store(&c.target.store_dir)).await.unwrap(), c.pinned.save_template);
    let marker = read_marker(&c.target.store_dir).await.unwrap();
    assert_eq!((marker.version.as_str(), &marker.sha256), ("v9.9", &c.release.sha256));
    assert!(!exists(&join(&[&c.target.user_folder, "Wii", "sd.raw"])));
    // Only Range requests, none of them over the card's bytes.
    let range = regex::Regex::new(r"^bytes=(\d+)-(\d+)$").unwrap();
    let ranges = c.fetch.requests();
    assert!(ranges.iter().all(|r| range.is_match(r)), "{ranges:?}");
    let read_bytes: u64 = ranges[2..]
        .iter()
        .map(|r| {
            let found = range.captures(r).unwrap();
            let (from, to): (u64, u64) = (found[1].parse().unwrap(), found[2].parse().unwrap());
            to - from + 1
        })
        .sum();
    assert!(read_bytes < CARD_LENGTH);
    let last = progress[progress.len() - 1];
    assert_eq!(last.0, last.1);
    assert_eq!(missing_project_plus_boot_files(&c.target, Some(&c.release)).await, Vec::<String>::new());
    assert_eq!(install_project_plus_boot_files(c.options(&c.pinned)).await.unwrap(), PPlusInstallResult::Present);
    // Nothing left behind of the staging.
    assert_eq!(names(&c.target.download_dir), Vec::<String>::new());
}

#[tokio::test]
async fn keeps_a_launcher_file_that_is_there_and_gets_only_what_is_missing() {
    let c = Case::new();
    let kept = launcher_dol_path(&c.target.user_folder, PPLUS_LAUNCHER_DOL_ENTRIES[0]);
    std::fs::create_dir_all(node_path::dirname(&kept)).unwrap();
    write(&kept, "the player's own");
    install_project_plus_boot_files(c.options(&c.pinned)).await.unwrap();
    assert_eq!(read_text(&kept), "the player's own");
    assert!(exists(&launcher_dol_path(&c.target.user_folder, PPLUS_LAUNCHER_DOL_ENTRIES[1])));
}

#[tokio::test]
async fn refuses_files_that_are_not_the_releases_and_puts_nothing_in_place() {
    let c = Case::new();
    let mut wrong = c.pinned.clone();
    wrong.launchers.insert(PPLUS_LAUNCHER_DOL_ENTRIES[0].to_owned(), "0".repeat(64));
    let err = install_project_plus_boot_files(c.options(&wrong)).await.unwrap_err();
    assert!(err.message.contains("is not the release's"), "{}", err.message);
    assert!(!exists(&launcher_dol_path(&c.target.user_folder, PPLUS_LAUNCHER_DOL_ENTRIES[0])));
    assert!(!exists(&netplay_save_store(&c.target.store_dir)));
    assert_eq!(read_marker(&c.target.store_dir).await, None);

    let wrong = PPlusBootFiles { save_template: "0".repeat(64), ..c.pinned.clone() };
    let err = install_project_plus_boot_files(c.options(&wrong)).await.unwrap_err();
    assert!(err.message.contains("save template"), "{}", err.message);
    assert!(!exists(&netplay_save_store(&c.target.store_dir)));
}

#[tokio::test]
async fn refuses_a_download_of_another_size_than_the_releases() {
    let c = Case::new();
    let release = PPlusRelease { size: c.release.size + 1, ..c.release.clone() };
    let err = install_project_plus_boot_files(InstallProjectPlusBootFiles { release: Some(&release), ..c.options(&c.pinned) }).await.unwrap_err();
    assert!(err.message.contains("bytes, not"), "{}", err.message);
}
