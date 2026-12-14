//! paths.test.ts

use crate::support::{join, resolve};
use ppo_core::Platform;
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_install::paths::*;

struct Ctx {
    env: Vec<(&'static str, &'static str)>,
    is_development: bool,
    dev_repo_root: String,
    netplay_folder: String,
    platform: Platform,
}

impl Ctx {
    fn new() -> Ctx {
        Ctx {
            env: vec![],
            is_development: false,
            dev_repo_root: resolve(&["/repo/launcher"]),
            netplay_folder: netplay_folder(&resolve(&["/userdata"]), None),
            platform: Platform::Windows,
        }
    }

    fn with<T>(&self, f: impl FnOnce(&DolphinPathEnv<'_>) -> T) -> T {
        let env = |name: &str| self.env.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned());
        f(&DolphinPathEnv {
            env: &env,
            is_development: self.is_development,
            dev_repo_root: &self.dev_repo_root,
            netplay_folder: &self.netplay_folder,
            platform: Some(self.platform),
        })
    }
}

#[test]
fn defaults_to_our_dolphin_build_next_to_the_repo_in_development() {
    let ctx = Ctx { is_development: true, ..Ctx::new() };
    let exe = ctx.with(|c| default_dolphin_executable(DolphinLaunchType::Netplay, c));
    assert_eq!(exe, resolve(&["/repo/dolphin/build/release/x64/Binaries/Dolphin.exe"]));
}

#[test]
fn uses_an_install_folder_under_user_data_when_packaged_like_slippi() {
    let exe = Ctx::new().with(|c| default_dolphin_executable(DolphinLaunchType::Playback, c));
    assert_eq!(exe, join(&[&resolve(&["/userdata"]), "netplay", "Dolphin.exe"]));
}

#[test]
fn uses_the_installed_bundles_app_dir_layout_on_linux() {
    let ctx = Ctx { platform: Platform::Linux, ..Ctx::new() };
    let exe = ctx.with(|c| default_dolphin_executable(DolphinLaunchType::Netplay, c));
    assert_eq!(exe, join(&[&resolve(&["/userdata"]), "netplay", "usr", "bin", "project-plus-dolphin"]));
    assert_eq!(installed_dolphin_executable(Platform::Windows), "Dolphin.exe");
    assert_eq!(project_plus_store_folder(&Ctx::new().netplay_folder), join(&[&resolve(&["/userdata"]), "netplay", "pplus"]));
}

#[test]
fn puts_everything_in_the_game_files_folder_chosen_in_settings() {
    let moved = resolve(&["/games/Brawl Online"]);
    assert_eq!(netplay_folder(&resolve(&["/userdata"]), Some(&moved)), moved);
    let ctx = Ctx { netplay_folder: moved.clone(), ..Ctx::new() };
    assert_eq!(ctx.with(|c| default_dolphin_executable(DolphinLaunchType::Netplay, c)), join(&[&moved, "Dolphin.exe"]));
    assert_eq!(project_plus_store_folder(&moved), join(&[&moved, "pplus"]));
    assert_eq!(patched_sd_card_folder(&moved), join(&[&moved, "pponline-sd"]));
}

#[test]
fn honours_ppo_dolphin_path() {
    let ctx = Ctx { env: vec![("PPO_DOLPHIN_PATH", " /x/D.exe ")], ..Ctx::new() };
    assert_eq!(ctx.with(|c| default_dolphin_executable(DolphinLaunchType::Netplay, c)), "/x/D.exe");
}

#[test]
fn names_the_binary_per_os() {
    assert_eq!(dolphin_executable_name(Platform::Windows), "Dolphin.exe");
    assert_eq!(dolphin_executable_name(Platform::Linux), "project-plus-dolphin");
    assert_eq!(dolphin_executable_name(Platform::Mac), join(&["Dolphin.app", "Contents", "MacOS", "Dolphin"]));
}

#[test]
fn only_seeds_a_user_folder_from_a_template_in_development_or_when_configured() {
    assert_eq!(Ctx::new().with(default_user_template), None);
    let dev = Ctx { is_development: true, ..Ctx::new() };
    assert_eq!(dev.with(default_user_template), Some(resolve(&["/repo/run/template-user"])));
    let configured = Ctx { env: vec![("PPO_DOLPHIN_USER_TEMPLATE", "/t")], ..Ctx::new() };
    assert_eq!(configured.with(default_user_template), Some("/t".to_owned()));
}

#[test]
fn takes_the_plugin_from_game_codes_build_in_development_and_from_resources_when_packaged() {
    let resources_path = resolve(&["/app/resources"]);
    let dev = Ctx { is_development: true, ..Ctx::new() };
    assert_eq!(
        dev.with(|c| default_plugin_location(c, &resources_path)),
        PluginLocation { binary: resolve(&["/repo/game-code/PPOnline/PPOnline.rel"]), manifest: None }
    );
    assert_eq!(
        Ctx::new().with(|c| default_plugin_location(c, &resources_path)),
        PluginLocation {
            binary: join(&[&resources_path, "plugins", "PPOnline.rel"]),
            manifest: Some(join(&[&resources_path, "plugins", "PPOnline.json"])),
        }
    );
    let configured = Ctx { env: vec![("PPO_PLUGIN_PATH", " /x/P.rel ")], ..Ctx::new() };
    assert_eq!(
        configured.with(|c| default_plugin_location(c, &resources_path)),
        PluginLocation { binary: "/x/P.rel".to_owned(), manifest: None }
    );
}

#[test]
fn keeps_the_patched_sd_card_under_user_data_netplay() {
    assert_eq!(patched_sd_card_folder(&Ctx::new().netplay_folder), join(&[&resolve(&["/userdata"]), "netplay", "pponline-sd"]));
    assert_eq!(PLUGIN_SD_PATH, "/Project+/pf/plugins/PPOnline.rel");
}

// describe("launcherInstallFolder")

#[test]
fn is_the_folder_an_update_deletes_windows_install_folder_macos_app_bundle() {
    let win = r"D:\Games\Brawl Online\Brawl Online.exe";
    assert_eq!(launcher_install_folder(Platform::Windows, true, win).as_deref(), Some(r"D:\Games\Brawl Online"));
    assert_eq!(
        launcher_install_folder(Platform::Mac, true, "/Applications/Brawl Online.app/Contents/MacOS/Brawl Online").as_deref(),
        Some("/Applications/Brawl Online.app")
    );
}

#[test]
fn is_none_for_the_app_image_and_in_development() {
    assert_eq!(launcher_install_folder(Platform::Linux, true, "/tmp/.mount_x/brawl-online"), None);
    assert_eq!(launcher_install_folder(Platform::Windows, false, r"C:\electron.exe"), None);
}
