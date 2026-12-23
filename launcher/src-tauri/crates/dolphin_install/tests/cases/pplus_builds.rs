//! Which Project+ release a card is on (the set-aside cases are in pplus_release.rs, with the
//! functions).

use crate::support::{write, TempDir};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
use ppo_dolphin_install::pplus_builds::*;
use ppo_dolphin_install::sd_card::sha256;

fn info(version: &str) -> Vec<u8> {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<app>\n    <version>{version}</version>\n</app>\n").into_bytes()
}

const OLD: &[u8] = b"codeset 3.1.5";
const OURS: &[u8] = b"codeset 3.2.1";
const NEWER: &[u8] = b"codeset 3.2.1b";

fn builds() -> Vec<PPlusBuild> {
    let build = |release: &str, published_at: &str, codes: &[u8], info_version: &str| PPlusBuild {
        release: release.to_owned(),
        published_at: published_at.to_owned(),
        netplay_gct: sha256(codes),
        netboost_gct: None,
        info_version: Some(info_version.to_owned()),
    };
    vec![
        build("v3.1.5", "2025-10-12", OLD, "3.1"),
        // shares its codes with v3.1.5: named as the first of the two
        build("v3.1.5-2601", "2026-01-27", OLD, "3.1"),
        build("v3.2.1", "2026-10-19", OURS, "3.2"),
        build("v3.2.1b", "2026-10-21", NEWER, "3.2"),
    ]
}

pub fn card(file: &str, files: &[(&str, &[u8])]) {
    make_empty_fat32_image(file, EmptyFat32::default()).unwrap();
    let mut vol = Fat32Volume::open_with(file, true).unwrap();
    for (p, data) in files {
        vol.write_file(p, data).unwrap();
    }
    vol.close().unwrap();
}

/// The `beforeEach`: the folder and the card's path in it.
fn sd() -> (TempDir, String) {
    let dir = TempDir::new("pplus-builds-");
    let sd = dir.join(&["sd.raw"]);
    (dir, sd)
}

async fn other(sd: &str, release: &str) -> Option<String> {
    other_project_plus_build(sd, release, Some(&builds())).await
}

// otherProjectPlusBuild

#[tokio::test]
async fn passes_a_card_on_the_launchers_release() {
    let (_dir, sd) = sd();
    card(&sd, &[("/Project+/NETPLAY.GCT", OURS), ("/Project+/info.xml", &info("3.2"))]);
    assert_eq!(other(&sd, "v3.2.1").await, None);
}

#[tokio::test]
async fn names_an_older_release_by_its_codes_the_first_of_those_that_share_them() {
    let (_dir, sd) = sd();
    card(&sd, &[("/Project+/NETPLAY.GCT", OLD), ("/Project+/info.xml", &info("3.1"))]);
    assert_eq!(other(&sd, "v3.2.1").await.as_deref(), Some("v3.1.5"));
}

#[tokio::test]
async fn names_a_newer_release_too_mixed_releases_desync_either_way() {
    let (_dir, sd) = sd();
    card(&sd, &[("/Project+/NETPLAY.GCT", NEWER), ("/Project+/info.xml", &info("3.2"))]);
    assert_eq!(other(&sd, "v3.2.1").await.as_deref(), Some("v3.2.1b"));
}

#[tokio::test]
async fn names_an_unknown_older_card_by_its_info_xml_version() {
    let (_dir, sd) = sd();
    card(&sd, &[("/Project+/NETPLAY.GCT", b"codeset 3.0.5"), ("/Project+/info.xml", &info("3.0.5"))]);
    assert_eq!(other(&sd, "v3.2.1").await.as_deref(), Some("v3.0.5"));
}

#[tokio::test]
async fn refuses_codes_that_are_no_releases_whatever_info_xml_says() {
    let (_dir, sd) = sd();
    card(&sd, &[("/Project+/NETPLAY.GCT", b"my own codes"), ("/Project+/info.xml", &info("3.2"))]);
    assert_eq!(other(&sd, "v3.2.1").await.as_deref(), Some(CUSTOM_PPLUS_BUILD));
    card(&sd, &[("/Project+/NETPLAY.GCT", b"my own codes"), ("/Project+/info.xml", &info("3.3"))]);
    assert_eq!(other(&sd, "v3.2.1").await.as_deref(), Some(CUSTOM_PPLUS_BUILD));
    card(&sd, &[("/Project+/NETPLAY.GCT", b"my own codes")]);
    assert_eq!(other(&sd, "v3.2.1").await.as_deref(), Some(CUSTOM_PPLUS_BUILD));
}

#[tokio::test]
async fn refuses_the_releases_netplay_codes_with_another_netboost() {
    let (_dir, sd) = sd();
    let mut builds = builds();
    builds[2].netboost_gct = Some(sha256(b"boost 3.2.1"));
    for (boost, want) in [(Some(&b"boost 3.2.1"[..]), None), (Some(b"my own boost"), Some(CUSTOM_PPLUS_BUILD)), (None, Some(CUSTOM_PPLUS_BUILD))] {
        let mut files = vec![("/Project+/NETPLAY.GCT", OURS)];
        files.extend(boost.map(|boost| ("/Project+/NETBOOST.GCT", boost)));
        card(&sd, &files);
        assert_eq!(other_project_plus_build(&sd, "v3.2.1", Some(&builds)).await.as_deref(), want);
    }
}

#[test]
fn names_a_build_in_a_sentence() {
    assert_eq!(pplus_build_name("v3.1.5"), "Project+ v3.1.5");
    assert_eq!(pplus_build_name(CUSTOM_PPLUS_BUILD), "a custom build");
}

#[tokio::test]
async fn leaves_unreadable_cards_and_unknown_launcher_releases_to_the_other_checks() {
    let (dir, sd) = sd();
    assert_eq!(other(&dir.join(&["missing.raw"]), "v3.2.1").await, None);
    write(&sd, "not a card");
    assert_eq!(other(&sd, "v3.2.1").await, None);
    card(&sd, &[("/Project+/NETPLAY.GCT", OLD)]);
    assert_eq!(other(&sd, "v9.9.9").await, None);
}

// pplus_build_fingerprints.json

#[test]
fn knows_the_launchers_release() {
    let ours = pplus_builds().iter().find(|b| b.release == crate::PPLUS_RELEASE_VERSION).unwrap();
    assert!(ours.netboost_gct.is_some());
}

#[test]
fn has_one_fingerprint_per_release() {
    let releases: Vec<&str> = pplus_builds().iter().map(|b| b.release.as_str()).collect();
    let unique: std::collections::BTreeSet<&str> = releases.iter().copied().collect();
    assert_eq!(unique.len(), releases.len());
    for b in pplus_builds() {
        assert!(b.netplay_gct.len() == 64 && b.netplay_gct.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')), "{}", b.netplay_gct);
    }
}

// helpers

#[test]
fn reads_info_xmls_version() {
    assert_eq!(read_info_version(&info("3.2")).as_deref(), Some("3.2"));
    assert_eq!(read_info_version(b"<app></app>"), None);
}

#[test]
fn compares_versions_by_number() {
    assert_eq!(compare_versions("3.1.5", "3.2"), -1);
    assert_eq!(compare_versions("3.2", "v3.2.0"), 0);
    assert_eq!(compare_versions("3.10", "3.9"), 1);
}
