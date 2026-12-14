//! pplus_versions.test.ts.

use crate::support::{exists, join, read_on_card, write_on_card, TempDir};
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern, EmptyFat32};
use ppo_common::fetch_error::JsError;
use ppo_common::pplus_releases::replay_pplus_release;
use ppo_dolphin_install::error::PPlusVersionErrorCode;
use ppo_dolphin_install::fetch::{Body, Fetch, Request, Response};
use ppo_dolphin_install::pplus_versions::*;
use ppo_dolphin_install::sd_card::{sha256, PluginBinary};
use ppo_dolphin_install::{BoxFuture, InstallError, InstallResult};
use serde_json::{json, Value};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type Files = Vec<(&'static str, Vec<u8>)>;

// Two releases: v1 (older, for replays) and v2 (the launcher's). v2 changed the codeset and a
// fighter, added one file and removed one.
fn v1() -> Files {
    vec![
        ("/Project+/NETPLAY.GCT", b"codeset v1".to_vec()),
        ("/Project+/pf/fighter/knuckles/FitKnuckles09.pac", pattern(3000, 1)),
        ("/Project+/pf/plugins/Physics.rel", b"physics".to_vec()),
        ("/Project+/pf/sound/same.brstm", pattern(2000, 4)),
        // (P+ really has names with ".." in them.)
        ("/Project+/pf/sound/strm/2.00 a.m..brstm", pattern(1000, 5)),
    ]
}
fn v2() -> Files {
    vec![
        ("/Project+/NETPLAY.GCT", b"codeset v2, longer".to_vec()),
        ("/Project+/pf/fighter/knuckles/FitKnuckles09.pac", pattern(2900, 2)),
        ("/DO NOT USE THIS BUILD ON WII.txt", b"added in v2".to_vec()),
        ("/Project+/pf/sound/same.brstm", pattern(2000, 4)),
        ("/Project+/pf/sound/strm/2.00 a.m..brstm", pattern(1000, 5)),
    ]
}
fn players_own() -> Vec<u8> {
    pattern(5000, 3)
}
fn file<'a>(files: &'a Files, path: &str) -> &'a Vec<u8> {
    &files.iter().find(|(p, _)| *p == path).unwrap().1
}

fn manifest(release: &str, files: &Files) -> Vec<u8> {
    let listed: Vec<Value> = files.iter().map(|(p, d)| json!({ "path": p, "sha256": sha256(d), "size": d.len() })).collect();
    json!({ "v": 1, "release": release, "probe": { "path": "/Project+/NETPLAY.GCT", "sha256": sha256(file(files, "/Project+/NETPLAY.GCT")) }, "files": listed })
        .to_string()
        .into_bytes()
}

fn deflate_sync(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

struct Bytes(Option<Vec<u8>>);

impl Body for Bytes {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        let piece = self.0.take();
        Box::pin(async move { Ok(piece) })
    }
}

/// The hosted folder (tools/pplus_packs/make_packs.py's layout), served by a fake fetch.
struct Hosted {
    files: Mutex<Vec<(String, Vec<u8>)>>,
    requests: Mutex<Vec<String>>,
    online: AtomicBool,
}

impl Hosted {
    fn new() -> Arc<Hosted> {
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let (m1, m2) = (manifest("v1.0", &v1()), manifest("v2.0", &v2()));
        files.push(("releases/v1.0.json".to_owned(), m1.clone()));
        files.push(("releases/v2.0.json".to_owned(), m2.clone()));
        let (mut raw, mut z) = (0, 0);
        let newer = v2();
        for (p, d) in v1() {
            let other = newer.iter().find(|(q, _)| *q == p).map(|(_, d)| d.clone()).unwrap_or_default();
            if sha256(&other) != sha256(&d) {
                let c = deflate_sync(&d);
                raw += d.len();
                z += c.len();
                files.push((format!("blobs/{}.zlib", sha256(&d)), c));
            }
        }
        let entry = |release: &str, m: &[u8], bytes: usize, down: usize| {
            json!({ "release": release, "manifest": format!("releases/{release}.json"), "sha256": sha256(m), "files": 4, "filesFromNewest": 0, "bytesFromNewest": bytes, "downloadFromNewest": down })
        };
        let index = json!({ "v": 1, "newest": "v2.0", "blobs": "blobs/{sha256}.zlib", "releases": [entry("v1.0", &m1, raw, z), entry("v2.0", &m2, 0, 0)] });
        files.push(("index.json".to_owned(), index.to_string().into_bytes()));
        Arc::new(Hosted { files: Mutex::new(files), requests: Mutex::default(), online: AtomicBool::new(true) })
    }

    fn get(&self, rel: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().iter().find(|(name, _)| name == rel).map(|(_, body)| body.clone())
    }

    fn blob_requests(&self) -> usize {
        self.requests.lock().unwrap().iter().filter(|r| r.starts_with("blobs/")).count()
    }
}

impl Fetch for Hosted {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move {
            let rel = request.url.replace("https://example.test/pplus/", "");
            self.requests.lock().unwrap().push(rel.clone());
            if !self.online.load(Ordering::Relaxed) {
                return Err(InstallError::new("offline"));
            }
            let (status, body) = match self.get(&rel) {
                Some(body) => (200, body),
                None => (404, b"not found".to_vec()),
            };
            Ok(Response { status, status_text: String::new(), url: String::new(), headers: Vec::new(), body: Some(Box::new(Bytes(Some(body)))) })
        })
    }
}

fn card(file: &str, files: &Files) {
    make_empty_fat32_image(file, EmptyFat32::default()).unwrap();
    for (p, data) in files {
        write_on_card(file, p, data);
    }
}

fn plugin() -> PluginBinary {
    PluginBinary { data: b"plugin bytes".to_vec(), sha256: sha256(b"plugin bytes"), source: "test".to_owned() }
}

/// The `beforeEach`.
struct Case {
    dir: TempDir,
    user_card: String,
    host: Arc<Hosted>,
    versions: PPlusVersions,
}

impl Case {
    fn new() -> Case {
        let dir = TempDir::new("pplus-versions-");
        let user_card = dir.join(&["User", "Wii", "sd.raw"]);
        std::fs::create_dir_all(dir.join(&["User", "Wii"])).unwrap();
        let mut files = v2();
        files.push(("/Project+/pf/fighter/mario/FitMario00.pac", players_own()));
        card(&user_card, &files);
        let host = Hosted::new();
        let versions = Case::versions_at(&dir.join(&["pplus-versions"]), &host);
        Case { dir, user_card, host, versions }
    }

    fn versions_at(root: &str, host: &Arc<Hosted>) -> PPlusVersions {
        PPlusVersions::new(PPlusVersionsOptions {
            base_url: Some("https://example.test/pplus/".to_owned()),
            fetch: Some(host.clone()),
            ..PPlusVersionsOptions::new(root, "v2.0")
        })
    }
}

fn code(err: &InstallError) -> Option<&'static str> {
    err.pplus_version_code().map(PPlusVersionErrorCode::as_str)
}

// describe("PPlusVersions")

#[tokio::test]
async fn plans_the_files_that_turn_the_current_releases_card_into_the_older_ones() {
    let c = Case::new();
    let plan = c.versions.plan("v1.0").await.unwrap();
    let mut written: Vec<&str> = plan.write.iter().map(|f| f.path.as_str()).collect();
    written.sort_unstable();
    assert_eq!(written, ["/Project+/NETPLAY.GCT", "/Project+/pf/fighter/knuckles/FitKnuckles09.pac", "/Project+/pf/plugins/Physics.rel"]);
    assert_eq!(plan.remove, ["/DO NOT USE THIS BUILD ON WII.txt"]);
}

#[tokio::test]
async fn downloads_only_the_differing_files_then_makes_a_card_of_the_older_release_with_the_players_own_files_and_the_plugin() {
    let c = Case::new();
    let before = c.versions.state("v1.0").await;
    assert_eq!((before.files_ready, before.card_ready, before.playable), (false, false, false));
    assert!(before.download_bytes > 0.0);
    let err = c.versions.card("v1.0", &c.user_card, &plugin(), CardOptions::default()).await.unwrap_err();
    assert!(err.pplus_version_code().is_some());

    let progress: Arc<Mutex<Vec<f64>>> = Arc::default();
    let seen = progress.clone();
    assert_eq!(c.versions.download("v1.0", Some(Arc::new(move |current, _total| seen.lock().unwrap().push(current))), None).await.unwrap(), 3);
    assert_eq!(c.host.blob_requests(), 3);
    // (In compressed bytes: what the index says the download is.)
    let index: Value = serde_json::from_slice(&c.host.get("index.json").unwrap()).unwrap();
    assert_eq!(progress.lock().unwrap().last().copied(), index["releases"][0]["downloadFromNewest"].as_f64());
    assert!(c.versions.state("v1.0").await.files_ready);
    // Nothing more to fetch the second time.
    assert_eq!(c.versions.download("v1.0", None, None).await.unwrap(), 0);

    let result = c.versions.card("v1.0", &c.user_card, &plugin(), CardOptions::default()).await.unwrap();
    assert_eq!(result.action.as_str(), "copied");
    let old = v1();
    for path in ["/Project+/NETPLAY.GCT", "/Project+/pf/fighter/knuckles/FitKnuckles09.pac", "/Project+/pf/plugins/Physics.rel"] {
        assert!(read_on_card(&result.image, path).as_ref() == Some(file(&old, path)), "{path}");
    }
    assert_eq!(read_on_card(&result.image, "/DO NOT USE THIS BUILD ON WII.txt"), None);
    assert!(read_on_card(&result.image, "/Project+/pf/fighter/mario/FitMario00.pac") == Some(players_own()));
    // The player's own card is untouched.
    assert!(read_on_card(&c.user_card, "/Project+/NETPLAY.GCT").as_ref() == Some(file(&v2(), "/Project+/NETPLAY.GCT")));
    assert!(c.versions.state("v1.0").await.card_ready);
    assert_eq!(c.versions.card("v1.0", &c.user_card, &plugin(), CardOptions::default()).await.unwrap().action.as_str(), "unchanged");
}

#[tokio::test]
async fn keeps_the_old_releases_files_when_a_card_update_overwrites_them_no_download_afterwards() {
    let c = Case::new();
    let old_card = c.dir.join(&["old.raw"]);
    card(&old_card, &v1());
    let paths = ["/Project+/NETPLAY.GCT", "/Project+/pf/fighter/knuckles/FitKnuckles09.pac", "/Project+/pf/plugins/Physics.rel"].map(str::to_owned);
    assert_eq!(c.versions.keep_replaced_files(&old_card, &paths, Some(("v1.0", "v2.0"))).await.unwrap(), 3);
    let state = c.versions.state("v1.0").await;
    assert!(state.files_ready);
    // How they came: Settings > Mod Versions says so under the release.
    let kept = state.kept.unwrap();
    ppo_common::assert_json_eq!((&kept["reason"], &kept["to"]), (&json!("update"), &json!("v2.0")));
    assert_eq!(c.versions.download("v1.0", None, None).await.unwrap(), 0);
    assert_eq!(c.host.blob_requests(), 0);
}

#[tokio::test]
async fn notes_how_a_releases_files_came_keeps_the_first_way_and_forgets_it_with_the_release() {
    let c = Case::new();
    let note = |reason: KeptReason, at: &str| KeptNote { reason, at: at.to_owned(), to: None };
    c.versions.download("v1.0", None, None).await.unwrap();
    c.versions.note_kept("v1.0", &note(KeptReason::Replay, "2026-12-03T10:00:00.000Z")).await.unwrap();
    c.versions.note_kept("v1.0", &note(KeptReason::Download, "2026-12-04T10:00:00.000Z")).await.unwrap();
    ppo_common::assert_json_eq!(c.versions.state("v1.0").await.kept, Some(json!({ "reason": "replay", "at": "2026-12-03T10:00:00.000Z" })));
    c.versions.remove("v1.0").await.unwrap();
    assert_eq!(c.versions.state("v1.0").await.kept, None);
    c.versions.download("v1.0", None, None).await.unwrap();
    c.versions.note_kept("v1.0", &note(KeptReason::Download, "2026-12-05T10:00:00.000Z")).await.unwrap();
    assert_eq!(c.versions.state("v1.0").await.kept.unwrap()["reason"], "download");
}

#[tokio::test]
async fn takes_the_files_from_a_project_plus_folder_of_that_release_on_this_pc() {
    let c = Case::new();
    let folder = c.dir.join(&["Project+ v1 Netplay", "User", "Wii"]);
    std::fs::create_dir_all(&folder).unwrap();
    card(&join(&[&folder, "sd.raw"]), &v1());
    let found = find_project_plus_card(&c.dir.join(&["Project+ v1 Netplay"])).await;
    assert_eq!(found, Some(join(&[&folder, "sd.raw"])));
    assert_eq!(c.versions.import_from_card("v1.0", &found.unwrap()).await.unwrap(), ImportResult { needed: 3, found: 3, missing: 0 });
    assert!(c.versions.state("v1.0").await.files_ready);
    // A card of another release gives nothing.
    let other = Case::versions_at(&c.dir.join(&["other"]), &c.host);
    assert_eq!(other.import_from_card("v1.0", &c.user_card).await.unwrap().found, 0);
}

#[tokio::test]
async fn refuses_a_damaged_download_and_works_offline_from_what_it_has() {
    let c = Case::new();
    {
        let mut files = c.host.files.lock().unwrap();
        let blob = files.iter_mut().find(|(name, _)| name.starts_with("blobs/")).unwrap();
        blob.1 = deflate_sync(b"not the file");
    }
    let err = c.versions.download("v1.0", None, None).await.unwrap_err();
    assert_eq!(code(&err), Some("damaged"));

    c.host.online.store(false, Ordering::Relaxed);
    let offline = Case::versions_at(&c.dir.join(&["pplus-versions"]), &c.host);
    // The index and manifests on disk still say what is needed.
    assert_eq!(offline.plan("v1.0").await.unwrap().write.len(), 3);
    let err = offline.download("v1.0", None, None).await.unwrap_err();
    assert_eq!(code(&err), Some("offline"));
}

#[tokio::test]
async fn does_not_make_a_card_from_a_card_that_is_not_on_the_launchers_release() {
    let c = Case::new();
    let old_card = c.dir.join(&["old.raw"]);
    card(&old_card, &v1());
    c.versions.download("v1.0", None, None).await.unwrap();
    let err = c.versions.card("v1.0", &old_card, &plugin(), CardOptions::default()).await.unwrap_err();
    assert_eq!(code(&err), Some("card-unknown"));
}

#[tokio::test]
async fn removes_a_releases_card_and_files() {
    let c = Case::new();
    c.versions.download("v1.0", None, None).await.unwrap();
    c.versions.card("v1.0", &c.user_card, &plugin(), CardOptions::default()).await.unwrap();
    c.versions.remove("v1.0").await.unwrap();
    let state = c.versions.state("v1.0").await;
    assert_eq!((state.files_ready, state.card_ready), (false, false));
    assert!(!exists(&c.versions.card_dir("v1.0")));
}

// describe("replayPPlusRelease")

#[test]
fn takes_build_pplus_else_the_launcher_build_that_recorded_it() {
    assert_eq!(replay_pplus_release(Some("v3.2.1"), Some("v0.1.50")).as_deref(), Some("v3.2.1"));
    assert_eq!(replay_pplus_release(None, Some("v0.1.70")).as_deref(), Some("v3.2.0"));
    assert_eq!(replay_pplus_release(None, Some("v0.1.89")).as_deref(), Some("v3.2.0"));
    assert_eq!(replay_pplus_release(None, Some("v0.1.90")).as_deref(), Some("v3.2.1"));
    assert_eq!(replay_pplus_release(None, Some("v0.1.120")).as_deref(), Some("v3.2.1"));
    // A development build (a commit hash): unknown.
    assert_eq!(replay_pplus_release(None, Some("ec0a8220")), None);
    assert_eq!(replay_pplus_release(Some("3.2.0; rm -rf"), Some("x")), None);
}
