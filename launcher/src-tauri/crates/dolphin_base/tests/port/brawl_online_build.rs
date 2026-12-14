//! brawl_online_build.test.ts

use ppo_dolphin_base::brawl_online_build::{is_brawl_online_dolphin_version, is_older_release_dolphin, SILENT_DOLPHIN_VERSION};

// describe("isBrawlOnlineDolphinVersion")

#[test]
fn accepts_our_releases_and_local_builds() {
    assert!(is_brawl_online_dolphin_version(Some("0.1.77")));
    assert!(is_brawl_online_dolphin_version(Some("Project+ Dolphin f61c06a1")));
}

#[test]
fn rejects_project_pluss_slippis_and_stock_dolphin_builds() {
    assert!(!is_brawl_online_dolphin_version(Some("3.2.0")));
    assert!(!is_brawl_online_dolphin_version(Some("3.4.2")));
    assert!(!is_brawl_online_dolphin_version(Some("Dolphin 2512")));
    assert!(!is_brawl_online_dolphin_version(Some("Dolphin 5.0-21088")));
}

#[test]
fn rejects_a_dolphin_that_printed_no_version_project_plus_3_2s_windows_build() {
    assert!(!is_brawl_online_dolphin_version(Some(SILENT_DOLPHIN_VERSION)));
}

#[test]
fn does_not_judge_an_unknown_version() {
    assert!(is_brawl_online_dolphin_version(None));
    assert!(is_brawl_online_dolphin_version(Some("")));
}

// describe("isOlderReleaseDolphin")

#[test]
fn is_a_release_of_ours_older_than_the_launchers_bug_report_643_0_2_36_under_0_2_46() {
    assert!(is_older_release_dolphin(Some("0.2.36"), "0.2.46"));
    assert!(is_older_release_dolphin(Some("Project+ Dolphin v0.2.9"), "0.2.46"));
    assert!(is_older_release_dolphin(Some("0.1.99"), "0.2.0"));
}

#[test]
fn is_not_the_launchers_own_release_a_newer_one_a_local_build_or_an_unknown_version() {
    assert!(!is_older_release_dolphin(Some("0.2.46"), "0.2.46"));
    assert!(!is_older_release_dolphin(Some("0.2.46"), "0.2.46-staging.abc"));
    assert!(!is_older_release_dolphin(Some("0.2.47"), "0.2.46"));
    assert!(!is_older_release_dolphin(Some("Project+ Dolphin f61c06a1"), "0.2.46"));
    assert!(!is_older_release_dolphin(None, "0.2.46"));
}
