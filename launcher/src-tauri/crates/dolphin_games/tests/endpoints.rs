//! The games store's endpoints, through the registry as the bridge calls them, with the Dolphin
//! manager and the mods manager stood in for.

mod common;

use common::*;
use futures::future::BoxFuture;
use ppo_dolphin_games::games::GamesOptions;
use ppo_dolphin_games::ipc::*;
use ppo_dolphin_games::setup::{catalog_url_for, setup, CatalogNewestHook, GameReleasesHook, GamesDolphin, GamesMods, GamesSetup};
use ppo_dolphin_games::types::InstalledGame;
use ppo_dolphin_games::GamesResult;
use ppo_ipc::{Events, RecordedEvents, Registry};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Calls(Mutex<Vec<String>>);

impl Calls {
    fn push(&self, s: impl Into<String>) {
        self.0.lock().unwrap().push(s.into());
    }
    fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

struct Dolphin {
    folder: String,
    running: Mutex<Option<String>>,
    calls: Arc<Calls>,
    releases: Mutex<Option<GameReleasesHook>>,
}

impl GamesDolphin for Dolphin {
    fn netplay_folder(&self) -> String {
        self.folder.clone()
    }
    fn running_catalog_id(&self) -> Option<String> {
        self.running.lock().unwrap().clone()
    }
    fn set_game_releases(&self, hook: GameReleasesHook) {
        *self.releases.lock().unwrap() = Some(hook);
    }
    fn start_card_migration(&self) -> BoxFuture<'static, Result<(), String>> {
        self.calls.push("startCardMigration");
        Box::pin(async { Ok(()) })
    }
}

struct Mods {
    calls: Arc<Calls>,
    newest: Mutex<Option<CatalogNewestHook>>,
}

impl GamesMods for Mods {
    fn set_catalog_games(&self, list: Vec<InstalledGame>, removed: Option<String>) -> BoxFuture<'static, GamesResult<()>> {
        self.calls.push(format!("setCatalogGames {:?} {:?}", list.iter().map(|g| (g.id.clone(), g.partial)).collect::<Vec<_>>(), removed));
        Box::pin(async { Ok(()) })
    }
    fn player_cards_of(&self, card_root: Option<String>, launcher_sha256: Option<String>) -> BoxFuture<'static, GamesResult<Vec<String>>> {
        self.calls.push(format!("playerCardsOf {card_root:?} {}", launcher_sha256.is_some()));
        Box::pin(async { Ok(vec![]) })
    }
    fn running_catalog_id(&self) -> Option<String> {
        None
    }
    fn set_catalog_newest(&self, hook: CatalogNewestHook) {
        *self.newest.lock().unwrap() = Some(hook);
    }
}

async fn call(registry: &Registry, channel: &str, payload: Value) -> Result<Value, String> {
    registry.invoke(channel, payload).expect("a handler").await.map_err(|e| e.js_string())
}

#[test]
fn the_catalog_is_beside_the_sites_downloads() {
    assert_eq!(catalog_url_for("https://brawl.online//"), "https://brawl.online/downloads/games/catalog.json");
    assert_eq!(catalog_url_for("http://127.0.0.1:8080"), "http://127.0.0.1:8080/downloads/games/catalog.json");
}

#[tokio::test]
async fn every_channel_answers_as_recorded() {
    let dir = TempDir::new("games-endpoints-");
    let card = make_card(8, 5, 0);
    let launcher = b"launcher of 1".to_vec();
    let pack = make_pack(&card, 1 << 30);
    let store = FakeStore::new(vec![
        ("https://store.test/downloads/games/rex/launcher.bin".into(), launcher.clone()),
        ("https://store.test/downloads/games/rex/card.index".into(), pack.index.clone()),
        ("https://store.test/downloads/games/rex/card.pack.000".into(), pack.parts[0].clone()),
    ]);
    let catalog = json!({ "format": 1, "games": [{
        "id": "rex", "name": "REX", "release": "1", "disc": "RSBE01",
        "launcher": { "name": "REX Launcher.elf", "file": "rex/launcher.bin", "bytes": launcher.len(), "sha256": sha(&launcher) },
        "card": { "bytes": card.len(), "packedBytes": pack.parts[0].len(),
            "index": { "file": "rex/card.index", "bytes": pack.index.len(), "sha256": sha(&pack.index) },
            "parts": [{ "file": "rex/card.pack.000", "bytes": pack.parts[0].len() }] },
    }] })
    .to_string();
    let asked_urls = Arc::new(Calls::default());
    let a = asked_urls.clone();
    let mut base = GamesOptions::new(String::new, "");
    base.fetch = Some(Arc::new(FnFetch(move |url: &str, _| {
        a.push(url);
        Ok(response(200, vec![], catalog.clone().into_bytes()))
    })));
    base.fetch_range = Some(store.fetch_range());
    base.free_bytes = Some(Arc::new(|_| Box::pin(async { None })));

    let calls = Arc::new(Calls::default());
    let dolphin = Arc::new(Dolphin { folder: dir.path("netplay"), running: Mutex::new(None), calls: calls.clone(), releases: Mutex::new(None) });
    let mods = Arc::new(Mods { calls: calls.clone(), newest: Mutex::new(None) });
    let opened = Arc::new(Calls::default());
    let o = opened.clone();
    let recorded = RecordedEvents::new();
    let mut registry = Registry::new();
    let handle = setup(
        &mut registry,
        Events::new(recorded.clone()),
        GamesSetup {
            dolphin: dolphin.clone(),
            mods: mods.clone(),
            site: "https://store.test/".into(),
            open_path: Arc::new(move |p| {
                o.push(p);
                Box::pin(async { String::new() })
            }),
            env: Arc::new(|_| None),
            is_packaged: true,
            base: Some(base),
        },
    );
    let mut channels = registry.channels();
    channels.sort();
    assert_eq!(
        channels,
        ["games_cancel", "games_getState", "games_install", "games_installRelease", "games_onDisk", "games_openFolder", "games_remove", "games_removeRelease"]
    );
    assert!(dolphin.releases.lock().unwrap().is_some());
    assert!(mods.newest.lock().unwrap().is_some());

    // The start, once the app is ready: the card migration, then the games here (none) told to the
    // mods manager.
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert!(calls.all().is_empty());
    handle.when_ready();
    for _ in 0..100 {
        if calls.all().len() >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(calls.all()[..2], ["startCardMigration".to_owned(), "setCatalogGames [] None".to_owned()]);

    let state = call(&registry, GAMES_GET_STATE, json!({ "refresh": false })).await.unwrap();
    let keys: Vec<&String> = state.as_object().unwrap().keys().collect();
    let mut sorted_keys = keys.clone();
    sorted_keys.sort();
    assert_eq!(sorted_keys, ["catalog", "coversUrl", "error", "games", "icons", "job", "queued"]);
    assert_eq!(state["catalog"], "ready");
    assert_eq!(state["coversUrl"], "https://store.test/downloads/games/covers/");
    assert_eq!(state["games"][0]["status"], "notInstalled");
    ppo_common::assert_json_eq!(state["job"], Value::Null);
    assert_eq!(asked_urls.all()[0], "https://store.test/downloads/games/catalog.json");

    // Installing while a room plays it is refused, as a failed install.
    *dolphin.running.lock().unwrap() = Some("rex".into());
    let refused = call(&registry, GAMES_INSTALL, json!({ "id": "rex" })).await.unwrap();
    ppo_common::assert_json_eq!(refused, json!({ "ok": false, "cancelled": false, "message": "Close the game first." }));
    assert_eq!(call(&registry, GAMES_REMOVE, json!({ "id": "rex" })).await.unwrap_err(), "Error: Close the game first.");
    *dolphin.running.lock().unwrap() = None;

    let done = call(&registry, GAMES_INSTALL, json!({ "id": "rex" })).await.unwrap();
    assert_eq!(done["ok"], true);
    assert_eq!(done["state"]["games"][0]["status"], "installed");
    assert!(calls.all().iter().any(|c| c == "playerCardsOf None true"));
    assert!(calls.all().iter().any(|c| c == "setCatalogGames [(\"rex\", None)] None"));
    // The page heard of it.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let events = recorded.take();
    assert!(!events.is_empty() && events.iter().all(|(c, _)| c == GAMES_STATE));
    assert!(events.iter().any(|(_, s)| s["games"][0]["status"] == "installed"));

    let unknown = call(&registry, GAMES_INSTALL, json!({ "id": "nope" })).await.unwrap();
    ppo_common::assert_json_eq!(unknown, json!({ "ok": false, "cancelled": false, "message": "This game is not in the list of games any more." }));
    let release = call(&registry, GAMES_INSTALL_RELEASE, json!({ "id": "rex", "release": "0.9" })).await.unwrap();
    ppo_common::assert_json_eq!(release, json!({ "ok": false, "cancelled": false, "message": "REX 0.9 is not in the list of games." }));

    let disk = call(&registry, GAMES_ON_DISK, json!({})).await.unwrap();
    assert_eq!(disk[0]["id"], "rex");
    ppo_common::assert_json_eq!(disk[0]["releases"], json!([]));
    ppo_common::assert_json_eq!(call(&registry, GAMES_CANCEL, json!({})).await.unwrap(), json!({ "success": true }));
    ppo_common::assert_json_eq!(call(&registry, GAMES_REMOVE_RELEASE, json!({ "id": "rex", "release": "0" })).await.unwrap(), json!({ "success": true }));
    assert_eq!(call(&registry, GAMES_REMOVE_RELEASE, json!({ "id": "../rex", "release": "0" })).await.unwrap_err(), "Error: Not a game.");

    assert_eq!(call(&registry, GAMES_OPEN_FOLDER, json!({ "id": "../x" })).await.unwrap_err(), "Error: Not a game.");
    ppo_common::assert_json_eq!(call(&registry, GAMES_OPEN_FOLDER, json!({ "id": "rex" })).await.unwrap(), json!({ "success": true }));
    assert_eq!(opened.all(), [format!("{}{S}games{S}rex", dir.path("netplay"), S = std::path::MAIN_SEPARATOR)]);

    ppo_common::assert_json_eq!(call(&registry, GAMES_REMOVE, json!({ "id": "rex" })).await.unwrap(), json!({ "success": true }));
    assert!(calls.all().iter().any(|c| c == "setCatalogGames [] Some(\"rex\")"));
}
