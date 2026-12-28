//! Product identity and service hosts.
//!
//! Everything user-visible that names the product reads PRODUCT_NAME, so a rename
//! is a change here plus the matching `productName` fields in package.json,
//! release/app/package.json and electron-builder.json (a unit test checks they
//! agree). Add the old name to LEGACY_PRODUCT_NAMES so existing profiles move over.
//!
//! Hostnames are configuration. They default to BASE_DOMAIN (website, accounts API,
//! update feed) and its "mm" subdomain (matchmaking), and can
//! be overridden at runtime with environment variables (see
//! `resolve_service_urls` in ppo-accounts' config), e.g. for a local
//! accounts service during development.

use serde::{Deserialize, Serialize};

pub const PRODUCT_NAME: &str = "Brawl Online";

/// Lower-case, filesystem- and URL-safe form of the product name ("brawl-online").
/// (`PRODUCT_NAME.toLowerCase().replace(/[^a-z0-9]+/g, "-")`: a test checks it against [`product_slug`].)
pub const PRODUCT_SLUG: &str = "brawl-online";

/// The slug of a name: lower case, every run of other characters than a-z and 0-9 one "-".
pub fn product_slug(name: &str) -> String {
    let mut slug = String::new();
    let mut in_run = false;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
            in_run = false;
        } else if !in_run {
            slug.push('-');
            in_run = true;
        }
    }
    slug
}

/// Earlier names of the product, newest first. The profile folder and the default replay folder are
/// named after the product, so the launcher looks for these on start (see ppo-platform's
/// legacy_user_data and ppo-settings' default_settings).
pub const LEGACY_PRODUCT_NAMES: &[&str] = &["PlusOnline"];

/// The game the client is for. Shown in copy such as "Launch Project+".
pub const GAME_NAME: &str = "Project+";

pub const BASE_DOMAIN: &str = "brawlonline.net";

/// The community Discord server, linked from the header and the website.
pub const DISCORD_INVITE_URL: &str = "https://discord.gg/BsR9xq5bgM";

/// The app id: electron-builder.json's appId (the macOS bundle id) and, on Windows, the
/// AppUserModelID. The NSIS installer gives the Start Menu shortcut this AppUserModelID, and
/// Windows names notifications after the shortcut carrying the process's id, so the launcher sets it
/// (without it, the notification's sender is not the launcher's name).
pub const APP_ID: &str = "net.brawlonline.launcher";

/// The launcher's URL scheme (electron-builder.json `protocols`): `brawlonline://room/create?ruleset=<code>`
/// links from the website's `/r/<code>` pages (brawl_link.rs, docs/rulesets-protocol.md §4).
pub const URL_SCHEME: &str = "brawlonline";

/// `typeof defaultServiceUrls`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceUrls {
    /// HTTP accounts API (server/crates/accounts), served under /v1 on the apex domain.
    pub accounts_api: String,
    /// Matchmaking server (ENet/UDP 43113, a DNS-only record); Dolphin uses it, the launcher only displays it.
    pub matchmaking_host: String,
    /// The website, which also serves the pages the account emails link to (email
    /// verification, password reset; proxied to the accounts service).
    pub website: String,
    /// electron-updater "generic" feed with the launcher releases (latest.yml etc.); not browsable (403).
    pub launcher_updates: String,
}

/// `defaultServiceUrls`.
pub fn default_service_urls() -> ServiceUrls {
    ServiceUrls {
        accounts_api: format!("https://{BASE_DOMAIN}"),
        matchmaking_host: format!("mm.{BASE_DOMAIN}"),
        website: format!("https://{BASE_DOMAIN}"),
        launcher_updates: format!("https://{BASE_DOMAIN}/updates/launcher"),
    }
}

/// Whether the macOS launcher updates itself in place, as on Windows and Linux.
///
/// An update installs on macOS through Squirrel.Mac, which refuses an update whose code
/// signature does not match the running app's. Released macOS builds are signed with our Developer
/// ID and notarized (.github/scripts/package-launcher-macos.sh), so they update in place. With
/// false (an ad-hoc signed build, whose signature never matches) the launcher only checks the feed
/// (latest-mac.yml) and offers MAC_DOWNLOAD_URL instead (launcher_update.rs).
pub const MAC_SELF_UPDATE: bool = true;

/// The website's macOS download, offered for updates while MAC_SELF_UPDATE is false.
pub const MAC_DOWNLOAD_URL: &str = "https://brawlonline.net/downloads/BrawlOnline.dmg";

/// The same for Intel Macs.
pub const MAC_X64_DOWNLOAD_URL: &str = "https://brawlonline.net/downloads/BrawlOnline-x64.dmg";

/// The website's download of the newest launcher for a platform and CPU (process.platform,
/// process.arch), which the release workflow keeps current (client.yml's DOWNLOADS): the update
/// bar's "Download manually". Linux and macOS have an x86_64 and an arm64 build.
pub fn launcher_download_url(platform: &str, arch: &str) -> String {
    match platform {
        "darwin" if arch == "x64" => MAC_X64_DOWNLOAD_URL.to_owned(),
        "darwin" => MAC_DOWNLOAD_URL.to_owned(),
        "linux" => {
            if arch == "arm64" {
                format!("https://{BASE_DOMAIN}/downloads/BrawlOnline-arm64.AppImage")
            } else {
                format!("https://{BASE_DOMAIN}/downloads/BrawlOnline.AppImage")
            }
        }
        _ => format!("https://{BASE_DOMAIN}/downloads/BrawlOnline-Setup.exe"),
    }
}

// Contract with our Dolphin fork (keep in sync with its CommonPaths.h / settings):
//
// - `user.json` lives in `<Dolphin User folder>/<DOLPHIN_ONLINE_DIR>/user.json`. Slippi's Dolphin
//   uses `<User>/Slippi/user.json` (`SLIPPI_DIR`); ours renames only the folder.
// - Online settings the launcher syncs (replay folder, save replays, monthly folders) live in the
//   `[<DOLPHIN_INI_SECTION>]` section of `Config/Dolphin.ini`, with Slippi's key names.
//
// Deliberately not derived from PRODUCT_NAME, so renaming the product does not move user files.
pub const DOLPHIN_ONLINE_DIR: &str = "Online";
pub const DOLPHIN_INI_SECTION: &str = "Online";

/// P+ boots through this DOL in the Dolphin user folder, with the Brawl disc as the default ISO.
pub const PPLUS_NETPLAY_LAUNCHER_DOL: &str = "Project+ Netplay Launcher.dol";
/// P+'s offline launcher DOL (RSBE01.GCT + BOOST.GCT), next to it: Project Punch boots through it.
pub const PPLUS_OFFLINE_LAUNCHER_DOL: &str = "Project+ Offline Launcher.dol";

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }

    fn read_json(rel: &str) -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(root().join(rel)).unwrap()).unwrap()
    }

    #[test]
    fn is_set_in_one_place_package_metadata_must_match_product_name() {
        assert_eq!(read_json("package.json")["productName"], PRODUCT_NAME);
        assert_eq!(read_json("release/app/package.json")["productName"], PRODUCT_NAME);
        assert_eq!(read_json("electron-builder.json")["productName"], PRODUCT_NAME);
    }

    #[test]
    fn derives_a_filesystem_and_url_safe_slug() {
        assert_eq!(PRODUCT_SLUG, "brawl-online");
        assert_eq!(product_slug(PRODUCT_NAME), PRODUCT_SLUG);
        assert_eq!(product_slug("  Ünï Code++ 64 "), "-n-code-64-");
    }

    #[test]
    fn uses_the_reverse_dns_form_of_the_product_domain_as_the_app_id() {
        assert_eq!(BASE_DOMAIN.split('.').rev().collect::<Vec<_>>().join("."), "net.brawlonline");
        assert_eq!(APP_ID, "net.brawlonline.launcher");
        assert_eq!(read_json("electron-builder.json")["appId"], APP_ID);
    }

    #[test]
    fn does_not_list_the_current_name_as_a_legacy_name() {
        assert!(!LEGACY_PRODUCT_NAMES.contains(&PRODUCT_NAME));
    }

    #[test]
    fn publishes_launcher_updates_to_the_configured_feed() {
        assert_eq!(read_json("electron-builder.json")["publish"]["url"], default_service_urls().launcher_updates);
    }

    #[test]
    fn offers_the_website_downloads_the_release_workflow_checks_as_the_manual_download() {
        let workflow = std::fs::read_to_string(root().join("../.github/workflows/client.yml")).unwrap();
        // Every publish job's DOWNLOADS (Linux and Windows, arm64 Linux).
        let downloads: Vec<&str> = workflow
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("DOWNLOADS: "))
            .flat_map(|list| list.split_whitespace())
            .collect();
        for (platform, arch) in [("win32", "x64"), ("linux", "x64"), ("linux", "arm64")] {
            let url = launcher_download_url(platform, arch);
            let name = url.strip_prefix("https://brawlonline.net/downloads/").expect("a website download");
            assert!(downloads.contains(&name), "{name} in {downloads:?}");
        }
        assert_ne!(launcher_download_url("linux", "arm64"), launcher_download_url("linux", "x64"));
        assert_eq!(launcher_download_url("darwin", "arm64"), "https://brawlonline.net/downloads/BrawlOnline.dmg");
        assert_eq!(launcher_download_url("darwin", "x64"), "https://brawlonline.net/downloads/BrawlOnline-x64.dmg");
    }

    #[test]
    fn defaults_every_host_to_the_brawlonline_net_domain() {
        let urls = default_service_urls();
        assert_eq!(urls.accounts_api, "https://brawlonline.net");
        assert_eq!(urls.website, "https://brawlonline.net");
        assert_eq!(urls.matchmaking_host, "mm.brawlonline.net");
        assert_eq!(urls.launcher_updates, "https://brawlonline.net/updates/launcher");
        assert_eq!(
            serde_json::to_string(&urls).unwrap(),
            r#"{"accountsApi":"https://brawlonline.net","matchmakingHost":"mm.brawlonline.net","website":"https://brawlonline.net","launcherUpdates":"https://brawlonline.net/updates/launcher"}"#
        );
        assert_eq!(MAC_DOWNLOAD_URL, format!("https://{BASE_DOMAIN}/downloads/BrawlOnline.dmg"));
    }
}
