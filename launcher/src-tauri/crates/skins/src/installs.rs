//! A list's entry on its way to a library: how far it is, told to the page, and cancelling it. The Skins page's
//! installs (library_setup.rs) and the Stages tab's (ppo-stages) are these.

use crate::ipc::SKINS_LISTING_PROGRESS;
use crate::own_mods::source_of_id;
use ppo_ipc::Events;
use serde_json::json;
use std::collections::btree_map::BTreeMap;
use std::sync::Arc;

/// How much of an entry's progress is its download; the rest is its costumes' checks.
const DOWNLOAD_PART: f64 = 0.7;

/// Tells the page how far an entry is (SKINS_LISTING_PROGRESS), once for each percent.
pub struct Telling {
    events: Events,
    id: String,
    /// The last one told.
    percent: std::sync::atomic::AtomicU32,
    /// It failed or was cancelled (its costumes may still be being checked): nothing more is told.
    over: std::sync::atomic::AtomicBool,
}

impl Telling {
    pub fn new(events: &Events, id: &str) -> Arc<Telling> {
        Arc::new(Telling { events: events.clone(), id: id.to_owned(), percent: 0.into(), over: false.into() })
    }

    pub fn send(&self, progress: Option<f64>) {
        self.events.emit(SKINS_LISTING_PROGRESS, json!({ "source": source_of_id(&self.id), "id": self.id, "progress": progress }));
    }

    /// `part` of the way there (never back: costumes are checked on several threads).
    fn at(&self, part: f64) {
        let percent = (part.clamp(0.0, 1.0) * 100.0) as u32;
        if self.over.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if self.percent.fetch_max(percent, std::sync::atomic::Ordering::Relaxed) < percent {
            self.send(Some(f64::from(percent) / 100.0));
        }
    }

    pub fn downloaded(&self, here: u64, of: u64) {
        if of > 0 {
            self.at(DOWNLOAD_PART * here as f64 / of as f64);
        }
    }

    pub fn checked(&self, done: usize, of: usize) {
        self.at(DOWNLOAD_PART + (1.0 - DOWNLOAD_PART) * done as f64 / of.max(1) as f64);
    }
}

/// A look under way: one that doesn't get to [`Looking::done`] (it failed, or its future was dropped by a cancel)
/// takes the page's number back.
pub struct Looking(pub Arc<Telling>);

impl Looking {
    pub fn done(self) {
        self.0.at(1.0);
        self.0.over.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Drop for Looking {
    fn drop(&mut self) {
        if !self.0.over.swap(true, std::sync::atomic::Ordering::Relaxed) {
            self.0.send(None);
        }
    }
}

/// The installs under way, by entry, each with what cancels it.
#[derive(Clone, Default)]
pub struct Installs(Arc<std::sync::Mutex<BTreeMap<String, Arc<tokio::sync::Notify>>>>);

impl Installs {
    pub(crate) fn all(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Arc<tokio::sync::Notify>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn begin(&self, entry: &str) -> Arc<tokio::sync::Notify> {
        let cancelled = Arc::<tokio::sync::Notify>::default();
        self.all().insert(entry.to_owned(), cancelled.clone());
        cancelled
    }

    pub fn cancel(&self, entry: &str) {
        if let Some(cancelled) = self.all().get(entry) {
            cancelled.notify_one();
        }
    }

    /// What `work` answers, or nothing once the entry's install is cancelled: `work` is dropped where it is.
    pub async fn unless_cancelled<T>(&self, entry: &str, cancelled: Arc<tokio::sync::Notify>, work: impl std::future::Future<Output = T>) -> Option<T> {
        let got = tokio::select! {
            biased;
            () = cancelled.notified() => None,
            got = work => Some(got),
        };
        let mut all = self.all();
        // (Not the one of a newer install.)
        if all.get(entry).is_some_and(|c| Arc::ptr_eq(c, &cancelled)) {
            all.remove(entry);
        }
        got
    }
}

/// Taken by whoever looks at an entry: an install pressed while its page is still looking at it waits for that and
/// takes what it found, instead of downloading it a second time.
pub fn turn_of(entry: &str) -> Arc<tokio::sync::Mutex<()>> {
    type Turns = std::collections::BTreeMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>;
    static TURNS: std::sync::Mutex<Turns> = std::sync::Mutex::new(Turns::new());
    let mut turns = TURNS.lock().unwrap_or_else(|e| e.into_inner());
    turns.retain(|_, t| t.strong_count() > 0);
    if let Some(turn) = turns.get(entry).and_then(std::sync::Weak::upgrade) {
        return turn;
    }
    let turn = Arc::default();
    turns.insert(entry.to_owned(), Arc::downgrade(&turn));
    turn
}
