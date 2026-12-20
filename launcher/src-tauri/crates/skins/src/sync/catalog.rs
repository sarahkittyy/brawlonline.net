//! The skin catalog (docs/design/skins-sync.md): the entries as the server lists them
//! (`GET /v1/skins/catalog`), and this launcher's copy of the list,
//! `<userData>/skins/catalog.json`, refreshed whenever the launcher fetches it, so Play's card and
//! the prefetch know every entry without the server.

use super::{CatalogServer, ServerError, SkinRef};
use crate::library::LibrarySkin;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The plugin's marker names hold 24 bits.
pub const MAX_CATALOG_ID: u32 = 0xFF_FFFF;
/// Pages read at most in one refresh (200 entries a page).
const MAX_PAGES: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostumeRef {
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pictures {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
}

/// One catalog entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogItem {
    pub id: u32,
    pub build: String,
    /// Masquerade's cosmetic id.
    pub fighter: u8,
    pub base_slot: u8,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default)]
    pub source: Value,
    pub costume: CostumeRef,
    #[serde(default)]
    pub pictures: Pictures,
    /// Milliseconds since 1970.
    #[serde(default)]
    pub added_at: i64,
    /// Admin answers only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

impl CatalogItem {
    pub fn skin_ref(&self) -> SkinRef {
        SkinRef { sha256: self.costume.sha256.clone(), fighter: self.fighter, base_slot: self.base_slot, size: self.costume.size }
    }

    /// gmCharacterKind of its fighter.
    pub fn kind(&self) -> Option<u32> {
        crate::fighters::by_cosmetic(u32::from(self.fighter)).map(|f| u32::from(f.kind))
    }

    /// An entry the game can take: an id the marker holds, a fighter this launcher knows, a base slot
    /// the lock-in carries, a costume key.
    pub fn usable(&self) -> bool {
        (1..=MAX_CATALOG_ID).contains(&self.id) && self.kind().is_some() && self.base_slot < 0x20 && super::valid_sha256(&self.costume.sha256)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CatalogPage {
    pub items: Vec<CatalogItem>,
    #[serde(default)]
    pub more: bool,
}

/// A player's request as admins list them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinRequest {
    pub id: i64,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fighter: Option<u8>,
    pub count: i32,
    pub first_at: i64,
    pub last_at: i64,
    pub status: String,
    #[serde(default)]
    pub catalog_ids: Vec<u32>,
}

/// The catalog id of a library skin added from the catalog (its `source` is
/// `{"kind": "catalog", "id": N}`), read through JSON so the library's source kinds can grow.
pub fn catalog_id_of(skin: &LibrarySkin) -> Option<u32> {
    let v = serde_json::to_value(&skin.source).ok()?;
    if v.get("kind")?.as_str()? != "catalog" {
        return None;
    }
    let id = u32::try_from(v.get("id")?.as_u64()?).ok()?;
    (1..=MAX_CATALOG_ID).contains(&id).then_some(id)
}

/// A library skin may show on its player's port online: it passed the online checks (the library's
/// `checks.verdict == "safe"` when it has one, else its own `usable()`: the stock skeleton, fits).
pub fn online_ok(skin: &LibrarySkin) -> bool {
    let checks = serde_json::to_value(&skin.checks).unwrap_or_default();
    match checks.get("verdict").and_then(Value::as_str) {
        Some(v) => v == "safe",
        None => skin.checks.usable(),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BuildList {
    fetched_at: i64,
    items: Vec<CatalogItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct IndexFile {
    v: u32,
    builds: BTreeMap<String, BuildList>,
}

/// `<userData>/skins/catalog.json`: the last listing of each build's catalog.
pub struct CatalogIndex {
    path: PathBuf,
    file: IndexFile,
}

impl CatalogIndex {
    pub fn path(user_data: &Path) -> PathBuf {
        user_data.join("skins").join("catalog.json")
    }

    pub fn load(user_data: &Path) -> CatalogIndex {
        let path = Self::path(user_data);
        let file = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<IndexFile>(&b).ok()).filter(|f| f.v == 1).unwrap_or_default();
        CatalogIndex { path, file }
    }

    /// The usable entries of `build`, by id.
    pub fn items(&self, build: &str) -> Vec<CatalogItem> {
        self.file.builds.get(build).map(|b| b.items.iter().filter(|i| i.usable()).cloned().collect()).unwrap_or_default()
    }

    pub fn get(&self, build: &str, id: u32) -> Option<CatalogItem> {
        self.file.builds.get(build)?.items.iter().find(|i| i.id == id).cloned()
    }

    pub fn fetched_at(&self, build: &str) -> Option<i64> {
        self.file.builds.get(build).map(|b| b.fetched_at)
    }

    /// Replaces `build`'s list with `items` and saves (written beside, then renamed).
    pub fn set(&mut self, build: &str, mut items: Vec<CatalogItem>, now_ms: i64) -> std::io::Result<()> {
        items.sort_by_key(|i| i.id);
        items.dedup_by_key(|i| i.id);
        self.file.v = 1;
        self.file.builds.insert(build.to_owned(), BuildList { fetched_at: now_ms, items });
        if let Some(dir) = self.path.parent() {
            ppo_common::fs_stat::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(&self.file).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, &self.path)
    }

    /// Lists `build`'s whole catalog from `server` and keeps it. The number of entries.
    pub async fn refresh(&mut self, server: &dyn CatalogServer, build: &str, now_ms: i64) -> Result<usize, ServerError> {
        let mut items = Vec::new();
        for page in 0..MAX_PAGES {
            let p = server.list(build, None, page).await?;
            items.extend(p.items);
            if !p.more {
                break;
            }
        }
        let n = items.len();
        self.set(build, items, now_ms).map_err(|e| ServerError::Other(e.to_string()))?;
        Ok(n)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sync::testing::{temp_dir, FakeServer};

    pub fn item(id: u32, fighter: u8, base_slot: u8, costume: &[u8]) -> CatalogItem {
        CatalogItem {
            id,
            build: "pplus".into(),
            fighter,
            base_slot,
            name: format!("Skin {id}"),
            author: None,
            source: serde_json::json!({ "kind": "gamebanana", "modId": id }),
            costume: CostumeRef { sha256: crate::sync::sha256_hex(costume), size: costume.len() as u64 },
            pictures: Pictures::default(),
            added_at: i64::from(id),
            status: None,
        }
    }

    #[tokio::test]
    async fn refresh_reads_every_page_and_keeps_the_list() {
        let dir = temp_dir("catalog-index");
        let server = FakeServer::default();
        for id in 1..=5 {
            server.add(item(id, 0, 1, &[id as u8; 10]), vec![id as u8; 10]);
        }
        let mut bad = item(6, 0, 1, b"x");
        bad.base_slot = 40;
        server.add(bad, b"x".to_vec());
        let mut index = CatalogIndex::load(&dir);
        assert_eq!(index.refresh(&server, "pplus", 7).await.unwrap(), 6);
        let again = CatalogIndex::load(&dir);
        let ids: Vec<u32> = again.items("pplus").iter().map(|i| i.id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4, 5], "base slot 40 is not one the lock-in carries");
        assert_eq!(again.fetched_at("pplus"), Some(7));
        assert!(again.items("other").is_empty());
        // The server unreachable: the kept list stays.
        *server.fail.lock().unwrap() = true;
        let mut index = CatalogIndex::load(&dir);
        assert!(index.refresh(&server, "pplus", 8).await.is_err());
        assert_eq!(CatalogIndex::load(&dir).items("pplus").len(), 5);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
