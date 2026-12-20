//! Skins online (docs/design/skins-sync.md): a player's custom skins offered to their opponents
//! through our server, and the opponents' skins fetched, checked and handed to the game.
//!
//! - [`check`]: the receiver's checks (the server's `skin_check` plus this card's stock costumes).
//! - [`cache`]: the download cache, 100 MB, oldest last use out.
//! - [`fetch`]: match found's want list in, checked files out.
//! - [`decide`]: the host's setup rule and the clash rule, as pure functions the core mirrors.
//! - [`upload`]: which library skins are shared, and keeping the server's copy of that list.
//! - [`online_files`]: `Online/skins.json` (launcher -> game) and `game-status.json`'s `skins`.
//!
//! The library (branch skins-library, its `Library`) is reached through [`SkinSource`] only.

pub mod cache;
pub mod check;
pub mod decide;
pub mod fetch;
pub mod online_files;
pub mod upload;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The most skins an account shares (the server's `common::skins::MAX_SHARED`).
pub const MAX_SHARED: usize = 5;
/// The download cache's size (§1).
pub const CACHE_BYTES: u64 = 100 * 1024 * 1024;

/// One skin of a player's shared list as mm sends it with a match (`players[].skins`) and the
/// accounts server lists it: the file's SHA-256 (hex), the fighter (Masquerade's cosmetic id, the
/// library's `fighter`: `costume_slots::kind_for_cosmetic` gives its gmCharacterKind), the stock CSS
/// slot it stands in for, and the stored file's size.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedSkin {
    pub sha256: String,
    pub fighter: u8,
    pub base_slot: u8,
    pub size: u64,
}

/// A library skin, the fields SYNC reads of `<userData>/skins/library.json`'s entries (branch
/// skins-library's `library::LibrarySkin`, which replaces this one at the merge). `fighter` is
/// Masquerade's cosmetic id, `kind` its gmCharacterKind. `slot` and `file_no` are this machine's CSS
/// slot and costume file number for it while enabled: they never leave the machine. `build` is the
/// catalog's build id, "" or "pplus" for Project+.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySkin {
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub build: String,
    pub fighter: u8,
    #[serde(default)]
    pub kind: u8,
    pub base_slot: u8,
    #[serde(default)]
    pub slot: Option<u8>,
    #[serde(default)]
    pub file_no: Option<u8>,
    pub enabled: bool,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub source: serde_json::Value,
    /// Milliseconds since 1970 (the library's `addedAt`).
    #[serde(default)]
    pub added_at: u64,
}

impl LibrarySkin {
    pub fn shared(&self) -> SharedSkin {
        SharedSkin { sha256: self.sha256.clone(), fighter: self.fighter, base_slot: self.base_slot, size: self.size }
    }
}

/// What SYNC needs of the skin library: the library's `Library` implements it after the merge.
pub trait SkinSource: Send + Sync {
    /// The enabled skins of a build.
    fn enabled(&self, build: &str) -> Vec<LibrarySkin>;
    /// The skin this machine's CSS slot `css_slot` of `fighter` is, if it is one.
    fn skin_for_slot(&self, build: &str, fighter: u8, css_slot: u8) -> Option<LibrarySkin>;
}

/// Until the library is merged: no skins.
pub struct NoLibrary;

impl SkinSource for NoLibrary {
    fn enabled(&self, _build: &str) -> Vec<LibrarySkin> {
        Vec::new()
    }
    fn skin_for_slot(&self, _build: &str, _fighter: u8, _css_slot: u8) -> Option<LibrarySkin> {
        None
    }
}

/// A library skin's file: `<userData>/skins/library/<sha256>.pac`.
pub fn library_file(user_data: &Path, sha256: &str) -> PathBuf {
    user_data.join("skins").join("library").join(format!("{sha256}.pac"))
}

/// The server's key of a build: mm's record id, "" for Project+.
pub fn server_game(build: &str) -> &str {
    if build == "pplus" {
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
    /// 404: the server has no such file.
    Unknown,
    /// 410: taken down.
    Removed,
    /// 400 `bad_skin`: the server's checks refused the file.
    Refused(String),
    /// Anything else (network, 429, 5xx): worth another try later.
    Other(String),
}

/// The accounts server's skin calls (the app wires `AccountsHttpClient` with the session token).
pub trait SkinServer: Send + Sync {
    fn download(&self, sha256: &str) -> BoxFuture<'_, Result<Vec<u8>, ServerError>>;
    fn upload(&self, sha256: &str, file: Vec<u8>) -> BoxFuture<'_, Result<(), ServerError>>;
    /// The account's shared list, every build's: `(game, skin)`.
    fn shared(&self) -> BoxFuture<'_, Result<Vec<(String, SharedSkin)>, ServerError>>;
    fn set_shared(&self, skins: Vec<(String, SharedSkin)>) -> BoxFuture<'_, Result<(), ServerError>>;
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// An accounts server in memory.
    #[derive(Default)]
    pub struct FakeServer {
        pub files: Mutex<HashMap<String, Vec<u8>>>,
        pub removed: Mutex<Vec<String>>,
        pub shared: Mutex<Vec<(String, SharedSkin)>>,
        pub downloads: Mutex<Vec<String>>,
        pub uploads: Mutex<Vec<String>>,
        pub fail: Mutex<bool>,
    }

    impl SkinServer for FakeServer {
        fn download(&self, sha256: &str) -> BoxFuture<'_, Result<Vec<u8>, ServerError>> {
            let sha256 = sha256.to_owned();
            Box::pin(async move {
                self.downloads.lock().unwrap().push(sha256.clone());
                if *self.fail.lock().unwrap() {
                    return Err(ServerError::Other("network".into()));
                }
                if self.removed.lock().unwrap().contains(&sha256) {
                    return Err(ServerError::Removed);
                }
                self.files.lock().unwrap().get(&sha256).cloned().ok_or(ServerError::Unknown)
            })
        }
        fn upload(&self, sha256: &str, file: Vec<u8>) -> BoxFuture<'_, Result<(), ServerError>> {
            let sha256 = sha256.to_owned();
            Box::pin(async move {
                self.uploads.lock().unwrap().push(sha256.clone());
                if sha256_hex(&file) != sha256 {
                    return Err(ServerError::Refused("the file is not the key's".into()));
                }
                self.files.lock().unwrap().insert(sha256, file);
                Ok(())
            })
        }
        fn shared(&self) -> BoxFuture<'_, Result<Vec<(String, SharedSkin)>, ServerError>> {
            Box::pin(async move { Ok(self.shared.lock().unwrap().clone()) })
        }
        fn set_shared(&self, skins: Vec<(String, SharedSkin)>) -> BoxFuture<'_, Result<(), ServerError>> {
            Box::pin(async move {
                let files = self.files.lock().unwrap();
                if skins.iter().any(|(_, s)| !files.contains_key(&s.sha256)) {
                    return Err(ServerError::Refused("unknown_skin".into()));
                }
                *self.shared.lock().unwrap() = skins;
                Ok(())
            })
        }
    }

    pub fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppo-skins-sync-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ppo_common::fs_stat::create_dir_all(&dir).unwrap();
        dir
    }
}
