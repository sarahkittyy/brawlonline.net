//! The controllers set up in Dolphin's Controllers settings. The port of `mods/controllers.ts`.

use ppo_common::js::{string_to_number, trim};
use ppo_common::node_path::join;
use ppo_dolphin_base::config::ini_file::IniFile;

use crate::types::{DolphinControllers, ModsController, SetUpController, WiimoteExtension};

/// Dolphin's SI device numbers (SI_Device.h) for a GameCube port.
const SIDEVICE_GC_CONTROLLER: f64 = 6.0;
const SIDEVICE_WIIU_ADAPTER: f64 = 12.0;
/// Our Dolphin's default for a port with no setting: the GameCube controller adapter.
const SIDEVICE_DEFAULT: &str = "12";
/// Dolphin's Wii Remote sources (Wiimote.h); a Wii Remote with no setting is None.
const WIIMOTE_EMULATED: f64 = 1.0;
const WIIMOTE_REAL: f64 = 2.0;

fn is_decimal(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// A device as Dolphin names it (`XInput/0/Gamepad`, `SDL/1/Xbox Series X Controller`) the way a
/// player calls it.
pub fn device_label(device: &str) -> String {
    let parts: Vec<&str> = device.split('/').collect();
    if parts.len() < 3 {
        return if device.is_empty() { "No device".to_owned() } else { device.to_owned() };
    }
    let (source, id) = (parts[0], parts[1]);
    let name = parts[2..].join("/");
    let nth = if id != "0" && is_decimal(id) {
        format!(" {}", ppo_common::js::number_to_string(string_to_number(id) + 1.0))
    } else {
        String::new()
    };
    // /keyboard/i: without the u flag only ASCII letters match another case.
    if name.to_ascii_lowercase().contains("keyboard") {
        return "Keyboard".to_owned();
    }
    if source == "XInput" {
        return format!("Xbox controller{nth}");
    }
    if source == "Bluetooth" && name == "Wii Remote" {
        return format!("Wii Remote{nth}");
    }
    format!("{name}{nth}")
}

/// The extension Dolphin's emulated Wii Remote has (`[WiimoteN] Extension`), for its label.
fn extension_label(extension: &str) -> Option<&'static str> {
    match trim(extension).to_lowercase().as_str() {
        "nunchuk" => Some("Nunchuk"),
        "classic" => Some("Classic Controller"),
        _ => None,
    }
}

/// The controllers set up in Dolphin's Controllers settings (the netplay User folder's
/// `Config/Dolphin.ini`, `GCPadNew.ini`, `WiimoteNew.ini`), folded by kind: the GameCube ports
/// that have a standard controller or the adapter, and the Wii Remotes that are emulated or real,
/// in order. Dolphin plays the first of the kind plugged in (Machine::PickLocal).
pub async fn read_dolphin_controllers(user_folder: &str) -> DolphinControllers {
    let config = join(&[user_folder, "Config"]);
    let (dolphin_ini, gc_pads_ini, wiimotes_ini) =
        (join(&[&config, "Dolphin.ini"]), join(&[&config, "GCPadNew.ini"]), join(&[&config, "WiimoteNew.ini"]));
    let (dolphin, gc_pads, wiimotes) =
        futures::join!(IniFile::init(&dolphin_ini), IniFile::init(&gc_pads_ini), IniFile::init(&wiimotes_ini));
    let mut gc = Vec::new();
    let core = dolphin.get_section("Core");
    for i in 0..4u32 {
        let si = string_to_number(&core.map(|c| c.get(&format!("SIDevice{i}"), SIDEVICE_DEFAULT)).unwrap_or_else(|| SIDEVICE_DEFAULT.to_owned()));
        if si == SIDEVICE_WIIU_ADAPTER {
            gc.push(SetUpController {
                index: i + 1,
                device: "GameCube adapter".to_owned(),
                label: "GameCube adapter".to_owned(),
                real: None,
                extension: None,
            });
        } else if si == SIDEVICE_GC_CONTROLLER {
            let device = gc_pads.get_section(&format!("GCPad{}", i + 1)).map(|s| s.get("Device", "")).unwrap_or_default();
            let label = device_label(&device);
            gc.push(SetUpController { index: i + 1, device, label, real: None, extension: None });
        }
    }
    let mut wiimote = Vec::new();
    for i in 0..4u32 {
        let section = wiimotes.get_section(&format!("Wiimote{}", i + 1));
        let source = section.map(|s| string_to_number(&s.get("Source", "0"))).unwrap_or(0.0);
        if source == WIIMOTE_REAL {
            wiimote.push(SetUpController {
                index: i + 1,
                device: String::new(),
                label: "Real Wii Remote".to_owned(),
                real: Some(true),
                extension: None,
            });
        } else if source == WIIMOTE_EMULATED {
            let device = section.map(|s| s.get("Device", "")).unwrap_or_default();
            let kind = trim(&section.map(|s| s.get("Extension", "")).unwrap_or_default()).to_lowercase();
            let extension = extension_label(&kind);
            let label = device_label(&device);
            wiimote.push(SetUpController {
                index: i + 1,
                device,
                label: match extension {
                    Some(extension) => format!("{label} + {extension}"),
                    None => label,
                },
                real: None,
                extension: match kind.as_str() {
                    "nunchuk" => Some(WiimoteExtension::Nunchuk),
                    "classic" => Some(WiimoteExtension::Classic),
                    _ => None,
                },
            });
        }
    }
    DolphinControllers { gc, wiimote }
}

/// The kind to play when the player never picked one: a Wii Remote if only that is set up.
pub fn default_controller_kind(controllers: &DolphinControllers) -> ModsController {
    if !controllers.wiimote.is_empty() && controllers.gc.is_empty() {
        ModsController::Wiimote
    } else {
        ModsController::Gc
    }
}
