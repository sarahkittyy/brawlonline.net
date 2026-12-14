//! Every replay's highlights, for the Replays > Highlights tab (docs/design/highlights.md §6): the
//! .brep files in the replay folders (and below), those already in the highlight cache at once, the
//! others found afterwards, one replay at a time (a first run with a thousand replays must never
//! bog the PC down), each one sent as it is found.
//!
//! Port of launcher/src/replays/highlights/all_highlights.ts.

use std::collections::HashSet;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono_tz::Tz;
use ppo_core::log::Scope;
use serde::Serialize;

use super::highlight_service::{HighlightService, HighlightsError};
use super::types::{AllHighlightsEvent, GameHighlights, ReplayHighlights};
use crate::own_replay_folder::{entries_of, is_replay_name, Kind};
use ppo_common::{js_date, node_path};

const LOG: Scope = Scope::new("highlights");

/// A pause between two replays found in the background, so other work (playing a replay, a game) goes first.
const BETWEEN_REPLAYS_MS: u64 = 50;
/// Folders this deep below a replay folder are not looked in.
const MAX_DEPTH: usize = 4;

fn walk(dir: &str, depth: usize, found: &mut Vec<String>, seen: &mut HashSet<String>) {
    for (name, kind) in entries_of(dir) {
        let full = node_path::join(&[dir, &name]);
        if kind == Kind::Directory && depth < MAX_DEPTH {
            walk(&full, depth + 1, found, seen);
        } else if kind == Kind::File && is_replay_name(&name) && seen.insert(full.clone()) {
            found.push(full);
        }
    }
}

/// The .brep files in `folders` and their subfolders. Reads the folders on the calling thread.
pub fn find_replay_files(folders: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut walked: HashSet<&str> = HashSet::new();
    for folder in folders {
        if !folder.is_empty() && walked.insert(folder) {
            walk(folder, 0, &mut found, &mut seen);
        }
    }
    found
}

/// The five numbers a replay's name starts with ("2026-10-20 1635 ..."): `/^(\d{4})-(\d{2})-(\d{2}) (\d{2})(\d{2})/`.
fn name_date(name: &str) -> Option<[f64; 5]> {
    let bytes = name.as_bytes();
    if bytes.len() < 15 {
        return None;
    }
    let number = |from: usize, to: usize| -> Option<f64> {
        let digits = &bytes[from..to];
        digits.iter().all(u8::is_ascii_digit).then(|| digits.iter().fold(0.0, |n, d| n * 10.0 + (d - b'0') as f64))
    };
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b' ' {
        return None;
    }
    Some([number(0, 4)?, number(5, 7)?, number(8, 10)?, number(11, 13)?, number(13, 15)?])
}

const EPOCH: &str = "1970-01-01T00:00:00.000Z";

/// [`replay_date`] with local time in `tz`.
pub fn replay_date_in(file: &str, tz: &Tz) -> String {
    if let Some([year, month, date, hours, minutes]) = name_date(&node_path::basename(file)) {
        // (Always a time a Date holds: `toISOString` does not throw.)
        return js_date::to_iso_string(js_date::local_date(year, month - 1.0, date, hours, minutes, tz)).unwrap_or_else(|| EPOCH.into());
    }
    let modified = std::fs::metadata(file).and_then(|metadata| metadata.modified());
    match modified {
        // (`new Date(mtimeMs)` drops the fraction; a time no Date holds makes `toISOString` throw.)
        Ok(time) => js_date::to_iso_string(ppo_common::node_fs::time_ms(time).trunc()).unwrap_or_else(|| EPOCH.into()),
        Err(_) => EPOCH.into(),
    }
}

/// When the game was played: from our replays' names ("2026-10-20 1635 ..."), else the file's time.
/// Reads the file's time on the calling thread.
pub fn replay_date(file: &str) -> String {
    replay_date_in(file, &js_date::local_zone())
}

fn has_any(h: &ReplayHighlights) -> bool {
    h.error.as_deref().is_none_or(str::is_empty) && (!h.highlights.is_empty() || !h.clips.is_empty())
}

/// What [`AllHighlights`] asks of the highlight service (`Pick<HighlightService, "cached" | "getHighlights">`).
pub trait HighlightsSource: Send + Sync + 'static {
    /// What a failed `get_highlights` is in the log (`String(err)`).
    type Error: std::fmt::Display + Send;
    fn cached(&self, full_path: &str) -> impl Future<Output = Option<ReplayHighlights>> + Send;
    fn get_highlights(&self, full_path: &str) -> impl Future<Output = Result<ReplayHighlights, Self::Error>> + Send;
}

impl HighlightsSource for HighlightService {
    type Error = HighlightsError;

    fn cached(&self, full_path: &str) -> impl Future<Output = Option<ReplayHighlights>> + Send {
        HighlightService::cached(self, full_path)
    }

    fn get_highlights(&self, full_path: &str) -> impl Future<Output = Result<ReplayHighlights, HighlightsError>> + Send {
        HighlightService::get_highlights(self, full_path)
    }
}

/// `list()`'s answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AllHighlightsList {
    pub games: Vec<GameHighlights>,
    pub pending: i64,
    pub total: i64,
}

struct Inner<S> {
    /// Bumped by every list(): a running fill stops once a newer one starts.
    generation: AtomicU64,
    service: S,
    folders: Box<dyn Fn() -> Vec<String> + Send + Sync>,
    emit: Box<dyn Fn(AllHighlightsEvent) + Send + Sync>,
}

pub struct AllHighlights<S: HighlightsSource> {
    inner: Arc<Inner<S>>,
}

async fn off_thread<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static, otherwise: T) -> T {
    tokio::task::spawn_blocking(job).await.unwrap_or(otherwise)
}

async fn date_of(file: &str) -> String {
    let path = file.to_string();
    off_thread(move || replay_date(&path), EPOCH.into()).await
}

impl<S: HighlightsSource> AllHighlights<S> {
    pub fn new(
        service: S,
        folders: impl Fn() -> Vec<String> + Send + Sync + 'static,
        emit: impl Fn(AllHighlightsEvent) + Send + Sync + 'static,
    ) -> Self {
        AllHighlights { inner: Arc::new(Inner { generation: AtomicU64::new(0), service, folders: Box::new(folders), emit: Box::new(emit) }) }
    }

    /// Every replay's highlights that are known now; the others come as events (`pending` of them).
    pub async fn list(&self) -> AllHighlightsList {
        let generation = self.inner.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let folders = (self.inner.folders)();
        let files = off_thread(move || find_replay_files(&folders), Vec::new()).await;
        let mut games = Vec::new();
        let mut pending = Vec::new();
        for file in &files {
            match self.inner.service.cached(file).await {
                None => pending.push(file.clone()),
                Some(highlights) if has_any(&highlights) => {
                    games.push(GameHighlights { path: file.clone(), date: date_of(file).await, highlights });
                }
                Some(_) => {}
            }
        }
        let (waiting, total) = (pending.len() as i64, files.len() as i64);
        if !pending.is_empty() {
            LOG.info(format!("finding the highlights of {} replays", pending.len()));
            tokio::spawn(fill(self.inner.clone(), generation, pending, total));
        }
        AllHighlightsList { games, pending: waiting, total }
    }
}

async fn fill<S: HighlightsSource>(inner: Arc<Inner<S>>, generation: u64, files: Vec<String>, total: i64) {
    let done0 = total - files.len() as i64;
    for (i, file) in files.iter().enumerate() {
        if generation != inner.generation.load(Ordering::SeqCst) {
            return;
        }
        let mut game = None;
        match inner.service.get_highlights(file).await {
            Ok(highlights) => {
                if has_any(&highlights) {
                    game = Some(GameHighlights { path: file.clone(), date: date_of(file).await, highlights });
                }
            }
            Err(err) => LOG.warn(format!("highlights of {file}: {err}")),
        }
        if generation != inner.generation.load(Ordering::SeqCst) {
            return;
        }
        (inner.emit)(AllHighlightsEvent { game, done: done0 + i as i64 + 1, total });
        tokio::time::sleep(Duration::from_millis(BETWEEN_REPLAYS_MS)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replays_name_starts_with_its_date() {
        assert_eq!(name_date("2026-10-20 1635 Room G1 - a vs b.brep"), Some([2026.0, 10.0, 20.0, 16.0, 35.0]));
        assert_eq!(name_date("0000-99-00 9999"), Some([0.0, 99.0, 0.0, 99.0, 99.0]));
        assert_eq!(name_date("2026-10-20 163"), None);
        assert_eq!(name_date("2026-10-20_1635 x"), None);
        assert_eq!(name_date("2026-1\u{0660}-20 1635 x"), None);
        assert_eq!(name_date(" 2026-10-20 1635"), None);
    }
}
