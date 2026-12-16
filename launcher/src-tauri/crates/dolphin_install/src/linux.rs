//! A Dolphin AppImage's zip extracted into its folder and the AppImage made executable.
//! Compiled everywhere (it runs on any system it is called on); nothing calls it today, and it has
//! not been run.

use crate::error::{InstallError, InstallResult};
use crate::fsx;
use crate::stream_zip::StreamZip;
use ppo_dolphin_base::types::DolphinInstallation;

/// `installDolphinOnLinux`'s argument. `log` `None` is `console.log` (stdout).
pub struct InstallDolphinOnLinux<'a> {
    pub asset_path: &'a str,
    pub destination_folder: &'a str,
    pub installation: &'a dyn DolphinInstallation,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
}

// TODO: Figure out how to make this not depend on DolphinLaunchType
pub async fn install_dolphin_on_linux(opts: InstallDolphinOnLinux<'_>) -> InstallResult<()> {
    let InstallDolphinOnLinux { asset_path, destination_folder, installation, log } = opts;
    let log = |message: String| match log {
        Some(log) => log(message),
        None => println!("{message}"),
    };
    let removed: InstallResult<()> = async {
        let dolphin_app_image_path = installation.find_dolphin_executable().await.map_err(|err| InstallError::new(err.message))?;
        log(format!("{dolphin_app_image_path} already exists. Deleting..."));
        fsx::rm_rf(&dolphin_app_image_path).await
    }
    .await;
    if removed.is_err() {
        log("No existing AppImage found".to_owned());
    }

    let (asset, destination) = (asset_path.to_owned(), destination_folder.to_owned());
    fsx::blocking(move || StreamZip::open(&asset)?.extract_all(&destination).map(|_| ())).await?;

    // make the appimage executable because sometimes it doesn't have the right perms out the gate
    let dolphin_app_image_path = installation.find_dolphin_executable().await.map_err(|err| {
        let mut out = InstallError::new(err.message);
        out.code = err.code.map(str::to_owned);
        out
    })?;
    log("Setting executable permissions...".to_owned());
    fsx::chmod_mode(&dolphin_app_image_path, 0o755).await
}
