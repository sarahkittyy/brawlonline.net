//! pplus_boot_files.ts: what a mod of Project+ needs of P+'s release when the client is switched
//! to it (the logo's menu; docs/design/pplus-mods.md §8): P+'s two launcher DOLs (a P+Ex build,
//! Cobalt, boots from P+'s Netplay Launcher) and the Brawl save template, not P+'s 2 GB card. They
//! are read out of the pinned release zip by Range requests (about 17 MB of its 1.85 GB) and
//! checked against the hashes pinned below, since the whole zip's sha256 can't be checked without
//! downloading it. They land where the full install puts them (pplus_release), so switching to
//! Project+ later only adds its card.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::{InstallError, InstallResult};
use crate::fetch::{AbortSignal, Fetch};
use crate::fsx;
use crate::pplus_release::{
    launcher_dol_path, netplay_save_store, pplus_release, read_marker, PPlusInstallResult, PPlusRelease, PPlusTarget, NETPLAY_SAVE_DIR,
    PPLUS_LAUNCHER_DOL_ENTRIES, PPLUS_NETPLAY_SAVE_PREFIX,
};
use crate::remote_zip::{download_bytes, extract_remote_entries, open_remote_zip, ExtractItem, ExtractRemoteEntries, OpenRemoteZip};
use crate::{clock, BoxFuture};
use ppo_dolphin_base::node_path;
use serde_json::json;
use std::collections::HashMap;
use std::sync::OnceLock;

/// The files of a release a mod needs, by their SHA-256.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PPlusBootFiles {
    /// Each launcher DOL's (its entry in the zip).
    pub launchers: HashMap<String, String>,
    /// The save template's: the SHA-256 of its `<path>=<sha256>\n` lines, sorted (`save_template_digest`).
    pub save_template: String,
}

/// `PPLUS_BOOT_FILES`: Project+ v3.2.1's (PPLUS_RELEASE). A new release pinned there pins its own here.
pub fn pplus_boot_files() -> &'static HashMap<String, PPlusBootFiles> {
    static FILES: OnceLock<HashMap<String, PPlusBootFiles>> = OnceLock::new();
    FILES.get_or_init(|| {
        HashMap::from([(
            "v3.2.1".to_owned(),
            PPlusBootFiles {
                launchers: HashMap::from([
                    (
                        "user/Launcher/Project+ Netplay Launcher.dol".to_owned(),
                        "74a0decf1595725928c8830bddc17207669323883112640b0e25e9f2da95c0da".to_owned(),
                    ),
                    (
                        "user/Launcher/Project+ Offline Launcher.dol".to_owned(),
                        "db143a7592a7233664af19492074f560df1f5c2f21fb3fae3c19ab5702377205".to_owned(),
                    ),
                ]),
                save_template: "724d4a26c4fa6854a092f90c60454a7218374b1c1e11ef61dba005afd13070db".to_owned(),
            },
        )])
    })
}

const MARKER_NAME: &str = "pplus.json";

async fn sha256_file(file: &str) -> InstallResult<String> {
    Ok(fsx::sha256_hex(&fsx::read_file(file).await?))
}

/// `path.posix.basename(entry)`.
fn posix_basename(entry: &str) -> &str {
    entry.rsplit('/').next().unwrap_or(entry)
}

/// The digest PPLUS_BOOT_FILES pins of a save template folder: its files' `<path>=<sha256>` lines, sorted.
pub async fn save_template_digest(folder: &str) -> InstallResult<String> {
    fn walk<'a>(dir: String, rel: String, lines: &'a mut Vec<String>) -> BoxFuture<'a, InstallResult<()>> {
        Box::pin(async move {
            for entry in fsx::readdir_types(&dir).await? {
                let at = node_path::join(&[&dir, &entry.name]);
                let name = if rel.is_empty() { entry.name.clone() } else { format!("{rel}/{}", entry.name) };
                if entry.is_directory {
                    walk(at, name, lines).await?;
                } else {
                    lines.push(format!("{name}={}\n", sha256_file(&at).await?));
                }
            }
            Ok(())
        })
    }
    let mut lines = Vec::new();
    walk(folder.to_owned(), String::new(), &mut lines).await?;
    // Array.prototype.sort's order: by UTF-16 code units.
    lines.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    Ok(fsx::sha256_hex(lines.concat().as_bytes()))
}

/// What of the boot files is missing for `release` (empty: nothing to download).
pub async fn missing_project_plus_boot_files(target: &PPlusTarget, release: Option<&PPlusRelease>) -> Vec<String> {
    let release = release.unwrap_or_else(|| pplus_release());
    let mut missing = Vec::new();
    for entry in PPLUS_LAUNCHER_DOL_ENTRIES {
        if !fsx::exists(&launcher_dol_path(&target.user_folder, entry)).await {
            missing.push(format!("Launcher/{}", posix_basename(entry)));
        }
    }
    let marker = read_marker(&target.store_dir).await;
    if marker.is_none_or(|marker| marker.version != release.version) || !fsx::exists(&netplay_save_store(&target.store_dir)).await {
        missing.push(NETPLAY_SAVE_DIR.to_owned());
    }
    missing
}

/// `installProjectPlusBootFiles`'s argument.
pub struct InstallProjectPlusBootFiles<'a> {
    pub target: &'a PPlusTarget,
    /// `None`: PPLUS_RELEASE.
    pub release: Option<&'a PPlusRelease>,
    /// Test hook: the hashes to check against. `None`: `PPLUS_BOOT_FILES[release.version]`.
    pub pinned: Option<&'a PPlusBootFiles>,
    pub on_progress: Option<&'a mut (dyn FnMut(u64, u64) + Send)>,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
    pub fetch: Option<&'a dyn Fetch>,
    pub signal: Option<&'a AbortSignal>,
}

impl<'a> InstallProjectPlusBootFiles<'a> {
    pub fn new(target: &'a PPlusTarget) -> Self {
        Self { target, release: None, pinned: None, on_progress: None, log: None, fetch: None, signal: None }
    }
}

struct Dol {
    entry: &'static str,
    staged: String,
    dest: String,
}

/// Gets the launcher DOLs that are missing and the save template (always: it is ours) out of the
/// release zip, each checked against PPLUS_BOOT_FILES before it is put in place, and writes the
/// release's marker. `on_progress` counts packed bytes downloaded.
pub async fn install_project_plus_boot_files(opts: InstallProjectPlusBootFiles<'_>) -> InstallResult<PPlusInstallResult> {
    let InstallProjectPlusBootFiles { target, release, pinned, mut on_progress, log, fetch, signal } = opts;
    let release = release.unwrap_or_else(|| pplus_release());
    let pinned = pinned.or_else(|| pplus_boot_files().get(&release.version));
    let log = |message: String| {
        if let Some(log) = log {
            log(message);
        }
    };
    let missing = missing_project_plus_boot_files(target, Some(release)).await;
    if missing.is_empty() {
        return Ok(PPlusInstallResult::Present);
    }
    let Some(pinned) = pinned else {
        return Err(InstallError::new(format!("No pinned files of Project+ {} to check its launcher files against.", release.version)));
    };
    log(format!("Project+ files a mod needs are missing ({}); reading them from Project+ {}", missing.join(", "), release.version));
    let zip = open_remote_zip(&release.url, OpenRemoteZip { fetch, signal }).await?;
    if zip.size != release.size {
        return Err(InstallError::new(format!("The Project+ {} download is {} bytes, not {}.", release.version, zip.size, release.size)));
    }
    let staging = node_path::join(&[&target.download_dir, &format!("boot-{}", release.version)]);
    fsx::rm_rf(&staging).await?;
    let mut dols: Vec<Dol> = Vec::new();
    for name in PPLUS_LAUNCHER_DOL_ENTRIES {
        let dest = launcher_dol_path(&target.user_folder, name);
        if !fsx::exists(&dest).await {
            dols.push(Dol { entry: name, staged: node_path::join(&[&staging, "Launcher", posix_basename(name)]), dest });
        }
    }
    let save_root = node_path::join(&[&staging, NETPLAY_SAVE_DIR]);
    let mut items: Vec<ExtractItem> = Vec::new();
    for dol in &dols {
        let Some(entry) = zip.entries.iter().find(|e| e.name == dol.entry) else {
            return Err(InstallError::new(format!("The Project+ {} release has no {}.", release.version, dol.entry)));
        };
        items.push(ExtractItem { entry: entry.clone(), file: dol.staged.clone() });
    }
    for entry in zip.entries.iter().filter(|e| e.name.starts_with(PPLUS_NETPLAY_SAVE_PREFIX) && !e.name.ends_with('/')) {
        let rel = &entry.name[PPLUS_NETPLAY_SAVE_PREFIX.len()..];
        let parts: Vec<&str> = rel.split('/').collect();
        if rel.is_empty() || parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") || node_path::is_absolute(rel) {
            return Err(InstallError::new(format!("Unexpected entry in the Project+ release: {}", entry.name)));
        }
        let mut joined: Vec<&str> = vec![&save_root];
        joined.extend(parts);
        items.push(ExtractItem { entry: entry.clone(), file: node_path::join(&joined) });
    }
    if !items.iter().any(|i| i.entry.name.starts_with(PPLUS_NETPLAY_SAVE_PREFIX)) {
        return Err(InstallError::new(format!("The Project+ {} release has no {PPLUS_NETPLAY_SAVE_PREFIX}.", release.version)));
    }
    let result: InstallResult<()> = async {
        if let Some(report) = on_progress.as_mut() {
            report(0, download_bytes(&items));
        }
        extract_remote_entries(&zip, &items, ExtractRemoteEntries { fetch, signal, on_progress }).await?;
        for dol in &dols {
            let got = sha256_file(&dol.staged).await?;
            if pinned.launchers.get(dol.entry) != Some(&got) {
                return Err(InstallError::new(format!("{} from Project+ {} is not the release's (sha256 {got}).", dol.entry, release.version)));
            }
        }
        let digest = save_template_digest(&save_root).await?;
        if digest != pinned.save_template {
            return Err(InstallError::new(format!("The save template of Project+ {} is not the release's (digest {digest}).", release.version)));
        }
        for dol in &dols {
            fsx::mkdir_p(&node_path::dirname(&dol.dest)).await?;
            fsx::rename(&dol.staged, &dol.dest).await?;
            log(format!("Extracted {} -> {}", dol.entry, dol.dest));
        }
        let store = netplay_save_store(&target.store_dir);
        fsx::mkdir_p(&target.store_dir).await?;
        fsx::rm_rf(&store).await?;
        fsx::rename(&save_root, &store).await?;
        log(format!("Extracted {PPLUS_NETPLAY_SAVE_PREFIX} -> {store}"));
        let marker = json!({ "version": release.version, "sha256": release.sha256, "installedAt": clock::iso_now() });
        fsx::write_file(&node_path::join(&[&target.store_dir, MARKER_NAME]), format!("{}\n", fsx::json_pretty(&marker)).as_bytes()).await
    }
    .await;
    // (finally: its own failure is the one thrown)
    fsx::rm_rf(&staging).await?;
    result?;
    Ok(PPlusInstallResult::Installed)
}
