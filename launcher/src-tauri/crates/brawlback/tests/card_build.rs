//! The card build from the player's own card (card_build.rs), with two cases of install.rs' ensure_card.

use ppo_brawlback::card_build::{block_runs, build_card_from_local, BlockRun, BuildOptions, CardBlocks};
use ppo_brawlback::pplus_card_blocks::pplus_card_blocks;
use ppo_brawlback::protocol::BRAWLBACK_PPLUS_CARD;
use ppo_dolphin_install::error::InstallResult;
use ppo_dolphin_install::fetch::{AbortController, Fetch, NodeFetch, Request, Response, WithLocalFiles};
use ppo_dolphin_install::BoxFuture;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const BLOCK: usize = 1024;

/// A small stand-in for the unchanged card: 40 blocks and a last one that is not whole.
fn unchanged_card() -> Vec<u8> {
    (0..40 * BLOCK + 300).map(|i| ((i * 31 + (i >> 8) * 7) & 0xff) as u8).collect()
}

fn blocks_of(card: &[u8], url: String) -> CardBlocks {
    let mut hashes = Vec::new();
    for piece in card.chunks(BLOCK) {
        hashes.extend_from_slice(&Sha256::digest(piece)[..8]);
    }
    CardBlocks {
        sha256: Cow::Owned(hex::encode(Sha256::digest(card))),
        bytes: card.len() as u64,
        block_bytes: BLOCK as u64,
        hash_bytes: 8,
        url: Cow::Owned(url),
        hashes: Cow::Owned(hashes),
    }
}

static NODE: NodeFetch = NodeFetch;

/// `withLocalFiles(fetch)` with each request's Range header noted.
struct Recording {
    requests: Arc<Mutex<Vec<String>>>,
}

impl Fetch for Recording {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        let range = request.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("range")).map_or(String::new(), |(_, v)| v.clone());
        self.requests.lock().unwrap().push(range);
        Box::pin(async move { WithLocalFiles(&NODE).fetch(request).await })
    }
}

struct Setup {
    dir: tempfile::TempDir,
    card: Vec<u8>,
    blocks: CardBlocks,
    requests: Arc<Mutex<Vec<String>>>,
    fetch: Recording,
}

impl Setup {
    fn new() -> Setup {
        let dir = tempfile::Builder::new().prefix("bb-card-").tempdir().unwrap();
        let card = unchanged_card();
        std::fs::write(dir.path().join("release.raw"), &card).unwrap();
        let url = url::Url::from_file_path(dir.path().join("release.raw")).unwrap().to_string();
        let blocks = blocks_of(&card, url);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let fetch = Recording { requests: requests.clone() };
        Setup { dir, card, blocks, requests, fetch }
    }
    fn local(&self) -> PathBuf {
        self.dir.path().join("local.raw")
    }
    fn out(&self) -> PathBuf {
        self.dir.path().join("out.raw")
    }
    /// The player's card: the unchanged one with these blocks written over.
    fn played(&self, changed: &[usize]) {
        let mut mine = self.card.clone();
        for &index in changed {
            let end = mine.len().min((index + 1) * BLOCK);
            mine[index * BLOCK..end].fill(0xee);
        }
        std::fs::write(self.local(), mine).unwrap();
    }
    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
    async fn build(&self, opts: BuildOptions<'_>) -> InstallResult<Option<u64>> {
        build_card_from_local(&self.local(), &self.out(), &self.blocks, &self.fetch, opts).await
    }
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

#[tokio::test]
async fn fetches_only_the_blocks_the_players_card_has_differently() {
    let s = Setup::new();
    s.played(&[0, 1, 2, 7, 19, 20, 40]);
    let phases = Mutex::new(Vec::<String>::new());
    let on_progress = |phase: &'static str, current: u64, total: u64| phases.lock().unwrap().push(format!("{phase} {current}/{total}"));
    let fetched = s.build(BuildOptions { on_progress: Some(&on_progress), ..Default::default() }).await.unwrap();
    assert!(read(&s.out()) == s.card);
    // Six whole blocks and the short last one, in four requests by their offsets.
    assert_eq!(fetched, Some((6 * BLOCK + 300) as u64));
    let fetched = fetched.unwrap();
    let mut requests = s.requests();
    requests.sort();
    let mut wanted = vec!["bytes=0-3071", "bytes=7168-8191", "bytes=19456-21503", "bytes=40960-41259"];
    wanted.sort();
    assert_eq!(requests, wanted);
    let phases = phases.into_inner().unwrap();
    assert!(phases[0].starts_with("copy "));
    assert!(phases.contains(&format!("copy {}/{}", s.card.len(), s.card.len())));
    assert_eq!(phases.last().unwrap(), &format!("download {fetched}/{fetched}"));
    // The player's own card is only read.
    assert!(read(&s.local()) != s.card);
}

#[tokio::test]
async fn fetches_nothing_for_a_card_that_was_never_played_on() {
    let s = Setup::new();
    s.played(&[]);
    assert_eq!(s.build(BuildOptions::default()).await.unwrap(), Some(0));
    assert!(s.requests().is_empty());
    assert!(read(&s.out()) == s.card);
}

#[tokio::test]
async fn is_not_tried_with_a_card_of_another_size_one_that_is_mostly_different_or_none() {
    let s = Setup::new();
    assert_eq!(s.build(BuildOptions::default()).await.unwrap(), None);
    std::fs::write(s.local(), &s.card[..4096]).unwrap();
    assert_eq!(s.build(BuildOptions::default()).await.unwrap(), None);
    s.played(&(0..30).collect::<Vec<_>>());
    let said = Mutex::new(Vec::<String>::new());
    let log = |m: &str| said.lock().unwrap().push(m.to_string());
    assert_eq!(s.build(BuildOptions { log: Some(&log), ..Default::default() }).await.unwrap(), None);
    assert!(said.lock().unwrap()[0].contains("differs from the unchanged one in 30 of 41 blocks"));
    assert!(s.requests().is_empty());
    assert!(!s.out().exists());
}

#[tokio::test]
async fn gives_up_when_the_download_is_no_longer_the_listed_card() {
    let s = Setup::new();
    s.played(&[3]);
    let mut other = s.card.clone();
    other[3 * BLOCK..4 * BLOCK].fill(1);
    std::fs::write(s.dir.path().join("release.raw"), other).unwrap();
    let said = Mutex::new(Vec::<String>::new());
    let log = |m: &str| said.lock().unwrap().push(m.to_string());
    assert_eq!(s.build(BuildOptions { log: Some(&log), ..Default::default() }).await.unwrap(), None);
    assert!(said.lock().unwrap()[0].contains("is not the card it was"));
    assert!(!s.out().exists());
}

#[tokio::test]
async fn stops_when_cancelled() {
    let s = Setup::new();
    s.played(&[3]);
    let abort = AbortController::new();
    abort.abort();
    let signal = abort.signal();
    assert!(s.build(BuildOptions { signal: Some(&signal), ..Default::default() }).await.is_err());
    assert!(!s.out().exists());
}

#[test]
fn asks_for_runs_of_blocks_none_longer_than_one_request() {
    assert_eq!(
        block_runs(&[1, 2, 3, 9, 11, 12], BLOCK as u64),
        vec![BlockRun { first: 1, count: 3 }, BlockRun { first: 9, count: 1 }, BlockRun { first: 11, count: 2 }]
    );
    // 8 MB at most at once: 32 blocks of 256 KiB.
    let long = block_runs(&(0..70).collect::<Vec<_>>(), 256 * 1024);
    assert_eq!(long.iter().map(|run| run.count).collect::<Vec<_>>(), vec![32, 32, 6]);
}

#[test]
fn has_the_block_list_of_the_card_brawlback_requires() {
    let blocks = pplus_card_blocks();
    assert_eq!(blocks.sha256, BRAWLBACK_PPLUS_CARD.sha256);
    assert_eq!(blocks.bytes, BRAWLBACK_PPLUS_CARD.bytes);
    assert_eq!(blocks.hashes.len() as u64, blocks.bytes.div_ceil(blocks.block_bytes) * blocks.hash_bytes as u64);
    assert!(blocks.url.starts_with("https://github.com/Project-Plus-Development-Team/PPlusReleases/"));
    assert_eq!(hex::encode(Sha256::digest(&blocks.hashes[..])), "896da4add2387d878e93657a62d7dcada24297bb5f4d7ed6fa411b248427eada");
}

fn file_url(path: PathBuf) -> String {
    url::Url::from_file_path(path).unwrap().to_string()
}

fn card_options(s: &Setup) -> ppo_brawlback::install::EnsureCardOptions {
    ppo_brawlback::install::EnsureCardOptions {
        fetch: Some(Arc::new(Recording { requests: s.requests.clone() })),
        card: Some(ppo_brawlback::install::CardImage2 { bytes: s.blocks.bytes as f64, sha256: s.blocks.sha256.to_string() }),
        blocks: Some(Some(s.blocks.clone())),
        pplus_zip_url: Some(file_url(s.dir.path().join("no-such.zip"))),
        ..Default::default()
    }
}

#[tokio::test]
async fn is_how_the_set_up_gets_the_card_when_the_player_has_one_no_whole_download() {
    let s = Setup::new();
    s.played(&[5, 6]);
    let files = ppo_brawlback::install::BrawlbackFiles::new(s.dir.path().join("brawlback").to_string_lossy(), "Dolphin.exe");
    let said = Arc::new(Mutex::new(Vec::<String>::new()));
    let jobs = Arc::new(Mutex::new(std::collections::BTreeSet::<String>::new()));
    let mut opts = card_options(&s);
    // Nothing else to fall back to here: a whole download would fail the test.
    opts.latest_card_url = Some(file_url(s.dir.path().join("no-such.raw")));
    let j = jobs.clone();
    opts.on_progress = Some(Arc::new(move |phase: &str, _, _| {
        j.lock().unwrap().insert(phase.to_string());
    }));
    let l = said.clone();
    opts.log = Some(Arc::new(move |m: &str| l.lock().unwrap().push(m.to_string())));
    ppo_brawlback::install::ensure_card(&files, Some(&s.local().to_string_lossy()), opts).await.unwrap();
    assert_eq!(std::fs::read(files.card()).unwrap(), s.card);
    assert_eq!(s.requests(), vec!["bytes=5120-7167".to_string()]);
    assert_eq!(*said.lock().unwrap(), vec!["Brawlback's SD card was built from the one here: 0 MB fetched".to_string()]);
    assert_eq!(jobs.lock().unwrap().iter().cloned().collect::<Vec<_>>(), vec!["copy", "download", "verify"]);
    let state = files.read_state().await;
    assert_eq!(ppo_brawlback::jsv::as_string(ppo_brawlback::jsv::get(state.card.as_ref().unwrap(), "sha256")), Some(&*s.blocks.sha256));
}

#[tokio::test]
async fn falls_back_to_the_whole_download_when_the_card_here_cant_be_built_from() {
    let s = Setup::new();
    s.played(&(0..35).collect::<Vec<_>>());
    let files = ppo_brawlback::install::BrawlbackFiles::new(s.dir.path().join("brawlback").to_string_lossy(), "Dolphin.exe");
    let mut opts = card_options(&s);
    opts.latest_card_url = Some(s.blocks.url.to_string());
    ppo_brawlback::install::ensure_card(&files, Some(&s.local().to_string_lossy()), opts).await.unwrap();
    assert_eq!(std::fs::read(files.card()).unwrap(), s.card);
}