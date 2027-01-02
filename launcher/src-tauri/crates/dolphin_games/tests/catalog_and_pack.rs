//! A card from a pack, and the catalog.

mod common;

use common::*;
use ppo_dolphin_games::catalog::{parse_catalog, parse_catalog_home, parse_catalog_icons, parse_catalog_training};
use ppo_dolphin_games::pack::{assemble_card, parse_index, plan_runs, AssembleCard};
use ppo_dolphin_games::types::{game_download_bytes, CatalogGame, StoreFile};
use serde_json::{json, Value};

fn parts_of(pack: &Pack, prefix: &str) -> Vec<StoreFile> {
    pack.parts.iter().enumerate().map(|(i, p)| StoreFile { url: format!("{prefix}{i}"), bytes: p.len() as u64 }).collect()
}

mod a_card_from_a_pack {
    use super::*;

    #[tokio::test]
    async fn is_made_whole_from_nothing_across_parts_with_a_short_last_chunk() {
        let dir = TempDir::new("games-test-");
        let card = make_card(40, 1, 1000);
        let pack = make_pack(&card, 300_000);
        assert!(pack.parts.len() > 2);
        let store = FakeStore::new(pack.parts.iter().enumerate().map(|(i, p)| (format!("s/pack.{i}"), p.clone())).collect());
        let file = dir.path("sd.raw");
        let parts = parts_of(&pack, "s/pack.");
        let result = assemble_card(AssembleCard { file: &file, index: &parse_index(&pack.index).unwrap(), parts: &parts, fetch_range: &store.fetch_range(), signal: None, on_progress: None, local: &[] })
            .await
            .unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), card);
        assert!(result.written_chunks > 0);
    }

    #[tokio::test]
    async fn fetches_only_what_changed_when_the_file_is_an_older_release() {
        let dir = TempDir::new("games-test-");
        let old = make_card(64, 2, 0);
        let mut next = old.clone();
        // Three chunks change: one to other bytes, one to zeros, one from zeros to bytes.
        fill_text(&mut next, "new bytes ", 2 * CHUNK, 3 * CHUNK);
        next[5 * CHUNK..6 * CHUNK].fill(0);
        fill_text(&mut next, "was zeros ", 8 * CHUNK, 9 * CHUNK);
        let pack = make_pack(&next, 1 << 30);
        let store = FakeStore::new(vec![("pack".into(), pack.parts[0].clone())]);
        let file = dir.path("sd.raw");
        std::fs::write(&file, &old).unwrap();
        let parts = vec![StoreFile { url: "pack".into(), bytes: pack.parts[0].len() as u64 }];
        let result = assemble_card(AssembleCard { file: &file, index: &parse_index(&pack.index).unwrap(), parts: &parts, fetch_range: &store.fetch_range(), signal: None, on_progress: None, local: &[] })
            .await
            .unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), next);
        assert_eq!(result.kept_chunks, 61);
        assert_eq!(result.written_chunks, 3);
        // Two deflated chunks of repeating text: a few hundred bytes, not the pack.
        assert!(store.asked("pack").unwrap() < 2000);
    }

    #[tokio::test]
    async fn makes_a_longer_or_shorter_file_the_cards_size() {
        let dir = TempDir::new("games-test-");
        let card = make_card(8, 3, 0);
        let pack = make_pack(&card, 1 << 30);
        let parts = vec![StoreFile { url: "pack".into(), bytes: pack.parts[0].len() as u64 }];
        let store = FakeStore::new(vec![("pack".into(), pack.parts[0].clone())]);
        let file = dir.path("sd.raw");
        let mut longer = card.clone();
        longer.extend(std::iter::repeat_n(9u8, 3 * CHUNK));
        std::fs::write(&file, &longer).unwrap();
        let index = parse_index(&pack.index).unwrap();
        let fr = store.fetch_range();
        assemble_card(AssembleCard { file: &file, index: &index, parts: &parts, fetch_range: &fr, signal: None, on_progress: None, local: &[] }).await.unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), card);
        std::fs::write(&file, &card[..3 * CHUNK + 17]).unwrap();
        assemble_card(AssembleCard { file: &file, index: &index, parts: &parts, fetch_range: &fr, signal: None, on_progress: None, local: &[] }).await.unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), card);
    }

    #[tokio::test]
    async fn refuses_bytes_that_are_not_the_chunk_the_index_names() {
        let dir = TempDir::new("games-test-");
        let card = make_card(8, 4, 0);
        let pack = make_pack(&card, 1 << 30);
        let mut bad = pack.parts[0].clone();
        let n = bad.len();
        bad[n - 5] ^= 0xff;
        let parts = vec![StoreFile { url: "pack".into(), bytes: bad.len() as u64 }];
        let store = FakeStore::new(vec![("pack".into(), bad)]);
        let file = dir.path("sd.raw");
        let err = assemble_card(AssembleCard { file: &file, index: &parse_index(&pack.index).unwrap(), parts: &parts, fetch_range: &store.fetch_range(), signal: None, on_progress: None, local: &[] })
            .await
            .unwrap_err();
        assert!(err.message.contains("download"), "{err}");
    }

    #[test]
    fn refuses_an_index_that_is_cut_short_or_of_another_kind() {
        let pack = make_pack(&make_card(4, 5, 0), 1 << 30);
        assert!(parse_index(&pack.index[..pack.index.len() - 9]).is_err());
        assert!(parse_index(&deflate(b"not an index at all, but long enough")).is_err());
    }

    #[tokio::test]
    async fn copies_the_chunks_another_card_has_right_at_the_same_place_and_fetches_the_rest() {
        let dir = TempDir::new("games-test-");
        let card = make_card(64, 10, 500);
        let pack = make_pack(&card, 1 << 30);
        let parts = vec![StoreFile { url: "pack".into(), bytes: pack.parts[0].len() as u64 }];
        let store = FakeStore::new(vec![("pack".into(), pack.parts[0].clone())]);
        let mut other = card.clone();
        fill_text(&mut other, "other bytes ", 13 * CHUNK, 14 * CHUNK);
        let other_path = dir.path("other.raw");
        // Cut short: the last chunks are not on it.
        std::fs::write(&other_path, &other[..60 * CHUNK]).unwrap();
        let file = dir.path("sd.raw");
        let index = parse_index(&pack.index).unwrap();
        let local = vec![dir.path("missing.raw"), other_path, file.clone()];
        let result = assemble_card(AssembleCard { file: &file, index: &index, parts: &parts, fetch_range: &store.fetch_range(), signal: None, on_progress: None, local: &local }).await.unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), card);
        assert!(result.copied_chunks > 30);
        // Only chunk 13 and the ones past the other card's end (60..64, the short one too) are fetched.
        let again = FakeStore::new(vec![("pack".into(), pack.parts[0].clone())]);
        let alone = dir.path("alone.raw");
        assemble_card(AssembleCard { file: &alone, index: &index, parts: &parts, fetch_range: &again.fetch_range(), signal: None, on_progress: None, local: &[] }).await.unwrap();
        let fetched_alone = again.asked("pack").unwrap();
        assert!((store.asked("pack").unwrap() as f64) < fetched_alone as f64 / 4.0);
        assert_eq!(result.kept_chunks + result.written_chunks, 65);
    }

    #[test]
    fn asks_for_chunks_next_to_each_other_in_one_request() {
        let index = parse_index(&make_pack(&make_card(16, 6, 0), 1 << 30).index).unwrap();
        let all: Vec<usize> = (0..16).filter(|i| index.lengths[*i] != 0).collect();
        assert_eq!(plan_runs(&index, &all).len(), 1);
    }
}

mod the_catalog {
    use super::*;

    fn game() -> Value {
        json!({
            "id": "rex",
            "name": "REX",
            "release": "1",
            "disc": "RSBE01",
            "launcher": { "name": "REX Launcher.elf", "file": "rex/1/launcher.bin", "bytes": 4, "sha256": "a".repeat(64) },
            "card": {
                "bytes": 65536,
                "packedBytes": 10,
                "root": "b".repeat(64),
                "index": { "file": "rex/1/card.index", "bytes": 50, "sha256": "c".repeat(64) },
                "parts": [{ "file": "rex/1/card.pack.000", "bytes": 10 }],
            },
            "art": { "file": "art/rex.png", "cover": false },
        })
    }

    /// `{ ...a, ...b }`.
    fn with(a: &Value, b: Value) -> Value {
        let mut out = a.as_object().unwrap().clone();
        for (k, v) in b.as_object().unwrap() {
            out.insert(k.clone(), v.clone());
        }
        Value::Object(out)
    }

    /// `const { key: _, ...rest } = a`.
    fn without(a: &Value, keys: &[&str]) -> Value {
        let mut out = a.as_object().unwrap().clone();
        for k in keys {
            out.shift_remove(*k);
        }
        Value::Object(out)
    }

    fn read(games: Vec<Value>) -> Vec<CatalogGame> {
        parse_catalog(&json!({ "format": 1, "games": games }).to_string(), "https://host/games/catalog.json").unwrap()
    }

    fn v<T: serde::Serialize>(x: &T) -> Value {
        serde_json::to_value(x).unwrap()
    }

    #[test]
    fn makes_its_files_addresses_whole_beside_the_catalog() {
        let rex = &read(vec![game()])[0];
        assert_eq!(rex.launcher.as_ref().unwrap().url.as_deref(), Some("https://host/games/rex/1/launcher.bin"));
        assert_eq!(rex.card.parts[0].url, "https://host/games/rex/1/card.pack.000");
        ppo_common::assert_json_eq!(v(&rex.art), json!({ "url": "https://host/games/art/rex.png", "cover": false }));
    }

    #[test]
    fn reads_an_ahead_block_of_its_level_before_games_and_none_of_a_higher_level() {
        let release = |catalog: Value| parse_catalog(&catalog.to_string(), "https://host/games/catalog.json").unwrap()[0].release.clone();
        let g = game();
        let next = with(&g, json!({ "release": "2" }));
        let later = with(&g, json!({ "release": "3" }));
        assert_eq!(release(json!({ "format": 1, "ahead": [{ "level": 1, "games": [next] }], "games": [g] })), "2");
        assert_eq!(release(json!({ "format": 1, "ahead": [{ "level": 2, "games": [next] }], "games": [g] })), "2");
        assert_eq!(release(json!({ "format": 1, "ahead": [{ "level": 3, "games": [next] }], "games": [g] })), "2");
        assert_eq!(release(json!({ "format": 1, "ahead": [{ "level": 4, "games": [next] }], "games": [g] })), "2");
        // A block for a newer launcher, or one that is not a block, is not read.
        assert_eq!(release(json!({ "format": 1, "ahead": [{ "level": 5, "games": [later] }, { "games": [next] }, 7], "games": [g] })), "1");
        // The highest level read comes first, whatever the order of the blocks.
        assert_eq!(release(json!({ "format": 1, "ahead": [{ "level": 1, "games": [later] }, { "level": 2, "games": [next] }], "games": [g] })), "2");
        // It keeps its game's place in `games`; a game only `ahead` has comes last.
        let other = with(&g, json!({ "id": "other" }));
        let only = with(&g, json!({ "id": "only" }));
        let ordered = json!({ "format": 1, "ahead": [{ "level": 1, "games": [only, next] }], "games": [other, g] });
        let got: Vec<String> = parse_catalog(&ordered.to_string(), "https://host/").unwrap().iter().map(|g| format!("{} {}", g.id, g.release)).collect();
        assert_eq!(got, ["other 1", "rex 2", "only 1"]);
        // An entry there that cannot be read leaves the game's entry in `games`.
        assert_eq!(release(json!({ "format": 1, "ahead": [{ "level": 1, "games": [with(&next, json!({ "disc": "x" }))] }], "games": [g] })), "1");
    }

    #[test]
    fn reads_a_game_that_is_only_an_sd_card_its_codes_on_its_card_our_store_its_only_download() {
        let card_only = without(&game(), &["launcher"]);
        let codes = json!({ "gct": "/codes/RSBE01.gct", "config": "/gameconfig.txt" });
        let official = json!([{ "kind": "zip", "url": "https://x/a.zip", "bytes": 9, "launcher": "a.elf", "card": "sd.raw", "downloadBytes": 9 }]);
        let universe = &read(vec![with(&card_only, json!({ "cardCodes": codes, "sources": official }))])[0];
        assert!(universe.launcher.is_none());
        ppo_common::assert_json_eq!(v(&universe.card_codes), codes);
        assert!(universe.sources.is_none());
        assert_eq!(universe.card.parts[0].url, "https://host/games/rex/1/card.pack.000");
        ppo_common::assert_json_eq!(
            v(&read(vec![with(&card_only, json!({ "cardCodes": { "gct": "/codes/RSBE01.gct", "config": null } }))])[0].card_codes),
            json!({ "gct": "/codes/RSBE01.gct", "config": null })
        );
        // Without codes, a path out of the card, or our store's pack: left out.
        assert!(read(vec![card_only.clone()]).is_empty());
        assert!(read(vec![with(&card_only, json!({ "cardCodes": { "gct": "/../../x.gct", "config": null } }))]).is_empty());
        assert!(read(vec![with(&card_only, json!({ "cardCodes": { "gct": "codes/RSBE01.gct", "config": null } }))]).is_empty());
        let card = with(&game()["card"], json!({ "parts": [], "packedBytes": 0 }));
        assert!(read(vec![with(&card_only, json!({ "cardCodes": codes, "card": card }))]).is_empty());
    }

    #[test]
    fn leaves_out_a_game_whose_id_launcher_name_sizes_or_addresses_are_not_safe() {
        let g = game();
        let launcher = &g["launcher"];
        assert!(read(vec![with(&g, json!({ "id": "../up" }))]).is_empty());
        assert!(read(vec![with(&g, json!({ "launcher": with(launcher, json!({ "name": "..\\evil.elf" })) }))]).is_empty());
        assert!(read(vec![with(&g, json!({ "launcher": with(launcher, json!({ "name": "run.exe" })) }))]).is_empty());
        assert!(read(vec![with(&g, json!({ "launcher": with(launcher, json!({ "file": "file:///c:/x" })) }))]).is_empty());
        assert!(read(vec![with(&g, json!({ "card": with(&g["card"], json!({ "packedBytes": 11 })) }))]).is_empty());
        assert!(read(vec![with(&g, json!({ "card": with(&g["card"], json!({ "bytes": 2f64.powi(60) })) }))]).is_empty());
        assert_eq!(read(vec![g.clone(), g.clone()]).len(), 1);
    }

    #[test]
    fn reads_a_games_official_downloads_with_or_without_our_store_behind_them() {
        let g = game();
        let source = json!({
            "kind": "zip",
            "url": "https://github.com/x/y/releases/download/v1/rex.zip",
            "bytes": 1000,
            "launcher": "rex/user/Launcher/REX Launcher.elf",
            "card": "rex/user/Wii/sd.raw",
            "downloadBytes": 900,
        });
        let parsed = json!({
            "kind": "zip",
            "url": source["url"],
            "bytes": 1000,
            "launcherEntry": source["launcher"],
            "cardEntry": source["card"],
            "downloadBytes": 900,
        });
        // Our store as the backup.
        let backed = &read(vec![with(&g, json!({ "sources": [source] }))])[0];
        ppo_common::assert_json_eq!(v(&backed.sources), json!([parsed]));
        assert_eq!(backed.launcher.as_ref().unwrap().url.as_deref(), Some("https://host/games/rex/1/launcher.bin"));
        assert_eq!(game_download_bytes(backed), 900);
        // Not on our store at all: no launcher file, no pack.
        let launcher = without(&g["launcher"], &["file"]);
        let card = without(&g["card"], &["parts", "packedBytes"]);
        let official = &read(vec![with(&g, json!({ "launcher": launcher, "card": card, "sources": [source] }))])[0];
        assert!(official.launcher.as_ref().unwrap().url.is_none());
        assert!(official.card.parts.is_empty());
        ppo_common::assert_json_eq!(v(&official.sources), json!([parsed]));
        // Our store only, as before.
        let ours = &read(vec![g.clone()])[0];
        assert!(ours.sources.is_none());
        assert_eq!(game_download_bytes(ours), 10);
        // Nowhere to get it from, half a store, or a download of a kind this launcher does not read: left out.
        assert!(read(vec![with(&g, json!({ "launcher": launcher, "card": card }))]).is_empty());
        assert!(read(vec![with(&g, json!({ "card": card, "sources": [source] }))]).is_empty());
        assert!(read(vec![with(&g, json!({ "launcher": launcher, "card": card, "sources": [with(&source, json!({ "kind": "rar" }))] }))]).is_empty());
        assert!(read(vec![with(&g, json!({ "launcher": launcher, "card": card, "sources": [with(&source, json!({ "url": "file:///c:/x.zip" }))] }))]).is_empty());
        // A kind it does not read beside one it does: the other stays.
        ppo_common::assert_json_eq!(v(&read(vec![with(&g, json!({ "sources": [with(&source, json!({ "kind": "rar" })), source] }))])[0].sources), json!([parsed]));
    }

    #[test]
    fn reads_a_makers_card_file_its_launcher_file_from_our_store() {
        let g = game();
        let url = "https://github.com/djpvstv/vBrawl/releases/download/v0.0.7/vBrawl_V4.raw";
        let source = json!({ "kind": "card", "url": url, "bytes": 65536 });
        let parsed = json!({ "kind": "card", "url": url, "bytes": 65536, "downloadBytes": 65536 });
        let backed = &read(vec![with(&g, json!({ "sources": [source] }))])[0];
        ppo_common::assert_json_eq!(v(&backed.sources), json!([parsed]));
        assert_eq!(game_download_bytes(backed), 65536);
        let card = without(&g["card"], &["parts", "packedBytes"]);
        let official = &read(vec![with(&g, json!({ "card": card, "sources": [source] }))])[0];
        assert_eq!(official.launcher.as_ref().unwrap().url.as_deref(), Some("https://host/games/rex/1/launcher.bin"));
        assert!(official.card.parts.is_empty());
        ppo_common::assert_json_eq!(v(&official.sources), json!([parsed]));
        assert!(read(vec![with(&g, json!({ "card": card, "sources": [with(&source, json!({ "bytes": 65535 }))] }))]).is_empty());
        assert!(read(vec![with(&g, json!({ "sources": [with(&source, json!({ "bytes": 65535 }))] }))])[0].sources.is_none());
        let launcher = without(&g["launcher"], &["file"]);
        assert!(read(vec![with(&g, json!({ "launcher": launcher, "card": card, "sources": [source] }))]).is_empty());
        let zip = json!({ "kind": "zip", "url": "https://x/a.zip", "bytes": 9, "launcher": "a.elf", "card": "sd.raw", "downloadBytes": 9 });
        assert!(read(vec![with(&g, json!({ "card": card, "sources": [zip] }))]).is_empty());
    }

    #[test]
    fn reads_a_games_save_and_leaves_out_one_whose_file_names_or_sizes_are_not_safe_the_game_stays() {
        let g = game();
        let save = json!({
            "file": "rex/save-1.bin",
            "bytes": 10,
            "sha256": "d".repeat(64),
            "files": [{ "name": "autosv0.bin", "bytes": 4 }, { "name": "banner.bin", "bytes": 6 }],
        });
        ppo_common::assert_json_eq!(
            v(&read(vec![with(&g, json!({ "save": save }))])[0].save),
            json!({ "url": "https://host/games/rex/save-1.bin", "bytes": 10, "sha256": "d".repeat(64), "files": save["files"] })
        );
        let files = save["files"].as_array().unwrap().clone();
        let plus = |extra: Value| {
            let mut f = files.clone();
            f.push(extra);
            Value::Array(f)
        };
        for bad in [
            with(&save, json!({ "files": plus(json!({ "name": "../fst.bin", "bytes": 1 })) })),
            with(&save, json!({ "files": plus(json!({ "name": "Banner.bin", "bytes": 1 })) })),
            with(&save, json!({ "files": [files[0]] })),
            with(&save, json!({ "files": plus(files[0].clone()) })),
            with(&save, json!({ "files": plus(json!({ "name": "x.bin", "bytes": 2f64.powi(40) })) })),
            with(&save, json!({ "sha256": "nope" })),
        ] {
            let rex = &read(vec![with(&g, json!({ "save": bad }))])[0];
            assert_eq!(rex.id, "rex");
            assert!(rex.save.is_none());
        }
    }

    #[test]
    fn calls_vbrawl_brawl_whatever_the_catalog_names_it() {
        let g = game();
        let got = read(vec![with(&g, json!({ "id": "vbrawl", "name": "vBrawl" })), with(&g, json!({ "id": "rex", "name": "REX" }))]);
        assert_eq!([got[0].name.as_str(), got[1].name.as_str()], ["Brawl", "REX"]);
    }

    #[test]
    fn throws_on_what_is_no_catalog() {
        assert!(parse_catalog("<html>", "https://host/").is_err());
        assert!(parse_catalog("{}", "https://host/").is_err());
    }

    #[test]
    fn reads_pictures_for_mods_by_their_launcher_file_and_none_from_a_catalog_without_them() {
        let icons = |list: Value| v(&parse_catalog_icons(&json!({ "format": 1, "games": [], "icons": list }).to_string(), "https://host/games/catalog.json"));
        let sha = "d".repeat(64);
        ppo_common::assert_json_eq!(
            icons(json!([{ "launcher": sha, "file": "art/rex-1a2b3c4d.png", "name": "REX" }])),
            json!([{ "launcher": sha, "art": { "url": "https://host/games/art/rex-1a2b3c4d.png", "cover": false } }])
        );
        ppo_common::assert_json_eq!(
            icons(json!([
                { "launcher": "rex", "file": "art/a.png" },
                { "launcher": sha, "file": "file:///c:/x.png" },
                { "launcher": sha, "file": "art/a.png", "cover": true },
                { "launcher": sha, "file": "art/b.png" },
            ])),
            json!([{ "launcher": sha, "art": { "url": "https://host/games/art/a.png", "cover": true } }])
        );
        let card = "e".repeat(64);
        ppo_common::assert_json_eq!(
            icons(json!([
                { "card": card, "launcher": sha, "file": "art/vs.png" },
                { "launcher": sha, "file": "art/rex.png" },
                { "card": card, "file": "art/late.png" },
            ])),
            json!([
                { "card": card, "art": { "url": "https://host/games/art/vs.png", "cover": false } },
                { "launcher": sha, "art": { "url": "https://host/games/art/rex.png", "cover": false } },
            ])
        );
        // (`icons: undefined` is left out of JSON.stringify)
        ppo_common::assert_json_eq!(v(&parse_catalog_icons(&json!({ "format": 1, "games": [] }).to_string(), "https://host/games/catalog.json")), json!([]));
        ppo_common::assert_json_eq!(v(&parse_catalog_icons("<html>", "https://host/")), json!([]));
    }

    #[test]
    fn reads_homes_chips_home_leaving_out_what_is_not_an_id_or_is_there_twice() {
        let home = |value: Option<Value>| {
            let mut c = json!({ "format": 1, "games": [] });
            if let Some(value) = value {
                c["home"] = value;
            }
            v(&parse_catalog_home(&c.to_string()))
        };
        ppo_common::assert_json_eq!(
            home(Some(json!({ "featured": ["pplus", "vbrawl", "combo-mode"], "more": ["rex-raturdays-te"] }))),
            json!({ "featured": ["pplus", "vbrawl", "combo-mode"], "more": ["rex-raturdays-te"] })
        );
        ppo_common::assert_json_eq!(home(Some(json!({ "featured": ["rex", "REX", "../x", 3, "rex"], "more": ["rex", "cobalt-x"] }))), json!({ "featured": ["rex"], "more": ["cobalt-x"] }));
        ppo_common::assert_json_eq!(home(Some(json!({ "featured": ["rex"] }))), json!({ "featured": ["rex"], "more": [] }));
        ppo_common::assert_json_eq!(home(None), Value::Null);
        ppo_common::assert_json_eq!(home(Some(json!({ "more": ["rex"] }))), Value::Null);
        ppo_common::assert_json_eq!(v(&parse_catalog_home("<html>")), Value::Null);
    }

    #[test]
    fn reads_the_training_packs_pinned_build_a_zip_with_its_size_and_sha256() {
        let base = "https://host/games/catalog.json";
        let training = |value: Value| {
            let mut c = json!({ "format": 1, "games": [] });
            c["training"] = value;
            v(&parse_catalog_training(&c.to_string(), base))
        };
        let sha = "a".repeat(64);
        ppo_common::assert_json_eq!(
            training(json!({ "version": "v1.0.1-bo1", "file": "training/TM.zip", "size": 1000, "sha256": sha })),
            json!({ "version": "v1.0.1-bo1", "url": "https://host/games/training/TM.zip", "size": 1000, "sha256": sha })
        );
        ppo_common::assert_json_eq!(
            training(json!({ "version": "v1", "url": "https://github.com/a/b/x.zip", "size": 5, "sha256": sha }))["url"],
            json!("https://github.com/a/b/x.zip")
        );
        ppo_common::assert_json_eq!(
            training(json!({ "version": "v1", "url": "http://x/y.zip", "size": 5, "sha256": sha }))["url"],
            json!("http://x/y.zip")
        );
        ppo_common::assert_json_eq!(training(json!({ "version": "v1", "url": "file:///y.zip", "size": 5, "sha256": sha })), Value::Null);
        ppo_common::assert_json_eq!(training(json!({ "version": "v 1", "file": "t.zip", "size": 5, "sha256": sha })), Value::Null);
        ppo_common::assert_json_eq!(training(json!({ "version": "v1", "file": "t.zip", "size": 0, "sha256": sha })), Value::Null);
        ppo_common::assert_json_eq!(training(json!({ "version": "v1", "file": "t.zip", "size": 5, "sha256": "A".repeat(64) })), Value::Null);
        ppo_common::assert_json_eq!(v(&parse_catalog_training(&json!({ "format": 1, "games": [] }).to_string(), base)), Value::Null);
        ppo_common::assert_json_eq!(v(&parse_catalog_training("<html>", base)), Value::Null);
    }
}
