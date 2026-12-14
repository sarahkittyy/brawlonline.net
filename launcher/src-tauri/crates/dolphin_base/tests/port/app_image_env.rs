//! app_image_env/app_image_env.test.ts, and the golden file of tests/golden/misc.golden.ts.

use crate::support::golden;
use ppo_core::Platform;
use ppo_dolphin_base::app_image_env::app_image_env::{sanitize_app_image_env_of, Env};

/// `vi.stubEnv` for each pair, on an environment that has other variables too.
fn stubbed(pairs: &[(&str, &str)]) -> Env {
    let mut env: Env = vec![("HOME".to_string(), "/home/user".to_string()), ("LANG".to_string(), "en_US.UTF-8".to_string())];
    env.extend(pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())));
    env
}

fn sanitized(pairs: &[(&str, &str)]) -> Env {
    sanitize_app_image_env_of(Platform::Linux, stubbed(pairs))
}

fn get<'a>(env: &'a Env, key: &str) -> Option<&'a str> {
    env.iter().find(|(k, _)| k == key).map(|(_, value)| value.as_str())
}

// describe("sanitizeAppImageEnv")

#[test]
fn returns_process_env_unchanged_on_non_linux_platforms() {
    let process_env = stubbed(&[("APPDIR", "/tmp/.mount_SlippiXXX"), ("LD_LIBRARY_PATH", "/tmp/.mount_SlippiXXX/usr/lib")]);
    assert_eq!(sanitize_app_image_env_of(Platform::Mac, process_env.clone()), process_env);
    assert_eq!(sanitize_app_image_env_of(Platform::Windows, process_env.clone()), process_env);
}

#[test]
fn removes_app_image_specific_single_value_env_vars() {
    let env = sanitized(&[
        ("APPDIR", "/tmp/.mount_SlippiXXX"),
        ("APPIMAGE", "/tmp/.mount_SlippiXXX/SlippiLauncher.AppImage"),
        ("ARGV0", "/tmp/.mount_SlippiXXX/SlippiLauncher.AppImage"),
        ("OWD", "/tmp"),
        ("PATH", "/usr/bin"),
    ]);
    assert_eq!(get(&env, "APPDIR"), None);
    assert_eq!(get(&env, "APPIMAGE"), None);
    assert_eq!(get(&env, "ARGV0"), None);
    assert_eq!(get(&env, "OWD"), None);
    assert_eq!(get(&env, "PATH"), Some("/usr/bin"));
}

#[test]
fn filters_app_image_mount_path_segments_from_ld_library_path() {
    let app_dir = "/tmp/.mount_SlippiXXX";
    let env = sanitized(&[("APPDIR", app_dir), ("LD_LIBRARY_PATH", &format!("{app_dir}/usr/lib:/usr/local/lib:/usr/lib"))]);
    assert_eq!(get(&env, "LD_LIBRARY_PATH"), Some("/usr/local/lib:/usr/lib"));
}

#[test]
fn filters_app_image_mount_path_segments_from_qt_plugin_path() {
    let app_dir = "/tmp/.mount_SlippiXXX";
    let env = sanitized(&[("APPDIR", app_dir), ("QT_PLUGIN_PATH", &format!("{app_dir}/usr/plugins:/usr/lib/qt/plugins"))]);
    assert_eq!(get(&env, "QT_PLUGIN_PATH"), Some("/usr/lib/qt/plugins"));
}

#[test]
fn filters_paths_matching_tmp_mount_pattern_even_without_appdir() {
    let env = sanitized(&[("LD_LIBRARY_PATH", "/tmp/.mount_OtherApp/usr/lib:/usr/lib")]);
    assert_eq!(get(&env, "LD_LIBRARY_PATH"), Some("/usr/lib"));
}

#[test]
fn preserves_legitimate_path_entries() {
    let env = sanitized(&[("APPDIR", "/tmp/.mount_SlippiXXX"), ("LD_LIBRARY_PATH", "/usr/lib:/usr/local/lib:/home/user/lib")]);
    assert_eq!(get(&env, "LD_LIBRARY_PATH"), Some("/usr/lib:/usr/local/lib:/home/user/lib"));
}

#[test]
fn handles_all_path_like_env_vars() {
    let app_dir = "/tmp/.mount_SlippiXXX";
    let env = sanitized(&[
        ("APPDIR", app_dir),
        ("PATH", &format!("/usr/bin:{app_dir}/usr/bin")),
        ("LD_LIBRARY_PATH", &format!("{app_dir}/usr/lib:/usr/lib")),
        ("QT_PLUGIN_PATH", &format!("{app_dir}/usr/plugins:/usr/lib/qt/plugins")),
        ("QT_QPA_PLATFORM_PLUGIN_PATH", &format!("{app_dir}/usr/plugins/platforms")),
        ("QML2_IMPORT_PATH", &format!("{app_dir}/usr/qml")),
        ("XDG_DATA_DIRS", &format!("{app_dir}/usr/share:/usr/share")),
    ]);
    assert_eq!(get(&env, "PATH"), Some("/usr/bin"));
    assert_eq!(get(&env, "LD_LIBRARY_PATH"), Some("/usr/lib"));
    assert_eq!(get(&env, "QT_PLUGIN_PATH"), Some("/usr/lib/qt/plugins"));
    assert_eq!(get(&env, "QT_QPA_PLATFORM_PLUGIN_PATH"), None);
    assert_eq!(get(&env, "QML2_IMPORT_PATH"), None);
    assert_eq!(get(&env, "XDG_DATA_DIRS"), Some("/usr/share"));
}

#[test]
fn handles_missing_appdir_gracefully() {
    let env = sanitized(&[("LD_LIBRARY_PATH", "/usr/lib")]);
    assert_eq!(get(&env, "LD_LIBRARY_PATH"), Some("/usr/lib"));
}

#[test]
fn removes_path_var_entirely_when_all_segments_are_filtered_out() {
    let app_dir = "/tmp/.mount_SlippiXXX";
    let env = sanitized(&[("APPDIR", app_dir), ("QT_PLUGIN_PATH", &format!("{app_dir}/usr/plugins"))]);
    assert_eq!(get(&env, "QT_PLUGIN_PATH"), None);
}

#[test]
fn gives_dolphin_back_the_ld_preload_steam_started_the_launcher_with() {
    let steam = "/home/deck/.local/share/Steam/ubuntu12_32/gameoverlayrenderer.so:/home/deck/.local/share/Steam/ubuntu12_64/gameoverlayrenderer.so";
    let env = sanitized(&[("PPO_STEAM_LD_PRELOAD", steam), ("LD_PRELOAD", "")]);
    assert_eq!(get(&env, "LD_PRELOAD"), Some(steam));
    assert_eq!(get(&env, "PPO_STEAM_LD_PRELOAD"), None);
}

#[test]
fn restores_the_whole_saved_ld_preload_other_preloads_included() {
    let env = sanitized(&[
        ("PPO_STEAM_LD_PRELOAD", "/usr/lib/libfoo.so:/s/ubuntu12_64/gameoverlayrenderer.so"),
        ("LD_PRELOAD", "/usr/lib/libfoo.so"),
    ]);
    assert_eq!(get(&env, "LD_PRELOAD"), Some("/usr/lib/libfoo.so:/s/ubuntu12_64/gameoverlayrenderer.so"));
}

#[test]
fn leaves_ld_preload_alone_when_the_launcher_was_not_started_by_steam() {
    let env = sanitized(&[("PPO_STEAM_LD_PRELOAD", ""), ("LD_PRELOAD", "/usr/lib/libfoo.so")]);
    assert_eq!(get(&env, "LD_PRELOAD"), Some("/usr/lib/libfoo.so"));
    assert_eq!(get(&env, "PPO_STEAM_LD_PRELOAD"), None);
}

// The golden file: environments as the TypeScript cleans them, variable by variable.

#[test]
fn golden_environments() {
    let g = golden("misc");
    let cases = g["appImageEnv"].as_array().unwrap();
    assert!(cases.len() > 150);
    let pairs = |value: &serde_json::Value| -> Env {
        value.as_array().unwrap().iter().map(|pair| (pair[0].as_str().unwrap().to_string(), pair[1].as_str().unwrap().to_string())).collect()
    };
    for (i, case) in cases.iter().enumerate() {
        let platform = match case["platform"].as_str().unwrap() {
            "win32" => Platform::Windows,
            "darwin" => Platform::Mac,
            _ => Platform::Linux,
        };
        // (The golden file's order is Windows's, by name: see misc.golden.ts.)
        let mut ours = sanitize_app_image_env_of(platform, pairs(&case["env"]));
        ours.sort();
        let mut theirs = pairs(&case["out"]);
        theirs.sort();
        assert_eq!(ours, theirs, "case {i}");
    }
}
