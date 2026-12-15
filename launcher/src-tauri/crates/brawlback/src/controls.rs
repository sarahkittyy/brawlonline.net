//! The player's own controls in Brawlback's Dolphin: the same controller, the same mapping and the
//! same name tag as in our game (docs/design/brawlback-crossplay.md §11).
//!
//! Our game plays whichever controller the player presses with; Brawlback's Dolphin reads port 1 and
//! nothing else (tried: a controller on port 2 alone moves nothing). And our Dolphin takes a port
//! with no setting for the GameCube controller adapter, where Dolphin's own default is a standard
//! controller on port 1 and nothing on the others. So nothing is left to either Dolphin's defaults:
//! the controller the player last picked a character with on our online CSS becomes Brawlback's
//! port 1 (or its Wii Remote 1), with its device and its mapping, before each match.
//!
//! The in-game controls (tap jump, the buttons' actions) are the name tag's, as in our game: the
//! tag of the player's last lock-in travels with the search as Brawlback's "controller tag".
//!
//! The port of `controls.ts`.

use std::path::PathBuf;

use ppo_common::node_fs::mtime_ms;
use ppo_common::node_path::join;
use ppo_dolphin_install::brawl_save::{nand_root_for, BRAWL_SAVE_DIR};
use ppo_dolphin_mods::controllers::{default_controller_kind, read_dolphin_controllers};
use ppo_dolphin_mods::types::ModsController;
use ppo_settings::js_json;
use serde::Serialize;

use crate::ini_text::{read_ini_section, read_ini_value, set_ini_section};
use crate::jsv;
use crate::sdl_mapping::{brawlback_reads_sdl, is_switch_pro, move_sdl_device, move_section_lines, parse_sdl_device};

/// `BrawlbackControllerType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ControllerType {
    Gamecube,
    Wiimote,
}

impl ControllerType {
    pub fn as_str(self) -> &'static str {
        match self {
            ControllerType::Gamecube => "gamecube",
            ControllerType::Wiimote => "wiimote",
        }
    }
}

/// A controller of our Dolphin's Controllers settings: GameCube port or Wii Remote `index` + 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct OurPad {
    pub kind: ControllerType,
    pub index: i64,
}

/// Brawlback's "controller tag": a name tag and its controls, or two empty strings for none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControllerTag {
    pub controller_tag: String,
    pub controller_profile: String,
}

pub fn no_tag() -> ControllerTag {
    ControllerTag { controller_tag: String::new(), controller_profile: String::new() }
}

/// Our Dolphin's default for a GameCube port with no setting (MainSettings.cpp): the adapter.
const OUR_SI_DEFAULT: &str = "12";
const SI_NONE: &str = "0";
const SI_STANDARD: &str = "6";
const SI_ADAPTER: &str = "12";

/// `fs.promises.readFile(file, "utf8").catch(() => "")`.
async fn read_text(file: &str) -> String {
    tokio::fs::read(file).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

async fn stat_mtime(file: &str) -> Option<f64> {
    tokio::fs::metadata(file).await.ok().map(|m| mtime_ms(&m))
}

/// The controller the player last picked a character with on our online CSS: our Dolphin keeps each
/// controller's pick in `Online/css-picks/<n>.ini` (1-4 the GameCube ports, 5-8 the Wii Remotes), so
/// the file written last names it. `None` before the first pick.
pub async fn last_pad(our_user: &str) -> Option<OurPad> {
    let folder = join(&[our_user, "Online", "css-picks"]);
    let mut newest: Option<(i64, f64)> = None;
    for pad in 1..=8i64 {
        if let Some(mtime) = stat_mtime(&join(&[&folder, &format!("{pad}.ini")])).await {
            if newest.is_none_or(|(_, m)| mtime > m) {
                newest = Some((pad, mtime));
            }
        }
    }
    let (pad, _) = newest?;
    Some(if pad <= 4 {
        OurPad { kind: ControllerType::Gamecube, index: pad - 1 }
    } else {
        OurPad { kind: ControllerType::Wiimote, index: pad - 5 }
    })
}

/// The controller to play a Brawlback match with: the last one played online when it is still set
/// up (and of the `kind` the match was made with), else the first of its kind set up, else port 1.
pub async fn our_pad(our_user: &str, kind: Option<ControllerType>) -> OurPad {
    let last = last_pad(our_user).await;
    let set_up = read_dolphin_controllers(our_user).await;
    let wanted = kind.or(last.map(|l| l.kind)).unwrap_or(if default_controller_kind(&set_up) == ModsController::Wiimote {
        ControllerType::Wiimote
    } else {
        ControllerType::Gamecube
    });
    let of_kind = if wanted == ControllerType::Gamecube { &set_up.gc } else { &set_up.wiimote };
    if let Some(last) = last {
        if last.kind == wanted && of_kind.iter().any(|c| c.index as i64 == last.index + 1) {
            return last;
        }
    }
    OurPad { kind: wanted, index: of_kind.first().map(|c| c.index as i64).unwrap_or(1) - 1 }
}

// ---- the name tag ----

/// Brawl NTSC-U's autosv0.bin (P+'s too): its size, and where its name tags are.
const SAVE_SIZE: usize = 0xc680;
const TAGS_AT: usize = 0x3dd8;
const TAG_SIZE: usize = 0x124;
const TAG_COUNT: usize = 120;
const TAG_CHARS: usize = 5;
const TAG_RUMBLE: usize = 0x0c;
/// The GameCube (12), Wii Remote (8), Nunchuk (12) and Classic Controller (13) layouts.
const TAG_LAYOUTS: usize = 0x14;
const TAG_LAYOUTS_SIZE: usize = 45;

/// What Brawlback takes for a tag's name: Brawl's own name keyboard and the narrow letters its
/// Dolphin widens (its client's normalizeBrawlTag).
const TAG_REPERTOIRE: &str = concat!(
    "　＠（）＾：；ＡＢＣＤＥＦＧＨＩＪＫＬＭＮＯＰＱＲＳＴＵＶＷＸＹＺ",
    "ａｂｃｄｅｆｇｈｉｊｋｌｍｎｏｐｑｒｓｔｕｖｗｘｙｚ！？＆％＄・，．／～",
    "１２３４５６７８９－＋×＝０",
    "ÀÁÂÄàáâäÇçÈÉÊËèéêëÌÍÎÏìíîïÒÓÔÖŒòóôöœÑñßÞþÙÚÛÜùúûü",
    "¡¿￡€＿′°＃↑↓→←",
    "あいうえおぁぃぅぇぉかきくけこさしすせそたちつてとっなにぬねのはひふへほ",
    "まみむめもやゆよゃゅょらりるれろわをんゎー、。",
    "がぎぐげござじずぜぞだぢづでどばびぶべぼぱぴぷぺぽ",
    "アイウエオァィゥェォカキクケコサシスセソタチツテトッナニヌネノハヒフヘホ",
    "マミムメモヤユヨャュョラリルレロワヲンヮ",
    "ガギグゲゴザジズゼゾダヂヅデドバビブベボパピプペポヴ",
    " !#$%&'()+,-./0123456789:;=?@ABCDEFGHIJKLMNOPQRSTUVWXYZ^_abcdefghijklmnopqrstuvwxyz~·£",
);

/// Brawl's default layout (Brawlback's client: BRAWL_DEFAULT_LAYOUT).
const DEFAULT_LAYOUT: [u8; 45] = [
    0x03, 0x03, 0x04, 0x0a, 0x0b, 0x0c, 0x00, 0x01, 0x05, 0x02, 0x02, 0x80, 0x01, 0x00, 0x05, 0x09, 0x03, 0x04, 0x02,
    0x04, 0x0a, 0x0c, 0x0b, 0x00, 0x01, 0x04, 0x03, 0x02, 0x02, 0x04, 0x03, 0x40, 0x03, 0x03, 0x04, 0x04, 0x0a, 0x0b,
    0x0c, 0x00, 0x01, 0x05, 0x02, 0x02, 0x80,
];

/// The bits each flag byte of a layout may have in Brawlback's Dolphin (its profile check in
/// Dolphin.exe v1.0.0, RVA 0x397890): GameCube 0xF0 (tap jump 0x80, P+'s "controls set" 0x70),
/// Nunchuk 0xC3, Classic Controller 0x80. Every other byte is an action, at most 0x0E ("none").
fn layout_flag_bits(i: usize) -> Option<u8> {
    match i {
        11 => Some(0xf0),
        31 => Some(0xc3),
        44 => Some(0x80),
        _ => None,
    }
}

/// A save's layout as Brawlback's Dolphin takes one. Real tags have other bits in the flag bytes
/// (bug #426: GameCube flags 0x01, in Sarah's own tags too), and Brawlback's Dolphin refuses the
/// whole match for one ("The matchmaking ticket contains an invalid controller profile"). The game
/// reads none of those bits, and our game drops them too when it applies a tag (online_match.cpp
/// layoutByte, an action out of range = the default's): the controls stay the player's.
pub fn brawlback_layout(layout: &[u8]) -> Vec<u8> {
    layout
        .iter()
        .enumerate()
        .map(|(i, &value)| match layout_flag_bits(i) {
            Some(flags) => value & flags,
            // (`DEFAULT_LAYOUT[i]` past its 45 bytes is undefined, which Buffer.from makes 0.)
            None if value <= 0x0e => value,
            None => DEFAULT_LAYOUT.get(i).copied().unwrap_or(0),
        })
        .collect()
}

/// A tag's name as the save has it (UTF-16, big-endian, up to five characters).
fn tag_name(save: &[u8], at: usize) -> String {
    let mut units = Vec::new();
    for i in 0..TAG_CHARS {
        let unit = u16::from_be_bytes([save[at + i * 2], save[at + i * 2 + 1]]);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    String::from_utf16_lossy(&units)
}

/// The tag of that name in a Brawl save's autosv0.bin as Brawlback carries one: the name, and its
/// rumble byte and four controller layouts in hex (Brawlback's client: controllerTagSessionFields).
/// `None` when the save has no such tag, or is no save of this layout.
pub fn tag_from_save(save: &[u8], name: &str) -> Option<ControllerTag> {
    if save.len() != SAVE_SIZE || name.is_empty() {
        return None;
    }
    for i in 0..TAG_COUNT {
        let at = TAGS_AT + i * TAG_SIZE;
        if at + TAG_LAYOUTS + TAG_LAYOUTS_SIZE > save.len() {
            break;
        }
        if tag_name(save, at) != name {
            continue;
        }
        let sent: String = name.chars().filter(|c| TAG_REPERTOIRE.contains(*c)).collect();
        if sent.is_empty() {
            return None;
        }
        let mut profile = vec![if save[at + TAG_RUMBLE] != 0 { 1u8 } else { 0 }];
        profile.extend(brawlback_layout(&save[at + TAG_LAYOUTS..at + TAG_LAYOUTS + TAG_LAYOUTS_SIZE]));
        return Some(ControllerTag { controller_tag: sent, controller_profile: hex::encode(profile) });
    }
    None
}

/// The name tag the player last locked in with in our game (our Dolphin keeps its name in
/// `Online/last-tag.json`), with its controls from the Brawl save of the netplay NAND. None when the
/// player plays without a tag. An error when a copy of the save is there but cannot be read (the
/// original's rejection).
pub async fn our_tag(our_user: &str) -> Result<ControllerTag, std::io::Error> {
    let mut name = String::new();
    if let Ok(bytes) = tokio::fs::read(join(&[our_user, "Online", "last-tag.json"])).await {
        if let Ok(kept) = js_json::parse(&String::from_utf8_lossy(&bytes)) {
            // (`null.tag` throws, caught: no tag.)
            if let Some(tag) = jsv::as_string(jsv::get(&kept, "tag")) {
                name = tag.to_string();
            }
        }
    }
    if name.is_empty() {
        return Ok(no_tag());
    }
    let dolphin = read_text(&join(&[our_user, "Config", "Dolphin.ini"])).await;
    let nand = nand_root_for(our_user, read_ini_value(&dolphin, "General", "NANDRootPath").as_deref());
    let mut parts: Vec<&str> = vec![&nand];
    parts.extend(BRAWL_SAVE_DIR);
    let save = join(&parts);
    // The game writes its two copies in turn: the newer one first.
    let mut copies: Vec<(String, f64)> = Vec::new();
    for file in ["autosv0.bin", "autosv1.bin"] {
        let path = join(&[&save, file]);
        if let Some(mtime) = stat_mtime(&path).await {
            copies.push((path, mtime));
        }
    }
    copies.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    for (file, _) in copies {
        if let Some(tag) = tag_from_save(&tokio::fs::read(&file).await?, &name) {
            return Ok(tag);
        }
    }
    Ok(no_tag())
}

// ---- the controller and its mapping ----

/// `[Section] Key = value` in the original's object order.
pub type IniChanges = Vec<(String, Vec<(String, String)>)>;

#[derive(Debug, Clone, PartialEq)]
pub struct CarriedControls {
    pub pad: OurPad,
    /// `[Section] Key = value` for Brawlback's Dolphin.ini.
    pub ini: IniChanges,
    /// One line for the log.
    pub summary: String,
}

impl CarriedControls {
    /// `ini[section]` as pairs.
    pub fn section(&self, name: &str) -> Option<&Vec<(String, String)>> {
        self.ini.iter().find(|(s, _)| s == name).map(|(_, keys)| keys)
    }
}

/// Where Brawlback's Dolphin is, for what it can read (sdl_mapping.rs).
#[derive(Debug, Clone, Default)]
pub struct CarryOptions {
    /// The installed Brawlback release (its tag).
    pub release: Option<String>,
    /// Tests: another system, and a stand-in for /sys/class/input.
    pub platform: Option<String>,
    pub sys_input: Option<PathBuf>,
}

/// Copies the player's controller set-up from our Dolphin's User folder into Brawlback's: the
/// mapping files, and the player's controller (`our_pad`) as port 1 or Wii Remote 1. Returns what its
/// Dolphin.ini gets; every port is written, set here or not. A controller our Dolphin reads through
/// SDL moves to a backend Brawlback's Dolphin has when it has no SDL (bug #502, sdl_mapping.rs).
/// An error is the original's rejection (a folder or file that cannot be written, a sysfs bitmap that
/// is not hex).
pub async fn carry_over_controls(
    our_user: &str,
    their_user: &str,
    kind: Option<ControllerType>,
    opts: &CarryOptions,
) -> Result<CarriedControls, std::io::Error> {
    let our_config = join(&[our_user, "Config"]);
    let their_config = join(&[their_user, "Config"]);
    tokio::fs::create_dir_all(&their_config).await?;
    let pad = our_pad(our_user, kind).await;
    let dolphin = read_text(&join(&[&our_config, "Dolphin.ini"])).await;

    let put = |name: &'static str, contents: String| {
        let file = join(&[&their_config, name]);
        async move {
            if contents.is_empty() {
                // Ours has none: Dolphin's own defaults there too, not what an earlier match left.
                // (`rm(file, { force: true })`: libuv's calls, ppo-common's `node_fs::rm`; Node's error text)
                let options = ppo_common::node_fs::RmOptions { force: true, ..Default::default() };
                ppo_common::node_fs::rm(&file, options).await.map_err(|e| std::io::Error::other(e.message))
            } else {
                tokio::fs::write(&file, contents).await
            }
        }
    };
    let mut gc_pads = read_text(&join(&[&our_config, "GCPadNew.ini"])).await;
    if pad.kind == ControllerType::Gamecube && pad.index > 0 {
        let body = read_ini_section(&gc_pads, &format!("GCPad{}", pad.index + 1));
        gc_pads = set_ini_section(&gc_pads, "GCPad1", body.as_deref());
    }
    let mut wiimotes = read_text(&join(&[&our_config, "WiimoteNew.ini"])).await;
    if pad.kind == ControllerType::Wiimote && pad.index > 0 {
        let body = read_ini_section(&wiimotes, &format!("Wiimote{}", pad.index + 1));
        wiimotes = set_ini_section(&wiimotes, "Wiimote1", body.as_deref());
    }

    // The player's controller read through SDL, where Brawlback's Dolphin has none: a standard
    // controller's port 1 or an emulated Wii Remote 1 (the adapter and real Wii Remotes map nothing).
    let mut sdl_note = String::new();
    let mapped = if pad.kind == ControllerType::Gamecube {
        read_ini_value(&dolphin, "Core", &format!("SIDevice{}", pad.index)).unwrap_or_else(|| OUR_SI_DEFAULT.into())
            == SI_STANDARD
    } else {
        read_ini_value(&wiimotes, "Wiimote1", "Source").as_deref() != Some("2")
    };
    if mapped && !brawlback_reads_sdl(opts.release.as_deref()) {
        let section = if pad.kind == ControllerType::Gamecube { "GCPad1" } else { "Wiimote1" };
        let file = if pad.kind == ControllerType::Gamecube { gc_pads.clone() } else { wiimotes.clone() };
        let device = read_ini_value(&file, section, "Device").unwrap_or_default();
        if device.starts_with("SDL/") {
            let moved = move_sdl_device(&device, opts.platform.as_deref(), opts.sys_input.as_deref())
                .map_err(std::io::Error::other)?;
            if let Some(moved) = moved {
                let lines = move_section_lines(&read_ini_section(&file, section).unwrap_or_default(), &device, &moved);
                if pad.kind == ControllerType::Gamecube {
                    gc_pads = set_ini_section(&gc_pads, section, Some(&lines));
                } else {
                    wiimotes = set_ini_section(&wiimotes, section, Some(&lines));
                }
                sdl_note = format!(" (moved from {device}: Brawlback's Dolphin has no SDL)");
            } else {
                sdl_note = ": Brawlback's Dolphin has no SDL and this controller is not one it reads another way".into();
            }
        }
    }
    put("GCPadNew.ini", gc_pads.clone()).await?;
    put("WiimoteNew.ini", wiimotes.clone()).await?;

    // The GameCube port that becomes port 1: the player's, or our port 1 beside a Wii Remote.
    let port = if pad.kind == ControllerType::Gamecube { pad.index } else { 0 };
    let si = read_ini_value(&dolphin, "Core", &format!("SIDevice{port}")).unwrap_or_else(|| OUR_SI_DEFAULT.into());
    let mut ini: IniChanges = vec![(
        "Core".into(),
        vec![
            ("SIDevice0".into(), si.clone()),
            ("SIDevice1".into(), SI_NONE.into()),
            ("SIDevice2".into(), SI_NONE.into()),
            ("SIDevice3".into(), SI_NONE.into()),
            (
                "AdapterRumble0".into(),
                read_ini_value(&dolphin, "Core", &format!("AdapterRumble{port}")).unwrap_or_else(|| "True".into()),
            ),
        ],
    )];
    // What else of Dolphin.ini reaches a controller, where ours has it set.
    let also = [
        ("Core", "WiimoteContinuousScanning"),
        ("Core", "WiimoteEnableSpeaker"),
        ("Core", "WiimoteControllerInterface"),
        ("Input", "BackgroundInput"),
        ("BluetoothPassthrough", "Enabled"),
        ("BluetoothPassthrough", "VID"),
        ("BluetoothPassthrough", "PID"),
        ("BluetoothPassthrough", "LinkKeys"),
    ];
    for (section, key) in also {
        if let Some(value) = read_ini_value(&dolphin, section, key) {
            match ini.iter_mut().find(|(s, _)| s == section) {
                Some((_, keys)) => keys.push((key.into(), value)),
                None => ini.push((section.into(), vec![(key.into(), value)])),
            }
        }
    }

    let summary = if pad.kind == ControllerType::Wiimote {
        let source = read_ini_value(&wiimotes, "Wiimote1", "Source");
        let device = if source.as_deref() == Some("2") {
            "a real one".to_string()
        } else {
            read_ini_value(&wiimotes, "Wiimote1", "Device").unwrap_or_else(|| "no device".into())
        };
        format!("Wii Remote {} ({device}) as Brawlback's Wii Remote 1", pad.index + 1)
    } else if si == SI_ADAPTER {
        format!("GameCube port {} (the adapter) as Brawlback's port 1", port + 1)
            + if port > 0 { ": its Dolphin reads the adapter's port 1 only, the controller has to be plugged in there" } else { "" }
    } else if si == SI_STANDARD {
        format!(
            "GameCube port {} ({}) as Brawlback's port 1",
            port + 1,
            read_ini_value(&gc_pads, "GCPad1", "Device").unwrap_or_else(|| "no device".into())
        )
    } else {
        format!("GameCube port {} has no controller (SIDevice {si})", port + 1)
    };
    Ok(CarriedControls { pad, ini, summary: summary + &sdl_note })
}

/// Whether our game has to be let close by itself, not ended, for the player's controller to work in
/// Brawlback's Dolphin: a Switch Pro Controller our Dolphin reads through SDL, where Brawlback's
/// Dolphin has no SDL and reads it through DirectInput (bug report #508). SDL switches the pad to its
/// full reports, and back to the simple ones Windows reads only when it lets the pad go; a Dolphin
/// that is ended keeps the pad on full reports, and DirectInput reads nothing from it until it is
/// paired again. `platform` defaults to this system's.
pub async fn pad_needs_our_game_to_let_go(
    our_user: &str,
    kind: Option<ControllerType>,
    release: Option<&str>,
    platform: Option<&str>,
) -> bool {
    let platform = platform.unwrap_or(crate::sdl_mapping::current_platform());
    if platform != "win32" || brawlback_reads_sdl(release) {
        return false;
    }
    let pad = our_pad(our_user, kind).await;
    let config = join(&[our_user, "Config"]);
    let device = if pad.kind == ControllerType::Gamecube {
        let dolphin = read_text(&join(&[&config, "Dolphin.ini"])).await;
        if read_ini_value(&dolphin, "Core", &format!("SIDevice{}", pad.index)).unwrap_or_else(|| OUR_SI_DEFAULT.into())
            != SI_STANDARD
        {
            return false;
        }
        read_ini_value(&read_text(&join(&[&config, "GCPadNew.ini"])).await, &format!("GCPad{}", pad.index + 1), "Device")
    } else {
        let wiimotes = read_text(&join(&[&config, "WiimoteNew.ini"])).await;
        let section = format!("Wiimote{}", pad.index + 1);
        if read_ini_value(&wiimotes, &section, "Source").as_deref() == Some("2") {
            None
        } else {
            read_ini_value(&wiimotes, &section, "Device")
        }
    };
    parse_sdl_device(device.as_deref().unwrap_or("")).is_some_and(|sdl| is_switch_pro(&sdl.name))
}

/// Whether Brawlback's Dolphin may only start once our game is gone: when the player's controller is
/// one that a single program holds at a time. The GameCube adapter is (both Dolphins find it by USB
/// hotplug, and one that finds it taken does not look again), and so is a real Wii Remote. A
/// controller Dolphin reads through XInput, SDL or DirectInput, or the keyboard, is shared: then
/// Brawlback's Dolphin starts while ours is still closing (docs/design/brawlback-crossplay.md §12).
pub async fn controller_is_held_by_our_game(our_user: &str, kind: Option<ControllerType>) -> bool {
    let pad = our_pad(our_user, kind).await;
    let config = join(&[our_user, "Config"]);
    let dolphin = read_text(&join(&[&config, "Dolphin.ini"])).await;
    if pad.kind == ControllerType::Gamecube {
        return read_ini_value(&dolphin, "Core", &format!("SIDevice{}", pad.index)).unwrap_or_else(|| OUR_SI_DEFAULT.into())
            == SI_ADAPTER;
    }
    if read_ini_value(&dolphin, "BluetoothPassthrough", "Enabled").unwrap_or_default().to_lowercase() == "true" {
        return true;
    }
    let wiimotes = read_text(&join(&[&config, "WiimoteNew.ini"])).await;
    read_ini_value(&wiimotes, &format!("Wiimote{}", pad.index + 1), "Source").as_deref() == Some("2")
}
