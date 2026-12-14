//! windows.ts: a Dolphin build's zip extracted into its folder (the downloaded Dolphin, which the
//! launcher does not offer today: `LocalDolphinInstallation.download_and_install` refuses).

use crate::error::InstallResult;
use crate::fsx;
use crate::stream_zip::StreamZip;
use ppo_dolphin_base::node_path;

/// `installDolphinOnWindows`'s argument. `log` `None` is `console.log` (stdout).
pub struct InstallDolphinOnWindows<'a> {
    pub asset_path: &'a str,
    pub destination_folder: &'a str,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
}

pub async fn install_dolphin_on_windows(opts: InstallDolphinOnWindows<'_>) -> InstallResult<()> {
    let InstallDolphinOnWindows { asset_path, destination_folder, log } = opts;
    let log = |message: String| match log {
        Some(log) => log(message),
        None => println!("{message}"),
    };
    // clear Sys folder in case of file removals
    let sys_folder = node_path::join(&[destination_folder, "Sys"]);
    fsx::rm_rf(&sys_folder).await?;

    // don't need to backup user files since our zips don't contain them
    log(format!("Extracting {asset_path} to: {destination_folder}"));
    let (asset, destination) = (asset_path.to_owned(), destination_folder.to_owned());
    fsx::blocking(move || StreamZip::open(&asset)?.extract_all(&destination).map(|_| ())).await
}
