//! games.test.ts: "a game from its makers' download", "a game from its makers' card file" and
//! "a game listed by its files (card.files)".

mod common;

use common::*;
use ppo_dolphin_games::games::{Games, GamesOptions};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

fn read(path: &str) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

fn sorted_dir(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn dirname(p: &str) -> String {
    std::path::Path::new(p).parent().unwrap().to_string_lossy().into_owned()
}

fn basename(p: &str) -> String {
    std::path::Path::new(p).file_name().unwrap().to_string_lossy().into_owned()
}

type Logs = Arc<Mutex<Vec<String>>>;

fn options(dir: &TempDir, catalog: String, store: &FakeStore, logs: Option<Logs>) -> GamesOptions {
    let root = dir.path("games");
    let mut options = GamesOptions::new(move || root.clone(), "https://store.test/catalog.json");
    options.fetch = Some(Arc::new(FnFetch(move |_url: &str, _range: Option<String>| Ok(response(200, vec![], catalog.clone().into_bytes())))));
    options.fetch_range = Some(store.fetch_range());
    if let Some(logs) = logs {
        options.log = Some(Arc::new(move |m| logs.lock().unwrap().push(m)));
    }
    options
}

fn logged(logs: &Logs, what: impl Fn(&str) -> bool) -> bool {
    logs.lock().unwrap().iter().any(|l| what(l))
}

/// `/github\.test.*failed.*trying our store/`.
fn failed_to_store(l: &str) -> bool {
    l.find("github.test").and_then(|a| l[a..].find("failed").map(|b| a + b)).is_some_and(|b| l[b..].contains("trying our store"))
}

mod a_game_from_its_makers_download {
    use super::*;

    const ZIP_URL: &str = "https://github.test/rex/releases/download/v1/REX.zip";
    const LAUNCHER_ENTRY: &str = "REX Dolphin/user/Launcher/REX Launcher.elf";
    const CARD_ENTRY: &str = "REX Dolphin/user/Wii/sd.raw";

    struct Server {
        zip: Vec<u8>,
        down: bool,
        asked: i64,
    }

    struct SetUp {
        games: Games,
        store: FakeStore,
        server: Arc<Mutex<Server>>,
        launcher: Vec<u8>,
        logs: Logs,
        zip: Vec<u8>,
    }

    /// A game whose makers publish a zip of a whole Dolphin with its two files in it; `store`: our
    /// store has it too.
    fn set_up(dir: &TempDir, card: &[u8], store_has: bool, card_entry: Option<ZipSource>) -> SetUp {
        let launcher = b"the makers' launcher file".to_vec();
        let pack = make_pack(card, 1 << 30);
        let zip = make_zip(&[
            // A Dolphin beside the two files, as big as they are: an install downloads none of it.
            zip_source("REX Dolphin/Dolphin.exe", make_card(48, 99, 0)),
            zip_source(LAUNCHER_ENTRY, launcher.clone()),
            card_entry.unwrap_or_else(|| zip_source(CARD_ENTRY, card.to_vec())),
        ]);
        let mut files = vec![("https://store.test/rex/card.index".to_owned(), pack.index.clone())];
        if store_has {
            files.push(("https://store.test/rex/launcher.bin".to_owned(), launcher.clone()));
            files.push(("https://store.test/rex/card.pack.000".to_owned(), pack.parts[0].clone()));
        }
        let mut launcher_json = json!({ "name": "REX Launcher.elf", "bytes": launcher.len(), "sha256": sha(&launcher) });
        let mut card_json = json!({ "bytes": card.len(), "index": { "file": "rex/card.index", "bytes": pack.index.len(), "sha256": sha(&pack.index) } });
        if store_has {
            launcher_json["file"] = json!("rex/launcher.bin");
            card_json["packedBytes"] = json!(pack.parts[0].len());
            card_json["parts"] = json!([{ "file": "rex/card.pack.000", "bytes": pack.parts[0].len() }]);
        }
        let catalog = json!({ "format": 1, "games": [{
            "id": "rex", "name": "REX", "release": "1", "disc": "RSBE01",
            "launcher": launcher_json,
            "card": card_json,
            "sources": [{ "kind": "zip", "url": ZIP_URL, "bytes": zip.len(), "launcher": LAUNCHER_ENTRY, "card": CARD_ENTRY, "downloadBytes": zip.len() }],
        }] })
        .to_string();
        let store = FakeStore::new(files);
        let server = Arc::new(Mutex::new(Server { zip: zip.clone(), down: false, asked: 0 }));
        let logs: Logs = Arc::default();
        let mut opts = options(dir, String::new(), &store, Some(logs.clone()));
        let s = server.clone();
        opts.fetch = Some(Arc::new(FnFetch(move |url: &str, range: Option<String>| {
            if url.ends_with("catalog.json") {
                return Ok(response(200, vec![], catalog.clone().into_bytes()));
            }
            if url != ZIP_URL {
                return Ok(response(404, vec![], b"no".to_vec()));
            }
            let mut server = s.lock().unwrap();
            if server.down {
                // Google Drive's answer when too many have downloaded a file today: a page, not the file.
                return Ok(response(200, vec![("content-type", "text/html".into())], b"<html>Quota exceeded</html>".to_vec()));
            }
            // /bytes=(\d+)-(\d*)/
            let (first, last) = match range.as_deref().and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.split_once('-')) {
                Some((a, b)) => (a.parse::<usize>().unwrap_or(0), if b.is_empty() { None } else { b.parse::<usize>().ok() }),
                None => (0, None),
            };
            let len = server.zip.len();
            let last = (len - 1).min(last.unwrap_or(len - 1));
            server.asked += (last + 1 - first) as i64;
            Ok(response(206, vec![("content-range", format!("bytes {first}-{last}/{len}"))], server.zip[first..last + 1].to_vec()))
        })));
        SetUp { games: Games::new(opts), store, server, launcher, logs, zip }
    }

    fn pack_asked(store: &FakeStore) -> i64 {
        store.asked("https://store.test/rex/card.pack.000").unwrap_or(0)
    }

    #[tokio::test]
    async fn installs_from_the_makers_zip_alone_only_its_two_files_checked_against_our_index() {
        let dir = TempDir::new("games-test-");
        let card = make_card(24, 21, 300);
        let s = set_up(&dir, &card, false, None);
        s.games.install("rex").await.unwrap();
        let installed = s.games.installed().await.remove(0);
        assert_eq!(read(&installed.sd_path), card);
        assert_eq!(read(installed.launcher_path.as_ref().unwrap()), s.launcher);
        // The Dolphin beside them is not downloaded; nothing of a pack is (there is none).
        assert!(s.server.lock().unwrap().asked < s.zip.len() as i64);
        assert_eq!(pack_asked(&s.store), 0);
        // Nothing is left beside the card.
        assert_eq!(sorted_dir(&dirname(&installed.sd_path)), ["installed.json", "launcher", "sd.raw"]);
    }

    #[tokio::test]
    async fn unpacks_a_card_the_makers_packed_with_deflate64() {
        let dir = TempDir::new("games-test-");
        let fixture = read(&format!("{}/../../../src/dolphin/brawlback/fixtures/deflate64.bin", env!("CARGO_MANIFEST_DIR")));
        let card = ppo_brawlback_inflate64::inflate64_sync(&fixture).unwrap();
        let s = set_up(&dir, &card, false, Some(ZipSource { name: CARD_ENTRY.into(), data: card.clone(), packed: Some((fixture, 9)) }));
        s.games.install("rex").await.unwrap();
        assert_eq!(read(&s.games.installed().await[0].sd_path), card);
    }

    #[tokio::test]
    async fn goes_on_to_our_store_when_the_makers_download_is_refused_and_nothing_reaches_the_player() {
        let dir = TempDir::new("games-test-");
        let card = make_card(16, 22, 0);
        let s = set_up(&dir, &card, true, None);
        s.server.lock().unwrap().down = true;
        let state = s.games.install("rex").await.unwrap();
        assert!(state.error.is_none());
        assert_eq!(read(&s.games.installed().await[0].sd_path), card);
        assert!(logged(&s.logs, failed_to_store));
    }

    #[tokio::test]
    async fn goes_on_to_our_store_when_the_makers_card_is_not_the_one_the_catalog_names_keeping_what_is_right() {
        let dir = TempDir::new("games-test-");
        let card = make_card(32, 23, 0);
        let mut wrong = card.clone();
        fill_text(&mut wrong, "changed ", 3 * CHUNK, 4 * CHUNK);
        let s = set_up(&dir, &card, true, Some(zip_source(CARD_ENTRY, wrong)));
        s.games.install("rex").await.unwrap();
        assert_eq!(read(&s.games.installed().await[0].sd_path), card);
        // One chunk came from the store, not the whole pack.
        assert!(pack_asked(&s.store) < 2 * CHUNK as i64);
    }

    #[tokio::test]
    async fn goes_on_to_our_store_when_the_makers_zip_has_changed_since_the_catalog_was_written() {
        let dir = TempDir::new("games-test-");
        let card = make_card(8, 24, 0);
        let s = set_up(&dir, &card, true, None);
        s.server.lock().unwrap().zip.extend_from_slice(&[0u8; 10]);
        s.games.install("rex").await.unwrap();
        assert_eq!(read(&s.games.installed().await[0].sd_path), card);
        assert!(pack_asked(&s.store) > 0);
    }

    #[tokio::test]
    async fn says_why_when_the_makers_download_fails_and_there_is_no_store_to_go_on_to() {
        let dir = TempDir::new("games-test-");
        let s = set_up(&dir, &make_card(8, 25, 0), false, None);
        s.server.lock().unwrap().down = true;
        let err = s.games.install("rex").await.unwrap_err();
        assert!(err.js_string().contains("HTTP 200"), "{err}");
        let state = s.games.state(false).await.unwrap();
        assert_eq!(state.error.unwrap().id, "rex");
        assert!(s.games.installed().await.iter().all(|g| g.partial == Some(true)));
    }

    #[tokio::test]
    async fn updates_from_our_store_first_which_fetches_only_the_chunks_that_differ_not_the_makers_whole_card() {
        let dir = TempDir::new("games-test-");
        let card = make_card(32, 26, 0);
        let s = set_up(&dir, &card, true, None);
        // An older release here: the same card but one chunk.
        let folder = dir.path("games/rex");
        std::fs::create_dir_all(&folder).unwrap();
        let mut old = card.clone();
        fill_text(&mut old, "release one ", 5 * CHUNK, 6 * CHUNK);
        std::fs::write(format!("{folder}/sd.raw"), &old).unwrap();
        std::fs::write(
            format!("{folder}/installed.json"),
            json!({ "id": "rex", "name": "REX", "release": "0", "launcherName": "REX Launcher.elf", "complete": false }).to_string(),
        )
        .unwrap();
        s.games.install("rex").await.unwrap();
        assert_eq!(read(&s.games.installed().await[0].sd_path), card);
        assert_eq!(s.server.lock().unwrap().asked, 0);
        assert!(pack_asked(&s.store) <= CHUNK as i64);
    }
}

mod a_game_from_its_makers_card_file {
    use super::*;

    const CARD_URL: &str = "https://github.test/vbrawl/releases/download/v0.0.7/vBrawl_V4.raw";

    struct SetUp {
        games: Games,
        store: FakeStore,
        launcher: Vec<u8>,
        logs: Logs,
    }

    /// vBrawl: its makers publish the card as a plain file; our store has its launcher file (`pack`: and the card).
    fn set_up(dir: &TempDir, card: &[u8], with_pack: bool, served: Option<Vec<u8>>) -> SetUp {
        let launcher = b"vBrawl Netplay Launcher".to_vec();
        let pack = make_pack(card, 1 << 30);
        let mut files = vec![
            ("https://store.test/vbrawl/card.index".to_owned(), pack.index.clone()),
            ("https://store.test/vbrawl/launcher.bin".to_owned(), launcher.clone()),
            (CARD_URL.to_owned(), served.unwrap_or_else(|| card.to_vec())),
        ];
        if with_pack {
            files.push(("https://store.test/vbrawl/card.pack.000".to_owned(), pack.parts[0].clone()));
        }
        let store = FakeStore::new(files);
        let mut card_json = json!({ "bytes": card.len(), "index": { "file": "vbrawl/card.index", "bytes": pack.index.len(), "sha256": sha(&pack.index) } });
        if with_pack {
            card_json["packedBytes"] = json!(pack.parts[0].len());
            card_json["parts"] = json!([{ "file": "vbrawl/card.pack.000", "bytes": pack.parts[0].len() }]);
        }
        let catalog = json!({ "format": 1, "games": [{
            "id": "vbrawl", "name": "vBrawl", "release": "V4 (0.0.7)", "disc": "RSBE01",
            "launcher": { "name": "vBrawl Netplay Launcher.dol", "bytes": launcher.len(), "sha256": sha(&launcher), "file": "vbrawl/launcher.bin" },
            "card": card_json,
            "sources": [{ "kind": "card", "url": CARD_URL, "bytes": card.len() }],
        }] })
        .to_string();
        let logs: Logs = Arc::default();
        let games = Games::new(options(dir, catalog, &store, Some(logs.clone())));
        SetUp { games, store, launcher, logs }
    }

    #[tokio::test]
    async fn installs_the_card_from_its_makers_file_and_the_launcher_file_from_our_store_skipping_zero_chunks() {
        let dir = TempDir::new("games-test-");
        let card = make_card(24, 31, 300);
        let s = set_up(&dir, &card, false, None);
        s.games.install("vbrawl").await.unwrap();
        let installed = s.games.installed().await.remove(0);
        assert_eq!(read(&installed.sd_path), card);
        assert_eq!(read(installed.launcher_path.as_ref().unwrap()), s.launcher);
        // A quarter of makeCard's chunks are zeros: not fetched.
        assert!(s.store.asked(CARD_URL).unwrap() < (card.len() - 5 * CHUNK) as i64);
    }

    #[tokio::test]
    async fn updates_from_its_makers_file_first_fetching_only_the_chunks_that_differ() {
        let dir = TempDir::new("games-test-");
        let card = make_card(32, 32, 0);
        let s = set_up(&dir, &card, true, None);
        let folder = dir.path("games/vbrawl");
        std::fs::create_dir_all(&folder).unwrap();
        let mut old = card.clone();
        fill_text(&mut old, "0.0.6 ", 5 * CHUNK, 6 * CHUNK);
        std::fs::write(format!("{folder}/sd.raw"), &old).unwrap();
        std::fs::write(
            format!("{folder}/installed.json"),
            json!({ "id": "vbrawl", "name": "vBrawl", "release": "V4", "launcherName": "vBrawl Netplay Launcher.dol", "complete": true }).to_string(),
        )
        .unwrap();
        s.games.install("vbrawl").await.unwrap();
        assert_eq!(read(&s.games.installed().await[0].sd_path), card);
        assert_eq!(s.store.asked(CARD_URL), Some(CHUNK as i64));
        assert_eq!(s.games.installed().await[0].name, "Brawl");
        assert_eq!(s.store.asked("https://store.test/vbrawl/card.pack.000"), None);
    }

    #[tokio::test]
    async fn goes_on_to_our_store_when_the_makers_file_is_not_the_card_the_catalog_names() {
        let dir = TempDir::new("games-test-");
        let card = make_card(16, 33, 0);
        let mut served = card.clone();
        fill_text(&mut served, "camera 2.0 ", 2 * CHUNK, 3 * CHUNK);
        let s = set_up(&dir, &card, true, Some(served));
        s.games.install("vbrawl").await.unwrap();
        assert_eq!(read(&s.games.installed().await[0].sd_path), card);
        assert!(logged(&s.logs, failed_to_store));
    }
}

mod a_game_listed_by_its_files_card_files {
    use super::*;
    use ppo_brawl_assets::testing::fat_image::{build_fat, pattern, BuildFat, Node};
    use ppo_dolphin_games::card_files_testing::{known_of, make_list};
    use std::collections::HashMap;

    fn piece(n: usize, seed: u32) -> Vec<u8> {
        pattern(n, seed)
    }

    /// Release 1, and release 2: a file first (every file after it moves), one file changed, one new.
    fn tree1() -> Vec<Node> {
        vec![Node::dir("rex_", vec![Node::file("a.pac", piece(300_000, 1)), Node::file("b.pac", piece(90_000, 2))]), Node::file("song.brstm", piece(1_500_000, 3))]
    }
    fn tree2() -> Vec<Node> {
        vec![
            Node::file("new.brstm", piece(200_000, 9)),
            Node::dir("rex_", vec![Node::file("a.pac", piece(300_000, 1)), Node::file("b.pac", piece(90_000, 22))]),
            Node::file("song.brstm", piece(1_500_000, 3)),
        ]
    }

    struct SetUp {
        games: Games,
        store: FakeStore,
        card1: Vec<u8>,
        card2: Vec<u8>,
        list1: (Vec<u8>, Vec<u8>),
        list2: (Vec<u8>, Vec<u8>),
    }

    /// A store whose newest release is `newest` ("1" or "2"); release 2 keeps release 1 in `releases`.
    fn set_up(dir: &TempDir, newest: &str, bad_list: bool) -> SetUp {
        let card1 = build_fat(&BuildFat { fat: 16, partitioned: false, tree: tree1() });
        let card2 = build_fat(&BuildFat { fat: 16, partitioned: false, tree: tree2() });
        let list1 = make_list(&card1, &HashMap::new(), None);
        let list2 = make_list(&card2, &known_of(&list1.0), None);
        let (card, list) = if newest == "1" { (&card1, &list1) } else { (&card2, &list2) };
        let pack = make_pack(card, 1 << 30);
        let launcher1 = b"launcher of 1".to_vec();
        let launcher2 = b"launcher of 2".to_vec();
        let launcher = if newest == "1" { &launcher1 } else { &launcher2 };
        let b = "https://store.test/";
        let files = vec![
            (format!("{b}rex/1/launcher.bin"), launcher1.clone()),
            (format!("{b}rex/2/launcher.bin"), launcher2.clone()),
            (format!("{b}rex/{newest}/card.index"), pack.index.clone()),
            (format!("{b}rex/{newest}/card.pack.000"), pack.parts[0].clone()),
            (format!("{b}rex/1/card.files"), list1.0.clone()),
            (format!("{b}rex/2/card.files"), list2.0.clone()),
            (format!("{b}rex/1/files.pack.000"), list1.1.clone()),
            (format!("{b}rex/2/files.pack.000"), list2.1.clone()),
        ];
        // Pack 0 of a list is release 1's, pack 1 its own (makeList).
        let packs_of = |r: &str| -> Value {
            if r == "1" {
                json!([{ "file": "rex/1/files.pack.000", "bytes": 0 }, { "file": "rex/1/files.pack.000", "bytes": list1.1.len() }])
            } else {
                json!([{ "file": "rex/1/files.pack.000", "bytes": list1.1.len() }, { "file": "rex/2/files.pack.000", "bytes": list2.1.len() }])
            }
        };
        let list_file = |r: &str, l: &[u8]| json!({ "file": format!("rex/{r}/card.files"), "bytes": l.len(), "sha256": if bad_list { "0".repeat(64) } else { sha(l) } });
        let mut game = json!({
            "id": "rex", "name": "REX", "release": newest, "disc": "RSBE01",
            "launcher": { "name": "REX Launcher.elf", "file": format!("rex/{newest}/launcher.bin"), "bytes": launcher.len(), "sha256": sha(launcher) },
            "card": {
                "bytes": card.len(),
                "packedBytes": pack.parts[0].len(),
                "index": { "file": format!("rex/{newest}/card.index"), "bytes": pack.index.len(), "sha256": sha(&pack.index) },
                "parts": [{ "file": format!("rex/{newest}/card.pack.000"), "bytes": pack.parts[0].len() }],
                "files": list_file(newest, &list.0),
                "packs": packs_of(newest),
                "download": 1,
            },
        });
        if newest == "2" {
            game["releases"] = json!([{
                "release": "1",
                "launcher": { "name": "REX Launcher.elf", "file": "rex/1/launcher.bin", "bytes": launcher1.len(), "sha256": sha(&launcher1) },
                "card": { "bytes": card1.len(), "files": list_file("1", &list1.0), "packs": packs_of("1"), "download": list1.1.len() },
            }]);
        }
        let catalog = json!({ "format": 1, "games": [game] }).to_string();
        let store = FakeStore::new(files);
        let games = Games::new(options(dir, catalog, &store, None));
        SetUp { games, store, card1, card2, list1, list2 }
    }

    #[tokio::test]
    async fn reads_a_games_list_of_files_its_packs_and_its_older_releases() {
        let dir = TempDir::new("games-files-test-");
        let s = set_up(&dir, "2", false);
        let entry = s.games.state(false).await.unwrap().games.remove(0);
        assert_eq!(entry.game.card.files.as_ref().map(|f| f.url.as_str()), Some("https://store.test/rex/2/card.files"));
        assert_eq!(entry.game.card.packs.as_ref().map(Vec::len), Some(2));
        let releases = entry.game.releases.clone().unwrap();
        assert_eq!(releases.iter().map(|r| r.release.clone()).collect::<Vec<_>>(), ["1"]);
        assert_eq!(releases[0].launcher.as_ref().map(|l| l.url.as_str()), Some("https://store.test/rex/1/launcher.bin"));
    }

    #[tokio::test]
    async fn installs_from_the_packs_not_the_chunks() {
        let dir = TempDir::new("games-files-test-");
        let s = set_up(&dir, "2", false);
        s.games.install("rex").await.unwrap();
        let installed = s.games.installed().await.remove(0);
        assert_eq!(read(&installed.sd_path), s.card2);
        assert_eq!(s.store.asked("https://store.test/rex/2/card.pack.000"), None);
        assert!(!sorted_dir(&dirname(&installed.sd_path)).contains(&"sd.raw.next".to_owned()));
    }

    #[tokio::test]
    async fn updates_from_the_release_before_where_its_files_moved_fetching_only_the_files_that_changed() {
        let dir = TempDir::new("games-files-test-");
        let one = set_up(&dir, "1", false);
        one.games.install("rex").await.unwrap();
        let two = set_up(&dir, "2", false);
        let entry = two.games.state(false).await.unwrap().games.remove(0);
        assert_eq!(serde_json::to_value(entry.status).unwrap(), "update");
        assert_eq!(entry.installed_release.as_deref(), Some("1"));
        two.games.install("rex").await.unwrap();
        let installed = two.games.installed().await.remove(0);
        assert_eq!(installed.release, "2");
        assert_eq!(read(&installed.sd_path), two.card2);
        // Nothing of release 1's pack (the moved files came from the card here); release 2's pack is
        // only its new pieces (the new and the changed file, the card's own FAT and folders), all of them fetched.
        assert_eq!(two.store.asked("https://store.test/rex/1/files.pack.000"), None);
        assert_eq!(two.store.asked("https://store.test/rex/2/files.pack.000"), Some(two.list2.1.len() as i64));
        assert!((two.list2.1.len() as f64) < two.list1.1.len() as f64 / 3.0);
        assert_eq!(two.store.asked("https://store.test/rex/2/card.pack.000"), None);
    }

    #[tokio::test]
    async fn gets_an_older_release_beside_the_game_for_its_replays_from_the_games_card_and_the_packs() {
        let dir = TempDir::new("games-files-test-");
        let s = set_up(&dir, "2", false);
        s.games.install("rex").await.unwrap();
        let before = s.store.asked("https://store.test/rex/1/files.pack.000").unwrap_or(0);
        s.games.install_release("rex", "1", Some(serde_json::json!("replay"))).await.unwrap();
        let kept = s.games.releases(Some("rex")).await.unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!((kept[0].id.as_str(), kept[0].release.as_str()), ("rex", "1"));
        assert_eq!(read(&kept[0].sd_path), s.card1);
        assert_eq!(basename(kept[0].launcher_path.as_ref().unwrap()), "REX Launcher.elf");
        // a.pac and song.brstm came from the game's card: release 1's pack gave its b.pac and its FAT and folders.
        assert!(s.store.asked("https://store.test/rex/1/files.pack.000").unwrap_or(0) - before < 150_000);
        // The game is still release 2, and a second ask downloads nothing.
        assert_eq!(s.games.installed().await[0].release, "2");
        let asked = s.store.asked_all();
        s.games.install_release("rex", "1", Some(serde_json::json!("replay"))).await.unwrap();
        assert_eq!(s.store.asked_all(), asked);
        let err = s.games.install_release("rex", "0.9", Some(serde_json::json!("replay"))).await.unwrap_err();
        assert!(err.message.contains("not in the list of games"), "{err}");
    }

    #[tokio::test]
    async fn says_what_each_game_and_kept_release_takes_and_why_it_was_got_and_deletes_a_kept_release_alone() {
        let dir = TempDir::new("games-files-test-");
        let s = set_up(&dir, "2", false);
        s.games.install("rex").await.unwrap();
        s.games.install_release("rex", "1", Some(serde_json::json!("download"))).await.unwrap();
        let kept = s.games.releases(Some("rex")).await.unwrap().remove(0);
        ppo_common::assert_json_eq!((kept.release.as_str(), kept.reason.clone()), ("1", Some(serde_json::json!("download"))));
        let at = kept.at.unwrap(); let at = at.as_str().unwrap();
        let b = at.as_bytes();
        assert!(b.len() > 11 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[7] == b'-' && b[10] == b'T', "{at}");
        let disk = s.games.on_disk().await.unwrap().remove(0);
        assert_eq!((disk.id.as_str(), disk.release.as_str()), ("rex", "2"));
        ppo_common::assert_json_eq!(disk.releases.iter().map(|r| (r.release.clone(), r.reason.clone())).collect::<Vec<_>>(), [("1".to_owned(), Some(serde_json::json!("download")))]);
        // The game's bytes leave its older release out; each release's are its own folder's.
        assert!(disk.bytes as usize >= s.card2.len());
        assert!((disk.bytes as usize) < s.card2.len() + s.card1.len());
        assert!(disk.releases[0].bytes as usize >= s.card1.len());
        s.games.remove_release("rex", "1").await.unwrap();
        assert!(s.games.releases(Some("rex")).await.unwrap().is_empty());
        let installed = s.games.installed().await.remove(0);
        assert_eq!((installed.id.as_str(), installed.release.as_str()), ("rex", "2"));
        assert!(s.games.on_disk().await.unwrap()[0].releases.is_empty());
        // Nothing to delete: nothing happens.
        s.games.remove_release("rex", "1").await.unwrap();
        let err = s.games.remove_release("../rex", "1").await.unwrap_err();
        assert!(err.message.contains("Not a game"), "{err}");
    }

    #[tokio::test]
    async fn installs_from_the_chunks_when_its_list_of_files_is_not_what_the_catalog_says() {
        let dir = TempDir::new("games-files-test-");
        let s = set_up(&dir, "2", true);
        s.games.install("rex").await.unwrap();
        let installed = s.games.installed().await.remove(0);
        assert_eq!(read(&installed.sd_path), s.card2);
        assert!(s.store.asked("https://store.test/rex/2/card.pack.000").unwrap() > 0);
    }
}
