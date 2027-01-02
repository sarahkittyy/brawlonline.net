//! Cases of src/plus_family.rs.

use ppo_brawl_assets::testing::fat_image::pattern;
use ppo_dolphin_install::sd_card::{install_plugin_on_sd_card, read_file_hash_from_image, sha256, PluginBinary, SdInstallAction, SdInstallOptions};
use ppo_dolphin_mods::plus_family::*;

use crate::common::{make_card, TempDir};

fn hex(pair: &str) -> String {
    pair.repeat(32)
}

fn codesets_in(folder: &str, codesets: &[Vec<u8>]) -> Vec<(String, Vec<u8>)> {
    CODESETS.iter().zip(codesets).map(|(name, data)| (format!("/{folder}/{name}"), data.clone())).collect()
}

fn card(dir: &TempDir, name: &str, files: &[(String, Vec<u8>)]) -> String {
    let image = dir.join(&[name]);
    let refs: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, d)| (p.as_str(), d.clone())).collect();
    make_card(&image, &refs);
    image
}

fn shas(codesets: &[Vec<u8>]) -> Vec<String> {
    codesets.iter().map(|c| sha256(c)).collect()
}

fn key_of(folder: &str, boot: &[u8], codesets: &[Vec<u8>]) -> String {
    let s = shas(codesets);
    let refs: Vec<Option<&str>> = s.iter().map(|c| Some(c.as_str())).collect();
    game_key(folder, Some(&sha256(boot)), &refs)
}

/// The builds with `id`'s codes changed.
fn with_codes(id: &str, codes: Vec<String>) -> (Vec<PlusFamilyBuild>, PlusFamilyBuild) {
    let mut builds = plus_family_builds().to_vec();
    let b = builds.iter_mut().find(|b| b.id == id).unwrap();
    b.codes = codes;
    let changed = b.clone();
    (builds, changed)
}

fn game(sd: Option<&str>, launcher: Option<&str>) -> PlusFamilyGame {
    PlusFamilyGame { sd_path: sd.map(str::to_owned), launcher_path: launcher.map(str::to_owned) }
}

// describe("gameKey")
#[test]
fn is_the_cores_key_brawl_online_online_game_build_h_tools_gamecode_game_key_py() {
    let (ab, o1, o2, o3) = (hex("ab"), hex("01"), hex("02"), hex("03"));
    assert_eq!(game_key("Cobalt", Some(&ab), &[Some(&o1), None, Some(&o2), Some(&o3)]), "Cobalt:0adfa62002f051c4dae5ebbb4c08298e");
    assert_eq!(game_key("P+Ex", Some(&ab), &[Some(&o1), Some(""), Some(&o2), Some(&o3)]), "P+Ex:0adfa62002f051c4dae5ebbb4c08298e");
    assert_eq!(game_key("", Some(&ab), &[]), "");
    assert_ne!(
        game_key("Cobalt", Some(&hex("ac")), &[Some(&o1), None, Some(&o2), Some(&o3)]),
        game_key("Cobalt", Some(&ab), &[Some(&o1), None, Some(&o2), Some(&o3)])
    );
    assert_eq!(CODESETS, ["NETPLAY.GCT", "NETBOOST.GCT", "RSBE01.GCT", "BOOST.GCT"]);
}

// describe("the supported builds")
#[test]
fn are_mms_games_table_without_project_server_config_games_json() {
    let ids: Vec<&str> = plus_family_builds().iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["pex-1.8", "cobalt-1.35.2", "rex-0.5", "rplus-2027.01.01", "vbrawl-v4", "combo-1.2.1", "minus-5.1.5", "cobalt-1.35", "cobalt-1.34", "rplus", "rex-raturdays-1.2.0"]);
    for b in plus_family_builds() {
        assert!(!b.codes.is_empty(), "{}", b.id);
        assert!(b.codes.iter().all(|c| c.len() == 32 && c.bytes().all(|x| x.is_ascii_digit() || (b'a'..=b'f').contains(&x))));
        assert_ne!(b.folder, "Project+");
        assert!(std::ptr::eq(plus_family_build(&b.id).unwrap(), b));
    }
    let own: Vec<&str> = plus_family_builds().iter().filter(|b| b.own_launcher()).map(|b| b.id.as_str()).collect();
    assert_eq!(own, ["rex-0.5", "rplus-2027.01.01", "vbrawl-v4", "combo-1.2.1", "minus-5.1.5", "rplus", "rex-raturdays-1.2.0"]);
    // One plugin for every build: no entry names a file.
    assert!(plus_family_builds().iter().all(|b| serde_json::to_value(b).unwrap().get("plugin").is_none()));
    assert!(plus_family_build("pplus").is_none());
}

#[test]
fn have_their_plugin_and_their_card_copy_apart_from_ps() {
    assert_eq!(plus_family_plugin_path("Cobalt"), "/Cobalt/pf/plugins/PPOnline.rel");
    assert_eq!(plus_family_plugin_path("rex_"), "/rex_/pf/plugins/PPOnline.rel");
    assert_eq!(plus_family_sd_card_folder("/n", "cobalt-1.34"), ppo_common::node_path::join(&["/n", "pponline-sd-cobalt-1.34"]));
}

// describe("replayModName")
#[test]
fn names_the_mod_a_replay_was_recorded_on() {
    assert_eq!(replay_mod_name(Some("Cobalt:fe22b89a8cf4cdaac89bc39227111c9f")).as_deref(), Some("Cobalt 1.34"));
    assert_eq!(replay_mod_name(Some("P+Ex:812d2df3a26681ce57c335c54e675a8a")).as_deref(), Some("Project+ Ex 1.8"));
    assert_eq!(replay_mod_name(Some("Cobalt:ee8a6422b0cd2077861a51574b09e742")).as_deref(), Some("Cobalt 1.34"));
    assert_eq!(replay_mod_name(Some("rex_:747b3fc31200c2aea36293fa91b2c657")).as_deref(), Some("REX 0.5"));
    assert_eq!(replay_mod_name(Some("rex_:2ca73eed0dbd9a83044d040a74bede71")).as_deref(), Some("REX 0.5"));
    assert_eq!(replay_mod_name(Some("Cobalt:00000000000000000000000000000000")).as_deref(), Some("Cobalt"));
    assert_eq!(replay_mod_name(Some("Project+:bc298983bc1e2e55afc2156e77069341")), None);
    assert_eq!(replay_mod_name(None), None);
    assert_eq!(replay_mod_name(Some("nonsense")), None);
}

#[test]
fn maps_a_recorded_build_key_to_its_supported_build_and_release_key() {
    let id = |k: &str| replay_mod_build(Some(k)).map(|b| b.id.as_str());
    assert_eq!(id("Cobalt:fe22b89a8cf4cdaac89bc39227111c9f"), Some("cobalt-1.34"));
    assert_eq!(id("Cobalt:ee8a6422b0cd2077861a51574b09e742"), Some("cobalt-1.34"));
    assert_eq!(id("P+Ex:812d2df3a26681ce57c335c54e675a8a"), Some("pex-1.8"));
    assert_eq!(id("rex_:747b3fc31200c2aea36293fa91b2c657"), Some("rex-0.5"));
    assert_eq!(id("rex_:2ca73eed0dbd9a83044d040a74bede71"), Some("rex-0.5"));
    assert_eq!(id("Cobalt:00000000000000000000000000000000"), None);
    assert_eq!(id("Project+:bc298983bc1e2e55afc2156e77069341"), None);
    assert!(replay_mod_build(None).is_none());

    assert_eq!(mod_release_key("cobalt-1.34"), "mod:cobalt-1.34");
    assert_eq!(mod_id_from_release(Some("mod:cobalt-1.34")).as_deref(), Some("cobalt-1.34"));
    assert_eq!(mod_id_from_release(Some("mod:rex-0.5")).as_deref(), Some("rex-0.5"));
    assert_eq!(mod_id_from_release(Some("v3.1.5")), None);
    assert_eq!(mod_id_from_release(None), None);
}

// describe("identifyPlusFamilyCard")
#[tokio::test]
async fn knows_a_card_by_its_folder_its_codesets_and_the_boot_file() {
    let root = TempDir::new("plus-family-");
    let boot = root.join(&["boot.dol"]);
    std::fs::write(&boot, pattern(4096, 7)).unwrap();
    let codesets = vec![pattern(1000, 1), pattern(1200, 2), pattern(900, 3), pattern(800, 4)];
    let files = codesets_in("Cobalt", &codesets);
    let image = card(&root, "cobalt.raw", &files);
    let key = key_of("Cobalt", &pattern(4096, 7), &codesets);
    let first_cobalt = plus_family_builds().iter().find(|b| b.folder == "Cobalt").unwrap().id.clone();
    let (builds, cobalt) = with_codes(&first_cobalt, vec![key.split(':').nth(1).unwrap().to_owned()]);
    let expected = PlusFamilyCard { build: cobalt.clone(), key: key.clone(), boot_file: boot.clone() };
    assert_eq!(identify_plus_family_card_in(&builds, &game(Some(&image), None), &boot).await, Some(expected.clone()));
    // It boots P+'s Netplay Launcher, whatever launcher the game names.
    assert_eq!(identify_plus_family_card_in(&builds, &game(Some(&image), Some("/x.elf")), &boot).await, Some(expected.clone()));
    assert_eq!(plus_family_game_settings(&expected), None);
    // Another boot file (another P+ release's launcher) is another key.
    let other = root.join(&["other.dol"]);
    std::fs::write(&other, pattern(4096, 8)).unwrap();
    assert_eq!(identify_plus_family_card_in(&builds, &game(Some(&image), None), &other).await, None);
    // A changed codeset (another release of the mod) is not this build.
    let mut changed_files = files.clone();
    changed_files[0].1 = pattern(1000, 9);
    let changed = card(&root, "cobalt2.raw", &changed_files);
    assert_eq!(identify_plus_family_card_in(&builds, &game(Some(&changed), None), &boot).await, None);
    // The same files in P+'s folder, or no card, or a file that is no card.
    let pplus = card(&root, "pplus.raw", &codesets_in("Project+", &codesets));
    assert_eq!(identify_plus_family_card_in(&builds, &game(Some(&pplus), None), &boot).await, None);
    assert_eq!(identify_plus_family_card_in(&builds, &game(None, None), &boot).await, None);
    assert_eq!(identify_plus_family_card_in(&builds, &game(Some(&boot), None), &boot).await, None);
    assert_eq!(identify_plus_family_card_in(&builds, &game(Some(&image), None), &root.join(&["missing.dol"])).await, None);
}

#[tokio::test]
async fn boots_a_build_on_its_normal_codes_from_pplus_offline_launcher() {
    let root = TempDir::new("plus-family-");
    let netplay = root.join(&["Project+ Netplay Launcher.dol"]);
    let offline = root.join(&["Project+ Offline Launcher.dol"]);
    std::fs::write(&netplay, pattern(4096, 7)).unwrap();
    let codesets = vec![pattern(1000, 1), pattern(1200, 2), pattern(900, 3), pattern(800, 4)];
    let image = card(&root, "cobalt.raw", &codesets_in("Cobalt", &codesets));
    let code = |boot: &[u8]| key_of("Cobalt", boot, &codesets).split(':').nth(1).unwrap().to_owned();
    let first_cobalt = plus_family_builds().iter().find(|b| b.folder == "Cobalt").unwrap().id.clone();
    let (mut builds, _) = with_codes(&first_cobalt, vec![code(&pattern(4096, 8))]);
    builds.iter_mut().find(|b| b.id == first_cobalt).unwrap().offline_boot = Some(true);
    let game = game(Some(&image), None);
    // Without that launcher it is not found, and the builds after it still are.
    assert_eq!(identify_plus_family_card_in(&builds, &game, &netplay).await, None);
    let mut with_old = builds.clone();
    with_old.iter_mut().rfind(|b| b.folder == "Cobalt").unwrap().codes = vec![code(&pattern(4096, 7))];
    let old = identify_plus_family_card_in(&with_old, &game, &netplay).await.unwrap();
    assert!(old.build.id != first_cobalt && old.boot_file == netplay);
    std::fs::write(&offline, pattern(4096, 8)).unwrap();
    let found = identify_plus_family_card_in(&builds, &game, &netplay).await.unwrap();
    assert_eq!((found.build.id.as_str(), found.boot_file.as_str()), (first_cobalt.as_str(), offline.as_str()));
    assert_eq!(found.key, key_of("Cobalt", &pattern(4096, 8), &codesets));
}

#[tokio::test]
async fn reads_combo_modes_codesets_from_its_code_folder_the_one_above_its_files_core_code_folders() {
    assert_eq!(code_folders("Project+"), ["Project+"]);
    assert_eq!(code_folders("ComboMode+/rsbe"), ["ComboMode+/rsbe", "ComboMode+"]);
    let root = TempDir::new("plus-family-");
    let boot = root.join(&["combo.elf"]);
    std::fs::write(&boot, pattern(4096, 11)).unwrap();
    let codesets = vec![pattern(1000, 12), pattern(1200, 13), pattern(900, 14), pattern(800, 15)];
    let mut files = vec![("/ComboMode+/rsbe/pf/plugins/x.rel".to_owned(), pattern(64, 16))];
    files.extend(codesets_in("ComboMode+", &codesets));
    let image = card(&root, "combo.raw", &files);
    let key = key_of("ComboMode+/rsbe", &pattern(4096, 11), &codesets);
    assert_eq!(card_key(&image, "ComboMode+/rsbe", &boot).await, Some(key.clone()));
    let combo_id = plus_family_builds().iter().find(|b| b.folder == "ComboMode+/rsbe").unwrap();
    assert!(combo_id.own_launcher());
    let (builds, combo) = with_codes(&combo_id.id, vec![key.split(':').nth(1).unwrap().to_owned()]);
    assert_eq!(
        identify_plus_family_card_in(&builds, &game(Some(&image), Some(&boot)), "/pplus.dol").await,
        Some(PlusFamilyCard { build: combo, key: key.clone(), boot_file: boot.clone() })
    );
    // A codeset in the files' folder is the one that counts (every other build keeps them there).
    let mut own_files = files.clone();
    own_files.push(("/ComboMode+/rsbe/NETPLAY.GCT".to_owned(), pattern(1000, 17)));
    let own = card(&root, "combo-own.raw", &own_files);
    assert_ne!(card_key(&own, "ComboMode+/rsbe", &boot).await, Some(key));
}

#[tokio::test]
async fn boots_a_build_with_launchers_of_its_own_rex_from_the_games_with_mmu_emulation_off() {
    let root = TempDir::new("plus-family-");
    let elf = root.join(&["REX Netplay Launcher.elf"]);
    std::fs::write(&elf, pattern(5000, 11)).unwrap();
    let pplus_boot = root.join(&["pplus.dol"]);
    std::fs::write(&pplus_boot, pattern(4096, 7)).unwrap();
    let codesets = vec![pattern(1100, 1), pattern(1300, 2), pattern(950, 3), pattern(850, 4)];
    let image = card(&root, "rex.raw", &codesets_in("rex_", &codesets));
    let key = key_of("rex_", &pattern(5000, 11), &codesets);
    assert!(plus_family_build("rex-0.5").unwrap().own_launcher());
    let (builds, rex) = with_codes("rex-0.5", vec!["0".repeat(32), key.split(':').nth(1).unwrap().to_owned()]);
    let found = identify_plus_family_card_in(&builds, &game(Some(&image), Some(&elf)), &pplus_boot).await;
    assert_eq!(found, Some(PlusFamilyCard { build: rex, key: key.clone(), boot_file: elf.clone() }));
    // Not from P+'s launcher, and not without its own.
    assert_eq!(identify_plus_family_card_in(&builds, &game(Some(&image), Some(&pplus_boot)), &pplus_boot).await, None);
    assert_eq!(identify_plus_family_card_in(&builds, &game(Some(&image), None), &pplus_boot).await, None);
    // Dolphin's settings for that boot file ("ID-" and its name, ConfigManager.cpp): MMU off.
    assert_eq!(
        plus_family_game_settings(&found.unwrap()),
        Some(GameSettingsFile {
            file: ppo_common::node_path::join(&["GameSettings", "ID-REX Netplay Launcher.ini"]),
            text: "[Core]\nCPUThread = True\nMMU = False\n".to_owned(),
        })
    );
}

#[tokio::test]
async fn gets_our_plugin_in_the_mods_own_folder_on_a_copy_the_players_card_untouched() {
    let root = TempDir::new("plus-family-");
    let source = card(&root, "mod.raw", &[("/Cobalt/pf/plugins/AsyncRSP.rel".to_owned(), pattern(3000, 5))]);
    let before = sha256(&std::fs::read(&source).unwrap());
    let data = pattern(18_000, 6);
    let sd_path = plus_family_plugin_path("Cobalt");
    let plugin = PluginBinary { sha256: sha256(&data), data: data.clone(), source: "PPOnline.rel".to_owned() };
    let output_dir = plus_family_sd_card_folder(&root.str(), "cobalt-1.34");
    let result = install_plugin_on_sd_card(SdInstallOptions { sd_path: Some(&sd_path), ..SdInstallOptions::new(&source, &output_dir, &plugin) })
        .await
        .unwrap();
    assert_eq!(result.action, SdInstallAction::Copied);
    assert_eq!(result.image, root.join(&["pponline-sd-cobalt-1.34", "sd.raw"]));
    assert_eq!(read_file_hash_from_image(&result.image, &sd_path).await, Some(sha256(&data)));
    assert_eq!(read_file_hash_from_image(&result.image, "/Cobalt/pf/plugins/AsyncRSP.rel").await, Some(sha256(&pattern(3000, 5))));
    assert_eq!(read_file_hash_from_image(&result.image, "/Project+/pf/plugins/PPOnline.rel").await, None);
    assert_eq!(sha256(&std::fs::read(&source).unwrap()), before);
}

// describe("replayPlaysOn")
#[test]
fn plays_project_replays_on_their_release_and_never_a_mods() {
    let on = |release: Option<&str>, is_mod: bool| ReplayPlaysOn { release: release.map(str::to_owned), is_mod };
    assert_eq!(replay_plays_on(None, Some("v3.2.1"), "v3.2.1"), on(None, false));
    assert_eq!(replay_plays_on(None, Some("v3.1.5"), "v3.2.1"), on(Some("v3.1.5"), false));
    assert_eq!(replay_plays_on(None, None, "v3.2.1"), on(None, false));
    assert_eq!(replay_plays_on(Some("Project+:bc298983bc1e2e55afc2156e77069341"), Some("v3.2.1"), "v3.2.1"), on(None, false));
    assert_eq!(replay_plays_on(Some("Cobalt:fe22b89a8cf4cdaac89bc39227111c9f"), Some("v3.2.1"), "v3.2.1"), on(Some("Cobalt 1.34"), true));
    assert_eq!(replay_plays_on(Some("REX:0123"), None, "v3.2.1"), on(Some("REX"), true));
}

// describe("plainBuildName")
#[test]
fn names_each_game_of_a_search_without_its_release() {
    let names: Vec<String> =
        plus_family_builds().iter().filter(|b| !b.retired()).map(|b| plain_build_name(&b.name, b.catalog_id.as_deref())).collect();
    for want in ["Brawl", "REX", "Cobalt", "R+", "Project+ Ex"] {
        assert!(names.iter().any(|n| n == want), "{want} in {names:?}");
    }
}

#[test]
fn drops_the_release_numbers_at_the_end_of_a_build_no_catalog_game_has() {
    assert_eq!(plain_build_name("Some Mod v2 1.0.3", None), "Some Mod");
    assert_eq!(plain_build_name("1.0", None), "1.0");
}
