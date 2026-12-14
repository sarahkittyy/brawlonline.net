//! fetch_latest_version.ts: the update channel hook for our Dolphin builds.

use ppo_core::log::Scope;
use ppo_dolphin_base::types::DolphinLaunchType;

pub use ppo_dolphin_base::types::{DolphinDownloadUrls, DolphinVersionResponse};

const LOG: Scope = Scope::new("dolphin/fetchLatestVersion");

/// Update channel hook for our Dolphin builds.
///
/// Slippi asks its GraphQL backend `getLatestDolphin(purpose, includeBeta)` for per-OS
/// download URLs and installs them into `userData/{netplay,playback}`. Our builds
/// are not published yet, so this returns `None`: the launcher then uses the
/// Dolphin executable configured in Settings and never downloads anything.
///
/// To enable updates later: serve `GET /v1/dolphin/latest?purpose=&beta=` from the
/// accounts service (backend-design.md section 2.4) returning this shape, call it
/// here, and DolphinManager will download and install it with the existing
/// installers in this folder (download, windows, macos, linux).
///
/// `include_beta` is `false` where the original's caller leaves it out.
pub async fn fetch_latest_version(dolphin_type: DolphinLaunchType, include_beta: bool) -> Option<DolphinVersionResponse> {
    LOG.debug(format!("Dolphin update channel not configured (type={dolphin_type}, beta={include_beta}); skipping"));
    None
}
