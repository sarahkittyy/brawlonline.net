//! The add-on's types (the page's are launcher/src/dolphin/emissary/types.ts). EmissaryRecomp
//! (emissary.rs): Brawl as a native PC program, an add-on the launcher downloads, keeps up to date
//! and plays Project+ with instead of Dolphin (docs/design/brawl-recompiled.md).
//!
//! Field order is the order the page has always been given the keys in.

use serde::{Deserialize, Serialize};

pub const EMISSARY_REPO: &str = "kalomaze/EmissaryRecomp";
pub const EMISSARY_REPO_URL: &str = "https://github.com/kalomaze/EmissaryRecomp";
pub const EMISSARY_AUTHOR: &str = "kalomaze";

/// What the launcher can play with: bumped when what a release needs from the launcher changes (the
/// launch set-up: BRAWL_ONLINE_CORE's user folder, the hand-off files, the card and codes). A release
/// whose manifest names another protocol is not played (Dolphin plays instead).
pub const EMISSARY_PROTOCOL: f64 = 1.0;

/// A release's `manifest.json` asset (EmissaryRecomp's CI): its version, the Brawl Online core it
/// was built from (a launcher version or a commit) and the launcher protocol it speaks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmissaryManifest {
    pub version: String,
    pub brawl_online: String,
    /// A whole number (parseManifest checks `Number.isInteger`), kept as JavaScript's number.
    #[serde(with = "crate::js_number")]
    pub protocol: f64,
}

/// One download of a release, as GitHub's API lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmissaryAsset {
    pub asset_name: String,
    pub url: String,
    /// The archive's size in bytes.
    #[serde(with = "crate::js_number")]
    pub size: f64,
    /// GitHub's sha256 of the archive, when it gives one.
    pub sha256: Option<String>,
}

/// A release's download for this computer, as GitHub's API lists it (parseRelease's object:
/// `{ version, ...asset, oldCpu, manifestUrl, manifest }`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmissaryRelease {
    /// The release's tag (`v0.6.0`).
    pub version: String,
    pub asset_name: String,
    pub url: String,
    #[serde(with = "crate::js_number")]
    pub size: f64,
    pub sha256: Option<String>,
    /// Windows: the engine for processors without AVX2 (`engine_usa_v2.dll`), in a download of its
    /// own (`-Windows-OldCPU.zip`), fetched only when the release's loader names it
    /// (EmissaryRecomp.missingEngine). Null: the release has none (its main download holds
    /// both engines, or it is not for Windows).
    #[serde(default)]
    pub old_cpu: Option<EmissaryAsset>,
    /// Its manifest.json asset's URL, when it has one (releases before CI have none).
    pub manifest_url: Option<String>,
    /// That manifest, once read; null without one (or when it could not be read).
    pub manifest: Option<EmissaryManifest>,
}

impl EmissaryRelease {
    /// The release's archive (`EmissaryRelease` is `EmissaryAsset & {...}`).
    pub fn asset(&self) -> EmissaryAsset {
        EmissaryAsset { asset_name: self.asset_name.clone(), url: self.url.clone(), size: self.size, sha256: self.sha256.clone() }
    }
}

/// Why Play used Dolphin although Settings > Game says EmissaryRecomp (manager._launchEmissary):
/// `status` the add-on is not ready (its state), `noOnline` the release can't play online with this
/// launcher, `noMods` a mod of Project+ (ppo-dolphin-mods' plus_family) whose build the release's core can't
/// name to mm, `updateFailed` the required update could not be downloaded (`message` says why).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "camelCase")]
pub enum EmissaryFallback {
    Status { status: EmissaryStatus },
    NoOnline,
    NoMods,
    UpdateFailed { message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobKind {
    Install,
    Update,
    GameFiles,
}

/// download: the archive; unpack: into versions/<v>; gameFiles: the disc's files from the ISO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobPhase {
    Download,
    Unpack,
    GameFiles,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmissaryJob {
    pub kind: JobKind,
    pub phase: JobPhase,
    #[serde(with = "crate::js_number")]
    pub current: f64,
    #[serde(with = "crate::js_number")]
    pub total: f64,
}

/// Where the add-on stands (the card's states, docs/design/brawl-recompiled.md §5). Computed from
/// `installed`, `gameFiles`, `job`, `staged`, `running`; the renderer only shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EmissaryStatus {
    /// no release for this platform (an Intel Mac)
    Unavailable,
    /// the release can't run on this processor (Linux without AVX2: host_cpu.rs)
    NeedsNewerCpu,
    /// no valid Brawl disc in Settings > Game
    NeedsDisc,
    NotInstalled,
    /// download or unpack (job)
    Downloading,
    /// the disc's files (job)
    PreparingFiles,
    /// the program is here, the disc's files are not (or are another disc's)
    NeedsFiles,
    Ready,
    UpdateAvailable,
    Running,
}

impl EmissaryStatus {
    /// The status's text (`"needsDisc"`), as in log lines and error messages.
    pub fn as_str(self) -> &'static str {
        match self {
            EmissaryStatus::Unavailable => "unavailable",
            EmissaryStatus::NeedsNewerCpu => "needsNewerCpu",
            EmissaryStatus::NeedsDisc => "needsDisc",
            EmissaryStatus::NotInstalled => "notInstalled",
            EmissaryStatus::Downloading => "downloading",
            EmissaryStatus::PreparingFiles => "preparingFiles",
            EmissaryStatus::NeedsFiles => "needsFiles",
            EmissaryStatus::Ready => "ready",
            EmissaryStatus::UpdateAvailable => "updateAvailable",
            EmissaryStatus::Running => "running",
        }
    }
}

/// `EmissaryState.installed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmissaryInstalled {
    pub version: String,
    /// The program's folder size.
    #[serde(with = "crate::js_number")]
    pub program_bytes: f64,
    pub installed_at: String,
    /// It has Brawl Online's online play (the read-only card and the core), for this launcher; Play uses Dolphin otherwise.
    pub plays_online: bool,
    /// The Brawl Online core it was built from (its manifest), null when unknown.
    pub brawl_online: Option<String>,
    /// It plays a search of several games, switching to the game mm pairs the player in (EmissaryFeatures.gameSwitch).
    pub switches_games: bool,
}

/// `EmissaryState.gameFiles`: the disc's extracted files (how big).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmissaryGameFiles {
    #[serde(with = "crate::js_number")]
    pub bytes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmissaryState {
    pub status: EmissaryStatus,
    /// `<netplay>/emissary-recomp`.
    pub folder: String,
    /// This platform has releases (Windows, Linux).
    pub supported: bool,
    pub installed: Option<EmissaryInstalled>,
    /// The disc's extracted files (how big), null when there are none.
    pub game_files: Option<EmissaryGameFiles>,
    /// The Settings disc is valid and its files are the extracted ones.
    pub game_files_current: bool,
    /// The Settings disc can be used (a valid NTSC-U Brawl image).
    pub disc_ready: bool,
    /// GitHub's latest release for this platform; null while unknown (not asked yet, or offline).
    pub latest: Option<EmissaryRelease>,
    /// Why the latest release is unknown.
    pub latest_error: Option<String>,
    /// Installed and the latest release (or the latest is unknown).
    pub up_to_date: bool,
    /// What the next Download / Update fetches.
    #[serde(with = "crate::js_number")]
    pub download_bytes: f64,
    /// What the program and the disc's files take once installed (the archive unpacked + the disc).
    #[serde(with = "crate::js_number")]
    pub disk_bytes: f64,
    /// A newer version is downloaded and waits for the game to close.
    pub staged: Option<String>,
    pub job: Option<EmissaryJob>,
    /// Its game is open.
    pub running: bool,
    /// The last job's error.
    pub error: Option<String>,
    /// Its Config.toml interpolates the frames above 60 FPS (EmissaryRecomp.interpolates): Match Offline plays a frame less.
    pub interpolates: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn writes_the_fallbacks_as_the_typescript_union() {
        let all = [
            EmissaryFallback::Status { status: EmissaryStatus::NeedsNewerCpu },
            EmissaryFallback::NoOnline,
            EmissaryFallback::NoMods,
            EmissaryFallback::UpdateFailed { message: "HTTP 503".into() },
        ];
        ppo_common::assert_json_eq!(
            serde_json::to_value(all).unwrap(),
            json!([
                { "reason": "status", "status": "needsNewerCpu" },
                { "reason": "noOnline" },
                { "reason": "noMods" },
                { "reason": "updateFailed", "message": "HTTP 503" },
            ])
        );
    }

    #[test]
    fn writes_a_release_in_parse_releases_key_order() {
        let r = EmissaryRelease {
            version: "v0.7.0".into(),
            asset_name: "a-Windows.zip".into(),
            url: "u".into(),
            size: 3.0,
            sha256: None,
            old_cpu: None,
            manifest_url: None,
            manifest: Some(EmissaryManifest { version: "v0.7.0".into(), brawl_online: "0.2.6".into(), protocol: 1.0 }),
        };
        assert_eq!(
            serde_json::to_string(&r).unwrap(),
            r#"{"version":"v0.7.0","assetName":"a-Windows.zip","url":"u","size":3,"sha256":null,"oldCpu":null,"manifestUrl":null,"manifest":{"version":"v0.7.0","brawlOnline":"0.2.6","protocol":1}}"#
        );
    }
}
