//! SD card images with the plugin.

use crate::support::{delete_on_card, exists, file_hash, join, mtime, read_on_card, read_text, resolve, size, write, write_on_card, Logs, TempDir};
use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern, EmptyFat32};
use ppo_common::node_error::NodeError;
use ppo_dolphin_base::node_path;
use ppo_dolphin_install::paths::{PluginLocation, PLUGIN_SD_PATH};
use ppo_dolphin_install::sd_card::*;
use ppo_dolphin_install::{BoxFuture, InstallError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

fn plugin(seed: u32) -> PluginBinary {
    plugin_of(seed, 18_000)
}

fn plugin_of(seed: u32, size: usize) -> PluginBinary {
    let data = pattern(size, seed);
    PluginBinary { sha256: sha256(&data), data, source: format!("plugin-{seed}.rel") }
}

/// What each case of "installPluginOnSdCard" starts from.
struct Case {
    dir: TempDir,
    template: String,
    source: String,
    out: String,
    protected: Vec<String>,
    logs: Logs,
    log: Box<dyn Fn(String) + Send + Sync>,
}

impl Case {
    fn new() -> Case {
        let dir = TempDir::new("sd-install-");
        let template = dir.join(&["template-user"]);
        let source = dir.join(&["User", "Wii", "sd.raw"]);
        let out = dir.join(&["userData", "netplay", "pponline-sd"]);
        std::fs::create_dir_all(node_path::dirname(&source)).unwrap();
        std::fs::create_dir_all(&template).unwrap();
        make_empty_fat32_image(&source, EmptyFat32::default()).unwrap();
        // A card like P+'s: other plugins already there.
        write_on_card(&source, "/Project+/pf/plugins/AsyncRSP.rel", &pattern(7080, 1));
        let logs = Logs::default();
        let log = Box::new(logs.sink());
        Case { dir, protected: vec![template.clone()], template, source, out, logs, log }
    }

    fn opts<'a>(&'a self, p: &'a PluginBinary) -> SdInstallOptions<'a> {
        SdInstallOptions { protected_paths: &self.protected, log: Some(&*self.log), ..SdInstallOptions::new(&self.source, &self.out, p) }
    }

    async fn install(&self, p: &PluginBinary) -> SdInstallResult {
        install_plugin_on_sd_card(self.opts(p)).await.unwrap()
    }

    fn logged(&self, has: impl Fn(&str) -> bool) -> bool {
        self.logs.lines().iter().any(|m| has(m))
    }
}

fn manifest_of(file: &str) -> serde_json::Value {
    serde_json::from_str(&read_text(file)).unwrap()
}

/// `fs.promises.utimes(file, later, later)` with `later` 5 s from now.
fn touch_later(file: &str) {
    let later = SystemTime::now() + Duration::from_secs(5);
    let handle = std::fs::OpenOptions::new().write(true).open(file).unwrap();
    handle.set_times(std::fs::FileTimes::new().set_accessed(later).set_modified(later)).unwrap();
}

fn truncate(file: &str, len: u64) {
    std::fs::OpenOptions::new().write(true).open(file).unwrap().set_len(len).unwrap();
}

type Clone<'a> = Box<dyn FnOnce(&Path, &Path) -> BoxFuture<'a, Result<(), NodeError>> + Send + 'a>;

/// `clone: async () => { throw new Error(message) }`.
fn no_clone<'a>(message: &'static str) -> Clone<'a> {
    Box::new(move |_s, _d| Box::pin(async move { Err(NodeError::plain(message)) }))
}

/// `clone: async (s, d) => { await fs.promises.copyFile(s, d); }`, the copy cut by `cut` bytes, each target noted.
fn copy_clone<'a>(cut: u64, cloned: Arc<Mutex<Vec<String>>>) -> Clone<'a> {
    Box::new(move |s, d| {
        let (s, d) = (s.to_owned(), d.to_owned());
        Box::pin(async move {
            cloned.lock().unwrap().push(d.to_string_lossy().into_owned());
            std::fs::copy(&s, &d).unwrap();
            if cut > 0 {
                let len = std::fs::metadata(&s).unwrap().len() - cut;
                std::fs::OpenOptions::new().write(true).open(&d).unwrap().set_len(len).unwrap();
            }
            Ok(())
        })
    })
}

fn matches(text: &str, pattern: &str) -> bool {
    regex::Regex::new(pattern).unwrap().is_match(text)
}

// installPluginOnSdCard

#[tokio::test]
async fn copies_and_patches_once_then_writes_nothing_while_nothing_changes() {
    let c = Case::new();
    let src_meta = std::fs::metadata(&c.source).unwrap();
    let src_mtime = mtime(&c.source);
    let src_hash = file_hash(&c.source);
    let p = plugin(42);

    let first = c.install(&p).await;
    assert_eq!(first.action, SdInstallAction::Copied);
    assert_eq!(first.action.as_str(), "copied");
    assert_eq!(first.image, join(&[&c.out, "sd.raw"]));
    assert_eq!(read_on_card(&first.image, PLUGIN_SD_PATH).unwrap(), p.data);
    assert_eq!(read_on_card(&first.image, "/Project+/pf/plugins/AsyncRSP.rel").unwrap().len(), 7080);
    let manifest = manifest_of(&first.manifest);
    assert_eq!(manifest["version"], 1);
    assert_eq!(manifest["source"]["path"], resolve(&[&c.source]));
    assert_eq!(manifest["source"]["size"], src_meta.len());
    let since = src_mtime.duration_since(SystemTime::UNIX_EPOCH).unwrap();
    let mtime_ms = since.as_secs() as f64 * 1e3 + f64::from(since.subsec_nanos()) / 1e6;
    assert_eq!(manifest["source"]["mtimeMs"].as_f64(), Some(mtime_ms));
    assert_eq!(manifest["plugin"]["sha256"], p.sha256);
    assert_eq!(manifest["plugin"]["size"], p.data.len());
    assert_eq!(manifest["plugin"]["sdPath"], PLUGIN_SD_PATH);
    assert!(!exists(&format!("{}.partial", first.image)));

    let img_mtime = mtime(&first.image);
    let man_mtime = mtime(&first.manifest);
    let img_hash = file_hash(&first.image);

    let second = c.install(&p).await;
    assert_eq!(second.action, SdInstallAction::Unchanged);
    assert_eq!(mtime(&first.image), img_mtime);
    assert_eq!(mtime(&first.manifest), man_mtime);
    assert_eq!(file_hash(&first.image), img_hash);

    // The source card was never written.
    assert_eq!(mtime(&c.source), src_mtime);
    assert_eq!(file_hash(&c.source), src_hash);
    assert_eq!(read_on_card(&c.source, PLUGIN_SD_PATH), None);
}

#[tokio::test]
async fn replaces_only_the_plugin_when_it_changes_keeping_what_the_game_wrote() {
    let c = Case::new();
    let first = c.install(&plugin(1)).await;
    write_on_card(&first.image, "/Project+/rp/game save.rep", b"written by the game");

    let p2 = plugin_of(2, 30_000);
    let res = c.install(&p2).await;
    assert_eq!(res.action, SdInstallAction::Replaced);
    assert_eq!(read_on_card(&res.image, PLUGIN_SD_PATH).unwrap(), p2.data);
    assert_eq!(read_on_card(&res.image, "/Project+/rp/game save.rep").unwrap(), b"written by the game");
    assert_eq!(manifest_of(&res.manifest)["plugin"]["sha256"], p2.sha256);
    assert_eq!(c.install(&p2).await.action, SdInstallAction::Unchanged);
}

#[tokio::test]
async fn writes_the_listed_files_over_the_cards_own_keeps_them_and_gives_the_cards_own_back_once_unlisted() {
    let c = Case::new();
    let menu = "/Project+/pf/menu3/dnet.cmnu";
    let own = b"the card's netplay menu".to_vec();
    let fixed = b"the card's offline menu, as the netplay one".to_vec();
    write_on_card(&c.source, menu, &own);
    let p = plugin(11);
    let files = vec![SdFile { sd_path: menu.to_owned(), data: fixed.clone() }];
    let with_files = || SdInstallOptions { files: &files, ..c.opts(&p) };

    let first = install_plugin_on_sd_card(with_files()).await.unwrap();
    assert_eq!(first.action, SdInstallAction::Copied);
    assert_eq!(read_on_card(&first.image, menu).unwrap(), fixed);
    assert_eq!(read_on_card(&c.source, menu).unwrap(), own);
    let manifest = manifest_of(&first.manifest);
    ppo_common::assert_json_eq!(manifest["files"], serde_json::json!([{ "sdPath": menu, "sha256": sha256(&fixed) }]));
    assert_eq!(install_plugin_on_sd_card(with_files()).await.unwrap().action, SdInstallAction::Unchanged);

    // Overwritten on the copy (by hand, or an older launcher's copy): written again.
    write_on_card(&first.image, menu, &own);
    assert_eq!(install_plugin_on_sd_card(with_files()).await.unwrap().action, SdInstallAction::Repaired);
    assert_eq!(read_on_card(&first.image, menu).unwrap(), fixed);

    // A copy made without the files (the launcher before them) gets them in place.
    write_on_card(&first.image, menu, &own);
    assert_eq!(c.install(&p).await.action, SdInstallAction::Replaced);
    assert_eq!(read_on_card(&first.image, menu).unwrap(), own);
    assert!(manifest_of(&first.manifest).get("files").is_none());
    assert_eq!(install_plugin_on_sd_card(with_files()).await.unwrap().action, SdInstallAction::Replaced);
    assert_eq!(read_on_card(&first.image, menu).unwrap(), fixed);

    // No longer listed: the card's own again.
    assert_eq!(c.install(&p).await.action, SdInstallAction::Replaced);
    assert_eq!(read_on_card(&first.image, menu).unwrap(), own);
    assert_eq!(c.install(&p).await.action, SdInstallAction::Unchanged);
}

#[tokio::test]
async fn a_new_plugin_leaves_the_listed_files_that_are_right_as_they_are() {
    let c = Case::new();
    let files: Vec<SdFile> = (0..20).map(|n| SdFile { sd_path: format!("/Project+/pf/stage/adventure/{n}.asl"), data: pattern(3000, n) }).collect();
    let with_files = |p| install_plugin_on_sd_card(SdInstallOptions { files: &files, ..c.opts(p) });
    let (p1, p2) = (plugin(21), plugin_of(22, 30_000));
    let image = with_files(&p1).await.unwrap().image;
    let first_clusters = || {
        let mut vol = Fat32Volume::open(&image).unwrap();
        let at: Vec<u32> = files.iter().map(|f| vol.lookup(&f.sd_path).unwrap().unwrap().first_cluster).collect();
        assert_eq!(vol.check(), Vec::<String>::new());
        vol.close().unwrap();
        at
    };
    let before = first_clusters();
    // One the game or a player wrote over is written again with the plugin.
    write_on_card(&image, &files[7].sd_path, b"not ours");

    assert_eq!(with_files(&p2).await.unwrap().action, SdInstallAction::Replaced);
    assert_eq!(read_on_card(&image, PLUGIN_SD_PATH).unwrap(), p2.data);
    for f in &files {
        assert_eq!(read_on_card(&image, &f.sd_path).unwrap(), f.data, "{}", f.sd_path);
    }
    let after = first_clusters();
    for n in (0..files.len()).filter(|n| *n != 7) {
        assert_eq!(after[n], before[n], "{} was written again", files[n].sd_path);
    }
}

#[tokio::test]
async fn refuses_to_change_the_listed_files_on_a_copy_another_dolphin_has_open() {
    let c = Case::new();
    let menu = "/Project+/pf/menu3/dnet.cmnu";
    write_on_card(&c.source, menu, b"own");
    let p = plugin(12);
    c.install(&p).await;
    let files = vec![SdFile { sd_path: menu.to_owned(), data: b"fixed".to_vec() }];
    let refused = install_plugin_on_sd_card(SdInstallOptions { in_use: true, files: &files, ..c.opts(&p) }).await.unwrap_err();
    assert!(refused.is_sd_card_in_use_error());
    assert_eq!(
        install_plugin_on_sd_card(SdInstallOptions { in_use: true, ..c.opts(&p) }).await.unwrap().action,
        SdInstallAction::Unchanged
    );
}

#[tokio::test]
async fn re_copies_when_the_source_card_changes() {
    let c = Case::new();
    let p = plugin(5);
    let first = c.install(&p).await;
    write_on_card(&first.image, "/Project+/rp/old.rep", b"old copy");

    write_on_card(&c.source, "/Project+/pf/new in source.bin", b"new");
    touch_later(&c.source);

    let res = c.install(&p).await;
    assert_eq!(res.action, SdInstallAction::Copied);
    assert_eq!(read_on_card(&res.image, "/Project+/pf/new in source.bin").unwrap(), b"new");
    assert_eq!(read_on_card(&res.image, "/Project+/rp/old.rep"), None);
    assert_eq!(read_on_card(&res.image, PLUGIN_SD_PATH).unwrap(), p.data);
    assert_eq!(read_on_card(&c.source, PLUGIN_SD_PATH), None);
}

#[tokio::test]
async fn shares_a_copy_in_use_as_it_is_without_reading_it_back_bug_report_17() {
    let c = Case::new();
    let p = plugin(11);
    let first = c.install(&p).await;
    // What the read-back would take for a broken plugin: in use, it is left alone.
    write_on_card(&first.image, PLUGIN_SD_PATH, &pattern(500, 99));
    let img_mtime = mtime(&first.image);
    let man_mtime = mtime(&first.manifest);

    let res = install_plugin_on_sd_card(SdInstallOptions { in_use: true, ..c.opts(&p) }).await.unwrap();
    assert_eq!(res.action, SdInstallAction::Unchanged);
    assert_eq!(res.image, first.image);
    assert_eq!(mtime(&first.image), img_mtime);
    assert_eq!(mtime(&first.manifest), man_mtime);
}

#[tokio::test]
async fn refuses_a_copy_in_use_that_needs_a_change_and_leaves_it_and_its_manifest() {
    let c = Case::new();
    let first = c.install(&plugin(12)).await;
    let img_hash = file_hash(&first.image);
    let manifest = read_text(&first.manifest);

    let p13 = plugin(13);
    let refused = install_plugin_on_sd_card(SdInstallOptions { in_use: true, ..c.opts(&p13) }).await.unwrap_err();
    assert!(refused.is_sd_card_in_use_error());
    touch_later(&c.source);
    let p12 = plugin(12);
    let refused = install_plugin_on_sd_card(SdInstallOptions { in_use: true, ..c.opts(&p12) }).await.unwrap_err();
    assert!(refused.message.contains("source card changed"), "{}", refused.message);
    assert_eq!(file_hash(&first.image), img_hash);
    assert_eq!(read_text(&first.manifest), manifest);
}

#[tokio::test]
async fn refuses_to_make_a_first_copy_while_another_dolphin_runs() {
    let c = Case::new();
    let p = plugin(14);
    let refused = install_plugin_on_sd_card(SdInstallOptions { in_use: true, ..c.opts(&p) }).await.unwrap_err();
    assert!(refused.message.contains("no copy"), "{}", refused.message);
    assert!(!exists(&join(&[&c.out, "sd.raw"])));
}

#[tokio::test]
async fn detects_and_repairs_a_corrupted_or_missing_plugin_in_the_copy() {
    let c = Case::new();
    let p = plugin(7);
    let first = c.install(&p).await;

    // Corrupt the plugin's data in place (directory entry and FAT untouched): find its first
    // bytes on disk and overwrite a few bytes after them.
    let mut fh = std::fs::OpenOptions::new().read(true).write(true).open(&first.image).unwrap();
    let needle = &p.data[..64];
    let mut whole = Vec::new();
    fh.read_to_end(&mut whole).unwrap();
    let found = whole.windows(needle.len()).position(|w| w == needle).expect("the plugin's bytes on the card");
    assert!(found > 0);
    fh.seek(SeekFrom::Start(found as u64 + 100)).unwrap();
    fh.write_all(b"corrupt").unwrap();
    drop(fh);
    assert_ne!(read_file_hash_from_image(&first.image, PLUGIN_SD_PATH).await.as_deref(), Some(p.sha256.as_str()));

    let repaired = c.install(&p).await;
    assert_eq!(repaired.action, SdInstallAction::Repaired);
    assert_eq!(read_file_hash_from_image(&first.image, PLUGIN_SD_PATH).await.as_deref(), Some(p.sha256.as_str()));
    assert_eq!(c.install(&p).await.action, SdInstallAction::Unchanged);

    // Deleted from the copy (e.g. by hand): put back.
    delete_on_card(&first.image, PLUGIN_SD_PATH);
    assert_eq!(c.install(&p).await.action, SdInstallAction::Repaired);
    assert_eq!(read_file_hash_from_image(&first.image, PLUGIN_SD_PATH).await.as_deref(), Some(p.sha256.as_str()));
}

#[tokio::test]
async fn recreates_a_copy_that_cannot_be_patched() {
    let c = Case::new();
    let p = plugin(8);
    let first = c.install(&p).await;
    // Destroy the copy's boot sector.
    let mut fh = std::fs::OpenOptions::new().write(true).open(&first.image).unwrap();
    fh.write_all(&[0u8; 512]).unwrap();
    drop(fh);
    let res = c.install(&p).await;
    assert_eq!(res.action, SdInstallAction::Copied);
    assert_eq!(read_file_hash_from_image(&res.image, PLUGIN_SD_PATH).await.as_deref(), Some(p.sha256.as_str()));
}

#[tokio::test]
async fn copies_again_a_copy_that_lost_its_end_which_the_fat_and_plugin_checks_never_read_bug_report_230() {
    let c = Case::new();
    let p = plugin(15);
    let first = c.install(&p).await;
    let source_size = size(&c.source);
    truncate(&first.image, source_size - 64 * 1024);
    // Its start still reads as an up-to-date copy.
    assert_eq!(read_file_hash_from_image(&first.image, PLUGIN_SD_PATH).await.as_deref(), Some(p.sha256.as_str()));

    let res = c.install(&p).await;
    assert_eq!(res.action, SdInstallAction::Copied);
    assert_eq!(size(&res.image), source_size);
    assert!(c.logged(|m| matches(m, r"has \d+ bytes, its card \d+; copying it again")));
    assert_eq!(c.install(&p).await.action, SdInstallAction::Unchanged);
}

#[tokio::test]
async fn refuses_a_copy_that_came_out_shorter_than_the_card() {
    let c = Case::new();
    let p = plugin(16);
    let short = install_plugin_on_sd_card(SdInstallOptions { clone: Some(copy_clone(4096, Arc::default())), ..c.opts(&p) }).await.unwrap_err();
    assert!(matches(&short.message, r"copy has \d+ bytes, the card \d+"), "{}", short.message);
    assert!(!exists(&join(&[&c.out, "sd.raw"])));
    assert!(!exists(&join(&[&c.out, "sd.raw.partial"])));
    assert!(!exists(&join(&[&c.out, "manifest.json"])));
}

#[tokio::test]
async fn never_writes_the_source_card_or_the_template() {
    let c = Case::new();
    let p = plugin(9);
    // Output folder = the source card's folder: the copy would be the user's card itself.
    let source_dir = node_path::dirname(&c.source);
    let refused = install_plugin_on_sd_card(SdInstallOptions { output_dir: &source_dir, ..c.opts(&p) }).await.unwrap_err();
    assert!(refused.message.contains("Refusing to modify"), "{}", refused.message);
    let inside = join(&[&c.template, "Wii", "pponline-sd"]);
    let refused = install_plugin_on_sd_card(SdInstallOptions { output_dir: &inside, ..c.opts(&p) }).await.unwrap_err();
    assert!(refused.message.contains("Refusing to modify"), "{}", refused.message);
    assert_eq!(read_on_card(&c.source, PLUGIN_SD_PATH), None);
    assert_eq!(std::fs::read_dir(&c.template).unwrap().count(), 0);
}

#[tokio::test]
async fn reports_the_copys_progress_on_the_first_play_only() {
    let c = Case::new();
    let p = plugin(11);
    let source_size = size(&c.source);
    let calls: Arc<Mutex<Vec<(u64, u64)>>> = Arc::default();
    let progress = |calls: &Arc<Mutex<Vec<(u64, u64)>>>| {
        let calls = calls.clone();
        Some(Box::new(move |d, t| {
            calls.lock().unwrap().push((d, t));
            Ok(())
        }) as Box<ppo_dolphin_install::ByteProgress<'static>>)
    };
    let first = install_plugin_on_sd_card(SdInstallOptions {
        on_progress: progress(&calls),
        clone: Some(Box::new(|_s, _d| Box::pin(async { Err(NodeError::with_code("ENOTSUP", "no reflinks here")) }))),
        ..c.opts(&p)
    })
    .await
    .unwrap();
    assert_eq!(first.action, SdInstallAction::Copied);
    {
        let calls = calls.lock().unwrap();
        assert!(calls.len() > 2);
        for (i, (d, t)) in calls.iter().enumerate() {
            assert_eq!(*t, source_size);
            assert!(d <= t);
            if i > 0 {
                assert!(*d >= calls[i - 1].0);
            }
        }
        assert_eq!(calls[0], (0, source_size));
        assert_eq!(calls[calls.len() - 1], (source_size, source_size));
    }

    // Nothing to copy later: no progress (the Play button never changes).
    calls.lock().unwrap().clear();
    assert_eq!(
        install_plugin_on_sd_card(SdInstallOptions { on_progress: progress(&calls), ..c.opts(&p) }).await.unwrap().action,
        SdInstallAction::Unchanged
    );
    let p12 = plugin(12);
    assert_eq!(
        install_plugin_on_sd_card(SdInstallOptions { on_progress: progress(&calls), ..c.opts(&p12) }).await.unwrap().action,
        SdInstallAction::Replaced
    );
    assert!(calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn takes_the_clone_when_the_file_system_has_one() {
    let c = Case::new();
    let p = plugin(13);
    let cloned: Arc<Mutex<Vec<String>>> = Arc::default();
    let res = install_plugin_on_sd_card(SdInstallOptions { clone: Some(copy_clone(0, cloned.clone())), ..c.opts(&p) }).await.unwrap();
    assert_eq!(res.action, SdInstallAction::Copied);
    assert_eq!(*cloned.lock().unwrap(), vec![format!("{}.partial", res.image)]);
    assert!(c.logged(|m| m.contains("SD card cloned in")));
    assert_eq!(read_file_hash_from_image(&res.image, PLUGIN_SD_PATH).await.as_deref(), Some(p.sha256.as_str()));
}

#[tokio::test]
async fn leaves_nothing_that_looks_done_when_the_copy_is_interrupted_and_copies_again_next_time() {
    let c = Case::new();
    let p = plugin(14);
    let src_hash = file_hash(&c.source);
    let mut calls = 0;
    let interrupted = install_plugin_on_sd_card(SdInstallOptions {
        clone: Some(no_clone("no clone")),
        on_progress: Some(Box::new(move |_d, _t| {
            // The launcher closing mid-copy, as seen from the copy.
            calls += 1;
            if calls == 3 {
                return Err(InstallError::new("closed"));
            }
            Ok(())
        })),
        ..c.opts(&p)
    })
    .await
    .unwrap_err();
    assert!(interrupted.message.contains("closed"), "{}", interrupted.message);
    assert!(!exists(&join(&[&c.out, "sd.raw"])));
    assert!(!exists(&join(&[&c.out, "sd.raw.partial"])));
    assert!(!exists(&join(&[&c.out, "manifest.json"])));
    assert_eq!(file_hash(&c.source), src_hash);

    // A partial file left by a killed launcher (no clean-up ran) is replaced too.
    write(&join(&[&c.out, "sd.raw.partial"]), "half a card");
    let res = c.install(&p).await;
    assert_eq!(res.action, SdInstallAction::Copied);
    assert_eq!(read_file_hash_from_image(&res.image, PLUGIN_SD_PATH).await.as_deref(), Some(p.sha256.as_str()));
    assert!(!exists(&join(&[&c.out, "sd.raw.partial"])));
}

#[tokio::test]
async fn says_a_disk_without_room_for_the_copy_is_full_before_copying_anything_a_clone_needs_no_room() {
    let c = Case::new();
    let p = plugin(15);
    let progress: Arc<Mutex<Vec<u64>>> = Arc::default();
    let free = |_dir: &str| -> BoxFuture<'static, Option<f64>> { Box::pin(async { Some(1024.0) }) };
    let seen = progress.clone();
    let full = install_plugin_on_sd_card(SdInstallOptions {
        clone: Some(no_clone("no clone")),
        free_bytes: Some(&free),
        on_progress: Some(Box::new(move |d, _t| {
            seen.lock().unwrap().push(d);
            Ok(())
        })),
        ..c.opts(&p)
    })
    .await
    .unwrap_err();
    assert!(full.is_disk_space_error());
    assert!(matches(&full.message, r"Not enough disk space .* for the SD card copy"), "{}", full.message);
    assert!(progress.lock().unwrap().is_empty());
    assert!(!exists(&join(&[&c.out, "sd.raw.partial"])));
    assert!(!exists(&join(&[&c.out, "sd.raw"])));

    let cloned = install_plugin_on_sd_card(SdInstallOptions { clone: Some(copy_clone(0, Arc::default())), free_bytes: Some(&free), ..c.opts(&p) })
        .await
        .unwrap();
    assert_eq!(cloned.action, SdInstallAction::Copied);
    assert_eq!(read_file_hash_from_image(&cloned.image, PLUGIN_SD_PATH).await.as_deref(), Some(p.sha256.as_str()));
}

#[tokio::test]
async fn fails_clearly_without_a_source_card() {
    let c = Case::new();
    let p = plugin(1);
    let missing = c.dir.join(&["missing.raw"]);
    let err = install_plugin_on_sd_card(SdInstallOptions { source_image: &missing, ..c.opts(&p) }).await.unwrap_err();
    assert!(err.message.contains("SD card was not found"), "{}", err.message);
}

fn replay_names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("rp_2610{}_23{:02}_05.bin", 11 + i / 10, i % 10)).collect()
}

fn replays_on(image: &str) -> Vec<String> {
    let mut vol = Fat32Volume::open(image).unwrap();
    let mut names: Vec<String> = match vol.lookup(PPLUS_REPLAY_DIR).unwrap() {
        Some(dir) => vol.list_dir(dir.first_cluster).unwrap().into_iter().filter(|e| !e.is_directory && e.name.starts_with("rp_")).map(|e| e.name).collect(),
        None => Vec::new(),
    };
    names.sort();
    vol.close().unwrap();
    names
}

fn free_bytes(image: &str) -> f64 {
    let mut vol = Fat32Volume::open(image).unwrap();
    let free = f64::from(vol.free_clusters()) * vol.cluster_size() as f64;
    vol.close().unwrap();
    free
}

/// Writes a filler file so that about `leave` bytes stay free.
fn fill_card(image: &str, leave: f64) {
    let free = free_bytes(image);
    write_on_card(image, "/Project+/pf/filler.bin", &vec![1u8; (free - leave - 4096.0).max(0.0) as usize]);
}

fn check_card(image: &str) {
    let mut vol = Fat32Volume::open(image).unwrap();
    assert_eq!(vol.check(), Vec::<String>::new());
    vol.close().unwrap();
}

// Bug report #48: P+'s autosaved replays filled the copy, and the game hung on the results screen.
#[tokio::test]
async fn deletes_pplus_oldest_replays_from_a_copy_that_is_nearly_full_before_play() {
    let c = Case::new();
    let p = plugin(7);
    let first = c.install(&p).await;
    let names = replay_names(40);
    for name in &names {
        write_on_card(&first.image, &format!("{PPLUS_REPLAY_DIR}/{name}"), &pattern(30_000, 3));
    }
    fill_card(&first.image, 200_000.0);
    let prune = PruneSizes { low_free_bytes: 400_000.0, target_free_bytes: 600_000.0 };

    let res = install_plugin_on_sd_card(SdInstallOptions { prune: Some(prune), ..c.opts(&p) }).await.unwrap();
    assert_eq!(res.action, SdInstallAction::Unchanged);
    let left = replays_on(&res.image);
    assert!(!left.is_empty());
    assert!(left.len() < names.len());
    assert_eq!(left, names[names.len() - left.len()..]); // the newest are kept
    assert!(free_bytes(&res.image) >= prune.target_free_bytes);
    assert_eq!(read_file_hash_from_image(&res.image, PLUGIN_SD_PATH).await.as_deref(), Some(p.sha256.as_str()));
    assert!(c.logged(|m| matches(m, r"deleted \d+ of P\+'s oldest replays")));
    check_card(&res.image);

    // Enough space now: the next Play deletes nothing.
    let again = install_plugin_on_sd_card(SdInstallOptions { prune: Some(prune), ..c.opts(&p) }).await.unwrap();
    assert_eq!(again.action, SdInstallAction::Unchanged);
    assert_eq!(replays_on(&again.image), left);
}

#[tokio::test]
async fn prunes_a_fresh_copy_of_a_nearly_full_card_before_patching_it() {
    let c = Case::new();
    for name in replay_names(20) {
        write_on_card(&c.source, &format!("{PPLUS_REPLAY_DIR}/{name}"), &pattern(30_000, 4));
    }
    fill_card(&c.source, 100_000.0);
    let src_hash = file_hash(&c.source);
    let p = plugin_of(8, 150_000); // more than the source card has free

    let prune = PruneSizes { low_free_bytes: 400_000.0, target_free_bytes: 600_000.0 };
    let res = install_plugin_on_sd_card(SdInstallOptions { prune: Some(prune), ..c.opts(&p) }).await.unwrap();
    assert_eq!(res.action, SdInstallAction::Copied);
    assert_eq!(read_file_hash_from_image(&res.image, PLUGIN_SD_PATH).await.as_deref(), Some(p.sha256.as_str()));
    assert!(replays_on(&res.image).len() < 20);
    assert_eq!(file_hash(&c.source), src_hash); // the player's own card keeps its replays
    check_card(&res.image);
}

// pruneGameReplays

/// Its `beforeEach`: the folder and the card in it.
fn prune_card() -> (TempDir, String) {
    let dir = TempDir::new("sd-prune-");
    let image = dir.join(&["prune.raw"]);
    make_empty_fat32_image(&image, EmptyFat32::default()).unwrap();
    write_on_card(&image, &format!("{PPLUS_REPLAY_DIR}/Folder needed for autosave replays.txt"), &[]);
    write_on_card(&image, "/Project+/pf/plugins/AsyncRSP.rel", &pattern(7080, 1));
    (dir, image)
}

fn sizes(low: f64, target: f64) -> PruneOptions<'static> {
    PruneOptions { low_free_bytes: Some(low), target_free_bytes: Some(target), ..Default::default() }
}

#[tokio::test]
async fn only_reads_a_card_with_enough_free_space() {
    let (_dir, image) = prune_card();
    write_on_card(&image, &format!("{PPLUS_REPLAY_DIR}/rp_261011_2300_05.bin"), &pattern(30_000, 2));
    let hash = file_hash(&image);
    let res = prune_game_replays(&image, sizes(1_000_000.0, 2_000_000.0)).await.unwrap();
    assert_eq!(res.deleted, 0);
    assert_eq!(file_hash(&image), hash);
}

#[tokio::test]
async fn deletes_only_pplus_replays_oldest_first_and_keeps_the_rest_of_the_card() {
    let (_dir, image) = prune_card();
    let names = replay_names(30);
    for name in names.iter().rev() {
        write_on_card(&image, &format!("{PPLUS_REPLAY_DIR}/{name}"), &pattern(20_000, 5));
    }
    write_on_card(&image, &format!("{PPLUS_REPLAY_DIR}/my replay.bin"), &pattern(1000, 6));
    fill_card(&image, 50_000.0);

    let res = prune_game_replays(&image, sizes(100_000.0, 250_000.0)).await.unwrap();
    assert!(res.free_bytes >= 250_000.0);
    let left = replays_on(&image);
    assert_eq!(left, names[res.deleted as usize..]);
    assert!(res.deleted >= 10);
    assert!(read_on_card(&image, &format!("{PPLUS_REPLAY_DIR}/Folder needed for autosave replays.txt")).is_some());
    assert!(read_on_card(&image, &format!("{PPLUS_REPLAY_DIR}/my replay.bin")).is_some());
    assert!(read_on_card(&image, "/Project+/pf/plugins/AsyncRSP.rel").is_some());
    check_card(&image);
    // The independent reader agrees.
    let mut fat = FatImage::open(&image).unwrap();
    assert!(!fat.exists(&format!("{PPLUS_REPLAY_DIR}/{}", names[0])).unwrap());
    assert!(fat.exists(&format!("{PPLUS_REPLAY_DIR}/{}", names[names.len() - 1])).unwrap());
    fat.close().unwrap();
}

#[tokio::test]
async fn deletes_every_replay_when_that_is_still_not_enough_and_stops_there() {
    let (_dir, image) = prune_card();
    for name in replay_names(5) {
        write_on_card(&image, &format!("{PPLUS_REPLAY_DIR}/{name}"), &pattern(10_000, 7));
    }
    fill_card(&image, 20_000.0);
    let res = prune_game_replays(&image, sizes(1_000_000.0, 2_000_000.0)).await.unwrap();
    assert_eq!(res.deleted, 5);
    assert!(res.free_bytes < 2_000_000.0);
    assert_eq!(replays_on(&image), Vec::<String>::new());
    check_card(&image);
}

#[tokio::test]
async fn does_nothing_on_a_card_without_a_replay_folder() {
    let (dir, _image) = prune_card();
    let bare = dir.join(&["prune-bare.raw"]);
    make_empty_fat32_image(&bare, EmptyFat32::default()).unwrap();
    fill_card(&bare, 20_000.0);
    let res = prune_game_replays(&bare, sizes(1_000_000.0, 2_000_000.0)).await.unwrap();
    assert_eq!(res.deleted, 0);
    check_card(&bare);
}

// describeSdCard

#[tokio::test]
async fn names_the_fighter_folders_past_the_end_of_a_card_that_lost_it_bug_report_230() {
    let dir = TempDir::new("sd-describe-");
    let card = dir.join(&["describe.raw"]);
    make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
    write_on_card(&card, "/Project+/pf/fighter/captain/FitCaptain.pac", &pattern(3000, 1));
    write_on_card(&card, "/Project+/pf/fighter/fox/FitFox.pac", &pattern(3000, 2));
    let whole = describe_sd_card(&card).await;
    assert_eq!(whole, format!("{} bytes, 2 fighter folders", size(&card)));

    // Cut the card at Fox's folder, made after Captain's (clusters go lowest free first).
    let mut bs = [0u8; 512];
    std::fs::File::open(&card).unwrap().read_exact(&mut bs).unwrap();
    let bps = u64::from(u16::from_le_bytes([bs[11], bs[12]]));
    let fat_size = u64::from(u32::from_le_bytes([bs[36], bs[37], bs[38], bs[39]]));
    let data_offset = (u64::from(u16::from_le_bytes([bs[14], bs[15]])) + u64::from(bs[16]) * fat_size) * bps;
    let mut fat = FatImage::open(&card).unwrap();
    let fox = u64::from(fat.stat("/Project+/pf/fighter/fox").unwrap().unwrap().first_cluster);
    fat.close().unwrap();
    let cut = data_offset + (fox - 2) * bps * u64::from(bs[13]);
    truncate(&card, cut);
    assert_eq!(describe_sd_card(&card).await, format!("{cut} bytes, 2 fighter folders, unreadable or empty: fox"));
    assert_eq!(describe_sd_card(&dir.join(&["no card.raw"])).await, "none");
}

// loadPlugin

#[tokio::test]
async fn checks_a_shipped_plugin_against_its_manifest() {
    let dir = TempDir::new("sd-plugin-");
    let bin = dir.join(&["plugin", "PPOnline.rel"]);
    let man = dir.join(&["plugin", "PPOnline.json"]);
    let data = pattern(1000, 4);
    write(&bin, &data);
    let shipped = PluginLocation { binary: bin.clone(), manifest: Some(man.clone()) };

    write(&man, serde_json::json!({ "file": "PPOnline.rel", "size": 1000, "sha256": sha256(&data) }).to_string());
    let ok = load_plugin(&shipped).await.unwrap();
    assert_eq!(ok.sha256, sha256(&data));
    assert_eq!(ok.data, data);

    write(&man, serde_json::json!({ "sha256": "00".repeat(32) }).to_string());
    let err = load_plugin(&shipped).await.unwrap_err();
    assert!(err.message.contains("does not match its manifest"), "{}", err.message);
    std::fs::remove_file(&man).unwrap();
    let err = load_plugin(&shipped).await.unwrap_err();
    assert!(err.message.contains("manifest"), "{}", err.message);
    // Development: no manifest expected.
    assert_eq!(load_plugin(&PluginLocation { binary: bin.clone(), manifest: None }).await.unwrap().sha256, sha256(&data));
    let err = load_plugin(&PluginLocation { binary: dir.join(&["plugin", "nope.rel"]), manifest: None }).await.unwrap_err();
    assert!(err.message.contains("PPO_PLUGIN_PATH"), "{}", err.message);
}
