//! `netplay_args`'s cases, and the recorded answers of tests/golden/leaves.json.

use ppo_dolphin_base::netplay_args::{
    build_netplay_dolphin_args, build_playback_dolphin_args, build_render_dolphin_args, build_render_input_display_args,
    NetplayArgsInput, NetplayTestMode, PlaybackArgsInput, RenderDolphinSettings, LOGGING_CONFIG_ARGS,
    WII_SETTINGS_CONFIG_ARGS,
};
use ppo_dolphin_base::node_path;
use ppo_dolphin_base::playback_textures::PlaybackTextures;

fn sd() -> String {
    node_path::resolve(&["/data/netplay/pponline-sd/sd.raw"])
}

fn dol() -> String {
    node_path::resolve(&["/data/netplay/User/Launcher/Project+ Netplay Launcher.dol"])
}

fn user_args() -> Vec<String> {
    vec!["-u".to_string(), node_path::resolve(&["/data/netplay/User"])]
}

/// `INACTIVE_TEST_MODE`.
fn inactive() -> NetplayTestMode {
    NetplayTestMode { active: false, harness_port: None, dolphin_extra_args: Vec::new() }
}

fn input(sd_card_image: Option<&str>, boot_file: Option<&str>, test_mode: NetplayTestMode) -> NetplayArgsInput {
    NetplayArgsInput {
        user_args: user_args(),
        sd_card_image: sd_card_image.map(str::to_string),
        boot_file: boot_file.map(str::to_string),
        test_mode,
    }
}

fn strs(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn config_args() -> Vec<String> {
    LOGGING_CONFIG_ARGS.iter().chain(WII_SETTINGS_CONFIG_ARGS.iter()).map(|s| s.to_string()).collect()
}

fn before(args: &[String], setting: &str) -> String {
    let at = args.iter().position(|a| a == setting).unwrap_or_else(|| panic!("no {setting}"));
    args[at - 1].clone()
}

// buildNetplayDolphinArgs

#[test]
fn points_dolphin_at_the_patched_sd_card_for_this_run_only_then_boots_the_launcher_dol() {
    let mut expected = user_args();
    expected.extend(config_args());
    expected.extend(strs(&[
        "-C",
        &format!("Dolphin.General.WiiSDCardPath={}", sd()),
        "-C",
        "Dolphin.Core.WiiSDCard=True",
        "-C",
        "Dolphin.Core.WiiSDCardEnableFolderSync=False",
        "-e",
        &dol(),
    ]));
    assert_eq!(build_netplay_dolphin_args(&input(Some(&sd()), Some(&dol()), inactive())).unwrap(), expected);
}

#[test]
fn leaves_the_sd_card_and_boot_target_out_when_there_are_none() {
    let mut expected = user_args();
    expected.extend(config_args());
    assert_eq!(build_netplay_dolphin_args(&input(None, None, inactive())).unwrap(), expected);
}

#[test]
fn pins_the_wiis_aspect_ratio_to_16_9_the_setting_every_players_camera_must_share() {
    let args = build_netplay_dolphin_args(&input(None, None, inactive())).unwrap();
    assert_eq!(before(&args, "SYSCONF.IPL.AR=True"), "-C");
}

#[test]
fn turns_on_dolphins_log_file_for_the_online_code() {
    let args = build_netplay_dolphin_args(&input(None, None, inactive())).unwrap();
    for setting in ["Logger.Options.WriteToFile=True", "Logger.Logs.Brawlback=True", "Logger.Logs.MASTER=True"] {
        assert_eq!(before(&args, setting), "-C");
    }
}

#[test]
fn makes_the_sd_path_absolute_and_refuses_paths_dolphin_would_cut_at_the_equals_sign() {
    let args = build_netplay_dolphin_args(&input(Some("rel/sd.raw"), None, inactive())).unwrap();
    assert!(args.contains(&format!("Dolphin.General.WiiSDCardPath={}", node_path::resolve(&["rel/sd.raw"]))));
    let err = build_netplay_dolphin_args(&input(Some("/a=b/sd.raw"), None, inactive())).unwrap_err();
    assert!(err.message.contains('='));
}

#[test]
fn appends_the_harness_port_and_extra_arguments_only_in_test_mode() {
    // readTestMode({PPO_HARNESS_PORT: "50123", PPO_DOLPHIN_EXTRA_ARGS: '["-v","D3D11","-C","Dolphin.DSP.Muted=True"]'}, ...):
    // active when not packaged, or packaged with PPO_TEST_MODE=1; else INACTIVE_TEST_MODE.
    let read = NetplayTestMode {
        active: true,
        harness_port: Some(50123),
        dolphin_extra_args: strs(&["-v", "D3D11", "-C", "Dolphin.DSP.Muted=True"]),
    };
    let tail = strs(&["--harness-port", "50123", "-v", "D3D11", "-C", "Dolphin.DSP.Muted=True"]);

    let dev = build_netplay_dolphin_args(&input(Some(&sd()), Some(&dol()), read.clone())).unwrap();
    assert_eq!(dev[dev.len() - tail.len()..], tail[..]);
    assert!(dev.iter().position(|a| a == "-e") < dev.iter().position(|a| a == "--harness-port"));

    let packaged = build_netplay_dolphin_args(&input(Some(&sd()), Some(&dol()), inactive())).unwrap();
    assert!(!packaged.contains(&"--harness-port".to_string()));
    assert!(!packaged.contains(&"D3D11".to_string()));
    assert_eq!(packaged[packaged.len() - 2..], ["-e".to_string(), dol()]);

    let opted_in = build_netplay_dolphin_args(&input(Some(&sd()), Some(&dol()), read)).unwrap();
    assert_eq!(opted_in[opted_in.len() - tail.len()..], tail[..]);
}

// buildPlaybackDolphinArgs

fn playback_user_args() -> Vec<String> {
    vec!["-u".to_string(), node_path::resolve(&["/data/playback/User"])]
}

fn playback(textures: Option<PlaybackTextures>) -> PlaybackArgsInput {
    PlaybackArgsInput {
        input: NetplayArgsInput {
            user_args: playback_user_args(),
            sd_card_image: Some(sd()),
            boot_file: Some(dol()),
            test_mode: inactive(),
        },
        textures,
    }
}

fn has_textures(args: &[String]) -> bool {
    args.iter().any(|a| a.contains("LoadPath") || a.contains("HiresTextures"))
}

#[test]
fn never_writes_the_shared_sd_card_or_records_the_replay_again() {
    let args = build_playback_dolphin_args(&playback(None)).unwrap();
    assert_eq!(args[..2], playback_user_args()[..]);
    assert_eq!(
        args[args.len() - 4..],
        strs(&["-C", "Dolphin.Core.WiiSDCardAllowWrites=False", "-C", "Dolphin.Online.SaveReplays=False"])[..]
    );
    assert!(!has_textures(&args));
}

#[test]
fn reads_the_netplay_user_folders_textures_with_custom_textures_on_as_play_does() {
    let load = node_path::resolve(&["/data/netplay/User/Load"]);
    let args = build_playback_dolphin_args(&playback(Some(PlaybackTextures { load_path: load.clone(), prefetch: None }))).unwrap();
    assert_eq!(
        args[args.len() - 4..],
        strs(&["-C", &format!("Dolphin.General.LoadPath={load}"), "-C", "Graphics.Settings.HiresTextures=True"])[..]
    );
}

#[test]
fn doesnt_prefetch_the_textures_when_play_doesnt() {
    let load = node_path::resolve(&["/data/netplay/User/Load"]);
    let textures = PlaybackTextures { load_path: load.clone(), prefetch: Some(false) };
    let args = build_playback_dolphin_args(&playback(Some(textures))).unwrap();
    assert_eq!(
        args[args.len() - 6..],
        strs(&[
            "-C",
            &format!("Dolphin.General.LoadPath={load}"),
            "-C",
            "Graphics.Settings.HiresTextures=True",
            "-C",
            "Graphics.Settings.CacheHiresTextures=False",
        ])[..]
    );
}

#[test]
fn leaves_the_textures_out_not_the_replay_for_a_load_path_with_an_equals_sign() {
    let textures = PlaybackTextures { load_path: node_path::resolve(&["/a=b/User/Load"]), prefetch: None };
    let args = build_playback_dolphin_args(&playback(Some(textures))).unwrap();
    assert!(!has_textures(&args));
    assert!(args.contains(&"-e".to_string()));
}

// buildRenderDolphinArgs

#[test]
fn compiles_every_shader_before_its_draw_so_a_video_never_has_draws_left_out() {
    let args = build_render_dolphin_args(RenderDolphinSettings { music: true, resolution: 720 });
    assert!(args.contains(&"Graphics.Settings.ShaderCompilationMode=0".to_string()));
    assert!(args.contains(&"Graphics.Settings.InternalResolution=2".to_string()));
}

#[test]
fn renders_the_input_display_when_show_in_replays_is_on() {
    use ppo_common::input_display::{InputDisplaySettings, DEFAULT_INPUT_DISPLAY};
    let on = InputDisplaySettings { enabled: true, x: 30, y: 700, width: 250, replays: None };
    let expected = [
        "-C",
        "Dolphin.Online.InputDisplay=True",
        "-C",
        "Dolphin.Online.InputDisplayX=30",
        "-C",
        "Dolphin.Online.InputDisplayY=700",
        "-C",
        "Dolphin.Online.InputDisplayWidth=250",
    ];
    assert_eq!(build_render_input_display_args(on), expected);
    // Show in replays, not the switch.
    let shown = |display: InputDisplaySettings| build_render_input_display_args(display)[1].clone();
    assert_eq!(shown(InputDisplaySettings { replays: Some(false), ..on }), "Dolphin.Online.InputDisplay=False");
    assert_eq!(shown(InputDisplaySettings { replays: Some(true), ..DEFAULT_INPUT_DISPLAY }), "Dolphin.Online.InputDisplay=True");
    assert_eq!(shown(DEFAULT_INPUT_DISPLAY), "Dolphin.Online.InputDisplay=False");
}

#[test]
fn never_renders_in_potato_mode_so_a_video_shows_the_whole_stage() {
    let args = build_render_dolphin_args(RenderDolphinSettings { music: true, resolution: 720 });
    assert!(args.contains(&"Dolphin.Online.PotatoMode=False".to_string()));
}

#[test]
fn renders_with_the_screen_shake_so_a_video_shows_the_game_as_it_was_played() {
    let args = build_render_dolphin_args(RenderDolphinSettings { music: true, resolution: 720 });
    assert!(args.contains(&"Dolphin.Online.DisableScreenShake=False".to_string()));
}
