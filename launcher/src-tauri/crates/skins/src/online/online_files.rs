//! `<User>/Online/skins.json`, launcher -> game (docs/design/skins-library.md §8; the core's
//! Online/Skins.h reads it at most once a second): `{ "version": 1, "own": [{ kind, slot, baseSlot,
//! online, ids, pictures? }], "replaced": [{ kind, slot, costumes, baseSlot?, ids, pictures? }] }`, this machine's
//! extra CSS slots of this Play start and its skins in a costume's place. The lock-in carries
//! their base slot (a costume's place without one: the costume itself). `ids`: what the game tells the other players of a picked skin, and knows theirs by (§8.1).
//! `pictures`: the skin's pictures file ([`super::pictures`]) when it has one, which
//! Dolphin copies into the game for a port that plays the skin.

use super::play_files::{OwnSlot, ReplacedSlot};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const VERSION: u32 = 1;

#[derive(Serialize)]
struct SkinsFile<'a> {
    version: u32,
    own: &'a [OwnSlot],
    #[serde(skip_serializing_if = "<[ReplacedSlot]>::is_empty")]
    replaced: &'a [ReplacedSlot],
}

pub fn skins_file_path(online_dir: &Path) -> PathBuf {
    online_dir.join("skins.json")
}

/// Writes `Online/skins.json` (beside, then renamed: the game never reads half a file). Unchanged
/// content is not written again. Ok(true): written.
pub fn write_skins_file(online_dir: &Path, own: &[OwnSlot], replaced: &[ReplacedSlot]) -> std::io::Result<bool> {
    let path = skins_file_path(online_dir);
    let json = serde_json::to_vec_pretty(&SkinsFile { version: VERSION, own, replaced }).map_err(std::io::Error::other)?;
    if std::fs::read(&path).is_ok_and(|old| old == json) {
        return Ok(false);
    }
    ppo_common::fs_stat::create_dir_all(online_dir)?;
    let tmp = online_dir.join("skins.json.tmp");
    std::fs::write(&tmp, &json)?;
    std::fs::rename(&tmp, &path)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::online::testing::temp_dir;
    use serde_json::{json, Value};

    #[test]
    fn names_the_own_slots_and_is_written_once() {
        let dir = temp_dir("online-file");
        let online = dir.join("Online");
        let pictures = dir.join("a.brres");
        let own = [
            OwnSlot { kind: 0, slot: 20, base_slot: 1, online: true, ids: "0a1b2c3d4e5f".into(), pictures: Some(pictures.clone()) },
            OwnSlot { kind: 7, slot: 15, base_slot: 2, online: false, ids: String::new(), pictures: None },
        ];
        let replaced = [6, 7].map(|c| ReplacedSlot { kind: 7, slot: 0x7A + c, costumes: vec![c], base_slot: (c == 7).then_some(0), ids: "5f4e3d2c1b0a".into(), pictures: None });
        assert!(write_skins_file(&online, &own, &replaced).unwrap());
        assert!(!write_skins_file(&online, &own, &replaced).unwrap(), "unchanged: not written again");
        let read: Value = serde_json::from_slice(&std::fs::read(skins_file_path(&online)).unwrap()).unwrap();
        assert_eq!(
            read,
            json!({ "version": 1, "own": [
                { "kind": 0, "slot": 20, "baseSlot": 1, "online": true, "ids": "0a1b2c3d4e5f", "pictures": pictures },
                { "kind": 7, "slot": 15, "baseSlot": 2, "online": false },
            ], "replaced": [
                { "kind": 7, "slot": 128, "costumes": [6], "ids": "5f4e3d2c1b0a" },
                { "kind": 7, "slot": 129, "costumes": [7], "baseSlot": 0, "ids": "5f4e3d2c1b0a" },
            ] })
        );
        // No skins this start: the last start's slots go.
        assert!(write_skins_file(&online, &[], &[]).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
