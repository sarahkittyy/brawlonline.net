//! pplus_release.test.ts, and pplus_builds.test.ts's describe("setAsideProjectPlusCard").

use crate::http::Server;
use crate::support::{exists, join, names, read, read_text, size, write, write_on_card, Logs, TempDir};
use crate::zip::deflate_raw;
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern, EmptyFat32};
use ppo_common::disk_space::format_bytes;
use ppo_dolphin_base::node_path;
use ppo_dolphin_install::disk_space::DISK_SPACE_MARGIN;
use ppo_dolphin_install::pplus_release::*;
use ppo_dolphin_install::remote_zip::crc32;
use ppo_dolphin_install::sd_card::sha256;
use ppo_dolphin_install::{BoxFuture, InstallError, InstallResult};
use std::sync::{Arc, Mutex};

// ---- a minimal zip writer (deflate, CRC-32), so the tests need no real P+ release ----------

pub fn make_zip(files: &[(&str, Vec<u8>)], bad_crc_for: Option<&str>) -> Vec<u8> {
    let mut locals: Vec<u8> = Vec::new();
    let mut centrals: Vec<u8> = Vec::new();
    for (name, data) in files {
        let offset = locals.len() as u32;
        let comp = deflate_raw(data);
        let mut crc = crc32(data, 0);
        if bad_crc_for == Some(*name) {
            crc ^= 1;
        }
        let mut local = vec![0u8; 30];
        local[0..4].copy_from_slice(&0x0403_4b50u32.to_le_bytes());
        local[4..6].copy_from_slice(&20u16.to_le_bytes());
        local[6..8].copy_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
        local[8..10].copy_from_slice(&8u16.to_le_bytes()); // deflate
        local[14..18].copy_from_slice(&crc.to_le_bytes());
        local[18..22].copy_from_slice(&(comp.len() as u32).to_le_bytes());
        local[22..26].copy_from_slice(&(data.len() as u32).to_le_bytes());
        local[26..28].copy_from_slice(&(name.len() as u16).to_le_bytes());
        locals.extend_from_slice(&local);
        locals.extend_from_slice(name.as_bytes());
        locals.extend_from_slice(&comp);
        let mut central = vec![0u8; 46];
        central[0..4].copy_from_slice(&0x0201_4b50u32.to_le_bytes());
        central[4..6].copy_from_slice(&20u16.to_le_bytes());
        central[6..8].copy_from_slice(&20u16.to_le_bytes());
        central[8..10].copy_from_slice(&0x0800u16.to_le_bytes());
        central[10..12].copy_from_slice(&8u16.to_le_bytes());
        central[16..20].copy_from_slice(&crc.to_le_bytes());
        central[20..24].copy_from_slice(&(comp.len() as u32).to_le_bytes());
        central[24..28].copy_from_slice(&(data.len() as u32).to_le_bytes());
        central[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
        central[42..46].copy_from_slice(&offset.to_le_bytes());
        centrals.extend_from_slice(&central);
        centrals.extend_from_slice(name.as_bytes());
    }
    let offset = locals.len() as u32;
    let mut end = vec![0u8; 22];
    end[0..4].copy_from_slice(&0x0605_4b50u32.to_le_bytes());
    end[8..10].copy_from_slice(&(files.len() as u16).to_le_bytes());
    end[10..12].copy_from_slice(&(files.len() as u16).to_le_bytes());
    end[12..16].copy_from_slice(&(centrals.len() as u32).to_le_bytes());
    end[16..20].copy_from_slice(&offset.to_le_bytes());
    locals.extend_from_slice(&centrals);
    locals.extend_from_slice(&end);
    locals
}

pub fn filled(size: usize, seed: usize) -> Vec<u8> {
    (0..size).map(|i| ((i * 31 + seed * 7 + (i >> 8)) & 0xff) as u8).collect()
}

fn sd_data() -> Vec<u8> {
    filled(300_000, 1)
}
fn netplay_dol() -> Vec<u8> {
    filled(4_000, 2)
}
fn offline_dol() -> Vec<u8> {
    filled(4_100, 3)
}
fn save_tmd() -> Vec<u8> {
    filled(520, 4)
}
fn save_data() -> Vec<u8> {
    filled(9_000, 5)
}
const EXTRACT_TOTAL: u64 = 300_000 + 4_000 + 4_100 + 520 + 9_000;

pub fn release_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("Dolphin.exe", filled(1000, 9)),
        ("Sys/NetplaySave/title/00010000/52534245/content/title.tmd", save_tmd()),
        ("Sys/NetplaySave/title/00010000/52534245/data/advsv0.bin", save_data()),
        ("user/Launcher/Project+ Netplay Launcher.dol", netplay_dol()),
        ("user/Launcher/Project+ Netplay Launcher.png", filled(100, 6)),
        ("user/Launcher/Project+ Offline Launcher.dol", offline_dol()),
        ("user/Load/Textures/RSBE01/tex.png", filled(100, 7)),
        ("user/Wii/sd.raw", sd_data()),
    ]
}

/// The `beforeEach`: a case's folders and its own server.
pub struct Case {
    /// (Held: the folders go when the case does.)
    #[allow(dead_code)]
    pub dir: TempDir,
    pub server: Server,
    pub target: PPlusTarget,
    /// The downloads' way to the server (`Server::download`).
    download: Box<Downloader<'static>>,
}

impl Case {
    pub async fn new() -> Option<Case> {
        let server = Server::start().await?;
        let dir = TempDir::new("pplus-release-");
        let target = PPlusTarget::new(
            dir.join(&["netplay", "User"]),
            dir.join(&["netplay", "pplus"]),
            dir.join(&["netplay", "pplus", "downloads"]),
        );
        let download = server.download();
        Some(Case { dir, server, target, download })
    }

    /// The tests' `serve(zip, name)`.
    pub fn serve_as(&self, zip: &[u8], name: &str) -> PPlusRelease {
        self.server.state.lock().unwrap().served.insert(format!("/{name}"), zip.to_vec());
        PPlusRelease { version: "v9.9.9".to_owned(), url: format!("{}/{name}", self.server.base_url), size: zip.len() as u64, sha256: sha256(zip), unpacked_size: None }
    }

    pub fn serve(&self, zip: &[u8]) -> PPlusRelease {
        self.serve_as(zip, "p.zip")
    }

    /// `installProjectPlusFiles`' options with the case's target and its downloads to the case's server.
    pub fn files(&self) -> InstallProjectPlusFiles<'_> {
        InstallProjectPlusFiles { download_file: Some(&*self.download), ..InstallProjectPlusFiles::new(&self.target) }
    }

    pub async fn install(&self, release: &PPlusRelease) -> InstallResult<PPlusInstallResult> {
        install_project_plus_files(InstallProjectPlusFiles { release: Some(release), ..self.files() }).await
    }

    async fn install_with(&self, release: &PPlusRelease, download_options: PPlusDownloadOptions) -> InstallResult<PPlusInstallResult> {
        install_project_plus_files(InstallProjectPlusFiles { release: Some(release), download_options, ..self.files() }).await
    }

    fn sd(&self) -> String {
        join(&[&self.target.user_folder, "Wii", "sd.raw"])
    }

    fn zip_path(&self, release: &PPlusRelease) -> String {
        join(&[&self.target.download_dir, &format!("pplus-{}.zip", release.version)])
    }

    fn part_of(&self, release: &PPlusRelease) -> String {
        format!("{}.part", self.zip_path(release))
    }
}

fn matches(text: &str, pattern: &str) -> bool {
    regex::Regex::new(pattern).unwrap().is_match(text)
}

// describe("the pinned P+ release")

#[test]
fn is_pplus_official_github_release_asset_with_a_sha256() {
    let release = pplus_release();
    assert!(release.url.starts_with("https://github.com/Project-Plus-Development-Team/Project-Plus-Dolphin/releases/download/"));
    assert!(matches(&release.sha256, "^[0-9a-f]{64}$"));
    assert!(release.size > 0);
}

// describe("installProjectPlusFiles")

#[tokio::test]
async fn downloads_verifies_and_extracts_only_the_files_we_use() {
    let Some(c) = Case::new().await else { return };
    let release = c.serve(&make_zip(&release_files(), None));
    let progress: Arc<Mutex<Vec<PPlusProgress>>> = Arc::default();
    let seen = progress.clone();
    let mut on_progress = move |p: PPlusProgress| seen.lock().unwrap().push(p);
    let logs = Logs::default();
    let log = logs.sink();

    let result = install_project_plus_files(InstallProjectPlusFiles {
        release: Some(&release),
        on_progress: Some(&mut on_progress),
        log: Some(&log),
        ..c.files()
    })
    .await
    .unwrap();

    assert_eq!(result, PPlusInstallResult::Installed);
    assert_eq!(result.as_str(), "installed");
    let user = &c.target.user_folder;
    assert!(read(&c.sd()) == sd_data());
    assert!(read(&join(&[user, "Launcher", "Project+ Netplay Launcher.dol"])) == netplay_dol());
    assert!(read(&join(&[user, "Launcher", "Project+ Offline Launcher.dol"])) == offline_dol());
    let save = join(&[&c.target.store_dir, "NetplaySave", "title", "00010000", "52534245"]);
    assert!(read(&join(&[&save, "content", "title.tmd"])) == save_tmd());
    assert!(read(&join(&[&save, "data", "advsv0.bin"])) == save_data());
    // Nothing else from the release: no textures, no PNGs, no Dolphin.
    assert!(!exists(&join(&[user, "Load"])));
    assert!(!exists(&join(&[user, "Launcher", "Project+ Netplay Launcher.png"])));
    assert_eq!(names(user), ["Launcher", "Wii"]);
    // The download is deleted after extraction; the marker records the release.
    assert_eq!(names(&c.target.download_dir), Vec::<String>::new());
    let marker = read_marker(&c.target.store_dir).await.unwrap();
    assert_eq!((marker.version.as_str(), &marker.sha256), ("v9.9.9", &release.sha256));

    let progress = progress.lock().unwrap().clone();
    let of = |phase: PPlusPhase| progress.iter().copied().filter(|p| p.phase == phase).collect::<Vec<_>>();
    let downloads = of(PPlusPhase::Download);
    assert!(!downloads.is_empty());
    assert_eq!(downloads[downloads.len() - 1], PPlusProgress { phase: PPlusPhase::Download, current: release.size, total: release.size as f64 });
    let extracts = of(PPlusPhase::Extract);
    assert_eq!(extracts[extracts.len() - 1], PPlusProgress { phase: PPlusPhase::Extract, current: EXTRACT_TOTAL, total: EXTRACT_TOTAL as f64 });
    // The check of the download (sha256 over the whole zip) reports progress too.
    let verifies = of(PPlusPhase::Verify);
    assert_eq!(verifies[0], PPlusProgress { phase: PPlusPhase::Verify, current: 0, total: release.size as f64 });
    assert_eq!(verifies[verifies.len() - 1], PPlusProgress { phase: PPlusPhase::Verify, current: release.size, total: release.size as f64 });
    // Phases come in order, each one monotonic and never past its total.
    let mut order: Vec<PPlusPhase> = Vec::new();
    for p in &progress {
        if order.last() != Some(&p.phase) {
            order.push(p.phase);
        }
    }
    assert_eq!(order, [PPlusPhase::Download, PPlusPhase::Verify, PPlusPhase::Extract]);
    for phase in order {
        let values = of(phase);
        for (i, p) in values.iter().enumerate() {
            assert!(p.current as f64 <= p.total);
            if i > 0 {
                assert!(p.current >= values[i - 1].current);
            }
        }
    }
    assert_eq!(missing_project_plus_files(&c.target, Some(&release)).await, Vec::<String>::new());
}

#[tokio::test]
async fn does_nothing_when_the_files_are_in_place() {
    let Some(c) = Case::new().await else { return };
    let release = c.serve(&make_zip(&release_files(), None));
    c.install(&release).await.unwrap();
    c.server.clear();
    assert_eq!(c.install(&release).await.unwrap(), PPlusInstallResult::Present);
    assert_eq!(c.server.requests(), Vec::<String>::new());
}

#[tokio::test]
async fn refuses_a_download_whose_sha256_differs_and_extracts_nothing() {
    let Some(c) = Case::new().await else { return };
    let release = PPlusRelease { sha256: "0".repeat(64), ..c.serve_as(&make_zip(&release_files(), None), "tampered.zip") };
    let err = c.install(&release).await.unwrap_err();
    assert!(matches(&err.message, r"corrupt \(sha256 [0-9a-f]{64}, expected 0{64}\)"), "{}", err.message);
    assert!(!exists(&c.target.user_folder));
    assert!(!exists(&join(&[&c.target.store_dir, "NetplaySave"])));
    assert_eq!(names(&c.target.download_dir), Vec::<String>::new());
    assert_eq!(read_marker(&c.target.store_dir).await, None);
}

#[tokio::test]
async fn refuses_a_download_of_the_wrong_size() {
    let Some(c) = Case::new().await else { return };
    let zip = make_zip(&release_files(), None);
    let release = PPlusRelease { size: zip.len() as u64 + 1, ..c.serve_as(&zip, "short.zip") };
    let err = c.install(&release).await.unwrap_err();
    assert!(matches(&err.message, r"expected \d+"), "{}", err.message);
    assert!(!exists(&c.target.user_folder));
}

#[tokio::test]
async fn fails_on_an_http_error() {
    let Some(c) = Case::new().await else { return };
    let release = PPlusRelease { url: format!("{}/missing.zip", c.server.base_url), ..c.serve(&make_zip(&release_files(), None)) };
    let err = c.install(&release).await.unwrap_err();
    assert!(err.message.contains("HTTP 404"), "{}", err.message);
    assert!(!exists(&c.target.user_folder));
    // Nothing was received, so it is not tried again.
    assert_eq!(c.server.requests(), ["/missing.zip"]);
}

#[tokio::test]
async fn fails_when_the_release_lacks_a_file_we_need() {
    let Some(c) = Case::new().await else { return };
    let files: Vec<_> = release_files().into_iter().filter(|(name, _)| *name != "user/Launcher/Project+ Offline Launcher.dol").collect();
    let release = c.serve(&make_zip(&files, None));
    let err = c.install(&release).await.unwrap_err();
    assert!(err.message.contains("has no user/Launcher/Project+ Offline"), "{}", err.message);
    assert!(!exists(&c.sd()));
}

#[tokio::test]
async fn fails_on_a_corrupt_entry_crc_and_leaves_no_partial_file() {
    let Some(c) = Case::new().await else { return };
    // The zip's sha256 is pinned to the bad zip, so only the per-entry CRC check can catch it.
    let release = c.serve(&make_zip(&release_files(), Some("user/Wii/sd.raw")));
    assert!(c.install(&release).await.is_err());
    assert!(!exists(&c.sd()));
    assert!(!exists(&format!("{}.partial", c.sd())));
}

#[tokio::test]
async fn never_overwrites_the_users_sd_card_and_only_adds_what_is_missing() {
    let Some(c) = Case::new().await else { return };
    let mine = filled(1234, 42);
    write(&c.sd(), &mine);
    let release = c.serve(&make_zip(&release_files(), None));

    assert_eq!(
        missing_project_plus_files(&c.target, Some(&release)).await,
        ["Launcher/Project+ Netplay Launcher.dol", "Launcher/Project+ Offline Launcher.dol", "NetplaySave"]
    );
    c.install(&release).await.unwrap();
    assert!(read(&c.sd()) == mine);
    assert!(read(&join(&[&c.target.user_folder, "Launcher", "Project+ Netplay Launcher.dol"])) == netplay_dol());
}

#[tokio::test]
async fn replaces_a_blank_sd_card_dolphin_made_before_the_release_came_bug_report_157() {
    let Some(c) = Case::new().await else { return };
    // Dolphin's own card (SDCardUtil.cpp): an empty FAT32 volume at <User>/Wii/sd.raw.
    let sd = c.sd();
    std::fs::create_dir_all(node_path::dirname(&sd)).unwrap();
    make_empty_fat32_image(&sd, EmptyFat32::default()).unwrap();
    assert_eq!(not_project_plus_card(&sd).await, Some(NotProjectPlus::Blank));
    let release = c.serve(&make_zip(&release_files(), None));

    assert!(missing_project_plus_files(&c.target, Some(&release)).await.contains(&"Wii/sd.raw (not a Project+ card)".to_owned()));
    c.install(&release).await.unwrap();
    assert!(read(&sd) == sd_data());
    assert_eq!(names(&node_path::dirname(&sd)), ["sd.raw"]);
}

#[tokio::test]
async fn keeps_a_card_with_files_of_its_own_but_no_project_plus_next_to_the_releases() {
    let Some(c) = Case::new().await else { return };
    let sd = c.sd();
    std::fs::create_dir_all(node_path::dirname(&sd)).unwrap();
    make_empty_fat32_image(&sd, EmptyFat32::default()).unwrap();
    write_on_card(&sd, "/private/wii/app/RSBE/st/st_001.bin", &filled(700, 8));
    let theirs = sha256_file(&sd, None).await.unwrap();
    assert_eq!(not_project_plus_card(&sd).await, Some(NotProjectPlus::Other));
    let release = c.serve(&make_zip(&release_files(), None));

    c.install(&release).await.unwrap();
    assert!(read(&sd) == sd_data());
    assert_eq!(sha256_file(&join(&[&node_path::dirname(&sd), "sd (not Project+).raw"]), None).await.unwrap(), theirs);
}

#[tokio::test]
async fn takes_a_fat_card_with_a_project_plus_folder_for_project_pluss() {
    let Some(c) = Case::new().await else { return };
    let sd = c.sd();
    std::fs::create_dir_all(node_path::dirname(&sd)).unwrap();
    make_empty_fat32_image(&sd, EmptyFat32::default()).unwrap();
    write_on_card(&sd, "/Project+/info.xml", b"<version>3.2</version>");
    let mine = sha256_file(&sd, None).await.unwrap();
    assert_eq!(not_project_plus_card(&sd).await, None);
    let release = c.serve(&make_zip(&release_files(), None));

    assert!(!missing_project_plus_files(&c.target, Some(&release)).await.iter().any(|m| m.contains("sd.raw")));
    c.install(&release).await.unwrap();
    assert_eq!(sha256_file(&sd, None).await.unwrap(), mine);
}

#[tokio::test]
async fn reuses_a_verified_download_left_by_an_interrupted_extraction() {
    let Some(c) = Case::new().await else { return };
    let zip = make_zip(&release_files(), None);
    let release = c.serve(&zip);
    write(&c.zip_path(&release), &zip);
    let phases: Arc<Mutex<Vec<&'static str>>> = Arc::default();
    let seen = phases.clone();
    let mut on_progress = move |p: PPlusProgress| {
        let mut seen = seen.lock().unwrap();
        if !seen.contains(&p.phase.as_str()) {
            seen.push(p.phase.as_str());
        }
    };
    install_project_plus_files(InstallProjectPlusFiles { release: Some(&release), on_progress: Some(&mut on_progress), ..c.files() })
        .await
        .unwrap();
    assert_eq!(c.server.requests(), Vec::<String>::new());
    // The kept zip is checked again (with progress) before it is used; nothing is downloaded.
    assert_eq!(*phases.lock().unwrap(), ["verify", "extract"]);
    assert!(read(&c.sd()) == sd_data());
}

#[tokio::test]
async fn downloads_again_when_a_left_over_download_does_not_verify() {
    let Some(c) = Case::new().await else { return };
    let zip = make_zip(&release_files(), None);
    let release = c.serve(&zip);
    write(&c.zip_path(&release), &zip[..100]);
    c.install(&release).await.unwrap();
    assert_eq!(c.server.requests(), ["/p.zip"]);
}

#[tokio::test]
async fn refuses_before_downloading_when_the_disk_lacks_room_for_the_download_and_its_files() {
    let Some(c) = Case::new().await else { return };
    let release = PPlusRelease { unpacked_size: Some(3_000_000_000), ..c.serve(&make_zip(&release_files(), None)) };
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = asked.clone();
    let free_bytes = move |dir: &str| -> BoxFuture<'static, Option<f64>> {
        seen.lock().unwrap().push(dir.to_owned());
        Box::pin(async { Some(3e9) })
    };
    let err = install_project_plus_files(InstallProjectPlusFiles { release: Some(&release), free_bytes: Some(&free_bytes), ..c.files() })
        .await
        .unwrap_err();
    assert!(err.is_disk_space_error());
    // The rest of the download + the unpacked files + the margin.
    let needed = format!("{} needed, 3.0 GB free", format_bytes(release.size as f64 + 3e9 + DISK_SPACE_MARGIN));
    assert!(err.message.contains(&needed), "{}", err.message);
    assert_eq!(*asked.lock().unwrap(), [c.target.download_dir.clone()]);
    assert_eq!(c.server.requests(), Vec::<String>::new());
}

#[tokio::test]
async fn checks_the_unpacked_files_exact_size_before_extracting_a_kept_download() {
    let Some(c) = Case::new().await else { return };
    let zip = make_zip(&release_files(), None);
    let release = c.serve(&zip);
    write(&c.zip_path(&release), &zip);
    let free_bytes = |_dir: &str| -> BoxFuture<'static, Option<f64>> { Box::pin(async { Some(1000.0) }) };
    let err = install_project_plus_files(InstallProjectPlusFiles { release: Some(&release), free_bytes: Some(&free_bytes), ..c.files() })
        .await
        .unwrap_err();
    assert!(err.is_disk_space_error());
    let needed = format!("{} needed, 1 KB free", format_bytes(EXTRACT_TOTAL as f64 + DISK_SPACE_MARGIN));
    assert!(err.message.contains(&needed), "{}", err.message);
    assert!(!exists(&c.sd()));
    // The verified download stays for the next try.
    assert!(exists(&c.zip_path(&release)));
}

// describe("installProjectPlusFiles after an interrupted download")

const FAST: PPlusDownloadOptions = PPlusDownloadOptions { attempts: None, retry_delay_ms: Some(0.0), overlap_bytes: Some(0) };

// Incompressible, so the zip is large enough to break off in (the other entries deflate to a few KB).
fn big_zip() -> Vec<u8> {
    let files: Vec<_> = release_files().into_iter().map(|(name, data)| if name == "Dolphin.exe" { (name, pattern(200_000, 31)) } else { (name, data) }).collect();
    make_zip(&files, None)
}

#[tokio::test]
async fn continues_the_part_a_crashed_launcher_left() {
    let Some(c) = Case::new().await else { return };
    let zip = big_zip();
    let release = c.serve(&zip);
    write(&c.part_of(&release), &zip[..100_000]);
    let progress: Arc<Mutex<Vec<PPlusProgress>>> = Arc::default();
    let seen = progress.clone();
    let mut on_progress = move |p: PPlusProgress| seen.lock().unwrap().push(p);
    let logs = Logs::default();
    let log = logs.sink();

    install_project_plus_files(InstallProjectPlusFiles {
        release: Some(&release),
        download_options: FAST,
        on_progress: Some(&mut on_progress),
        log: Some(&log),
        ..c.files()
    })
    .await
    .unwrap();

    assert_eq!(c.server.ranges(), ["bytes=100000-"]);
    assert!(read(&c.sd()) == sd_data());
    assert_eq!(names(&c.target.download_dir), Vec::<String>::new());
    // Progress counts what the part already had.
    let downloads: Vec<PPlusProgress> = progress.lock().unwrap().iter().copied().filter(|p| p.phase == PPlusPhase::Download).collect();
    assert!(downloads[0].current > 100_000);
    let whole = zip.len() as u64;
    assert_eq!(downloads[downloads.len() - 1], PPlusProgress { phase: PPlusPhase::Download, current: whole, total: whole as f64 });
    assert!(logs.lines().contains(&format!("Resuming the download of {} at 100000 of {} bytes", release.url, zip.len())));
}

#[tokio::test]
async fn fetches_the_parts_last_bytes_again_in_case_the_pc_crashed_while_writing_them() {
    let Some(c) = Case::new().await else { return };
    let zip = big_zip();
    let release = c.serve(&zip);
    // A torn tail: the last 4 KB of the part never reached the disk.
    write(&c.part_of(&release), [&zip[..96_000], &[0u8; 4_000][..]].concat());

    c.install_with(&release, PPlusDownloadOptions { retry_delay_ms: Some(0.0), overlap_bytes: Some(8_000), attempts: None }).await.unwrap();

    assert_eq!(c.server.ranges(), ["bytes=92000-"]);
    assert!(read(&c.sd()) == sd_data());
}

#[tokio::test]
async fn goes_on_where_the_connection_broke_off() {
    let Some(c) = Case::new().await else { return };
    let zip = big_zip();
    let release = c.serve(&zip);
    c.server.state.lock().unwrap().break_off_after = [50_000, 30_000].into();
    let logs = Logs::default();
    let log = logs.sink();

    install_project_plus_files(InstallProjectPlusFiles { release: Some(&release), download_options: FAST, log: Some(&log), ..c.files() })
        .await
        .unwrap();

    assert_eq!(c.server.ranges(), ["", "bytes=50000-", "bytes=80000-"]);
    assert!(read(&c.sd()) == sd_data());
    assert_eq!(logs.lines().iter().filter(|m| m.starts_with("The download broke off after")).count(), 2);
}

#[tokio::test]
async fn keeps_the_part_when_every_attempt_breaks_off_and_the_next_install_continues_it() {
    let Some(c) = Case::new().await else { return };
    let zip = big_zip();
    let release = c.serve(&zip);
    c.server.state.lock().unwrap().break_off_after = [10_000, 10_000].into();

    assert!(c.install_with(&release, PPlusDownloadOptions { attempts: Some(2), ..FAST }).await.is_err());
    assert_eq!(size(&c.part_of(&release)), 20_000);
    assert!(!exists(&c.target.user_folder));

    c.install_with(&release, FAST).await.unwrap();
    assert_eq!(c.server.ranges(), ["", "bytes=10000-", "bytes=20000-"]);
    assert!(read(&c.sd()) == sd_data());
}

#[tokio::test]
async fn starts_over_when_the_server_sends_the_whole_file() {
    let Some(c) = Case::new().await else { return };
    let zip = big_zip();
    let release = c.serve(&zip);
    c.server.state.lock().unwrap().ignore_range = true;
    write(&c.part_of(&release), &zip[..100_000]);

    c.install_with(&release, FAST).await.unwrap();

    assert_eq!(c.server.ranges(), ["bytes=100000-"]);
    assert!(read(&c.sd()) == sd_data());
}

#[tokio::test]
async fn checks_a_complete_part_without_downloading_and_deletes_one_that_does_not_verify() {
    let Some(c) = Case::new().await else { return };
    let zip = big_zip();
    let release = c.serve(&zip);
    let mut bad = zip.clone();
    bad[10] ^= 1;
    write(&c.part_of(&release), &bad);

    let err = c.install_with(&release, FAST).await.unwrap_err();
    assert!(err.message.contains("corrupt"), "{}", err.message);
    assert_eq!(c.server.requests(), Vec::<String>::new());
    assert!(!exists(&c.part_of(&release)));

    // The next install downloads it whole.
    c.install_with(&release, FAST).await.unwrap();
    assert_eq!(c.server.ranges(), [""]);
}

#[tokio::test]
async fn downloads_again_when_the_part_is_longer_than_the_release() {
    let Some(c) = Case::new().await else { return };
    let zip = big_zip();
    let release = c.serve(&zip);
    write(&c.part_of(&release), [&zip[..], &[0u8; 10][..]].concat());

    c.install_with(&release, FAST).await.unwrap();

    assert_eq!(c.server.ranges(), [""]);
    assert!(read(&c.sd()) == sd_data());
}

#[tokio::test]
async fn starts_over_when_the_part_reaches_past_the_servers_file_416() {
    let Some(c) = Case::new().await else { return };
    let zip = big_zip();
    let release = c.serve(&zip);
    write(&c.part_of(&release), &zip[..1000]);
    // The server now has less than the part.
    c.server.state.lock().unwrap().served.insert("/p.zip".to_owned(), zip[..500].to_vec());

    let err = c.install_with(&release, FAST).await.unwrap_err();
    assert!(err.message.contains("expected"), "{}", err.message);
    assert_eq!(c.server.ranges(), ["bytes=1000-", ""]);
}

// describe("verifyReleaseZip")

#[tokio::test]
async fn accepts_the_exact_file_and_rejects_any_other() {
    let dir = TempDir::new("pplus-verify-");
    let zip = make_zip(&release_files(), None);
    let release = PPlusRelease { version: "v9.9.9".to_owned(), url: String::new(), size: zip.len() as u64, sha256: sha256(&zip), unpacked_size: None };
    let file = dir.join(&["verify.zip"]);
    write(&file, &zip);
    verify_release_zip(&file, &release, None).await.unwrap();
    let mut flipped = zip.clone();
    flipped[10] ^= 0xff;
    write(&file, &flipped);
    let err: InstallError = verify_release_zip(&file, &release, None).await.unwrap_err();
    assert!(err.message.contains("corrupt"), "{}", err.message);
}

// describe("ensureNetplaySave")

#[tokio::test]
async fn copies_the_save_template_into_dolphins_user_folder_once() {
    let Some(c) = Case::new().await else { return };
    let release = c.serve(&make_zip(&release_files(), None));
    c.install(&release).await.unwrap();
    let user = &c.target.user_folder;

    assert!(ensure_netplay_save(&c.target.store_dir, user).await.unwrap());
    let tmd = join(&[user, "NetplaySave", "title", "00010000", "52534245", "content", "title.tmd"]);
    assert!(read(&tmd) == save_tmd());
    // An existing template is left as it is.
    write(&tmd, "changed");
    assert!(ensure_netplay_save(&c.target.store_dir, user).await.unwrap());
    assert_eq!(read_text(&tmd), "changed");
}

#[tokio::test]
async fn reports_false_when_there_is_nothing_to_copy_yet() {
    let dir = TempDir::new("pplus-nosave-");
    let (store, user) = (dir.join(&["netplay", "pplus"]), dir.join(&["netplay", "User"]));
    assert!(!ensure_netplay_save(&store, &user).await.unwrap());
    assert!(!exists(&join(&[&user, "NetplaySave"])));
}

// pplus_builds.test.ts, describe("setAsideProjectPlusCard")

/// Its `beforeEach`.
fn aside_user() -> (TempDir, String) {
    let dir = TempDir::new("pplus-aside-");
    let user = dir.str();
    write(&join(&[&user, "Wii", "sd.raw"]), "old card");
    for entry in PPLUS_LAUNCHER_DOL_ENTRIES {
        write(&launcher_dol_path(&user, entry), "old dol");
    }
    (dir, user)
}

#[tokio::test]
async fn keeps_the_card_under_its_releases_name_and_deletes_the_releases_dols() {
    let (_dir, user) = aside_user();
    let kept = set_aside_project_plus_card(&user, "v3.1.5-2601").await.unwrap();
    assert_eq!(kept, join(&[&user, "Wii", "sd (Project+ v3.1.5-2601).raw"]));
    assert_eq!(read_text(&kept), "old card");
    assert!(!exists(&join(&[&user, "Wii", "sd.raw"])));
    for entry in PPLUS_LAUNCHER_DOL_ENTRIES {
        assert!(!exists(&launcher_dol_path(&user, entry)));
    }
}

#[tokio::test]
async fn never_overwrites_a_card_kept_before() {
    let (_dir, user) = aside_user();
    set_aside_project_plus_card(&user, "v3.1.5").await.unwrap();
    write(&join(&[&user, "Wii", "sd.raw"]), "second card");
    let kept = set_aside_project_plus_card(&user, "v3.1.5").await.unwrap();
    assert_eq!(kept, join(&[&user, "Wii", "sd (Project+ v3.1.5) 2.raw"]));
    assert_eq!(read_text(&join(&[&user, "Wii", "sd (Project+ v3.1.5).raw"])), "old card");
}

#[tokio::test]
async fn lists_the_cards_kept_each_by_its_release_and_nothing_else_of_the_folder() {
    let (_dir, user) = aside_user();
    let sd = join(&[&user, "Wii", "sd.raw"]);
    set_aside_project_plus_card(&user, "v3.1.5").await.unwrap();
    write(&sd, "second card!");
    set_aside_project_plus_card(&user, "v3.1.5").await.unwrap();
    write(&sd, "card");
    set_aside_project_plus_card(&user, "v3.2.0").await.unwrap();
    write(&sd, "the player's card");
    write(&join(&[&user, "Wii", "sd (backup).raw"]), "theirs");
    let card = |release: &str, name: &str, bytes: u64| AsideProjectPlusCard { release: release.to_owned(), path: join(&[&user, "Wii", name]), bytes };
    assert_eq!(
        aside_project_plus_cards(&user).await,
        [card("v3.1.5", "sd (Project+ v3.1.5) 2.raw", 12), card("v3.1.5", "sd (Project+ v3.1.5).raw", 8), card("v3.2.0", "sd (Project+ v3.2.0).raw", 4)]
    );
}
