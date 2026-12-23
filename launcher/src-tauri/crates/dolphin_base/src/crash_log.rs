//! Copies of a crashed run's log kept in the User folder (the last few).

use crate::js::cmp_utf16;
use crate::node_path;
use chrono::{DateTime, Datelike, Local, Timelike};
use ppo_common::node_error::NodeError;

/// How many crash logs a User folder keeps.
pub const CRASH_LOGS_KEPT: usize = 3;

/// A run ended abnormally: a non-zero exit code, or killed by a signal (no code).
pub fn is_abnormal_exit(exit_code: Option<i64>, signal: Option<&str>) -> bool {
    exit_code != Some(0) || signal.is_some()
}

/// A run that waited this long in all for reads of the disc image tells the player about the drive.
/// A drive that was asleep takes ~10 s once; more than that is one that keeps the game waiting.
pub const SLOW_DISC_MS: u64 = 15_000;

/// How much of the end of dolphin.log [`slow_disc_ms`] reads.
const SLOW_DISC_LOG_BYTES: u64 = 8 * 1024 * 1024;

/// How long the run's reads of the disc image that took a second or more took in all, from the lines
/// Dolphin's DVDThread writes for them (`DVD: reading 31744 bytes at 0x7c00 of the disc image took
/// 17484 ms (...)`). The game waits for each one. 0 without a log.
pub async fn slow_disc_ms(logs_folder: &str) -> u64 {
    let path = node_path::join(&[logs_folder, "dolphin.log"]);
    tokio::task::spawn_blocking(move || {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        file.seek(SeekFrom::Start(size.saturating_sub(SLOW_DISC_LOG_BYTES)))?;
        let mut bytes = Vec::new();
        file.take(SLOW_DISC_LOG_BYTES).read_to_end(&mut bytes)?;
        Ok::<u64, std::io::Error>(String::from_utf8_lossy(&bytes).lines().filter_map(slow_read_ms).sum())
    })
    .await
    .ok()
    .and_then(Result::ok)
    .unwrap_or(0)
}

fn slow_read_ms(line: &str) -> Option<u64> {
    let (_, read) = line.split_once("DVD: reading ")?;
    let (_, took) = read.split_once(" of the disc image took ")?;
    took.split_once(" ms")?.0.parse().ok()
}

fn stamp(date: &DateTime<Local>) -> String {
    format!(
        "{}-{:02}-{:02}-{:02}{:02}{:02}",
        date.year(),
        date.month(),
        date.day(),
        date.hour(),
        date.minute(),
        date.second()
    )
}

/// Copies the run's dolphin.log to crash-<time>.log next to it and keeps the newest
/// CRASH_LOGS_KEPT of them. Dolphin keeps only the last two runs' logs, so a player who starts the
/// game again after a crash (and quits to send the logs) overwrites the one that shows it
/// (staging feedback 2026-10-11: a zip of two clean runs for a Linux player's crashes).
/// Returns the copy's path, or `None` when there was no log. `now`: `None` is this moment.
pub async fn keep_crash_log(logs_folder: &str, now: Option<DateTime<Local>>) -> Option<String> {
    try_keep_crash_log(logs_folder, now).await.ok().flatten()
}

/// [`keep_crash_log`] with its failure: the delete of an older copy past the kept number
/// (`rm(p, { force: true })`) that fails (a copy another program holds open: EBUSY) is its error.
pub async fn try_keep_crash_log(logs_folder: &str, now: Option<DateTime<Local>>) -> Result<Option<String>, NodeError> {
    keep_log_copy(logs_folder, "crash", CRASH_LOGS_KEPT, now.unwrap_or_else(Local::now)).await
}

/// How many EmissaryRecomp runs' core logs a User folder keeps.
pub const EMISSARY_LOGS_KEPT: usize = 3;

/// Copies an EmissaryRecomp run's dolphin.log (the Brawl Online core in it writes the netplay User
/// folder's, with Dolphin's frame cost and net lines) to emissary-<time>.log next to it and keeps
/// the newest EMISSARY_LOGS_KEPT of them, whatever the exit. Every Dolphin start rotates
/// dolphin.log, so a few Dolphin runs after a recomp session left a bug report without the recomp's
/// own match lines (bug report #409, a Steam Deck's "emissary did not feel good in unranked": only
/// its console.log was left, which has no rollback or frame cost figures).
/// Returns the copy's path, or `None` when there was no log.
pub async fn keep_emissary_log(logs_folder: &str, now: Option<DateTime<Local>>) -> Option<String> {
    try_keep_emissary_log(logs_folder, now).await.ok().flatten()
}

/// [`keep_emissary_log`] with its failure (see [`try_keep_crash_log`]).
pub async fn try_keep_emissary_log(logs_folder: &str, now: Option<DateTime<Local>>) -> Result<Option<String>, NodeError> {
    keep_log_copy(logs_folder, "emissary", EMISSARY_LOGS_KEPT, now.unwrap_or_else(Local::now)).await
}

async fn keep_log_copy(logs_folder: &str, prefix: &str, kept: usize, now: DateTime<Local>) -> Result<Option<String>, NodeError> {
    let dest = node_path::join(&[logs_folder, &format!("{prefix}-{}.log", stamp(&now))]);
    if ppo_common::node_fs::copy_file(node_path::join(&[logs_folder, "dolphin.log"]), &dest, 0).await.is_err() {
        return Ok(None);
    }
    // The stamp sorts by time.
    let mut copies: Vec<String> = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(logs_folder).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&format!("{prefix}-")) && name.ends_with(".log") {
                copies.push(name);
            }
        }
    }
    copies.sort_by(|a, b| cmp_utf16(a, b));
    copies.reverse();
    for name in copies.iter().skip(kept) {
        let force = ppo_common::node_fs::RmOptions { force: true, ..Default::default() };
        ppo_common::node_fs::rm(node_path::join(&[logs_folder, name]), force).await?;
    }
    Ok(Some(dest))
}
