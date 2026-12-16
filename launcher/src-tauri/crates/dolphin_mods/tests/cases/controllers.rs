//! Cases of src/controllers.rs.

use ppo_dolphin_mods::controllers::{default_controller_kind, device_label, read_dolphin_controllers};
use ppo_dolphin_mods::types::{DolphinControllers, ModsController, SetUpController, WiimoteExtension};

use crate::common::TempDir;

fn ctl(index: u32, device: &str, label: &str) -> SetUpController {
    SetUpController { index, device: device.to_owned(), label: label.to_owned(), real: None, extension: None }
}

// describe("deviceLabel")
#[test]
fn names_devices_the_way_players_call_them() {
    assert_eq!(device_label("XInput/0/Gamepad"), "Xbox controller");
    assert_eq!(device_label("XInput/1/Gamepad"), "Xbox controller 2");
    assert_eq!(device_label("DInput/0/Keyboard Mouse"), "Keyboard");
    assert_eq!(device_label("SDL/0/PS5 Controller"), "PS5 Controller");
    assert_eq!(device_label("Bluetooth/0/Wii Remote"), "Wii Remote");
    assert_eq!(device_label(""), "No device");
}

fn config_dir() -> TempDir {
    let dir = TempDir::new("controllers-");
    std::fs::create_dir(dir.path().join("Config")).unwrap();
    dir
}

// describe("readDolphinControllers")
#[tokio::test]
async fn is_the_adapter_on_every_port_and_no_wii_remote_with_no_settings() {
    let dir = config_dir();
    let c = read_dolphin_controllers(&dir.str()).await;
    let labels: Vec<&str> = c.gc.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(labels, ["GameCube adapter"; 4]);
    assert!(c.wiimote.is_empty());
    assert_eq!(default_controller_kind(&c), ModsController::Gc);
}

#[tokio::test]
async fn folds_the_set_up_ports_and_wii_remotes_in_order() {
    let dir = config_dir();
    let config = dir.path().join("Config");
    std::fs::write(config.join("Dolphin.ini"), "[Core]\r\nSIDevice0 = 6\r\nSIDevice1 = 0\r\nSIDevice2 = 0\r\nSIDevice3 = 12\r\n").unwrap();
    std::fs::write(config.join("GCPadNew.ini"), "[GCPad1]\nDevice = XInput/0/Gamepad\n").unwrap();
    std::fs::write(
        config.join("WiimoteNew.ini"),
        "[Wiimote1]\nSource = 2\n[Wiimote2]\nSource = 1\nDevice = DInput/0/Keyboard Mouse\nExtension = Nunchuk\n[Wiimote3]\nSource = 0\n",
    )
    .unwrap();
    let c = read_dolphin_controllers(&dir.str()).await;
    assert_eq!(c.gc, vec![ctl(1, "XInput/0/Gamepad", "Xbox controller"), ctl(4, "GameCube adapter", "GameCube adapter")]);
    assert_eq!(
        c.wiimote,
        vec![
            SetUpController { real: Some(true), ..ctl(1, "", "Real Wii Remote") },
            SetUpController { extension: Some(WiimoteExtension::Nunchuk), ..ctl(2, "DInput/0/Keyboard Mouse", "Keyboard + Nunchuk") },
        ]
    );
}

#[test]
fn plays_a_wii_remote_by_default_only_when_that_is_all_that_is_set_up() {
    let wii = SetUpController { real: Some(true), ..ctl(1, "", "Real Wii Remote") };
    assert_eq!(default_controller_kind(&DolphinControllers { gc: vec![], wiimote: vec![wii.clone()] }), ModsController::Wiimote);
    assert_eq!(default_controller_kind(&DolphinControllers { gc: vec![ctl(1, "", "")], wiimote: vec![wii] }), ModsController::Gc);
}
