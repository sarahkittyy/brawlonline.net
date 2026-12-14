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
