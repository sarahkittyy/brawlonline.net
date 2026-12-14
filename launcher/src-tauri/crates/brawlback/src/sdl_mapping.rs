//! A controller mapped through SDL in our Dolphin, carried to a Brawlback Dolphin that has no SDL.
//!
//! Brawlback's Dolphin v1.0.0 to v1.0.2 is built without Dolphin's SDL backend (Brawlback-Dolphin
//! defines HAVE_SDL3 only since e4f25d9, 2026-12-04, "Enable SDL controller backend"; the v1.0.2
//! zips carry a Dolphin of 2026-12-02). A port 1 of `SDL/0/Xbox Series X Controller` names a device
//! it never finds, and the player's controller does nothing in the match (bug reports #484, #502:
//! Linux, its log lists the same pad only as `evdev/0/Microsoft Xbox Series S|X Controller`).
//!
//! So the carried mapping is moved to a backend that Dolphin has, control by control:
//! - Linux: evdev. The pad's codes are read from sysfs (what Dolphin's evdev backend reads through
//!   libevdev), and each SDL control becomes the code SDL itself takes for it on a pad that follows
//!   the kernel's gamepad API (SDL's LINUX_JoystickGetGamepadMapping). Pads without BTN_GAMEPAD
//!   (generic HID joysticks, which SDL maps from its database) are left as they are.
//! - Windows: XInput, for the Xbox pads (and XInput ones): SDL's names are XInput's there but for
//!   the four face buttons. A Switch Pro Controller: DirectInput, where Windows lists it paired by
//!   Bluetooth as "Wireless Gamepad" (bug report #508, its log lists only `DInput/0/Wireless
//!   Gamepad` and a WGInput "HID-compliant game controller"). Other pads (PlayStation) are left as
//!   they are.
//!
//! The port of `sdl_mapping.ts`. The file reads are synchronous here (sysfs, a few small files).

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use ppo_common::js;

/// Whether Brawlback's Dolphin of `release` (its client's tag) reads controllers through SDL. Not
/// known (no release given): taken as yes, the mapping is carried as it is.
pub fn brawlback_reads_sdl(release: Option<&str>) -> bool {
    let r = release.unwrap_or("");
    let r = r.strip_prefix('v').unwrap_or(r);
    !matches!(r, "1.0.0" | "1.0.1" | "1.0.2")
}

/// A `Map<string, string>`: insertion order, `set` of a present key keeps its place.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Controls(pub Vec<(String, String)>);

impl Controls {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    pub fn set(&mut self, key: &str, value: String) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => self.0.push((key.to_string(), value)),
        }
    }
}

/// A carried device and its controls under the names of the backend it is read through there.
#[derive(Debug, Clone, PartialEq)]
pub struct MovedDevice {
    pub device: String,
    /// Our SDL control name -> the expression for it there; a control missing here is not moved.
    pub controls: Controls,
}

/// `SDL/<id>/<name>` split up.
#[derive(Debug, Clone, PartialEq)]
pub struct SdlDevice {
    /// `Number(digits)`.
    pub id: f64,
    pub name: String,
}

/// `SDL/<id>/<name>` split up, or `None` for another backend.
pub fn parse_sdl_device(device: &str) -> Option<SdlDevice> {
    let rest = js::trim(device).strip_prefix("SDL/")?;
    let slash = rest.find('/')?;
    let (digits, name) = (&rest[..slash], &rest[slash + 1..]);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || name.is_empty() {
        return None;
    }
    // `.+` takes no line terminator.
    if name.chars().any(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')) {
        return None;
    }
    Some(SdlDevice { id: js::string_to_number(digits), name: name.to_string() })
}

fn quoted(name: &str) -> String {
    format!("`{name}`")
}

// ---- Linux: evdev ----

const BTN_JOYSTICK: u32 = 0x120;
const BTN_GAMEPAD: u32 = 0x130;
const ABS_MISC: u32 = 0x28;
const INPUT_PROP_BUTTONPAD: u32 = 0x02;
const INPUT_PROP_ACCELEROMETER: u32 = 0x06;
const FF_RUMBLE: u32 = 0x50;

const VENDOR_SONY: f64 = 0x054c as f64;
const VENDOR_NINTENDO: f64 = 0x057e as f64;

/// libevdev's names of the keys a gamepad uses (Dolphin's evdev backend drops the BTN_ prefix).
fn key_name(code: u32) -> Option<&'static str> {
    Some(match code {
        0x130 => "SOUTH",
        0x131 => "EAST",
        0x132 => "C",
        0x133 => "NORTH",
        0x134 => "WEST",
        0x135 => "Z",
        0x136 => "TL",
        0x137 => "TR",
        0x138 => "TL2",
        0x139 => "TR2",
        0x13a => "SELECT",
        0x13b => "START",
        0x13c => "MODE",
        0x13d => "THUMBL",
        0x13e => "THUMBR",
        0x220 => "DPAD_UP",
        0x221 => "DPAD_DOWN",
        0x222 => "DPAD_LEFT",
        0x223 => "DPAD_RIGHT",
        0x2c0 => "TRIGGER_HAPPY1",
        0x2c1 => "TRIGGER_HAPPY2",
        0x2c2 => "TRIGGER_HAPPY3",
        0x2c3 => "TRIGGER_HAPPY4",
        _ => return None,
    })
}

const ABS_X: u32 = 0x00;
const ABS_Y: u32 = 0x01;
const ABS_Z: u32 = 0x02;
const ABS_RX: u32 = 0x03;
const ABS_RY: u32 = 0x04;
const ABS_RZ: u32 = 0x05;
const ABS_GAS: u32 = 0x09;
const ABS_BRAKE: u32 = 0x0a;
const ABS_HAT0X: u32 = 0x10;
const ABS_HAT0Y: u32 = 0x11;
const ABS_HAT2X: u32 = 0x14;
const ABS_HAT2Y: u32 = 0x15;

/// One /dev/input/event* node as sysfs describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct EvdevNode {
    pub event: f64,
    pub name: String,
    pub uniq: String,
    pub phys: String,
    /// `parseInt(text || "0", 16)`: NaN for no hex digit.
    pub vendor: f64,
    pub keys: BTreeSet<u32>,
    pub abs: BTreeSet<u32>,
    pub ff: BTreeSet<u32>,
    pub props: BTreeSet<u32>,
}

/// A sysfs capability bitmap ("1f 0 7fff": hex words of 64 bits, the highest first) as bit numbers. An error
/// (`BigInt`'s SyntaxError text) for a word that is not hex.
pub fn parse_bitmap(text: &str) -> Result<BTreeSet<u32>, String> {
    let mut bits = BTreeSet::new();
    let words: Vec<&str> = js::trim(text).split(js::is_white_space).filter(|w| !w.is_empty()).collect();
    for (index, word) in words.iter().rev().enumerate() {
        if !word.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("Cannot convert 0x{word} to a BigInt"));
        }
        // From the lowest digit up: digit k holds bits 4k..4k+3.
        for (k, c) in word.bytes().rev().enumerate() {
            let digit = (c as char).to_digit(16).unwrap();
            for b in 0..4 {
                if digit & (1 << b) != 0 {
                    bits.insert((index * 64 + k * 4 + b) as u32);
                }
            }
        }
    }
    Ok(bits)
}

/// `parseInt(text, 16)`.
fn parse_int_16(text: &str) -> f64 {
    let t = js::trim_start(text);
    let (negative, t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    let digits: String = t.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    if digits.is_empty() {
        return f64::NAN;
    }
    let mut value = 0f64;
    for c in digits.chars() {
        value = value * 16.0 + c.to_digit(16).unwrap() as f64;
    }
    if negative {
        -value
    } else {
        value
    }
}

/// Every evdev node under `sys_input` (/sys/class/input), in event number order.
pub fn read_evdev_nodes(sys_input: &Path) -> Result<Vec<EvdevNode>, String> {
    let entries: Vec<String> = match std::fs::read_dir(sys_input) {
        Ok(dir) => dir.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect(),
        Err(_) => Vec::new(),
    };
    let mut nodes = Vec::new();
    for entry in entries {
        let Some(digits) = entry.strip_prefix("event") else { continue };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let device = sys_input.join(&entry).join("device");
        let read = |file: &str| -> String {
            std::fs::read(device.join(file))
                .map(|bytes| js::trim(&String::from_utf8_lossy(&bytes)).to_string())
                .unwrap_or_default()
        };
        let vendor_text = read("id/vendor");
        nodes.push(EvdevNode {
            event: js::string_to_number(digits),
            name: js::trim(&read("name")).to_string(),
            uniq: read("uniq"),
            phys: read("phys"),
            vendor: parse_int_16(if vendor_text.is_empty() { "0" } else { &vendor_text }),
            keys: parse_bitmap(&read("capabilities/key"))?,
            abs: parse_bitmap(&read("capabilities/abs"))?,
            ff: parse_bitmap(&read("capabilities/ff"))?,
            props: parse_bitmap(&read("properties"))?,
        });
    }
    nodes.sort_by(|a, b| a.event.partial_cmp(&b.event).unwrap_or(std::cmp::Ordering::Equal));
    Ok(nodes)
}

/// Dolphin's evdev device names for these nodes (`evdev/<id>/<name>`), one per node in order: nodes of one
/// controller (the same uniq and phys, both set) are one device named after the alphabetically first node;
/// devices of one name count up from 0.
pub fn evdev_device_names(nodes: &[EvdevNode]) -> Vec<String> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        let group = if !node.uniq.is_empty() && !node.phys.is_empty() {
            groups.iter_mut().find(|g| nodes[g[0]].uniq == node.uniq && nodes[g[0]].phys == node.phys)
        } else {
            None
        };
        match group {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
    }
    let mut named = vec![String::new(); nodes.len()];
    let mut ids: Vec<(String, u32)> = Vec::new();
    for group in groups {
        let mut names: Vec<&str> = group.iter().map(|&i| nodes[i].name.as_str()).collect();
        names.sort_by(|a, b| js::compare(a, b));
        let name = names[0].to_string();
        let id = match ids.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => {
                slot.1 += 1;
                slot.1 - 1
            }
            None => {
                ids.push((name.clone(), 1));
                0
            }
        };
        for i in group {
            named[i] = format!("evdev/{id}/{name}");
        }
    }
    named
}

/// A node SDL takes for a gamepad of the kernel's gamepad API.
fn is_gamepad(node: &EvdevNode) -> bool {
    node.keys.contains(&BTN_GAMEPAD)
        && !node.props.contains(&INPUT_PROP_ACCELEROMETER)
        && !node.props.contains(&INPUT_PROP_BUTTONPAD)
}

fn words(name: &str) -> HashSet<String> {
    name.to_lowercase()
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|w| !w.is_empty() && !["controller", "wireless", "wired", "gamepad", "pad"].contains(w))
        .map(String::from)
        .collect()
}

/// How much a kernel device looks like the controller SDL names `sdl_name`.
fn likeness(sdl_name: &str, node: &EvdevNode) -> u32 {
    let sdl = words(sdl_name);
    let mut score = words(&node.name).iter().filter(|w| sdl.contains(*w)).count() as u32;
    if node.vendor == 0x045e as f64 && sdl.contains("xbox") {
        score += 2;
    }
    if node.vendor == VENDOR_SONY && ["ps3", "ps4", "ps5", "dualsense", "dualshock"].iter().any(|w| sdl.contains(*w)) {
        score += 2;
    }
    if node.vendor == VENDOR_NINTENDO && ["nintendo", "switch", "joy"].iter().any(|w| sdl.contains(*w)) {
        score += 2;
    }
    score
}

/// The gamepad node SDL calls `SDL/<id>/<name>`: of the gamepads most like that name, the id-th (or
/// the first), in event number order. Its index in `nodes`.
pub fn pick_evdev_pad(sdl: &SdlDevice, nodes: &[EvdevNode]) -> Option<usize> {
    let pads: Vec<usize> = (0..nodes.len()).filter(|&i| is_gamepad(&nodes[i])).collect();
    if pads.is_empty() {
        return None;
    }
    let best = pads.iter().map(|&i| likeness(&sdl.name, &nodes[i])).max().unwrap();
    let likest: Vec<usize> = pads.into_iter().filter(|&i| likeness(&sdl.name, &nodes[i]) == best).collect();
    let at = if sdl.id >= 0.0 && sdl.id < likest.len() as f64 && sdl.id.fract() == 0.0 { sdl.id as usize } else { 0 };
    Some(likest[at])
}

/// Our SDL controls as Dolphin's evdev backend names them on this node (mirrors SDL's own guess).
pub fn evdev_controls(node: &EvdevNode) -> Controls {
    let sensible_names = !node.keys.contains(&BTN_JOYSTICK);
    let sorted_keys: Vec<u32> = node.keys.iter().copied().collect();
    let button = |code: u32| -> Option<String> {
        if !node.keys.contains(&code) {
            return None;
        }
        match (sensible_names, key_name(code)) {
            (true, Some(name)) => Some(name.to_string()),
            _ => Some(format!("Button {}", sorted_keys.iter().position(|&k| k == code).unwrap())),
        }
    };
    let axes: Vec<u32> = node.abs.iter().copied().filter(|&c| c < ABS_MISC).collect();
    let axis = |code: u32, sign: &str| -> Option<String> {
        if node.abs.contains(&code) && code < ABS_MISC {
            Some(format!("Axis {}{sign}", axes.iter().position(|&a| a == code).unwrap()))
        } else {
            None
        }
    };
    let full_axis = |code: u32, sign: &str| axis(code, sign).map(|half| format!("Full {half}"));
    let first_axis = |codes: &[u32]| codes.iter().copied().find(|c| node.abs.contains(c));

    let mut controls = Controls::default();
    let mut set = |sdl_name: &str, name: Option<String>| {
        if let Some(name) = name {
            controls.set(sdl_name, quoted(&name));
        }
    };

    // Face buttons: SDL's positions. Xbox pads (xpad and the like) send BTN_X / BTN_Y (0x133 / 0x134)
    // for X (west) and Y (north); Sony's and Nintendo's drivers follow the gamepad API's positions.
    let positional = node.vendor == VENDOR_SONY || node.vendor == VENDOR_NINTENDO;
    set("Button S", button(0x130));
    set("Button E", button(0x131));
    set("Button W", button(if positional { 0x134 } else { 0x133 }));
    set("Button N", button(if positional { 0x133 } else { 0x134 }));
    set("Back", button(0x13a));
    set("Start", button(0x13b));
    set("Guide", button(0x13c));
    set("Thumb L", button(0x13d));
    set("Thumb R", button(0x13e));
    set("Shoulder L", button(0x136));
    set("Shoulder R", button(0x137));

    // Triggers: an axis from released to pressed (Dolphin's "Full" input), else a button.
    let triggers = [
        ("Trigger L", first_axis(&[ABS_HAT2Y, ABS_BRAKE, ABS_Z]), 0x138),
        ("Trigger R", first_axis(&[ABS_HAT2X, ABS_GAS, ABS_RZ]), 0x139),
    ];
    for (sdl_name, code, fallback) in triggers {
        set(sdl_name, match code {
            Some(code) => full_axis(code, "+"),
            None => button(fallback),
        });
    }

    // D-pad: four buttons, else the hat's axes (-1 up/left), else xpad's TRIGGER_HAPPY1-4.
    if [0x220, 0x221, 0x222, 0x223].iter().all(|c| node.keys.contains(c)) {
        set("Pad N", button(0x220));
        set("Pad S", button(0x221));
        set("Pad W", button(0x222));
        set("Pad E", button(0x223));
    } else if node.abs.contains(&ABS_HAT0X) && node.abs.contains(&ABS_HAT0Y) {
        set("Pad N", axis(ABS_HAT0Y, "-"));
        set("Pad S", axis(ABS_HAT0Y, "+"));
        set("Pad W", axis(ABS_HAT0X, "-"));
        set("Pad E", axis(ABS_HAT0X, "+"));
    } else if [0x2c0, 0x2c1, 0x2c2, 0x2c3].iter().all(|c| node.keys.contains(c)) {
        set("Pad W", button(0x2c0));
        set("Pad E", button(0x2c1));
        set("Pad N", button(0x2c2));
        set("Pad S", button(0x2c3));
    }

    // Sticks. SDL's (and XInput's) Y+ is up; evdev's is down.
    let has = |c: u32| node.abs.contains(&c);
    let sticks = [
        ("Left", if has(ABS_X) && has(ABS_Y) { Some(ABS_X) } else { None }, ABS_Y),
        (
            "Right",
            if has(ABS_RX) && has(ABS_RY) {
                Some(ABS_RX)
            } else if has(ABS_Z) && has(ABS_RZ) {
                Some(ABS_Z)
            } else {
                None
            },
            if has(ABS_RX) && has(ABS_RY) { ABS_RY } else { ABS_RZ },
        ),
    ];
    for (stick, x, y) in sticks {
        let Some(x) = x else { continue };
        for (sdl_sign, sign) in [("+", "+"), ("-", "-")] {
            set(&format!("{stick} X{sdl_sign}"), axis(x, sign));
            set(&format!("Full {stick} X{sdl_sign}"), full_axis(x, sign));
        }
        for (sdl_sign, sign) in [("+", "-"), ("-", "+")] {
            set(&format!("{stick} Y{sdl_sign}"), axis(y, sign));
            set(&format!("Full {stick} Y{sdl_sign}"), full_axis(y, sign));
        }
    }

    if node.ff.contains(&FF_RUMBLE) {
        set("Motor L", Some("Strong".into()));
        set("Motor R", Some("Weak".into()));
        controls.set("Motor", format!("{} | {}", quoted("Strong"), quoted("Weak")));
    }
    controls
}

// ---- Windows: XInput ----

/// An SDL controller that Windows also reads through XInput: Xbox pads and XInput ones (`/xbox|xinput/i`).
pub fn reads_as_xinput(sdl_name: &str) -> bool {
    let lower: String = sdl_name.chars().map(|c| c.to_ascii_lowercase()).collect();
    lower.contains("xbox") || lower.contains("xinput")
}

/// Our SDL controls under XInput's names: the same but the face buttons.
pub fn xinput_controls() -> Controls {
    let mut controls = Controls::default();
    let same = [
        "Back",
        "Start",
        "Guide",
        "Thumb L",
        "Thumb R",
        "Shoulder L",
        "Shoulder R",
        "Pad N",
        "Pad S",
        "Pad W",
        "Pad E",
        "Trigger L",
        "Trigger R",
        "Motor L",
        "Motor R",
    ];
    for name in same {
        controls.set(name, quoted(name));
    }
    for stick in ["Left X", "Left Y", "Right X", "Right Y"] {
        for sign in ["+", "-"] {
            controls.set(&format!("{stick}{sign}"), quoted(&format!("{stick}{sign}")));
            controls.set(&format!("Full {stick}{sign}"), quoted(&format!("Full {stick}{sign}")));
        }
    }
    controls.set("Button S", quoted("Button A"));
    controls.set("Button E", quoted("Button B"));
    controls.set("Button W", quoted("Button X"));
    controls.set("Button N", quoted("Button Y"));
    controls.set("Motor", format!("{} | {}", quoted("Motor L"), quoted("Motor R")));
    controls
}

// ---- Windows: DirectInput, for a Switch Pro Controller ----

/// SDL's name of a Switch Pro Controller (and the pads that pass for one: 057E:2009).
pub fn is_switch_pro(sdl_name: &str) -> bool {
    let t = js::trim(sdl_name);
    t.len() == "Nintendo Switch Pro Controller".len() && t.eq_ignore_ascii_case("Nintendo Switch Pro Controller")
}

/// Our SDL controls as Dolphin's DirectInput backend names them on a Switch Pro Controller paired
/// by Bluetooth. Windows reads it from the pad's own simple report (0x3F): SDL's own DirectInput
/// mapping of it (SDL_gamepad_db.h, 030000007e0500000920...) gives the buttons (0-3 B A Y X, i.e.
/// south east west north; 4-5 L R; 6-7 ZL ZR, buttons there; 8-9 minus plus; 10-11 the sticks; 12
/// home; 13 capture) and the hat as the D-pad. Its four axes are the sticks: X and Y, then Rx and
/// Ry by Bluetooth (Z and Rz in its USB descriptor), so the right stick is read from either pair,
/// only one of which the pad has. Y+ is down there (SDL's simple-mode reading does not invert it).
/// The simple report's sticks reach about half of their range (SDL starts its own scaling of them at
/// half, and players read it so through Windows), so the sticks are read twice as far.
pub fn dinput_switch_pro_controls() -> Controls {
    let mut controls = Controls::default();
    let buttons = [
        ("Button S", 0),
        ("Button E", 1),
        ("Button W", 2),
        ("Button N", 3),
        ("Shoulder L", 4),
        ("Shoulder R", 5),
        ("Trigger L", 6),
        ("Trigger R", 7),
        ("Back", 8),
        ("Start", 9),
        ("Thumb L", 10),
        ("Thumb R", 11),
        ("Guide", 12),
        ("Misc 1", 13),
    ];
    for (sdl_name, index) in buttons {
        controls.set(sdl_name, quoted(&format!("Button {index}")));
    }
    controls.set("Full Trigger L", quoted("Button 6"));
    controls.set("Full Trigger R", quoted("Button 7"));
    for direction in ["N", "E", "S", "W"] {
        controls.set(&format!("Pad {direction}"), quoted(&format!("Hat 0 {direction}")));
    }
    let far = |axes: &[&str]| {
        let either = axes.iter().map(|a| quoted(a)).collect::<Vec<_>>().join(" | ");
        if axes.len() > 1 {
            format!("({either}) * 2")
        } else {
            format!("{either} * 2")
        }
    };
    // SDL's control, then DirectInput's axes for its + and its - (Y flipped).
    let sticks: [(&str, &[&str], &[&str]); 4] = [
        ("Left X", &["Axis X+"], &["Axis X-"]),
        ("Left Y", &["Axis Y-"], &["Axis Y+"]),
        ("Right X", &["Axis Xr+", "Axis Z+"], &["Axis Xr-", "Axis Z-"]),
        ("Right Y", &["Axis Yr-", "Axis Zr-"], &["Axis Yr+", "Axis Zr+"]),
    ];
    for (sdl_name, plus, minus) in sticks {
        controls.set(&format!("{sdl_name}+"), far(plus));
        controls.set(&format!("{sdl_name}-"), far(minus));
        // A whole axis as one input (released at its middle): not scaled, that would move its middle.
        let full = |axes: &[&str]| axes.iter().map(|a| quoted(&format!("Full {a}"))).collect::<Vec<_>>().join(" | ");
        controls.set(&format!("Full {sdl_name}+"), full(plus));
        controls.set(&format!("Full {sdl_name}-"), full(minus));
    }
    controls
}

// ---- the move ----

/// `process.platform`.
pub fn current_platform() -> &'static str {
    if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "other"
    }
}

/// Where an SDL device is read in a Dolphin without SDL on this system, or `None` when it cannot be
/// moved (another OS, a pad of no known layout, no such pad plugged in). `platform` and `sys_input`
/// default to this system's and /sys/class/input.
pub fn move_sdl_device(device: &str, platform: Option<&str>, sys_input: Option<&Path>) -> Result<Option<MovedDevice>, String> {
    let Some(sdl) = parse_sdl_device(device) else { return Ok(None) };
    let platform: &str = match platform {
        Some(p) => p,
        None => current_platform(),
    };
    let id = js::number_to_string(sdl.id);
    if platform == "win32" {
        if reads_as_xinput(&sdl.name) {
            return Ok(Some(MovedDevice { device: format!("XInput/{id}/Gamepad"), controls: xinput_controls() }));
        }
        if is_switch_pro(&sdl.name) {
            return Ok(Some(MovedDevice {
                device: format!("DInput/{id}/Wireless Gamepad"),
                controls: dinput_switch_pro_controls(),
            }));
        }
        return Ok(None);
    }
    if platform == "linux" {
        let nodes = read_evdev_nodes(sys_input.unwrap_or(Path::new("/sys/class/input")))?;
        let Some(pad) = pick_evdev_pad(&sdl, &nodes) else { return Ok(None) };
        let name = evdev_device_names(&nodes)[pad].clone();
        return Ok(if name.is_empty() { None } else { Some(MovedDevice { device: name, controls: evdev_controls(&nodes[pad]) }) });
    }
    Ok(None)
}

fn is_quoted_whole(control: &str) -> bool {
    control.len() >= 2 && control.starts_with('`') && control.ends_with('`') && !control[1..control.len() - 1].contains('`')
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// One mapping expression with the controls of `from` (the section's device, or named with it as
/// `` `SDL/0/...:Button S` ``) renamed; controls the move has no name for stay as they are.
pub fn move_expression(expression: &str, from: &str, moved: &MovedDevice) -> String {
    let rename = |name: &str| -> Option<String> {
        if let Some(colon) = name.rfind(':').filter(|&c| c > 0) {
            if &name[..colon] != from {
                return None;
            }
            let control = moved.controls.get(&name[colon + 1..])?;
            // A device-qualified name stays one, on the new device.
            return if !control.is_empty() && is_quoted_whole(control) {
                Some(quoted(&format!("{}:{}", moved.device, &control[1..control.len() - 1])))
            } else {
                None
            };
        }
        let control = moved.controls.get(name)?;
        if control.is_empty() {
            None
        } else if is_quoted_whole(control) {
            Some(control.to_string())
        } else {
            Some(format!("({control})"))
        }
    };
    // Quoted names, and bare ones (Dolphin writes `Start` unquoted); not $variables or functions:
    // /`([^`]*)`|(?<![\w$!])([A-Za-z][A-Za-z0-9_]*)(?![\w(])/g
    let chars: Vec<(usize, char)> = expression.char_indices().collect();
    let mut out = String::with_capacity(expression.len());
    let mut i = 0;
    while i < chars.len() {
        let (at, c) = chars[i];
        if c == '`' {
            if let Some(close) = (i + 1..chars.len()).find(|&j| chars[j].1 == '`') {
                let end = chars[close].0 + 1;
                let whole = &expression[at..end];
                let name = &expression[at + 1..chars[close].0];
                out.push_str(&rename(name).unwrap_or_else(|| whole.to_string()));
                i = close + 1;
                continue;
            }
        } else if c.is_ascii_alphabetic() {
            let before_ok = i == 0 || {
                let p = chars[i - 1].1;
                !(is_word(p) || p == '$' || p == '!')
            };
            if before_ok {
                let mut j = i;
                while j < chars.len() && is_word(chars[j].1) {
                    j += 1;
                }
                let after_ok = j == chars.len() || chars[j].1 != '(';
                if after_ok {
                    let end = if j == chars.len() { expression.len() } else { chars[j].0 };
                    let whole = &expression[at..end];
                    out.push_str(&rename(whole).unwrap_or_else(|| whole.to_string()));
                    i = j;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// A mapping section's lines (`Key = value`) moved to the new device: its Device line and its controls.
pub fn move_section_lines(lines: &[String], from: &str, moved: &MovedDevice) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            let Some(at) = line.find('=').filter(|&a| a > 0) else { return line.clone() };
            let key = js::trim(&line[..at]);
            let value = js::trim(&line[at + 1..]);
            if key.to_lowercase() == "device" {
                return if value == from { format!("{key} = {}", moved.device) } else { line.clone() };
            }
            let next = move_expression(value, from, moved);
            if next == value {
                line.clone()
            } else {
                format!("{key} = {next}")
            }
        })
        .collect()
}
