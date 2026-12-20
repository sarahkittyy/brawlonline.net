//! Fetching the other players' skins of a session (docs/design/skins-sync.md §1-§3): match found's
//! want list in (the opponents' shared skins for the match's build, at most 5 each), checked files
//! out. Smallest first, the one a heard lock-in names moved to the front, at most 2 at once; a file
//! in the cache is read back, hashed and checked again instead. Nothing at all with the setting off.
//!
//! What is ready goes to the game as `Online/skins.json` `ready` (the core's `skr`); the cache keeps
//! those files pinned until the session ends.

use super::cache::DownloadCache;
use super::check::{check_received, Stock};
use super::{valid_sha256, ServerError, SharedSkin, SkinServer, MAX_SHARED};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// At most this many downloads at once.
const PARALLEL: usize = 2;

#[derive(Default)]
struct State {
    show: bool,
    want: Vec<SharedSkin>,
    first: Option<String>,
    /// sha256 -> (size, file).
    ready: BTreeMap<String, (u64, PathBuf)>,
    /// Refused, unknown or taken down: not asked again this session.
    failed: HashSet<String>,
    /// Started in the running pass (or already tried in it).
    taken: HashSet<String>,
}

pub struct SkinFetcher {
    server: Arc<dyn SkinServer>,
    stock: Arc<dyn Stock>,
    cache: Arc<Mutex<DownloadCache>>,
    state: Mutex<State>,
}

impl SkinFetcher {
    pub fn new(server: Arc<dyn SkinServer>, stock: Arc<dyn Stock>, cache: Arc<Mutex<DownloadCache>>) -> SkinFetcher {
        SkinFetcher { server, stock, cache, state: Mutex::default() }
    }

    /// Match found: a new session's want list (every other player's skins). `show`: the setting
    /// "Show other players' skins"; off, nothing is wanted.
    pub fn start_session(&self, skins: &[SharedSkin], show: bool) {
        let mut st = self.state.lock().unwrap();
        *st = State { show, ..State::default() };
        if show {
            let mut seen = HashSet::new();
            st.want = skins
                .iter()
                .filter(|s| valid_sha256(&s.sha256) && s.size > 0 && s.size <= skin_check::MAX_STORED as u64 && seen.insert(s.sha256.clone()))
                .take(MAX_SHARED * 3)
                .cloned()
                .collect();
        }
        drop(st);
        self.cache.lock().unwrap().pin([]);
    }

    /// A lock-in named `sha256`: it goes first (if it is wanted at all).
    pub fn lock_in_heard(&self, sha256: &str) {
        let mut st = self.state.lock().unwrap();
        if st.want.iter().any(|s| s.sha256 == sha256) {
            st.first = Some(sha256.to_owned());
        }
    }

    /// The session ended: nothing pinned, nothing wanted.
    pub fn end_session(&self) {
        *self.state.lock().unwrap() = State::default();
        self.cache.lock().unwrap().pin([]);
    }

    /// The checked files of the session: sha256 -> (size, file).
    pub fn ready(&self) -> BTreeMap<String, (u64, PathBuf)> {
        self.state.lock().unwrap().ready.clone()
    }

    /// The next file to get: the heard lock-in's, else the smallest left.
    fn next(&self) -> Option<SharedSkin> {
        let mut st = self.state.lock().unwrap();
        if !st.show {
            return None;
        }
        let open = |s: &&SharedSkin| !st.ready.contains_key(&s.sha256) && !st.failed.contains(&s.sha256) && !st.taken.contains(&s.sha256);
        let first = st.first.as_ref().and_then(|f| st.want.iter().filter(open).find(|s| &s.sha256 == f));
        let pick = first.or_else(|| st.want.iter().filter(open).min_by_key(|s| s.size)).cloned()?;
        st.taken.insert(pick.sha256.clone());
        Some(pick)
    }

    /// Gets every wanted file not ready yet, at most [`PARALLEL`] at once; returns the ready files.
    /// A file that failed for a reason worth retrying (network, rate limit) is tried again by the
    /// next call.
    pub async fn run(&self) -> BTreeMap<String, (u64, PathBuf)> {
        let workers = (0..PARALLEL).map(|_| async {
            while let Some(skin) = self.next() {
                let outcome = self.get(&skin).await;
                let mut st = self.state.lock().unwrap();
                if st.want.iter().all(|s| s.sha256 != skin.sha256) {
                    continue; // another session began meanwhile
                }
                match outcome {
                    Ok(path) => {
                        st.ready.insert(skin.sha256.clone(), (skin.size, path));
                        let pinned: Vec<String> = st.ready.keys().cloned().collect();
                        drop(st);
                        self.cache.lock().unwrap().pin(pinned);
                    }
                    Err(Some(_why)) => {
                        st.failed.insert(skin.sha256.clone());
                    }
                    Err(None) => {}
                }
            }
        });
        futures::future::join_all(workers).await;
        let mut st = self.state.lock().unwrap();
        st.taken.clear();
        st.ready.clone()
    }

    /// One file: from the cache, else the server; checked either way. Err(Some(why)): never this
    /// session; Err(None): maybe next time.
    async fn get(&self, skin: &SharedSkin) -> Result<PathBuf, Option<String>> {
        let cached = self.cache.lock().unwrap().read(&skin.sha256);
        let (bytes, fresh) = match cached {
            Some(bytes) => (bytes, false),
            None => match self.server.download(&skin.sha256).await {
                Ok(bytes) => (bytes, true),
                Err(ServerError::Other(_)) => return Err(None),
                Err(e) => return Err(Some(format!("{e:?}"))),
            },
        };
        let (stock, cache, skin) = (self.stock.clone(), self.cache.clone(), skin.clone());
        tokio::task::spawn_blocking(move || {
            if let Err(why) = check_received(&bytes, &skin, stock.as_ref()) {
                if !fresh {
                    cache.lock().unwrap().remove(&skin.sha256);
                }
                return Err(Some(why));
            }
            let mut cache = cache.lock().unwrap();
            if fresh {
                cache.put(&skin.sha256, &bytes).map_err(|e| Some(e.to_string()))
            } else {
                cache.get(&skin.sha256).ok_or(None)
            }
        })
        .await
        .map_err(|e| Some(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::check::tests::{shared, skin_file, FakeStock};
    use crate::sync::testing::{temp_dir, FakeServer};
    use crate::sync::CACHE_BYTES;

    struct Rig {
        server: Arc<FakeServer>,
        fetcher: SkinFetcher,
        dir: PathBuf,
    }

    fn rig(name: &str) -> Rig {
        let dir = temp_dir(name);
        let server = Arc::new(FakeServer::default());
        let cache = Arc::new(Mutex::new(DownloadCache::open(dir.join("downloaded"), CACHE_BYTES).unwrap()));
        let fetcher = SkinFetcher::new(server.clone(), Arc::new(FakeStock { max: 1 << 20 }), cache);
        Rig { server, fetcher, dir }
    }

    fn stored(r: &Rig, file: &[u8], base_slot: u8) -> SharedSkin {
        let s = shared(file, base_slot);
        r.server.files.lock().unwrap().insert(s.sha256.clone(), file.to_vec());
        s
    }

    #[tokio::test]
    async fn fetches_checks_and_caches_the_wanted_skins() {
        let r = rig("fetch-all");
        let a = stored(&r, &skin_file(0, 1), 0);
        let b = stored(&r, &skin_file(1, 2), 1);
        r.fetcher.start_session(&[a.clone(), b.clone()], true);
        let ready = r.fetcher.run().await;
        assert_eq!(ready.keys().cloned().collect::<Vec<_>>().len(), 2);
        assert!(ppo_common::fs_stat::is_file(&ready[&a.sha256].1));
        assert_eq!(r.server.downloads.lock().unwrap().len(), 2);

        // The next session with the same skin: from the cache, no download.
        r.fetcher.start_session(std::slice::from_ref(&a), true);
        assert_eq!(r.fetcher.run().await.len(), 1);
        assert_eq!(r.server.downloads.lock().unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[tokio::test]
    async fn nothing_is_fetched_with_the_setting_off() {
        let r = rig("fetch-off");
        let a = stored(&r, &skin_file(0, 1), 0);
        r.fetcher.start_session(std::slice::from_ref(&a), false);
        r.fetcher.lock_in_heard(&a.sha256);
        assert!(r.fetcher.run().await.is_empty());
        assert!(r.server.downloads.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[tokio::test]
    async fn the_lock_ins_skin_goes_first_then_smallest() {
        let r = rig("fetch-order");
        // The fixtures' LZ77 has literals only, so the plain ARC is the smaller file.
        let small = stored(&r, &skin_check::inflate(&skin_file(0, 1), 1 << 20).unwrap(), 0);
        let big = stored(&r, &skin_file(0, 2), 0);
        let mid = stored(&r, &skin_file(1, 3), 1);
        assert!(big.size > small.size);
        r.fetcher.start_session(&[big.clone(), mid.clone(), small.clone()], true);
        r.fetcher.lock_in_heard(&big.sha256);
        // One at a time to see the order: take them as the workers would.
        let order: Vec<String> = std::iter::from_fn(|| r.fetcher.next()).map(|s| s.sha256).collect();
        assert_eq!(order[0], big.sha256);
        assert_eq!(order.len(), 3);
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[tokio::test]
    async fn refused_or_removed_files_are_not_ready_and_not_asked_again() {
        let r = rig("fetch-refused");
        // The server hands out other bytes than the key's: refused by the hash.
        let a = shared(&skin_file(0, 1), 0);
        r.server.files.lock().unwrap().insert(a.sha256.clone(), skin_file(0, 9));
        // A skin whose skeleton is not its base slot's.
        let wrong = skin_file(1, 4);
        let mut b = stored(&r, &wrong, 1);
        b.base_slot = 0;
        let c = stored(&r, &skin_file(0, 5), 0);
        r.server.removed.lock().unwrap().push(c.sha256.clone());
        r.fetcher.start_session(&[a.clone(), b.clone(), c.clone()], true);
        assert!(r.fetcher.run().await.is_empty());
        assert!(r.fetcher.run().await.is_empty());
        assert_eq!(r.server.downloads.lock().unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[tokio::test]
    async fn a_network_failure_is_tried_again_by_the_next_run() {
        let r = rig("fetch-retry");
        let a = stored(&r, &skin_file(0, 1), 0);
        r.fetcher.start_session(std::slice::from_ref(&a), true);
        *r.server.fail.lock().unwrap() = true;
        assert!(r.fetcher.run().await.is_empty());
        *r.server.fail.lock().unwrap() = false;
        assert_eq!(r.fetcher.run().await.len(), 1);
        let _ = std::fs::remove_dir_all(&r.dir);
    }
}
