//! What Home's lab button, its dialog and Settings > Add-ons show (launcher/src/dolphin/project_punch/types.ts).
//! Fields are in the order the page has always been given them.

use serde::Serialize;

pub const PROJECT_PUNCH_REPO_URL: &str = "https://github.com/skierrz/pplus-training-mode";
pub const PROJECT_PUNCH_AUTHOR: &str = "skierrz";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPunchRelease {
    /// The build's version (`v1.0.1-pre4`).
    pub version: String,
    pub asset_name: String,
    pub url: String,
    /// The zip's size in bytes.
    #[serde(with = "ppo_ipc::js::number")]
    pub size: f64,
    /// The zip's sha256 (always given for a pinned build).
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobKind {
    Install,
    Update,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobPhase {
    Download,
    Card,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectPunchJob {
    pub kind: JobKind,
    pub phase: JobPhase,
    #[serde(with = "ppo_ipc::js::number")]
    pub current: f64,
    #[serde(with = "ppo_ipc::js::number")]
    pub total: f64,
}

/// `installed`: what the manifest says, as it says it (read loosely).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPunchInstalled {
    pub version: String,
    /// `"tmm"` for P+TMM; null on a card an older launcher made for Project Punch.
    pub pack: serde_json::Value,
    #[serde(with = "ppo_ipc::js::number")]
    pub card_bytes: f64,
    pub pplus_release: serde_json::Value,
    pub boots_to_training: serde_json::Value,
    pub installed_at: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPunchState {
    pub folder: String,
    pub card_path: String,
    pub installed: Option<ProjectPunchInstalled>,
    pub latest: Option<ProjectPunchRelease>,
    pub latest_error: Option<String>,
    pub needs_card: bool,
    pub up_to_date: bool,
    #[serde(with = "ppo_ipc::js::number")]
    pub download_bytes: f64,
    pub job: Option<ProjectPunchJob>,
    pub running: bool,
    pub error: Option<String>,
}
