//! The Skins page's catalog calls ([`crate::catalog::CatalogClient`]) on the running sync: the
//! server's list and files, the costume through the download cache (fetched once, checked against
//! this card's stock), and an admin's publish of a packaging tool bundle (its files uploaded, then
//! its `bundle.json`, which the server checks again).

use super::catalog::CatalogItem;
use super::service::SkinsSync;
use super::{ServerError, PPLUS};
use crate::catalog::{self as page, CatalogClient, CatalogFiles};
use base64::Engine;
use futures::future::BoxFuture;
use std::path::PathBuf;

/// A thumbnail larger than this is not shown inline (the bundle's are a few KB).
const MAX_THUMB: usize = 256 * 1024;

fn shown(e: ServerError) -> String {
    e.to_string()
}

fn listed(item: &CatalogItem, thumb: Option<String>) -> page::CatalogItem {
    page::CatalogItem {
        id: item.id,
        fighter: item.fighter,
        base_slot: u32::from(item.base_slot),
        name: item.name.clone(),
        author: item.author.clone(),
        sha256: item.costume.sha256.clone(),
        size: item.costume.size,
        thumb,
        added: item.added_at / 1000,
    }
}

impl SkinsSync {
    /// The catalog's pictures kept here (`<userData>/skins/catalog-pictures/<sha256>`): the page
    /// shows them again without the server.
    fn picture_path(&self, sha256: &str) -> PathBuf {
        self.user_data().join("skins").join("catalog-pictures").join(sha256)
    }

    /// A catalog picture's bytes, kept on disk once fetched.
    async fn picture(&self, sha256: &str) -> Result<Vec<u8>, String> {
        if !super::valid_sha256(sha256) {
            return Err("not a catalog file".into());
        }
        let path = self.picture_path(sha256);
        if let Ok(bytes) = std::fs::read(&path) {
            if super::sha256_hex(&bytes) == sha256 {
                return Ok(bytes);
            }
        }
        let bytes = self.server().file(sha256).await.map_err(shown)?;
        if super::sha256_hex(&bytes) != sha256 {
            return Err("not the file that was asked for".into());
        }
        if let Some(dir) = path.parent() {
            let _ = ppo_common::fs_stat::create_dir_all(dir);
        }
        let _ = std::fs::write(&path, &bytes);
        Ok(bytes)
    }

    /// The tile's picture: the game's render made at Approve, else the skin's CSP (a skin added
    /// another way, as the staging seed's, has no render).
    async fn thumb_url(&self, item: &CatalogItem) -> Option<String> {
        let sha = item.pictures.thumb.as_deref().or(item.pictures.csp.as_deref())?;
        let bytes = self.picture(sha).await.ok()?;
        (bytes.len() <= MAX_THUMB).then(|| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
    }

    async fn find(&self, id: u32) -> Result<CatalogItem, String> {
        if let Some(item) = self.catalog().into_iter().find(|i| i.id == id) {
            return Ok(item);
        }
        self.refresh_catalog().await.map_err(shown)?;
        self.catalog().into_iter().find(|i| i.id == id).ok_or_else(|| ServerError::Removed.to_string())
    }

    async fn optional_picture(&self, sha: Option<&str>) -> Option<Vec<u8>> {
        self.picture(sha?).await.ok()
    }
}

/// The page's game key ("" for Project+) as the catalog's build.
fn build_of(build: &str) -> &str {
    if build.is_empty() {
        PPLUS
    } else {
        build
    }
}

impl CatalogClient for SkinsSync {
    fn list(&self, build: &str, fighter: u8, page: u32) -> BoxFuture<'_, Result<page::CatalogPage, String>> {
        let build = build_of(build).to_owned();
        Box::pin(async move {
            // The page counts pages from 1, the server from 0.
            let got = self.server().list(&build, Some(fighter), page.saturating_sub(1)).await.map_err(shown)?;
            let items = got.items.iter().filter(|i| i.usable()).collect::<Vec<_>>();
            let thumbs = futures::future::join_all(items.iter().map(|i| self.thumb_url(i))).await;
            Ok(page::CatalogPage { items: items.iter().zip(thumbs).map(|(i, t)| listed(i, t)).collect(), more: got.more })
        })
    }

    fn item(&self, id: u32) -> BoxFuture<'_, Result<(page::CatalogItem, CatalogFiles), String>> {
        Box::pin(async move {
            let item = self.find(id).await?;
            let costume = std::fs::read(self.fetch_costume(&item).await?).map_err(|e| e.to_string())?;
            let p = &item.pictures;
            let (csp, stc, bp) = futures::join!(
                self.optional_picture(p.csp.as_deref()),
                self.optional_picture(p.stc.as_deref()),
                self.optional_picture(p.bp.as_deref())
            );
            let thumb = self.thumb_url(&item).await;
            Ok((listed(&item, thumb), CatalogFiles { costume, csp, stc, bp }))
        })
    }

    fn request(&self, url: &str, fighter: Option<u8>) -> BoxFuture<'_, Result<(), String>> {
        let url = url.to_owned();
        Box::pin(async move { SkinsSync::request(self, &url, fighter).await.map(|_| ()).map_err(shown) })
    }

    fn requests(&self) -> BoxFuture<'_, Result<Vec<page::SkinRequest>, String>> {
        Box::pin(async move {
            let got = SkinsSync::requests(self, "open").await.map_err(shown)?;
            Ok(got
                .into_iter()
                .filter_map(|r| {
                    Some(page::SkinRequest {
                        id: u64::try_from(r.id).ok()?,
                        url: r.url,
                        fighter: r.fighter,
                        count: u32::try_from(r.count).unwrap_or(0),
                        at: r.first_at / 1000,
                    })
                })
                .collect())
        })
    }

    fn reject(&self, id: u64) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let id = i64::try_from(id).map_err(|e| e.to_string())?;
            SkinsSync::reject(self, id).await.map_err(shown)
        })
    }

    fn publish(&self, bundle: Vec<u8>, request: Option<u64>) -> BoxFuture<'_, Result<u32, String>> {
        Box::pin(async move {
            let (manifest, parts) = bundle_parts(&bundle)?;
            let request = request.map(i64::try_from).transpose().map_err(|e| e.to_string())?;
            let item = SkinsSync::publish(self, manifest, parts, request).await.map_err(shown)?;
            Ok(item.id)
        })
    }
}

/// A bundle's manifest, and its files by role.
pub type BundleParts = (serde_json::Value, Vec<(String, Vec<u8>)>);

/// A bundle's manifest and its files by role (costume, csp, stc, bp, thumb), each the file the
/// manifest names with its size and SHA-256.
pub fn bundle_parts(bundle: &[u8]) -> Result<BundleParts, String> {
    let (manifest, files) = ppo_mod_pack::bundle::read(bundle)?;
    let Some(roles) = manifest.get("files").and_then(|f| f.as_object()) else {
        return Err("the bundle lists no files".into());
    };
    if !roles.contains_key("costume") {
        return Err("the bundle has no costume".into());
    }
    let mut parts = Vec::new();
    for (role, entry) in roles {
        let name = entry.get("name").and_then(|n| n.as_str()).unwrap_or_default();
        let sha = entry.get("sha256").and_then(|n| n.as_str()).unwrap_or_default();
        let Some(file) = files.iter().find(|f| f.name == name) else {
            return Err(format!("the bundle's {role} ({name}) is missing"));
        };
        if super::sha256_hex(&file.data) != sha || entry.get("size").and_then(|s| s.as_u64()) != Some(file.data.len() as u64) {
            return Err(format!("the bundle's {role} is not the file its manifest lists"));
        }
        parts.push((role.clone(), file.data.clone()));
    }
    Ok((manifest, parts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppo_mod_pack::bundle::{file_entry, write, BundleFile};
    use std::sync::Arc;

    #[test]
    fn a_bundle_gives_its_manifest_and_files_by_role() {
        let costume = BundleFile { name: "costume.pac".into(), data: vec![1, 2, 3] };
        let thumb = BundleFile { name: "thumb.png".into(), data: vec![9; 10] };
        let manifest = serde_json::json!({ "v": 1, "type": "costume", "fighter": 0, "baseSlot": 0, "name": "Gold",
            "files": { "costume": file_entry(&costume), "thumb": file_entry(&thumb) } });
        let (m, parts) = bundle_parts(&write(&manifest, &[costume.clone(), thumb])).unwrap();
        assert_eq!(m["name"], "Gold");
        assert_eq!(parts.len(), 2);
        assert!(parts.contains(&("costume".to_owned(), vec![1, 2, 3])));

        let wrong = serde_json::json!({ "files": { "costume": { "name": "costume.pac", "sha256": "00", "size": 3 } } });
        assert!(bundle_parts(&write(&wrong, &[costume])).is_err());
    }

    /// The Skins page asks for page 1 first; the server's first page is 0 (it was skipped).
    #[tokio::test]
    async fn the_pages_first_page_is_the_servers_first() {
        use crate::sync::catalog::tests::item;
        use crate::sync::check::tests::skin_file;
        use crate::sync::prefetch::basic_check;
        use crate::sync::service::SyncDeps;
        use crate::sync::testing::{temp_dir, FakeServer};
        let dir = temp_dir("client-pages");
        let server = Arc::new(FakeServer::default());
        for n in 1..=3u8 {
            let f = skin_file(0, n);
            server.add(item(u32::from(n), 19, 0, &f), f);
        }
        let online = dir.join("Online");
        let sync = SkinsSync::new(SyncDeps {
            user_data: dir.clone(),
            server: server.clone(),
            game_running: Arc::new(|| false),
            online_dir: Arc::new(move || online.clone()),
            show: Arc::new(|| true),
            cache_mb: Arc::new(|| 250.0),
            signed_in: Arc::new(|| true),
            verify: Arc::new(basic_check),
        })
        .unwrap();
        // The fake's pages hold 2.
        let first = CatalogClient::list(&*sync, "", 19, 1).await.unwrap();
        assert_eq!(first.items.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 2]);
        assert!(first.more);
        let second = CatalogClient::list(&*sync, "", 19, 2).await.unwrap();
        assert_eq!(second.items.iter().map(|i| i.id).collect::<Vec<_>>(), [3]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
