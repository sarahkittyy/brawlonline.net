//! pplus_versions.ts: older Project+ releases for replays (docs/design/pplus-versions.md). A replay
//! plays as it was played only on its own release's game files, but a player's card is always on
//! the launcher's release (pplus_card_update). For a replay from another release, the playback
//! Dolphin gets a card of its own: a copy of the player's card with that release's files written
//! and the current release's extra files deleted, made once and kept
//! (`<netplay>/pplus-versions/cards/<release>`).
//!
//! Which files those are comes from the hosted release manifests (every file of a release's card,
//! with its sha256; tools/pplus_packs/make_packs.py, published at
//! https://brawlonline.net/updates/pplus/). The files themselves are content-addressed blobs
//! (`blobs/<sha256>`, verified), from:
//! - the download (`<base>/blobs/<sha256>.zlib`), about 49 MB for v3.2.0;
//! - a card on this PC that is on that release (a Project+ install of it, or an old copy), read
//!   file by file and checked;
//! - the card update itself: the files it overwrites are kept (`keep_replaced_files`), so the next
//!   P+ update never needs a download for the replays from before it.
//! Nothing here is needed to play online, and nothing of it changes the player's own card.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::{ErrorKind, InstallError, InstallResult, PPlusVersionErrorCode};
use crate::fetch::{AbortSignal, Fetch, NodeFetch, Request};
use crate::fsx::{self, blocking};
use crate::sd_card::{install_plugin_on_sd_card, PluginBinary, SdInstallOptions, SdInstallResult, SdVariant};
use crate::{clock, BoxFuture, ByteProgress};
use ppo_brawl_assets::fat32::FatImage;
use ppo_common::js;
use ppo_common::pplus_releases::{is_pplus_release, is_pplus_release_str, pplus_release_order};
use ppo_dolphin_base::node_path;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub const PPLUS_VERSIONS_URL: &str = "https://brawlonline.net/updates/pplus/";

/// The releases the bundled game plugin runs on (game-code/PPOnline: the boot guard finds P+'s
/// BootToCSS words wherever a release's codeset has them, and the sy_core stub fix leaves v3.2.0's
/// stubs alone; the harness ran on both cards). A release missing here is listed, but its replays
/// are not offered: "this version of Brawl Online can't play them".
pub const PLAYABLE_PPLUS_RELEASES: [&str; 2] = ["v3.2.0", "v3.2.1"];

const MAX_INDEX: usize = 256 * 1024;
const MAX_MANIFEST: usize = 8 * 1024 * 1024;
const MAX_BLOB: usize = 64 * 1024 * 1024;
const PARALLEL: usize = 4;

/// `{ path, sha256, size }`. `size` is the number `Math.max(size, 0)` takes of it (NaN where the
/// manifest has none).
#[derive(Debug, Clone, PartialEq)]
pub struct ManifestFile {
    pub path: String,
    pub sha256: String,
    pub size: f64,
}

/// A manifest's `probe`: `{ path, sha256 }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub path: String,
    pub sha256: String,
}

/// `{ v: 1, release, probe, files }`.
#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseManifest {
    pub release: String,
    pub probe: Probe,
    pub files: Vec<ManifestFile>,
}

/// One of the index's `releases`.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexRelease {
    pub release: String,
    pub manifest: String,
    pub sha256: String,
    pub bytes_from_newest: f64,
    pub download_from_newest: f64,
}

/// The hosted index: `{ v: 1, newest, blobs, releases }`.
#[derive(Debug, Clone, PartialEq)]
pub struct VersionsIndex {
    pub newest: String,
    pub blobs: String,
    /// The entries this launcher reads (the others are left out, as in `value`).
    pub releases: Vec<IndexRelease>,
    /// The object itself, as `parseIndex` hands it out: every key of the hosted file, `releases`
    /// without the entries that are not read.
    pub value: Value,
}

/// `new PPlusVersionError(code, message)`.
pub fn pplus_version_error(code: PPlusVersionErrorCode, message: impl Into<String>) -> InstallError {
    InstallError::of(ErrorKind::PPlusVersion(code), message)
}

/// How an older release's files came to be on this PC (Settings > Mod Versions says it under the release).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeptReason {
    Update,
    Replay,
    Download,
    Import,
}

/// `{ reason, at, to? }`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeptNote {
    pub reason: KeptReason,
    /// When (ISO time).
    pub at: String,
    /// "update": the release the update went to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

fn number<S: serde::Serializer>(n: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&fsx::js_number(*n), serializer)
}

/// One release's state on this PC, as Settings and the replay dialogs show it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PPlusVersionState {
    pub release: String,
    pub current: bool,
    pub playable: bool,
    /// Its playback card has been made (it may still be remade after the player's card changed).
    pub card_ready: bool,
    #[serde(serialize_with = "number")]
    pub card_bytes: f64,
    /// Every file it needs is here (a card can be made without the network).
    pub files_ready: bool,
    /// What is still to download (compressed bytes, an estimate before the first byte).
    #[serde(serialize_with = "number")]
    pub download_bytes: f64,
    /// On disk: its files (only those no other kept release needs) and its card.
    #[serde(serialize_with = "number")]
    pub files_bytes: f64,
    /// How its files came here, when they are here and that was noted (`kept.json`): the note as
    /// the file has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept: Option<Value>,
}

/// `{ phase, current, total }` of a card being prepared (the Dolphin manager reports it).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct PrepareProgress {
    pub phase: PreparePhase,
    #[serde(serialize_with = "number")]
    pub current: f64,
    #[serde(serialize_with = "number")]
    pub total: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PreparePhase {
    Index,
    Download,
    Card,
}

/// `typeof s === "string" && /^[0-9a-f]{64}$/.test(s)`.
fn is_sha(s: Option<&Value>) -> bool {
    s.and_then(Value::as_str).is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// JavaScript's truthiness of a JSON value.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `JSON.parse(buffer.toString("utf8"))`: its SyntaxError's message is V8's.
fn json_parse(raw: &[u8]) -> InstallResult<Value> {
    ppo_settings::js_json::parse(&String::from_utf8_lossy(raw)).map(|v| v.to_plain()).map_err(InstallError::new)
}

/// `Math.max(value, 0)`'s `ToNumber` of a manifest's `size`: absent is NaN, `null` 0, a boolean
/// 0 or 1, a text as `Number(text)` (an array or object: NaN, see PORT_NOTES.md).
fn to_number(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => js::string_to_number(s),
        _ => f64::NAN,
    }
}

async fn write_atomic(file: &str, data: &[u8]) -> InstallResult<()> {
    fsx::mkdir_p(&node_path::dirname(file)).await?;
    let tmp = format!("{file}.{}.{}.tmp", std::process::id(), js::number_to_string(clock::date_now()));
    fsx::write_file(&tmp, data).await?;
    fsx::rename(&tmp, file).await
}

fn dir_bytes(dir: String) -> BoxFuture<'static, f64> {
    Box::pin(async move {
        let mut total = 0.0;
        // (missing: 0; a failure ends the count where it is)
        let Ok(entries) = fsx::readdir_types(&dir).await else {
            return total;
        };
        for e in entries {
            let p = node_path::join(&[&dir, &e.name]);
            if e.is_directory {
                total += dir_bytes(p).await;
            } else {
                match fsx::stat(&p).await {
                    Ok(meta) => total += meta.len() as f64,
                    Err(_) => return total,
                }
            }
        }
        total
    })
}

fn parse_index(v: Option<Value>) -> Option<VersionsIndex> {
    let Some(Value::Object(o)) = v else {
        return None;
    };
    let finite = |v: Option<&Value>| v.and_then(Value::as_f64).filter(|n| n.is_finite());
    if o.get("v").and_then(Value::as_f64) != Some(1.0) || !o.get("newest").is_some_and(is_pplus_release) {
        return None;
    }
    let (Some(Value::String(blobs)), Some(Value::Array(listed))) = (o.get("blobs"), o.get("releases")) else {
        return None;
    };
    if blobs != "blobs/{sha256}.zlib" {
        return None;
    }
    // /^releases\/v[0-9a-z.]{1,24}\.json$/
    let manifest_name = |s: &str| {
        s.strip_prefix("releases/v").and_then(|rest| rest.strip_suffix(".json")).is_some_and(|middle| {
            (1..=24).contains(&middle.len()) && middle.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'.')
        })
    };
    let mut releases = Vec::new();
    let mut kept = Vec::new();
    for r in listed {
        let release = r.get("release").filter(|v| is_pplus_release(v)).and_then(Value::as_str);
        let manifest = r.get("manifest").and_then(Value::as_str).filter(|s| manifest_name(s));
        let (Some(release), Some(manifest), true, Some(download), Some(bytes)) =
            (release, manifest, is_sha(r.get("sha256")), finite(r.get("downloadFromNewest")), finite(r.get("bytesFromNewest")))
        else {
            continue;
        };
        releases.push(IndexRelease {
            release: release.to_owned(),
            manifest: manifest.to_owned(),
            sha256: r["sha256"].as_str().unwrap_or_default().to_owned(),
            bytes_from_newest: bytes,
            download_from_newest: download,
        });
        kept.push(r.clone());
    }
    let newest = o.get("newest").and_then(Value::as_str).unwrap_or_default().to_owned();
    let blobs = blobs.clone();
    let mut value = o;
    value.insert("releases".to_owned(), Value::Array(kept));
    Some(VersionsIndex { newest, blobs, releases, value: Value::Object(value) })
}

fn parse_manifest(v: &Value, release: &str) -> Option<ReleaseManifest> {
    let o = v.as_object()?;
    if o.get("v").and_then(Value::as_f64) != Some(1.0) || o.get("release").and_then(Value::as_str) != Some(release) {
        return None;
    }
    let files = o.get("files")?.as_array()?;
    let probe = o.get("probe").filter(|p| truthy(Some(p)))?;
    if !is_sha(probe.get("sha256")) {
        return None;
    }
    // (P+ has names like "2.00 a.m..brstm": only a whole "." or ".." segment is refused.)
    let safe_path =
        |p: &str| p.starts_with('/') && js::length(p) < 1024 && p[1..].split('/').all(|seg| !seg.is_empty() && seg != "." && seg != ".." && !seg.contains('\\'));
    let mut out = Vec::with_capacity(files.len());
    for f in files {
        let path = f.get("path").and_then(Value::as_str).filter(|p| safe_path(p))?;
        if !is_sha(f.get("sha256")) {
            return None;
        }
        out.push(ManifestFile {
            path: path.to_owned(),
            sha256: f["sha256"].as_str().unwrap_or_default().to_owned(),
            size: to_number(f.get("size")),
        });
    }
    Some(ReleaseManifest {
        release: release.to_owned(),
        probe: Probe {
            path: probe.get("path").and_then(Value::as_str).unwrap_or_default().to_owned(),
            sha256: probe["sha256"].as_str().unwrap_or_default().to_owned(),
        },
        files: out,
    })
}

/// `Math.max(f.size, 0)`.
fn size_of(f: &ManifestFile) -> f64 {
    if f.size.is_nan() {
        f64::NAN
    } else {
        f.size.max(0.0)
    }
}

pub struct PPlusVersionsOptions {
    /// `<netplay>/pplus-versions`.
    pub root: String,
    /// The launcher's release (PPLUS_RELEASE.version): the player's card is on it.
    pub current_release: String,
    pub base_url: Option<String>,
    pub fetch: Option<Arc<dyn Fetch>>,
    pub log: Option<Arc<dyn Fn(String) + Send + Sync>>,
}

impl PPlusVersionsOptions {
    pub fn new(root: impl Into<String>, current_release: impl Into<String>) -> Self {
        Self { root: root.into(), current_release: current_release.into(), base_url: None, fetch: None, log: None }
    }
}

/// `plan`'s answer: what turns a card on the current release into `release`'s.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub write: Vec<ManifestFile>,
    pub remove: Vec<String>,
    pub target: ReleaseManifest,
}

/// `importFromCard`'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ImportResult {
    pub needed: usize,
    pub found: usize,
    pub missing: usize,
}

/// `card`'s `opts`.
#[derive(Default)]
pub struct CardOptions<'a> {
    /// `None`: `installPluginOnSdCard`'s own.
    pub protected_paths: Option<&'a [String]>,
    pub in_use: bool,
    pub on_progress: Option<Box<ByteProgress<'a>>>,
}

struct Inner {
    root: String,
    base_url: String,
    fetch: Arc<dyn Fetch>,
    log: Arc<dyn Fn(String) + Send + Sync>,
    current_release: String,
    lock: tokio::sync::Mutex<()>,
    index_cache: Mutex<Option<Arc<VersionsIndex>>>,
}

/// `class PPlusVersions`. A clone is the same object.
#[derive(Clone)]
pub struct PPlusVersions {
    inner: Arc<Inner>,
}

impl PPlusVersions {
    pub fn new(opts: PPlusVersionsOptions) -> Self {
        let mut base_url = opts.base_url.unwrap_or_else(|| PPLUS_VERSIONS_URL.to_owned());
        if !base_url.ends_with('/') {
            base_url.push('/');
        }
        Self {
            inner: Arc::new(Inner {
                root: opts.root,
                base_url,
                fetch: opts.fetch.unwrap_or_else(|| Arc::new(NodeFetch)),
                log: opts.log.unwrap_or_else(|| Arc::new(|_| ())),
                current_release: opts.current_release,
                lock: tokio::sync::Mutex::new(()),
                index_cache: Mutex::new(None),
            }),
        }
    }

    pub fn current_release(&self) -> &str {
        &self.inner.current_release
    }

    fn log(&self, message: String) {
        (self.inner.log)(message);
    }

    fn cached_index(&self) -> Option<Arc<VersionsIndex>> {
        self.inner.index_cache.lock().unwrap().clone()
    }

    pub fn card_dir(&self, release: &str) -> String {
        node_path::join(&[&self.inner.root, "cards", release])
    }

    fn blob_path(&self, sha: &str) -> String {
        node_path::join(&[&self.inner.root, "blobs", sha])
    }

    async fn fetch_bytes(&self, rel: &str, max: usize, signal: Option<&AbortSignal>) -> InstallResult<Vec<u8>> {
        let base = &self.inner.base_url;
        let url = format!("{base}{rel}");
        let res = match self.inner.fetch.fetch(Request { url: &url, headers: &[], signal }).await {
            Ok(res) => res,
            Err(err) => return Err(pplus_version_error(PPlusVersionErrorCode::Offline, format!("Could not reach {base} ({})", err.message))),
        };
        if !res.ok() {
            return Err(pplus_version_error(PPlusVersionErrorCode::Offline, format!("{base}{rel}: HTTP {}", res.status)));
        }
        let data = res.array_buffer().await?;
        if data.len() > max {
            return Err(pplus_version_error(PPlusVersionErrorCode::Damaged, format!("{rel} is larger than expected")));
        }
        Ok(data)
    }

    /// The hosted index (fetched once a launch; the copy on disk when offline), or `None` without
    /// either. `refresh`: fetched again.
    pub async fn index(&self, refresh: bool) -> Option<Arc<VersionsIndex>> {
        if !refresh {
            if let Some(cached) = self.cached_index() {
                return Some(cached);
            }
        }
        let file = node_path::join(&[&self.inner.root, "index.json"]);
        let fetched: InstallResult<Option<Arc<VersionsIndex>>> = async {
            let raw = self.fetch_bytes("index.json", MAX_INDEX, None).await?;
            match parse_index(Some(json_parse(&raw)?)) {
                Some(parsed) => {
                    write_atomic(&file, &raw).await?;
                    let parsed = Arc::new(parsed);
                    *self.inner.index_cache.lock().unwrap() = Some(parsed.clone());
                    Ok(Some(parsed))
                }
                None => {
                    self.log("The hosted Project+ versions index is not one this launcher reads; using the one on disk".to_owned());
                    Ok(None)
                }
            }
        }
        .await;
        match fetched {
            Ok(Some(parsed)) => return Some(parsed),
            Ok(None) => {}
            Err(err) => self.log(format!("Project+ versions index: {}; using the one on disk", err.message)),
        }
        let on_disk = parse_index(fsx::read_json(&file).await).map(Arc::new);
        *self.inner.index_cache.lock().unwrap() = on_disk.clone();
        on_disk
    }

    /// A release's manifest (on disk once fetched; checked against the index's sha256).
    pub async fn manifest(&self, release: &str) -> InstallResult<ReleaseManifest> {
        let cached = self.cached_manifest(release).await;
        self.manifest_after_read(release, cached).await
    }

    /// `manifest`'s first step: the copy on disk, `None` when it cannot be read.
    async fn cached_manifest(&self, release: &str) -> Option<Vec<u8>> {
        let file = node_path::join(&[&self.inner.root, "releases", &format!("{release}.json")]);
        fsx::read_file(&file).await.ok()
    }

    /// `manifest` from its second step on.
    async fn manifest_after_read(&self, release: &str, cached: Option<Vec<u8>>) -> InstallResult<ReleaseManifest> {
        let file = node_path::join(&[&self.inner.root, "releases", &format!("{release}.json")]);
        let index = self.index(false).await;
        let entry = index.as_ref().and_then(|index| index.releases.iter().find(|r| r.release == release));
        if let Some(cached) = &cached {
            if entry.is_none_or(|entry| fsx::sha256_hex(cached) == entry.sha256) {
                if let Some(m) = parse_manifest(&json_parse(cached)?, release) {
                    return Ok(m);
                }
            }
        }
        let Some(entry) = entry else {
            return Err(if index.is_some() {
                pplus_version_error(PPlusVersionErrorCode::UnknownRelease, format!("Project+ {release} is not one Brawl Online has files for"))
            } else {
                pplus_version_error(PPlusVersionErrorCode::Offline, "The Project+ versions list could not be fetched")
            });
        };
        let raw = self.fetch_bytes(&entry.manifest, MAX_MANIFEST, None).await?;
        if fsx::sha256_hex(&raw) != entry.sha256 {
            return Err(pplus_version_error(PPlusVersionErrorCode::Damaged, format!("Project+ {release}'s file list did not download correctly")));
        }
        let Some(m) = parse_manifest(&json_parse(&raw)?, release) else {
            return Err(pplus_version_error(PPlusVersionErrorCode::Damaged, format!("Project+ {release}'s file list is not one this launcher reads")));
        };
        write_atomic(&file, &raw).await?;
        Ok(m)
    }

    /// What turns a card on the current release into `release`'s: files to write and to delete.
    pub async fn plan(&self, release: &str) -> InstallResult<Plan> {
        // Promise.all: both are read at once, and the failure that comes first is the one thrown.
        let order = AtomicUsize::new(0);
        let read = |release: &str, cached: Option<Vec<u8>>| {
            let release = release.to_owned();
            let order = &order;
            async move {
                let result = self.manifest_after_read(&release, cached).await;
                (result, order.fetch_add(1, Ordering::Relaxed))
            }
        };
        // Both copies on disk are read before either manifest goes on. In Node the two readFile calls
        // start together and take the same trips to the thread pool, so the second manifest asks for
        // the index before the first has put one in the cache: with no index cached, both fetch it
        // (and, offline, both log that they could not). Two tokio reads keep no such order: the
        // second could end after the first manifest had already read the index from disk.
        let (current_cached, target_cached) = futures::join!(self.cached_manifest(&self.inner.current_release), self.cached_manifest(release));
        let ((current, current_at), (target, target_at)) =
            futures::join!(read(&self.inner.current_release, current_cached), read(release, target_cached));
        let (current, target) = match (current, target) {
            (Ok(current), Ok(target)) => (current, target),
            (Err(first), Err(second)) => return Err(if current_at < target_at { first } else { second }),
            (Err(err), _) | (_, Err(err)) => return Err(err),
        };
        let mut have: HashMap<String, &str> = HashMap::new();
        for f in &current.files {
            have.insert(f.path.to_lowercase(), &f.sha256);
        }
        let want: HashSet<String> = target.files.iter().map(|f| f.path.to_lowercase()).collect();
        let write = target.files.iter().filter(|f| have.get(&f.path.to_lowercase()) != Some(&f.sha256.as_str())).cloned().collect();
        let remove = current.files.iter().filter(|f| !want.contains(&f.path.to_lowercase())).map(|f| f.path.clone()).collect();
        Ok(Plan { write, remove, target })
    }

    fn kept_file(&self) -> String {
        node_path::join(&[&self.inner.root, "kept.json"])
    }

    /// `(await readJson(keptFile)) ?? {}`, as the object `{ ...notes }` makes of it.
    async fn kept_notes(&self) -> Map<String, Value> {
        match fsx::read_json(&self.kept_file()).await {
            Some(Value::Object(notes)) => notes,
            Some(Value::Array(items)) => items.into_iter().enumerate().map(|(i, item)| (i.to_string(), item)).collect(),
            Some(Value::String(text)) => {
                text.encode_utf16().enumerate().map(|(i, unit)| (i.to_string(), Value::String(String::from_utf16_lossy(&[unit])))).collect()
            }
            _ => Map::new(),
        }
    }

    /// Notes how `release`'s files came here, unless that is noted already (the first way stays).
    pub async fn note_kept(&self, release: &str, note: &KeptNote) -> InstallResult<()> {
        let mut notes = self.kept_notes().await;
        if !truthy(notes.get(release)) {
            notes.insert(release.to_owned(), serde_json::to_value(note).expect("a note"));
            write_atomic(&self.kept_file(), fsx::json_pretty(&Value::Object(notes)).as_bytes()).await?;
        }
        Ok(())
    }

    async fn forget_kept(&self, release: &str) -> InstallResult<()> {
        let mut notes = self.kept_notes().await;
        if truthy(notes.get(release)) {
            notes.shift_remove(release);
            write_atomic(&self.kept_file(), fsx::json_pretty(&Value::Object(notes)).as_bytes()).await?;
        }
        Ok(())
    }

    async fn has_blob(&self, sha: &str) -> bool {
        fsx::exists(&self.blob_path(sha)).await
    }

    /// Keeps a file's bytes when they are the ones `sha` names (`None`: whatever they are).
    pub async fn store_blob(&self, data: &[u8], sha: Option<&str>) -> InstallResult<bool> {
        let own = fsx::sha256_hex(data);
        let sha = sha.unwrap_or(&own);
        if own != sha {
            return Ok(false);
        }
        if !self.has_blob(sha).await {
            write_atomic(&self.blob_path(sha), data).await?;
        }
        Ok(true)
    }

    /// `store_blob` from a thread that reads a card (its failures are never told: the file is
    /// then one that was not kept).
    fn store_blob_blocking(&self, data: &[u8], sha: Option<&str>) -> bool {
        let own = fsx::sha256_hex(data);
        let sha = sha.unwrap_or(&own);
        if own != sha {
            return false;
        }
        let file = self.blob_path(sha);
        if std::fs::metadata(&file).is_ok() {
            return true;
        }
        let tmp = format!("{file}.{}.{}.tmp", std::process::id(), js::number_to_string(clock::date_now()));
        std::fs::create_dir_all(node_path::dirname(&file)).is_ok() && std::fs::write(&tmp, data).is_ok() && ppo_common::node_fs::rename_sync(std::path::Path::new(&tmp), std::path::Path::new(&file)).is_ok()
    }

    async fn missing(&self, files: &[ManifestFile]) -> Vec<ManifestFile> {
        let mut out = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for f in files {
            if !seen.contains(f.sha256.as_str()) && !self.has_blob(&f.sha256).await {
                out.push(f.clone());
            }
            seen.insert(&f.sha256);
        }
        out
    }

    /// Keeps the files a card update is about to overwrite or delete (the card is still on the old
    /// release), so that release's replays need no download later. Errors are only logged.
    /// `update`: the releases it goes from and to (noted as how the old one's files came here).
    pub async fn keep_replaced_files(&self, card: &str, paths: &[String], update: Option<(&str, &str)>) -> InstallResult<usize> {
        let mut kept = 0;
        // The card is read on one thread from its opening to its closing; a failure of the closing
        // is thrown last, as the original's `finally` does.
        let mut close: InstallResult<()> = Ok(());
        let attempt: InstallResult<()> = async {
            let (this, card, paths) = (self.clone(), card.to_owned(), paths.to_vec());
            let (count, closed) = blocking(move || {
                let mut image = FatImage::open(&card)?;
                let mut count = 0;
                for p in &paths {
                    // (a file that cannot be read is simply not kept)
                    if image.exists(p).unwrap_or(false) {
                        if let Ok(data) = image.read_file(p) {
                            count += usize::from(this.store_blob_blocking(&data, None));
                        }
                    }
                }
                Ok((count, image.close().map_err(InstallError::from)))
            })
            .await?;
            kept = count;
            close = closed;
            self.log(format!("Kept {kept} files of the Project+ release before the update (for its replays)"));
            if let (true, Some((from, to))) = (kept > 0, update) {
                self.note_kept(from, &KeptNote { reason: KeptReason::Update, at: clock::iso_now(), to: Some(to.to_owned()) }).await?;
            }
            Ok(())
        }
        .await;
        if let Err(err) = attempt {
            self.log(format!("Could not keep the files before the Project+ update: {}", err.message));
        }
        close?;
        Ok(kept)
    }

    /// Takes `release`'s files from a card on this PC (a Project+ install of that release, or an
    /// old copy): every file it has with the right sha256 is kept. Returns how many were still
    /// missing before and after.
    pub async fn import_from_card(&self, release: &str, card: &str) -> InstallResult<ImportResult> {
        let Plan { write, .. } = self.plan(release).await?;
        let need = self.missing(&write).await;
        let needed = need.len();
        let (this, image_path) = (self.clone(), card.to_owned());
        let found = blocking(move || {
            let mut image = FatImage::open(&image_path).map_err(|err| {
                pplus_version_error(PPlusVersionErrorCode::Damaged, format!("{image_path} is not an SD card image ({})", InstallError::from(err).message))
            })?;
            let mut found = 0;
            for f in &need {
                // (a failure: not this file)
                if image.exists(&f.path).unwrap_or(false) && image.read_file(&f.path).is_ok_and(|data| this.store_blob_blocking(&data, Some(&f.sha256))) {
                    found += 1;
                }
            }
            image.close()?;
            Ok(found)
        })
        .await?;
        self.log(format!("Project+ {release}: {found} of {needed} missing files found on {card}"));
        Ok(ImportResult { needed, found, missing: needed - found })
    }

    /// Downloads `release`'s missing files. Progress in the files' bytes. As in the original, the
    /// files are fetched four at a time, and after a failure the fetches that are under way (and
    /// those waiting behind them) go on by themselves: only the answer comes at once.
    pub async fn download(
        &self,
        release: &str,
        on_progress: Option<Arc<dyn Fn(f64, f64) + Send + Sync>>,
        signal: Option<&AbortSignal>,
    ) -> InstallResult<usize> {
        let Plan { write, .. } = self.plan(release).await?;
        let need = self.missing(&write).await;
        let raw: f64 = need.iter().fold(0.0, |s, f| s + size_of(f));
        // Progress in what is downloaded: the files' bytes scaled to the compressed size the index gives.
        let index = self.index(false).await;
        let entry = index.as_ref().and_then(|index| index.releases.iter().find(|r| r.release == release));
        let ratio = match entry {
            Some(entry) if entry.bytes_from_newest > 0.0 => entry.download_from_newest / entry.bytes_from_newest,
            _ => 1.0,
        };
        let total = js::math_round(raw * ratio);
        if let Some(report) = &on_progress {
            report(0.0, total);
        }
        let count = need.len();
        if count > 0 {
            let shared = Arc::new(Download {
                versions: self.clone(),
                need,
                next: AtomicUsize::new(0),
                done: Mutex::new(0.0),
                ratio,
                total,
                on_progress,
                signal: signal.cloned(),
            });
            let (answer, answered) = tokio::sync::oneshot::channel::<InstallResult<()>>();
            let answer = Arc::new(Mutex::new(Some(answer)));
            tokio::spawn(async move {
                let workers = (0..PARALLEL.min(count)).map(|_| {
                    let (shared, answer) = (shared.clone(), answer.clone());
                    async move {
                        if let Err(err) = shared.worker().await {
                            if let Some(answer) = answer.lock().unwrap().take() {
                                let _ = answer.send(Err(err));
                            }
                        }
                    }
                });
                futures::future::join_all(workers).await;
                if let Some(answer) = answer.lock().unwrap().take() {
                    let _ = answer.send(Ok(()));
                }
            });
            match answered.await {
                Ok(result) => result?,
                Err(_) => return Err(InstallError::new("The download was stopped")),
            }
            self.log(format!(
                "Downloaded {count} files of Project+ {release} ({} bytes, about {} downloaded)",
                js::number_to_string(raw),
                js::number_to_string(total)
            ));
        }
        Ok(count)
    }

    /// The playback card for `release`: made (or checked) from the player's card with `release`'s
    /// files, with the plugin on it. Needs every file (download/import first).
    pub async fn card(&self, release: &str, source_image: &str, plugin: &PluginBinary, opts: CardOptions<'_>) -> InstallResult<SdInstallResult> {
        let _exclusive = self.inner.lock.lock().await;
        let Plan { write, remove, target } = self.plan(release).await?;
        let missing = self.missing(&write).await;
        if !missing.is_empty() {
            return Err(pplus_version_error(
                PPlusVersionErrorCode::Offline,
                format!("{} of Project+ {release}'s files are not here yet", missing.len()),
            ));
        }
        self.assert_card_on_current(source_image).await?;
        let output_dir = self.card_dir(release);
        let id = format!("{release}:{}:{}:{}", js::slice(&target.probe.sha256, 0, Some(16)), write.len(), remove.len());
        let mut options = SdInstallOptions::new(source_image, &output_dir, plugin);
        if let Some(protected_paths) = opts.protected_paths {
            options.protected_paths = protected_paths;
        }
        options.in_use = opts.in_use;
        options.on_progress = opts.on_progress;
        options.log = Some(&*self.inner.log);
        options.variant = Some(SdVariant { id, apply: Box::new(move |image| Box::pin(async move { self.apply_release(image, write, remove, target).await })) });
        install_plugin_on_sd_card(options).await
    }

    async fn assert_card_on_current(&self, source_image: &str) -> InstallResult<()> {
        let current = self.manifest(&self.inner.current_release).await?;
        let (image_path, probe) = (source_image.to_owned(), current.probe.path.clone());
        let hash = blocking(move || {
            // (unreadable: not on the release)
            let Ok(mut image) = FatImage::open(&image_path) else {
                return Ok(String::new());
            };
            let hash = image.read_file(&probe).map(|data| fsx::sha256_hex(&data)).unwrap_or_default();
            image.close()?;
            Ok(hash)
        })
        .await?;
        if hash != current.probe.sha256 {
            return Err(pplus_version_error(
                PPlusVersionErrorCode::CardUnknown,
                format!("Your Project+ SD card is not Project+ {}, so the older version can't be made from it.", self.inner.current_release),
            ));
        }
        Ok(())
    }

    async fn apply_release(&self, image: String, write: Vec<ManifestFile>, remove: Vec<String>, target: ReleaseManifest) -> InstallResult<()> {
        let (written, removed, release) = (write.len(), remove.len(), target.release.clone());
        let this = self.clone();
        blocking(move || {
            let mut volume = crate::clock::open_writable(&image)?;
            let work = (|| -> InstallResult<()> {
                for f in &write {
                    let blob = this.blob_path(&f.sha256);
                    let data = std::fs::read(&blob).map_err(|err| InstallError::io(&err, "open", &blob))?;
                    volume.write_file(&f.path, &data)?;
                }
                for p in &remove {
                    volume.delete(p)?;
                }
                volume.flush()?;
                let problems = volume.check();
                if !problems.is_empty() {
                    let shown: Vec<&str> = problems.iter().take(3).map(String::as_str).collect();
                    return Err(InstallError::new(format!("The Project+ {} card is inconsistent: {}", target.release, shown.join("; "))));
                }
                if fsx::sha256_hex(&volume.read_file(&target.probe.path)?) != target.probe.sha256 {
                    return Err(InstallError::new(format!("The card does not read as Project+ {}", target.release)));
                }
                Ok(())
            })();
            // (finally: a failure of the closing is the one thrown)
            volume.close()?;
            work
        })
        .await?;
        self.log(format!("Made a Project+ {release} card for replays: {written} files written, {removed} removed"));
        Ok(())
    }

    /// Every release the index (or this PC) knows, oldest first.
    pub async fn states(&self) -> Vec<PPlusVersionState> {
        let index = self.index(false).await;
        let mut names: Vec<String> = vec![self.inner.current_release.clone()];
        // (Collected before the wait below, so the future is Send.)
        let listed: Vec<String> = index.iter().flat_map(|index| index.releases.iter().map(|r| r.release.clone())).collect();
        let cards = fsx::readdir(&node_path::join(&[&self.inner.root, "cards"])).await.unwrap_or_default();
        for name in listed.into_iter().chain(cards.into_iter().filter(|c| is_pplus_release_str(c))) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.sort_by(|a, b| pplus_release_order(a, b));
        let mut out = Vec::with_capacity(names.len());
        for release in names {
            out.push(self.state(&release).await);
        }
        out
    }

    pub async fn state(&self, release: &str) -> PPlusVersionState {
        let current = release == self.inner.current_release;
        let playable = PLAYABLE_PPLUS_RELEASES.contains(&release);
        let card_dir = self.card_dir(release);
        let card_ready = !current && fsx::exists(&node_path::join(&[&card_dir, "sd.raw"])).await;
        let mut state = PPlusVersionState {
            release: release.to_owned(),
            current,
            playable,
            card_ready,
            card_bytes: if card_ready { dir_bytes(card_dir).await } else { 0.0 },
            files_ready: true,
            download_bytes: 0.0,
            files_bytes: 0.0,
            kept: None,
        };
        if current {
            return state;
        }
        let entry_of = |this: &Self| this.cached_index().and_then(|index| index.releases.iter().find(|r| r.release == release).cloned());
        let Ok(Plan { write, .. }) = self.plan(release).await else {
            state.files_ready = false;
            state.download_bytes = entry_of(self).map_or(0.0, |entry| entry.download_from_newest);
            return state;
        };
        // (which of `write` are missing, by their place in it: `missing.includes(f)`)
        let mut is_missing = vec![false; write.len()];
        let mut seen: HashSet<&str> = HashSet::new();
        for (i, f) in write.iter().enumerate() {
            is_missing[i] = !seen.contains(f.sha256.as_str()) && !self.has_blob(&f.sha256).await;
            seen.insert(&f.sha256);
        }
        let sum = |missing: bool| write.iter().zip(&is_missing).filter(|(_, m)| **m == missing).fold(0.0, |s, (f, _)| s + size_of(f));
        let raw = sum(true);
        // The compressed size, in proportion of what is missing.
        state.download_bytes = match entry_of(self) {
            Some(entry) if entry.bytes_from_newest > 0.0 => js::math_round((entry.download_from_newest * raw) / entry.bytes_from_newest),
            _ => raw,
        };
        state.files_bytes = sum(false);
        state.files_ready = !is_missing.contains(&true);
        if state.files_ready || card_ready {
            state.kept = self.kept_notes().await.get(release).filter(|note| truthy(Some(note))).cloned();
        }
        state
    }

    /// Deletes `release`'s card and the files no other release needs.
    pub async fn remove(&self, release: &str) -> InstallResult<()> {
        let _exclusive = self.inner.lock.lock().await;
        fsx::rm_rf(&self.card_dir(release)).await?;
        self.forget_kept(release).await?;
        // (without its manifest its files can't be told apart: they stay)
        let Ok(Plan { write: mine, .. }) = self.plan(release).await else {
            return Ok(());
        };
        let mut keep: HashSet<String> = HashSet::new();
        for s in self.states().await {
            if s.release != release && !s.current && (s.card_ready || s.files_ready) {
                keep.extend(self.plan(&s.release).await?.write.into_iter().map(|f| f.sha256));
            }
        }
        for f in &mine {
            if !keep.contains(&f.sha256) {
                fsx::rm_force(&self.blob_path(&f.sha256)).await?;
            }
        }
        self.log(format!("Removed Project+ {release}'s files for replays"));
        Ok(())
    }
}

/// What the workers of one `download` share.
struct Download {
    versions: PPlusVersions,
    need: Vec<ManifestFile>,
    next: AtomicUsize,
    done: Mutex<f64>,
    ratio: f64,
    total: f64,
    on_progress: Option<Arc<dyn Fn(f64, f64) + Send + Sync>>,
    signal: Option<AbortSignal>,
}

impl Download {
    async fn worker(&self) -> InstallResult<()> {
        loop {
            let Some(f) = self.need.get(self.next.fetch_add(1, Ordering::Relaxed)) else {
                return Ok(());
            };
            let damaged = || pplus_version_error(PPlusVersionErrorCode::Damaged, format!("{} did not download correctly", f.path));
            let z = self.versions.fetch_bytes(&format!("blobs/{}.zlib", f.sha256), MAX_BLOB, self.signal.as_ref()).await?;
            let mut data = Vec::new();
            if flate2::read::ZlibDecoder::new(&z[..]).read_to_end(&mut data).is_err() {
                return Err(damaged());
            }
            if !self.versions.store_blob(&data, Some(&f.sha256)).await? {
                return Err(damaged());
            }
            let done = {
                let mut done = self.done.lock().unwrap();
                *done += size_of(f);
                *done
            };
            if let Some(report) = &self.on_progress {
                report(js::math_round(done * self.ratio).min(self.total), self.total);
            }
        }
    }
}

/// A Project+ SD card at `p`: the file itself, or `sd.raw` in a Project+ folder (its User/Wii, or
/// up to three folders down, as a release zip extracts).
pub async fn find_project_plus_card(p: &str) -> Option<String> {
    let st = fsx::stat(p).await.ok()?;
    if st.is_file() {
        return Some(p.to_owned());
    }
    fn visit(dir: String, depth: i32) -> BoxFuture<'static, Option<String>> {
        Box::pin(async move {
            let entries = fsx::readdir_types(&dir).await.unwrap_or_default();
            if let Some(wii) = entries.iter().find(|e| e.is_directory && e.name.to_lowercase() == "wii") {
                let card = node_path::join(&[&dir, &wii.name, "sd.raw"]);
                if fsx::stat(&card).await.is_ok_and(|s| s.is_file()) {
                    return Some(card);
                }
            }
            if let Some(direct) = entries.iter().find(|e| e.is_file && e.name.to_lowercase() == "sd.raw") {
                return Some(node_path::join(&[&dir, &direct.name]));
            }
            if depth <= 0 {
                return None;
            }
            for e in &entries {
                if e.is_directory && !e.name.starts_with('.') {
                    if let Some(hit) = visit(node_path::join(&[&dir, &e.name]), depth - 1).await {
                        return Some(hit);
                    }
                }
            }
            None
        })
    }
    visit(p.to_owned(), 3).await
}
