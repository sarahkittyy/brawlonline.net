//! The download cache of catalog skins (docs/design/skins-sync.md): `<userData>/skins/catalog-cache/
//! <sha256>.pac` and `index.json`, at most the size Settings > Skins sets (250 MB by default), the
//! file used longest ago out first. While Play's game runs nothing is deleted (it may read any file
//! its card names; [`DownloadCache::hold`]): what is over the size goes when the game closes. Only
//! files that passed the checks are put in; a file whose bytes no longer hash to its name is dropped
//! when read.

use super::{sha256_hex, valid_sha256};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    sha256: String,
    size: u64,
    /// Milliseconds since 1970.
    last_used: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    files: Vec<Entry>,
}

pub struct DownloadCache {
    dir: PathBuf,
    cap: u64,
    index: Index,
    pinned: HashSet<String>,
    held: bool,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

impl DownloadCache {
    /// Opens the cache in `dir` (made if missing). Index entries without their file, and `.pac`
    /// files without an entry, are dropped.
    pub fn open(dir: impl Into<PathBuf>, cap: u64) -> std::io::Result<DownloadCache> {
        let dir = dir.into();
        ppo_common::fs_stat::create_dir_all(&dir)?;
        let index: Index = std::fs::read(dir.join("index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut index = index;
        let mut seen = HashSet::new();
        index.files.retain(|e| {
            valid_sha256(&e.sha256)
                && seen.insert(e.sha256.clone())
                && ppo_common::fs_stat::metadata(dir.join(format!("{}.pac", e.sha256))).is_ok_and(|m| m.len() == e.size)
        });
        let kept: HashSet<&str> = index.files.iter().map(|e| e.sha256.as_str()).collect();
        if let Ok(read) = std::fs::read_dir(&dir) {
            for f in read.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                let stray = match name.strip_suffix(".pac") {
                    Some(key) => !kept.contains(key),
                    None => name.ends_with(".tmp"),
                };
                if stray {
                    let _ = std::fs::remove_file(f.path());
                }
            }
        }
        let mut cache = DownloadCache { dir, cap, index, pinned: HashSet::new(), held: false };
        cache.evict();
        cache.save();
        Ok(cache)
    }

    fn path(&self, sha256: &str) -> PathBuf {
        self.dir.join(format!("{sha256}.pac"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn total(&self) -> u64 {
        self.index.files.iter().map(|e| e.size).sum()
    }

    pub fn contains(&self, sha256: &str) -> bool {
        self.index.files.iter().any(|e| e.sha256 == sha256)
    }

    /// The file of `sha256` if the cache has it, counted as used now.
    pub fn get(&mut self, sha256: &str) -> Option<PathBuf> {
        let i = self.index.files.iter().position(|e| e.sha256 == sha256)?;
        self.index.files[i].last_used = now_ms();
        self.save();
        Some(self.path(sha256))
    }

    /// The bytes of `sha256`, read back and hashed again; a file that changed on disk is dropped.
    pub fn read(&mut self, sha256: &str) -> Option<Vec<u8>> {
        let path = self.get(sha256)?;
        match std::fs::read(&path) {
            Ok(bytes) if sha256_hex(&bytes) == sha256 => Some(bytes),
            _ => {
                self.remove(sha256);
                None
            }
        }
    }

    /// Puts a checked file in (written beside, then renamed), and makes room for it.
    pub fn put(&mut self, sha256: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
        if !valid_sha256(sha256) || sha256_hex(bytes) != sha256 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not the file of that key"));
        }
        let path = self.path(sha256);
        let tmp = self.dir.join(format!("{sha256}.tmp"));
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, &path)?;
        self.index.files.retain(|e| e.sha256 != sha256);
        self.index.files.push(Entry { sha256: sha256.to_owned(), size: bytes.len() as u64, last_used: now_ms() });
        // (the new file itself is never the one out: pinned until this returns)
        self.pinned.insert(sha256.to_owned());
        self.evict();
        self.pinned.remove(sha256);
        self.save();
        Ok(path)
    }

    pub fn remove(&mut self, sha256: &str) {
        if self.held {
            return;
        }
        self.index.files.retain(|e| e.sha256 != sha256);
        let _ = std::fs::remove_file(self.path(sha256));
        self.save();
    }

    pub fn cap(&self) -> u64 {
        self.cap
    }

    /// A new size; files over it go now (unless held).
    pub fn set_cap(&mut self, cap: u64) {
        self.cap = cap;
        self.evict();
        self.save();
    }

    /// While the game runs (`true`) no file is deleted; at `false` what is over the size goes.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
        if !held {
            self.evict();
            self.save();
        }
    }

    pub fn is_held(&self) -> bool {
        self.held
    }

    /// Settings > Skins' Clear: every file out. Ok(false) while held (nothing deleted: the game may
    /// read them).
    pub fn clear(&mut self) -> bool {
        if self.held {
            return false;
        }
        for e in std::mem::take(&mut self.index.files) {
            let _ = std::fs::remove_file(self.path(&e.sha256));
        }
        self.save();
        true
    }

    /// The SHA-256s the cache has.
    pub fn keys(&self) -> Vec<String> {
        self.index.files.iter().map(|e| e.sha256.clone()).collect()
    }

    /// Where `sha256`'s file is or would be (Play's card names it before it is fetched).
    pub fn file_path(&self, sha256: &str) -> PathBuf {
        self.path(sha256)
    }

    /// The files the running session named (the game was told they are ready); `[]` when it ends.
    pub fn pin(&mut self, keys: impl IntoIterator<Item = String>) {
        self.pinned = keys.into_iter().collect();
        self.evict();
        self.save();
    }

    /// Oldest last use out, never a pinned file, until the total fits.
    fn evict(&mut self) {
        let mut total = self.total();
        if total <= self.cap || self.held {
            return;
        }
        self.index.files.sort_by_key(|e| e.last_used);
        let mut out = Vec::new();
        for e in &self.index.files {
            if total <= self.cap {
                break;
            }
            if !self.pinned.contains(&e.sha256) {
                total -= e.size;
                out.push(e.sha256.clone());
            }
        }
        for key in out {
            self.index.files.retain(|e| e.sha256 != key);
            let _ = std::fs::remove_file(self.path(&key));
        }
    }

    fn save(&self) {
        let tmp = self.dir.join("index.json.tmp");
        if let Ok(json) = serde_json::to_vec(&self.index) {
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, self.dir.join("index.json"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::testing::temp_dir;

    fn file(n: u8, len: usize) -> (String, Vec<u8>) {
        let bytes = vec![n; len];
        (sha256_hex(&bytes), bytes)
    }

    #[test]
    fn the_file_used_longest_ago_goes_first() {
        let dir = temp_dir("cache-lru");
        let mut cache = DownloadCache::open(&dir, 250).unwrap();
        let (a, ab) = file(1, 100);
        let (b, bb) = file(2, 100);
        let (c, cb) = file(3, 100);
        cache.put(&a, &ab).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        cache.put(&b, &bb).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(cache.get(&a).is_some()); // a used after b
        std::thread::sleep(std::time::Duration::from_millis(5));
        cache.put(&c, &cb).unwrap();
        assert!(cache.contains(&a) && cache.contains(&c) && !cache.contains(&b));
        assert!(!ppo_common::fs_stat::exists(dir.join(format!("{b}.pac"))));
        assert_eq!(cache.total(), 200);

        // Reopened: the same files.
        let mut again = DownloadCache::open(&dir, 250).unwrap();
        assert_eq!(again.read(&a).unwrap(), ab);
        assert!(!again.contains(&b));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pinned_files_stay_and_changed_files_are_dropped() {
        let dir = temp_dir("cache-pin");
        let mut cache = DownloadCache::open(&dir, 150).unwrap();
        let (a, ab) = file(1, 100);
        let (b, bb) = file(2, 100);
        cache.put(&a, &ab).unwrap();
        cache.pin([a.clone()]);
        cache.put(&b, &bb).unwrap();
        // Over the cap while a is pinned and b is the newest: both stay until the pin goes.
        assert!(cache.contains(&a) && cache.contains(&b));
        cache.pin([]);
        assert!(!cache.contains(&a) && cache.contains(&b));

        std::fs::write(dir.join(format!("{b}.pac")), vec![9u8; 100]).unwrap();
        assert_eq!(cache.read(&b), None);
        assert!(!cache.contains(&b));
        assert!(cache.put(&a, b"not a").is_err());

        // A stray file and an entry without its file are dropped on open.
        std::fs::write(dir.join(format!("{}.pac", "0".repeat(64))), b"x").unwrap();
        let again = DownloadCache::open(&dir, 150).unwrap();
        assert_eq!(again.total(), 0);
        assert!(!ppo_common::fs_stat::exists(dir.join(format!("{}.pac", "0".repeat(64)))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn held_while_the_game_runs_and_cleared_after() {
        let dir = temp_dir("cache-hold");
        let mut cache = DownloadCache::open(&dir, 150).unwrap();
        let (a, ab) = file(1, 100);
        let (b, bb) = file(2, 100);
        cache.put(&a, &ab).unwrap();
        cache.hold(true);
        cache.put(&b, &bb).unwrap();
        assert!(cache.contains(&a) && cache.contains(&b), "nothing goes while held");
        assert!(!cache.clear());
        cache.set_cap(50);
        assert_eq!(cache.total(), 200);
        cache.hold(false);
        assert_eq!(cache.total(), 0, "over the new size once the game closed");
        cache.set_cap(1000);
        cache.put(&a, &ab).unwrap();
        assert_eq!(cache.file_path(&a), dir.join(format!("{a}.pac")));
        assert!(cache.clear());
        assert!(cache.keys().is_empty() && !ppo_common::fs_stat::exists(dir.join(format!("{a}.pac"))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
