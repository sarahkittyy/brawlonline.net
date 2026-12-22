//! `<User>/Online/skins.json`, launcher -> game (docs/design/skins-library.md §8; the core's
//! Online/Skins.h reads it at most once a second): `{ "version": 1, "own": [{ kind, slot, baseSlot,
//! online, pictures? }] }`, this machine's extra CSS slots of this Play start. The lock-in carries
//! their base slot. `pictures`: the skin's pictures file ([`super::pictures`]) when it has one, which
//! Dolphin copies into the game for a port that plays the skin.

use super::play_files::OwnSlot;
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const VERSION: u32 = 1;

#[derive(Serialize)]
struct SkinsFile<'a> {
    version: u32,
    own: &'a [OwnSlot],
}

pub fn skins_file_path(online_dir: &Path) -> PathBuf {
    online_dir.join("skins.json")
}

/// Writes `Online/skins.json` (beside, then renamed: the game never reads half a file). Unchanged
/// content is not written again. Ok(true): written.
pub fn write_skins_file(online_dir: &Path, own: &[OwnSlot]) -> std::io::Result<bool> {
    let path = skins_file_path(online_dir);
    let json = serde_json::to_vec_pretty(&SkinsFile { version: VERSION, own }).map_err(std::io::Error::other)?;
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
            OwnSlot { kind: 0, slot: 20, base_slot: 1, online: true, pictures: Some(pictures.clone()) },
            OwnSlot { kind: 7, slot: 15, base_slot: 2, online: false, pictures: None },
        ];
        assert!(write_skins_file(&online, &own).unwrap());
        assert!(!write_skins_file(&online, &own).unwrap(), "unchanged: not written again");
        let read: Value = serde_json::from_slice(&std::fs::read(skins_file_path(&online)).unwrap()).unwrap();
        assert_eq!(
            read,
            json!({ "version": 1, "own": [
                { "kind": 0, "slot": 20, "baseSlot": 1, "online": true, "pictures": pictures },
                { "kind": 7, "slot": 15, "baseSlot": 2, "online": false },
            ] })
        );
        // No skins this start: the last start's slots go.
        assert!(write_skins_file(&online, &[]).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
