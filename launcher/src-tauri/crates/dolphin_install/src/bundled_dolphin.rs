//! Our Dolphin build ships inside the launcher package (`<resources>/dolphin`,
//! the package's extra resources) and updates with it. Like Slippi, which installs its Dolphin
//! download into `<userData>/netplay`, the launcher copies the bundled build there on first start
//! and after each launcher update, so Dolphin's Sys folder is writable (the Brawl save template
//! goes there) and the build outlives the read-only AppImage mount and the NSIS reinstall of an
//! update.
//!
//! The bundle carries `dolphin.json` ({version, executable, entries, files, size}), written by
//! .github/scripts/dolphin-manifest.sh. The installed copy keeps it, so a matching version means
//! nothing to do, as long as every file of the bundle is still there with its size: an install
//! that lost a file afterwards (prod 2026-10-13: Sys/Rollback/gp-v22.json gone, so every session
//! that player started failed) is installed again. The bundle itself is checked against its own
//! manifest's file count and size first: a launcher update that did not finish can leave it short
//! of files (bug report #111: no Sys/Rollback/gp-v23.json, so every match ended in "Could not start
//! the game"), and copying it would install the same gap, which the check above cannot see. When
//! the file the bundle lacks is Dolphin's executable, an antivirus took it (bug report #205: copying
//! Dolphin.exe failed with UNKNOWN, Windows' answer for a file it calls a virus, then the bundle had
//! 1069 of 1070 files, short by Dolphin.exe's 24.8 MB, and installing the launcher again did not help):
//! the error says so instead of only telling the player to reinstall. A bundle of another version
//! than the launcher's is refused too (bug report #326: launcher 0.2.8 installed in a OneDrive
//! folder kept the bundle of 0.1.129, whose Dolphin the matchmaking server turns away). The manifest
//! can be new while Dolphin.exe is not (bug report #448), which only the executable's own
//! `--version` tells: the launcher checks it after the set-up (`is_other_release_dolphin`).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::disk_space::{ensure_free_space, FreeBytes};
use crate::error::{ErrorKind, InstallError, InstallResult};
use crate::fsx::{self, LinkKind};
use crate::{clock, BoxFuture};
use ppo_common::js;
use ppo_common::product::{BASE_DOMAIN, PRODUCT_NAME};
use ppo_core::Platform;
use ppo_dolphin_base::node_path;
use serde_json::Value;

pub const BUNDLED_DOLPHIN_DIR: &str = "dolphin";
pub const DOLPHIN_MANIFEST_NAME: &str = "dolphin.json";
/// What one file counts for in the install progress, on top of its size.
pub const PROGRESS_BYTES_PER_FILE: f64 = 128.0 * 1024.0;

/// Entries of the install folder that belong to the user or the launcher, never replaced (in this
/// order).
pub const PROTECTED_ENTRIES: [&str; 10] = [
    "User",
    "pponline-sd",
    "pplus",
    // Older Project+ releases' files and cards for replays (pplus_versions).
    "pplus-versions",
    // Project Punch's own SD card (ppo-project-punch).
    "project-punch",
    // EmissaryRecomp: its program, the disc's files and its settings.
    "emissary-recomp",
    // Brawlback crossplay: Brawlback's Dolphin, Project+'s unchanged card (ppo-brawlback).
    "brawlback",
    "downloads",
    // The catalog's games the launcher downloaded (ppo-dolphin-games).
    "games",
    DOLPHIN_MANIFEST_NAME,
];

/// `PROTECTED_ENTRIES.has(name)`.
pub fn is_protected(name: &str) -> bool {
    PROTECTED_ENTRIES.contains(&name)
}

/// Where an install moves the old build before deleting it (see `move_aside`).
pub const OLD_DOLPHIN_DIR: &str = ".old-dolphin";

/// `DolphinBundleManifest`: what `readDolphinManifest` checked (`version`, `executable`,
/// `entries`), the totals, and the parsed object itself, which is what is written back.
#[derive(Debug, Clone, PartialEq)]
pub struct DolphinBundleManifest {
    pub version: String,
    /// The Dolphin executable, relative to the bundle (e.g. `Dolphin.exe`, `usr/bin/project-plus-dolphin`).
    pub executable: String,
    /// Top-level entries of the bundle (the texts of `raw_entries`: all of them in every manifest
    /// CI writes).
    pub entries: Vec<String>,
    /// `entries` as the file has it (a hand-edited one may hold numbers, `null`, arrays...: the
    /// install then fails on them, with JavaScript's error).
    pub raw_entries: Vec<Value>,
    /// `files`, `None` where the file has no number there.
    pub files: Option<f64>,
    /// `size`, `None` where the file has no number there.
    pub size: Option<f64>,
    /// The object as read (unknown keys and their order kept).
    pub value: Value,
}

impl serde::Serialize for DolphinBundleManifest {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value.serialize(serializer)
    }
}

impl DolphinBundleManifest {
    /// `manifest.files || 0`.
    fn files_or_zero(&self) -> f64 {
        self.files.filter(|n| *n != 0.0 && !n.is_nan()).unwrap_or(0.0)
    }

    /// `manifest.size || 0`.
    fn size_or_zero(&self) -> f64 {
        self.size.filter(|n| *n != 0.0 && !n.is_nan()).unwrap_or(0.0)
    }
}

/// `a === b` of two values of the files (absent is `undefined`).
fn strict_equals(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (Some(Value::Number(a)), Some(Value::Number(b))) => a.as_f64() == b.as_f64(),
        (Some(Value::Array(_) | Value::Object(_)), _) | (_, Some(Value::Array(_) | Value::Object(_))) => false,
        (a, b) => a == b,
    }
}

/// `${n}` of a manifest's number: "undefined" for none.
fn text_of(n: Option<f64>) -> String {
    n.map_or_else(|| "undefined".to_owned(), js::number_to_string)
}

pub async fn read_dolphin_manifest(dir: &str) -> Option<DolphinBundleManifest> {
    let value = fsx::read_json(&node_path::join(&[dir, DOLPHIN_MANIFEST_NAME])).await?;
    let version = value.get("version")?.as_str()?.to_owned();
    let executable = value.get("executable")?.as_str()?.to_owned();
    // (Only an array is wanted.)
    let raw_entries = value.get("entries")?.as_array()?.clone();
    let entries = raw_entries.iter().filter_map(Value::as_str).map(str::to_owned).collect();
    let files = value.get("files").and_then(Value::as_f64);
    let size = value.get("size").and_then(Value::as_f64);
    Some(DolphinBundleManifest { version, executable, entries, raw_entries, files, size, value })
}

/// `bundledDolphinSource`'s `ctx`.
pub struct BundledDolphinSourceCtx<'a> {
    /// `process.env`: a variable's value, `None` when it is not set (`&paths::process_env`).
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub is_packaged: bool,
    pub resources_path: &'a str,
}

/// The bundled Dolphin to install: `PPO_BUNDLED_DOLPHIN` if set, else `<resources>/dolphin` in a
/// packaged launcher, else none (development uses the build next to the repository).
pub fn bundled_dolphin_source(ctx: &BundledDolphinSourceCtx<'_>) -> Option<String> {
    if let Some(from_env) = (ctx.env)("PPO_BUNDLED_DOLPHIN") {
        if !js::trim(&from_env).is_empty() {
            return Some(js::trim(&from_env).to_owned());
        }
    }
    ctx.is_packaged.then(|| node_path::join(&[ctx.resources_path, BUNDLED_DOLPHIN_DIR]))
}

/// `String(v)` of a JSON value.
fn js_string(v: &Value) -> String {
    match v {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        // (`Array.prototype.join`: null as nothing)
        Value::Array(a) => a.iter().map(|e| if e.is_null() { String::new() } else { js_string(e) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".to_owned(),
    }
}

/// The TypeError of `path.join(dir, v)` for a value that is not a text.
fn path_type_error(v: &Value) -> InstallError {
    InstallError::invalid_path_arg("path", Some(v))
}

/// `name.includes(text)` of an entry that is not a text: an array's own `includes`, else V8's
/// TypeError.
fn value_includes(name: &Value, text: &str) -> InstallResult<bool> {
    match name {
        Value::Array(a) => Ok(a.iter().any(|e| e.as_str() == Some(text))),
        Value::Null => Err(InstallError::of(ErrorKind::Type, "Cannot read properties of null (reading 'includes')")),
        _ => Err(InstallError::of(ErrorKind::Type, "name.includes is not a function")),
    }
}

/// `checkEntryName` of an entry as the file has it.
fn check_entry_value(name: &Value) -> InstallResult<()> {
    if let Some(name) = name.as_str() {
        return check_entry_name(name);
    }
    let falsy = match name {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64().is_none_or(|n| n == 0.0 || n.is_nan()),
        _ => false,
    };
    // (`name === "."` and the rest are false for a value that is not a text)
    if falsy || value_includes(name, "/")? || value_includes(name, "\\")? {
        return Err(InstallError::new(format!("Bad entry in the bundled Dolphin's manifest: {}", js_string(name))));
    }
    Ok(())
}

fn check_entry_name(name: &str) -> InstallResult<()> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name == "."
        || name == ".."
        || name == OLD_DOLPHIN_DIR
        || is_protected(name)
    {
        return Err(InstallError::new(format!("Bad entry in the bundled Dolphin's manifest: {name}")));
    }
    Ok(())
}

/// The first file of the bundle (relative path) that `dest_dir` lacks or holds with another size,
/// or `None` when every one is in place. Symbolic links only need to exist.
pub async fn first_missing_file(source_dir: &str, dest_dir: &str, entries: &[String]) -> InstallResult<Option<String>> {
    fn check<'a>(source_dir: &'a str, dest_dir: &'a str, rel: String) -> BoxFuture<'a, InstallResult<Option<String>>> {
        Box::pin(async move {
            let st = fsx::lstat(&node_path::join(&[source_dir, &rel])).await?;
            let Ok(got) = fsx::lstat(&node_path::join(&[dest_dir, &rel])).await else {
                return Ok(Some(rel));
            };
            if st.is_dir() {
                if !got.is_dir() {
                    return Ok(Some(rel));
                }
                for child in fsx::readdir(&node_path::join(&[source_dir, &rel])).await? {
                    if let Some(missing) = check(source_dir, dest_dir, node_path::join(&[&rel, &child])).await? {
                        return Ok(Some(missing));
                    }
                }
            } else if !st.is_symlink() && (!got.is_file() || got.len() != st.len()) {
                return Ok(Some(rel));
            }
            Ok(None)
        })
    }
    for name in entries {
        if let Some(missing) = check(source_dir, dest_dir, name.clone()).await? {
            return Ok(Some(missing));
        }
    }
    Ok(None)
}

/// `{ files, size }`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BundleTotals {
    pub files: f64,
    pub size: f64,
}

/// The files and bytes under `entries` of `dir`, counted as dolphin-manifest.sh counts them: every
/// entry that is not a directory is a file (a symbolic link too), its size that of what it points to.
pub async fn bundle_totals(dir: &str, entries: &[String]) -> InstallResult<BundleTotals> {
    let entries: Vec<Value> = entries.iter().map(|e| Value::String(e.clone())).collect();
    bundle_totals_of(dir, &entries).await
}

/// `bundleTotals` of the entries as the file has them: one that is not a text throws
/// `path.join`'s TypeError when its turn comes.
async fn bundle_totals_of(dir: &str, entries: &[Value]) -> InstallResult<BundleTotals> {
    fn count<'a>(p: String, is_directory: bool, totals: &'a mut BundleTotals) -> BoxFuture<'a, InstallResult<()>> {
        Box::pin(async move {
            if is_directory {
                for child in fsx::readdir_types(&p).await? {
                    count(node_path::join(&[&p, &child.name]), child.is_directory, totals).await?;
                }
                return Ok(());
            }
            totals.files += 1.0;
            let meta = match fsx::stat(&p).await {
                Ok(meta) => meta,
                Err(_) => fsx::lstat(&p).await?,
            };
            totals.size += fsx::node_size(&meta);
            Ok(())
        })
    }
    let mut totals = BundleTotals { files: 0.0, size: 0.0 };
    for name in entries {
        let Some(name) = name.as_str() else {
            return Err(path_type_error(name));
        };
        if let Ok(st) = fsx::lstat(&node_path::join(&[dir, name])).await {
            count(node_path::join(&[dir, name]), st.is_dir(), &mut totals).await?;
        }
    }
    Ok(totals)
}

/// Whether `totals` fall short of the manifest's. Only short: signing on macOS may add to a bundle
/// after its manifest is written, never take away. A manifest without totals is not checked.
fn short_of(manifest: &DolphinBundleManifest, totals: BundleTotals) -> bool {
    manifest.files.is_some_and(|files| files > 0.0) && (manifest.files.is_some_and(|files| totals.files < files) || totals.size < manifest.size_or_zero())
}

fn incomplete_bundle_message(files: f64, manifest: &DolphinBundleManifest) -> String {
    format!(
        "The launcher's copy of Dolphin {} is incomplete ({} of its {} files): its last update or install did not finish. Download {PRODUCT_NAME} again from https://{BASE_DOMAIN} and install it over this one; your settings, games and save are kept.",
        manifest.version,
        js::number_to_string(files),
        text_of(manifest.files)
    )
}

/// "0.2.8" of "0.2.8" and of "0.2.8-staging.abc" (a staging build's Dolphin, tools/staging).
fn release_of(version: &str) -> &str {
    js::trim(version).split(['-', '+']).next().unwrap_or_default()
}

/// Whether the installed Dolphin's own version (`dolphin_version_of`, `--version`'s
/// semver) is another release than the launcher's. The manifest's version cannot tell: an update
/// whose installer could not replace a file in use falls back to an extract that ignores errors
/// (the NSIS installer's extractUsing7za), so the bundle can hold the new dolphin.json beside the old
/// Dolphin.exe (bug report #448: launcher 0.2.30 whose Dolphin printed 0.2.26, and every search
/// ended in "Close Dolphin and update to 0.2.30"). Only a semver is judged (a local build prints a
/// commit).
pub fn is_other_release_dolphin(dolphin_version: Option<&str>, launcher_version: &str) -> bool {
    let semver = dolphin_version.and_then(|v| regex::Regex::new(r"\d+\.\d+\.\d+").expect("pattern").find(v).map(|m| m.as_str().to_owned()));
    semver.is_some_and(|semver| semver != release_of(launcher_version))
}

/// The OneDrive sentence of the two messages below.
fn one_drive_sentence(source_dir: &str, install_folder: &str) -> String {
    if in_one_drive_folder(source_dir) {
        format!(" Choose a folder outside OneDrive: {install_folder} is in one, and OneDrive can keep old files there.")
    } else {
        String::new()
    }
}

/// Why Play does not start a bundled Dolphin of another release than the launcher (bug report #448).
pub fn other_release_dolphin_message(source_dir: &str, dolphin_version: &str, launcher_version: &str) -> String {
    // <install folder>/resources/dolphin
    let install_folder = node_path::dirname(&node_path::dirname(source_dir));
    let one_drive = one_drive_sentence(source_dir, &install_folder);
    format!(
        "{PRODUCT_NAME}'s Dolphin is still version {dolphin_version}, not {}: the launcher's last update could not replace it, so the server turns it away. Restart your computer, then download {PRODUCT_NAME} again from https://{BASE_DOMAIN} and install it over this one ({install_folder}); your settings, games and save are kept.{one_drive}",
        release_of(launcher_version)
    )
}

/// Whether `dir` is in a folder OneDrive syncs ("OneDrive", or "OneDrive - <organization>").
pub fn in_one_drive_folder(dir: &str) -> bool {
    // /^OneDrive( - .+)?$/i
    let pattern = regex::Regex::new(r"(?i)^OneDrive( - .+)?$").expect("pattern");
    dir.split(['\\', '/']).any(|part| pattern.is_match(part))
}

/// The error for a bundle from another version than the launcher's (bug report #326).
fn other_version_bundle_message(source_dir: &str, manifest: &DolphinBundleManifest, launcher_version: &str) -> String {
    // <install folder>/resources/dolphin
    let install_folder = node_path::dirname(&node_path::dirname(source_dir));
    let one_drive = one_drive_sentence(source_dir, &install_folder);
    format!(
        "The launcher's copy of Dolphin is from version {}, not {launcher_version}: its last update did not replace every file. Download {PRODUCT_NAME} again from https://{BASE_DOMAIN} and install it over this one; your settings, games and save are kept.{one_drive}",
        manifest.version
    )
}

/// The error for a bundle whose Dolphin executable is gone: an antivirus quarantined it.
fn quarantined_executable_message(source_dir: &str, dest_dir: &str, manifest: &DolphinBundleManifest, platform: Platform) -> String {
    let name = node_path::basename(&manifest.executable);
    let where_ = if platform == Platform::Windows {
        " (Windows Security: Virus & threat protection > Protection history, or your own antivirus)"
    } else {
        ""
    };
    format!(
        "Your antivirus removed {name} from the launcher's copy of Dolphin {}: it mistakes it for a threat. Restore {name} from its quarantine{where_}, add {source_dir} and {dest_dir} to its exclusions, then start the launcher again. Installing {PRODUCT_NAME} again only helps once the antivirus allows it.",
        manifest.version
    )
}

/// A copy Windows refused, because it (or the antivirus hooked into it) calls the file a virus, or
/// with "access denied". The old file is out of the way by then (`move_aside`), so what denies it is
/// most likely a security program that guards the name (bug report #1001: Dolphin.exe, DolphinTool.exe
/// and Qt's DLLs denied although none was there; the player had only excluded "the install folder").
fn copy_refused_error(err: InstallError, from: &str, source_dir: &str, dest_dir: &str, platform: Platform) -> InstallError {
    if platform == Platform::Windows && matches!(err.code(), "EPERM" | "EACCES") {
        return InstallError::new(format!(
            "Windows did not let the launcher write {} into {dest_dir}: an antivirus or another security program is probably blocking it, which some do even while they are turned off. Add both {dest_dir} and {source_dir} to its exclusions, restart your computer, then start the launcher again. ({})",
            node_path::basename(from),
            err.message
        ));
    }
    if platform == Platform::Windows && err.code() == "UNKNOWN" {
        return InstallError::new(format!(
            "Windows refused to copy {from}: an antivirus is probably blocking it as a false positive. Allow Brawl Online in it (restore {} if it was quarantined), then try again. ({})",
            node_path::basename(from),
            err.message
        ));
    }
    err
}

type Log<'a> = &'a (dyn Fn(String) + Send + Sync);

/// Takes an old entry of the build out of the way of the new one. On Windows, a file that another
/// program has open (an antivirus scan, an overlay or recorder) is only marked for deletion: its name
/// stays taken until that program lets go, so copying the new file fails and so does every later
/// install, with EPERM even on lstat (prod 2026-10-13: "Dolphin stops working after every update"
/// until the player restarted the PC). A running executable cannot be deleted at all. Both can be
/// renamed, so the entry moves into the old-build folder first and is deleted from there.
async fn move_aside(from: &str, to: &str, log: Log<'_>) -> InstallResult<()> {
    let moved: InstallResult<()> = async {
        fsx::mkdir_p(&node_path::dirname(to)).await?;
        fsx::rename(from, to).await
    }
    .await;
    match moved {
        Ok(()) => return Ok(()),
        Err(err) if err.code() == "ENOENT" => return Ok(()),
        Err(err) => log(format!("Could not move {from} aside ({}): deleting it in place", err.message)),
    }
    // A DolphinTool run that is ending gets about 10 s (linear backoff) before the install gives up.
    if let Err(err) = ppo_common::remove_tree::remove_tree_node(from).await {
        let err = InstallError::from(err);
        if matches!(err.code(), "EPERM" | "EBUSY" | "EACCES") {
            return Err(InstallError::new(format!(
                "Could not replace {from}: another program still has the old Dolphin open (Dolphin itself, an antivirus scan, or an overlay or recorder). Close it or restart your computer, then start the launcher again. ({})",
                err.message
            )));
        }
        return Err(err);
    }
    Ok(())
}

/// Deletes the old builds moved aside; what another program still holds goes on a later start.
async fn remove_old_builds(dest_dir: &str, log: Log<'_>) {
    if let Err(err) = fsx::rm_rf(&node_path::join(&[dest_dir, OLD_DOLPHIN_DIR])).await {
        log(format!("Some of the old Dolphin is still in use and stays until a later start: {}", err.message));
    }
}

/// `fs.promises.copyFile(from, to)` as a test hook (the tests spy on it).
pub type CopyFileFn = dyn Fn(String, String) -> BoxFuture<'static, InstallResult<()>> + Send + Sync;

/// `installBundledDolphin`'s argument.
pub struct InstallBundledDolphin<'a> {
    pub source_dir: &'a str,
    pub dest_dir: &'a str,
    /// The launcher's own version, which a release's bundle always carries (stamp-version.sh, the
    /// Dolphin build scripts). A bundle of another version is never installed: an update that left
    /// the old one's files in place (bug report #326: launcher 0.2.8 with the Dolphin of 0.1.129,
    /// which the matchmaking server refuses) would install a Dolphin that cannot play online.
    pub launcher_version: Option<&'a str>,
    pub on_progress: Option<&'a mut (dyn FnMut(f64, f64) + Send)>,
    pub log: Option<Log<'a>>,
    /// Test hook: the free space on the disk of `dest_dir` (`None`: `free_disk_bytes`).
    pub free_bytes: Option<&'a FreeBytes<'a>>,
    /// Test hook: the platform the errors are worded for (`process.platform`).
    pub platform: Platform,
    /// Test hook: `fs.promises.copyFile` (`None`: the real one).
    pub copy_file: Option<&'a CopyFileFn>,
}

impl<'a> InstallBundledDolphin<'a> {
    pub fn new(source_dir: &'a str, dest_dir: &'a str) -> Self {
        Self {
            source_dir,
            dest_dir,
            launcher_version: None,
            on_progress: None,
            log: None,
            free_bytes: None,
            platform: Platform::current(),
            copy_file: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BundledAction {
    Unchanged,
    Installed,
}

impl BundledAction {
    pub fn as_str(self) -> &'static str {
        match self {
            BundledAction::Unchanged => "unchanged",
            BundledAction::Installed => "installed",
        }
    }
}

/// `{ action, manifest }`.
#[derive(Debug, Clone, PartialEq)]
pub struct BundledDolphinResult {
    pub action: BundledAction,
    pub manifest: DolphinBundleManifest,
}

/// Installs (or updates) the bundled Dolphin from `source_dir` into `dest_dir`. Entries listed by
/// the previously installed manifest and by the new one are replaced; the User folder, the
/// patched SD card and other launcher data in `dest_dir` are left alone.
pub async fn install_bundled_dolphin(opts: InstallBundledDolphin<'_>) -> InstallResult<BundledDolphinResult> {
    let InstallBundledDolphin { source_dir, dest_dir, launcher_version, mut on_progress, log, free_bytes, platform, copy_file } = opts;
    let no_log = |_: String| ();
    let log: Log<'_> = log.unwrap_or(&no_log);
    let Some(manifest) = read_dolphin_manifest(source_dir).await else {
        return Err(InstallError::new(format!(
            "The bundled Dolphin ({source_dir}) has no valid {DOLPHIN_MANIFEST_NAME}. Reinstall the launcher."
        )));
    };
    for name in &manifest.raw_entries {
        check_entry_value(name)?;
    }
    remove_old_builds(dest_dir, log).await;
    let installed = read_dolphin_manifest(dest_dir).await;
    let same_version = match &installed {
        Some(installed) => {
            installed.version == manifest.version
                && strict_equals(installed.value.get("size"), manifest.value.get("size"))
                && fsx::exists(&node_path::join(&[dest_dir, &manifest.executable])).await
        }
        None => false,
    };
    if let Some(launcher_version) = launcher_version.filter(|v| !v.is_empty()) {
        if release_of(&manifest.version) != release_of(launcher_version) {
            log(format!(
                "The bundled Dolphin ({source_dir}) is {}, not the launcher's {launcher_version}: the launcher's last update did not replace every file",
                manifest.version
            ));
            // An install of the launcher's own version that is whole still plays.
            if let Some(installed) = &installed {
                if release_of(&installed.version) == release_of(launcher_version)
                    && fsx::exists(&node_path::join(&[dest_dir, &installed.executable])).await
                    && !short_of(installed, bundle_totals_of(dest_dir, &installed.raw_entries).await?)
                {
                    log(format!("The installed Dolphin {} is the launcher's own and complete: keeping it", installed.version));
                    return Ok(BundledDolphinResult { action: BundledAction::Unchanged, manifest: installed.clone() });
                }
            }
            return Err(InstallError::new(other_version_bundle_message(source_dir, &manifest, launcher_version)));
        }
    }
    let bundled = bundle_totals_of(source_dir, &manifest.raw_entries).await?;
    if short_of(&manifest, bundled) {
        // A complete install of this version (the bundle lost a file since) still plays.
        if same_version && !short_of(&manifest, bundle_totals(dest_dir, &manifest.entries).await?) {
            log(format!(
                "The bundled Dolphin {} has {} of {} files; the installed one is complete",
                manifest.version,
                js::number_to_string(bundled.files),
                text_of(manifest.files)
            ));
            return Ok(BundledDolphinResult { action: BundledAction::Unchanged, manifest });
        }
        log(format!(
            "The bundled Dolphin {} ({source_dir}) has {} of {} files, {} of {} bytes: not installing it",
            manifest.version,
            js::number_to_string(bundled.files),
            text_of(manifest.files),
            js::number_to_string(bundled.size),
            text_of(manifest.size)
        ));
        let executable_there = fsx::lstat(&node_path::join(&[source_dir, &manifest.executable])).await.is_ok();
        if !executable_there {
            log(format!("The bundled Dolphin lacks {}: an antivirus most likely quarantined it", manifest.executable));
            return Err(InstallError::new(quarantined_executable_message(source_dir, dest_dir, &manifest, platform)));
        }
        return Err(InstallError::new(incomplete_bundle_message(bundled.files, &manifest)));
    }
    if same_version {
        let Some(missing) = first_missing_file(source_dir, dest_dir, &manifest.entries).await? else {
            return Ok(BundledDolphinResult { action: BundledAction::Unchanged, manifest });
        };
        log(format!("The installed Dolphin {} lacks {missing} (or has another size): installing it again", manifest.version));
    }
    log(format!(
        "Installing Dolphin {} from {source_dir} into {dest_dir} (was {})",
        manifest.version,
        installed.as_ref().map_or("none", |installed| installed.version.as_str())
    ));

    fsx::mkdir_p(dest_dir).await?;
    // The manifest goes first (removed) and last (written): an interrupted install is redone.
    fsx::rm_force(&node_path::join(&[dest_dir, DOLPHIN_MANIFEST_NAME])).await?;
    // `new Set([...installed.entries, ...manifest.entries])`: texts, numbers, booleans and null are
    // one when equal, arrays and objects never.
    let mut old: Vec<&Value> = Vec::new();
    for name in installed.iter().flat_map(|installed| installed.raw_entries.iter()).chain(manifest.raw_entries.iter()) {
        let one_of = |a: &Value| match (a, name) {
            (Value::Array(_) | Value::Object(_), _) | (_, Value::Array(_) | Value::Object(_)) => false,
            (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
            (a, b) => a == b,
        };
        if !old.iter().any(|a| one_of(a)) {
            old.push(name);
        }
    }
    let trash = node_path::join(&[dest_dir, OLD_DOLPHIN_DIR, &js::number_to_string(clock::date_now())]);
    for name in old {
        let Some(name) = name.as_str() else {
            // (an entry that is not a text: `name.includes` or `path.join` throws)
            if !value_includes(name, "/")? && !value_includes(name, "\\")? {
                return Err(path_type_error(name));
            }
            continue;
        };
        if !is_protected(name) && name != OLD_DOLPHIN_DIR && !name.contains('/') && !name.contains('\\') && name != "." && name != ".." {
            move_aside(&node_path::join(&[dest_dir, name]), &node_path::join(&[&trash, name]), log).await?;
        }
    }
    remove_old_builds(dest_dir, log).await;
    // The old build is gone by now: the new one needs its whole size.
    ensure_free_space(dest_dir, manifest.size_or_zero(), "Dolphin", free_bytes).await?;

    // Progress counts each file as its bytes plus a fixed cost: most of the bundle's ~1000 files are
    // small, and creating them takes longer than copying their bytes (by bytes alone the last 7 %
    // took most of the time).
    let total = f64::max(1.0, manifest.size_or_zero() + manifest.files_or_zero() * PROGRESS_BYTES_PER_FILE);
    let mut done = 0.0;
    let mut report = |current: f64| {
        if let Some(report) = on_progress.as_mut() {
            report(current, total);
        }
    };
    report(0.0);
    struct Copy<'c, 'r> {
        platform: Platform,
        copy_file: Option<&'c CopyFileFn>,
        source_dir: &'c str,
        dest_dir: &'c str,
        done: &'c mut f64,
        total: f64,
        report: &'c mut (dyn FnMut(f64) + Send + 'r),
    }
    fn copy<'c, 'r>(c: &'c mut Copy<'_, 'r>, from: String, to: String) -> BoxFuture<'c, InstallResult<()>>
    where
        'r: 'c,
    {
        Box::pin(async move {
            let st = fsx::lstat(&from).await?;
            if st.is_dir() {
                fsx::mkdir_p(&to).await?;
                for child in fsx::readdir(&from).await? {
                    copy(c, node_path::join(&[&from, &child]), node_path::join(&[&to, &child])).await?;
                }
            } else if st.is_symlink() {
                fsx::symlink(&fsx::readlink(&from).await?, &to, LinkKind::Auto).await?;
            } else {
                let copied = match c.copy_file {
                    Some(copy_file) => copy_file(from.clone(), to.clone()).await,
                    None => fsx::copy_file(&from, &to).await,
                };
                copied.map_err(|err| copy_refused_error(err, &from, c.source_dir, c.dest_dir, c.platform))?;
                fsx::chmod_like(&to, &st).await?;
                *c.done += st.len() as f64 + PROGRESS_BYTES_PER_FILE;
                (c.report)(c.done.min(c.total));
            }
            Ok(())
        })
    }
    {
        let mut c = Copy { platform, copy_file, source_dir, dest_dir, done: &mut done, total, report: &mut report };
        for name in &manifest.entries {
            copy(&mut c, node_path::join(&[source_dir, name]), node_path::join(&[dest_dir, name])).await?;
        }
    }
    if done < total {
        report(total);
    }
    fsx::write_file(
        &node_path::join(&[dest_dir, DOLPHIN_MANIFEST_NAME]),
        format!("{}\n", fsx::json_pretty(&manifest.value)).as_bytes(),
    )
    .await?;
    log(format!("Dolphin {} installed ({} files)", manifest.version, text_of(manifest.files)));
    Ok(BundledDolphinResult { action: BundledAction::Installed, manifest })
}
