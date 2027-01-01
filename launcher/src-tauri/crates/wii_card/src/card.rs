//! The card's files. Those of Project+'s official Wii release come from the player's own Project+ card (all but a few
//! are the same there) and the rest out of the release on GitHub, by its list of names, sizes and CRCs. Over them go
//! the player's own files, then the lag codes or Brawl Online's files.
//!
//! What is there already and right is not written again, so a card is brought up to date in place. Saves and settings
//! that are there stay as they are ([`KEPT`]), and files the release doesn't have (a sign-in, other apps) are left alone.

use crate::{lag_codes, profile};
use ppo_brawl_assets::fat32::FatImage;
use ppo_common::disk_space::format_bytes;
use ppo_core::{Platform, Scope};
use ppo_dolphin_install::disk_space::{disk_place, disk_space_error, free_disk_bytes, FreeBytes};
use ppo_dolphin_install::fetch::{throw_if_aborted, AbortSignal, Fetch};
use ppo_dolphin_install::remote_zip::{extract_remote_entries, open_remote_zip, ExtractItem, ExtractRemoteEntries, OpenRemoteZip, RemoteZip, ZipEntry};
use ppo_dolphin_install::{InstallError, InstallResult};
use ppo_skins::card_list::PlayerFiles;
use ppo_skins::library_setup::WII_SLOTS;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

const LOG: Scope = Scope::new("wii-card");

/// Project+'s release for the Wii, pinned as the one the launcher installs is (pplus_release).
pub struct Release {
    pub url: String,
    /// [`list_hash`] of the files in it.
    pub files: String,
}

pub fn official() -> Release {
    Release {
        url: "https://github.com/Project-Plus-Development-Team/PPlusReleases/releases/download/v3.2.1/Project+.v3.2.1.Wii.zip".into(),
        files: "e3796cc9274fd3f2a18e19494789dc4f5049e8f17c10948286f690764f745ec2".into(),
    }
}

/// Project+'s "Wii Lite", for SD cards of 2 GB: the same files, its songs at 24 kHz for 32 (1.80 GB for 2.04).
pub fn official_lite() -> Release {
    Release {
        url: "https://github.com/Project-Plus-Development-Team/PPlusReleases/releases/download/v3.2.1/Project+.v3.2.1.Wii.Lite.zip".into(),
        files: "a6ad9dfc84164df3a53a63e28914ca0ae252b2a4c8f5f026bac8b34e755cb9fa".into(),
    }
}

/// The sha256 of a zip's names, sizes and CRCs: what is in it is what it was.
pub fn list_hash(entries: &[ZipEntry]) -> String {
    let mut lines: Vec<String> = entries.iter().filter(|e| !e.name.ends_with('/')).map(|e| format!("{}\t{}\t{:08x}\n", e.name, e.size, e.crc32)).collect();
    lines.sort();
    Sha256::digest(lines.concat()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Which of the four cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    /// With Brawl Online.
    pub online: bool,
    pub less_lag: bool,
}

const PLUGIN: &str = "Project+/pf/plugins/PPOnline.rel";
const PROFILE: &str = "Project+/pf/plugins/bo-player.bin";
const PLUGINS: &str = "Project+/pf/plugins/";
const CODES: &str = "Project+/RSBE01.GCT";

/// Folders of the release whose files are a start for the player's own: the Subspace saves (blank ones in the release)
/// and the settings of Project+'s launcher. One that is on the card is kept.
const KEPT: [&str; 2] = ["Project+/saves/", "Project+/launcher/"];

/// The zip on the website with Brawl Online's files for a Wii (tools/wii/release.py): `less_lag` is how the app's switch starts.
fn ours(website: &str, less_lag: bool) -> String {
    let stock = if less_lag { "" } else { "-Stock-Lag" };
    format!("{}/downloads/BrawlOnline-Wii{stock}.zip", website.trim_end_matches('/'))
}

/// Whether the plugin a card gets from the website knows of extra costume slots (ppo-skins' [`ConsoleCard`]): then it has
/// their file's name in it.
///
/// [`ConsoleCard`]: ppo_skins::library_setup::ConsoleCard
pub async fn knows_slots(website: &str, less_lag: bool, fetch: &dyn Fetch, signal: Option<&AbortSignal>) -> InstallResult<bool> {
    let zip = open_remote_zip(&ours(website, less_lag), OpenRemoteZip { fetch: Some(fetch), signal }).await?;
    let Some((_, entry)) = entries_of(&zip, false)?.into_iter().find(|(p, _)| p == PLUGIN) else { return Ok(false) };
    static LOOKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = LOOKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("brawl-online-wii-plugin-{}-{n}.rel", std::process::id()));
    let item = ExtractItem { entry, file: file.to_string_lossy().into_owned() };
    let got = download(&zip, &[item], fetch, signal, &mut |_, _| {}).await;
    let data = std::fs::read(&file);
    let _ = std::fs::remove_file(&file);
    got?;
    let name = WII_SLOTS.trim_start_matches("/Project+/pf/").as_bytes();
    Ok(data.map_err(io(&file))?.windows(name.len()).any(|w| w == name))
}

pub struct Make<'a> {
    pub release: &'a Release,
    /// What goes on a card without the room for `release`.
    pub lite: &'a Release,
    /// The website's address, for [`ours`].
    pub website: &'a str,
    pub fetch: &'a dyn Fetch,
    /// Project+'s card on this PC, if it is there.
    pub card: &'a Path,
    pub player: PlayerFiles,
    pub kind: Kind,
    /// user.json: the card is signed in as this account.
    pub user: Option<Value>,
    /// The card's root.
    pub to: &'a Path,
    pub signal: Option<&'a AbortSignal>,
    /// The card's free bytes, in a test.
    pub free_bytes: Option<&'a FreeBytes<'a>>,
    /// How much is done, 0 to 1.
    pub progress: &'a (dyn Fn(f64) + Send + Sync),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Made {
    /// Files written; the others were right.
    pub written: usize,
    /// Files of the release that were downloaded.
    pub downloaded: usize,
    pub signed_in: bool,
    /// The card had room for Wii Lite only.
    pub lite: bool,
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> InstallError + '_ {
    move |e| InstallError::new(format!("{}: {e}", path.display()))
}

/// The files of `zip`, by path on the card. `root`: they are all in one folder, which is left out.
fn entries_of(zip: &RemoteZip, root: bool) -> InstallResult<Vec<(String, ZipEntry)>> {
    let mut out = Vec::new();
    for e in zip.entries.iter().filter(|e| !e.name.ends_with('/')) {
        let path = if root { e.name.split_once('/').map_or("", |(_, p)| p) } else { &e.name };
        let safe = !path.is_empty() && path.split('/').all(|p| !p.is_empty() && p != "." && p != "..") && !path.contains(['\\', ':']);
        if !safe {
            return Err(InstallError::new(format!("{}: unexpected file {}", zip.url, e.name)));
        }
        out.push((path.to_owned(), e.clone()));
    }
    Ok(out)
}

/// The file at `path` of the card `to`, in this system's own spelling throughout.
fn on(to: &Path, path: &str) -> PathBuf {
    path.split('/').fold(to.to_owned(), |at, part| at.join(part))
}

fn is(file: &Path, size: u64, crc: u32) -> bool {
    let same_size = ppo_common::fs_stat::metadata(file).is_ok_and(|m| m.is_file() && m.len() == size);
    same_size && std::fs::read(file).is_ok_and(|data| crc32fast::hash(&data) == crc)
}

fn write(file: &Path, data: &[u8]) -> InstallResult<()> {
    if let Some(dir) = file.parent() {
        ppo_common::fs_stat::create_dir_all(dir).map_err(io(dir))?;
    }
    // (Under another name first: a card pulled out half way has no half file under the right one.)
    let part = file.with_file_name(format!("{}.part", file.file_name().unwrap_or_default().to_string_lossy()));
    std::fs::write(&part, data).and_then(|()| std::fs::rename(&part, file)).map_err(io(file))
}

/// Deletes `file`, if it is there.
fn remove(file: &Path) -> InstallResult<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(file)(e)),
        _ => Ok(()),
    }
}

/// The game finds its plugins with a search that passes over files without the archive flag. A file that is right but
/// was unpacked from a zip by Windows can lack it: written anew, it has it. (Other systems set it on all they write, and
/// don't show it.)
fn findable(file: &Path) -> InstallResult<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const ARCHIVE: u32 = 0x20;
        if ppo_common::fs_stat::metadata(file).is_ok_and(|m| m.is_file() && m.file_attributes() & ARCHIVE == 0) {
            write(file, &std::fs::read(file).map_err(io(file))?)?;
        }
    }
    let _ = file;
    Ok(())
}

/// Other mods' plugins in the card's plugin folder go to its folder "Old", where the game doesn't look: it loads every
/// one beside ours, and some crash it that way (Training Mode's). `ours`: the ones that belong there. Returns the names.
fn move_other_plugins(to: &Path, ours: &[PathBuf]) -> InstallResult<Vec<String>> {
    let dir = on(to, PLUGINS.trim_end_matches('/'));
    let old = dir.join("Old");
    let Ok(entries) = std::fs::read_dir(&dir) else { return Ok(Vec::new()) };
    let mut moved = Vec::new();
    for entry in entries {
        let file = entry.map_err(io(&dir))?.path();
        let Some(name) = file.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        let known = ours.iter().any(|o| o.file_name().is_some_and(|o| o.to_string_lossy().eq_ignore_ascii_case(&name)));
        // (macOS keeps notes of its own as "._<name>".)
        if known || name.starts_with('.') || !name.to_ascii_lowercase().ends_with(".rel") || !file.is_file() {
            continue;
        }
        std::fs::create_dir_all(&old).map_err(io(&old))?;
        // (One of that name from an earlier time stays.)
        let stem = &name[..name.len() - ".rel".len()];
        let names = std::iter::once(name.clone()).chain((2..).map(|n| format!("{stem} ({n}).rel")));
        let free = names.map(|n| old.join(n)).find(|at| !at.exists()).expect("names don't end");
        std::fs::rename(&file, &free).map_err(io(&file))?;
        moved.push(name);
    }
    if !moved.is_empty() {
        write(&old.join("README.txt"), b"Moved to make room for BrawlOnline's In-Game plugin\r\n")?;
        moved.sort();
        LOG.warn(format!("other plugins moved to {}: {moved:?}", old.display()));
    }
    Ok(moved)
}

/// The player's files by lowercase path, in the card's own spelling of folders and names: a PC may tell cases apart.
fn players(player: PlayerFiles, release: &[(String, ZipEntry)]) -> BTreeMap<String, (String, Source)> {
    let mut known: BTreeMap<String, &str> = BTreeMap::new();
    for (path, _) in release {
        for (at, _) in path.match_indices('/').chain([(path.len(), "")]) {
            known.insert(path[..at].to_lowercase(), &path[..at]);
        }
    }
    let spelled = |path: &str| {
        let path = path.trim_start_matches('/');
        let ends = path.match_indices('/').map(|(i, _)| i).chain([path.len()]).rev();
        for at in ends {
            if let Some(have) = known.get(&path[..at].to_lowercase()) {
                return format!("{have}{}", &path[at..]);
            }
        }
        path.to_owned()
    };
    let files = player.files.into_iter().map(|f| (f.path, Source::Data(f.data)));
    let hosted = player.hosted.into_iter().map(|f| (f.path, Source::Host(f.host)));
    let mut out = BTreeMap::new();
    for (path, source) in hosted.chain(files) {
        let path = spelled(&path);
        out.insert(path.to_lowercase(), (path, source));
    }
    out
}

enum Source {
    Data(Vec<u8>),
    Host(PathBuf),
}

impl Source {
    fn size(&self) -> u64 {
        match self {
            Source::Data(data) => data.len() as u64,
            Source::Host(host) => ppo_common::fs_stat::metadata(host).map_or(0, |m| m.len()),
        }
    }
}

/// The player's own save or settings file is at `path` of the card `to`. (Not an empty one: that is a write cut short.)
fn kept(to: &Path, path: &str) -> bool {
    KEPT.iter().any(|k| path.starts_with(k)) && ppo_common::fs_stat::metadata(on(to, path)).is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// Makes the card. Every file of the release ends up right, but for the [`KEPT`] ones, or this fails.
pub async fn make(m: Make<'_>) -> InstallResult<Made> {
    let (mut zip, mut release) = open_release(m.release, m.fetch, m.signal).await?;
    let plugins: Vec<PathBuf> = release.iter().map(|(p, _)| p.as_str()).filter(|p| p.starts_with(PLUGINS)).chain([PLUGIN]).map(|p| on(m.to, p)).collect();
    let ours = match m.kind.online {
        true => {
            let zip = open_remote_zip(&ours(m.website, m.kind.less_lag), OpenRemoteZip { fetch: Some(m.fetch), signal: m.signal }).await?;
            let files = entries_of(&zip, false)?;
            Some((zip, files))
        }
        false => None,
    };
    let own = players(m.player, &release);
    release.retain(|(p, _)| !own.contains_key(&p.to_lowercase()));
    let own_paths: std::collections::BTreeSet<String> = own.keys().cloned().collect();
    let own: Vec<(String, u64, Source)> = own.into_values().map(|(path, source)| (path, source.size(), source)).collect();
    // (What a card's files take, not what is in them.)
    let taken = |size: u64| size.next_multiple_of(CLUSTER);
    let needed = |release: &[(String, ZipEntry)]| -> u64 {
        let here = |path: &str| ppo_common::fs_stat::metadata(on(m.to, path)).map_or(0, |m| m.len());
        let ours = ours.iter().flat_map(|(_, files)| files);
        let files = release.iter().chain(ours).map(|(p, e)| (p, e.size));
        files.chain(own.iter().map(|(p, size, _)| (p, *size))).map(|(p, n)| taken(n).saturating_sub(taken(here(p)))).sum()
    };
    ppo_common::fs_stat::create_dir_all(m.to).map_err(io(m.to))?;
    let to = m.to.to_string_lossy();
    let free = match m.free_bytes {
        Some(free_bytes) => free_bytes(&to).await,
        None => free_disk_bytes(&to).await,
    };
    let mut made = Made::default();
    if ensure_room(m.to, needed(&release), free).is_err() {
        (zip, release) = open_release(m.lite, m.fetch, m.signal).await?;
        release.retain(|(p, _)| !own_paths.contains(&p.to_lowercase()));
        ensure_room(m.to, needed(&release), free)?;
        made.lite = true;
    }

    // (All that goes on the card: the release's files, the player's own and Brawl Online's.)
    let ours_size: u64 = ours.iter().flat_map(|(_, files)| files).map(|(_, e)| e.size).sum();
    let total = (release.iter().map(|(_, e)| e.size).sum::<u64>() + own.iter().map(|(_, size, _)| size).sum::<u64>() + ours_size).max(1) as f64;
    let mut done = 0u64;
    let mut missing: Vec<ExtractItem> = Vec::new();
    // (The player's card is read by one thread at a time; each file off the async threads.)
    let card = m.card.to_owned();
    let mut image = blocking(move || Ok(FatImage::open(&card).ok())).await?;
    for (path, entry) in release {
        throw_if_aborted(m.signal)?;
        let file = on(m.to, &path);
        done += entry.size;
        if kept(m.to, &path) {
            continue;
        }
        let (size, crc) = (entry.size, entry.crc32);
        let (back, got) = blocking(move || {
            if is(&file, size, crc) {
                return Ok((image, Got::Right));
            }
            let from = format!("/{path}");
            let data = image.as_mut().and_then(|i| i.read_file(&from).ok());
            match data.filter(|d| d.len() as u64 == size && crc32fast::hash(d) == crc) {
                Some(data) => write(&file, &data).map(|()| (image, Got::Written)),
                None => Ok((image, Got::Missing(file.to_string_lossy().into_owned()))),
            }
        })
        .await?;
        image = back;
        match got {
            Got::Right => {}
            Got::Written => made.written += 1,
            Got::Missing(file) => {
                done -= entry.size;
                missing.push(ExtractItem { entry, file });
            }
        }
        (m.progress)(done as f64 / total);
    }
    drop(image);
    LOG.info(format!("{} files written, {} to download", made.written, missing.len()));

    made.downloaded = missing.len();
    made.written += missing.len();
    let left: u64 = missing.iter().map(|i| i.entry.size).sum();
    let mut tell = |now: u64, of: u64| (m.progress)((done as f64 + left as f64 * now as f64 / of.max(1) as f64) / total);
    download(&zip, &missing, m.fetch, m.signal, &mut tell).await?;

    done += left;

    for (path, size, source) in own {
        throw_if_aborted(m.signal)?;
        let file = on(m.to, &path);
        let written = blocking(move || {
            let data = match source {
                Source::Data(data) => data,
                Source::Host(host) => std::fs::read(&host).map_err(io(&host))?,
            };
            if is(&file, data.len() as u64, crc32fast::hash(&data)) {
                return Ok(false);
            }
            write(&file, &data).map(|()| true)
        })
        .await?;
        made.written += usize::from(written);
        done += size;
        (m.progress)(done as f64 / total);
    }
    throw_if_aborted(m.signal)?;
    // (The slots of a card made before are gone with the lists above.)
    let slots = WII_SLOTS.trim_start_matches('/');
    if !own_paths.contains(&slots.to_lowercase()) {
        remove(&on(m.to, slots))?;
    }

    match ours {
        Some((zip, files)) => {
            move_other_plugins(m.to, &plugins)?;
            let items: Vec<ExtractItem> = files.into_iter().map(|(p, entry)| ExtractItem { entry, file: on(m.to, &p).to_string_lossy().into_owned() }).collect();
            let mut tell = |now: u64, of: u64| (m.progress)((done as f64 + ours_size as f64 * now as f64 / of.max(1) as f64) / total);
            download(&zip, &items, m.fetch, m.signal, &mut tell).await?;
            let game = profile::game_key(m.to).map_err(InstallError::new)?;
            if let Some(account) = m.user.as_ref().and_then(|u| profile::encode(u, &game)) {
                write(&on(m.to, PROFILE), &account)?;
                made.signed_in = true;
            }
        }
        None => {
            // (Project+ loads whatever is in this folder: a card that had Brawl Online would keep it.)
            remove(&on(m.to, PLUGIN))?;
            if m.kind.less_lag {
                let file = on(m.to, CODES);
                let mut stock = Vec::new();
                std::fs::File::open(&file).and_then(|mut f| f.read_to_end(&mut stock)).map_err(io(&file))?;
                write(&file, &lag_codes::add_to(&stock).map_err(InstallError::new)?)?;
            }
        }
    }
    plugins.iter().try_for_each(|file| findable(file))?;
    (m.progress)(1.0);
    Ok(made)
}

/// What FAT gives a file on a 2 GB card is a multiple of this.
const CLUSTER: u64 = 32 * 1024;

/// Left free: for the folders, a file being replaced (it is there twice for a moment), saves and the first replays.
const MARGIN: u64 = 16 << 20;

async fn open_release(release: &Release, fetch: &dyn Fetch, signal: Option<&AbortSignal>) -> InstallResult<(RemoteZip, Vec<(String, ZipEntry)>)> {
    let zip = open_remote_zip(&release.url, OpenRemoteZip { fetch: Some(fetch), signal }).await?;
    if list_hash(&zip.entries) != release.files {
        return Err(InstallError::new("Project+'s download for the Wii has changed. A launcher update is needed."));
    }
    let files = entries_of(&zip, true)?;
    Ok((zip, files))
}

/// Tries in a row that got no further before a download is given up.
const TRIES: u32 = 4;
const WAIT: std::time::Duration = std::time::Duration::from_millis(if cfg!(test) { 1 } else { 1000 });

/// [`extract_remote_entries`], which continues after the files that are there, until all are: GitHub ends a connection
/// now and then, and Wii Lite's songs are 0.7 GB.
async fn download(zip: &RemoteZip, items: &[ExtractItem], fetch: &dyn Fetch, signal: Option<&AbortSignal>, tell: &mut (dyn FnMut(u64, u64) + Send)) -> InstallResult<()> {
    let (mut best, mut tries) = (0, 0);
    loop {
        let before = best;
        let mut on_progress = |now: u64, of: u64| {
            if now > best {
                best = now;
                tell(now, of);
            }
        };
        let result = extract_remote_entries(zip, items, ExtractRemoteEntries { fetch: Some(fetch), signal, on_progress: Some(&mut on_progress) }).await;
        let Err(err) = result else { return Ok(()) };
        throw_if_aborted(signal)?;
        tries = if best > before { 1 } else { tries + 1 };
        if tries >= TRIES || err.is_disk_space_error() {
            return Err(err);
        }
        LOG.warn(format!("{}: {}; going on", zip.url, err.message));
        tokio::time::sleep(WAIT * tries).await;
    }
}

/// (Not [`ppo_common::disk_space::disk_space_message`]: its "move your Brawl Online folder" makes no room on a card.)
fn ensure_room(to: &Path, needed: u64, free: Option<f64>) -> InstallResult<()> {
    let need = (needed + MARGIN) as f64;
    match free {
        Some(free) if needed > 0 && free < need => Err(disk_space_error(format!(
            "Not enough disk space on {} for the Wii SD card: {} needed, {} free.",
            disk_place(&to.to_string_lossy(), Platform::current()),
            format_bytes(need),
            format_bytes(free)
        ))),
        _ => Ok(()),
    }
}

enum Got {
    Right,
    Written,
    Missing(String),
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> InstallResult<T> + Send + 'static) -> InstallResult<T> {
    tokio::task::spawn_blocking(work).await.map_err(|e| InstallError::new(e.to_string()))?
}

/// Where the card goes in the folder the player picked: a drive's root or a card's as it is, else a folder of its own.
pub fn root_in(picked: &Path) -> PathBuf {
    if picked.parent().is_none() || ppo_common::fs_stat::exists(picked.join("Project+")) || picked.file_name().is_some_and(|n| n == FOLDER) {
        return picked.to_owned();
    }
    picked.join(FOLDER)
}

const FOLDER: &str = "Project+ Wii SD";

/// The format of the card `picked` when a Wii can't read it: it takes FAT32 (and FAT, on small cards), and cards over
/// 32 GB are sold as exFAT. A folder of the PC's own disk is fine, to copy from.
pub fn wrong_format(picked: &Path) -> Option<String> {
    is_wrong(ppo_dolphin_install::disk_space::disk_format(picked)?, cfg!(windows) && picked.parent().is_none())
}

fn is_wrong(format: String, drive: bool) -> Option<String> {
    if format.eq_ignore_ascii_case("exfat") {
        return Some("exFAT".into());
    }
    (drive && !format.to_ascii_uppercase().starts_with("FAT")).then_some(format)
}

#[cfg(test)]
mod tests;
