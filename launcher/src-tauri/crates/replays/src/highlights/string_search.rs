//! The Highlights tab's filter (docs/design/highlights.md §14): the strings of every replay (strings.rs) found in the
//! background the first time the filter is used, one replay at a time, newest first, and searched as they are.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ppo_core::log::Scope;
use serde::Serialize;

use super::all_highlights::{find_replay_files, replay_date, BETWEEN_REPLAYS_MS};
use super::highlight_service::{HighlightService, HighlightsError};
use super::strings::{self, StarredString, StringSearch, StringsFound};

const LOG: Scope = Scope::new("highlights");

/// How many of the replays have been looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StringsProgress {
    pub done: i64,
    pub total: i64,
}

struct Inner {
    /// Bumped by every start(): a running fill stops once a newer one starts.
    generation: AtomicU64,
    service: HighlightService,
    folders: Box<dyn Fn() -> Vec<String> + Send + Sync>,
    emit: Box<dyn Fn(StringsProgress) + Send + Sync>,
    /// The replays there were when last looked: a deleted one's strings are not found.
    files: Mutex<Option<Arc<HashSet<String>>>>,
}

#[derive(Clone)]
pub struct HighlightStrings {
    inner: Arc<Inner>,
}

impl HighlightStrings {
    pub fn new(
        service: HighlightService,
        folders: impl Fn() -> Vec<String> + Send + Sync + 'static,
        emit: impl Fn(StringsProgress) + Send + Sync + 'static,
    ) -> Self {
        HighlightStrings {
            inner: Arc::new(Inner {
                generation: AtomicU64::new(0),
                service,
                folders: Box::new(folders),
                emit: Box::new(emit),
                files: Mutex::new(None),
            }),
        }
    }

    async fn look(&self) -> Arc<HashSet<String>> {
        let folders = (self.inner.folders)();
        let files = tokio::task::spawn_blocking(move || find_replay_files(&folders)).await.unwrap_or_default();
        let files: Arc<HashSet<String>> = Arc::new(files.into_iter().collect());
        *self.inner.files.lock().unwrap() = Some(files.clone());
        files
    }

    async fn files(&self) -> Arc<HashSet<String>> {
        let known = self.inner.files.lock().unwrap().clone();
        match known {
            Some(files) => files,
            None => self.look().await,
        }
    }

    /// Finds the strings of the replays not looked at yet, newest first, and says how far that is as it goes on.
    pub async fn start(&self) -> Result<StringsProgress, HighlightsError> {
        let generation = self.inner.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let files = self.look().await;
        let known = self.inner.service.call(strings::known).await?;
        let total = files.len() as i64;
        let pending = tokio::task::spawn_blocking(move || {
            let mut pending: Vec<(String, String)> = files
                .iter()
                .filter(|path| {
                    let Some(kept) = known.get(*path) else {
                        return true;
                    };
                    // (One that can't be looked at now is left as it is.)
                    super::highlight_service::size_and_time(path).is_ok_and(|now| now != *kept)
                })
                .map(|path| (replay_date(path), path.clone()))
                .collect();
            pending.sort_by(|a, b| b.cmp(a));
            pending.into_iter().map(|(_, path)| path).collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let progress = StringsProgress { done: total - pending.len() as i64, total };
        if !pending.is_empty() {
            LOG.info(format!("finding the strings of {} replays for the filter", pending.len()));
            tokio::spawn(fill(self.inner.clone(), generation, pending, progress));
        }
        Ok(progress)
    }

    pub async fn search(&self, search: StringSearch) -> Result<StringsFound, HighlightsError> {
        let files = self.files().await;
        self.inner.service.call(move |db| strings::search(db, &search, &files)).await
    }

    pub async fn starred(&self, starred: Vec<StarredString>) -> Result<StringsFound, HighlightsError> {
        let files = self.files().await;
        self.inner.service.call(move |db| strings::starred(db, &starred, &files)).await
    }
}

async fn fill(inner: Arc<Inner>, generation: u64, pending: Vec<String>, mut progress: StringsProgress) {
    for path in pending {
        if generation != inner.generation.load(Ordering::SeqCst) {
            return;
        }
        if let Err(err) = inner.service.find_strings(&path).await {
            LOG.warn(format!("strings of {path}: {err}"));
        }
        if generation != inner.generation.load(Ordering::SeqCst) {
            return;
        }
        progress.done += 1;
        (inner.emit)(progress);
        tokio::time::sleep(Duration::from_millis(BETWEEN_REPLAYS_MS)).await;
    }
}
