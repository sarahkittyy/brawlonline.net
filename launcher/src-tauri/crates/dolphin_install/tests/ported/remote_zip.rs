//! brawlback/remote_zip.test.ts

use crate::support::{exists, join, read, write, TempDir};
use crate::zip::*;
use ppo_brawl_assets::testing::fat_image::pattern;
use ppo_dolphin_install::fetch::{AbortController, Fetch, Request};
use ppo_dolphin_install::remote_zip::*;
use std::sync::{Arc, Mutex};

// Sizes chosen so the big file in the middle is far more than the gap entries are joined over.
fn files() -> Vec<ZipSource> {
    vec![
        source("Top/Dolphin/Dolphin.exe", pattern(300_000, 21), false),
        source("Top/Dolphin/Sys/a.txt", "aaaa".repeat(5000).into_bytes(), false),
        source("Top/Dolphin/Dolphin.pdb", pattern(3_000_000, 22), true),
        source("Top/Dolphin/User/Launcher/x.dol", pattern(40_000, 23), true),
        source("Top/Dolphin/empty.txt", Vec::new(), true),
        source("Top/GameConfigs/project-plus/game.json", br#"{"key":"project-plus"}"#.to_vec(), false),
    ]
}

/// The `beforeEach`.
struct Case {
    dir: TempDir,
    url: String,
    fetch: Recorder,
}

impl Case {
    fn new() -> Case {
        let dir = TempDir::new("brawlback-zip-");
        let zip_file = dir.join(&["release.zip"]);
        write(&zip_file, make_zip(&files()));
        Case { url: file_url(&zip_file), dir, fetch: Recorder::default() }
    }

    async fn open(&self) -> RemoteZip {
        open_remote_zip(&self.url, OpenRemoteZip { fetch: Some(&self.fetch), signal: None }).await.unwrap()
    }

    fn out(&self, name: &str) -> String {
        let mut parts = vec![self.dir.str(), "out".to_owned()];
        parts.extend(name.split('/').skip(1).map(str::to_owned));
        join(&parts.iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn wanted(&self, zip: &RemoteZip) -> Vec<ExtractItem> {
        zip.entries.iter().filter(|entry| !entry.name.ends_with(".pdb")).map(|entry| ExtractItem { entry: entry.clone(), file: self.out(&entry.name) }).collect()
    }
}

/// `/^bytes=(\d+)-(\d+)$/.exec(range)`.
fn range_of(range: &str) -> (u64, u64) {
    let (start, end) = range.strip_prefix("bytes=").unwrap().split_once('-').unwrap();
    (start.parse().unwrap(), end.parse().unwrap())
}

// describe("reading files out of a zip on a server")

#[tokio::test]
async fn lists_the_archive_from_its_end_alone() {
    let c = Case::new();
    let zip = c.open().await;
    assert_eq!(zip.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>(), files().iter().map(|f| f.name.clone()).collect::<Vec<_>>());
    assert_eq!((zip.entries[2].method, zip.entries[2].size, zip.entries[2].compressed_size), (0, 3_000_000, 3_000_000));
    // Its length from the first byte, then its end by offsets: never "the last N bytes", which
    // GitHub's release downloads refuse (HTTP 501 "Unsupported client range"; the server here does too).
    let requests = c.fetch.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], "bytes=0-0");
    range_of(&requests[1]);
    let headers = [("Range", "bytes=-22".to_owned())];
    assert_eq!(c.fetch.fetch(Request { url: &c.url, headers: &headers, signal: None }).await.unwrap().status, 501);
}

#[tokio::test]
async fn downloads_the_wanted_entries_only_whole_and_in_few_requests() {
    let c = Case::new();
    let zip = c.open().await;
    let items = c.wanted(&zip);
    c.fetch.clear();
    let mut progress: Vec<u64> = Vec::new();
    let mut on_progress = |current: u64, _total: u64| progress.push(current);
    extract_remote_entries(&zip, &items, ExtractRemoteEntries { fetch: Some(&c.fetch), on_progress: Some(&mut on_progress), ..Default::default() })
        .await
        .unwrap();
    for file in files().iter().filter(|f| !f.name.ends_with(".pdb")) {
        assert!(read(&c.out(&file.name)) == file.data, "{}", file.name);
    }
    assert!(!exists(&c.dir.join(&["out", "Dolphin", "Dolphin.pdb"])));
    // One request up to the skipped 3 MB file, one after it.
    let requests = c.fetch.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(progress[progress.len() - 1], download_bytes(&items));
    let fetched: u64 = requests.iter().map(|range| range_of(range)).map(|(start, end)| end - start + 1).sum();
    assert!(fetched < 1_000_000);
}

#[tokio::test]
async fn keeps_what_is_already_there_and_whole_and_fetches_again_what_is_not() {
    let c = Case::new();
    let zip = c.open().await;
    let items = c.wanted(&zip);
    let extract = || extract_remote_entries(&zip, &items, ExtractRemoteEntries { fetch: Some(&c.fetch), ..Default::default() });
    extract().await.unwrap();
    let damaged = c.dir.join(&["out", "Dolphin", "Sys", "a.txt"]);
    write(&damaged, "bbbb".repeat(5000));
    c.fetch.clear();
    extract().await.unwrap();
    assert_eq!(c.fetch.requests().len(), 1);
    assert_eq!(read(&damaged), "aaaa".repeat(5000).into_bytes());
    c.fetch.clear();
    extract().await.unwrap();
    assert_eq!(c.fetch.requests().len(), 0);
}

#[tokio::test]
async fn refuses_an_entry_whose_data_is_not_what_the_archives_list_says() {
    let c = Case::new();
    let mut broken = make_zip(&files());
    // One byte of the first entry's packed data.
    broken[30 + files()[0].name.len() + 6 + 100] ^= 0xff;
    let zip_file = c.dir.join(&["broken.zip"]);
    write(&zip_file, broken);
    let zip = open_remote_zip(&file_url(&zip_file), OpenRemoteZip { fetch: Some(&c.fetch), signal: None }).await.unwrap();
    let items = c.wanted(&zip);
    assert!(extract_remote_entries(&zip, &items[..1], ExtractRemoteEntries { fetch: Some(&c.fetch), ..Default::default() }).await.is_err());
    assert!(!exists(&c.dir.join(&["out", "Dolphin", "Dolphin.exe"])));
    assert!(!exists(&c.dir.join(&["out", "Dolphin", "Dolphin.exe.part"])));
}

#[tokio::test]
async fn stops_when_cancelled() {
    let c = Case::new();
    let zip = c.open().await;
    let abort = AbortController::new();
    abort.abort();
    let signal = abort.signal();
    let items = c.wanted(&zip);
    assert!(extract_remote_entries(&zip, &items, ExtractRemoteEntries { fetch: Some(&c.fetch), signal: Some(&signal), ..Default::default() })
        .await
        .is_err());
}

#[tokio::test]
async fn gets_one_large_entry_in_two_steps_continuing_a_download_that_broke_off() {
    let c = Case::new();
    let zip = c.open().await;
    let entry = &zip.entries[0];
    let out = c.dir.join(&["big.bin"]);
    let packed = c.dir.join(&["big.bin.packed"]);
    // What an earlier, interrupted download left: the first 1000 packed bytes.
    let whole = deflate_raw(&files()[0].data);
    write(&packed, &whole[..1000]);
    c.fetch.clear();
    let phases: Arc<Mutex<Vec<&'static str>>> = Arc::default();
    let seen = phases.clone();
    let mut on_progress = move |phase: LargePhase, _current: u64, _total: u64| {
        let mut seen = seen.lock().unwrap();
        if !seen.contains(&phase.as_str()) {
            seen.push(phase.as_str());
        }
    };
    extract_large_entry(&zip, entry, &out, &packed, ExtractLargeEntry { fetch: Some(&c.fetch), on_progress: Some(&mut on_progress), ..Default::default() })
        .await
        .unwrap();
    assert!(read(&out) == files()[0].data);
    assert!(!exists(&packed));
    assert_eq!(*phases.lock().unwrap(), ["download", "unpack"]);
    // The local header, then the packed data from byte 1000 on.
    let (start, end) = range_of(&c.fetch.requests()[1]);
    assert_eq!(end - start + 1, entry.compressed_size - 1000);
}

#[tokio::test]
async fn drops_packed_bytes_that_do_not_unpack() {
    let c = Case::new();
    let zip = c.open().await;
    let entry = &zip.entries[0];
    let packed = c.dir.join(&["big.bin.packed"]);
    write(&packed, pattern(entry.compressed_size as usize, 77));
    let out = c.dir.join(&["big.bin"]);
    assert!(extract_large_entry(&zip, entry, &out, &packed, ExtractLargeEntry { fetch: Some(&c.fetch), ..Default::default() }).await.is_err());
    assert!(!exists(&packed));
    assert!(!exists(&out));
}
