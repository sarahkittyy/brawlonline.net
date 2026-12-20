//! The running skins sync (docs/design/skins-sync.md): one task that, every couple of seconds,
//!
//! - while Play's game runs: holds the cache (nothing deleted), writes `Online/skins.json` from the
//!   Play record and what is downloaded, and fetches the catalog skins the game asked for
//!   (game-status.json `skinsWanted`: another player's, for the next games);
//! - while it doesn't: keeps the cache at its size (Settings > Skins), refreshes the catalog's list
//!   every [`LIST_EVERY`], and fetches catalog skins a few at a time ([`super::prefetch`]).
//!
//! [`SkinsSync`] is also what the Skins page's endpoints call for the catalog (browse, add, request;
//! the admins' Requests view, through [`super::client`]); [`instance`] once [`start`] ran.

use super::cache::DownloadCache;
use super::catalog::{CatalogIndex, CatalogItem};
use super::online_files::{read_skins_wanted, refresh_skins_file};
use super::prefetch::{Fetcher, Prefetched, Verify};
use super::{cache_bytes, cache_dir, CatalogPage, CatalogServer, ServerError, SkinRequest, PPLUS};
use ppo_core::Scope;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const LOG: Scope = Scope::new("skins/sync");

/// How often the loop runs.
pub const TICK: Duration = Duration::from_secs(2);
/// How often the catalog's list is fetched again while idle.
pub const LIST_EVERY: Duration = Duration::from_secs(30 * 60);
/// Files the idle prefetch fetches in one tick (then the loop looks again whether a game started).
pub const PREFETCH_PER_TICK: usize = 4;

/// What the sync needs of the app.
pub struct SyncDeps {
    pub user_data: PathBuf,
    pub server: Arc<dyn CatalogServer>,
    /// Play's game is open (its card reads the catalog files).
    pub game_running: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The netplay Dolphin's `User/Online` folder.
    pub online_dir: Arc<dyn Fn() -> PathBuf + Send + Sync>,
    /// Settings > Skins' switch.
    pub show: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Settings > Skins' cache size, MB.
    pub cache_mb: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// A player is signed in (the catalog's calls need a session).
    pub signed_in: Arc<dyn Fn() -> bool + Send + Sync>,
    /// How a downloaded costume is checked (prefetch::card_check with the card, else basic_check).
    pub verify: Verify,
}

pub struct SkinsSync {
    deps: SyncDeps,
    fetcher: Fetcher,
    index: Mutex<CatalogIndex>,
    listed_at: Mutex<Option<Instant>>,
    /// Ids the game asked for that failed, and when (not asked again for a while).
    failed: Mutex<Vec<(u32, Instant)>>,
}

static INSTANCE: OnceLock<Arc<SkinsSync>> = OnceLock::new();

/// The running sync, once [`start`] ran.
pub fn instance() -> Option<Arc<SkinsSync>> {
    INSTANCE.get().cloned()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn mb(v: f64) -> Option<u32> {
    (v.is_finite() && v > 0.0).then(|| v.round() as u32)
}

impl SkinsSync {
    pub fn new(deps: SyncDeps) -> std::io::Result<Arc<SkinsSync>> {
        let cache = DownloadCache::open(cache_dir(&deps.user_data), cache_bytes(mb((deps.cache_mb)())))?;
        let fetcher = Fetcher { server: deps.server.clone(), cache: Arc::new(Mutex::new(cache)), verify: deps.verify.clone() };
        let index = CatalogIndex::load(&deps.user_data);
        Ok(Arc::new(SkinsSync { deps, fetcher, index: Mutex::new(index), listed_at: Mutex::new(None), failed: Mutex::default() }))
    }

    pub fn user_data(&self) -> &Path {
        &self.deps.user_data
    }

    pub(super) fn server(&self) -> &dyn CatalogServer {
        self.deps.server.as_ref()
    }

    /// The last listing of the catalog (Project+'s).
    pub fn catalog(&self) -> Vec<CatalogItem> {
        self.index.lock().unwrap().items(PPLUS)
    }

    /// The catalog's list fetched again now (the Skins page's refresh). The number of entries.
    pub async fn refresh_catalog(&self) -> Result<usize, ServerError> {
        let mut index = CatalogIndex::load(&self.deps.user_data);
        let n = index.refresh(self.deps.server.as_ref(), PPLUS, now_ms()).await?;
        *self.index.lock().unwrap() = index;
        *self.listed_at.lock().unwrap() = Some(Instant::now());
        Ok(n)
    }

    /// A page of the server's catalog (the Skins page's browse; one fighter's or all).
    pub async fn list(&self, fighter: Option<u8>, page: u32) -> Result<CatalogPage, ServerError> {
        self.deps.server.list(PPLUS, fighter, page).await
    }

    /// A catalog file's bytes: a costume from the cache (fetched, checked and kept), a picture
    /// fetched (pictures are small; the page keeps what it shows).
    pub async fn fetch(&self, sha256: &str) -> Result<Vec<u8>, String> {
        let item = self.catalog().into_iter().find(|i| i.costume.sha256 == sha256);
        if let Some(item) = item {
            let path = self.fetcher.fetch(&item).await?;
            return std::fs::read(path).map_err(|e| e.to_string());
        }
        self.deps.server.file(sha256).await.map_err(|e| e.to_string())
    }

    /// A catalog entry's costume on this machine (for the library's add): its file.
    pub async fn fetch_costume(&self, item: &CatalogItem) -> Result<PathBuf, String> {
        self.fetcher.fetch(item).await
    }

    pub async fn request(&self, url: &str, fighter: Option<u8>) -> Result<i64, ServerError> {
        self.deps.server.request(url, fighter).await
    }

    /// An admin's publish of a bundle: each part (`role`: costume, csp, stc, bp, thumb) uploaded,
    /// then the manifest. The new entry (also in the local list).
    pub async fn publish(&self, manifest: Value, parts: Vec<(String, Vec<u8>)>, request_id: Option<i64>) -> Result<CatalogItem, ServerError> {
        for (role, bytes) in parts {
            let kind = if role == "costume" { "costume" } else { "picture" };
            let sha = super::sha256_hex(&bytes);
            self.deps.server.upload_file(&sha, kind, bytes).await?;
        }
        let item = self.deps.server.publish(manifest, request_id).await?;
        let _ = self.refresh_catalog().await;
        Ok(item)
    }

    pub async fn requests(&self, status: &str) -> Result<Vec<SkinRequest>, ServerError> {
        self.deps.server.requests(status).await
    }

    pub async fn reject(&self, id: i64) -> Result<(), ServerError> {
        self.deps.server.reject(id).await
    }

    pub async fn remove(&self, id: u32, reason: &str) -> Result<CatalogItem, ServerError> {
        let item = self.deps.server.remove(id, reason).await?;
        let _ = self.refresh_catalog().await;
        Ok(item)
    }

    pub async fn restore(&self, id: u32) -> Result<CatalogItem, ServerError> {
        let item = self.deps.server.restore(id).await?;
        let _ = self.refresh_catalog().await;
        Ok(item)
    }

    /// Settings > Skins: (bytes in the cache, its size).
    pub fn cache_state(&self) -> (u64, u64) {
        let c = self.fetcher.cache.lock().unwrap();
        (c.total(), c.cap())
    }

    /// Settings > Skins' Clear. false: Play's game is open (its card reads these files); nothing
    /// deleted.
    pub fn clear_cache(&self) -> bool {
        self.fetcher.cache.lock().unwrap().clear()
    }

    /// One turn of the loop.
    pub async fn tick(&self) {
        let running = (self.deps.game_running)();
        {
            let mut c = self.fetcher.cache.lock().unwrap();
            let cap = cache_bytes(mb((self.deps.cache_mb)()));
            if c.cap() != cap {
                c.set_cap(cap);
            }
            if c.is_held() != running {
                c.hold(running);
            }
        }
        let show = (self.deps.show)();
        if running {
            let online = (self.deps.online_dir)();
            if show {
                self.fetch_wanted(&online).await;
            }
            if let Err(e) = refresh_skins_file(&self.deps.user_data, &online, show) {
                LOG.warn(format!("Could not write skins.json: {e}"));
            }
            return;
        }
        if !show || !(self.deps.signed_in)() {
            return;
        }
        let stale = self.listed_at.lock().unwrap().is_none_or(|t| t.elapsed() >= LIST_EVERY);
        if stale {
            match self.refresh_catalog().await {
                Ok(n) => LOG.info(format!("Catalog: {n} skins")),
                Err(e) => {
                    // (tried again at the next LIST_EVERY)
                    *self.listed_at.lock().unwrap() = Some(Instant::now());
                    LOG.warn(format!("Could not list the skin catalog: {e}"));
                }
            }
        }
        let items = self.catalog();
        let library = crate::library::Library::open(&self.deps.user_data);
        let skip = |i: &CatalogItem| library.get(&i.costume.sha256).is_some();
        let game_running = self.deps.game_running.clone();
        let got: Prefetched = self.fetcher.prefetch(&items, &skip, &move || game_running(), PREFETCH_PER_TICK).await;
        if !got.fetched.is_empty() || !got.failed.is_empty() {
            LOG.info(format!("Prefetch: {:?} fetched, {:?} failed", got.fetched, got.failed));
        }
    }

    async fn fetch_wanted(&self, online: &Path) {
        let Some(status) = std::fs::read(online.join("game-status.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
            return;
        };
        let wanted = read_skins_wanted(&status);
        if wanted.is_empty() {
            return;
        }
        let items = self.catalog();
        for id in wanted {
            let recent_fail = self.failed.lock().unwrap().iter().any(|(f, at)| *f == id && at.elapsed() < Duration::from_secs(300));
            let Some(item) = items.iter().find(|i| i.id == id) else { continue };
            if recent_fail || self.fetcher.cache.lock().unwrap().contains(&item.costume.sha256) {
                continue;
            }
            match self.fetcher.fetch(item).await {
                Ok(_) => LOG.info(format!("Fetched catalog skin {id}, which another player locked in")),
                Err(e) => {
                    LOG.warn(format!("Could not fetch catalog skin {id}: {e}"));
                    let mut f = self.failed.lock().unwrap();
                    f.retain(|(x, _)| *x != id);
                    f.push((id, Instant::now()));
                }
            }
        }
    }
}

/// Starts the loop (once). `sync` is made at the launcher's start ([`SkinsSync::new`], the Skins
/// page's catalog calls), its loop once the session is readable.
pub fn start(sync: Arc<SkinsSync>) -> Arc<SkinsSync> {
    if INSTANCE.set(sync.clone()).is_err() {
        return instance().unwrap_or(sync);
    }
    let s = sync.clone();
    tokio::spawn(async move {
        loop {
            s.tick().await;
            tokio::time::sleep(TICK).await;
        }
    });
    sync
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::catalog::tests::item;
    use crate::sync::check::tests::skin_file;
    use crate::sync::play_files::{CardSkin, PlayRecord};
    use crate::sync::prefetch::basic_check;
    use crate::sync::testing::{temp_dir, FakeServer};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn idle_prefetch_then_a_game_asks_for_a_skin() {
        let dir = temp_dir("sync-service");
        let online = dir.join("Online");
        let server = Arc::new(FakeServer::default());
        let files: Vec<Vec<u8>> = (1..=6).map(|n| skin_file(0, n)).collect();
        for (n, f) in files.iter().enumerate() {
            server.add(item(n as u32 + 1, 0, 0, f), f.clone());
        }
        let running = Arc::new(AtomicBool::new(false));
        let r = running.clone();
        let o = online.clone();
        let sync = SkinsSync::new(SyncDeps {
            user_data: dir.clone(),
            server: server.clone(),
            game_running: Arc::new(move || r.load(Ordering::SeqCst)),
            online_dir: Arc::new(move || o.clone()),
            show: Arc::new(|| true),
            cache_mb: Arc::new(|| 250.0),
            signed_in: Arc::new(|| true),
            verify: Arc::new(basic_check),
        })
        .unwrap();
        // Idle: the list, then 4 a tick, newest first.
        sync.tick().await;
        assert_eq!(sync.catalog().len(), 6);
        assert_eq!(sync.cache_state().0, files[2..].iter().map(|f| f.len() as u64).sum::<u64>());
        // Play started with skins 1 and 2 on its card; the game asks for 1.
        running.store(true, Ordering::SeqCst);
        let cache = cache_dir(&dir);
        let record = PlayRecord {
            own: vec![],
            catalog: [1u32, 2]
                .iter()
                .map(|&id| {
                    let f = &files[id as usize - 1];
                    CardSkin { catalog_id: id, kind: 0, base_slot: 0, sha256: crate::sync::sha256_hex(f), size: f.len() as u64, host: cache.join(format!("{}.pac", crate::sync::sha256_hex(f))) }
                })
                .collect(),
        };
        record.save(&dir).unwrap();
        ppo_common::fs_stat::create_dir_all(&online).unwrap();
        std::fs::write(online.join("game-status.json"), r#"{"skinsWanted":[1]}"#).unwrap();
        sync.tick().await;
        let skins: Value = serde_json::from_slice(&std::fs::read(online.join("skins.json")).unwrap()).unwrap();
        assert_eq!(skins["ready"], serde_json::json!([{ "catalogId": 1, "kind": 0, "baseSlot": 0 }]), "fetched for the next game");
        assert!(!sync.clear_cache(), "held while the game runs");
        running.store(false, Ordering::SeqCst);
        sync.tick().await;
        assert!(sync.clear_cache());
        assert_eq!(sync.cache_state().0, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
