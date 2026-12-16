//! Cases of src/card_codes.rs. Its fourth and fifth cases call the manager's `with_card_codes`
//! (`ppo_dolphin_mods::mods_manager::with_card_codes`).

use ppo_brawl_assets::fat32::{BufferReader, FatImage};
use ppo_brawl_assets::testing::fat_image::{build_fat, BuildFat, Node};
use ppo_dolphin_mods::build_hash_text::combine_build_hash;
use ppo_dolphin_mods::card_codes::*;
use ppo_dolphin_mods::mods_manager::with_card_codes;
use ppo_dolphin_mods::types::{CardCodeset, ModBuildParts};

use crate::common::TempDir;

fn gct() -> Vec<u8> {
    let hex = "00D0C0DE00D0C0DE04000000000000FFF000000000000000";
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn file(name: &str) -> Node {
    Node::file(name, b"x".to_vec())
}

fn image(tree: Vec<Node>) -> FatImage {
    FatImage::from_reader(BufferReader::new(build_fat(&BuildFat { fat: 32, partitioned: true, tree }))).unwrap()
}

fn set(gct: &str, config: Option<&str>) -> CardCodeset {
    CardCodeset { gct: gct.to_owned(), config: config.map(str::to_owned) }
}

#[test]
fn finds_gecko_oss_layout_codes_id_gct_with_the_cards_gameconfig_txt() {
    let mut img = image(vec![
        Node::dir("codes", vec![Node::file("rsbe01.gct", gct()).lower_case()]),
        file("gameconfig.txt"),
        Node::dir("APPS", vec![Node::dir("Gecko1931", vec![file("boot.elf")])]),
    ]);
    assert_eq!(find_card_codesets(&mut img, "RSBE01"), vec![set("/codes/rsbe01.gct", Some("/gameconfig.txt"))]);
}

#[test]
fn prefers_a_mod_folders_netplay_codes_with_its_own_gc_txt_folders_in_name_order_then_codes() {
    let mut img = image(vec![
        Node::dir("rex_", vec![file("RSBE01.GCT"), file("NETPLAY.GCT"), file("gc.txt")]),
        Node::dir("Cobalt", vec![file("RSBE01.GCT")]),
        Node::dir("codes", vec![file("RSBE01.GCT")]),
        Node::dir("private", vec![file("RSBE01.GCT")]),
        file("gameconfig.txt"),
    ]);
    assert_eq!(
        find_card_codesets(&mut img, "RSBE01"),
        vec![
            // Cobalt has no gc.txt of its own: the card's.
            set("/Cobalt/RSBE01.GCT", Some("/gameconfig.txt")),
            set("/rex_/NETPLAY.GCT", Some("/rex_/gc.txt")),
            set("/codes/RSBE01.GCT", Some("/gameconfig.txt")),
        ]
    );
}

#[test]
fn finds_nothing_on_a_card_without_codes_or_for_another_game() {
    let mut img = image(vec![Node::dir("Project+", vec![file("BOOST.GCT")])]);
    assert_eq!(find_card_codesets(&mut img, "RSBE01"), vec![]);
    assert!(is_card_codes_game(Some("RSBE01")));
    assert!(!is_card_codes_game(Some("SMNE01")));
    assert!(!is_card_codes_game(None));
}

fn parts(codes: Option<Option<String>>) -> ModBuildParts {
    let mut v = serde_json::json!({ "disc": "d".repeat(40), "launcher": null, "sd": true, "sdCard": "c".repeat(64) });
    if let Some(c) = codes {
        v["codes"] = serde_json::json!(c);
    }
    serde_json::from_value(v).unwrap()
}

/// The case's build: `{ id, name, discPath, launcherPath, sdPath, hash, parts, hashKey }`.
fn build() -> serde_json::Map<String, serde_json::Value> {
    let parts = serde_json::json!({ "disc": "d".repeat(40), "launcher": null, "sd": true, "sdCard": "c".repeat(64) });
    let hash = combine_build_hash(&serde_json::from_value(parts.clone()).unwrap());
    serde_json::json!({
        "id": "1",
        "name": "Universe",
        "discPath": "/Brawl.iso",
        "launcherPath": null,
        "sdPath": "/sd.raw",
        "hash": hash,
        "parts": parts,
        "hashKey": "k",
    })
    .as_object()
    .unwrap()
    .clone()
}

#[test]
fn is_in_the_hash_only_when_there_are_some_so_other_builds_keep_theirs() {
    let codes = set("/codes/rsbe01.gct", Some("/gameconfig.txt"));
    let with_codes = with_card_codes(&build(), Some(codes));
    assert_eq!(with_codes["parts"]["codes"], "/codes/rsbe01.gct|/gameconfig.txt");
    assert_ne!(with_codes["hash"], build()["hash"]);
    ppo_common::assert_json_eq!(with_card_codes(&with_codes, None)["hash"], build()["hash"]);
    assert_eq!(combine_build_hash(&parts(None)), combine_build_hash(&parts(Some(None))));
}

#[test]
fn is_not_used_with_a_launcher_which_brings_its_own() {
    let codes = set("/codes/rsbe01.gct", Some("/gameconfig.txt"));
    assert_eq!(active_card_codes(Some("/rex.elf"), Some("/sd.raw"), Some(&codes)), None);
    assert_eq!(card_codes_key(Some("/rex.elf"), Some("/sd.raw"), Some(&codes)), None);
    let mut launcher = build();
    launcher.insert("launcherPath".into(), "/rex.elf".into());
    launcher.insert("cardCodes".into(), serde_json::to_value(&codes).unwrap());
    ppo_common::assert_json_eq!(with_card_codes(&launcher, Some(codes.clone()))["hash"], build()["hash"]);
    assert_eq!(active_card_codes(None, Some("/sd.raw"), Some(&codes)), Some(&codes));
}

#[tokio::test]
async fn copies_the_codesets_files_out_of_the_card() {
    let dir = TempDir::new("card-codes-");
    let card = dir.join(&["sd.raw"]);
    std::fs::write(
        &card,
        build_fat(&BuildFat {
            fat: 32,
            partitioned: true,
            tree: vec![Node::dir("codes", vec![Node::file("RSBE01.gct", gct())]), Node::file("gameconfig.txt", b"hooktype = 7".to_vec())],
        }),
    )
    .unwrap();
    let files = extract_card_codes(&card, set("/codes/RSBE01.gct", Some("/gameconfig.txt")), &dir.str()).await.unwrap();
    assert_eq!(std::fs::read(&files.gct).unwrap(), gct());
    assert_eq!(std::fs::read_to_string(files.config.unwrap()).unwrap(), "hooktype = 7");
}
