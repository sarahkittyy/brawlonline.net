//! The Brawl Online skin catalog as the Skins page uses it (docs/design/skins-library.md §10): the
//! seam between the page's endpoints (library_setup.rs) and the accounts server's catalog and
//! request calls, which the skin sync side implements (`CatalogClient`). Until it is wired, the
//! launcher has [`NoCatalog`]: the catalog lists nothing and its calls say it isn't there.
//!
//! - Every player lists a fighter's catalog skins and installs one (its costume and pictures, then
//!   `Library::add_catalog`, which checks it again here).
//! - Any player asks for an outside skin (a GameBanana / Brawl Mart / other link) to be added.
//! - An admin lists the requests, rejects one, or approves it: the launcher fetches the link, packs
//!   every costume in it (pack.rs, the same checks every receiver runs), renders each safe one's
//!   thumbnail, and publishes the bundles.

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};

/// A catalog skin as listed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogItem {
    pub id: u32,
    /// Masquerade's cosmetic id.
    pub fighter: u8,
    pub base_slot: u32,
    pub name: String,
    #[serde(default)]
    pub author: Option<String>,
    pub sha256: String,
    pub size: u64,
    /// Its thumbnail (an https or data: URL), when the bundle has one.
    #[serde(default)]
    pub thumb: Option<String>,
    /// Seconds since 1970.
    #[serde(default)]
    pub added: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CatalogPage {
    pub items: Vec<CatalogItem>,
    pub more: bool,
}

/// A catalog skin's files, fetched.
#[derive(Debug, Clone, Default)]
pub struct CatalogFiles {
    pub costume: Vec<u8>,
    pub csp: Option<Vec<u8>>,
    pub stc: Option<Vec<u8>>,
    pub bp: Option<Vec<u8>>,
}

/// A player's request for an outside skin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinRequest {
    pub id: u64,
    pub url: String,
    /// Masquerade's cosmetic id, when the player asked from a fighter's list.
    #[serde(default)]
    pub fighter: Option<u8>,
    /// How many players asked for it.
    #[serde(default)]
    pub count: u32,
    /// Seconds since 1970 (the first ask).
    #[serde(default)]
    pub at: i64,
}

/// The accounts server's catalog calls (the app wires them with the session's token). Errors are
/// shown as they are.
pub trait CatalogClient: Send + Sync {
    /// `build`: mm's game key ("" for Project+).
    fn list(&self, build: &str, fighter: u8, page: u32) -> BoxFuture<'_, Result<CatalogPage, String>>;
    fn item(&self, id: u32) -> BoxFuture<'_, Result<(CatalogItem, CatalogFiles), String>>;
    fn request(&self, url: &str, fighter: Option<u8>) -> BoxFuture<'_, Result<(), String>>;
    /// Admins only (the server says no to others).
    fn requests(&self) -> BoxFuture<'_, Result<Vec<SkinRequest>, String>>;
    fn reject(&self, id: u64) -> BoxFuture<'_, Result<(), String>>;
    /// Publishes a bundle (bundle.rs), answering the request when there is one: the new item's id.
    fn publish(&self, bundle: Vec<u8>, request: Option<u64>) -> BoxFuture<'_, Result<u32, String>>;
}

/// No catalog: lists are empty, everything else is an error.
pub struct NoCatalog;

const NOT_THERE: &str = "The skin catalog isn't available.";

impl CatalogClient for NoCatalog {
    fn list(&self, _: &str, _: u8, _: u32) -> BoxFuture<'_, Result<CatalogPage, String>> {
        Box::pin(async { Ok(CatalogPage::default()) })
    }
    fn item(&self, _: u32) -> BoxFuture<'_, Result<(CatalogItem, CatalogFiles), String>> {
        Box::pin(async { Err(NOT_THERE.to_owned()) })
    }
    fn request(&self, _: &str, _: Option<u8>) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err(NOT_THERE.to_owned()) })
    }
    fn requests(&self) -> BoxFuture<'_, Result<Vec<SkinRequest>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn reject(&self, _: u64) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err(NOT_THERE.to_owned()) })
    }
    fn publish(&self, _: Vec<u8>, _: Option<u64>) -> BoxFuture<'_, Result<u32, String>> {
        Box::pin(async { Err(NOT_THERE.to_owned()) })
    }
}
