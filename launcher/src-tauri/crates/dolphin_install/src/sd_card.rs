//! Installs our game plugin (PPOnline.rel) into a launcher-managed copy of the user's
//! P+ SD card, the way `tools/sdcard/patch_sd.py SRC DST --plugin PPOnline.rel` does. The user's
//! own card and the template it was seeded from are only ever read.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::disk_space::{as_disk_space_error, ensure_free_space, FreeBytes};
use crate::error::{ErrorKind, InstallError, InstallResult};
use crate::fsx::{self, blocking, js_number, sha256_hex};
use crate::paths::{PluginLocation, PLUGIN_SD_PATH};
use crate::{clock, BoxFuture, ByteProgress};
use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_common::copy_file::{copy_file_with_progress, CopyOptions, CopyResult};
use ppo_common::node_error::NodeError;
use ppo_dolphin_base::node_path;
use serde_json::{json, Value};
use std::path::Path;

pub const PATCHED_SD_IMAGE_NAME: &str = "sd.raw";
pub const PATCHED_SD_MANIFEST_NAME: &str = "manifest.json";
const SD_COPY_SYNC_BYTES: u64 = 64 * 1024 * 1024;

/// P+'s own replays: with its Code Menu's "Autosave Replays" ON (the netplay menu's default) the
/// game writes every match to `/Project+/rp/rp_YYMMDD_HHMM_SS.bin` (2-110 KB). P+'s card has
/// about 40 MB free, and the copy keeps what the game writes, so they filled it: on a full card
/// the write fails and P+ tries again for good, and the game never leaves the results screen (bug
/// report #48). The plugin turns autosave off online; offline games still write them.
/// (Today's P+ writes them to the Brawl save's collect.vff instead, which [`crate::game_replays`] looks after: bug report #1216.)
pub const PPLUS_REPLAY_DIR: &str = "/Project+/rp";
/// Below this much free space on the copy, P+'s oldest replays are deleted...
pub const SD_LOW_FREE_BYTES: f64 = 16.0 * 1024.0 * 1024.0;
/// ...until this much is free (or none is left).
pub const SD_PRUNED_FREE_BYTES: f64 = 32.0 * 1024.0 * 1024.0;

/// `/^rp_\d{6}_\d{4}_\d{2}\.bin$/i`.
pub(crate) fn is_pplus_replay_name(name: &str) -> bool {
    let b = name.as_bytes();
    let digits = |range: std::ops::Range<usize>| b[range].iter().all(u8::is_ascii_digit);
    b.len() == 21
        && b[..3].eq_ignore_ascii_case(b"rp_")
        && digits(3..9)
        && b[9] == b'_'
        && digits(10..14)
        && b[14] == b'_'
        && digits(15..17)
        && b[17..].eq_ignore_ascii_case(b".bin")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginBinary {
    pub data: Vec<u8>,
    pub sha256: String,
    /// Where it was read from.
    pub source: String,
}

/// - `Copied`: the image was (re)created from the source card and patched.
/// - `Replaced`: the plugin changed and was replaced inside the existing copy.
/// - `Repaired`: the plugin in the copy did not match the manifest and was rewritten.
/// - `Unchanged`: nothing was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdInstallAction {
    Copied,
    Replaced,
    Repaired,
    Unchanged,
}

impl SdInstallAction {
    /// The text, as the page and the log get it.
    pub fn as_str(self) -> &'static str {
        match self {
            SdInstallAction::Copied => "copied",
            SdInstallAction::Replaced => "replaced",
            SdInstallAction::Repaired => "repaired",
            SdInstallAction::Unchanged => "unchanged",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdInstallResult {
    pub image: String,
    pub manifest: String,
    pub action: SdInstallAction,
}

/// A file written on a card: `{ sdPath, data }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdFile {
    pub sd_path: String,
    pub data: Vec<u8>,
}

/// `{ sdPath, sha256 }`: a file of ours on a card, by its hash.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SdFileHash {
    pub sd_path: String,
    pub sha256: String,
}

/// The free space below which P+'s replays are pruned, and the space to prune to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PruneSizes {
    pub low_free_bytes: f64,
    pub target_free_bytes: f64,
}

/// Changes made to a fresh copy before the plugin is patched on (another Project+ release's files
/// for replays, pplus_versions). `id` names them: a copy made with another id is made again.
pub struct SdVariant<'a> {
    pub id: String,
    pub apply: Box<dyn FnOnce(String) -> BoxFuture<'a, InstallResult<()>> + Send + 'a>,
}

/// The copy-on-write clone tried before the chunked copy (`CopyOptions["clone"]`).
pub type CloneFn<'a> = Box<dyn FnOnce(&Path, &Path) -> BoxFuture<'a, Result<(), NodeError>> + Send + 'a>;

pub struct SdInstallOptions<'a> {
    /// The user's P+ card (`<netplay User>/Wii/sd.raw`). Read only.
    pub source_image: &'a str,
    /// Folder of the managed copy (`patchedSdCardFolder(userData)`).
    pub output_dir: &'a str,
    pub plugin: &'a PluginBinary,
    /// Path of the plugin on the card (`None`: [`PLUGIN_SD_PATH`]).
    pub sd_path: Option<&'a str>,
    /// Files or folders that must never be written (the source card, the User template).
    pub protected_paths: &'a [String],
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
    /// Bytes of the card copied so far, while a fresh copy is made (the first Play: 2 GB). Not
    /// called when the existing copy is only checked or patched (milliseconds).
    pub on_progress: Option<Box<ByteProgress<'a>>>,
    /// Test hook: the copy-on-write clone tried before the chunked copy.
    pub clone: Option<CloneFn<'a>>,
    /// Test hook: the free bytes on the copy's disk, checked before a copy that is not a clone.
    pub free_bytes: Option<&'a FreeBytes<'a>>,
    /// Test hook: the free space below which P+'s replays are pruned, and the space to prune to.
    pub prune: Option<PruneSizes>,
    /// Another of our Dolphins has the copy open (spectating while a game or a queue runs, or Play
    /// while a replay plays). The copy is then never written, removed or read back: one the manifest
    /// says is up to date is used as it is, and one that would need any change is refused
    /// (`SdCardInUseError`).
    pub in_use: bool,
    pub variant: Option<SdVariant<'a>>,
    /// Files the copy has in place of the card's own (a mod's netplay Code Menu, ppo-dolphin-mods), written after the
    /// plugin and read back like it. One the last install wrote and this one does not list gets the card's own back.
    pub files: &'a [SdFile],
}

impl<'a> SdInstallOptions<'a> {
    pub fn new(source_image: &'a str, output_dir: &'a str, plugin: &'a PluginBinary) -> Self {
        Self {
            source_image,
            output_dir,
            plugin,
            sd_path: None,
            protected_paths: &[],
            log: None,
            on_progress: None,
            clone: None,
            free_bytes: None,
            prune: None,
            in_use: false,
            variant: None,
            files: &[],
        }
    }
}

/// `new SdCardError(message)`.
pub fn sd_card_error(message: impl Into<String>) -> InstallError {
    InstallError::of(ErrorKind::SdCard, message)
}

/// `new SdCardInUseError(message)`: the copy needs a change, but another of our Dolphins has it open.
pub fn sd_card_in_use_error(message: impl Into<String>) -> InstallError {
    InstallError::of(ErrorKind::SdCardInUse, message)
}

/// Windows: another process has the file open without sharing it.
fn is_busy(err: &InstallError) -> bool {
    matches!(err.code(), "EBUSY" | "EPERM")
}

pub fn sha256(data: &[u8]) -> String {
    sha256_hex(data)
}

/// Reads the plugin binary. When the location has a manifest (packaged builds), the binary must
/// match its sha256 (and size, if given).
pub async fn load_plugin(location: &PluginLocation) -> InstallResult<PluginBinary> {
    let Ok(data) = fsx::read_file(&location.binary).await else {
        return Err(sd_card_error(format!(
            "The online game plugin was not found at {}{}",
            location.binary,
            if location.manifest.is_some() { ". Reinstall the launcher." } else { ". Build game-code/PPOnline or set PPO_PLUGIN_PATH." }
        )));
    };
    let digest = sha256(&data);
    if let Some(manifest_file) = &location.manifest {
        let Some(manifest) = fsx::read_json(manifest_file).await else {
            return Err(sd_card_error(format!("The online game plugin's manifest ({manifest_file}) is missing or unreadable. Reinstall the launcher.")));
        };
        if manifest.is_null() {
            return Err(InstallError::of(ErrorKind::Type, "Cannot read properties of null (reading 'sha256')"));
        }
        let sha_matches = manifest.get("sha256").and_then(Value::as_str).is_some_and(|sha| sha.to_lowercase() == digest);
        let size_differs = match manifest.get("size") {
            None => false,
            Some(size) => size.as_f64() != Some(data.len() as f64) || !size.is_number(),
        };
        if !sha_matches || size_differs {
            return Err(sd_card_error(format!(
                "The online game plugin ({}) does not match its manifest. Reinstall the launcher.",
                location.binary
            )));
        }
    }
    Ok(PluginBinary { data, sha256: digest, source: location.binary.clone() })
}

fn same_path_or_inside(target: &str, protected_path: &str) -> bool {
    let norm = |p: &str| {
        let r = node_path::resolve(&[p]);
        if cfg!(any(windows, target_os = "macos")) {
            r.to_lowercase()
        } else {
            r
        }
    };
    let t = norm(target);
    let p = norm(protected_path);
    let sep = node_path::sep();
    t == p || t.starts_with(&if p.ends_with(sep) { p.clone() } else { format!("{p}{sep}") })
}

/// Whether the two paths are one file: `stat`'s `ino` not 0 and the same `ino` and `dev`.
async fn same_file(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_owned(), b.to_owned());
    tokio::task::spawn_blocking(move || match (fsx::file_identity(&a, true), fsx::file_identity(&b, true)) {
        (Some(a), Some(b)) => a.1 != 0 && a == b,
        _ => false,
    })
    .await
    .unwrap_or(false)
}

/// Fails if `target` is (or is inside) a protected path, or is the same file as one.
pub async fn assert_not_protected(target: &str, protected_paths: &[String]) -> InstallResult<()> {
    for p in protected_paths {
        if same_path_or_inside(target, p) || same_file(target, p).await {
            return Err(sd_card_error(format!("Refusing to modify {target}: it is the user's original SD card or template ({p}).")));
        }
    }
    Ok(())
}

/// sha256 of a file on the card, or `None` if it is missing or the card cannot be read.
pub async fn read_file_hash_from_image(image: &str, sd_path: &str) -> Option<String> {
    let (image, sd_path) = (image.to_owned(), sd_path.to_owned());
    blocking(move || {
        let mut fat = FatImage::open(&image)?;
        match fat.stat(&sd_path)? {
            Some(entry) if !entry.is_directory => Ok(Some(sha256(&fat.read_file(&sd_path)?))),
            _ => Ok(None),
        }
    })
    .await
    .ok()
    .flatten()
}

/// `{ protectedPaths, removePaths, log }` of [`patch_image`].
#[derive(Default, Clone, Copy)]
pub struct PatchImageOptions<'a> {
    pub protected_paths: &'a [String],
    pub remove_paths: &'a [String],
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
}

/// `problems.slice(0, 5).join("; ")`.
fn first_five(problems: &[String]) -> String {
    problems.iter().take(5).map(String::as_str).collect::<Vec<_>>().join("; ")
}

/// Writes `data` to `sd_path` inside `image`, then verifies: the file reads back identical through
/// the independent reader (`FatImage`), and the FAT check finds no new problem.
pub async fn patch_image(image: &str, data: &[u8], sd_path: &str, opts: PatchImageOptions<'_>) -> InstallResult<()> {
    patch_files(image, vec![SdFile { sd_path: sd_path.to_owned(), data: data.to_vec() }], opts).await
}

/// [`patch_image`] for several files, in one go: the FAT check reads the whole FAT, seconds on an 8 GB card, so it
/// runs once before and once after them all.
async fn patch_files(image: &str, files: Vec<SdFile>, opts: PatchImageOptions<'_>) -> InstallResult<()> {
    assert_not_protected(image, opts.protected_paths).await?;
    let written_paths = match files.as_slice() {
        [one] => one.sd_path.clone(),
        many => format!("{} files", many.len()),
    };
    let (image_path, remove) = (image.to_owned(), opts.remove_paths.to_vec());
    // The writer is synchronous. What it found before writing is handed back with the outcome, so
    // the log line about it comes also when the write fails.
    let (before, written) = blocking(move || {
        let mut vol = crate::clock::open_writable(&image_path)?;
        let before = vol.check();
        let work = (|| -> InstallResult<Vec<String>> {
            for p in &remove {
                vol.delete(p)?;
            }
            for f in &files {
                vol.write_file(&f.sd_path, &f.data)?;
            }
            vol.flush()?;
            Ok(vol.check())
        })();
        let closed = vol.close();
        Ok((before, work.and_then(|after| closed.map(|()| (after, files)).map_err(InstallError::from))))
    })
    .await?;
    if !before.is_empty() {
        if let Some(log) = opts.log {
            log(format!("SD card {image} already had FAT problems before patching: {}", first_five(&before)));
        }
    }
    let (after, files) = written?;
    let added: Vec<String> = after.into_iter().filter(|p| !before.contains(p)).collect();
    if !added.is_empty() {
        return Err(sd_card_error(format!("FAT check failed after writing {written_paths}: {}", first_five(&added))));
    }
    if let Some(wrong) = files_not_on_image(image, files).await?.first() {
        return Err(sd_card_error(format!("{} does not read back identical from {image}", wrong.sd_path)));
    }
    Ok(())
}

/// Those of `files` the card does not have as they are (all of them when it cannot be read).
async fn files_not_on_image(image: &str, files: Vec<SdFile>) -> InstallResult<Vec<SdFile>> {
    let image = image.to_owned();
    blocking(move || {
        let mut fat = FatImage::open(&image).ok();
        let mut has = |f: &SdFile| -> bool {
            let Some(fat) = fat.as_mut() else { return false };
            matches!(fat.stat(&f.sd_path), Ok(Some(e)) if !e.is_directory) && fat.read_file(&f.sd_path).is_ok_and(|data| data == f.data)
        };
        Ok(files.into_iter().filter(|f| !has(f)).collect())
    })
    .await
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PruneResult {
    pub deleted: u32,
    pub free_bytes: f64,
}

/// `{ lowFreeBytes, targetFreeBytes, protectedPaths, log }` of [`prune_game_replays`].
#[derive(Default, Clone, Copy)]
pub struct PruneOptions<'a> {
    pub low_free_bytes: Option<f64>,
    pub target_free_bytes: Option<f64>,
    pub protected_paths: &'a [String],
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
}

/// Deletes P+'s oldest replays (`PPLUS_REPLAY_DIR`, by the date and time in their names) from
/// `image` when it has less than `low_free_bytes` free, until `target_free_bytes` are free or none is
/// left. Nothing else on the card is touched, and with enough space the card is only read.
pub async fn prune_game_replays(image: &str, opts: PruneOptions<'_>) -> InstallResult<PruneResult> {
    let low = opts.low_free_bytes.unwrap_or(SD_LOW_FREE_BYTES);
    let target = opts.target_free_bytes.unwrap_or(SD_PRUNED_FREE_BYTES);
    let image_path = image.to_owned();
    let free_bytes = blocking(move || {
        let mut reader = Fat32Volume::open(&image_path)?;
        let free = f64::from(reader.free_clusters()) * reader.cluster_size() as f64;
        reader.close()?;
        Ok(free)
    })
    .await?;
    if free_bytes >= low {
        return Ok(PruneResult { deleted: 0, free_bytes });
    }
    assert_not_protected(image, opts.protected_paths).await?;
    let image_path = image.to_owned();
    let (deleted, free_bytes, before, after) = blocking(move || {
        let mut vol = crate::clock::open_writable(&image_path)?;
        let work = (|| -> InstallResult<(u32, f64, Vec<String>, Vec<String>)> {
            let mut free_bytes = free_bytes;
            let mut deleted = 0;
            let before = vol.check();
            let mut replays: Vec<String> = match vol.lookup(PPLUS_REPLAY_DIR)? {
                Some(dir) if dir.is_directory => vol
                    .list_dir(dir.first_cluster)?
                    .into_iter()
                    .filter(|e| !e.is_directory && is_pplus_replay_name(&e.name))
                    .map(|e| e.name)
                    .collect(),
                _ => Vec::new(),
            };
            replays.sort_by(|a, b| ppo_common::js::compare(a, b));
            for name in &replays {
                if free_bytes >= target {
                    break;
                }
                vol.delete(&format!("{PPLUS_REPLAY_DIR}/{name}"))?;
                deleted += 1;
                free_bytes = f64::from(vol.free_clusters()) * vol.cluster_size() as f64;
            }
            vol.flush()?;
            let after = vol.check();
            Ok((deleted, free_bytes, before, after))
        })();
        let closed = vol.close();
        let done = work?;
        closed?;
        Ok(done)
    })
    .await?;
    let added: Vec<String> = after.into_iter().filter(|p| !before.contains(p)).collect();
    if !added.is_empty() {
        return Err(sd_card_error(format!("FAT check failed after deleting P+ replays: {}", first_five(&added))));
    }
    if let Some(log) = opts.log {
        log(format!(
            "SD card {image} had little free space: deleted {deleted} of P+'s oldest replays, {} MB free now",
            ppo_common::js::to_fixed(free_bytes / 1024.0 / 1024.0, 1)
        ));
    }
    Ok(PruneResult { deleted, free_bytes })
}

/// Whether a JSON value is truthy in JavaScript.
pub(crate) fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// The manifest as it was parsed, when it is one this launcher reads
/// (`m && m.version === 1 && m.source && m.plugin && typeof m.plugin.sha256 === "string"`).
async fn read_manifest(file: &str) -> Option<Value> {
    let m = fsx::read_json(file).await?;
    let ok = m.is_object()
        && is_number(m.get("version"), 1.0)
        && truthy(m.get("source"))
        && truthy(m.get("plugin"))
        && m.get("plugin").and_then(|p| p.get("sha256")).is_some_and(Value::is_string);
    ok.then_some(m)
}

async fn write_json_atomic(file: &str, value: &Value) -> InstallResult<()> {
    let tmp = format!("{file}.tmp");
    fsx::write_file(&tmp, format!("{}\n", fsx::json_pretty(value)).as_bytes()).await?;
    fsx::rename(&tmp, file).await
}

/// `value[a][b]`.
fn at<'v>(value: Option<&'v Value>, keys: &[&str]) -> Option<&'v Value> {
    keys.iter().try_fold(value?, |v, key| v.get(key))
}

/// `value === text`.
fn is_text(value: Option<&Value>, text: &str) -> bool {
    value.and_then(Value::as_str) == Some(text)
}

/// `value === number`.
fn is_number(value: Option<&Value>, number: f64) -> bool {
    matches!(value, Some(Value::Number(n)) if n.as_f64() == Some(number))
}

/// `PatchedSdManifest["source"]`: the source card's identity as the manifest records it.
#[derive(Debug, Clone, PartialEq)]
pub struct SdSource {
    pub path: String,
    pub size: u64,
    pub mtime_ms: f64,
}

impl SdSource {
    /// The manifest's `source` object.
    pub fn to_json(&self) -> Value {
        json!({ "path": self.path, "size": self.size, "mtimeMs": js_number(self.mtime_ms) })
    }

    /// Whether a manifest's `source` is this one (`path`, `size` and `mtimeMs` all `===`).
    fn is_source_of(&self, manifest: &Value) -> bool {
        let source = manifest.get("source");
        is_text(at(source, &["path"]), &self.path)
            && is_number(at(source, &["size"]), self.size as f64)
            && is_number(at(source, &["mtimeMs"]), self.mtime_ms)
    }
}

/// What one install works with.
struct Install<'a> {
    source_image: &'a str,
    output_dir: &'a str,
    plugin: &'a PluginBinary,
    sd_path: &'a str,
    image: String,
    manifest_file: String,
    protected_paths: Vec<String>,
    files: &'a [SdFile],
    files_key: Vec<SdFileHash>,
    manifest: Option<Value>,
    source: SdSource,
    variant_id: Option<String>,
    log: Option<&'a (dyn Fn(String) + Send + Sync)>,
    prune: Option<PruneSizes>,
    free_bytes: Option<&'a FreeBytes<'a>>,
}

impl Install<'_> {
    fn log(&self, message: String) {
        if let Some(log) = self.log {
            log(message);
        }
    }

    // A failed prune leaves the copy as it was (the FAT check after it found a problem the delete
    // made, or the card could not be read): Play goes on, as before pruning existed.
    async fn prune(&self, img: &str) -> InstallResult<()> {
        let pruned = prune_game_replays(
            img,
            PruneOptions {
                low_free_bytes: self.prune.map(|p| p.low_free_bytes),
                target_free_bytes: self.prune.map(|p| p.target_free_bytes),
                protected_paths: &self.protected_paths,
                log: self.log,
            },
        )
        .await;
        if let Err(err) = pruned {
            if is_busy(&err) {
                return Err(err);
            }
            self.log(format!("Could not delete P+'s old replays on {img}: {}", err.message));
        }
        Ok(())
    }

    async fn finish(&self, action: SdInstallAction) -> InstallResult<SdInstallResult> {
        if action != SdInstallAction::Unchanged || self.manifest.is_none() {
            let mut next = serde_json::Map::new();
            next.insert("version".into(), json!(1));
            next.insert("source".into(), self.source.to_json());
            next.insert(
                "plugin".into(),
                json!({ "sha256": self.plugin.sha256, "size": self.plugin.data.len(), "sdPath": self.sd_path, "from": self.plugin.source }),
            );
            if let Some(id) = &self.variant_id {
                next.insert("variant".into(), json!(id));
            }
            if !self.files_key.is_empty() {
                next.insert("files".into(), json!(self.files_key));
            }
            next.insert("updatedAt".into(), json!(clock::iso_now()));
            write_json_atomic(&self.manifest_file, &Value::Object(next)).await?;
        }
        Ok(SdInstallResult { image: self.image.clone(), manifest: self.manifest_file.clone(), action })
    }

    fn patch_options(&self) -> PatchImageOptions<'_> {
        PatchImageOptions { protected_paths: &self.protected_paths, remove_paths: &[], log: self.log }
    }

    // The listed files, and the card's own back for one the copy had from an earlier install and no longer lists: those
    // the copy does not have already, all in one go (Cobalt lists over 60; one by one, a new plugin took 3 minutes on
    // its 8 GB card, and Play waited for it).
    async fn write_files(&self, img: &str, previous: &[String]) -> InstallResult<()> {
        let mut wanted = self.files.to_vec();
        let listed: Vec<String> = self.files.iter().map(|f| f.sd_path.to_lowercase()).collect();
        let dropped: Vec<String> = previous.iter().filter(|p| !listed.contains(&p.to_lowercase())).cloned().collect();
        let mut restored = Vec::new();
        if !dropped.is_empty() {
            let source_image = self.source_image.to_owned();
            restored = blocking(move || {
                let mut card = FatImage::open(&source_image)?;
                let mut own = Vec::new();
                for sd_path in dropped {
                    if card.exists(&sd_path)? {
                        own.push(SdFile { data: card.read_file(&sd_path)?, sd_path });
                    }
                }
                Ok(own)
            })
            .await?;
        }
        let restored_paths: Vec<String> = restored.iter().map(|f| f.sd_path.clone()).collect();
        wanted.extend(restored);
        let missing = files_not_on_image(img, wanted).await?;
        if !missing.is_empty() {
            patch_files(img, missing, self.patch_options()).await?;
        }
        for sd_path in restored_paths {
            self.log(format!("SD card copy: {sd_path} is the card's own again"));
        }
        Ok(())
    }

    /// The manifest's `files`, as far as they have an `sdPath`.
    fn previous_files(&self) -> InstallResult<Vec<String>> {
        match self.manifest.as_ref().and_then(|m| m.get("files")) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(files)) => files
                .iter()
                .map(|f| {
                    f.get("sdPath").and_then(Value::as_str).map(str::to_owned).ok_or_else(|| {
                        InstallError::of(ErrorKind::Type, "Cannot read properties of undefined (reading 'toLowerCase')")
                    })
                })
                .collect(),
            Some(_) => Err(InstallError::of(ErrorKind::Type, "previous.filter is not a function")),
        }
    }
}

/// What a fresh copy consumes of the options.
struct CopyParts<'a> {
    on_progress: Option<Box<ByteProgress<'a>>>,
    clone: Option<CloneFn<'a>>,
    variant: Option<SdVariant<'a>>,
}

async fn fresh_copy<'a>(install: &Install<'a>, parts: CopyParts<'a>, src_size: u64) -> InstallResult<SdInstallResult> {
    let image = &install.image;
    // Drop the manifest first: an interrupted copy or patch must never look up to date.
    fsx::rm_force(&install.manifest_file).await?;
    fsx::rm_force(image).await?;
    let partial = format!("{image}.partial");
    fsx::rm_force(&partial).await?;
    let started = clock::date_now();
    install.log(format!("Copying the SD card {} to {image}", install.source_image));
    let copy = async {
        // A copy-on-write clone where the file system has one (instant), else a chunked copy
        // with progress. Either way into `.partial`, renamed only after the patch verified.
        // Flushed every 64 MB: the patch below syncs the file, and without this that sync would
        // write the whole card after the progress already said 100 %.
        let output_dir = install.output_dir;
        let free_bytes = install.free_bytes;
        let how = copy_file_with_progress(
            install.source_image,
            &partial,
            CopyOptions::<InstallError> {
                on_progress: parts.on_progress,
                clone: parts.clone,
                // Checked before the bytes are copied, so a full disk says so at once, not after the 30 to 45 s it took to
                // fill it with most of a mod's 8.8 GB card (a staging Ranked click on Cobalt, 2026-12-08).
                before_copy: Some(Box::new(move |bytes| {
                    Box::pin(async move { ensure_free_space(output_dir, bytes as f64, "the SD card copy", free_bytes).await })
                })),
                sync_every: SD_COPY_SYNC_BYTES,
                ..Default::default()
            },
        )
        .await?;
        let size = fsx::stat(&partial).await?.len();
        if size != src_size {
            return Err(sd_card_error(format!("The SD card copy has {size} bytes, the card {src_size}.")));
        }
        let copied_in = ppo_common::js::to_fixed((clock::date_now() - started) / 1000.0, 1);
        install.prune(&partial).await?;
        if let Some(variant) = parts.variant {
            (variant.apply)(partial.clone()).await?;
        }
        patch_image(&partial, &install.plugin.data, install.sd_path, install.patch_options()).await?;
        install.write_files(&partial, &[]).await?;
        let how = match how {
            CopyResult::Cloned => "cloned",
            CopyResult::Copied => "copied",
        };
        Ok(format!("{how} in {copied_in} s"))
    };
    let how = match copy.await {
        Ok(how) => how,
        Err(err) => {
            let _ = fsx::rm_force(&partial).await;
            // Measured after the partial copy is gone (a disk that filled up during the copy anyway).
            return Err(as_disk_space_error(err, install.output_dir, "the SD card copy", Some(src_size as f64), None).await);
        }
    };
    fsx::rename(&partial, image).await?;
    install.log(format!("SD card {how}, patched; {} s in all", ppo_common::js::to_fixed((clock::date_now() - started) / 1000.0, 1)));
    install.finish(SdInstallAction::Copied).await
}

/// Makes sure `<output_dir>/sd.raw` is the user's card with the current plugin installed.
/// Idempotent: when nothing changed only the plugin and the FAT are read back and nothing is written.
///
/// - copy missing, manifest missing, source changed (path, size or mtime), or the copy's size is
///   not the source's → fresh copy + patch;
/// - plugin changed → the plugin is replaced inside the existing copy (keeps what the game wrote);
/// - otherwise the plugin is read back and re-written only if its sha256 does not match.
///
/// If patching the existing copy fails, the copy is recreated from the source once.
/// Before the patch, a copy (or fresh copy) with little free space loses P+'s oldest replays
/// (`prune_game_replays`).
/// The manifest is written last, after the image verified.
pub async fn install_plugin_on_sd_card(opts: SdInstallOptions<'_>) -> InstallResult<SdInstallResult> {
    let sd_path = opts.sd_path.unwrap_or(PLUGIN_SD_PATH);
    let image = node_path::join(&[opts.output_dir, PATCHED_SD_IMAGE_NAME]);
    let manifest_file = node_path::join(&[opts.output_dir, PATCHED_SD_MANIFEST_NAME]);
    let mut protected_paths = vec![opts.source_image.to_owned()];
    protected_paths.extend(opts.protected_paths.iter().cloned());
    let plugin = opts.plugin;
    let files = opts.files;
    let files_key: Vec<SdFileHash> = files.iter().map(|f| SdFileHash { sd_path: f.sd_path.clone(), sha256: sha256(&f.data) }).collect();

    let Ok(src_stat) = fsx::stat(opts.source_image).await else {
        return Err(sd_card_error(format!("The Project+ SD card was not found at {}.", opts.source_image)));
    };
    assert_not_protected(&image, &protected_paths).await?;
    assert_not_protected(&manifest_file, &protected_paths).await?;
    fsx::mkdir_p(opts.output_dir).await?;

    let manifest = read_manifest(&manifest_file).await;
    let image_exists = fsx::exists(&image).await;
    let source = SdSource { path: node_path::resolve(&[opts.source_image]), size: src_stat.len(), mtime_ms: fsx::mtime_ms(&src_stat) };
    let variant_id = opts.variant.as_ref().map(|v| v.id.clone());
    let source_changed = match &manifest {
        None => true,
        Some(manifest) => {
            // manifest.variant !== opts.variant?.id
            let same_variant = match (manifest.get("variant"), &variant_id) {
                (None, None) => true,
                (Some(Value::String(has)), Some(id)) => has == id,
                _ => false,
            };
            !source.is_source_of(manifest) || !same_variant
        }
    };
    // JSON.stringify(manifest?.files ?? []) === JSON.stringify(filesKey)
    let manifest_files = match manifest.as_ref().and_then(|m| m.get("files")) {
        None | Some(Value::Null) => "[]".to_owned(),
        Some(files) => serde_json::to_string(files).unwrap_or_default(),
    };
    let same_files = manifest_files == serde_json::to_string(&files_key).unwrap_or_default();
    let manifest_plugin = manifest.as_ref().and_then(|m| m.get("plugin")).cloned();
    let same_plugin = is_text(at(manifest_plugin.as_ref(), &["sha256"]), &plugin.sha256);
    let same_sd_path = is_text(at(manifest_plugin.as_ref(), &["sdPath"]), sd_path);

    let install = Install {
        source_image: opts.source_image,
        output_dir: opts.output_dir,
        plugin,
        sd_path,
        image: image.clone(),
        manifest_file: manifest_file.clone(),
        protected_paths,
        files,
        files_key,
        manifest,
        source,
        variant_id,
        log: opts.log,
        prune: opts.prune,
        free_bytes: opts.free_bytes,
    };
    let parts = CopyParts { on_progress: opts.on_progress, clone: opts.clone, variant: opts.variant };
    let src_size = src_stat.len();

    if opts.in_use {
        // Bug report #17 (2026-10-15): Spectate while the player's game ran read the copy back, could
        // not open it, took it for broken and removed it to copy it again, which failed (EBUSY) after
        // the manifest was already gone. Nothing to check here: the running Dolphin booted this copy.
        if image_exists && !source_changed && same_plugin && same_sd_path && same_files {
            return install.finish(SdInstallAction::Unchanged).await;
        }
        let why = if !image_exists {
            "no copy"
        } else if source_changed {
            "the source card changed"
        } else if !same_files {
            "its netplay files changed"
        } else {
            "the plugin changed"
        };
        return Err(sd_card_in_use_error(format!(
            "The SD card copy {image} needs an update, but another Dolphin has it open ({why})."
        )));
    }

    if !image_exists || source_changed {
        return fresh_copy(&install, parts, src_size).await;
    }
    // A copy of another size than its card is not whole: the game reads nothing past its end, and
    // P+'s files there come from the disc instead (bug report #230: Brawl's own Fox, Falco and
    // Ganondorf, whose folders are in the card's last 60 MB). The checks below read only the FAT
    // and the plugin, both near the start.
    let image_size = fsx::stat(&image).await?.len();
    if image_size != install.source.size {
        install.log(format!("The SD card copy {image} has {image_size} bytes, its card {}; copying it again", install.source.size));
        return fresh_copy(&install, parts, src_size).await;
    }
    install.prune(&image).await?;

    let action = if !same_plugin || !same_sd_path || !same_files {
        Some(SdInstallAction::Replaced)
    } else {
        let on_card = read_file_hash_from_image(&image, sd_path).await;
        if on_card.as_deref() != Some(plugin.sha256.as_str()) {
            install.log(format!("The plugin on {image} does not match ({}); rewriting it", on_card.as_deref().unwrap_or("missing")));
            Some(SdInstallAction::Repaired)
        } else {
            let mut repair = None;
            for f in &install.files_key {
                let has = read_file_hash_from_image(&image, &f.sd_path).await;
                if has.as_deref() != Some(f.sha256.as_str()) {
                    install.log(format!("{} on {image} does not match ({}); rewriting it", f.sd_path, has.as_deref().unwrap_or("missing")));
                    repair = Some(SdInstallAction::Repaired);
                    break;
                }
            }
            repair
        }
    };
    let Some(action) = action else {
        return install.finish(SdInstallAction::Unchanged).await;
    };

    // patchInPlace
    fsx::rm_force(&manifest_file).await?;
    let patched: InstallResult<()> = async {
        // The plugin's path of the last install, when it was another one.
        let remove_paths: Vec<String> = match at(manifest_plugin.as_ref(), &["sdPath"]) {
            _ if install.manifest.is_none() || same_sd_path => Vec::new(),
            Some(Value::String(old)) => vec![old.clone()],
            // (a manifest whose plugin has no path: JavaScript's TypeError, as the log has always had it)
            _ => return Err(InstallError::of(ErrorKind::Type, "Cannot read properties of undefined (reading 'split')")),
        };
        patch_image(
            &image,
            &plugin.data,
            sd_path,
            PatchImageOptions { protected_paths: &install.protected_paths, remove_paths: &remove_paths, log: install.log },
        )
        .await?;
        install.write_files(&image, &install.previous_files()?).await
    }
    .await;
    if let Err(err) = patched {
        if is_busy(&err) {
            // Open in another process: a fresh copy would fail to remove it the same way.
            return Err(err);
        }
        install.log(format!("Patching {image} in place failed ({}); recreating it", err.message));
        return fresh_copy(&install, parts, src_size).await;
    }
    install.log(format!("SD card plugin {}: {sd_path} ({})", action.as_str(), ppo_common::js::slice(&plugin.sha256, 0, Some(12))));
    install.finish(action).await
}

/// For a bug report's system.txt: the card's size, and the fighter folders the FAT reader cannot
/// read or finds empty (bug report #230: the game played Brawl's own Fox and Falco, and P+'s
/// Fox and Falco folders are in the card's last 60 MB).
pub async fn describe_sd_card(image: &str) -> String {
    let Ok(meta) = fsx::stat(image).await else {
        return "none".to_owned();
    };
    let size = meta.len();
    let image_path = image.to_owned();
    let described = blocking(move || {
        let mut fat = FatImage::open(&image_path)?;
        let fighters: Vec<String> = fat
            .readdir("/Project+/pf/fighter")?
            .into_iter()
            .filter(|e| e.is_directory && !e.name.starts_with('.'))
            .map(|e| e.name)
            .collect();
        let mut bad = Vec::new();
        for name in &fighters {
            let entries = fat.readdir(&format!("/Project+/pf/fighter/{name}")).unwrap_or_default();
            if !entries.iter().any(|e| !e.name.starts_with('.')) {
                bad.push(name.clone());
            }
        }
        Ok((fighters.len(), bad))
    })
    .await;
    match described {
        Ok((fighters, bad)) => format!(
            "{size} bytes, {fighters} fighter folders{}",
            if bad.is_empty() { String::new() } else { format!(", unreadable or empty: {}", bad.join(" ")) }
        ),
        Err(err) => format!("{size} bytes, not readable: {}", err.message),
    }
}

/// The source card's identity as the manifest records it, or `None` when it is missing.
pub async fn stat_sd_source(source_image: &str) -> Option<SdSource> {
    let st = fsx::stat(source_image).await.ok()?;
    Some(SdSource { path: node_path::resolve(&[source_image]), size: st.len(), mtime_ms: fsx::mtime_ms(&st) })
}

/// After the game files moved (move_game_files), points the patched copy's manifest at the
/// card's new path, so the next Play does not copy 2 GB again. Only when the manifest was made
/// from `previous` (the card before the move); a copy made from another card is left to be redone.
pub async fn relocate_patched_sd_source(output_dir: &str, previous: &SdSource, source_image: &str) -> InstallResult<bool> {
    let manifest_file = node_path::join(&[output_dir, PATCHED_SD_MANIFEST_NAME]);
    let manifest = read_manifest(&manifest_file).await;
    let current = stat_sd_source(source_image).await;
    let (Some(mut manifest), Some(current)) = (manifest, current) else {
        return Ok(false);
    };
    if !previous.is_source_of(&manifest) || current.size != previous.size {
        return Ok(false);
    }
    if let Some(object) = manifest.as_object_mut() {
        object.insert("source".into(), current.to_json());
    }
    write_json_atomic(&manifest_file, &manifest).await?;
    Ok(true)
}
