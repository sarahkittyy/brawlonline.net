//! The cases of this crate's modules, one test module for each (pplus_builds' set-aside cases are
//! in pplus_release.rs, with the functions).

mod http;
mod installers;
mod local_installation;
mod support;
mod zip;

mod brawl_save;
mod bundled_dolphin;
mod collection;
mod disk_space;
mod game_replays;
mod main_folder;
mod move_game_files;
mod paths;
mod pplus_boot_files;
mod pplus_builds;
mod pplus_card_update;
mod pplus_release;
mod pplus_versions;
mod remote_zip;
mod sd_card;
mod sd_card_in_place;

/// `PPLUS_RELEASE.version`.
pub const PPLUS_RELEASE_VERSION: &str = "v3.2.1";

#[test]
fn the_tests_release_version_is_the_pinned_one() {
    assert_eq!(ppo_dolphin_install::pplus_release::pplus_release().version, PPLUS_RELEASE_VERSION);
}
