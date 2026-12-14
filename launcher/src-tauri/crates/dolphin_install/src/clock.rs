//! `Date.now()` and `new Date().toISOString()` for the files of this crate. The time can be
//! fixed, so the golden tests (which compare files that hold a time, and folders named by one)
//! run with the clock their TypeScript script had.

use std::sync::atomic::{AtomicI64, Ordering};

const UNSET: i64 = i64::MIN;
static FIXED: AtomicI64 = AtomicI64::new(UNSET);

/// `Date.now()`.
pub fn date_now() -> f64 {
    match FIXED.load(Ordering::Relaxed) {
        UNSET => ppo_common::js::date_now(),
        fixed => fixed as f64,
    }
}

/// `new Date().toISOString()`.
pub fn iso_now() -> String {
    to_iso_string(date_now())
}

/// `new Date(ms).toISOString()` for a time chrono can hold.
pub fn to_iso_string(ms: f64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|date| date.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_default()
}

/// Tests only: every later [`date_now`] of this process answers `ms` (`None`: the real time again).
#[doc(hidden)]
pub fn fix_for_tests(ms: Option<i64>) {
    FIXED.store(ms.unwrap_or(UNSET), Ordering::Relaxed);
}

/// The date and time the FAT writer stamps new entries with: the fixed clock's, as local time (the
/// original's `new Date()` with `Date` replaced), or the writer's own clock when not fixed.
pub(crate) fn fat_now() -> Option<ppo_brawl_assets::fat32_writer::FatDateTime> {
    use chrono::{Datelike, TimeZone, Timelike};
    match FIXED.load(Ordering::Relaxed) {
        UNSET => None,
        ms => chrono::Local.timestamp_millis_opt(ms).single().map(|d| ppo_brawl_assets::fat32_writer::FatDateTime {
            year: d.year(),
            month: d.month(),
            day: d.day(),
            hours: d.hour(),
            minutes: d.minute(),
            seconds: d.second(),
        }),
    }
}

/// `Fat32Volume.open(image, { writable: true })`, its new entries stamped with [`fat_now`].
pub fn open_writable(image: impl AsRef<std::path::Path>) -> ppo_brawl_assets::js::Result<ppo_brawl_assets::fat32_writer::Fat32Volume> {
    let mut volume = ppo_brawl_assets::fat32_writer::Fat32Volume::open_with(image, true)?;
    volume.set_now(fat_now());
    Ok(volume)
}
