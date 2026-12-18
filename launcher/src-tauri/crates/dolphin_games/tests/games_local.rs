//! The games on this computer.

mod common;

use common::*;
use ppo_dolphin_games::abort::Signal;
use ppo_dolphin_games::games::{Games, GamesOptions, OwnFiles};
use ppo_dolphin_games::pack::RangeFetch;
use ppo_dolphin_games::types::{EntryStatus, InstalledGame};
use ppo_dolphin_install::InstallError;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const BASE: &str = "https://store.test/";

struct Ctx {
    dir: TempDir,
    installed_seen: Arc<Mutex<Vec<Vec<InstalledGame>>>>,
}

struct SetUp {
    games: Games,
    store: FakeStore,
    fail: Arc<Mutex<bool>>,
    launcher: Vec<u8>,
}

impl Ctx {
    fn new() -> Self {
        Ctx { dir: TempDir::new("games-test-"), installed_seen: Arc::default() }
    }

    fn last_seen(&self) -> Vec<InstalledGame> {
        self.installed_seen.lock().unwrap().last().cloned().unwrap()
    }

    /// A store with one game, and a Games over it; `save`: the game's save, its files by name.
    fn set_up(&self, card: &[u8], release: &str, save: Option<&[(&str, Vec<u8>)]>, card_only: bool, player_cards: Option<Vec<String>>) -> SetUp {
        let launcher = format!("launcher of {release}").into_bytes();
        let pack = make_pack(card, 1 << 30);
        let mut files = vec![
            (format!("{BASE}rex/launcher.bin"), launcher.clone()),
            (format!("{BASE}rex/card.index"), pack.index.clone()),
            (format!("{BASE}rex/card.pack.000"), pack.parts[0].clone()),
        ];
        let save_packed = save.map(|s| deflate_raw(&s.iter().flat_map(|(_, d)| d.clone()).collect::<Vec<u8>>()));
        if let Some(p) = &save_packed {
            files.push((format!("{BASE}rex/save.bin"), p.clone()));
        }
        let mut game = json!({ "id": "rex", "name": "REX", "release": release, "disc": "RSBE01" });
        if card_only {
            game["cardCodes"] = json!({ "gct": "/codes/RSBE01.gct", "config": "/gameconfig.txt" });
        } else {
            game["launcher"] = json!({ "name": "REX Launcher.elf", "file": "rex/launcher.bin", "bytes": launcher.len(), "sha256": sha(&launcher) });
        }
        game["card"] = json!({
            "bytes": card.len(),
            "packedBytes": pack.parts[0].len(),
            "index": { "file": "rex/card.index", "bytes": pack.index.len(), "sha256": sha(&pack.index) },
            "parts": [{ "file": "rex/card.pack.000", "bytes": pack.parts[0].len() }],
        });
        if let (Some(save), Some(packed)) = (save, &save_packed) {
            game["save"] = json!({
                "file": "rex/save.bin",
                "bytes": packed.len(),
                "sha256": sha(packed),
                "files": save.iter().map(|(name, data)| json!({ "name": name, "bytes": data.len() })).collect::<Vec<Value>>(),
            });
        }
        let catalog = json!({ "format": 1, "games": [game] }).to_string();
        let store = FakeStore::new(files);
        let fail = Arc::new(Mutex::new(false));
        let f = fail.clone();
        let mut options = GamesOptions::new(
            {
                let root = self.dir.path("games");
                move || root.clone()
            },
            format!("{BASE}catalog.json"),
        );
        options.fetch = Some(Arc::new(FnFetch(move |_url: &str, _range: Option<String>| {
            if *f.lock().unwrap() {
                return Err(InstallError::new("offline"));
            }
            Ok(response(200, vec![], catalog.clone().into_bytes()))
        })));
        options.fetch_range = Some(store.fetch_range());
        let seen = self.installed_seen.clone();
        options.on_installed = Some(Arc::new(move |list, _removed| {
            seen.lock().unwrap().push(list);
            Box::pin(async { Ok(()) })
        }));
        if let Some(cards) = player_cards {
            options.player_cards = Some(Arc::new(move |_| {
                let cards = cards.clone();
                Box::pin(async move { Ok(cards) })
            }));
        }
        SetUp { games: Games::new(options), store, fail, launcher }
    }

    /// The player's own copy of the game, in a folder of theirs, given as the games manager would.
    fn own_copy(&self, games: &Games, launcher: &[u8], card: &[u8]) -> (String, OwnFiles) {
        let own = self.dir.path("own");
        std::fs::create_dir_all(&own).unwrap();
        let files = OwnFiles { launcher_path: Some(self.dir.path("own/My REX.elf")), sd_path: self.dir.path("own/sd.raw") };
        std::fs::write(files.launcher_path.as_ref().unwrap(), launcher).unwrap();
        std::fs::write(&files.sd_path, card).unwrap();
        std::fs::write(self.dir.path("own/Dolphin.exe"), "their Dolphin").unwrap();
        set_own_copy(games, Some(files.clone()));
        (own, files)
    }
}

fn set_own_copy(games: &Games, files: Option<OwnFiles>) {
    games.set_options(|o| {
        o.own_copy = Some(Arc::new(move |_| {
            let files = files.clone();
            Box::pin(async move { Ok(files) })
        }))
    });
}

fn read(path: &str) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

fn sorted_dir(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

const PACK: &str = "https://store.test/rex/card.pack.000";

#[tokio::test]
async fn copies_what_the_players_own_copy_of_the_game_has_instead_of_downloading_it_bug_670() {
    let ctx = Ctx::new();
    let card = make_card(64, 9, 0);
    // Theirs, played offline in their own Dolphin: two chunks the game wrote.
    let mut theirs = card.clone();
    fill_text(&mut theirs, "their save ", 5 * CHUNK, 6 * CHUNK);
    fill_text(&mut theirs, "their replay ", 33 * CHUNK, 34 * CHUNK);
    let their_path = ctx.dir.path("their REX/sd.raw");
    std::fs::create_dir_all(ctx.dir.path("their REX")).unwrap();
    std::fs::write(&their_path, &theirs).unwrap();
    let without = ctx.set_up(&card, "1", None, false, None);
    without.games.install("rex").await.unwrap();
    let whole = without.store.asked(PACK).unwrap();
    std::fs::remove_dir_all(ctx.dir.path("games")).unwrap();

    let one = ctx.set_up(&card, "1", None, false, Some(vec![their_path.clone(), ctx.dir.path("gone/sd.raw")]));
    one.games.install("rex").await.unwrap();
    let installed = one.games.installed().await.remove(0);
    assert_eq!(read(&installed.sd_path), card);
    // Two chunks of repeating text fetched, not the card.
    assert!(one.store.asked(PACK).unwrap() < 2000);
    assert!(whole > 10 * CHUNK as i64);
    // Their card is only read.
    assert_eq!(read(&their_path), theirs);
}

#[tokio::test]
async fn installs_a_game_lists_it_updates_it_for_what_changed_and_deletes_it() {
    let ctx = Ctx::new();
    let v1 = make_card(32, 7, 0);
    let one = ctx.set_up(&v1, "1", None, false, None);
    assert_eq!(one.games.state(false).await.unwrap().games[0].status, EntryStatus::NotInstalled);
    let after = one.games.install("rex").await.unwrap();
    assert_eq!(after.games[0].status, EntryStatus::Installed);
    let installed = one.games.installed().await.remove(0);
    assert_eq!(installed.release, "1");
    let launcher_path = installed.launcher_path.clone().unwrap();
    assert_eq!(std::path::Path::new(&launcher_path).file_name().unwrap(), "REX Launcher.elf");
    assert_eq!(read(&installed.sd_path), v1);
    assert_eq!(read(&launcher_path), one.launcher);
    assert_eq!(ctx.last_seen().iter().map(|g| g.id.clone()).collect::<Vec<_>>(), ["rex"]);

    // A new release in the catalog: the same folder, read by a launcher started again.
    let mut v2 = v1.clone();
    fill_text(&mut v2, "release two ", 9 * CHUNK, 10 * CHUNK);
    let two = ctx.set_up(&v2, "2", None, false, None);
    let seen = two.games.state(false).await.unwrap();
    assert_eq!(seen.games[0].status, EntryStatus::Update);
    assert_eq!(seen.games[0].installed_release.as_deref(), Some("1"));
    two.games.install("rex").await.unwrap();
    assert_eq!(read(&installed.sd_path), v2);
    assert!(two.store.asked(PACK).unwrap() < 2000);
    assert_eq!(two.games.installed().await[0].release, "2");

    two.games.remove("rex").await.unwrap();
    assert!(two.games.installed().await.is_empty());
    assert_eq!(two.games.state(false).await.unwrap().games[0].status, EntryStatus::NotInstalled);
}

#[tokio::test]
async fn installs_a_game_that_is_only_an_sd_card_its_card_no_launcher_file_and_its_codes() {
    let ctx = Ctx::new();
    let card = make_card(16, 3, 0);
    let one = ctx.set_up(&card, "1", None, true, None);
    assert_eq!(one.games.install("rex").await.unwrap().games[0].status, EntryStatus::Installed);
    let installed = one.games.installed().await.remove(0);
    assert_eq!(installed.launcher_path, None);
    let codes = installed.card_codes.clone().unwrap();
    assert_eq!((codes.gct.as_str(), codes.config.as_deref()), ("/codes/RSBE01.gct", Some("/gameconfig.txt")));
    assert_eq!(installed.missing, None);
    assert_eq!(read(&installed.sd_path), card);
    assert_eq!(one.store.asked("https://store.test/rex/launcher.bin"), None);
    one.games.remove("rex").await.unwrap();
    assert!(one.games.installed().await.is_empty());
}

/// Remove's `rm(folder, { recursive: true, force: true })` is libuv's (ppo-common's `node_fs::rm`):
/// a card the game holds open shared for delete is left pending, so the folder's rmdir fails with
/// ENOTEMPTY and Remove with it (Rust's own delete would free the card's name at once and the
/// folder would go). Closed, Remove deletes it.
#[cfg(windows)]
#[tokio::test]
async fn does_not_remove_a_game_whose_card_another_program_holds_open() {
    use std::os::windows::fs::OpenOptionsExt;
    let ctx = Ctx::new();
    let card = make_card(16, 3, 0);
    let one = ctx.set_up(&card, "1", None, true, None);
    one.games.install("rex").await.unwrap();
    let installed = one.games.installed().await.remove(0);
    // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
    let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(&installed.sd_path).unwrap();
    let err = one.games.remove("rex").await.unwrap_err();
    assert!(err.message.starts_with("ENOTEMPTY: directory not empty, rmdir '"), "{}", err.message);
    drop(held);
    one.games.remove("rex").await.unwrap();
    assert!(one.games.installed().await.is_empty());
}

#[tokio::test]
async fn gets_the_games_save_with_it_and_a_save_the_catalog_gained_after_the_game_was_installed() {
    let ctx = Ctx::new();
    let card = make_card(8, 3, 0);
    let save: Vec<(&str, Vec<u8>)> = vec![("autosv0.bin", b"rules: items off".to_vec()), ("banner.bin", vec![7u8; 0x72a0])];
    let one = ctx.set_up(&card, "1", Some(&save), false, None);
    one.games.install("rex").await.unwrap();
    let installed = one.games.installed().await.remove(0);
    let save_dir = installed.save_dir.clone().unwrap();
    assert_eq!(save_dir, ctx.dir.path("games/rex/save/data").replace('/', std::path::MAIN_SEPARATOR_STR));
    assert_eq!(sorted_dir(&save_dir), ["autosv0.bin", "banner.bin"]);
    assert_eq!(read(&format!("{save_dir}{}autosv0.bin", std::path::MAIN_SEPARATOR)), save[0].1);
    // Once there, not fetched again.
    let asked = one.store.asked("https://store.test/rex/save.bin");
    one.games.fetch_saves().await.unwrap();
    assert_eq!(one.store.asked("https://store.test/rex/save.bin"), asked);

    // Installed by a launcher from before saves: the save comes at the next start, the card is not touched.
    std::fs::remove_dir_all(ctx.dir.path("games/rex/save")).unwrap();
    let record_path = ctx.dir.path("games/rex/installed.json");
    let mut record: serde_json::Map<String, Value> = serde_json::from_slice(&read(&record_path)).unwrap();
    record.shift_remove("save");
    std::fs::write(&record_path, serde_json::to_string(&record).unwrap()).unwrap();
    assert_eq!(one.games.installed().await[0].save_dir, None);
    let newer: Vec<(&str, Vec<u8>)> = vec![("autosv0.bin", b"rules: stock".to_vec()), ("banner.bin", vec![7u8; 0x72a0])];
    let two = ctx.set_up(&card, "1", Some(&newer), false, None);
    ctx.installed_seen.lock().unwrap().clear();
    two.games.fetch_saves().await.unwrap();
    assert_eq!(two.store.asked(PACK), None);
    assert_eq!(ctx.installed_seen.lock().unwrap()[0][0].save_dir.as_deref(), Some(save_dir.as_str()));
    assert_eq!(read(&format!("{save_dir}{}autosv0.bin", std::path::MAIN_SEPARATOR)), b"rules: stock");
}

#[tokio::test]
async fn installs_a_game_whose_save_is_not_what_the_catalog_says_without_the_save() {
    let ctx = Ctx::new();
    let card = make_card(8, 4, 0);
    let s = ctx.set_up(&card, "1", Some(&[("banner.bin", vec![1u8; 16])]), false, None);
    s.store.set("https://store.test/rex/save.bin", deflate_raw(&[2u8; 16]));
    s.games.install("rex").await.unwrap();
    let installed = s.games.installed().await.remove(0);
    assert_eq!(read(&installed.sd_path), card);
    assert_eq!(installed.save_dir, None);
}

#[tokio::test]
async fn does_not_list_a_game_whose_download_stopped_and_goes_on_with_it_the_next_time() {
    let ctx = Ctx::new();
    let card = make_card(48, 8, 0);
    let s = ctx.set_up(&card, "1", None, false, None);
    let calls = Arc::new(Mutex::new(0));
    let real = s.store.fetch_range();
    let games = s.games.clone();
    let stopping: RangeFetch = Arc::new(move |url: String, first: i64, last: i64, signal: Option<Signal>| {
        if url.ends_with("card.pack.000") {
            let mut c = calls.lock().unwrap();
            *c += 1;
            if *c == 1 {
                games.cancel();
            }
        }
        real(url, first, last, signal)
    });
    s.games.set_options(|o| o.fetch_range = Some(stopping));
    let err = s.games.install("rex").await.unwrap_err();
    assert!(err.is_cancelled());
    // Listed as a download that did not finish: no game to play (the games manager leaves it out).
    assert_eq!(s.games.installed().await.iter().map(|g| (g.id.clone(), g.partial == Some(true))).collect::<Vec<_>>(), [("rex".to_owned(), true)]);
    assert_eq!(ctx.last_seen().iter().map(|g| g.partial == Some(true)).collect::<Vec<_>>(), [true]);
    assert_eq!(s.games.state(false).await.unwrap().games[0].status, EntryStatus::NotInstalled);
    s.games.install("rex").await.unwrap();
    assert_eq!(read(&s.games.installed().await[0].sd_path), card);
}

#[tokio::test]
async fn keeps_the_installed_games_listed_while_the_catalog_cant_be_read() {
    let ctx = Ctx::new();
    let s = ctx.set_up(&make_card(8, 9, 0), "1", None, false, None);
    s.games.install("rex").await.unwrap();
    *s.fail.lock().unwrap() = true;
    let later = s.games.state(true).await.unwrap();
    assert_eq!(serde_json::to_value(later.catalog).unwrap(), "unreachable");
    assert_eq!(later.games[0].status, EntryStatus::Installed);
}

#[tokio::test]
async fn takes_the_players_own_copy_of_the_game_where_it_is_nothing_downloaded_nothing_copied() {
    let ctx = Ctx::new();
    let card = make_card(32, 11, 0);
    let s = ctx.set_up(&card, "1", None, false, None);
    let (_, own) = ctx.own_copy(&s.games, &s.launcher, &card);
    s.games.adopt_own_copies().await.unwrap();
    let installed = s.games.installed().await.remove(0);
    assert_eq!((installed.id.as_str(), installed.release.as_str(), installed.own), ("rex", "1", Some(true)));
    assert_eq!(installed.launcher_path, own.launcher_path);
    assert_eq!(installed.sd_path, own.sd_path);
    assert_eq!(installed.missing, None);
    assert_eq!(ctx.last_seen().iter().map(|g| g.id.clone()).collect::<Vec<_>>(), ["rex"]);
    assert!(s.store.asked_all().is_empty());
    assert_eq!(s.games.state(false).await.unwrap().games[0].status, EntryStatus::Installed);
    // Install has nothing to do.
    s.games.install("rex").await.unwrap();
    assert!(s.store.asked_all().is_empty());
}

#[tokio::test]
async fn does_not_take_a_copy_whose_launcher_file_or_card_size_is_not_the_catalogs() {
    let ctx = Ctx::new();
    let card = make_card(32, 13, 0);
    let s = ctx.set_up(&card, "1", None, false, None);
    let mut wrong = s.launcher.clone();
    wrong.push(b'!');
    ctx.own_copy(&s.games, &wrong, &card);
    s.games.adopt_own_copies().await.unwrap();
    assert!(s.games.installed().await.is_empty());
    ctx.own_copy(&s.games, &s.launcher, &card[..card.len() - CHUNK]);
    s.games.adopt_own_copies().await.unwrap();
    assert!(s.games.installed().await.is_empty());
}

#[tokio::test]
async fn says_a_game_whose_files_are_gone_is_missing_and_downloads_it_into_its_own_folder_again() {
    let ctx = Ctx::new();
    let card = make_card(16, 14, 0);
    let s = ctx.set_up(&card, "1", None, false, None);
    let (own, _) = ctx.own_copy(&s.games, &s.launcher, &card);
    s.games.adopt_own_copies().await.unwrap();
    std::fs::remove_dir_all(&own).unwrap();
    let first = s.games.installed().await.remove(0);
    assert_eq!((first.id.as_str(), first.missing), ("rex", Some(true)));
    let entry = s.games.state(false).await.unwrap().games.remove(0);
    assert_eq!((entry.status, entry.missing), (EntryStatus::NotInstalled, Some(true)));
    // The copy is gone: the games manager has none to give.
    set_own_copy(&s.games, None);
    s.games.install("rex").await.unwrap();
    let installed = s.games.installed().await.remove(0);
    assert_eq!(installed.own, None);
    assert!(installed.sd_path.starts_with(&ctx.dir.path("games")));
    assert_eq!(read(&installed.sd_path), card);
    assert!(s.store.asked(PACK).unwrap() > 0);
}

#[tokio::test]
async fn updates_the_players_copy_from_its_card_into_its_own_folder_fetching_only_what_changed() {
    let ctx = Ctx::new();
    let v1 = make_card(32, 12, 0);
    let one = ctx.set_up(&v1, "1", None, false, None);
    let (_, own) = ctx.own_copy(&one.games, &one.launcher, &v1);
    one.games.adopt_own_copies().await.unwrap();
    let mut v2 = v1.clone();
    fill_text(&mut v2, "release two ", 6 * CHUNK, 7 * CHUNK);
    let two = ctx.set_up(&v2, "2", None, false, None);
    set_own_copy(&two.games, None);
    assert_eq!(two.games.state(false).await.unwrap().games[0].status, EntryStatus::Update);
    two.games.install("rex").await.unwrap();
    let installed = two.games.installed().await.remove(0);
    assert_eq!(installed.release, "2");
    assert_eq!(installed.own, None);
    assert_eq!(read(&installed.sd_path), v2);
    // The one chunk that differs, and no other; the player's files are left as they were.
    assert!(two.store.asked(PACK).unwrap() <= CHUNK as i64);
    assert_eq!(read(&own.sd_path), v1);
}

#[tokio::test]
async fn deletes_a_game_that_was_the_players_own_copy_and_leaves_their_files_one_card_per_game_theirs_is_theirs() {
    let ctx = Ctx::new();
    let card = make_card(8, 15, 0);
    let s = ctx.set_up(&card, "1", None, false, None);
    let (own, _) = ctx.own_copy(&s.games, &s.launcher, &card);
    s.games.adopt_own_copies().await.unwrap();
    let before = sorted_dir(&own);
    s.games.remove("rex").await.unwrap();
    assert!(s.games.installed().await.is_empty());
    assert_eq!(sorted_dir(&own), before);
}

#[tokio::test]
async fn refuses_a_launcher_file_that_is_not_the_catalogs() {
    let ctx = Ctx::new();
    let s = ctx.set_up(&make_card(8, 10, 0), "1", None, false, None);
    let zeros = vec![0u8; s.launcher.len()];
    s.store.set("https://store.test/rex/launcher.bin", zeros);
    let err = s.games.install("rex").await.unwrap_err();
    assert!(err.message.contains("launcher file"), "{err}");
    assert!(s.games.installed().await.iter().all(|g| g.partial == Some(true)));
}

/// A store with two games ("a", then "b", each a launcher and a card) and a Games over it whose Other Games hook
/// (`on_installed`) waits for `gates[game]` when the list it is given first has that game.
fn two_games(ctx: &Ctx, gates: [Arc<tokio::sync::Notify>; 2]) -> Games {
    let mut files = Vec::new();
    let mut games = Vec::new();
    for (n, id) in ["a", "b"].into_iter().enumerate() {
        let card = make_card(8, 11 + n as u32, 0);
        let launcher = format!("launcher of {id}").into_bytes();
        let pack = make_pack(&card, 1 << 30);
        files.push((format!("{BASE}{id}/launcher.bin"), launcher.clone()));
        files.push((format!("{BASE}{id}/card.index"), pack.index.clone()));
        files.push((format!("{BASE}{id}/card.pack.000"), pack.parts[0].clone()));
        games.push(json!({
            "id": id, "name": id.to_uppercase(), "release": "1", "disc": "RSBE01",
            "launcher": { "name": "Launcher.elf", "file": format!("{id}/launcher.bin"), "bytes": launcher.len(), "sha256": sha(&launcher) },
            "card": {
                "bytes": card.len(),
                "packedBytes": pack.parts[0].len(),
                "index": { "file": format!("{id}/card.index"), "bytes": pack.index.len(), "sha256": sha(&pack.index) },
                "parts": [{ "file": format!("{id}/card.pack.000"), "bytes": pack.parts[0].len() }],
            },
        }));
    }
    let catalog = json!({ "format": 1, "games": games }).to_string();
    let store = FakeStore::new(files);
    let mut options = GamesOptions::new(
        {
            let root = ctx.dir.path("games");
            move || root.clone()
        },
        format!("{BASE}catalog.json"),
    );
    options.fetch = Some(Arc::new(FnFetch(move |_url: &str, _range: Option<String>| Ok(response(200, vec![], catalog.clone().into_bytes())))));
    options.fetch_range = Some(store.fetch_range());
    let waited = Arc::new(Mutex::new(Vec::<String>::new()));
    options.on_installed = Some(Arc::new(move |list: Vec<InstalledGame>, _removed| {
        let new = list.iter().map(|g| g.id.clone()).find(|id| !waited.lock().unwrap().contains(id));
        let gate = new.map(|id| {
            waited.lock().unwrap().push(id.clone());
            gates[usize::from(id == "b")].clone()
        });
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.notified().await;
            }
            Ok(())
        })
    }));
    Games::new(options)
}

/// Polls the state until `done` says so (each download and hook runs on its own task).
async fn until(games: &Games, done: impl Fn(&ppo_dolphin_games::types::GamesState) -> bool) {
    for _ in 0..500 {
        if done(&games.state(false).await.unwrap()) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the state never got there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_ask_for_a_game_ends_with_its_download_not_after_the_games_asked_for_between() {
    // Board card, 2026-12-18: Cobalt X then R+ downloaded, Create room of Cobalt asked for Cobalt again: that ask
    // waited behind R+'s download, so the room did too.
    let ctx = Ctx::new();
    let gates = [Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new())];
    let games = two_games(&ctx, gates.clone());
    let first = tokio::spawn({
        let g = games.clone();
        async move { g.install("a").await }
    });
    // A's files are down; Other Games is taking it (the job has ended).
    until(&games, |s| s.job.is_none() && s.games[0].status == EntryStatus::Installed).await;
    let b = tokio::spawn({
        let g = games.clone();
        async move { g.install("b").await }
    });
    until(&games, |s| s.queued.len() == 1).await;
    let again = tokio::spawn({
        let g = games.clone();
        async move { g.install("a").await }
    });
    until(&games, |s| s.queued.len() == 2).await;
    // Not whole for the second ask while Other Games has not got it yet.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!again.is_finished());
    gates[0].notify_one();
    first.await.unwrap().unwrap();
    // B downloads and waits in its hook; the second ask for A has ended all the same.
    let state = tokio::time::timeout(std::time::Duration::from_secs(5), again).await.expect("the second ask for A waited for B").unwrap().unwrap();
    assert_eq!(state.games[0].status, EntryStatus::Installed);
    assert!(!b.is_finished());
    gates[1].notify_one();
    b.await.unwrap().unwrap();
    assert_eq!(games.state(false).await.unwrap().queued, Vec::<Value>::new());
}
