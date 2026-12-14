//! game_assets.test.ts ("game assets").

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ppo_game_assets::game_assets_manager::{
    extract_fn, fill_missing_fn, source_resolver, DiscSource, GameAssetsManager, NeedsFill, Sources,
};
use ppo_game_assets::protocol::{resolve_asset_path, resolve_scheme_path};
use ppo_game_assets::types::GameAssetsStatus;
use ppo_ipc::IpcError;
use serde_json::{json, Value};

use crate::common::{join, Scratch};

fn manifest(disc: &str) -> Value {
    json!({
        "schemaVersion": 1,
        "extractedAt": "2026-10-06T00:00:00.000Z",
        "sources": { "disc": disc },
        "textures": {},
        "fonts": {},
        "stocks": {},
        "missing": [],
    })
}

fn scratch() -> Scratch {
    Scratch::new("ppo-assets-")
}

fn folder(path: &str) -> Sources {
    Sources { disc: DiscSource::Folder { path: path.to_string() }, sd_raw_path: None }
}

#[test]
fn serves_only_files_inside_the_cache() {
    let dir = scratch();
    let root = dir.path(&["theme"]);
    assert_eq!(
        resolve_asset_path(&root, "game-asset://cache/textures/button.png").unwrap(),
        Some(join(&[&root, "textures", "button.png"]))
    );
    assert_eq!(
        resolve_asset_path(&root, "game-asset://cache/../secret.txt").unwrap(),
        Some(join(&[&root, "secret.txt"]))
    );
    assert_eq!(resolve_asset_path(&root, "game-asset://cache/%2e%2e%2fsecret.txt").unwrap(), None);
    assert_eq!(resolve_asset_path(&root, "game-asset://other/x.png").unwrap(), None);
}

#[test]
fn serves_the_launchers_page_app_launcher_main_app_scheme_ts_only_from_its_folder() {
    let dir = scratch();
    let root = dir.path(&["renderer"]);
    assert_eq!(
        resolve_scheme_path(&root, "app://launcher/index.html", "launcher").unwrap(),
        Some(join(&[&root, "index.html"]))
    );
    assert_eq!(
        resolve_scheme_path(&root, "app://launcher/i18n/en.json?x=1", "launcher").unwrap(),
        Some(join(&[&root, "i18n", "en.json"]))
    );
    assert_eq!(resolve_scheme_path(&root, "app://launcher/%2e%2e%2fmain%2fapp.js", "launcher").unwrap(), None);
    assert_eq!(resolve_scheme_path(&root, "app://launcher/", "launcher").unwrap(), Some(root.clone()));
    assert_eq!(resolve_scheme_path(&root, "app://cache/index.html", "launcher").unwrap(), None);
}

#[tokio::test]
async fn keeps_the_fallback_look_until_a_disc_is_set_then_extracts_once_and_reuses_the_cache() {
    let dir = scratch();
    let cache_dir = dir.path(&["theme"]);
    let disc_folder = dir.path(&["files"]);
    std::fs::create_dir(&disc_folder).unwrap();
    let disc: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let extractions = Arc::new(AtomicUsize::new(0));
    let extract = {
        let extractions = extractions.clone();
        extract_fn(move |opts| {
            let extractions = extractions.clone();
            async move {
                extractions.fetch_add(1, Ordering::SeqCst);
                let m = manifest(opts.disc.path());
                std::fs::write(join(&[&opts.cache_dir, "manifest.json"]), serde_json::to_string(&m).unwrap()).unwrap();
                Ok(m)
            }
        })
    };
    let resolve = {
        let disc = disc.clone();
        source_resolver(move || {
            let disc = disc.lock().unwrap().clone();
            async move { Ok(disc.map(|d| folder(&d))) }
        })
    };

    let manager = GameAssetsManager::new(&cache_dir, resolve.clone(), extract.clone(), None, None);
    assert_eq!(manager.refresh(false).await.unwrap().status, GameAssetsStatus::None);
    assert_eq!(extractions.load(Ordering::SeqCst), 0);

    *disc.lock().unwrap() = Some(disc_folder.clone());
    let ready = manager.refresh(false).await.unwrap();
    assert_eq!(ready.status, GameAssetsStatus::Ready);
    ppo_common::assert_json_eq!(ready.manifest["sources"]["disc"], json!(disc_folder));
    assert_eq!(extractions.load(Ordering::SeqCst), 1);

    // A new process with the same sources loads the cached manifest.
    let again = GameAssetsManager::new(&cache_dir, resolve.clone(), extract.clone(), None, None).refresh(false).await.unwrap();
    assert_eq!(again.status, GameAssetsStatus::Ready);
    assert_eq!(extractions.load(Ordering::SeqCst), 1);
    let sources: Value =
        serde_json::from_str(&std::fs::read_to_string(join(&[&cache_dir, "sources.json"])).unwrap()).unwrap();
    ppo_common::assert_json_eq!(sources["disc"]["path"], json!(disc_folder));

    manager.refresh(true).await.unwrap();
    assert_eq!(extractions.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn reports_extraction_failures_and_falls_back() {
    let dir = scratch();
    let extract = extract_fn(|_opts| async { Err(IpcError::new("DolphinTool not found")) });
    let root = dir.dir();
    let manager = GameAssetsManager::new(
        dir.path(&["theme"]),
        source_resolver(move || {
            let root = root.clone();
            async move { Ok(Some(folder(&root))) }
        }),
        extract,
        None,
        None,
    );
    let state = manager.refresh(false).await.unwrap();
    assert_eq!(state.status, GameAssetsStatus::Error);
    assert!(state.manifest.is_null());
    assert!(state.error.unwrap().contains("DolphinTool"));
}

#[tokio::test]
async fn adds_the_sounds_item_and_stage_icons_to_a_cache_from_before_they_existed_instead_of_extracting_again() {
    let dir = scratch();
    let cache_dir = dir.path(&["theme"]);
    let root = dir.dir();
    let resolve = {
        let root = root.clone();
        source_resolver(move || {
            let root = root.clone();
            async move { Ok(Some(folder(&root))) }
        })
    };
    let extractions = Arc::new(AtomicUsize::new(0));
    let extract = {
        let extractions = extractions.clone();
        extract_fn(move |opts| {
            let extractions = extractions.clone();
            async move {
                extractions.fetch_add(1, Ordering::SeqCst);
                let m = manifest(opts.disc.path()); // an older launcher's manifest: no sounds
                std::fs::write(join(&[&opts.cache_dir, "manifest.json"]), serde_json::to_string(&m).unwrap()).unwrap();
                Ok(m)
            }
        })
    };
    GameAssetsManager::new(&cache_dir, resolve.clone(), extract.clone(), None, None).refresh(false).await.unwrap();
    assert_eq!(extractions.load(Ordering::SeqCst), 1);

    let fills: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let fill = {
        let fills = fills.clone();
        fill_missing_fn(move |opts| {
            let fills = fills.clone();
            async move {
                fills.lock().unwrap().push(opts.cache_dir.clone());
                let file = join(&[&opts.cache_dir, "manifest.json"]);
                let mut m: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
                m["sounds"] = json!({ "invite": { "file": "sounds/invite.wav", "origin": "disc", "durationMs": 1081 } });
                m["items"] = json!({ "0": { "file": "items/0.png", "name": "Smash Ball" } });
                m["stages"] = json!({ "1": { "file": "stages/1.png", "name": "Battlefield" } });
                std::fs::write(&file, serde_json::to_string(&m).unwrap()).unwrap();
                Ok(Some(m))
            }
        })
    };
    let state = GameAssetsManager::new(&cache_dir, resolve.clone(), extract.clone(), Some(fill.clone()), None)
        .refresh(false)
        .await
        .unwrap();
    assert_eq!(state.status, GameAssetsStatus::Ready);
    ppo_common::assert_json_eq!(state.manifest["sounds"]["invite"]["file"], json!("sounds/invite.wav"));
    ppo_common::assert_json_eq!(state.manifest["items"]["0"]["file"], json!("items/0.png"));
    ppo_common::assert_json_eq!(state.manifest["stages"]["1"]["file"], json!("stages/1.png"));
    assert_eq!(extractions.load(Ordering::SeqCst), 1);
    assert_eq!(*fills.lock().unwrap(), vec![cache_dir.clone()]);

    // Filled once: the next start loads the cache as it is.
    let next = GameAssetsManager::new(&cache_dir, resolve.clone(), extract.clone(), Some(fill.clone()), None)
        .refresh(false)
        .await
        .unwrap();
    ppo_common::assert_json_eq!(next.manifest["sounds"]["invite"]["durationMs"], json!(1081));
    assert_eq!(fills.lock().unwrap().len(), 1);

    // Sounds the catalog has changed since (needsFill): filled again, still without a full extraction.
    let needs_fill: NeedsFill = Arc::new(|m: &Value| Ok(m.get("sounds").is_some()));
    let outdated =
        GameAssetsManager::new(&cache_dir, resolve.clone(), extract.clone(), Some(fill.clone()), Some(needs_fill))
            .refresh(false)
            .await
            .unwrap();
    assert_eq!(outdated.status, GameAssetsStatus::Ready);
    assert_eq!(fills.lock().unwrap().len(), 2);
    assert_eq!(extractions.load(Ordering::SeqCst), 1);

    // A failing fill keeps the cached look.
    std::fs::write(join(&[&cache_dir, "manifest.json"]), serde_json::to_string(&manifest(&root)).unwrap()).unwrap();
    let failing = GameAssetsManager::new(
        &cache_dir,
        resolve.clone(),
        extract.clone(),
        Some(fill_missing_fn(|_opts| async { Err(IpcError::new("no DolphinTool")) })),
        None,
    )
    .refresh(false)
    .await
    .unwrap();
    assert_eq!(failing.status, GameAssetsStatus::Ready);
    ppo_common::assert_json_eq!(failing.manifest["sources"]["disc"], json!(root));
}
