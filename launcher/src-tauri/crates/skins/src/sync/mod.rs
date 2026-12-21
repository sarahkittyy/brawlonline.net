//! Skins online (docs/design/skins-sync.md): the skin catalog admins curate on our server, fetched
//! while the launcher is idle, put on the game's card, and shown on every machine of a match.
//!
//! - [`catalog`]: the catalog's entries and calls ([`CatalogServer`]), and the local copy of the list.
//! - [`cache`]: the downloaded catalog files, 250 MB by default, oldest last use out.
//! - [`prefetch`]: fetching catalog skins into the cache while nothing else runs.
//! - [`in_use`]: which catalog skins players have on (said and read back), the card's and the
//!   prefetch's order.
//! - [`check`]: a downloaded costume's checks (the server's `skin_check` plus this card's stock).
//! - [`play_files`]: the files Play's card gets for skins (overlay v2's virtual files, marker names).
//! - [`online_files`]: `Online/skins.json` (launcher -> game).
//! - [`pictures`]: a skin's pictures file for the match (battle portrait, stock icon).
//! - [`service`]: the running loop; [`client`]: the Skins page's catalog calls on it.
//!
//! In a match the lock-in carries the catalog id; the game's host gives a port its skin only when
//! every machine has the file (the core's GameplaySession), so nothing here is ever waited for.

pub mod cache;
pub mod catalog;
pub mod check;
pub mod client;
pub mod in_use;
pub mod online_files;
pub mod pictures;
pub mod play_files;
pub mod prefetch;
pub mod service;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use catalog::{CatalogItem, CatalogPage, SkinRequest};

/// The download cache's size unless Settings > Skins says otherwise.
pub const CACHE_DEFAULT_MB: u32 = 250;
/// The cache size slider's ends.
pub const CACHE_MIN_MB: u32 = 50;
pub const CACHE_MAX_MB: u32 = 2000;

/// The download cache's folder.
pub fn cache_dir(user_data: &std::path::Path) -> std::path::PathBuf {
    user_data.join("skins").join("catalog-cache")
}

/// The catalog's build id of Project+.
pub const PPLUS: &str = crate::library::PPLUS;

pub fn cache_bytes(mb: Option<u32>) -> u64 {
    u64::from(mb.unwrap_or(CACHE_DEFAULT_MB).clamp(CACHE_MIN_MB, CACHE_MAX_MB)) * 1024 * 1024
}

/// A skin file to check: its SHA-256 (hex), the fighter (Masquerade's cosmetic id:
/// `costume_slots::kind_for_cosmetic` gives its gmCharacterKind), the stock CSS slot it stands in
/// for, and the file's size.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinRef {
    pub sha256: String,
    pub fighter: u8,
    pub base_slot: u8,
    pub size: u64,
}

/// A build as the catalog's page calls name it: "" for Project+ (the catalog's build "pplus").
pub fn server_game(build: &str) -> &str {
    if build == PPLUS {
        ""
    } else {
        build
    }
}

/// 64 lowercase hex digits.
pub fn valid_sha256(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// An error of the server, as the sync needs to tell them apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerError {
    /// 401: not signed in.
    SignedOut,
    /// 404: the server has no such file or entry.
    Unknown,
    /// 410: off the catalog.
    Removed,
    /// 400/409: the server refused it (the reason).
    Refused(String),
    /// Anything else (network, 429, 5xx): worth another try later.
    Other(String),
}

impl std::fmt::Display for ServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ServerError::SignedOut => f.write_str("not signed in"),
            ServerError::Unknown => f.write_str("the server has no such skin"),
            ServerError::Removed => f.write_str("the skin is off the catalog"),
            ServerError::Refused(why) | ServerError::Other(why) => f.write_str(why),
        }
    }
}

/// The accounts server's catalog calls (the app wires `AccountsHttpClient` with the session token).
pub trait CatalogServer: Send + Sync {
    /// A page of the catalog of `build` (Project+ "pplus"), every fighter's or one's.
    fn list(&self, build: &str, fighter: Option<u8>, page: u32) -> BoxFuture<'_, Result<CatalogPage, ServerError>>;
    /// A catalog file (costume or picture) by its SHA-256.
    fn file(&self, sha256: &str) -> BoxFuture<'_, Result<Vec<u8>, ServerError>>;
    /// Asks the admins for the skin of a page: the request's id.
    fn request(&self, url: &str, fighter: Option<u8>) -> BoxFuture<'_, Result<i64, ServerError>>;
    /// Says which catalog skins of `build` this launcher has turned on (`PUT /v1/me/skins`).
    fn say_in_use(&self, build: &str, ids: &[u32]) -> BoxFuture<'_, Result<(), ServerError>>;
    /// The catalog skins of `build` players have on: (id, players), most first.
    fn in_use(&self, build: &str) -> BoxFuture<'_, Result<Vec<(u32, u32)>, ServerError>>;
    // Admins (the launcher's Requests view):
    fn upload_file(&self, sha256: &str, kind: &str, bytes: Vec<u8>) -> BoxFuture<'_, Result<(), ServerError>>;
    fn publish(&self, manifest: Value, request_id: Option<i64>) -> BoxFuture<'_, Result<CatalogItem, ServerError>>;
    fn remove(&self, id: u32, reason: &str) -> BoxFuture<'_, Result<CatalogItem, ServerError>>;
    fn restore(&self, id: u32) -> BoxFuture<'_, Result<CatalogItem, ServerError>>;
    fn requests(&self, status: &str) -> BoxFuture<'_, Result<Vec<SkinRequest>, ServerError>>;
    fn reject(&self, id: i64) -> BoxFuture<'_, Result<(), ServerError>>;
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Mutex;

    /// An accounts server in memory: its catalog and files.
    #[derive(Default)]
    pub struct FakeServer {
        pub items: Mutex<Vec<CatalogItem>>,
        pub files: Mutex<HashMap<String, Vec<u8>>>,
        pub fetched: Mutex<Vec<String>>,
        pub fail: Mutex<bool>,
        /// What launchers said they have on: (build, ids), the last first.
        pub said: Mutex<Vec<(String, Vec<u32>)>>,
        pub in_use: Mutex<Vec<(u32, u32)>>,
    }

    impl FakeServer {
        pub fn add(&self, item: CatalogItem, costume: Vec<u8>) {
            self.files.lock().unwrap().insert(item.costume.sha256.clone(), costume);
            self.items.lock().unwrap().push(item);
        }
    }

    impl CatalogServer for FakeServer {
        fn list(&self, build: &str, fighter: Option<u8>, page: u32) -> BoxFuture<'_, Result<CatalogPage, ServerError>> {
            let build = build.to_owned();
            Box::pin(async move {
                if *self.fail.lock().unwrap() {
                    return Err(ServerError::Other("network".into()));
                }
                let all: Vec<CatalogItem> = self
                    .items
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|i| i.build == build && fighter.is_none_or(|f| f == i.fighter))
                    .cloned()
                    .collect();
                // Pages of 2, so tests see more than one.
                let items: Vec<CatalogItem> = all.iter().skip(page as usize * 2).take(2).cloned().collect();
                Ok(CatalogPage { more: all.len() > (page as usize + 1) * 2, items })
            })
        }
        fn file(&self, sha256: &str) -> BoxFuture<'_, Result<Vec<u8>, ServerError>> {
            let sha256 = sha256.to_owned();
            Box::pin(async move {
                self.fetched.lock().unwrap().push(sha256.clone());
                if *self.fail.lock().unwrap() {
                    return Err(ServerError::Other("network".into()));
                }
                self.files.lock().unwrap().get(&sha256).cloned().ok_or(ServerError::Unknown)
            })
        }
        fn say_in_use(&self, build: &str, ids: &[u32]) -> BoxFuture<'_, Result<(), ServerError>> {
            let (build, ids) = (build.to_owned(), ids.to_vec());
            Box::pin(async move {
                if *self.fail.lock().unwrap() {
                    return Err(ServerError::Other("network".into()));
                }
                self.said.lock().unwrap().insert(0, (build, ids));
                Ok(())
            })
        }
        fn in_use(&self, _build: &str) -> BoxFuture<'_, Result<Vec<(u32, u32)>, ServerError>> {
            Box::pin(async move {
                if *self.fail.lock().unwrap() {
                    return Err(ServerError::Other("network".into()));
                }
                Ok(self.in_use.lock().unwrap().clone())
            })
        }
        fn request(&self, _url: &str, _fighter: Option<u8>) -> BoxFuture<'_, Result<i64, ServerError>> {
            Box::pin(async { Ok(1) })
        }
        fn upload_file(&self, sha256: &str, _kind: &str, bytes: Vec<u8>) -> BoxFuture<'_, Result<(), ServerError>> {
            let sha256 = sha256.to_owned();
            Box::pin(async move {
                self.files.lock().unwrap().insert(sha256, bytes);
                Ok(())
            })
        }
        fn publish(&self, _manifest: Value, _request_id: Option<i64>) -> BoxFuture<'_, Result<CatalogItem, ServerError>> {
            Box::pin(async { Err(ServerError::Refused("not in the fake".into())) })
        }
        fn remove(&self, _id: u32, _reason: &str) -> BoxFuture<'_, Result<CatalogItem, ServerError>> {
            Box::pin(async { Err(ServerError::Unknown) })
        }
        fn restore(&self, _id: u32) -> BoxFuture<'_, Result<CatalogItem, ServerError>> {
            Box::pin(async { Err(ServerError::Unknown) })
        }
        fn requests(&self, _status: &str) -> BoxFuture<'_, Result<Vec<SkinRequest>, ServerError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn reject(&self, _id: i64) -> BoxFuture<'_, Result<(), ServerError>> {
            Box::pin(async { Ok(()) })
        }
    }

    pub fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppo-skins-sync-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ppo_common::fs_stat::create_dir_all(&dir).unwrap();
        dir
    }
}
