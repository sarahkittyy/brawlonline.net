//! SDL's controller mapping carried to Brawlback's Dolphin (sdl_mapping.rs), case by case.
use std::collections::BTreeSet;
use std::path::Path;

use ppo_brawlback::sdl_mapping::*;

/// Bit numbers as sysfs prints a capability bitmap.
fn bitmap(bits: &[u32]) -> String {
    if bits.is_empty() {
        return "0".into();
    }
    let mut words = vec![0u64; (*bits.iter().max().unwrap() / 64) as usize + 1];
    for &bit in bits {
        words[(bit / 64) as usize] |= 1u64 << (bit % 64);
    }
    words.iter().rev().map(|w| format!("{w:x}")).collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Default)]
struct FakeNode {
    name: &'static str,
    vendor: u32,
    uniq: &'static str,
    phys: Option<&'static str>,
    keys: Vec<u32>,
    abs: Vec<u32>,
    ff: Vec<u32>,
    props: Vec<u32>,
}

fn fake_sysfs(root: &Path, nodes: &[(u32, FakeNode)]) {
    for (event, node) in nodes {
        let device = root.join(format!("event{event}")).join("device");
        std::fs::create_dir_all(device.join("capabilities")).unwrap();
        std::fs::create_dir_all(device.join("id")).unwrap();
        let write = |file: &str, text: &str| std::fs::write(device.join(file), format!("{text}\n")).unwrap();
        write("name", node.name);
        write("uniq", node.uniq);
        write("phys", &node.phys.map(String::from).unwrap_or(format!("usb-0000:00:14.0-{event}/input0")));
        write("id/vendor", &format!("{:04x}", node.vendor));
        write("capabilities/key", &bitmap(&node.keys));
        write("capabilities/abs", &bitmap(&node.abs));
        write("capabilities/ff", &bitmap(&node.ff));
        write("properties", &bitmap(&node.props));
    }
    // Not evdev nodes: skipped.
    std::fs::create_dir_all(root.join("input7")).unwrap();
    std::fs::create_dir_all(root.join("js0")).unwrap();
}

/// xpad's Xbox Series X|S pad (USB): its keys incl. KEY_RECORD (Share), two sticks, triggers Z/RZ and the hat.
fn xpad_series() -> FakeNode {
    FakeNode {
        name: "Microsoft Xbox Series S|X Controller",
        vendor: 0x045e,
        keys: vec![0xa7, 0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e],
        abs: vec![0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x10, 0x11],
        ff: vec![0x50, 0x51, 0x58, 0x59, 0x5a, 0x5b, 0x5c, 0x60],
        ..Default::default()
    }
}
fn keyboard() -> FakeNode {
    FakeNode { name: "AT Translated Set 2 keyboard", keys: (1..=120).collect(), ..Default::default() }
}
fn mouse() -> FakeNode {
    FakeNode { name: "Logitech USB Optical Mouse", keys: vec![0x110, 0x111, 0x112], ..Default::default() }
}

fn lines(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// Bug report #502's port 1 (Linux, Xbox Series X pad through SDL), as written by our Dolphin.
const REPORT_502: [&str; 24] = [
    "Device = SDL/0/Xbox Series X Controller",
    "Buttons/A = `Button S`",
    "Buttons/B = `Button E`",
    "Buttons/X = `Button W`",
    "Buttons/Y = `Button N`",
    "Buttons/Z = `Shoulder R`",
    "Buttons/Start = Start",
    "Main Stick/Up = `Left Y+`",
    "Main Stick/Down = `Left Y-`",
    "Main Stick/Left = `Left X-`",
    "Main Stick/Right = `Left X+`",
    "Main Stick/Modifier = `Shift`",
    "Main Stick/Calibration = 100.00 101.96 105.98 103.79",
    "C-Stick/Up = `Right Y+`",
    "C-Stick/Down = `Right Y-`",
    "C-Stick/Left = `Right X-`",
    "C-Stick/Right = `Right X+`",
    "Triggers/L = `Trigger R`",
    "Triggers/R = `Trigger L`",
    "D-Pad/Up = `Pad N`",
    "D-Pad/Down = `Pad S`",
    "D-Pad/Left = `Pad W`",
    "D-Pad/Right = `Pad E`",
    "Main Stick/Dead Zone = 10.",
];

fn linux(device: &str, sys: &Path) -> Option<MovedDevice> {
    move_sdl_device(device, Some("linux"), Some(sys)).unwrap()
}
fn win(device: &str) -> Option<MovedDevice> {
    move_sdl_device(device, Some("win32"), None).unwrap()
}

#[test]
fn applies_to_brawlback_v1_0_0_to_v1_0_2_only_no_sdl_before_brawlback_dolphin_e4f25d9() {
    for release in ["v1.0.0", "v1.0.1", "v1.0.2", "1.0.2"] {
        assert!(!brawlback_reads_sdl(Some(release)));
    }
    for release in [Some("v1.0.3"), Some("v1.1.0"), Some("v2.0.0"), None] {
        assert!(brawlback_reads_sdl(release));
    }
}

#[test]
fn reads_sysfs_capability_bitmaps_64_bit_words_the_highest_first() {
    // xpad's Xbox 360 pad, as /sys/class/input/input*/capabilities/key prints it.
    assert_eq!(
        parse_bitmap("7cdb000000000000 0 0 0 0").unwrap().into_iter().collect::<Vec<_>>(),
        vec![0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e]
    );
    assert_eq!(parse_bitmap("3003f").unwrap().into_iter().collect::<Vec<_>>(), vec![0, 1, 2, 3, 4, 5, 16, 17]);
    assert_eq!(parse_bitmap("0").unwrap().len(), 0);
    assert_eq!(parse_bitmap("").unwrap().len(), 0);
}

#[test]
fn moves_the_report_s_xbox_series_x_mapping_to_evdev_the_pad_its_dolphin_listed_every_control() {
    let dir = tempfile::tempdir().unwrap();
    let sys = dir.path().join("input");
    fake_sysfs(&sys, &[(2, keyboard()), (5, mouse()), (11, xpad_series())]);
    let moved = linux("SDL/0/Xbox Series X Controller", &sys).unwrap();
    assert_eq!(moved.device, "evdev/0/Microsoft Xbox Series S|X Controller");
    assert_eq!(
        move_section_lines(&lines(&REPORT_502), "SDL/0/Xbox Series X Controller", &moved),
        lines(&[
            "Device = evdev/0/Microsoft Xbox Series S|X Controller",
            "Buttons/A = `SOUTH`",
            "Buttons/B = `EAST`",
            // xpad sends X (west) as BTN_X = BTN_NORTH, Y (north) as BTN_Y = BTN_WEST, as SDL reads them.
            "Buttons/X = `NORTH`",
            "Buttons/Y = `WEST`",
            "Buttons/Z = `TR`",
            "Buttons/Start = `START`",
            // Axes count up over the node's axes: X Y Z RX RY RZ HAT0X HAT0Y. evdev's Y is down.
            "Main Stick/Up = `Axis 1-`",
            "Main Stick/Down = `Axis 1+`",
            "Main Stick/Left = `Axis 0-`",
            "Main Stick/Right = `Axis 0+`",
            "Main Stick/Modifier = `Shift`",
            "Main Stick/Calibration = 100.00 101.96 105.98 103.79",
            "C-Stick/Up = `Axis 4-`",
            "C-Stick/Down = `Axis 4+`",
            "C-Stick/Left = `Axis 3-`",
            "C-Stick/Right = `Axis 3+`",
            // Triggers released to pressed: Dolphin's full-surface input of the axis.
            "Triggers/L = `Full Axis 5+`",
            "Triggers/R = `Full Axis 2+`",
            "D-Pad/Up = `Axis 7-`",
            "D-Pad/Down = `Axis 7+`",
            "D-Pad/Left = `Axis 6-`",
            "D-Pad/Right = `Axis 6+`",
            "Main Stick/Dead Zone = 10.",
        ])
    );
}

#[test]
fn no_gamepad_plugged_in_or_one_of_no_known_layout_nothing_is_moved() {
    let dir = tempfile::tempdir().unwrap();
    let sys = dir.path().join("input");
    fake_sysfs(
        &sys,
        &[
            (2, keyboard()),
            // A generic HID joystick: BTN_JOYSTICK codes, mapped by SDL from its database.
            (9, FakeNode { name: "DragonRise Inc. Generic USB Joystick", keys: vec![0x120, 0x121, 0x122, 0x123], abs: vec![0, 1], ..Default::default() }),
        ],
    );
    assert_eq!(linux("SDL/0/Generic USB Joystick", &sys), None);
    assert_eq!(linux("SDL/0/Xbox Series X Controller", &dir.path().join("none")), None);
    // Not SDL, or macOS (no crossplay there).
    assert_eq!(linux("evdev/0/Microsoft X-Box 360 pad", &sys), None);
    assert_eq!(move_sdl_device("SDL/0/Xbox Series X Controller", Some("darwin"), None).unwrap(), None);
}

#[test]
fn playstation_and_nintendo_pads_the_gamepad_api_s_positions_their_nodes_are_one_device() {
    let dir = tempfile::tempdir().unwrap();
    let sys = dir.path().join("input");
    let ds = FakeNode { vendor: 0x054c, uniq: "a0:ab:51:00:00:01", phys: Some("usb-0000:00:14.0-2/input3"), ..Default::default() };
    fake_sysfs(
        &sys,
        &[
            (20, FakeNode { name: "Sony Interactive Entertainment Wireless Controller Touchpad", keys: vec![0x110, 0x145, 0x14a], abs: vec![0, 1, 0x2f, 0x35, 0x36, 0x39], props: vec![0x00, 0x02], ..ds.clone() }),
            (21, FakeNode { name: "Sony Interactive Entertainment Wireless Controller Motion Sensors", abs: vec![0, 1, 2, 3, 4, 5], props: vec![0x06], ..ds.clone() }),
            (22, FakeNode {
                name: "Sony Interactive Entertainment Wireless Controller",
                keys: vec![0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x138, 0x139, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e],
                abs: vec![0, 1, 2, 3, 4, 5, 0x10, 0x11],
                ff: vec![0x50],
                ..ds.clone()
            }),
        ],
    );
    let moved = linux("SDL/0/PS4 Controller", &sys).unwrap();
    // Named after the alphabetically first of its nodes, as Dolphin's evdev backend does.
    assert_eq!(moved.device, "evdev/0/Sony Interactive Entertainment Wireless Controller");
    assert_eq!(moved.controls.get("Button W"), Some("`WEST`"));
    assert_eq!(moved.controls.get("Button N"), Some("`NORTH`"));
    // The analog triggers win over their buttons; rumble is evdev's Strong and Weak.
    assert_eq!(moved.controls.get("Trigger L"), Some("`Full Axis 2+`"));
    assert_eq!(move_expression("`Motor`", "SDL/0/PS4 Controller", &moved), "(`Strong` | `Weak`)");
}

fn node(event: f64, name: &str, vendor: u32, keys: &[u32], abs: &[u32]) -> EvdevNode {
    EvdevNode {
        event,
        name: name.into(),
        uniq: String::new(),
        phys: String::new(),
        vendor: vendor as f64,
        keys: keys.iter().copied().collect(),
        abs: abs.iter().copied().collect(),
        ff: BTreeSet::new(),
        props: BTreeSet::new(),
    }
}

#[test]
fn a_pad_of_d_pad_buttons_and_button_triggers_and_one_of_btn_joystick_codes_by_number() {
    let pro = evdev_controls(&node(
        0.0,
        "pad",
        0x057e,
        &[0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x138, 0x139, 0x13a, 0x13b, 0x13c, 0x220, 0x221, 0x222, 0x223],
        &[0, 1, 3, 4],
    ));
    assert_eq!(pro.get("Trigger L"), Some("`TL2`"));
    assert_eq!(pro.get("Pad W"), Some("`DPAD_LEFT`"));
    assert_eq!(pro.get("Right Y+"), Some("`Axis 3-`"));
    let joystick_too = evdev_controls(&node(0.0, "pad", 0x057e, &[0x120, 0x130, 0x131], &[0, 1]));
    assert_eq!(joystick_too.get("Button S"), Some("`Button 1`"));
}

#[test]
fn picks_the_pad_most_like_sdl_s_name_then_by_sdl_s_number_among_alike_ones() {
    let pads = vec![
        node(3.0, "Nintendo Co., Ltd. Pro Controller", 0x057e, &[0x130], &[0, 1]),
        node(4.0, "Microsoft X-Box 360 pad", 0x045e, &[0x130], &[0, 1]),
        node(6.0, "Microsoft X-Box 360 pad", 0x045e, &[0x130], &[0, 1]),
    ];
    let event = |id: f64, name: &str| pads[pick_evdev_pad(&SdlDevice { id, name: name.into() }, &pads).unwrap()].event;
    assert_eq!(event(0.0, "Nintendo Switch Pro Controller"), 3.0);
    assert_eq!(event(0.0, "Xbox 360 Controller"), 4.0);
    assert_eq!(event(1.0, "Xbox 360 Controller"), 6.0);
    assert_eq!(
        evdev_device_names(&pads),
        vec!["evdev/0/Nintendo Co., Ltd. Pro Controller", "evdev/0/Microsoft X-Box 360 pad", "evdev/1/Microsoft X-Box 360 pad"]
    );
}

#[test]
fn windows_an_xbox_or_xinput_pad_becomes_xinput_s_other_pads_stay() {
    let moved = win("SDL/0/Xbox One Controller").unwrap();
    assert_eq!(moved.device, "XInput/0/Gamepad");
    assert_eq!(
        move_section_lines(
            &lines(&[
                "Device = SDL/0/Xbox One Controller",
                "Buttons/A = `Button S`",
                "Buttons/Start = Start",
                "Main Stick/Up = `Left Y+`",
                "Triggers/L = `Trigger L`",
            ]),
            "SDL/0/Xbox One Controller",
            &moved,
        ),
        lines(&[
            "Device = XInput/0/Gamepad",
            "Buttons/A = `Button A`",
            "Buttons/Start = `Start`",
            "Main Stick/Up = `Left Y+`",
            "Triggers/L = `Trigger L`",
        ])
    );
    assert_eq!(win("SDL/0/XInput Controller #1").unwrap().device, "XInput/0/Gamepad");
    assert_eq!(win("SDL/0/PS4 Controller"), None);
}

#[test]
fn windows_a_switch_pro_controller_becomes_directinput_s_wireless_gamepad_bug_508() {
    let from = "SDL/0/Nintendo Switch Pro Controller";
    let moved = win(from).unwrap();
    assert_eq!(moved.device, "DInput/0/Wireless Gamepad");
    // The report's own GCPad1 (GIZ#791), less its calibration lines.
    assert_eq!(
        move_section_lines(
            &lines(&[
                "Device = SDL/0/Nintendo Switch Pro Controller",
                "Buttons/A = `Button E`",
                "Buttons/B = `Button S`",
                "Buttons/X = `Button N`",
                "Buttons/Y = `Button W`",
                "Buttons/Z = `Shoulder R`",
                "Buttons/Start = Start",
                "Main Stick/Up = `Left Y+`",
                "Main Stick/Down = `Left Y-`",
                "Main Stick/Left = `Left X-`",
                "Main Stick/Right = `Left X+`",
                "Main Stick/Modifier = `Shift`",
                "C-Stick/Up = `Right Y+`",
                "C-Stick/Down = `Right Y-`",
                "C-Stick/Left = `Right X-`",
                "C-Stick/Right = `Right X+`",
                "Triggers/L = `Trigger L`",
                "Triggers/R = `Trigger R`",
                "D-Pad/Up = `Pad N`",
                "D-Pad/Right = `Pad E`",
                "Triggers/L-Analog = `Trigger L`",
            ]),
            from,
            &moved,
        ),
        lines(&[
            "Device = DInput/0/Wireless Gamepad",
            "Buttons/A = `Button 1`",
            "Buttons/B = `Button 0`",
            "Buttons/X = `Button 3`",
            "Buttons/Y = `Button 2`",
            "Buttons/Z = `Button 5`",
            "Buttons/Start = `Button 9`",
            "Main Stick/Up = (`Axis Y-` * 2)",
            "Main Stick/Down = (`Axis Y+` * 2)",
            "Main Stick/Left = (`Axis X-` * 2)",
            "Main Stick/Right = (`Axis X+` * 2)",
            "Main Stick/Modifier = `Shift`",
            "C-Stick/Up = ((`Axis Yr-` | `Axis Zr-`) * 2)",
            "C-Stick/Down = ((`Axis Yr+` | `Axis Zr+`) * 2)",
            "C-Stick/Left = ((`Axis Xr-` | `Axis Z-`) * 2)",
            "C-Stick/Right = ((`Axis Xr+` | `Axis Z+`) * 2)",
            "Triggers/L = `Button 6`",
            "Triggers/R = `Button 7`",
            "D-Pad/Up = `Hat 0 N`",
            "D-Pad/Right = `Hat 0 E`",
            "Triggers/L-Analog = `Button 6`",
        ])
    );
    assert_eq!(move_expression("`Misc 1` | `Guide` & Back", from, &moved), "`Button 13` | `Button 12` & `Button 8`");
    assert_eq!(win("SDL/1/Nintendo Switch Pro Controller").unwrap().device, "DInput/1/Wireless Gamepad");
}

#[test]
fn renames_inside_expressions_other_devices_controls_variables_and_functions_stay() {
    let dir = tempfile::tempdir().unwrap();
    let sys = dir.path().join("input");
    fake_sysfs(&sys, &[(11, xpad_series())]);
    let from = "SDL/0/Xbox Series X Controller";
    let moved = linux(from, &sys).unwrap();
    assert_eq!(move_expression("`Button S` | Start & !toggle(`Shoulder L`)", from, &moved), "`SOUTH` | `START` & !toggle(`TL`)");
    assert_eq!(
        move_expression("`SDL/0/Xbox Series X Controller:Button E` + $Start", from, &moved),
        "`evdev/0/Microsoft Xbox Series S|X Controller:EAST` + $Start"
    );
    assert_eq!(
        move_expression("`XInput2/0/Virtual core pointer:Click 1` | `Misc 1`", from, &moved),
        "`XInput2/0/Virtual core pointer:Click 1` | `Misc 1`"
    );
}

#[test]
fn reads_real_sysfs_nodes_in_event_number_order() {
    let dir = tempfile::tempdir().unwrap();
    let sys = dir.path().join("input");
    fake_sysfs(&sys, &[(11, xpad_series()), (2, keyboard())]);
    let nodes = read_evdev_nodes(&sys).unwrap();
    assert_eq!(nodes.iter().map(|n| n.event).collect::<Vec<_>>(), vec![2.0, 11.0]);
    assert_eq!(nodes[1].vendor, 0x045e as f64);
    assert!(nodes[1].keys.contains(&0xa7));
}
