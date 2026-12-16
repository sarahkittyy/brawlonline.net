//! Our Dolphin.app copied out of its DMG. The paths are plain functions; the copy,
//! chmod and chown run on any system they are called on, the mount only on macOS. Nothing calls
//! it today, and it has not been run.

use crate::error::InstallResult;
use crate::extract_dmg::{mount_dmg, unmount_dmg};
use crate::fsx;
use ppo_dolphin_base::node_path;

/// Bundle name of our Dolphin build (mainline Dolphin's default).
const DOLPHIN_APP: &str = "Dolphin.app";

/// `installDolphinOnMac`'s argument. `log` `None` is `console.log` (stdout).
pub struct InstallDolphinOnMac<'a> {
    pub asset_path: &'a str,
    pub destination_folder: &'a str,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
}

/// The app in the volume and where it goes.
pub fn app_paths(mount_path: &str, destination_folder: &str) -> (String, String) {
    (node_path::join(&[mount_path, DOLPHIN_APP]), node_path::join(&[destination_folder, DOLPHIN_APP]))
}

/// The app and its binary, which get mode 777 and the user as owner.
pub fn binary_location(destination_folder: &str) -> String {
    node_path::join(&[destination_folder, DOLPHIN_APP, "Contents", "MacOS", "Dolphin"])
}

pub async fn install_dolphin_on_mac(opts: InstallDolphinOnMac<'_>) -> InstallResult<()> {
    let InstallDolphinOnMac { asset_path, destination_folder, log } = opts;
    let log = |message: String| match log {
        Some(log) => log(message),
        None => println!("{message}"),
    };
    log(format!("Extracting to: {destination_folder}"));

    let mount_path = mount_dmg(asset_path).await?;
    let (app_mount_path, dest_path) = app_paths(&mount_path, destination_folder);
    // Use fs-extra's copy() for macOS .app bundles.
    // Replacing this with fs.cp() has previously caused copied apps to fail
    // macOS code-signature validation ("app is damaged" errors).
    if fsx::copy_tree(&app_mount_path, &dest_path, false).await.is_err() {
        log("Failed to copy files from DMG".to_owned());
    }
    unmount_dmg(&mount_path).await?;

    // sometimes permissions aren't set properly after the extraction so we will forcibly set them on install
    let binary = binary_location(destination_folder);
    let app = node_path::join(&[destination_folder, DOLPHIN_APP]);
    // (Promise.all: all four are tried; one failure is enough for the log line.)
    let results = [fsx::chmod_mode(&app, 0o777).await, chown_to_user(&app), fsx::chmod_mode(&binary, 0o777).await, chown_to_user(&binary)];
    if results.iter().any(Result::is_err) {
        log("Could not chown/chmod Dolphin".to_owned());
    }
    Ok(())
}

/// `chown(p, os.userInfo().uid, os.userInfo().gid)`.
#[cfg(unix)]
fn chown_to_user(p: &str) -> InstallResult<()> {
    // SAFETY: getuid and getgid cannot fail.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    std::os::unix::fs::chown(p, Some(uid), Some(gid)).map_err(|err| crate::InstallError::io(&err, "chown", p))
}

/// (libuv's chown does nothing on Windows; os.userInfo() answers uid -1 there.)
#[cfg(not(unix))]
fn chown_to_user(_p: &str) -> InstallResult<()> {
    Ok(())
}
