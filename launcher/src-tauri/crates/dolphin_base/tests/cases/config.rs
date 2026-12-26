//! `config`'s cases, and the recorded answers of tests/golden/config.json.

use crate::support::{assert_json, golden, read, write, TempDir};
use ppo_dolphin_base::config::config::{
    get_chat_key, get_online_settings, set_chat_key, set_online_settings, PartialSyncedDolphinSettings, SyncedDolphinSettings,
};
use ppo_dolphin_base::config::ini_file::IniFile;
use ppo_dolphin_base::js::JsNumber;

/// `defaultAppSettings.settings.rootSlpPath` stands in here (the tests never read it).
const DEFAULT_REPLAYS: &str = "C:\\golden\\documents\\Brawl Online";

struct Fixture {
    tmp: TempDir,
    ini_path: String,
}

fn fixture() -> Fixture {
    let tmp = TempDir::new("online-settings-");
    let ini_path = tmp.join(&["Dolphin.ini"]);
    Fixture { tmp, ini_path }
}

async fn read_settings(ini_path: &str) -> SyncedDolphinSettings {
    get_online_settings(&mut IniFile::init(ini_path).await, DEFAULT_REPLAYS)
}

/// `/\[Online\][^[]*<line>/`: the line in the `[Online]` section.
fn online_has(text: &str, line: &str) -> bool {
    text.match_indices("[Online]").any(|(at, header)| {
        let rest = &text[at + header.len()..];
        rest[..rest.find('[').unwrap_or(rest.len())].contains(line)
    })
}

/// One `it("round-trips through [Online] <key>")` of a switch.
async fn round_trips(key: &str, first: bool, set: fn(bool) -> PartialSyncedDolphinSettings, get: fn(&SyncedDolphinSettings) -> bool) {
    let f = fixture();
    let mut ini = IniFile::init(&f.ini_path).await;
    set_online_settings(&mut ini, &set(first)).await.unwrap();
    let written = if first { "True" } else { "False" };
    assert!(online_has(&read(&f.ini_path), &format!("{key} = {written}")));
    assert_eq!(get(&read_settings(&f.ini_path).await), first);

    set_online_settings(&mut ini, &set(!first)).await.unwrap();
    assert_eq!(get(&read_settings(&f.ini_path).await), !first);
}

// online settings: music

#[tokio::test]
async fn is_on_in_a_dolphin_ini_without_the_key_installs_from_before_the_setting() {
    let f = fixture();
    assert!(read_settings(&f.ini_path).await.enable_music);
}

#[tokio::test]
async fn round_trips_through_online_music() {
    round_trips("Music", false, |v| PartialSyncedDolphinSettings { enable_music: Some(v), ..Default::default() }, |s| s.enable_music)
        .await;
}

// online settings: disable chat

#[tokio::test]
async fn disable_chat_is_off_in_a_dolphin_ini_without_the_key() {
    let f = fixture();
    assert!(!read_settings(&f.ini_path).await.disable_chat);
}

#[tokio::test]
async fn round_trips_through_online_disable_chat() {
    round_trips("DisableChat", true, |v| PartialSyncedDolphinSettings { disable_chat: Some(v), ..Default::default() }, |s| {
        s.disable_chat
    })
    .await;
}

// online settings: potato mode

#[tokio::test]
async fn potato_mode_is_off_in_a_dolphin_ini_without_the_key() {
    let f = fixture();
    assert!(!read_settings(&f.ini_path).await.potato_mode);
}

#[tokio::test]
async fn round_trips_through_online_potato_mode() {
    round_trips("PotatoMode", true, |v| PartialSyncedDolphinSettings { potato_mode: Some(v), ..Default::default() }, |s| {
        s.potato_mode
    })
    .await;
}

// online settings: disable screen shake

#[tokio::test]
async fn disable_screen_shake_is_off_in_a_dolphin_ini_without_the_key() {
    let f = fixture();
    assert!(!read_settings(&f.ini_path).await.disable_screen_shake);
}

#[tokio::test]
async fn round_trips_through_online_disable_screen_shake() {
    round_trips(
        "DisableScreenShake",
        true,
        |v| PartialSyncedDolphinSettings { disable_screen_shake: Some(v), ..Default::default() },
        |s| s.disable_screen_shake,
    )
    .await;
}

// online settings: show ranking

#[tokio::test]
async fn writes_online_show_rank() {
    let f = fixture();
    let mut ini = IniFile::init(&f.ini_path).await;
    set_online_settings(&mut ini, &PartialSyncedDolphinSettings { show_rank: Some(false), ..Default::default() }).await.unwrap();
    assert!(online_has(&read(&f.ini_path), "ShowRank = False"));

    set_online_settings(&mut ini, &PartialSyncedDolphinSettings { show_rank: Some(true), ..Default::default() }).await.unwrap();
    assert!(online_has(&read(&f.ini_path), "ShowRank = True"));
}

// online settings: ranked opponent (card 2177)

#[tokio::test]
async fn writes_online_ranked_opponent() {
    let f = fixture();
    let mut ini = IniFile::init(&f.ini_path).await;
    for (view, written) in [("blind", "Blind"), ("nameOnly", "NameOnly"), ("full", "Full"), ("anything", "Full")] {
        let options = PartialSyncedDolphinSettings { ranked_opponent: Some(view.to_owned()), ..Default::default() };
        set_online_settings(&mut ini, &options).await.unwrap();
        assert!(online_has(&read(&f.ini_path), &format!("RankedOpponent = {written}")), "{view}");
    }
}

// online settings: clip hotkey

#[tokio::test]
async fn writes_online_clip_hotkey() {
    let f = fixture();
    let mut ini = IniFile::init(&f.ini_path).await;
    let hotkey = |buttons: f64| PartialSyncedDolphinSettings { clip_hotkey: Some(JsNumber(buttons)), ..Default::default() };
    set_online_settings(&mut ini, &hotkey(0x70 as f64)).await.unwrap();
    assert!(online_has(&read(&f.ini_path), "ClipHotkey = 112"));

    set_online_settings(&mut ini, &hotkey(0.0)).await.unwrap();
    assert!(online_has(&read(&f.ini_path), "ClipHotkey = 0"));
}

// online settings: red flash on L-cancel failure

#[tokio::test]
async fn red_flash_is_off_in_a_dolphin_ini_without_the_key() {
    let f = fixture();
    assert!(!read_settings(&f.ini_path).await.red_flash_l_cancel);
}

#[tokio::test]
async fn round_trips_through_online_red_flash_l_cancel() {
    round_trips(
        "RedFlashLCancel",
        true,
        |v| PartialSyncedDolphinSettings { red_flash_l_cancel: Some(v), ..Default::default() },
        |s| s.red_flash_l_cancel,
    )
    .await;
}

// online settings: let others stream my games

#[tokio::test]
async fn stream_games_is_on_in_a_dolphin_ini_without_the_key() {
    let f = fixture();
    assert!(read_settings(&f.ini_path).await.enable_stream_games);
}

#[tokio::test]
async fn round_trips_through_online_stream_games() {
    round_trips(
        "StreamGames",
        false,
        |v| PartialSyncedDolphinSettings { enable_stream_games: Some(v), ..Default::default() },
        |s| s.enable_stream_games,
    )
    .await;
}

// chat key

async fn hotkeys(f: &Fixture, text: Option<&str>) -> IniFile {
    let file = f.tmp.join(&["Hotkeys.ini"]);
    if let Some(text) = text {
        write(&file, text);
    }
    IniFile::init(&file).await
}

#[tokio::test]
async fn is_dolphins_default_t_with_no_setting_and_no_hotkeys_ini() {
    let f = fixture();
    assert_eq!(get_chat_key(&IniFile::init(&f.ini_path).await, &hotkeys(&f, None).await), "`T`");
}

#[tokio::test]
async fn is_hotkeys_inis_binding_when_the_launcher_never_set_it() {
    let f = fixture();
    let bound = hotkeys(&f, Some("[Hotkeys]\nDevice = DInput/0/Keyboard Mouse\nGeneral/Activate NetPlay Chat = Y\n")).await;
    assert_eq!(get_chat_key(&IniFile::init(&f.ini_path).await, &bound), "Y");
    let unbound = hotkeys(&f, Some("[Hotkeys]\nGeneral/Activate NetPlay Chat = \n")).await;
    assert_eq!(get_chat_key(&IniFile::init(&f.ini_path).await, &unbound), "");
}

#[tokio::test]
async fn round_trips_through_online_chat_key_which_wins_over_hotkeys_ini() {
    let f = fixture();
    set_chat_key(&mut IniFile::init(&f.ini_path).await, "`SLASH`").await.unwrap();
    assert!(online_has(&read(&f.ini_path), "ChatKey = `SLASH`"));
    let bound = hotkeys(&f, Some("[Hotkeys]\nGeneral/Activate NetPlay Chat = Y\n")).await;
    assert_eq!(get_chat_key(&IniFile::init(&f.ini_path).await, &bound), "`SLASH`");
}

// online settings: Project+ release

#[tokio::test]
async fn writes_online_pplus_release_for_replays_to_record_docs_design_pplus_versions_md() {
    let f = fixture();
    let mut ini = IniFile::init(&f.ini_path).await;
    let options = PartialSyncedDolphinSettings { pplus_release: Some("v3.2.1".into()), ..Default::default() };
    set_online_settings(&mut ini, &options).await.unwrap();
    assert!(online_has(&read(&f.ini_path), "PPlusRelease = v3.2.1"));
}

// online settings: network for online games

fn network(value: &str) -> PartialSyncedDolphinSettings {
    PartialSyncedDolphinSettings { netplay_network: Some(value.into()), ..Default::default() }
}

#[tokio::test]
async fn writes_the_chosen_network_as_a_forced_lan_address_with_its_prefix() {
    let f = fixture();
    let mut ini = IniFile::init(&f.ini_path).await;
    set_online_settings(&mut ini, &network("10.147.17.5/24")).await.unwrap();
    let text = read(&f.ini_path);
    assert!(online_has(&text, "ForceLanIP = True"));
    assert!(online_has(&text, "LanIP = 10.147.17.5/24"));

    set_online_settings(&mut ini, &network("")).await.unwrap();
    let after = read(&f.ini_path);
    assert!(online_has(&after, "ForceLanIP = False"));
    assert!(!after.contains("10.147.17.5"));
}

#[tokio::test]
async fn leaves_a_force_lan_ip_set_by_hand_no_prefix_alone_on_automatic() {
    let f = fixture();
    write(&f.ini_path, "[Online]\nForceLanIP = True\nLanIP = 192.168.5.5\n");
    let mut ini = IniFile::init(&f.ini_path).await;
    set_online_settings(&mut ini, &network("")).await.unwrap();
    let text = read(&f.ini_path);
    assert!(text.contains("ForceLanIP = True"));
    assert!(text.contains("LanIP = 192.168.5.5"));
}

// online settings: manual port forward

#[tokio::test]
async fn writes_the_manual_port_and_undoes_only_its_own() {
    let f = fixture();
    let manual = |enabled, port| PartialSyncedDolphinSettings {
        manual_port_forward: Some(ppo_common::manual_port::ManualPortSettings { enabled, port }),
        ..Default::default()
    };
    write(&f.ini_path, "[Online]\nForceNetplayPort = True\nNetplayPort = 2626\n");
    let mut ini = IniFile::init(&f.ini_path).await;
    set_online_settings(&mut ini, &manual(false, 41000)).await.unwrap();
    assert!(read(&f.ini_path).contains("ForceNetplayPort = True"), "set by hand: left alone");

    set_online_settings(&mut ini, &manual(true, 41000)).await.unwrap();
    let text = read(&f.ini_path);
    assert!(online_has(&text, "ForceNetplayPort = True"));
    assert!(online_has(&text, "NetplayPort = 41000"));

    set_online_settings(&mut ini, &manual(false, 41000)).await.unwrap();
    assert!(online_has(&read(&f.ini_path), "ForceNetplayPort = False"));
}

// The golden file: setOnlineSettings, addGamePath, setDefaultIso and setChatKey on many files,
// and what getOnlineSettings and getChatKey read from them.

#[tokio::test]
async fn golden_files_written_and_settings_read() {
    let g = golden("config");
    let default_replays = g["defaultRootSlpPath"].as_str().unwrap();
    let tmp = TempDir::new("config-golden-");
    let mut checked = 0;
    for (i, case) in g["cases"].as_array().unwrap().iter().enumerate() {
        let file = tmp.join(&[&format!("{i}.ini")]);
        write(&file, case["start"].as_str().unwrap());
        let mut ini = IniFile::init(&file).await;
        for step in case["steps"].as_array().unwrap() {
            match step["op"].as_str().unwrap() {
                "setOnlineSettings" => {
                    let options: PartialSyncedDolphinSettings = serde_json::from_value(step["options"].clone()).unwrap();
                    set_online_settings(&mut ini, &options).await.unwrap();
                }
                "addGamePath" => {
                    ppo_dolphin_base::config::config::add_game_path(&mut ini, step["value"].as_str().unwrap()).await.unwrap()
                }
                "setDefaultIso" => {
                    ppo_dolphin_base::config::config::set_default_iso(&mut ini, step["value"].as_str().unwrap()).await.unwrap()
                }
                "setChatKey" => set_chat_key(&mut ini, step["value"].as_str().unwrap()).await.unwrap(),
                other => panic!("unknown step {other}"),
            }
            let text = if crate::support::exists(&file) { read(&file) } else { String::new() };
            assert_eq!(text, step["text"].as_str().unwrap(), "case {i}: {step}");
            checked += 1;
        }
        let settings = get_online_settings(&mut IniFile::init(&file).await, default_replays);
        assert_json(&serde_json::to_value(&settings).unwrap(), &case["settings"], format!("case {i}"));
        let hotkeys_file = tmp.join(&[&format!("{i}-hotkeys.ini")]);
        if let Some(hotkeys) = case["hotkeys"].as_str() {
            write(&hotkeys_file, hotkeys);
        }
        let chat_key = get_chat_key(&IniFile::init(&file).await, &IniFile::init(&hotkeys_file).await);
        assert_eq!(chat_key, case["chatKey"].as_str().unwrap(), "case {i}");
    }
    assert!(checked > 300, "{checked}");
}
