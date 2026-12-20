//! The files between the launcher and the game for skins (docs/design/skins-sync.md §3):
//!
//! - `<User>/Online/skins.json`, launcher -> game, written whenever it changes (the game reads it
//!   about twice a second like the other `Online/*.json`):
//!   `{ "show": bool, "own": [{ fighter, kind, slot, fileNo, baseSlot, sha256, size, path }], "ready": [{ sha256, size, path }] }`.
//!   `own` maps this machine's CSS slots to its library skins (the lock-in then carries the base slot
//!   and `sk`); `ready` is the other players' checked files (the core's `skr`).
//! - `game-status.json` `skins`, game -> launcher: `{ "session": id, "want": [SharedSkin],
//!   "first": sha256 | null }`: match found's other players' skins, and the one a heard lock-in names.

use super::{valid_sha256, LibrarySkin, SharedSkin};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnSkin {
    /// Masquerade's cosmetic id.
    pub fighter: u8,
    /// gmCharacterKind.
    pub kind: u8,
    /// This machine's CSS slot and the costume file number it loads there (the match setup's).
    pub slot: u8,
    pub file_no: Option<u8>,
    pub base_slot: u8,
    pub sha256: String,
    pub size: u64,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadySkin {
    pub sha256: String,
    pub size: u64,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinsFile {
    pub show: bool,
    pub own: Vec<OwnSkin>,
    pub ready: Vec<ReadySkin>,
}

impl SkinsFile {
    /// `own`: every enabled library skin of the build with its file (each extra CSS slot the lock-in
    /// must carry as its base slot; only the shared ones can play on the other machines, the rest
    /// fall back there); `ready`: the fetcher's; `show`: the setting (off, `ready` is empty whatever
    /// was passed).
    pub fn new(own: &[(LibrarySkin, PathBuf)], ready: &BTreeMap<String, (u64, PathBuf)>, show: bool) -> SkinsFile {
        SkinsFile {
            show,
            own: own
                .iter()
                .filter_map(|(s, path)| {
                    let slot = s.slot?;
                    Some(OwnSkin { fighter: s.fighter, kind: s.kind, slot, file_no: s.file_no, base_slot: s.base_slot, sha256: s.sha256.clone(), size: s.size, path: path.to_string_lossy().into_owned() })
                })
                .collect(),
            ready: if show {
                ready.iter().map(|(sha256, (size, path))| ReadySkin { sha256: sha256.clone(), size: *size, path: path.to_string_lossy().into_owned() }).collect()
            } else {
                Vec::new()
            },
        }
    }
}

pub fn skins_file_path(online_dir: &Path) -> PathBuf {
    online_dir.join("skins.json")
}

/// Writes `Online/skins.json` (beside, then renamed: the game never reads half a file). Unchanged
/// content is not written again.
pub fn write_skins_file(online_dir: &Path, file: &SkinsFile) -> std::io::Result<bool> {
    let path = skins_file_path(online_dir);
    let json = serde_json::to_vec_pretty(file).map_err(std::io::Error::other)?;
    if std::fs::read(&path).is_ok_and(|old| old == json) {
        return Ok(false);
    }
    ppo_common::fs_stat::create_dir_all(online_dir)?;
    let tmp = online_dir.join("skins.json.tmp");
    std::fs::write(&tmp, &json)?;
    std::fs::rename(&tmp, &path)?;
    Ok(true)
}

/// What the game said of skins in `game-status.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkinsStatus {
    pub session: String,
    pub want: Vec<SharedSkin>,
    pub first: Option<String>,
}

/// `game-status.json`'s `skins`, if any. Entries that are not a skin are dropped (the game passes on
/// what mm sent; the fetcher checks the rest).
pub fn read_skins_status(status: &Value) -> Option<SkinsStatus> {
    let skins = status.get("skins")?;
    let session = skins.get("session").and_then(Value::as_str).unwrap_or_default().to_owned();
    let want = skins
        .get("want")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(|v| serde_json::from_value::<SharedSkin>(v.clone()).ok()).filter(|s| valid_sha256(&s.sha256)).collect())
        .unwrap_or_default();
    let first = skins.get("first").and_then(Value::as_str).filter(|s| valid_sha256(s)).map(str::to_owned);
    Some(SkinsStatus { session, want, first })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::testing::temp_dir;
    use serde_json::json;

    #[test]
    fn the_skins_file_names_own_and_ready_files() {
        let dir = temp_dir("online-file");
        let own = LibrarySkin {
            sha256: "a".repeat(64),
            size: 10,
            build: "pplus".into(),
            fighter: 33,
            kind: 0x25,
            base_slot: 3,
            slot: Some(21),
            file_no: Some(50),
            enabled: true,
            name: String::new(),
            source: Default::default(),
            added_at: 0,
        };
        let ready = BTreeMap::from([("b".repeat(64), (20u64, PathBuf::from("d/b.pac")))]);
        let file = SkinsFile::new(&[(own, PathBuf::from("l/a.pac"))], &ready, true);
        assert!(write_skins_file(&dir, &file).unwrap());
        assert!(!write_skins_file(&dir, &file).unwrap());
        let read: Value = serde_json::from_slice(&std::fs::read(skins_file_path(&dir)).unwrap()).unwrap();
        assert_eq!(read["own"][0]["baseSlot"], 3);
        assert_eq!(read["own"][0]["slot"], 21);
        assert_eq!(read["own"][0]["fileNo"], 50);
        assert_eq!(read["ready"][0]["size"], 20);
        assert_eq!(read["show"], true);
        // Off: never says it has anything.
        assert!(SkinsFile::new(&[], &ready, false).ready.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_the_games_want_list() {
        let a = "a".repeat(64);
        let status = json!({ "skins": { "session": "m1", "first": a, "want": [
            { "sha256": a, "fighter": 2, "baseSlot": 1, "size": 5 },
            { "sha256": "../../x", "fighter": 2, "baseSlot": 1, "size": 5 },
            { "sha256": a, "fighter": 900, "baseSlot": 1, "size": 5 },
        ] } });
        let read = read_skins_status(&status).unwrap();
        assert_eq!(read.session, "m1");
        assert_eq!(read.want.len(), 1);
        assert_eq!(read.first.as_deref(), Some(a.as_str()));
        assert_eq!(read_skins_status(&json!({})), None);
    }
}
