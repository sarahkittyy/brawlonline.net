//! Cases of src/mod_textures.rs.

use ppo_common::node_path::{dirname, join};
use ppo_dolphin_mods::mod_textures::*;

use crate::common::{rt, TempDir};

struct Root {
    dir: TempDir,
    netplay_user: String,
}

impl Root {
    fn new() -> Root {
        let dir = TempDir::new("mod-textures-");
        let netplay_user = dir.join(&["Brawl Online", "Game Files", "User"]);
        std::fs::create_dir_all(&netplay_user).unwrap();
        Root { dir, netplay_user }
    }

    fn put(&self, rel: &str, data: &str) -> String {
        let p = join(&[&self.dir.str(), rel]);
        std::fs::create_dir_all(dirname(&p)).unwrap();
        std::fs::write(&p, data).unwrap();
        p
    }

    fn path(&self, parts: &[&str]) -> String {
        self.dir.join(parts)
    }
}

fn find(launcher: Option<&str>, sd: Option<&str>, game: Option<&str>, netplay_user: &str) -> Option<ModTextures> {
    rt().block_on(find_mod_textures(launcher, sd, game, netplay_user))
}

// describe("hasTexturePack")

#[test]
fn takes_dolphin_s_folder_names_and_marker_files_for_the_game() {
    let r = Root::new();
    r.put("a/RSBE01/tex1_64x64_0123456789abcdef_14.png", "x");
    r.put("b/RSB/tex.png", "x");
    r.put("c/My Pack/ids/RSBE01.txt", "");
    r.put("d/Pack/all.txt", "");
    r.put("e/RMCE01/tex.png", "x");
    let has = |dir: &str| rt().block_on(has_texture_pack(&r.path(&[dir]), "RSBE01", None));
    assert!(has("a"));
    assert!(has("b"));
    assert!(has("c"));
    assert!(has("d"));
    assert!(!has("e"));
    assert!(!has("missing"));
}

#[test]
fn takes_the_id_dolphin_gives_a_launcher_boot_of_the_disc() {
    let r = Root::new();
    r.put("f/ID-REX Netplay Launcher-RSBE01/tex.png", "x");
    let launcher = r.path(&["REX", "REX Netplay Launcher.elf"]);
    assert_eq!(texture_game_ids("RSBE01", Some(&launcher)), ["ID-REX Netplay Launcher-RSBE01", "RSBE01"]);
    assert_eq!(texture_game_ids("RSBE01", None), ["RSBE01"]);
    assert!(has_texture_pack_sync(&r.path(&["f"]), "RSBE01", Some(&launcher)));
    assert!(!has_texture_pack_sync(&r.path(&["f"]), "RSBE01", None));
}

// describe("findModTextures")

#[test]
fn finds_the_load_folder_of_the_dolphin_folder_a_mod_s_launcher_or_sd_card_is_in() {
    let r = Root::new();
    r.put("REX/User/Load/Textures/RSBE01/tex.png", "x");
    let launcher = r.put("REX/User/Launcher/REX Netplay Launcher.elf", "x");
    let sd = r.put("REX/User/Wii/sd.raw", "x");
    let load = r.path(&["REX", "User", "Load"]);
    assert_eq!(find(Some(&launcher), None, Some("RSBE01"), &r.netplay_user), Some(ModTextures { load_path: load.clone() }));
    assert_eq!(find(None, Some(&sd), Some("RSBE01"), &r.netplay_user), Some(ModTextures { load_path: load }));

    r.put("Minus/user/Load/Textures/RSB/tex.png", "x");
    let minus = r.put("Minus/Launcher/minus.dol", "x");
    // The same folder as "User/Load" on Windows and macOS, which don't tell the case apart.
    let found = find(Some(&minus), None, Some("RSBE01"), &r.netplay_user);
    assert_eq!(found.map(|f| f.load_path.to_lowercase()), Some(r.path(&["Minus", "user", "Load"]).to_lowercase()));
}

#[test]
fn leaves_the_netplay_user_folder_s_load_when_the_mod_folder_has_no_pack_for_the_game() {
    let r = Root::new();
    r.put("Cobalt/User/Load/Textures/RMCE01/tex.png", "x");
    let launcher = r.put("Cobalt/User/Launcher/cobalt.dol", "x");
    assert_eq!(find(Some(&launcher), None, Some("RSBE01"), &r.netplay_user), None);
    assert_eq!(find(Some(&launcher), None, None, &r.netplay_user), None);
    assert_eq!(find(None, None, Some("RSBE01"), &r.netplay_user), None);
}

#[test]
fn leaves_it_when_that_dolphin_has_custom_textures_off() {
    let r = Root::new();
    r.put("REX/User/Load/Textures/RSBE01/tex.png", "x");
    r.put("REX/User/Config/GFX.ini", "[Hardware]\r\nVSync = False\r\n[Settings]\r\nHiresTextures = False\r\n");
    let launcher = r.put("REX/User/Launcher/rex.elf", "x");
    assert_eq!(find(Some(&launcher), None, Some("RSBE01"), &r.netplay_user), None);

    r.put("REX/User/Config/GFX.ini", "[Settings]\nHiresTextures = True\n");
    assert_eq!(find(Some(&launcher), None, Some("RSBE01"), &r.netplay_user), Some(ModTextures { load_path: r.path(&["REX", "User", "Load"]) }));
}

#[test]
fn never_points_at_the_netplay_user_folder_s_own_load_a_build_of_p_s_card() {
    let r = Root::new();
    r.put("Brawl Online/Game Files/User/Load/Textures/RSBE01/tex.png", "x");
    let sd = r.put("Brawl Online/Game Files/User/Wii/sd.raw", "x");
    assert_eq!(find(None, Some(&sd), Some("RSBE01"), &r.netplay_user), None);
}
