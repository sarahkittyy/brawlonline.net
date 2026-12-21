//! Which catalog skins players have on (docs/design/skins-sync.md §11). A running launcher says
//! which of its catalog skins are turned on (`PUT /v1/me/skins`), and reads the counts of the last
//! day (`GET /v1/skins/in-use`) into `<userData>/skins/in-use.json`. Play's card takes the most used
//! first when it can't take the whole catalog (play_files), and the prefetch fetches them first,
//! so an opponent's skin is usually here before the match.

use crate::library::Library;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The ids said at most (the server's MAX_USE_IDS).
pub const MAX_SAID: usize = 64;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InUse {
    pub v: u32,
    /// Milliseconds since 1970.
    pub fetched_at: i64,
    /// (catalog id, players), most first.
    pub items: Vec<(u32, u32)>,
}

impl InUse {
    pub fn path(user_data: &Path) -> PathBuf {
        user_data.join("skins").join("in-use.json")
    }

    pub fn load(user_data: &Path) -> InUse {
        std::fs::read(Self::path(user_data)).ok().and_then(|b| serde_json::from_slice::<InUse>(&b).ok()).filter(|f| f.v == 1).unwrap_or_default()
    }

    pub fn save(&self, user_data: &Path) -> std::io::Result<()> {
        let path = Self::path(user_data);
        if let Some(dir) = path.parent() {
            ppo_common::fs_stat::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, &path)
    }

    /// Each id's place, 0 the most used (ids not listed: none).
    pub fn ranks(&self) -> HashMap<u32, usize> {
        self.items.iter().enumerate().map(|(i, (id, _))| (*id, i)).collect()
    }
}

/// The catalog skins this player has turned on in the library (what the launcher says it has on),
/// at most [`MAX_SAID`], sorted.
pub fn enabled_catalog_ids(library: &Library) -> Vec<u32> {
    let mut ids: Vec<u32> = library.all().iter().filter(|s| s.enabled).filter_map(super::catalog::catalog_id_of).collect();
    ids.sort_unstable();
    ids.dedup();
    ids.truncate(MAX_SAID);
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_and_ranked() {
        let dir = crate::sync::testing::temp_dir("in-use");
        assert_eq!(InUse::load(&dir), InUse::default());
        let u = InUse { v: 1, fetched_at: 5, items: vec![(9, 4), (2, 1)] };
        u.save(&dir).unwrap();
        assert_eq!(InUse::load(&dir), u);
        assert_eq!(u.ranks().get(&9), Some(&0));
        assert_eq!(u.ranks().get(&2), Some(&1));
        assert_eq!(u.ranks().get(&3), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
