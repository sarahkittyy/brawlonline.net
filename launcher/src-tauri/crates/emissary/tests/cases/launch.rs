//! Starting EmissaryRecomp: the launch config, the Brawl save, the playback program's UserData and
//! configIniOverrides.

use std::path::Path;
use std::sync::Arc;

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
use ppo_dolphin_install::brawl_save::{brawl_save_dir, BRAWL_BANNER_SIZE};
use ppo_emissary::launch::*;
use ppo_emissary::test_support::Scratch;

/// `codeFolders` as ppo-dolphin-mods' plus_family gives it.
pub fn code_folders() -> CodeFolders {
    Arc::new(|folder: &str| {
        let parts: Vec<&str> = folder.split('/').collect();
        (0..parts.len()).map(|i| parts[..parts.len() - i].join("/")).collect()
    })
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

fn card(root: &Path, name: &str, files: &[(&str, &str)]) -> String {
    let image = root.join(name);
    make_empty_fat32_image(&image, EmptyFat32::default()).unwrap();
    let mut vol = Fat32Volume::open_with(&image, true).unwrap();
    for (p, text) in files {
        let bytes: Vec<u8> = text.chars().map(|c| c as u8).collect();
        vol.write_file(p, &bytes).unwrap();
    }
    vol.close().unwrap();
    image.to_string_lossy().into_owned()
}

// What a USB Loader GX-based launcher keeps after its strings (vBrawl V4's Netplay Launcher.dol, in short).
const BUILT_IN: &str = "RSBE??:\r\ncodeliststart = 80566528\r\ncodelistend = 80597800\r\nhooktype = 7\r\npoke(800042B8, 60000000)\r\npokeifequal(803E9930, 4BFECA1D, 803E9930, 60000000)";

fn boot_bytes(text: &str) -> Vec<u8> {
    let mut out = vec![0x7f, 0x45, 0x00, 0x10];
    out.extend(text.chars().map(|c| c as u8));
    out.extend([0xff, 0xfa, 0xf3]);
    out
}

mod boot_file_game_config {
    use super::*;

    #[test]
    fn finds_a_launchers_built_in_loader_settings_up_to_the_first_byte_that_isnt_text() {
        let got = boot_file_game_config(&boot_bytes(&format!("</html>\0\0\0{BUILT_IN}"))).unwrap();
        assert_eq!(latin1(&got), format!("{BUILT_IN}\r\n"));
        // REX's launchers name the game RSB?01.
        let rex = "RSB?01:\r\ncodeliststart = 80570000\r\ncodelistend = 80580000\r\nhooktype = 7";
        assert_eq!(latin1(&boot_file_game_config(&boot_bytes(rex)).unwrap()), format!("{rex}\r\n"));
    }

    #[test]
    fn is_null_for_a_file_without_one() {
        assert_eq!(boot_file_game_config(&boot_bytes("sd:/%s/%s gc.txt NETPLAY.gct codeliststart")), None);
    }
}

mod read_netplay_codeset {
    use super::*;

    #[test]
    fn reads_the_codeset_from_the_first_folder_up_that_has_it_combo_modes_are_one_above_its_files() {
        let root = Scratch::new("launch-codes");
        let image = card(
            root.path(),
            "combo.raw",
            &[
                ("/ComboMode+/NETPLAY.GCT", "combo codes"),
                ("/ComboMode+/rsbe/pf/x.pac", "file"),
                ("/Project+/NETPLAY.GCT", "p+ codes"),
                ("/Project+/RSBE01.GCT", "p+ offline"),
            ],
        );
        let mut fat = FatImage::open(&image).unwrap();
        let f = code_folders();
        assert_eq!(latin1(&read_netplay_codeset(&mut fat, "ComboMode+/rsbe", NETPLAY_CODESET, &f).unwrap()), "combo codes");
        assert_eq!(latin1(&read_netplay_codeset(&mut fat, "Project+", NETPLAY_CODESET, &f).unwrap()), "p+ codes");
        assert_eq!(latin1(&read_netplay_codeset(&mut fat, "Project+", OFFLINE_CODESET, &f).unwrap()), "p+ offline");
        assert!(read_netplay_codeset(&mut fat, "ComboMode+/rsbe", OFFLINE_CODESET, &f).is_err());
        fat.close().unwrap();
    }

    #[test]
    fn a_mod_with_one_codeset_plays_online_with_it() {
        let root = Scratch::new("launch-one-codeset");
        let image = card(root.path(), "minus.raw", &[("/Minusery/RSBE01.GCT", "minus codes")]);
        let mut fat = FatImage::open(&image).unwrap();
        assert_eq!(latin1(&read_netplay_codeset(&mut fat, "Minusery", NETPLAY_CODESET, &code_folders()).unwrap()), "minus codes");
    }
}

mod netplay_gecko_config_of {
    use super::*;

    const FOLDER_CONFIG: &str = "RSBE??:\r\ncodeliststart = 80566528\r\ncodelistend = 80580000\r\nhooktype = 7\r\n";

    #[test]
    fn takes_the_folders_gc_txt_first_then_the_cards_gameconfig_txt_as_the_launchers_read_them() {
        let root = Scratch::new("launch-gc");
        let image = card(root.path(), "both.raw", &[("/Project+/NETPLAY.GCT", "codes"), ("/Project+/gc.txt", FOLDER_CONFIG), ("/gameconfig.txt", "card wide")]);
        let mut fat = FatImage::open(&image).unwrap();
        let f = code_folders();
        assert_eq!(latin1(&netplay_gecko_config_of(&mut fat, "Project+", None, &f).unwrap()), FOLDER_CONFIG);
        assert_eq!(latin1(&netplay_gecko_config_of(&mut fat, "vBrawl", None, &f).unwrap()), "card wide");
        fat.close().unwrap();
    }

    #[test]
    fn takes_the_boot_files_built_in_settings_when_the_card_has_none_vbrawl_v4() {
        let root = Scratch::new("launch-boot");
        let image = card(root.path(), "vbrawl.raw", &[("/vBrawl/NETPLAY.GCT", "codes")]);
        let boot = root.path().join("vBrawl Netplay Launcher.dol");
        std::fs::write(&boot, boot_bytes(BUILT_IN)).unwrap();
        let mut fat = FatImage::open(&image).unwrap();
        let f = code_folders();
        let boot_s = boot.to_string_lossy();
        assert_eq!(latin1(&netplay_gecko_config_of(&mut fat, "vBrawl", Some(&boot_s), &f).unwrap()), format!("{BUILT_IN}\r\n"));
        let err = netplay_gecko_config_of(&mut fat, "vBrawl", None, &f).unwrap_err();
        assert!(err.message().contains("no /vBrawl/gc.txt or /gameconfig.txt"), "{err}");
        let plain = root.path().join("plain.dol");
        std::fs::write(&plain, boot_bytes("nothing here")).unwrap();
        let err = netplay_gecko_config_of(&mut fat, "vBrawl", Some(&plain.to_string_lossy()), &f).unwrap_err();
        assert!(err.message().contains("plain.dol names no code list"), "{err}");
        fat.close().unwrap();
    }
}

mod config_interpolates {
    use super::*;

    fn config(video: &[&str]) -> String {
        let mut lines = vec!["[paths]", "dvd_root = \"D:/brawl\"", "", "[video]"];
        lines.extend(video);
        lines.extend(["", "[audio]", "muted = false", ""]);
        lines.join("\n")
    }

    #[test]
    fn reads_a_toml_value_a_basic_string_unquoted_a_comment_left_out() {
        let text = config(&["frame_interpolation_fps = 120 # 0, 120, 180", "frame_interpolation_mode = \"interpolate\""]);
        assert_eq!(get_toml_value(&text, "video", "frame_interpolation_fps").as_deref(), Some("120"));
        assert_eq!(get_toml_value(&text, "video", "frame_interpolation_mode").as_deref(), Some("interpolate"));
        assert_eq!(get_toml_value(&text, "paths", "dvd_root").as_deref(), Some("D:/brawl"));
        assert_eq!(get_toml_value(&text, "audio", "frame_interpolation_fps"), None);
    }

    #[test]
    fn is_on_only_above_60_fps_with_interpolate() {
        let interpolate = "frame_interpolation_mode = \"interpolate\"";
        assert!(config_interpolates(&config(&["frame_interpolation_fps = 120", interpolate])));
        assert!(!config_interpolates(&config(&["frame_interpolation_fps = 240", "frame_interpolation_mode = \"predict\""])));
        // Predict when the mode is left out.
        assert!(!config_interpolates(&config(&["frame_interpolation_fps = 180"])));
        assert!(!config_interpolates(&config(&["frame_interpolation_fps = 0", interpolate])));
        assert!(!config_interpolates(&config(&[interpolate])));
        assert!(!config_interpolates(""));
    }
}

mod prepare_emissary_launch {
    use super::*;

    const GC_TXT: &str = "RSBE??:\r\ncodeliststart = 80566528\r\ncodelistend = 80580000\r\nhooktype = 7\r\n";

    async fn start(root: &Path, name: &str, codeset: Option<&str>, card_writes: bool, present_at_copy: bool) -> (Vec<(String, String)>, String) {
        let dir = root.join(name);
        let save = dir.join("NetplaySave");
        std::fs::create_dir_all(save.join("title")).unwrap();
        let nand = dir.join("Wii");
        std::fs::create_dir_all(&nand).unwrap();
        let sd = card(root, &format!("{name}.raw"), &[("/Project+/NETPLAY.GCT", "netplay codes"), ("/Project+/RSBE01.GCT", "offline codes"), ("/Project+/gc.txt", GC_TXT)]);
        let user_data = dir.join("UserData");
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let env = prepare_emissary_launch(
            &EmissaryLaunchInput {
                user_data: s(&user_data),
                game_folder: s(&dir.join("game")),
                sd_card_image: sd,
                netplay_save: s(&save),
                netplay_nand: s(&nand),
                online_user_folder: s(&dir.join("User")),
                folder: None,
                boot_file: None,
                codeset: codeset.map(str::to_owned),
                card_writes,
                present_at_copy,
                card_in_place: false,
            },
            &code_folders(),
            None,
        )
        .await
        .unwrap();
        let codes = latin1(&std::fs::read(user_data.join("Codes").join("RSBE01.gct")).unwrap());
        (env, codes)
    }

    fn get<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
        env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    #[tokio::test]
    async fn plays_plays_card_read_only_on_the_netplay_launchers_codes_its_picture_at_the_frames_end() {
        let root = Scratch::new("launch-play");
        let (env, codes) = start(root.path(), "play", None, false, false).await;
        assert_eq!(codes, "netplay codes");
        assert_eq!(get(&env, "BRAWL_SD_VOLATILE_WRITES"), Some("1"));
        assert_eq!(get(&env, "BRAWL_EARLY_PRESENT"), None);
    }

    #[tokio::test]
    async fn plays_project_punch_on_the_offline_launchers_codes_writing_its_card_its_picture_at_the_xfb_copy_614() {
        let root = Scratch::new("launch-punch");
        let (env, codes) = start(root.path(), "punch", Some(OFFLINE_CODESET), true, true).await;
        assert_eq!(codes, "offline codes");
        assert_eq!(get(&env, "BRAWL_SD_VOLATILE_WRITES"), None);
        assert_eq!(get(&env, "BRAWL_EARLY_PRESENT"), Some("0"));
    }

    #[test]
    fn takes_the_codeset_its_boot_file_loads() {
        assert_eq!(boot_codeset(None), NETPLAY_CODESET);
        assert_eq!(boot_codeset(Some("C:/User/Launcher/Project+ Netplay Launcher.dol")), NETPLAY_CODESET);
        assert_eq!(boot_codeset(Some("C:/User/Launcher/Project+ Offline Launcher.dol")), OFFLINE_CODESET);
        // REX's own offline launcher is no boot of ours: its netplay codes, as before.
        assert_eq!(boot_codeset(Some("C:/rex/REX Offline Launcher.elf")), NETPLAY_CODESET);
    }

    /// The card link's `unlink` is libuv's (ppo-common's `node_fs::unlink_path`): an old sd.raw
    /// another program holds open shared for delete stays pending, its name taken, so the new link
    /// fails until that program closes it.
    #[cfg(windows)]
    #[tokio::test]
    async fn cannot_link_the_card_over_an_old_one_another_program_holds_open() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = Scratch::new("launch-held-card");
        let dir = root.path().join("held");
        std::fs::create_dir_all(dir.join("NetplaySave").join("title")).unwrap();
        std::fs::create_dir_all(dir.join("Wii")).unwrap();
        let sd = card(root.path(), "held.raw", &[("/Project+/NETPLAY.GCT", "netplay codes"), ("/Project+/gc.txt", GC_TXT)]);
        let user_data = dir.join("UserData");
        std::fs::create_dir_all(&user_data).unwrap();
        std::fs::write(user_data.join("sd.raw"), "an old card").unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let mut input = EmissaryLaunchInput {
            user_data: s(&user_data),
            game_folder: s(&dir.join("game")),
            sd_card_image: sd,
            netplay_save: s(&dir.join("NetplaySave")),
            netplay_nand: s(&dir.join("Wii")),
            online_user_folder: s(&dir.join("User")),
            folder: None,
            boot_file: None,
            codeset: None,
            card_writes: false,
            present_at_copy: false,
            card_in_place: false,
        };
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(user_data.join("sd.raw")).unwrap();
        let err = prepare_emissary_launch(&input, &code_folders(), None).await.unwrap_err();
        assert!(err.message().contains("Could not link the SD card into EmissaryRecomp's folder"), "{}", err.message());
        // A release that opens the card where it is needs no link.
        input.card_in_place = true;
        let env = prepare_emissary_launch(&input, &code_folders(), None).await.unwrap();
        assert_eq!(get(&env, "BRAWL_SD_IMAGE"), Some(input.sd_card_image.as_str()));
        input.card_in_place = false;
        drop(held);
        // As the game holds it (FILE_SHARE_READ | FILE_SHARE_WRITE): started outside the launcher, it is open (#979).
        std::fs::write(user_data.join("sd.raw"), "an old card").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(user_data.join("sd.raw")).unwrap();
        let err = prepare_emissary_launch(&input, &code_folders(), None).await.unwrap_err();
        assert_eq!(err.message(), "Emissary is already open. Close it first.");
        drop(held);
        prepare_emissary_launch(&input, &code_folders(), None).await.unwrap();
        assert_eq!(std::fs::read(user_data.join("sd.raw")).unwrap(), std::fs::read(&input.sd_card_image).unwrap());
        // Linked: the release opens its own folder's, whatever it can do.
        input.card_in_place = true;
        let env = prepare_emissary_launch(&input, &code_folders(), None).await.unwrap();
        assert_eq!(get(&env, "BRAWL_SD_IMAGE"), None);
        assert_eq!(get(&env, "BRAWL_SAVE_DIR"), None);
    }

    /// Bug report #1208: on exFAT neither the card nor the Brawl save can be linked. Needs PPO_TEST_NO_LINKS, an
    /// empty folder on a drive without links (exFAT, FAT32).
    #[tokio::test]
    #[ignore = "needs PPO_TEST_NO_LINKS, a folder on a drive without links"]
    async fn names_the_card_and_the_save_on_a_drive_without_links_1208() {
        let dir = std::path::PathBuf::from(std::env::var("PPO_TEST_NO_LINKS").unwrap());
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let sd = card(&dir, "card.raw", &[("/Project+/NETPLAY.GCT", "netplay codes"), ("/Project+/gc.txt", GC_TXT)]);
        std::fs::create_dir_all(dir.join("NetplaySave").join("title")).unwrap();
        let nand = s(&dir.join("Wii"));
        let save = brawl_save_dir(&nand);
        std::fs::create_dir_all(&save).unwrap();
        std::fs::write(Path::new(&save).join("banner.bin"), vec![0u8; BRAWL_BANNER_SIZE as usize]).unwrap();
        std::fs::write(Path::new(&save).join("autosv0.bin"), "tags").unwrap();
        let play = dir.join("UserData");
        std::fs::create_dir_all(play.join("texture_replacements")).unwrap();
        let mut input = EmissaryLaunchInput {
            user_data: s(&play),
            game_folder: s(&dir.join("game")),
            sd_card_image: sd.clone(),
            netplay_save: s(&dir.join("NetplaySave")),
            netplay_nand: nand,
            online_user_folder: s(&dir.join("User")),
            folder: None,
            boot_file: None,
            codeset: None,
            card_writes: false,
            present_at_copy: false,
            card_in_place: false,
        };
        let err = prepare_emissary_launch(&input, &code_folders(), None).await.unwrap_err();
        assert!(err.message().contains("Could not link the SD card"), "{}", err.message());
        input.card_in_place = true;
        // Twice: what the first start left is no trouble to the next.
        for _ in 0..2 {
            let env = prepare_emissary_launch(&input, &code_folders(), None).await.unwrap();
            assert_eq!(get(&env, "BRAWL_SD_IMAGE"), Some(sd.as_str()));
            assert_eq!(get(&env, "BRAWL_SAVE_DIR"), Some(save.as_str()));
            assert!(!play.join("sd.raw").exists());
            assert_eq!(std::fs::read_to_string(Path::new(&save).join("autosv0.bin")).unwrap(), "tags");
        }
        // A replay's folder starts without the texture packs.
        seed_playback_user_data(&input.user_data, &s(&dir.join("playback"))).await.unwrap();
        assert!(!dir.join("playback").join("texture_replacements").exists());
    }
}

// The launch config
mod launch_config {
    use super::*;

    #[test]
    fn sets_keys_in_their_sections_and_keeps_the_rest() {
        let text = "[video]\nresolution_multiplier = 2.25\naspect_mode = 0\n\n[audio]\nvolume = 0.5\n";
        let out = emissary_config(text, "C:\\x\\game\\DATA");
        assert!(out.contains("[paths]\ndvd_root = \"C:/x/game/DATA\""), "{out}");
        assert!(out.contains("resolution_multiplier = 2.25"));
        assert!(out.contains("widescreen = true"));
        // 4:3 is the player's too (bug report #896): the core boots the game widescreen whatever it says.
        assert!(out.contains("aspect_mode = 0"), "{out}");
        assert!(out.contains("[audio]\nvolume = 0.5"));
    }

    #[test]
    fn replaces_a_key_already_there() {
        assert_eq!(set_toml_value("[paths]\ndvd_root = \"old\"\n", "paths", "dvd_root", "\"new\""), "[paths]\ndvd_root = \"new\"\n");
    }

    #[test]
    fn a_multiview_cell_opens_as_a_window_at_its_cell_and_renders_at_its_size() {
        let text = "[video]\ndisplay_mode = \"borderless\"\nwindow_x = 5\nresolution_multiplier = 2.25\nmsaa = 4\nframe_interpolation_fps = 240\n";
        assert_eq!(
            multiview_window_config(text, Some((-1270, 40, 634, 357))),
            "[video]\ndisplay_mode = \"windowed\"\nwindow_x = -1270\nresolution_multiplier = 0\nmsaa = 4\nframe_interpolation_fps = 0\nwindow_y = 40\nwindow_width = 634\nwindow_height = 357\n"
        );
        // No rectangle yet (or an empty one): only out of fullscreen, at its window's size.
        let only = "[video]\ndisplay_mode = \"windowed\"\nresolution_multiplier = 0\nframe_interpolation_fps = 0\n";
        assert_eq!(multiview_window_config("", None), only);
        assert_eq!(multiview_window_config("", Some((0, 0, 0, 10))), only);
    }

    #[test]
    fn leaves_out_nul_bytes_a_cut_short_write_left_and_keeps_the_settings_after_them() {
        // Bug report #592's file: 548 NULs, then what the recomp wrote (CRLF).
        let text = format!(
            "{}\r\n\r\n[paths]\r\ndvd_root = \"E:\\\\Roms\\\\Brawl.iso\"\r\n\r\n[video]\r\nresolution_multiplier = 3\r\n\r\n[audio]\r\nvolume = 0.34\r\n",
            "\0".repeat(548)
        );
        let out = emissary_config(&text, "E:\\Roms\\Brawl.iso");
        assert!(!out.contains('\0'));
        assert!(out.starts_with("[paths]\n"));
        assert!(out.contains("dvd_root = \"E:/Roms/Brawl.iso\""));
        assert!(out.contains("resolution_multiplier = 3"));
        assert!(out.contains("[audio]\nvolume = 0.34"));
    }

    #[test]
    fn keeps_the_aspect_the_player_chose() {
        for mode in ["0", "1", "2", "3"] {
            let out = emissary_config(&format!("[video]\naspect_mode = {mode}\n"), "/g");
            assert!(out.contains(&format!("aspect_mode = {mode}\n")), "{out}");
        }
    }
}

// The Brawl save
mod the_brawl_save {
    use super::*;

    fn nand_with(tmp: &Path, name: &str, files: &[(&str, Vec<u8>)]) -> String {
        let root = tmp.join(name).to_string_lossy().into_owned();
        let dir = brawl_save_dir(&root);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, data) in files {
            std::fs::write(Path::new(&dir).join(file), data).unwrap();
        }
        root
    }

    fn banner() -> Vec<u8> {
        vec![0u8; BRAWL_BANNER_SIZE as usize]
    }

    fn read(p: impl AsRef<Path>) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    #[tokio::test]
    async fn is_the_netplay_dolphins_what_either_game_writes_is_the_others() {
        let tmp = Scratch::new("save-a");
        let netplay = nand_with(tmp.path(), "netplay", &[("banner.bin", banner()), ("autosv0.bin", b"dolphin's tags".to_vec())]);
        let nand = nand_with(tmp.path(), "recomp", &[("banner.bin", banner()), ("autosv0.bin", b"template".to_vec())]);
        assert!(link_brawl_save(&nand, &netplay).await.unwrap());
        let save = brawl_save_dir(&nand);
        assert!(std::fs::symlink_metadata(&save).unwrap().file_type().is_symlink());
        assert_eq!(read(Path::new(&save).join("autosv0.bin")), "dolphin's tags");
        std::fs::write(Path::new(&save).join("autosv1.bin"), "the recomp's new tag").unwrap();
        assert_eq!(read(Path::new(&brawl_save_dir(&netplay)).join("autosv1.bin")), "the recomp's new tag");
        // Linked again at the next start
        assert!(link_brawl_save(&nand, &netplay).await.unwrap());
        assert_eq!(read(Path::new(&save).join("autosv1.bin")), "the recomp's new tag");
    }

    fn listed(dir: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn stays_when_the_recomps_nand_or_its_whole_folder_is_deleted() {
        let tmp = Scratch::new("save-b");
        let netplay = nand_with(tmp.path(), "netplay", &[("banner.bin", banner()), ("autosv0.bin", b"tags".to_vec())]);
        let nand = nand_with(tmp.path(), "recomp", &[]);
        assert!(link_brawl_save(&nand, &netplay).await.unwrap());
        ppo_common::node_fs::rm_recursive_force(&nand).await.unwrap();
        assert_eq!(listed(&brawl_save_dir(&netplay)), ["autosv0.bin", "banner.bin"]);

        let nand2 = nand_with(tmp.path(), "recomp2", &[]);
        assert!(link_brawl_save(&nand2, &netplay).await.unwrap());
        unlink_brawl_save(&nand2).await.unwrap();
        assert!(!Path::new(&brawl_save_dir(&nand2)).exists());
        assert_eq!(listed(&brawl_save_dir(&netplay)), ["autosv0.bin", "banner.bin"]);
    }

    #[tokio::test]
    async fn is_the_templates_when_the_netplay_nand_has_no_save_p_boots_with() {
        let tmp = Scratch::new("save-c");
        let nand = nand_with(tmp.path(), "recomp", &[("banner.bin", banner()), ("autosv0.bin", b"template".to_vec())]);
        assert!(!link_brawl_save(&nand, &tmp.path().join("none").to_string_lossy()).await.unwrap());
        let broken = nand_with(tmp.path(), "broken", &[("banner.bin", b"short".to_vec()), ("autosv0.bin", b"x".to_vec())]);
        assert!(!link_brawl_save(&nand, &broken).await.unwrap());
        let save = brawl_save_dir(&nand);
        assert!(!std::fs::symlink_metadata(&save).unwrap().file_type().is_symlink());
        assert_eq!(read(Path::new(&save).join("autosv0.bin")), "template");
    }
}

// The playback program's UserData
mod the_playback_programs_user_data {
    use super::*;

    #[tokio::test]
    async fn starts_from_plays_settings_shader_caches_and_texture_packs() {
        let tmp = Scratch::new("pb");
        let play = tmp.path().join("UserData");
        let pb = tmp.path().join("playback").join("UserData");
        std::fs::create_dir_all(play.join("Cache")).unwrap();
        std::fs::create_dir_all(play.join("texture_replacements").join("Load")).unwrap();
        std::fs::write(play.join("Config.toml"), "[video]\nscale = 4.5\n").unwrap();
        std::fs::write(play.join("Cache").join("pipeline_cache.bin"), "play's").unwrap();
        let (play_s, pb_s) = (play.to_string_lossy().into_owned(), pb.to_string_lossy().into_owned());
        seed_playback_user_data(&play_s, &pb_s).await.unwrap();
        assert_eq!(std::fs::read_to_string(pb.join("Config.toml")).unwrap(), "[video]\nscale = 4.5\n");
        assert_eq!(std::fs::read_to_string(pb.join("Cache").join("pipeline_cache.bin")).unwrap(), "play's");
        assert!(std::fs::symlink_metadata(pb.join("texture_replacements")).unwrap().file_type().is_symlink());
        assert!(pb.join("texture_replacements").join("Load").exists());

        // Its own newer cache stays; Play's settings are taken again.
        let own = pb.join("Cache").join("pipeline_cache.bin");
        std::fs::write(&own, "playback's, newer").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&own).unwrap().set_modified(later).unwrap();
        std::fs::write(play.join("Config.toml"), "[video]\nscale = 2\n").unwrap();
        seed_playback_user_data(&play_s, &pb_s).await.unwrap();
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "playback's, newer");
        assert_eq!(std::fs::read_to_string(pb.join("Config.toml")).unwrap(), "[video]\nscale = 2\n");

        // A change made in a replay's window stays out of Play's settings.
        std::fs::write(pb.join("Config.toml"), "[video]\nscale = 9\n").unwrap();
        assert_eq!(std::fs::read_to_string(play.join("Config.toml")).unwrap(), "[video]\nscale = 2\n");

        // The link goes, never Play's texture packs.
        unlink_shared(&pb_s).await.unwrap();
        assert!(!pb.join("texture_replacements").exists());
        assert!(play.join("texture_replacements").join("Load").exists());
    }

    #[tokio::test]
    async fn keeps_the_volume_set_in_a_replay_until_plays_is_changed() {
        let tmp = Scratch::new("pb-sound");
        let play = tmp.path().join("UserData");
        let pb = tmp.path().join("playback").join("UserData");
        std::fs::create_dir_all(&play).unwrap();
        let (play_s, pb_s) = (play.to_string_lossy().into_owned(), pb.to_string_lossy().into_owned());
        let set = |dir: &std::path::Path, text: &str| std::fs::write(dir.join("Config.toml"), text).unwrap();
        let replay = || std::fs::read_to_string(pb.join("Config.toml")).unwrap();

        // The first replay has Play's volume.
        set(&play, "[video]\nscale = 2\n\n[audio]\nvolume = 1\n");
        seed_playback_user_data(&play_s, &pb_s).await.unwrap();
        assert_eq!(replay(), "[video]\nscale = 2\n\n[audio]\nvolume = 1\n");

        // Turned down and muted in its window: so are the next ones; its other settings are Play's again.
        set(&pb, "[video]\nscale = 9\n\n[audio]\nvolume = 0.2\nmuted = true\n");
        for _ in 0..2 {
            seed_playback_user_data(&play_s, &pb_s).await.unwrap();
            assert_eq!(replay(), "[video]\nscale = 2\n\n[audio]\nvolume = 0.2\nmuted = true\n");
        }
        assert_eq!(std::fs::read_to_string(play.join("Config.toml")).unwrap(), "[video]\nscale = 2\n\n[audio]\nvolume = 1\n");

        // Play's volume changed since: that one; the mute, which Play didn't touch, stays.
        set(&play, "[video]\nscale = 2\n\n[audio]\nvolume = 0.5\n");
        seed_playback_user_data(&play_s, &pb_s).await.unwrap();
        assert_eq!(replay(), "[video]\nscale = 2\n\n[audio]\nvolume = 0.5\nmuted = true\n");
    }

    #[tokio::test]
    async fn is_told_plays_volume_in_windows_mixer() {
        let tmp = Scratch::new("pb-mixer");
        let play = tmp.path().join("UserData");
        let pb = tmp.path().join("playback").join("UserData");
        std::fs::create_dir_all(&play).unwrap();
        let (play_s, pb_s) = (play.to_string_lossy().into_owned(), pb.to_string_lossy().into_owned());
        std::fs::write(play.join("mixer-volume.txt"), "0.09\n").unwrap();
        seed_playback_user_data(&play_s, &pb_s).await.unwrap();
        assert_eq!(std::fs::read_to_string(pb.join("mixer-volume-play.txt")).unwrap(), "0.09\n");

        std::fs::remove_file(play.join("mixer-volume.txt")).unwrap();
        seed_playback_user_data(&play_s, &pb_s).await.unwrap();
        assert!(!pb.join("mixer-volume-play.txt").exists());
    }
}

mod config_ini_overrides {
    use super::*;

    #[test]
    fn takes_the_c_settings_of_the_ini_files_the_core_reads_and_leaves_the_rest() {
        let args: Vec<String> = [
            "-C",
            "Dolphin.Online.MatchmakingHost=192.168.0.226",
            "-C",
            "Dolphin.Online.AccountsUrl=http://192.168.0.226:18080",
            "-C",
            "Logger.Options.WriteToFile=True",
            "--harness-port",
            "5000",
            "-C",
            "SYSCONF.IPL.AR=True",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let o = |file: &str, section: &str, key: &str, value: &str| ConfigIniOverride { file: file.into(), section: section.into(), key: key.into(), value: value.into() };
        assert_eq!(
            config_ini_overrides(&args),
            [
                o("Dolphin.ini", "Online", "MatchmakingHost", "192.168.0.226"),
                o("Dolphin.ini", "Online", "AccountsUrl", "http://192.168.0.226:18080"),
                o("Logger.ini", "Options", "WriteToFile", "True"),
            ]
        );
    }
}
