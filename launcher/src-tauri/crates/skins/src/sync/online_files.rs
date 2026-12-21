//! The files between the launcher and the game for skins online (docs/design/skins-sync.md):
//!
//! - `<User>/Online/skins.json`, launcher -> game (the core's Online/Skins.h reads it at most once a
//!   second): `{ "version": 1, "show": bool, "own": [{ kind, slot, baseSlot, catalogId, online,
//!   pictures? }], "ready": [{ catalogId, kind, baseSlot, pictures? }] }`. `own`: this machine's extra CSS slots of this Play
//!   start (the lock-in carries their base slot, and a catalog skin's id); `ready`: the catalog
//!   skins on this Play's card whose file is here now (the game says it has those, and opens one only
//!   then). `show` false (Settings > Skins off): nothing is ready, so no other player's skin shows.
//!   `pictures`: the skin's pictures file ([`super::pictures`]) when it is here, which Dolphin
//!   copies into the game for a port that plays the skin.
//! - `game-status.json` `skinsWanted`, game -> launcher: the catalog skins other players locked in
//!   that this machine lacked, to fetch for the next games.

use super::play_files::{OwnSlot, PlayRecord};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadySkin {
    pub catalog_id: u32,
    pub kind: u32,
    pub base_slot: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pictures: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinsFile {
    pub version: u32,
    pub show: bool,
    pub own: Vec<OwnSlot>,
    pub ready: Vec<ReadySkin>,
}

impl SkinsFile {
    /// From this Play start's record: `own` as it is, `ready` the catalog skins whose file is there
    /// with its size (a file is put in whole, by rename, after its checks).
    pub fn new(record: &PlayRecord, show: bool) -> SkinsFile {
        let ready = if show {
            record
                .catalog
                .iter()
                .filter(|c| ppo_common::fs_stat::metadata(&c.host).is_ok_and(|m| m.len() == c.size))
                .map(|c| ReadySkin {
                    catalog_id: c.catalog_id,
                    kind: c.kind,
                    base_slot: c.base_slot,
                    pictures: (!c.pictures.as_os_str().is_empty() && ppo_common::fs_stat::exists(&c.pictures)).then(|| c.pictures.clone()),
                })
                .collect()
        } else {
            Vec::new()
        };
        SkinsFile { version: VERSION, show, own: record.own.clone(), ready }
    }
}

pub fn skins_file_path(online_dir: &Path) -> PathBuf {
    online_dir.join("skins.json")
}

/// Writes `Online/skins.json` (beside, then renamed: the game never reads half a file). Unchanged
/// content is not written again. Ok(true): written.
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

/// `skins.json` again from the Play record in `user_data`. Ok(true): it changed.
pub fn refresh_skins_file(user_data: &Path, online_dir: &Path, show: bool) -> std::io::Result<bool> {
    write_skins_file(online_dir, &SkinsFile::new(&PlayRecord::load(user_data), show))
}

/// `game-status.json`'s `skinsWanted`: catalog ids (at most 16).
pub fn read_skins_wanted(status: &Value) -> Vec<u32> {
    status
        .get("skinsWanted")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .filter(|&id| (1..=u64::from(super::catalog::MAX_CATALOG_ID)).contains(&id))
                .map(|id| id as u32)
                .take(16)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::play_files::CardSkin;
    use crate::sync::testing::temp_dir;
    use serde_json::json;

    #[test]
    fn ready_is_the_card_skins_whose_file_is_here() {
        let dir = temp_dir("online-file");
        let here = dir.join("a.pac");
        std::fs::write(&here, b"12345").unwrap();
        let pics = dir.join("a.brres");
        std::fs::write(&pics, b"bres").unwrap();
        let skin = |id, host: &Path, size| CardSkin { catalog_id: id, kind: 0, base_slot: 1, sha256: "a".repeat(64), size, host: host.to_path_buf(), pictures: pics.clone() };
        let record = PlayRecord {
            own: vec![OwnSlot { kind: 0, slot: 20, base_slot: 1, catalog_id: 7, online: true, pictures: None }],
            catalog: vec![skin(7, &here, 5), skin(8, &dir.join("missing.pac"), 5), skin(9, &here, 6)],
        };
        record.save(&dir).unwrap();
        let online = dir.join("Online");
        assert!(refresh_skins_file(&dir, &online, true).unwrap());
        assert!(!refresh_skins_file(&dir, &online, true).unwrap(), "unchanged: not written again");
        let read: Value = serde_json::from_slice(&std::fs::read(skins_file_path(&online)).unwrap()).unwrap();
        assert_eq!(read["version"], 1);
        assert_eq!(read["own"], json!([{ "kind": 0, "slot": 20, "baseSlot": 1, "catalogId": 7, "online": true }]));
        assert_eq!(read["ready"], json!([{ "catalogId": 7, "kind": 0, "baseSlot": 1, "pictures": pics }]), "missing and short files are not ready");
        // Off: own slots stay (the lock-in still needs their base slot), nothing is ready.
        let off = SkinsFile::new(&record, false);
        assert!(off.ready.is_empty() && off.own.len() == 1 && !off.show);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_the_games_wanted_skins() {
        let status = json!({ "skinsWanted": [3, 0, 99999999, "x", 12] });
        assert_eq!(read_skins_wanted(&status), vec![3, 12]);
        assert!(read_skins_wanted(&json!({})).is_empty());
    }
}
