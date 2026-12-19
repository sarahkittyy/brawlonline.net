//! Built-in games (docs/design/play-anything.md), the mods the launcher downloads and keeps up to
//! date by itself; the page's types are in games/types.ts.
//!
//! Struct fields are declared in the order the page gets their keys (the catalog's games, a
//! game's `installed`, ...). A field left out of the object is
//! `skip_serializing_if = "Option::is_none"`.

use serde::ser::{SerializeMap, Serializer};
use serde::Serialize;

/// A card-only game's codes on its card, paths in the card (mods/types.ts `CardCodeset`).
///
/// Defined here because the mods manager (ppo-dolphin-mods) uses this crate's `InstalledGame`,
/// and the other way round would make the two crates depend on each other. ppo-dolphin-mods'
/// `types::CardCodeset` has the same two fields: convert with `{ gct, config }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct CardCodeset {
    pub gct: String,
    pub config: Option<String>,
}

/// A file of the store, as the catalog names it (its address made absolute).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoreFile {
    pub url: String,
    pub bytes: u64,
}

/// `StoreFile & { sha256: string }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoreFileSha {
    pub url: String,
    pub bytes: u64,
    pub sha256: String,
}

/// A game's official download (see games/types.ts): a makers' `zip` holding its launcher
/// file and its card, or its `card` as a plain file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CatalogSource {
    #[serde(rename_all = "camelCase")]
    Zip { url: String, bytes: u64, launcher_entry: String, card_entry: String, download_bytes: u64 },
    #[serde(rename_all = "camelCase")]
    Card { url: String, bytes: u64, download_bytes: u64 },
}

impl CatalogSource {
    pub fn url(&self) -> &str {
        match self {
            CatalogSource::Zip { url, .. } | CatalogSource::Card { url, .. } => url,
        }
    }
    pub fn bytes(&self) -> u64 {
        match self {
            CatalogSource::Zip { bytes, .. } | CatalogSource::Card { bytes, .. } => *bytes,
        }
    }
    pub fn download_bytes(&self) -> u64 {
        match self {
            CatalogSource::Zip { download_bytes, .. } | CatalogSource::Card { download_bytes, .. } => *download_bytes,
        }
    }
    pub fn is_card(&self) -> bool {
        matches!(self, CatalogSource::Card { .. })
    }
}

/// Its picture; `cover`: box art, shown whole, else a logo on a dark tile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Art {
    pub url: String,
    pub cover: bool,
}

/// A catalog game's launcher file (`url`: our store's copy, when it has one).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CatalogLauncher {
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogCard {
    pub bytes: u64,
    /// The card's root as rooms compare it (DolphinTool sdhash).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// Our store's pack: its size, 0 without one.
    pub packed_bytes: u64,
    /// The card's chunks and their hashes.
    pub index: StoreFileSha,
    /// Our store's pack, in parts; none when the store does not serve the game.
    pub parts: Vec<StoreFile>,
    /// The card as its files (card_files.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<StoreFileSha>,
    /// Our store's packs of its pieces.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packs: Option<Vec<StoreFile>>,
    /// What a first install fetches from `packs`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download: Option<u64>,
}

/// One game of the catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogGame {
    pub id: String,
    pub name: String,
    /// The release, as its makers name it.
    pub release: String,
    /// The disc it is played on (a game ID: "RSBE01").
    pub disc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tagline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<Art>,
    /// Absent: a mod that is only an SD card, its codes from its card (`card_codes`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launcher: Option<CatalogLauncher>,
    pub card: CatalogCard,
    /// Its makers' downloads, tried before our store (absent: our store only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<Vec<CatalogSource>>,
    /// The save the game starts from, from our store.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save: Option<CatalogSave>,
    /// Its older releases, newest first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub releases: Option<Vec<CatalogRelease>>,
    /// Without a launcher: the card's codes Dolphin installs at boot. (Last: it is added after the
    /// rest of the game, `{ ...rest, cardCodes }`.)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_codes: Option<CardCodeset>,
}

/// An older release's launcher file (`{ name, url, bytes, sha256 }`, in that order).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseLauncher {
    pub name: String,
    pub url: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseCard {
    pub bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    pub files: StoreFileSha,
    pub packs: Vec<StoreFile>,
    pub download: u64,
}

/// An older release of a catalog game: its launcher file (our store's) and its card as its files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogRelease {
    pub release: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launcher: Option<ReleaseLauncher>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_codes: Option<CardCodeset>,
    pub card: ReleaseCard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SaveFile {
    pub name: String,
    pub bytes: u64,
}

/// A game's save as its makers ship it: one file in our store, the save's files one after another,
/// deflated (raw).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CatalogSave {
    pub url: String,
    pub bytes: u64,
    pub sha256: String,
    pub files: Vec<SaveFile>,
}

/// What a first install of `game` downloads: from its makers' first download, else from our store.
pub fn game_download_bytes(game: &CatalogGame) -> u64 {
    if let Some(first) = game.sources.as_ref().and_then(|s| s.first()) {
        return first.download_bytes();
    }
    if game.card.packs.is_some() {
        game.card.download.unwrap_or(0)
    } else {
        game.card.packed_bytes
    }
}

/// A picture for a mod the player added themselves (`{ card }` or `{ launcher }`, then `art`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CatalogIcon {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launcher: Option<String>,
    pub art: Art,
}

/// Home's game chips as the catalog sets them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CatalogHome {
    pub featured: Vec<String>,
    pub more: Vec<String>,
}

/// The training pack the lab button installs, as the catalog pins it (`training`): one build of
/// Project+ Training Mode Mod, a zip with its `Project+/` files (docs/design/training-mode.md).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogTraining {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// What the launcher has of a game: its files are in `<games>/<id>/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledGame {
    pub id: String,
    pub name: String,
    pub release: String,
    /// None: a mod that is only an SD card (`card_codes`).
    pub launcher_path: Option<String>,
    pub sd_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_root: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_codes: Option<CardCodeset>,
    /// Its files are the player's own copy of the game, used where they are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<bool>,
    /// The catalog's save of it, as files: a NAND title's `data` folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_dir: Option<String>,
    /// Its launcher file or its card is gone: it is downloaded again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<bool>,
    /// A download of it that did not finish: not a game to play.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial: Option<bool>,
}

/// An older release of a catalog game on this computer (`<games>/<id>/releases/<release>/`).
///
/// `reason` is the text `installed.json` holds (passed on unchecked).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptRelease {
    pub id: String,
    pub release: String,
    pub launcher_path: Option<String>,
    pub sd_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_root: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_codes: Option<CardCodeset>,
    /// (installed.json's values as they are: any truthy value passes)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseOnDisk {
    pub release: String,
    pub bytes: u64,
    /// (installed.json's values as they are: any truthy value passes)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<serde_json::Value>,
}

/// What a game takes on this computer (Settings > Mod Versions).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameOnDisk {
    pub id: String,
    pub name: String,
    pub release: String,
    pub bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial: Option<bool>,
    pub releases: Vec<ReleaseOnDisk>,
}

/// `GameJob.phase`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobPhase {
    Check,
    Download,
    Unpack,
}

/// A download running. Its keys come in two orders: `{ id, release?, phase, done, total }` where a
/// download starts, and `{ phase, done, total, id, release? }` from its progress (the progress
/// spread first): `progress_first`.
#[derive(Debug, Clone, PartialEq)]
pub struct GameJob {
    pub id: String,
    pub release: Option<String>,
    pub phase: JobPhase,
    pub done: f64,
    pub total: f64,
    pub progress_first: bool,
}

impl Serialize for GameJob {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        if !self.progress_first {
            map.serialize_entry("id", &self.id)?;
            if let Some(release) = &self.release {
                map.serialize_entry("release", release)?;
            }
        }
        map.serialize_entry("phase", &self.phase)?;
        map.serialize_entry("done", &JsNumber(self.done))?;
        map.serialize_entry("total", &JsNumber(self.total))?;
        if self.progress_first {
            map.serialize_entry("id", &self.id)?;
            if let Some(release) = &self.release {
                map.serialize_entry("release", release)?;
            }
        }
        map.end()
    }
}

/// A number written as JavaScript writes it (an integral one without ".0").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JsNumber(pub f64);

impl Serialize for JsNumber {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let n = self.0;
        if n.fract() == 0.0 && n.abs() < 9.0e15 {
            if n == 0.0 {
                // (-0 is written 0)
                serializer.serialize_i64(0)
            } else {
                serializer.serialize_i64(n as i64)
            }
        } else if n.is_finite() {
            serializer.serialize_f64(n)
        } else {
            serializer.serialize_unit()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryStatus {
    NotInstalled,
    Installed,
    Update,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameEntry {
    pub game: CatalogGame,
    pub status: EntryStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed_release: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogStatus {
    Ready,
    Unreachable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GamesStateError {
    pub id: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GamesState {
    pub catalog: CatalogStatus,
    pub covers_url: String,
    /// (Always written, an empty list without icons.)
    pub icons: Vec<CatalogIcon>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home: Option<CatalogHome>,
    pub games: Vec<GameEntry>,
    pub job: Option<GameJob>,
    /// The ids waiting their turn, as the page sent them (what `install` was given: a number stays
    /// a number), in the tagged wire form (`JsValue::to_wire`).
    pub queued: Vec<serde_json::Value>,
    pub error: Option<GamesStateError>,
}
