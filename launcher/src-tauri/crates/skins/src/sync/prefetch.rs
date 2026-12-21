//! Catalog skins into the download cache (docs/design/skins-sync.md): the ones another player locked
//! in that this machine lacked (game-status.json `skinsWanted`, fetched at once, for the next games)
//! and, while no game runs, the rest of the catalog, newest first, until the cache is nearly full.
//! Every file is checked before it goes in.

use super::cache::DownloadCache;
use super::catalog::CatalogItem;
use super::check::{check_received, Stock};
use super::{pictures, sha256_hex, CatalogServer, ServerError};
use ppo_core::Scope;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The prefetch stops when the cache would be past this share of its size, so the files fetched
/// for a game never push out each other.
pub const FILL: f64 = 0.9;

const LOG: Scope = Scope::new("skins/sync");

/// How a fetched costume is checked before it goes in the cache.
pub type Verify = Arc<dyn Fn(&CatalogItem, &[u8]) -> Result<(), String> + Send + Sync>;

/// The file is the entry's and passes the server's checks (no card at hand to compare with).
pub fn basic_check(item: &CatalogItem, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() as u64 != item.costume.size {
        return Err(format!("{} bytes where the catalog lists {}", bytes.len(), item.costume.size));
    }
    if sha256_hex(bytes) != item.costume.sha256 {
        return Err("not the file that was asked for".into());
    }
    skin_check::check_costume(bytes).map(|_| ()).map_err(|e| e.to_string())
}

/// [`basic_check`] and the card's stock costume of its base slot (skeleton, largest unpacked size).
pub fn card_check(stock: Arc<dyn Stock>) -> Verify {
    Arc::new(move |item: &CatalogItem, bytes: &[u8]| check_received(bytes, &item.skin_ref(), stock.as_ref()))
}

/// Settings' disc image and its DolphinTool, when there is one.
pub type DiscOf = Arc<dyn Fn() -> Option<(String, String)> + Send + Sync>;
type MadeStock = Option<(Option<(String, String)>, Arc<crate::pack::CardAndDisc>)>;

/// The launcher's check: [`card_check`] against the card's stock costumes and the disc's for the
/// slots the card leaves to it (made again when Settings' disc changes), or [`basic_check`] while
/// there is no card yet.
pub fn card_and_disc_check(card: PathBuf, disc_of: DiscOf) -> Verify {
    let made: Mutex<MadeStock> = Mutex::default();
    Arc::new(move |item: &CatalogItem, bytes: &[u8]| {
        if !ppo_common::fs_stat::exists(&card) {
            return basic_check(item, bytes);
        }
        let disc = disc_of();
        let stock = {
            let mut made = made.lock().unwrap();
            match &*made {
                Some((d, stock)) if *d == disc => stock.clone(),
                _ => {
                    let reader = disc.as_ref().map(|(iso, tool)| crate::pack::disc_reader(iso, Some(tool)));
                    let stock = Arc::new(crate::pack::CardAndDisc::new(&card, reader));
                    *made = Some((disc, stock.clone()));
                    stock
                }
            }
        };
        check_received(bytes, &item.skin_ref(), stock.as_ref())
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Prefetched {
    pub fetched: Vec<u32>,
    pub failed: Vec<(u32, String)>,
    /// Stopped because the cache is full enough.
    pub full: bool,
    /// Stopped because `stop` said so.
    pub stopped: bool,
}

pub struct Fetcher {
    pub server: Arc<dyn CatalogServer>,
    pub cache: Arc<Mutex<DownloadCache>>,
    pub verify: Verify,
    /// Where the skins' pictures files go ([`super::pictures::pictures_dir`]).
    pub pictures: PathBuf,
}

impl Fetcher {
    /// `item`'s costume in the cache (fetched and checked unless it is there), its pictures file
    /// made first: a costume the game is told is here always has its pictures beside it.
    pub async fn fetch(&self, item: &CatalogItem) -> Result<PathBuf, String> {
        let cached = self.cache.lock().unwrap().get(&item.costume.sha256);
        if let Some(path) = cached {
            self.fetch_pictures(item).await;
            return Ok(path);
        }
        let bytes = self.server.file(&item.costume.sha256).await.map_err(|e| match e {
            ServerError::Removed => "the skin is off the catalog".to_owned(),
            e => e.to_string(),
        })?;
        (self.verify)(item, &bytes)?;
        self.fetch_pictures(item).await;
        self.cache.lock().unwrap().put(&item.costume.sha256, &bytes).map_err(|e| e.to_string())
    }

    /// `item`'s pictures file unless it is there (or the skin has no pictures). A picture that
    /// doesn't come is left out (the game shows the stock one); never an error.
    pub async fn fetch_pictures(&self, item: &CatalogItem) -> bool {
        let p = &item.pictures;
        if (p.csp.is_none() && p.stc.is_none() && p.bp.is_none()) || pictures::has(&self.pictures, &item.costume.sha256) {
            return false;
        }
        let get = |key: Option<&String>| {
            let key = key.filter(|k| super::valid_sha256(k)).cloned();
            async move {
                match key {
                    Some(k) => self.server.file(&k).await.ok().filter(|b| super::sha256_hex(b) == k),
                    None => None,
                }
            }
        };
        let (csp, stc, bp) = futures::join!(get(p.csp.as_ref()), get(p.stc.as_ref()), get(p.bp.as_ref()));
        match pictures::pictures_from_png(csp.as_deref(), stc.as_deref(), bp.as_deref()) {
            Ok(Some(file)) => pictures::write(&self.pictures, &item.costume.sha256, &file).is_ok(),
            Ok(None) => false,
            Err(e) => {
                LOG.warn(format!("Catalog skin {}: no pictures file: {e}", item.id));
                false
            }
        }
    }

    /// The catalog's costumes the cache lacks (and `skip` doesn't name: the library's), the ones
    /// players have on most first (`ranks`, in_use), then newest first, one at a time, while the
    /// cache stays under [`FILL`] of its size; at most `max`; stops as soon as `stop` says so (a
    /// game started).
    pub async fn prefetch(
        &self,
        items: &[CatalogItem],
        ranks: &HashMap<u32, usize>,
        skip: &(dyn Fn(&CatalogItem) -> bool + Send + Sync),
        stop: &(dyn Fn() -> bool + Send + Sync),
        max: usize,
    ) -> Prefetched {
        let mut out = Prefetched::default();
        let mut order: Vec<&CatalogItem> = items.iter().filter(|i| i.usable()).collect();
        order.sort_by_key(|i| (ranks.get(&i.id).copied().unwrap_or(usize::MAX), std::cmp::Reverse((i.added_at, i.id))));
        for item in order {
            if out.fetched.len() >= max {
                break;
            }
            if stop() {
                out.stopped = true;
                break;
            }
            let (have, room) = {
                let c = self.cache.lock().unwrap();
                (c.contains(&item.costume.sha256), (c.total() + item.costume.size) as f64 <= c.cap() as f64 * FILL)
            };
            if skip(item) {
                continue;
            }
            if have {
                // (cached by a launcher before pictures: they come now)
                self.fetch_pictures(item).await;
                continue;
            }
            if !room {
                out.full = true;
                break;
            }
            match self.fetch(item).await {
                Ok(_) => out.fetched.push(item.id),
                Err(e) => out.failed.push((item.id, e)),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::catalog::tests::item;
    use crate::sync::check::tests::{skin_file, FakeStock};
    use crate::sync::testing::{temp_dir, FakeServer};

    fn fetcher(server: Arc<FakeServer>, dir: &std::path::Path, cap: u64) -> Fetcher {
        Fetcher {
            server,
            cache: Arc::new(Mutex::new(DownloadCache::open(dir, cap).unwrap())),
            verify: card_check(Arc::new(FakeStock { max: 1 << 20 })),
            pictures: dir.join("pictures"),
        }
    }

    #[tokio::test]
    async fn newest_first_until_nearly_full_and_checked() {
        let dir = temp_dir("prefetch");
        let server = Arc::new(FakeServer::default());
        let files: Vec<Vec<u8>> = (1..=4).map(|n| skin_file(0, n)).collect();
        for (n, f) in files.iter().enumerate() {
            server.add(item(n as u32 + 1, 0, 0, f), f.clone());
        }
        // Entry 5 lists another slot than its file's skeleton: refused.
        let wrong = skin_file(1, 9);
        server.add(item(5, 0, 0, &wrong), wrong.clone());
        let size = files[0].len() as u64;
        // Room for two (and a bit) under FILL.
        let f = fetcher(server.clone(), &dir, (size as f64 * 2.5 / FILL) as u64);
        let items = server.items.lock().unwrap().clone();
        let got = f.prefetch(&items, &HashMap::new(), &|i| i.id == 4, &|| false, 10).await;
        assert_eq!(got.failed.len(), 1, "{got:?}");
        assert_eq!(got.failed[0].0, 5);
        assert_eq!(got.fetched, vec![3, 2], "newest first, 4 skipped (the library's), then full");
        assert!(got.full);
        // The skins players have on come first.
        let fr = fetcher(server.clone(), &temp_dir("prefetch-ranks"), (size as f64 * 2.5 / FILL) as u64);
        let ranks: HashMap<u32, usize> = [(1, 0)].into_iter().collect();
        let got = fr.prefetch(&items, &ranks, &|i| i.id == 4, &|| false, 10).await;
        assert_eq!(got.fetched, vec![1, 3], "{got:?}");
        // Already there: fetched again from the cache, not the server.
        let n = server.fetched.lock().unwrap().len();
        f.fetch(&items[2]).await.unwrap();
        assert_eq!(server.fetched.lock().unwrap().len(), n);
        // A game starts: stops before the next.
        let f2 = fetcher(server.clone(), &temp_dir("prefetch-stop"), 1 << 30);
        let got = f2.prefetch(&items, &HashMap::new(), &|_| false, &|| true, 10).await;
        assert!(got.stopped && got.fetched.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        crate::import::encode_png(&crate::extra_slots::Image { width: w, height: h, rgba: vec![200; (w * h * 4) as usize] }).unwrap()
    }

    #[tokio::test]
    async fn a_fetched_skin_has_its_pictures_file_and_an_old_cached_one_gets_it() {
        let dir = temp_dir("prefetch-pictures");
        let server = Arc::new(FakeServer::default());
        let costume = skin_file(0, 1);
        let mut it = item(1, 0, 0, &costume);
        let (stc, bp) = (png(32, 32), png(48, 56));
        it.pictures.stc = Some(sha256_hex(&stc));
        it.pictures.bp = Some(sha256_hex(&bp));
        it.pictures.csp = Some("c".repeat(64)); // not on the server: left out
        for f in [&stc, &bp] {
            server.files.lock().unwrap().insert(sha256_hex(f), f.clone());
        }
        server.add(it.clone(), costume.clone());
        let f = fetcher(server.clone(), &dir.join("cache"), 1 << 30);
        f.fetch(&it).await.unwrap();
        let file = std::fs::read(pictures::host_path(&f.pictures, &it.costume.sha256)).unwrap();
        let names: Vec<String> = ppo_brawl_assets::formats::brres::parse_brres(&file)
            .unwrap()
            .files
            .into_iter()
            .filter(|x| x.tag == "TEX0")
            .map(|x| x.name)
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        // A costume cached before pictures existed gets them with the next prefetch.
        std::fs::remove_file(pictures::host_path(&f.pictures, &it.costume.sha256)).unwrap();
        let got = f.prefetch(&[it.clone()], &HashMap::new(), &|_| false, &|| false, 8).await;
        assert!(got.fetched.is_empty());
        assert!(pictures::has(&f.pictures, &it.costume.sha256));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
