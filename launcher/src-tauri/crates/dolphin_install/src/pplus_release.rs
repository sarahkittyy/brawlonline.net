//! pplus_release.ts: gets Project+'s files from P+'s own official release at setup, instead of
//! shipping them or copying a local P+ install: the launcher never distributes Brawl or P+ data.
//!
//! What we take from the pinned release zip (nothing else is extracted):
//!   user/Wii/sd.raw                             -> <User>/Wii/sd.raw (P+'s virtual SD card)
//!   user/Launcher/Project+ Netplay Launcher.dol -> <User>/Launcher/
//!   user/Launcher/Project+ Offline Launcher.dol -> <User>/Launcher/
//!   Sys/NetplaySave/**                          -> <store>/NetplaySave/ (the Brawl save template that
//!                                                  Dolphin's WiiRoot.cpp copies into the netplay NAND;
//!                                                  copied into <User>/NetplaySave by ensure_netplay_save)
//!
//! The zip is checked against the pinned size and sha256 before anything is extracted, and every
//! entry's CRC is checked while it is extracted. Files already in the User folder are never
//! overwritten: the SD card holds what the game wrote to it. A card that is not Project+'s (no
//! /Project+ folder, see `not_project_plus_card`) is replaced by the release's: deleted when blank,
//! else kept next to it. A card on the previous P+ release is updated instead (pplus_card_update:
//! only the files P+ changed), from the new release's card, which is extracted to the download
//! folder for that and deleted afterwards.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::disk_space::{ensure_free_space, FreeBytes};
use crate::error::{InstallError, InstallResult};
use crate::fsx::{self, blocking};
use crate::pplus_card_update::{card_release, card_update_to, update_project_plus_card, BeforeCardWrite, CardRelease, UpdateProjectPlusCard};
use crate::stream_zip::StreamZip;
use crate::{clock, BoxFuture, ByteProgress};
use ppo_brawl_assets::fat32::FatImage;
use ppo_common::copy_file::{hash_file_with_progress, HASH_CHUNK_SIZE};
use ppo_dolphin_base::node_path;
use serde_json::{json, Value};
use std::io::Write;
use std::sync::{Arc, OnceLock};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PPlusRelease {
    /// P+'s release tag.
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// Bytes of what we extract (sd.raw, the launcher DOLs, the save template): with the download,
    /// what the first install needs free before it starts (disk_space). Unset (a test's release):
    /// only the download is checked before it.
    pub unpacked_size: Option<u64>,
}

/// `PPLUS_RELEASE`: the P+ release we take the files from. P+'s own updater reads
/// https://api.github.com/repos/Project-Plus-Development-Team/Project-Plus-Dolphin/releases/latest;
/// we pin one release instead, so every launcher gets the same verified files. The Windows zip is
/// used on every OS: it is a plain zip, and the files we take from it are not OS specific (the
/// Linux and macOS assets wrap the same files in an AppImage/Flatpak/app bundle).
///
/// To move to a newer P+ release: take the asset's URL, size and sha256 ("digest") from that API,
/// check that the entries below still exist, set `unpacked_size`, and bump `version` (installed
/// users then download the new DOLs and save template; their SD card is kept). When the release's
/// user/Wii/sd.raw changed, add a card update for it (pplus_card_update), or installed users
/// keep the old game files.
/// Make pplus_build_fingerprints.json again too (pplus_builds_cli.ts): Play refuses a card whose
/// release it does not know as this one.
pub fn pplus_release() -> &'static PPlusRelease {
    static RELEASE: OnceLock<PPlusRelease> = OnceLock::new();
    RELEASE.get_or_init(|| PPlusRelease {
        version: "v3.2.1".to_owned(),
        url: "https://github.com/Project-Plus-Development-Team/Project-Plus-Dolphin/releases/download/v3.2.1/Project%2B.v3.2.1.Netplay.Windows.zip".to_owned(),
        size: 1_854_400_373,
        sha256: "f55fb3307c6dfdbc62a85e76df846093d1a9ca1c5b1c8712a677e8675a0520ec".to_owned(),
        // sd.raw 2,097,152,000 + 2 DOLs of 354,624 + Sys/NetplaySave 16,694,812.
        unpacked_size: Some(2_114_556_060),
    })
}

pub const PPLUS_SD_CARD_ENTRY: &str = "user/Wii/sd.raw";
pub const PPLUS_LAUNCHER_DOL_ENTRIES: [&str; 2] = ["user/Launcher/Project+ Netplay Launcher.dol", "user/Launcher/Project+ Offline Launcher.dol"];
pub const PPLUS_NETPLAY_SAVE_PREFIX: &str = "Sys/NetplaySave/";

/// Name of the save template folder in Dolphin's User (or, older builds, Sys) folder: Dolphin's NETPLAY_SAVE_DIR.
pub const NETPLAY_SAVE_DIR: &str = "NetplaySave";
const MARKER_NAME: &str = "pplus.json";

#[derive(Clone)]
pub struct PPlusTarget {
    /// The netplay Dolphin's User folder.
    pub user_folder: String,
    /// Launcher-owned folder for what does not belong in the User folder: `NetplaySave/` and the
    /// `pplus.json` marker (`<userData>/netplay/pplus`).
    pub store_dir: String,
    /// Where the release zip is downloaded to (deleted after extraction).
    pub download_dir: String,
    /// Before a card update writes: the old release's files are kept for its replays (pplus_versions).
    pub before_card_update: Option<Arc<BeforeCardWrite<'static>>>,
}

impl PPlusTarget {
    pub fn new(user_folder: impl Into<String>, store_dir: impl Into<String>, download_dir: impl Into<String>) -> Self {
        Self { user_folder: user_folder.into(), store_dir: store_dir.into(), download_dir: download_dir.into(), before_card_update: None }
    }
}

/// `pplus.json`: `{ version, sha256, installedAt }`. A value the file lacks is "".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PPlusMarker {
    pub version: String,
    pub sha256: String,
    pub installed_at: String,
    /// The file's whole value, as `JSON.parse` gives it to the original's callers (other keys
    /// included, a missing one absent).
    pub value: Value,
}

/// `download`: bytes received; `verify`: bytes of the zip hashed; `extract`: bytes written;
/// `update`: an existing SD card brought to the release (bytes copied and written).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PPlusPhase {
    Download,
    Verify,
    Extract,
    Update,
}

impl PPlusPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            PPlusPhase::Download => "download",
            PPlusPhase::Verify => "verify",
            PPlusPhase::Extract => "extract",
            PPlusPhase::Update => "update",
        }
    }
}

/// `{ phase, current, total }`. `total` is a JavaScript number: the download's is the server's `totalBytes`
/// (or the release's size where that is 0 or NaN), the other phases' a count of bytes.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct PPlusProgress {
    pub phase: PPlusPhase,
    pub current: u64,
    pub total: f64,
}

/// What a `Downloader` is asked: `{ url, destinationFile, resume: true, onProgress }`.
pub struct DownloadRequest<'a> {
    pub url: &'a str,
    pub destination_file: &'a str,
    pub resume: bool,
    /// `({ transferredBytes, totalBytes })`: `totalBytes` as JavaScript has it (`Number()` of the header).
    pub on_progress: &'a mut (dyn FnMut(u64, f64) + Send),
}

/// `utils/download`'s `download`, or a test's.
pub type Downloader<'a> = dyn for<'b> Fn(DownloadRequest<'b>) -> BoxFuture<'b, InstallResult<()>> + Send + Sync + 'a;

/// `download as httpDownload` (utils/download).
pub fn http_download(request: DownloadRequest<'_>) -> BoxFuture<'_, InstallResult<()>> {
    http_download_with(&ppo_common::node_fetch::NodeFetch, request)
}

/// [`http_download`] with its requests made by `transport` (a test's: Node's fetch to a stand-in
/// server behind a named pipe).
pub fn http_download_with<'a>(transport: &'a (dyn ppo_common::download::Transport + Sync), request: DownloadRequest<'a>) -> BoxFuture<'a, InstallResult<()>> {
    Box::pin(async move {
        let DownloadRequest { url, destination_file, resume, on_progress } = request;
        let mut report = |progress: ppo_common::download::DownloadProgress| on_progress(progress.transferred_bytes, progress.total.0);
        let mut options = ppo_common::download::DownloadOptions::new(url, std::path::Path::new(destination_file));
        options.resume = resume;
        options.on_progress = Some(&mut report);
        Ok(ppo_common::download::download_with(transport, options).await?)
    })
}

pub fn launcher_dol_path(user_folder: &str, entry: &str) -> String {
    node_path::join(&[user_folder, "Launcher", entry.rsplit('/').next().unwrap_or(entry)])
}

pub fn sd_card_path(user_folder: &str) -> String {
    node_path::join(&[user_folder, "Wii", "sd.raw"])
}

pub fn netplay_save_store(store_dir: &str) -> String {
    node_path::join(&[store_dir, NETPLAY_SAVE_DIR])
}

/// Written when the player removes Project+ (Settings > Mod Versions): start-up then gets only what
/// the other games need of its release (pplus_boot_files), not its card again. Anything that plays
/// Project+ gets it again, which deletes this file.
const REMOVED_NAME: &str = "removed.json";

pub async fn project_plus_removed(store_dir: &str) -> bool {
    fsx::exists(&node_path::join(&[store_dir, REMOVED_NAME])).await
}

pub async fn mark_project_plus_removed(store_dir: &str, release: &str) -> InstallResult<()> {
    fsx::mkdir_p(store_dir).await?;
    let note = json!({ "release": release, "removedAt": clock::iso_now() });
    fsx::write_file(&node_path::join(&[store_dir, REMOVED_NAME]), format!("{}\n", fsx::json_pretty(&note)).as_bytes()).await
}

pub async fn clear_project_plus_removed(store_dir: &str) -> InstallResult<()> {
    fsx::rm_force(&node_path::join(&[store_dir, REMOVED_NAME])).await
}

/// `pplus.json`, when it is there and holds a value (`null` in it is no marker).
pub async fn read_marker(store_dir: &str) -> Option<PPlusMarker> {
    let value = fsx::read_json(&node_path::join(&[store_dir, MARKER_NAME])).await?;
    if value.is_null() {
        return None;
    }
    let text = |name: &str| value.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    Some(PPlusMarker { version: text("version"), sha256: text("sha256"), installed_at: text("installedAt"), value })
}

/// The P+ files that are missing for `release` (empty when nothing has to be downloaded).
pub async fn missing_project_plus_files(target: &PPlusTarget, release: Option<&PPlusRelease>) -> Vec<String> {
    let release = release.unwrap_or_else(|| pplus_release());
    let mut missing = Vec::new();
    let sd = sd_card_path(&target.user_folder);
    if !fsx::exists(&sd).await {
        missing.push("Wii/sd.raw".to_owned());
    } else if not_project_plus_card(&sd).await.is_some() {
        missing.push("Wii/sd.raw (not a Project+ card)".to_owned());
    } else if card_needs_update(target, release).await {
        missing.push(format!("Wii/sd.raw (update to Project+ {})", release.version));
    }
    for entry in PPLUS_LAUNCHER_DOL_ENTRIES {
        if !fsx::exists(&launcher_dol_path(&target.user_folder, entry)).await {
            missing.push(format!("Launcher/{}", entry.rsplit('/').next().unwrap_or(entry)));
        }
    }
    let marker = read_marker(&target.store_dir).await;
    if marker.is_none_or(|marker| marker.version != release.version) || !fsx::exists(&netplay_save_store(&target.store_dir)).await {
        missing.push(NETPLAY_SAVE_DIR.to_owned());
    }
    missing
}

/// Puts a card of another P+ release (`card_release`, pplus_builds) out of the way, so that
/// `install_project_plus_files` gets the pinned release's own card and launcher DOLs: the card is
/// kept next to it as `sd (Project+ <card_release>).raw` (what the game wrote to it, P+'s replays),
/// the DOLs, which are the release's own files, are deleted. Returns the kept card's path.
pub async fn set_aside_project_plus_card(user_folder: &str, card_release: &str) -> InstallResult<String> {
    // cardRelease.replace(/[^\w.+-]/g, "_")
    let mut name = String::new();
    for c in card_release.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '+' | '-') {
            name.push(c);
        } else {
            name.push_str(&"_".repeat(c.len_utf16()));
        }
    }
    let kept = keep_card_aside(&sd_card_path(user_folder), &format!("sd (Project+ {name})")).await?;
    for entry in PPLUS_LAUNCHER_DOL_ENTRIES {
        fsx::rm_force(&launcher_dol_path(user_folder, entry)).await?;
    }
    Ok(kept)
}

/// A card put aside by `set_aside_project_plus_card`: its release (as its name says), where it is, its size.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AsideProjectPlusCard {
    pub release: String,
    pub path: String,
    pub bytes: u64,
}

/// `/^sd \(Project\+ ([\w.+-]+)\)(?: \d+)?\.raw$/.exec(name)?.[1]`.
fn aside_card_release(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("sd (Project+ ")?.strip_suffix(".raw")?;
    let word = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-')).count();
    let (release, tail) = rest.split_at(word);
    let tail = tail.strip_prefix(')')?;
    let numbered = tail.strip_prefix(' ').is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()));
    (word > 0 && (tail.is_empty() || numbered)).then_some(release)
}

/// The cards `set_aside_project_plus_card` put next to the player's (`sd (Project+ v3.2.0).raw`, `... 2.raw`).
pub async fn aside_project_plus_cards(user_folder: &str) -> Vec<AsideProjectPlusCard> {
    let dir = node_path::dirname(&sd_card_path(user_folder));
    let mut names = fsx::readdir(&dir).await.unwrap_or_default();
    names.sort_by(|a, b| ppo_common::js::compare(a, b));
    let mut out = Vec::new();
    for name in names {
        let Some(release) = aside_card_release(&name) else { continue };
        let path = node_path::join(&[&dir, &name]);
        if let Ok(meta) = fsx::stat(&path).await {
            if meta.is_file() {
                out.push(AsideProjectPlusCard { release: release.to_owned(), path, bytes: meta.len() });
            }
        }
    }
    out
}

/// Renames `card` to `<name>.raw` next to it (`<name> 2.raw`, ... when taken); returns the new path.
async fn keep_card_aside(card: &str, name: &str) -> InstallResult<String> {
    let dir = node_path::dirname(card);
    let mut kept = node_path::join(&[&dir, &format!("{name}.raw")]);
    let mut n = 2;
    while fsx::exists(&kept).await {
        kept = node_path::join(&[&dir, &format!("{name} {n}.raw")]);
        n += 1;
    }
    fsx::rename(card, &kept).await?;
    Ok(kept)
}

/// What a card that is not Project+'s is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotProjectPlus {
    /// Nothing in its root (Dolphin's own).
    Blank,
    /// Files of its own.
    Other,
}

impl NotProjectPlus {
    pub fn as_str(self) -> &'static str {
        match self {
            NotProjectPlus::Blank => "blank",
            NotProjectPlus::Other => "other",
        }
    }
}

/// Whether the SD card at `card` is not Project+'s: a FAT volume with no /Project+ folder.
/// Dolphin makes a blank 128 MB card at its default path (`<User>/Wii/sd.raw`) whenever a game
/// opens the SD slot and there is no card, also with the card set to removed (SDIOSlot0.cpp): a
/// Dolphin opened from the launcher without P+'s SD path (controller set-up, Play without the
/// game) that booted a game before P+'s release was downloaded left one, which then counted as the
/// card, so the release's card was never extracted and Play booted Brawl without Project+ (bug
/// report #157). `Blank`: nothing in its root (Dolphin's own); `Other`: files of its own; `None`: a
/// Project+ card, or one that cannot be read as FAT (left to the other checks).
pub async fn not_project_plus_card(card: &str) -> Option<NotProjectPlus> {
    let card = card.to_owned();
    blocking(move || {
        let mut image = FatImage::open(&card)?;
        if image.exists("/Project+")? {
            return Ok(None);
        }
        Ok(Some(if image.readdir("/")?.is_empty() { NotProjectPlus::Blank } else { NotProjectPlus::Other }))
    })
    .await
    .ok()
    .flatten()
}

/// The User folder's card is on the release before `release`, which changed the card's files.
async fn card_needs_update(target: &PPlusTarget, release: &PPlusRelease) -> bool {
    let Some(update) = card_update_to(&release.version) else {
        return false;
    };
    if read_marker(&target.store_dir).await.is_some_and(|marker| marker.version == release.version) {
        return false; // updated (or left alone as another release's card) when the marker was written
    }
    card_release(&sd_card_path(&target.user_folder), update).await == CardRelease::From
}

pub async fn sha256_file(file: &str, on_progress: Option<Box<ByteProgress<'_>>>) -> InstallResult<String> {
    hash_file_with_progress(file, "sha256", on_progress, HASH_CHUNK_SIZE).await
}

/// Checks a downloaded release zip against the pinned size and sha256; fails if it differs.
/// Hashing the 1.9 GB zip takes several seconds, so it reports progress.
pub async fn verify_release_zip(file: &str, release: &PPlusRelease, on_progress: Option<Box<ByteProgress<'_>>>) -> InstallResult<()> {
    let size = fsx::stat(file).await?.len();
    if size != release.size {
        return Err(InstallError::new(format!("The Project+ {} download has {size} bytes, expected {}.", release.version, release.size)));
    }
    let sha = sha256_file(file, on_progress).await?;
    if sha != release.sha256 {
        return Err(InstallError::new(format!(
            "The Project+ {} download is corrupt (sha256 {sha}, expected {}).",
            release.version, release.sha256
        )));
    }
    Ok(())
}

/// How the release download recovers: see `download_release`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PPlusDownloadOptions {
    /// Attempts in one install while each one receives something (default 3).
    pub attempts: Option<u32>,
    /// Wait before the next attempt (default 2 s).
    pub retry_delay_ms: Option<f64>,
    /// Bytes at the end of a kept part fetched again, in case the PC crashed while writing them (default 1 MiB).
    pub overlap_bytes: Option<u64>,
}

type Progress<'a> = Option<&'a mut (dyn FnMut(PPlusProgress) + Send)>;
type Log<'a> = Option<&'a (dyn Fn(String) + Send + Sync)>;

fn say(log: Log<'_>, message: String) {
    if let Some(log) = log {
        log(message);
    }
}

async fn file_size(file: &str) -> u64 {
    fsx::stat(file).await.map_or(0, |meta| meta.len())
}

/// Downloads the release zip to `part_path`. The part is kept when the download fails or the
/// launcher (or the PC) dies: the next attempt continues it, so 1.9 GB never start over. An attempt
/// that broke off after receiving something is tried again at once (a dropped connection); one that
/// received nothing fails (HTTP errors, no network). The sha256 check after it catches a bad part,
/// which is then deleted.
async fn download_release(
    release: &PPlusRelease,
    part_path: &str,
    download_file: &Downloader<'_>,
    on_progress: &mut Progress<'_>,
    log: Log<'_>,
    options: PPlusDownloadOptions,
) -> InstallResult<()> {
    let attempts = options.attempts.unwrap_or(3);
    let retry_delay_ms = options.retry_delay_ms.unwrap_or(2000.0);
    let overlap_bytes = options.overlap_bytes.unwrap_or(1024 * 1024);
    let mut attempt = 1;
    loop {
        let have = file_size(part_path).await;
        if have >= release.size {
            if have > release.size {
                fsx::rm_force(part_path).await?;
            } else {
                return Ok(());
            }
        } else if have > 0 {
            let from = have.saturating_sub(overlap_bytes);
            let handle = std::fs::OpenOptions::new().write(true).open(part_path).map_err(|err| InstallError::io(&err, "open", part_path))?;
            handle.set_len(from).map_err(|err| InstallError::io_call(&err, "ftruncate"))?;
            say(log, format!("Resuming the download of {} at {from} of {} bytes", release.url, release.size));
        } else {
            say(log, format!("Downloading {}", release.url));
        }
        let before = file_size(part_path).await;
        let size = release.size;
        let mut report = |transferred: u64, total: f64| {
            if let Some(on_progress) = on_progress.as_mut() {
                // `totalBytes || release.size`: 0 and NaN are falsy.
                let total = if total == 0.0 || total.is_nan() { size as f64 } else { total };
                on_progress(PPlusProgress { phase: PPlusPhase::Download, current: transferred, total });
            }
        };
        let downloaded = download_file(DownloadRequest { url: &release.url, destination_file: part_path, resume: true, on_progress: &mut report }).await;
        let Err(err) = downloaded else {
            return Ok(());
        };
        let received = file_size(part_path).await as i128 - i128::from(before);
        if attempt >= attempts || received <= 0 {
            return Err(err);
        }
        say(log, format!("The download broke off after {received} bytes ({}); trying again", err.message));
        tokio::time::sleep(ppo_common::js::timeout_duration(retry_delay_ms)).await;
        attempt += 1;
    }
}

/// `"present" | "installed"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PPlusInstallResult {
    Present,
    Installed,
}

impl PPlusInstallResult {
    pub fn as_str(self) -> &'static str {
        match self {
            PPlusInstallResult::Present => "present",
            PPlusInstallResult::Installed => "installed",
        }
    }
}

/// What `install_project_plus_files` is told.
pub struct InstallProjectPlusFiles<'a> {
    pub target: &'a PPlusTarget,
    /// `None`: the pinned release.
    pub release: Option<&'a PPlusRelease>,
    pub on_progress: Option<&'a mut (dyn FnMut(PPlusProgress) + Send)>,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
    /// `None`: `http_download`.
    pub download_file: Option<&'a Downloader<'a>>,
    pub download_options: PPlusDownloadOptions,
    /// Test hook: the free space on the disk of the User folder.
    pub free_bytes: Option<&'a FreeBytes<'a>>,
}

impl<'a> InstallProjectPlusFiles<'a> {
    pub fn new(target: &'a PPlusTarget) -> Self {
        Self { target, release: None, on_progress: None, log: None, download_file: None, download_options: PPlusDownloadOptions::default(), free_bytes: None }
    }
}

/// The verify phase's progress, as a `ByteProgress`.
fn verify_progress<'p, 'a: 'p>(on_progress: &'p mut Progress<'a>) -> Option<Box<ByteProgress<'p>>> {
    let on_progress = on_progress.as_mut()?;
    Some(Box::new(move |current, total| {
        on_progress(PPlusProgress { phase: PPlusPhase::Verify, current, total: total as f64 });
        Ok(())
    }))
}

/// Downloads the pinned P+ release (unless everything is in place already), verifies it and
/// extracts the files we use. Returns `Present` when nothing had to be done.
pub async fn install_project_plus_files(opts: InstallProjectPlusFiles<'_>) -> InstallResult<PPlusInstallResult> {
    let InstallProjectPlusFiles { target, release, mut on_progress, log, download_file, download_options, free_bytes } = opts;
    let release = release.unwrap_or_else(|| pplus_release());
    let missing = missing_project_plus_files(target, Some(release)).await;
    if missing.is_empty() {
        return Ok(PPlusInstallResult::Present);
    }
    say(log, format!("Project+ files missing ({}); getting them from Project+ {}", missing.join(", "), release.version));

    fsx::mkdir_p(&target.download_dir).await?;
    let zip_path = node_path::join(&[&target.download_dir, &format!("pplus-{}.zip", release.version)]);
    let part_path = format!("{zip_path}.part");

    // A zip left by an interrupted extraction is reused if it still verifies.
    let mut have_zip = false;
    if fsx::exists(&zip_path).await {
        match verify_release_zip(&zip_path, release, verify_progress(&mut on_progress)).await {
            Ok(()) => {
                have_zip = true;
                say(log, format!("Reusing the verified download {zip_path}"));
            }
            Err(err) => {
                say(log, format!("Discarding {zip_path}: {}", err.message));
                fsx::rm_force(&zip_path).await?;
            }
        }
    }
    if !have_zip {
        // Before 1.9 GB come down: room for the rest of the download and, on a first install, the
        // files it unpacks (the zip stays until they are out). The extraction checks again exactly.
        let have = file_size(&part_path).await;
        let card = sd_card_path(&target.user_folder);
        let unpacking = if fsx::exists(&card).await && not_project_plus_card(&card).await.is_none() { 0 } else { release.unpacked_size.unwrap_or(0) };
        let need = release.size as f64 - have as f64 + unpacking as f64;
        ensure_free_space(&target.download_dir, need, "Project+'s game files", free_bytes).await?;
        let downloader: &Downloader<'_> = download_file.unwrap_or(&http_download);
        download_release(release, &part_path, downloader, &mut on_progress, log, download_options).await?;
        if let Err(err) = verify_release_zip(&part_path, release, verify_progress(&mut on_progress)).await {
            fsx::rm_force(&part_path).await?;
            return Err(err);
        }
        fsx::rename(&part_path, &zip_path).await?;
        say(log, format!("Verified {zip_path} (sha256 {})", release.sha256));
    }

    extract_project_plus_files(&zip_path, target, release, on_progress, log, free_bytes).await?;
    fsx::rm_force(&zip_path).await?;
    Ok(PPlusInstallResult::Installed)
}

/// Extracts the files we use from a verified release zip (see the top of this file).
pub async fn extract_project_plus_files(
    zip_path: &str,
    target: &PPlusTarget,
    release: &PPlusRelease,
    mut on_progress: Option<&mut (dyn FnMut(PPlusProgress) + Send)>,
    log: Option<&(dyn Fn(String) + Send + Sync)>,
    free_bytes: Option<&FreeBytes<'_>>,
) -> InstallResult<()> {
    let zip = StreamZip::open(zip_path)?;
    let size_of = |name: &str| zip.entry(name).map_or(0, |entry| entry.size);
    let mut need = vec![PPLUS_SD_CARD_ENTRY];
    need.extend(PPLUS_LAUNCHER_DOL_ENTRIES);
    for name in need {
        if zip.entry(name).is_none_or(|entry| entry.is_directory) {
            return Err(InstallError::new(format!("The Project+ {} release has no {name}.", release.version)));
        }
    }
    let save_entries: Vec<String> =
        zip.entries().iter().filter(|e| !e.is_directory && e.name.starts_with(PPLUS_NETPLAY_SAVE_PREFIX)).map(|e| e.name.clone()).collect();
    if save_entries.is_empty() {
        return Err(InstallError::new(format!("The Project+ {} release has no {PPLUS_NETPLAY_SAVE_PREFIX}.", release.version)));
    }

    // Plan: only what is missing in the User folder; the save template always (it is ours). A card
    // on the previous release gets the new release's card next to the zip, to update it from. A
    // card that is not Project+'s is replaced by the release's.
    let mut jobs: Vec<(String, String)> = Vec::new();
    let sd = sd_card_path(&target.user_folder);
    let card_update = card_update_to(&release.version);
    let new_card = node_path::join(&[&target.download_dir, &format!("sd-{}.raw", release.version)]);
    let mut update_card = false;
    let not_pplus = if fsx::exists(&sd).await { not_project_plus_card(&sd).await } else { None };
    if !fsx::exists(&sd).await || not_pplus.is_some() {
        jobs.push((PPLUS_SD_CARD_ENTRY.to_owned(), sd.clone()));
    } else if let Some(update) = card_update {
        if card_release(&sd, update).await == CardRelease::From {
            jobs.push((PPLUS_SD_CARD_ENTRY.to_owned(), new_card.clone()));
            update_card = true;
        }
    }
    for entry in PPLUS_LAUNCHER_DOL_ENTRIES {
        let dest = launcher_dol_path(&target.user_folder, entry);
        if !fsx::exists(&dest).await {
            jobs.push((entry.to_owned(), dest));
        }
    }
    let store_new = node_path::join(&[&target.store_dir, &format!("{NETPLAY_SAVE_DIR}.new")]);
    fsx::rm_rf(&store_new).await?;
    for name in &save_entries {
        let rel = &name[PPLUS_NETPLAY_SAVE_PREFIX.len()..];
        let parts: Vec<&str> = rel.split('/').collect();
        if rel.is_empty() || parts.iter().any(|p| matches!(*p, "" | "." | "..")) || node_path::is_absolute(rel) {
            return Err(InstallError::new(format!("Unexpected entry in the Project+ release: {name}")));
        }
        let mut dest = vec![store_new.as_str()];
        dest.extend(parts);
        jobs.push((name.clone(), node_path::join(&dest)));
    }

    let total: u64 = jobs.iter().map(|(entry, _)| size_of(entry)).sum();
    // The User folder and the store are both in the install folder: one disk.
    ensure_free_space(&target.user_folder, total as f64, "Project+'s game files", free_bytes).await?;
    match not_pplus {
        Some(NotProjectPlus::Blank) => {
            fsx::rm(&sd).await?;
            say(log, format!("Deleted {sd}: a blank SD card, not Project+'s"));
        }
        Some(NotProjectPlus::Other) => {
            let kept = keep_card_aside(&sd, "sd (not Project+)").await?;
            say(log, format!("{sd} is not a Project+ SD card: kept as {kept}"));
        }
        None => {}
    }
    let mut done = 0u64;
    let mut report = |phase: PPlusPhase, current: u64, total: u64| {
        if let Some(on_progress) = on_progress.as_mut() {
            on_progress(PPlusProgress { phase, current, total: total as f64 });
        }
    };
    report(PPlusPhase::Extract, 0, total);
    for (entry, dest) in &jobs {
        fsx::mkdir_p(&node_path::dirname(dest)).await?;
        let partial = format!("{dest}.partial");
        let extracted: InstallResult<()> = async {
            let mut input = zip.stream(entry)?;
            let mut out = std::fs::File::create(&partial).map_err(|err| InstallError::io(&err, "open", &partial))?;
            while let Some(chunk) = input.next()? {
                done += chunk.len() as u64;
                report(PPlusPhase::Extract, done, total);
                out.write_all(&chunk).map_err(|err| InstallError::io_call(&err, "write"))?;
                // (a 2 GB card: the other tasks of this thread get their turn)
                tokio::task::yield_now().await;
            }
            drop(out);
            let size = fsx::stat(&partial).await?.len();
            if size != size_of(entry) {
                return Err(InstallError::new(format!("{entry}: extracted {size} bytes, expected {}", size_of(entry))));
            }
            Ok(())
        }
        .await;
        if let Err(err) = extracted {
            fsx::rm_force(&partial).await?;
            return Err(err);
        }
        fsx::rename(&partial, dest).await?;
        if !entry.starts_with(PPLUS_NETPLAY_SAVE_PREFIX) {
            say(log, format!("Extracted {entry} -> {dest}"));
        }
    }

    if let (true, Some(update)) = (update_card, card_update) {
        let mut update_progress = |current: u64, total: u64| -> InstallResult<()> {
            report(PPlusPhase::Update, current, total);
            Ok(())
        };
        let updated = update_project_plus_card(UpdateProjectPlusCard {
            on_progress: Some(&mut update_progress),
            log,
            before_write: target.before_card_update.as_deref(),
            ..UpdateProjectPlusCard::new(&sd, &new_card, update)
        })
        .await;
        fsx::rm_force(&new_card).await?;
        updated?;
    }

    let store = netplay_save_store(&target.store_dir);
    fsx::rm_rf(&store).await?;
    fsx::rename(&store_new, &store).await?;
    say(log, format!("Extracted {} files of {PPLUS_NETPLAY_SAVE_PREFIX} -> {store}", save_entries.len()));

    let marker = json!({ "version": release.version, "sha256": release.sha256, "installedAt": clock::iso_now() });
    fsx::write_file(&node_path::join(&[&target.store_dir, MARKER_NAME]), format!("{}\n", fsx::json_pretty(&marker)).as_bytes()).await
}

/// Puts the Brawl save template into Dolphin's User folder (`<User>/NetplaySave`), where WiiRoot.cpp
/// looks for it first, if it is not there. Never into Dolphin's Sys folder: on macOS that is inside
/// the signed app bundle, and an added file breaks its signature ("Dolphin is damaged").
/// Returns false when we have no template to copy yet.
pub async fn ensure_netplay_save(store_dir: &str, user_folder: &str) -> InstallResult<bool> {
    let dest = node_path::join(&[user_folder, NETPLAY_SAVE_DIR]);
    if fsx::exists(&dest).await {
        return Ok(true);
    }
    let store = netplay_save_store(store_dir);
    if !fsx::exists(&store).await {
        return Ok(false);
    }
    ppo_common::node_fs::cp_recursive(&store, &dest).await?;
    Ok(true)
}
