//! controls.test.ts, case by case, and transition_page.test.ts's "whether Brawlback's Dolphin has to wait
//! for our game to be gone" (it tests controls.ts).
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ppo_brawlback::controls::*;
use ppo_brawlback::ini_text::{read_ini_section, read_ini_value, set_ini_section};
use ppo_brawlback::testing::{save_with_tags, TagSpec};

const NOTAP: &str = "ＮｏＴａｐ";
const NOTAP_PROFILE: &str = concat!(
    "00",
    "0303040a0b0c000105020270",
    "0100050903040204",
    "0a0c0b000104030202040300",
    "030304040a0b0c000105020200"
);

struct Dirs {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    ours: String,
    theirs: String,
}

fn dirs() -> Dirs {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let ours = dir.join("ours");
    fs::create_dir_all(ours.join("Config")).unwrap();
    Dirs { ours: ours.to_string_lossy().into(), theirs: dir.join("theirs").to_string_lossy().into(), dir, _tmp: tmp }
}

/// `fs.promises.utimes(file, at, at)` (seconds).
fn set_time(file: &Path, at: f64) {
    let time = UNIX_EPOCH + Duration::from_secs_f64(at);
    fs::File::options().write(true).open(file).unwrap().set_times(fs::FileTimes::new().set_accessed(time).set_modified(time)).unwrap();
}

impl Dirs {
    fn config(&self, name: &str, text: &str) {
        fs::write(Path::new(&self.ours).join("Config").join(name), text).unwrap();
    }
    fn their(&self, name: &str) -> std::io::Result<String> {
        fs::read_to_string(Path::new(&self.theirs).join("Config").join(name))
    }
    fn picked(&self, pad: u32, at: f64) {
        let file = Path::new(&self.ours).join("Online").join("css-picks").join(format!("{pad}.ini"));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "[Pick]\n").unwrap();
        set_time(&file, at);
    }
}

fn pad(kind: ControllerType, index: i64) -> OurPad {
    OurPad { kind, index }
}
use ControllerType::{Gamecube, Wiimote};

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}
fn lines(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}
fn get<'a>(keys: &'a [(String, String)], key: &str) -> Option<&'a str> {
    keys.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

// ---- the player's controls for Brawlback's Dolphin ----

#[tokio::test]
async fn takes_the_controller_of_the_last_pick_on_our_online_css_the_gamecube_ports_then_the_wii_remotes() {
    let d = dirs();
    assert_eq!(last_pad(&d.ours).await, None);
    d.picked(1, 1000.0);
    assert_eq!(last_pad(&d.ours).await, Some(pad(Gamecube, 0)));
    d.picked(3, 2000.0);
    assert_eq!(last_pad(&d.ours).await, Some(pad(Gamecube, 2)));
    d.picked(6, 3000.0);
    assert_eq!(last_pad(&d.ours).await, Some(pad(Wiimote, 1)));
    d.picked(1, 4000.0);
    assert_eq!(last_pad(&d.ours).await, Some(pad(Gamecube, 0)));
}

#[tokio::test]
async fn with_no_setting_at_all_plays_the_adapter_s_port_1_as_our_dolphin_does() {
    let d = dirs();
    assert_eq!(our_pad(&d.ours, None).await, pad(Gamecube, 0));
    let carried = carry_over_controls(&d.ours, &d.theirs, None, &CarryOptions::default()).await.unwrap();
    // Every port is written: Brawlback's Dolphin has other defaults than ours (a standard controller on port 1).
    assert_eq!(
        carried.section("Core").unwrap(),
        &pairs(&[("SIDevice0", "12"), ("SIDevice1", "0"), ("SIDevice2", "0"), ("SIDevice3", "0"), ("AdapterRumble0", "True")])
    );
    assert_eq!(carried.summary, "GameCube port 1 (the adapter) as Brawlback's port 1");
}

#[tokio::test]
async fn makes_the_port_the_player_plays_ours_on_brawlback_s_port_1_with_its_mapping() {
    let d = dirs();
    d.config("Dolphin.ini", "[Core]\nSIDevice0 = 12\nSIDevice1 = 6\nAdapterRumble1 = False\n[Input]\nBackgroundInput = True\n");
    d.config(
        "GCPadNew.ini",
        "[GCPad1]\nDevice = DInput/0/Keyboard Mouse\nButtons/A = X\n[GCPad2]\nDevice = XInput/0/Gamepad\nButtons/A = `Button A`\nMain Stick/Dead Zone = 12.0\n",
    );
    d.picked(1, 1000.0);
    d.picked(2, 2000.0);
    assert_eq!(our_pad(&d.ours, None).await, pad(Gamecube, 1));
    let carried = carry_over_controls(&d.ours, &d.theirs, None, &CarryOptions::default()).await.unwrap();
    let core = carried.section("Core").unwrap();
    assert_eq!((get(core, "SIDevice0"), get(core, "SIDevice1"), get(core, "AdapterRumble0")), (Some("6"), Some("0"), Some("False")));
    assert_eq!(carried.section("Input").unwrap(), &pairs(&[("BackgroundInput", "True")]));
    assert_eq!(carried.summary, "GameCube port 2 (XInput/0/Gamepad) as Brawlback's port 1");
    let pads = d.their("GCPadNew.ini").unwrap();
    assert_eq!(
        read_ini_section(&pads, "GCPad1"),
        Some(lines(&["Device = XInput/0/Gamepad", "Buttons/A = `Button A`", "Main Stick/Dead Zone = 12.0"]))
    );
    // The rest of the file is ours as it is.
    assert_eq!(read_ini_section(&pads, "GCPad2"), read_ini_section(&pads, "GCPad1"));
}

#[tokio::test]
async fn copies_the_mapping_files_unchanged_when_the_player_is_on_port_1_and_leaves_none_of_an_earlier_match() {
    let d = dirs();
    let pads = "[GCPad1]\r\nDevice = SDL/0/Xbox Series X Controller\r\nButtons/A = `Button S`\r\n";
    d.config("Dolphin.ini", "[Core]\nSIDevice0 = 6\n");
    d.config("GCPadNew.ini", pads);
    fs::create_dir_all(Path::new(&d.theirs).join("Config")).unwrap();
    fs::write(Path::new(&d.theirs).join("Config").join("WiimoteNew.ini"), "[Wiimote1]\nSource = 1\n").unwrap();
    carry_over_controls(&d.ours, &d.theirs, None, &CarryOptions::default()).await.unwrap();
    assert_eq!(d.their("GCPadNew.ini").unwrap(), pads);
    // Ours has no Wii Remote file: neither has theirs any more.
    assert!(d.their("WiimoteNew.ini").is_err());
}

#[tokio::test]
async fn a_controller_read_through_sdl_moved_to_evdev_for_brawlback_s_dolphin_v1_0_2_which_has_no_sdl_bug_502() {
    let d = dirs();
    let sys = d.dir.join("sys");
    let node = sys.join("event11").join("device");
    fs::create_dir_all(node.join("capabilities")).unwrap();
    fs::create_dir_all(node.join("id")).unwrap();
    fs::write(node.join("name"), "Microsoft Xbox Series S|X Controller\n").unwrap();
    fs::write(node.join("id").join("vendor"), "045e\n").unwrap();
    fs::write(node.join("capabilities").join("key"), "7cdb000000000000 0 8000000000 0 0\n").unwrap();
    fs::write(node.join("capabilities").join("abs"), "3003f\n").unwrap();
    let pads = "[GCPad1]\nDevice = SDL/0/Xbox Series X Controller\nButtons/A = `Button S`\nMain Stick/Up = `Left Y+`\n[GCPad2]\nDevice = XInput2/0/Virtual core pointer\n";
    d.config("Dolphin.ini", "[Core]\nSIDevice0 = 6\n");
    d.config("GCPadNew.ini", pads);
    let linux = |release: &str| CarryOptions { release: Some(release.into()), platform: Some("linux".into()), sys_input: Some(sys.clone()) };

    let carried = carry_over_controls(&d.ours, &d.theirs, None, &linux("v1.0.2")).await.unwrap();
    assert_eq!(
        read_ini_section(&d.their("GCPadNew.ini").unwrap(), "GCPad1"),
        Some(lines(&["Device = evdev/0/Microsoft Xbox Series S|X Controller", "Buttons/A = `SOUTH`", "Main Stick/Up = `Axis 1-`"]))
    );
    assert_eq!(read_ini_section(&d.their("GCPadNew.ini").unwrap(), "GCPad2"), Some(lines(&["Device = XInput2/0/Virtual core pointer"])));
    assert_eq!(
        carried.summary,
        "GameCube port 1 (evdev/0/Microsoft Xbox Series S|X Controller) as Brawlback's port 1 (moved from SDL/0/Xbox Series X Controller: Brawlback's Dolphin has no SDL)"
    );

    // A release with SDL, or the adapter's port: as it is.
    carry_over_controls(&d.ours, &d.theirs, None, &linux("v1.0.3")).await.unwrap();
    assert_eq!(d.their("GCPadNew.ini").unwrap(), pads);
    d.config("Dolphin.ini", "[Core]\nSIDevice0 = 12\n");
    carry_over_controls(&d.ours, &d.theirs, None, &linux("v1.0.2")).await.unwrap();
    assert_eq!(d.their("GCPadNew.ini").unwrap(), pads);

    // No such pad to be found: as it is, and the log says so.
    d.config("Dolphin.ini", "[Core]\nSIDevice0 = 6\n");
    let lost = carry_over_controls(
        &d.ours,
        &d.theirs,
        None,
        &CarryOptions { release: Some("v1.0.2".into()), platform: Some("linux".into()), sys_input: Some(d.dir.join("none")) },
    )
    .await
    .unwrap();
    assert_eq!(d.their("GCPadNew.ini").unwrap(), pads);
    assert!(lost.summary.ends_with("has no SDL and this controller is not one it reads another way"));
}

#[tokio::test]
async fn a_port_that_is_unplugged_in_the_settings_since_the_first_one_that_is_set_up() {
    let d = dirs();
    d.config("Dolphin.ini", "[Core]\nSIDevice0 = 0\nSIDevice1 = 0\nSIDevice2 = 6\nSIDevice3 = 0\n");
    d.config("GCPadNew.ini", "[GCPad3]\nDevice = XInput/1/Gamepad\n");
    d.picked(1, 1000.0);
    assert_eq!(our_pad(&d.ours, None).await, pad(Gamecube, 2));
    let carried = carry_over_controls(&d.ours, &d.theirs, None, &CarryOptions::default()).await.unwrap();
    assert_eq!(get(carried.section("Core").unwrap(), "SIDevice0"), Some("6"));
    assert_eq!(read_ini_value(&d.their("GCPadNew.ini").unwrap(), "GCPad1", "Device").as_deref(), Some("XInput/1/Gamepad"));
}

#[tokio::test]
async fn a_wii_remote_player_their_wii_remote_as_wii_remote_1_and_the_kind_a_match_was_made_with_decides() {
    let d = dirs();
    d.config("Dolphin.ini", "[Core]\nSIDevice0 = 0\nSIDevice1 = 0\nSIDevice2 = 0\nSIDevice3 = 0\nWiimoteContinuousScanning = True\n");
    d.config("WiimoteNew.ini", "[Wiimote1]\nSource = 0\n[Wiimote2]\nSource = 1\nDevice = DInput/0/Keyboard Mouse\nExtension = Nunchuk\n");
    // No pick yet: only a Wii Remote is set up, so that is the kind.
    assert_eq!(our_pad(&d.ours, None).await, pad(Wiimote, 1));
    d.picked(6, 1000.0);
    let carried = carry_over_controls(&d.ours, &d.theirs, None, &CarryOptions::default()).await.unwrap();
    assert_eq!(carried.pad, pad(Wiimote, 1));
    let core = carried.section("Core").unwrap();
    assert_eq!((get(core, "SIDevice0"), get(core, "WiimoteContinuousScanning")), (Some("0"), Some("True")));
    assert_eq!(
        read_ini_section(&d.their("WiimoteNew.ini").unwrap(), "Wiimote1"),
        Some(lines(&["Source = 1", "Device = DInput/0/Keyboard Mouse", "Extension = Nunchuk"]))
    );
    assert_eq!(carried.summary, "Wii Remote 2 (DInput/0/Keyboard Mouse) as Brawlback's Wii Remote 1");
    // The match was made as a GameCube one (the search began before the pick): a GameCube port it is.
    assert_eq!(carry_over_controls(&d.ours, &d.theirs, Some(Gamecube), &CarryOptions::default()).await.unwrap().pad, pad(Gamecube, 0));
}

#[test]
fn reads_a_name_tag_and_its_controls_out_of_the_brawl_save_as_brawlback_carries_them() {
    let save = save_with_tags(&[TagSpec::named(NOTAP), TagSpec { name: "ＮＴａｐ２".into(), rumble: true, tap_jump: true }], 0);
    assert_eq!(tag_from_save(&save, NOTAP), Some(ControllerTag { controller_tag: NOTAP.into(), controller_profile: NOTAP_PROFILE.into() }));
    assert_eq!(
        tag_from_save(&save, "ＮＴａｐ２"),
        Some(ControllerTag {
            controller_tag: "ＮＴａｐ２".into(),
            controller_profile: format!("01{}f0{}", &NOTAP_PROFILE[2..24], &NOTAP_PROFILE[26..]),
        })
    );
    // 46 bytes: the rumble byte and the four layouts.
    assert_eq!(NOTAP_PROFILE.len(), 92);
    assert_eq!(tag_from_save(&save, "GONE"), None);
    assert_eq!(tag_from_save(&save, ""), None);
    // Not a save of this layout.
    assert_eq!(tag_from_save(&save[..4096], NOTAP), None);
    // The last record of the save.
    assert_eq!(tag_from_save(&save_with_tags(&[TagSpec::named("Ｚ")], 118), "Ｚ").unwrap().controller_tag, "Ｚ");
}

#[test]
fn sends_a_layout_only_as_brawlback_s_dolphin_takes_one_bug_426() {
    // A real tag's layouts (Sarah's own save): GameCube flags 0x01, which Brawlback's Dolphin
    // refused the match for ("The matchmaking ticket contains an invalid controller profile").
    let real = hex::decode(concat!(
        "0303040a0b0c000105020201",
        "0100050903040204",
        "0a0c0b000104030202040340",
        "030304040a0b0c000105020280"
    ))
    .unwrap();
    let mut save = save_with_tags(&[TagSpec { name: "ＳＡＲＡＨ".into(), rumble: true, tap_jump: false }], 0);
    save[0x3dd8 + 0x14..0x3dd8 + 0x14 + real.len()].copy_from_slice(&real);
    // The same with the GameCube flags 0x00, and the rumble byte in front.
    let mut fixed = real.clone();
    fixed[11] = 0;
    assert_eq!(tag_from_save(&save, "ＳＡＲＡＨ").unwrap().controller_profile, format!("01{}", hex::encode(&fixed)));
    // Each flag byte keeps only its own bits; an action past 0x0E ("none") is the default's.
    let mut odd = real.clone();
    odd[0] = 0x20;
    odd[11] = 0xff;
    odd[20] = 0x0f;
    odd[31] = 0xff;
    odd[44] = 0xf1;
    let sent = brawlback_layout(&odd);
    assert_eq!([0, 11, 20, 31, 44].map(|i| sent[i]), [0x03, 0xf0, 0x0a, 0xc3, 0x80]);
    // The rest as it was.
    let skip = [0, 11, 20, 31, 44];
    let rest = |b: &[u8]| b.iter().enumerate().filter(|(i, _)| !skip.contains(i)).map(|(_, v)| *v).collect::<Vec<_>>();
    assert_eq!(rest(&sent), rest(&real));
}

#[tokio::test]
async fn sends_the_tag_of_the_player_s_last_lock_in_from_the_newer_copy_of_the_save_none_without_one() {
    let d = dirs();
    assert_eq!(our_tag(&d.ours).await.unwrap(), no_tag());
    let online = Path::new(&d.ours).join("Online");
    fs::create_dir_all(&online).unwrap();
    fs::write(online.join("last-tag.json"), format!("{{\"tag\":\"{NOTAP}\"}}")).unwrap();
    // A tag, and no save to read it from.
    assert_eq!(our_tag(&d.ours).await.unwrap(), no_tag());
    let save = Path::new(&d.ours).join("Wii").join("title").join("00010000").join("52534245").join("data");
    fs::create_dir_all(&save).unwrap();
    fs::write(save.join("autosv0.bin"), save_with_tags(&[TagSpec { name: NOTAP.into(), rumble: false, tap_jump: true }], 0)).unwrap();
    set_time(&save.join("autosv0.bin"), 1000.0);
    fs::write(save.join("autosv1.bin"), save_with_tags(&[TagSpec::named(NOTAP)], 0)).unwrap();
    set_time(&save.join("autosv1.bin"), 2000.0);
    assert_eq!(our_tag(&d.ours).await.unwrap(), ControllerTag { controller_tag: NOTAP.into(), controller_profile: NOTAP_PROFILE.into() });
    // The player plays without a tag now.
    fs::write(online.join("last-tag.json"), "{\"tag\":\"\"}").unwrap();
    assert_eq!(our_tag(&d.ours).await.unwrap(), no_tag());
    // A NAND elsewhere (Dolphin's NANDRootPath).
    fs::write(online.join("last-tag.json"), "{\"tag\":\"ＡＢ\"}").unwrap();
    let elsewhere = d.dir.join("nand").join("title").join("00010000").join("52534245").join("data");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("autosv0.bin"), save_with_tags(&[TagSpec::named("ＡＢ")], 0)).unwrap();
    d.config("Dolphin.ini", &format!("[General]\nNANDRootPath = {}\n", d.dir.join("nand").display()));
    assert_eq!(our_tag(&d.ours).await.unwrap().controller_tag, "ＡＢ");
}

#[tokio::test]
async fn a_switch_pro_controller_through_sdl_on_windows_our_game_closes_by_itself_first_bug_508() {
    let d = dirs();
    d.config("Dolphin.ini", "[Core]\nSIDevice0 = 6\n");
    d.config("GCPadNew.ini", "[GCPad1]\nDevice = SDL/0/Nintendo Switch Pro Controller\nButtons/A = `Button E`\n");
    assert!(pad_needs_our_game_to_let_go(&d.ours, Some(Gamecube), Some("v1.0.2"), Some("win32")).await);
    let carried = carry_over_controls(
        &d.ours,
        &d.theirs,
        Some(Gamecube),
        &CarryOptions { release: Some("v1.0.2".into()), platform: Some("win32".into()), sys_input: None },
    )
    .await
    .unwrap();
    assert_eq!(
        read_ini_section(&d.their("GCPadNew.ini").unwrap(), "GCPad1"),
        Some(lines(&["Device = DInput/0/Wireless Gamepad", "Buttons/A = `Button 1`"]))
    );
    assert_eq!(
        carried.summary,
        "GameCube port 1 (DInput/0/Wireless Gamepad) as Brawlback's port 1 (moved from SDL/0/Nintendo Switch Pro Controller: Brawlback's Dolphin has no SDL)"
    );
    // A release with SDL, another OS, another pad, the adapter: ended as before when it is slow.
    assert!(!pad_needs_our_game_to_let_go(&d.ours, Some(Gamecube), Some("v1.0.3"), Some("win32")).await);
    assert!(!pad_needs_our_game_to_let_go(&d.ours, Some(Gamecube), Some("v1.0.2"), Some("linux")).await);
    d.config("Dolphin.ini", "[Core]\nSIDevice0 = 12\n");
    assert!(!pad_needs_our_game_to_let_go(&d.ours, Some(Gamecube), Some("v1.0.2"), Some("win32")).await);
    d.config("Dolphin.ini", "[Core]\nSIDevice0 = 6\n");
    d.config("GCPadNew.ini", "[GCPad1]\nDevice = SDL/0/Xbox One Controller\n");
    assert!(!pad_needs_our_game_to_let_go(&d.ours, Some(Gamecube), Some("v1.0.2"), Some("win32")).await);
    // An emulated Wii Remote on it.
    d.config("WiimoteNew.ini", "[Wiimote1]\nSource = 1\nDevice = SDL/0/Nintendo Switch Pro Controller\n");
    assert!(pad_needs_our_game_to_let_go(&d.ours, Some(Wiimote), Some("v1.0.2"), Some("win32")).await);
}

// ---- a whole section of an ini ----

#[test]
fn is_read_replaced_added_and_taken_out_the_rest_kept() {
    let ini = "[A]\r\nx = 1\r\n\r\n[B]\r\ny = 2\r\nz = 3\r\n[C]\r\nw = 4\r\n";
    assert_eq!(read_ini_section(ini, "b"), Some(lines(&["y = 2", "z = 3"])));
    assert_eq!(read_ini_section(ini, "D"), None);
    assert_eq!(set_ini_section(ini, "A", Some(&lines(&["y = 2"]))), "[B]\r\ny = 2\r\nz = 3\r\n[C]\r\nw = 4\r\n[A]\r\ny = 2\r\n");
    assert_eq!(set_ini_section("", "A", Some(&lines(&["x = 1"]))), "[A]\nx = 1\n");
    assert_eq!(set_ini_section("[A]\nx = 1\n", "A", None), "");
}

// ---- whether Brawlback's Dolphin has to wait for our game to be gone (transition_page.test.ts) ----

fn held_dir() -> (tempfile::TempDir, String) {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("Config")).unwrap();
    let ours = tmp.path().to_string_lossy().into_owned();
    (tmp, ours)
}
fn held_config(ours: &str, name: &str, text: &str) {
    fs::write(Path::new(ours).join("Config").join(name), text).unwrap();
}
fn held_picked(ours: &str, pad: u32) {
    let file = Path::new(ours).join("Online").join("css-picks").join(format!("{pad}.ini"));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, "[Pick]\n").unwrap();
}

#[tokio::test]
async fn does_for_the_gamecube_adapter_our_default_for_a_port_and_for_a_real_wii_remote() {
    let (_tmp, ours) = held_dir();
    assert!(controller_is_held_by_our_game(&ours, None).await);
    held_config(&ours, "Dolphin.ini", "[Core]\nSIDevice0 = 12\n");
    assert!(controller_is_held_by_our_game(&ours, None).await);
    held_config(&ours, "Dolphin.ini", "[Core]\nSIDevice0 = 0\nSIDevice1 = 0\nSIDevice2 = 0\nSIDevice3 = 0\n");
    held_config(&ours, "WiimoteNew.ini", "[Wiimote1]\nSource = 2\n");
    held_picked(&ours, 5);
    assert!(controller_is_held_by_our_game(&ours, None).await);
}

#[tokio::test]
async fn does_not_for_a_controller_dolphin_reads_beside_other_programs_or_the_keyboard() {
    let (_tmp, ours) = held_dir();
    held_config(&ours, "Dolphin.ini", "[Core]\nSIDevice0 = 6\nSIDevice1 = 12\n");
    held_config(&ours, "GCPadNew.ini", "[GCPad1]\nDevice = XInput/0/Gamepad\n");
    assert!(!controller_is_held_by_our_game(&ours, None).await);
    // The player's own port counts, not another one that is on the adapter.
    held_picked(&ours, 2);
    assert!(controller_is_held_by_our_game(&ours, None).await);
    held_picked(&ours, 1);
    tokio::time::sleep(Duration::from_millis(20)).await;
    let file = Path::new(&ours).join("Online").join("css-picks").join("1.ini");
    let later = SystemTime::now() + Duration::from_millis(5000);
    fs::File::options().write(true).open(&file).unwrap().set_times(fs::FileTimes::new().set_accessed(SystemTime::now()).set_modified(later)).unwrap();
    assert!(!controller_is_held_by_our_game(&ours, None).await);
    // An emulated Wii Remote (a keyboard, a controller).
    held_config(&ours, "Dolphin.ini", "[Core]\nSIDevice0 = 0\nSIDevice1 = 0\nSIDevice2 = 0\nSIDevice3 = 0\n");
    held_config(&ours, "WiimoteNew.ini", "[Wiimote1]\nSource = 1\nDevice = DInput/0/Keyboard Mouse\n");
    assert!(!controller_is_held_by_our_game(&ours, Some(Wiimote)).await);
    // Unless Bluetooth is handed to the emulated Wii whole.
    held_config(&ours, "Dolphin.ini", "[Core]\nSIDevice0 = 0\n[BluetoothPassthrough]\nEnabled = True\n");
    assert!(controller_is_held_by_our_game(&ours, Some(Wiimote)).await);
}
