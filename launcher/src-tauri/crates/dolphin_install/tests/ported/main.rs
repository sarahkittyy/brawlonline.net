//! The cases of `launcher/src/dolphin/install/*.test.ts` and `brawlback/remote_zip.test.ts`, one
//! module per test file, each test with the original's name in snake_case.

mod support;
mod zip;

mod brawl_save;
mod disk_space;
mod paths;
mod pplus_builds;
mod pplus_card_update;
mod remote_zip;
mod sd_card;
mod sd_card_in_place;

/// `PPLUS_RELEASE.version` (pplus_release.ts), until that file is ported.
pub const PPLUS_RELEASE_VERSION: &str = "v3.2.1";
