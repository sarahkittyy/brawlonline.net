//! download.ts: a Dolphin build downloaded into a folder.

use crate::error::{ErrorKind, InstallError, InstallResult};
use ppo_common::download::{download_with, DownloadOptions, DownloadProgress, Transport};
use ppo_core::log::Scope;
use ppo_dolphin_base::node_path;

const LOG: Scope = Scope::new("");

/// Downloads `download_url` into `destination_folder` under the last name of the URL's path (as
/// the URL writes it, escapes included) and returns the file's path. A file already there is
/// written over. `on_progress(current, total)`: bytes received and the size the server gave, as
/// JavaScript's `totalBytes` (0 when it gave none, NaN for a header that is no number).
pub async fn download_latest_dolphin(
    download_url: &str,
    destination_folder: &str,
    on_progress: Option<&mut (dyn FnMut(u64, f64) + Send)>,
) -> InstallResult<String> {
    download_latest_dolphin_with(&ppo_common::node_fetch::NodeFetch, download_url, destination_folder, on_progress).await
}

/// [`download_latest_dolphin`] through `transport` (the original's tests swap the global `fetch`).
pub async fn download_latest_dolphin_with(
    transport: &dyn Transport,
    download_url: &str,
    destination_folder: &str,
    on_progress: Option<&mut (dyn FnMut(u64, f64) + Send)>,
) -> InstallResult<String> {
    // new URL(downloadUrl)
    let parsed_url = url::Url::parse(download_url)
        .map_err(|_| InstallError::of(ErrorKind::Type, "Invalid URL").with_code("ERR_INVALID_URL"))?;
    let filename = node_path::basename(parsed_url.path());
    let download_location = node_path::join(&[destination_folder, &filename]);
    LOG.info(format!("Downloading {download_url} to {download_location}"));
    let mut on_progress = on_progress;
    let mut report = |progress: DownloadProgress| {
        if let Some(on_progress) = on_progress.as_mut() {
            on_progress(progress.transferred_bytes, progress.total.0);
        }
    };
    download_with(
        transport,
        DownloadOptions {
            on_progress: Some(&mut report),
            overwrite: true,
            ..DownloadOptions::new(download_url, std::path::Path::new(&download_location))
        },
    )
    .await?;
    LOG.info(format!("Successfully downloaded {download_url} to {download_location}"));
    Ok(download_location)
}
