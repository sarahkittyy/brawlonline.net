//! The module's types (the page's are launcher/src/game_assets/types.ts).
//!
//! The launcher's look comes from the user's own copy of Brawl and the P+ SD card: menu frames,
//! panels, fonts and stock icons are extracted at first run into a local cache (never shipped, never
//! committed). See ppo-brawl-assets for the decoders and the asset catalog, and
//! launcher/PPLUS_PORTING.md for the rationale.

use serde::Serialize;
use serde_json::Value;

/// URL scheme the launcher serves the asset cache on.
pub const GAME_ASSET_SCHEME: &str = "game-asset";
/// The host of the cache's addresses (`cache` in GAME_ASSET_BASE_URL).
pub const GAME_ASSET_HOST: &str = "cache";
pub const GAME_ASSET_BASE_URL: &str = "game-asset://cache/";

/// `GameAssetManifest`: mirrors `AssetManifest` of ppo-brawl-assets. Here it is the JSON itself: the
/// manager hands on whatever manifest.json of the cache holds (a manifest of an older launcher, or one
/// changed by hand), keys in JavaScript's order.
pub type GameAssetManifest = Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GameAssetsStatus {
    /// No disc chosen yet, or nothing extracted: the plain fallback look.
    None,
    Extracting,
    Ready,
    Error,
}

impl GameAssetsStatus {
    /// The enum's value as the page has it ("NONE", ...).
    pub fn as_str(self) -> &'static str {
        match self {
            GameAssetsStatus::None => "NONE",
            GameAssetsStatus::Extracting => "EXTRACTING",
            GameAssetsStatus::Ready => "READY",
            GameAssetsStatus::Error => "ERROR",
        }
    }
}

/// `GameAssetsState["progress"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameAssetsProgress {
    pub done: u32,
    pub total: u32,
    pub label: String,
}

/// `GameAssetsState`. `manifest` is `null` or the manifest; `progress` and `error` are left out when
/// there is none.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GameAssetsState {
    pub status: GameAssetsStatus,
    pub manifest: GameAssetManifest,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<GameAssetsProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl GameAssetsState {
    /// `{ status, manifest }`.
    pub fn new(status: GameAssetsStatus, manifest: GameAssetManifest) -> Self {
        Self { status, manifest, progress: None, error: None }
    }
}
