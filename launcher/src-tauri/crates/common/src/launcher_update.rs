//! How the launcher takes a new version from its update feed, per system.

use crate::product::MAC_SELF_UPDATE;
use serde::{Deserialize, Serialize};

/// How the launcher handles a new version from its update feed:
///
/// - `install`: the launcher downloads it in the background and "Install update" restarts into it
///   (Slippi's behaviour; Windows and Linux).
/// - `download`: the update is only found, not downloaded, and the update bar opens the website's
///   download instead (macOS when MAC_SELF_UPDATE is false: a build that is not Developer ID signed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LauncherUpdateMode {
    Install,
    Download,
}

/// `getLauncherUpdateMode(platform, macSelfUpdate)`; `platform` is Node's `process.platform`.
pub fn get_launcher_update_mode_with(platform: &str, mac_self_update: bool) -> LauncherUpdateMode {
    if platform == "darwin" && !mac_self_update {
        LauncherUpdateMode::Download
    } else {
        LauncherUpdateMode::Install
    }
}

/// `getLauncherUpdateMode(platform)`: with the build's MAC_SELF_UPDATE.
pub fn get_launcher_update_mode(platform: &str) -> LauncherUpdateMode {
    get_launcher_update_mode_with(platform, MAC_SELF_UPDATE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::MAC_DOWNLOAD_URL;
    use LauncherUpdateMode::{Download, Install};

    #[test]
    fn installs_updates_in_place_on_windows_and_linux_whatever_the_macos_flag() {
        for mac_self_update in [false, true] {
            assert_eq!(get_launcher_update_mode_with("win32", mac_self_update), Install);
            assert_eq!(get_launcher_update_mode_with("linux", mac_self_update), Install);
        }
    }

    #[test]
    fn offers_the_download_on_macos_until_the_build_can_update_itself() {
        assert_eq!(get_launcher_update_mode_with("darwin", false), Download);
        assert_eq!(get_launcher_update_mode_with("darwin", true), Install);
    }

    #[test]
    fn installs_in_place_on_macos_with_the_current_build_developer_id_signed() {
        assert!(MAC_SELF_UPDATE);
        assert_eq!(get_launcher_update_mode("darwin"), Install);
        assert_eq!(get_launcher_update_mode("win32"), Install);
        assert_eq!(get_launcher_update_mode("linux"), Install);
    }

    #[test]
    fn links_the_websites_macos_download() {
        assert_eq!(MAC_DOWNLOAD_URL, "https://brawlonline.net/downloads/BrawlOnline.dmg");
    }

    #[test]
    fn the_mode_is_its_page_string() {
        assert_eq!(serde_json::to_string(&Install).unwrap(), "\"install\"");
        assert_eq!(serde_json::to_string(&Download).unwrap(), "\"download\"");
    }
}
