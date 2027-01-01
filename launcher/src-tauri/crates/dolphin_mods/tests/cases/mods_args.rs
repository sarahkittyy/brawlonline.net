//! Cases of src/mods_args.rs.

use ppo_common::node_path::{join, resolve};
use ppo_common::test_mode::{inactive_test_mode, TestModeOptions};
use ppo_dolphin_base::netplay_args::LOGGING_CONFIG_ARGS;
use ppo_dolphin_mods::card_codes::CardCodesFiles;
use ppo_dolphin_mods::mod_textures::ModTextures;
use ppo_dolphin_mods::mods_args::*;
use ppo_dolphin_mods::types::{ModRoomBuild, ModsController, ModsSdChoice};

struct Fixture {
    user_args: Vec<String>,
    disc: String,
    dol: String,
    sd: String,
    hash: String,
    inactive: TestModeOptions,
}

fn fixture() -> Fixture {
    Fixture {
        user_args: vec!["-u".into(), resolve(&["/data/netplay/User"])],
        disc: resolve(&["/games/Brawl.iso"]),
        dol: resolve(&["/games/Minus/MinusLauncher/minus.dol"]),
        sd: resolve(&["/games/Minus/sd.raw"]),
        hash: format!("3f9a1c07{}beef", "0".repeat(52)),
        inactive: inactive_test_mode(),
    }
}

impl Fixture {
    fn input<'a>(&'a self, launcher: bool, sd: bool, room: Option<&'a ModsRoomArg>) -> ModsArgsInput<'a> {
        ModsArgsInput {
            user_args: &self.user_args,
            disc_path: &self.disc,
            launcher_path: launcher.then_some(self.dol.as_str()),
            sd_path: sd.then_some(self.sd.as_str()),
            textures: None,
            card_codes: None,
            room,
            offline: None,
            test_mode: &self.inactive,
        }
    }

    fn join_room(&self, name: &str, controller: ModsController) -> ModsRoomArg {
        ModsRoomArg::Join(ModsJoinArg {
            join: "KFQB".into(),
            build: ModRoomBuild { hash: self.hash.clone(), name: name.into(), ..Default::default() },
            controller,
            sd_sync: None,
            sd_listing: None,
            starter: None,
            codes: None,
            start_save: None,
        })
    }
}

fn strs(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn has_textures(args: &[String]) -> bool {
    args.iter().any(|a| a.starts_with("Dolphin.General.LoadPath=") || a.starts_with("Graphics.Settings.HiresTextures"))
}

// describe("buildModsDolphinArgs")

#[test]
fn boots_the_launcher_with_the_build_s_sd_card_and_disc_and_opens_the_room() {
    let f = fixture();
    let room = ModsRoomArg::Host(ModsHostArg {
        host: true,
        build: ModRoomBuild { hash: f.hash.clone(), name: "Brawl Minus".into(), ..Default::default() },
        public: Some(serde_json::Value::Bool(false)),
        controller: ModsController::Gc,
        lobby: None,
        codes: None,
        code_keys: None,
        start_save: None,
        start_save_is_store: None,
        tournament: None,
    });
    let args = build_mods_dolphin_args(&f.input(true, true, Some(&room))).unwrap();
    let mut want = f.user_args.clone();
    want.extend(strs(&LOGGING_CONFIG_ARGS));
    want.extend([
        "-C".into(),
        format!("Dolphin.General.WiiSDCardPath={}", f.sd),
        "-C".into(),
        "Dolphin.Core.WiiSDCard=True".into(),
        "-C".into(),
        "Dolphin.Core.WiiSDCardEnableFolderSync=False".into(),
        "-C".into(),
        format!("Dolphin.Core.DefaultISO={}", f.disc),
        "-e".into(),
        f.dol.clone(),
        "--mods-room".into(),
        format!(r#"{{"host":true,"build":{{"hash":"{}","name":"Brawl Minus"}},"public":false,"controller":"gc"}}"#, f.hash),
    ]);
    assert_eq!(args, want);
}

#[test]
fn plays_a_wii_game_offline_on_its_store_as_the_nand_a_gamecube_game_on_its_store_s_card_no_room() {
    let f = fixture();
    let store = resolve(&["/data/netplay/User/Saves/3f9a1c0700000000"]);
    let nand = ModsOfflineSaves::WiiNand(store.clone());
    let wii = build_mods_dolphin_args(&ModsArgsInput { offline: Some(&nand), ..f.input(true, true, None) }).unwrap();
    assert!(!wii.contains(&"--mods-room".to_owned()));
    assert_eq!(wii[wii.len() - 4..], ["-e".to_owned(), f.dol.clone(), "-C".into(), format!("Dolphin.General.NANDRootPath={store}")]);
    let card = join(&[&store, "GC"]);
    let gc_card = ModsOfflineSaves::GcCard(card.clone());
    let gc = build_mods_dolphin_args(&ModsArgsInput { offline: Some(&gc_card), ..f.input(false, false, None) }).unwrap();
    assert!(!gc.contains(&"--mods-room".to_owned()));
    assert_eq!(
        gc[gc.len() - 6..],
        ["-e".to_owned(), f.disc.clone(), "-C".into(), "Dolphin.Core.SlotA=8".into(), "-C".into(), format!("Dolphin.Core.GCIFolderAPathOverride={card}")]
    );
}

#[test]
fn boots_the_disc_itself_without_an_sd_card_for_a_vanilla_build_and_joins_by_code() {
    let f = fixture();
    let room = f.join_room("Brawl", ModsController::Wiimote);
    let args = build_mods_dolphin_args(&f.input(false, false, Some(&room))).unwrap();
    assert!(args.contains(&"Dolphin.Core.WiiSDCard=False".to_owned()));
    let json = format!(r#"{{"join":"KFQB","build":{{"hash":"{}","name":"Brawl"}},"controller":"wiimote"}}"#, f.hash);
    assert_eq!(args[args.len() - 4..], ["-e".to_owned(), f.disc.clone(), "--mods-room".into(), json]);
    let parsed: serde_json::Value = serde_json::from_str(args.last().unwrap()).unwrap();
    ppo_common::assert_json_eq!(parsed, serde_json::json!({ "join": "KFQB", "build": { "hash": f.hash, "name": "Brawl" }, "controller": "wiimote" }));
}

#[test]
fn tells_dolphin_the_player_s_answer_to_the_sd_card_question_asked_before_it_started() {
    let f = fixture();
    let ModsRoomArg::Join(mut join) = f.join_room("REX", ModsController::Gc) else { unreachable!() };
    join.sd_sync = Some(ModsSdChoice::Overwrite);
    let room = ModsRoomArg::Join(join);
    let args = build_mods_dolphin_args(&f.input(true, true, Some(&room))).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(args.last().unwrap()).unwrap();
    assert_eq!(parsed["sd_sync"], "overwrite");
}

#[test]
fn boots_the_disc_with_the_sd_card_s_codes_for_dolphin_to_install_never_with_a_launcher() {
    let f = fixture();
    let card_codes = CardCodesFiles { gct: resolve(&["/User/CardCodes/card.gct"]), config: Some(resolve(&["/User/CardCodes/card-config.txt"])) };
    let args = build_mods_dolphin_args(&ModsArgsInput { card_codes: Some(&card_codes), ..f.input(false, true, None) }).unwrap();
    let at = args.iter().position(|a| *a == format!("Dolphin.Core.CardCodes={}", card_codes.gct)).unwrap();
    assert!(at > 0);
    assert_eq!(args[at - 1], "-C");
    assert_eq!(args[at + 1..at + 3], ["-C".to_owned(), format!("Dolphin.Core.CardCodesConfig={}", card_codes.config.as_ref().unwrap())]);
    assert_eq!(args[args.len() - 2..], ["-e".to_owned(), f.disc.clone()]);
    let launcher = build_mods_dolphin_args(&ModsArgsInput { card_codes: Some(&card_codes), ..f.input(true, true, None) }).unwrap();
    assert!(!launcher.iter().any(|a| a.starts_with("Dolphin.Core.CardCodes")));
}

#[test]
fn refuses_a_path_dolphin_would_cut_at_its() {
    let f = fixture();
    let room = f.join_room("", ModsController::Gc);
    let disc = resolve(&["/games/a=b/Brawl.iso"]);
    let err = build_mods_dolphin_args(&ModsArgsInput { disc_path: &disc, ..f.input(false, false, Some(&room)) }).unwrap_err();
    assert!(err.message.contains("cannot contain \"=\""));
}

#[test]
fn loads_the_mod_folder_s_hd_textures_with_custom_textures_on() {
    let f = fixture();
    let load = resolve(&["/games/Minus/User/Load"]);
    let textures = ModTextures { load_path: load.clone() };
    let room = f.join_room("", ModsController::Gc);
    let args = build_mods_dolphin_args(&ModsArgsInput { textures: Some(&textures), ..f.input(true, true, Some(&room)) }).unwrap();
    let at = args.iter().position(|a| *a == format!("Dolphin.General.LoadPath={load}")).unwrap();
    assert!(at > 0);
    assert_eq!(args[at - 1..at + 3], ["-C".to_owned(), format!("Dolphin.General.LoadPath={load}"), "-C".into(), "Graphics.Settings.HiresTextures=True".into()]);
    let last = args.last().unwrap().clone();
    assert_eq!(args[args.len() - 4..], ["-e".to_owned(), f.dol.clone(), "--mods-room".into(), last]);
}

#[test]
fn leaves_the_textures_out_not_the_room_for_a_load_path_with() {
    let f = fixture();
    let textures = ModTextures { load_path: resolve(&["/games/a=b/User/Load"]) };
    let room = f.join_room("", ModsController::Gc);
    let args = build_mods_dolphin_args(&ModsArgsInput { textures: Some(&textures), ..f.input(false, false, Some(&room)) }).unwrap();
    assert!(!has_textures(&args));
}

#[test]
fn sets_no_load_path_or_textures_without_a_pack_in_the_mod_folder() {
    let f = fixture();
    let room = f.join_room("", ModsController::Gc);
    let args = build_mods_dolphin_args(&f.input(true, true, Some(&room))).unwrap();
    assert!(!has_textures(&args));
}

#[test]
fn puts_the_harness_port_last_in_test_mode() {
    let f = fixture();
    let room = f.join_room("", ModsController::Gc);
    let test_mode = TestModeOptions { active: true, harness_port: Some(23456), dolphin_extra_args: strs(&["-v", "Null"]), ..inactive_test_mode() };
    let args = build_mods_dolphin_args(&ModsArgsInput { test_mode: &test_mode, ..f.input(false, false, Some(&room)) }).unwrap();
    assert_eq!(args[args.len() - 4..], strs(&["--harness-port", "23456", "-v", "Null"]));
}
