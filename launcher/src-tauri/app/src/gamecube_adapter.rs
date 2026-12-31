//! The GameCube adapter (Wii U mode, 057e:0337) read for the launcher's menus: the page's controller mode
//! (src/renderer/lib/controller). The browser's Gamepad API has every other controller; it doesn't know this one.
//!
//! One program at a time can have the adapter open, so it is only open here while controller mode is on, the launcher's
//! window is in front and no game of the launcher's runs (ppo_common::controller_gate: a game waits until it is closed
//! here). Another program that has it (a Dolphin started by hand) keeps it: opening it fails then, and nothing is taken.
//!
//! Read on Windows only so far. Elsewhere the page hears whether a game is open, and no adapter.

use ppo_common::controller_gate::CONTROLLERS;
use ppo_ipc::{Events, Registry};
use serde::{Deserialize, Serialize};
use std::sync::{LazyLock, Mutex, OnceLock};
use tauri::Manager;
use tokio::sync::watch;

/// The page's call (src/main/ipc.ts `setControllerMode`) and the event it hears each change by (`controllerState`).
const SET_MODE: &str = "setControllerMode";
const STATE: &str = "controllerState";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Adapter {
    /// None is plugged in, or it isn't looked for now.
    #[default]
    None,
    Reading,
    /// Another program has it.
    InUse,
}

/// What the page is told (src/main/types.ts `ControllerState`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct State {
    game_open: bool,
    adapter: Adapter,
    /// The controllers plugged into the adapter.
    controllers: u32,
    /// What is held on any of them ([`buttons_of`]).
    buttons: u32,
    /// The main stick tilted furthest ([`tilt_of`]).
    stick_x: i8,
    stick_y: i8,
}

impl State {
    /// Nothing is read from the adapter.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn clear(&mut self) {
        *self = State { game_open: self.game_open, ..State::default() };
    }
}

#[derive(Clone, Copy, Default)]
struct Wanted {
    on: bool,
    focused: bool,
}

static WANTED: LazyLock<watch::Sender<Wanted>> = LazyLock::new(|| watch::channel(Wanted::default()).0);
static TOLD: Mutex<Option<State>> = Mutex::new(None);
static EVENTS: OnceLock<Events> = OnceLock::new();

#[derive(Deserialize)]
struct SetMode {
    on: bool,
}

pub fn register(registry: &mut Registry, events: Events) {
    let _ = EVENTS.set(events);
    registry.handle(SET_MODE, |mode: SetMode| async move {
        let focused = crate::window::app()
            .and_then(|(app, _)| app.get_webview_window(crate::window::MAIN_WINDOW))
            .is_some_and(|window| window.is_focused().unwrap_or(false));
        if mode.on {
            static STARTED: OnceLock<()> = OnceLock::new();
            STARTED.get_or_init(|| {
                tokio::spawn(follow_games());
                #[cfg(windows)]
                tokio::spawn(reader::run());
            });
        }
        WANTED.send_replace(Wanted { on: mode.on, focused });
        CONTROLLERS.set_wanted(mode.on && focused);
        tell(|state| state.game_open = CONTROLLERS.game_open());
        Ok(TOLD.lock().unwrap().unwrap_or_default())
    });
}

/// The launcher's window came to the front, or left it (or is gone).
pub fn set_focused(focused: bool) {
    if WANTED.send_if_modified(|wanted| std::mem::replace(&mut wanted.focused, focused) != focused) {
        CONTROLLERS.set_wanted(WANTED.borrow().on && focused);
    }
}

/// Changes what the page was told, and tells it when that is something new.
fn tell(change: impl FnOnce(&mut State)) {
    let mut told = TOLD.lock().unwrap();
    let mut state = told.unwrap_or_default();
    change(&mut state);
    if *told != Some(state) {
        *told = Some(state);
        if let (Some(events), Ok(payload)) = (EVENTS.get(), serde_json::to_value(state)) {
            events.emit(STATE, payload);
        }
    }
}

/// What controller mode reads, for main.log: a line when it is another than the last one (every return to the launcher
/// opens the adapter again).
#[cfg_attr(not(windows), allow(dead_code))]
fn note(line: String) {
    static LAST: Mutex<String> = Mutex::new(String::new());
    let mut last = LAST.lock().unwrap();
    if *last != line {
        ppo_core::Scope::new("controllers").warn(format!("Controller mode: {line}"));
        *last = line;
    }
}

async fn follow_games() {
    loop {
        CONTROLLERS.until_game_open(true).await;
        tell(|state| state.game_open = true);
        CONTROLLERS.until_game_open(false).await;
        tell(|state| state.game_open = false);
    }
}

/// The buttons as src/common/clip_hotkey.ts has them (the core's bits); the stick counts as the D-pad, and the C-stick
/// has bits of its own. src/renderer/lib/controller/controller_pads.ts reads them.
#[cfg_attr(not(windows), allow(dead_code))]
mod bits {
    pub const LEFT: u32 = 0x0001;
    pub const RIGHT: u32 = 0x0002;
    pub const DOWN: u32 = 0x0004;
    pub const UP: u32 = 0x0008;
    pub const Z: u32 = 0x0010;
    pub const R: u32 = 0x0020;
    pub const L: u32 = 0x0040;
    pub const A: u32 = 0x0100;
    pub const B: u32 = 0x0200;
    pub const X: u32 = 0x0400;
    pub const Y: u32 = 0x0800;
    pub const START: u32 = 0x1000;
    /// The C-stick's four: the D-pad's, this far up.
    pub const C_SHIFT: u32 = 16;
}

/// The adapter's report: 0x21, then nine bytes a port (its status, two of buttons, the two sticks, the two triggers).
const REPORT_LEN: usize = 37;

/// A stick's direction starts this far from its middle, and lasts until it is this near again.
const STICK_ON: i32 = 48;
const STICK_OFF: i32 = 32;
/// Nearer to its middle than this, a stick is at rest.
const STICK_REST: i32 = 18;
/// A trigger pressed this far counts as its click.
const TRIGGER: u8 = 160;

fn stick(x: u8, y: u8, before: u32) -> u32 {
    let (x, y) = (i32::from(x) - 128, i32::from(y) - 128);
    let (direction, far) = if x.abs() > y.abs() { (if x > 0 { bits::RIGHT } else { bits::LEFT }, x.abs()) } else { (if y > 0 { bits::UP } else { bits::DOWN }, y.abs()) };
    if far >= if before & direction != 0 { STICK_OFF } else { STICK_ON } {
        direction
    } else {
        0
    }
}

/// The controllers plugged in and what is held on any of them; `before` is each port's last answer. None for a report
/// of another kind.
#[cfg_attr(not(windows), allow(dead_code))]
fn buttons_of(report: &[u8], before: &mut [u32; 4]) -> Option<(u32, u32)> {
    if report.len() < REPORT_LEN || report[0] != 0x21 {
        return None;
    }
    let mut controllers = 0;
    let mut all = 0;
    for (port, before) in report[1..REPORT_LEN].chunks_exact(9).zip(before.iter_mut()) {
        // (Bit 4: wired; bit 5: a WaveBird.)
        if port[0] & 0x30 == 0 {
            *before = 0;
            continue;
        }
        controllers += 1;
        const FIRST: [u32; 8] = [bits::A, bits::B, bits::X, bits::Y, bits::LEFT, bits::RIGHT, bits::DOWN, bits::UP];
        const SECOND: [u32; 4] = [bits::START, bits::Z, bits::R, bits::L];
        let held = |byte: u8, names: &[u32]| names.iter().enumerate().filter(|(bit, _)| byte >> bit & 1 == 1).fold(0, |all, (_, name)| all | name);
        let mut now = held(port[1], &FIRST) | held(port[2], &SECOND);
        now |= stick(port[3], port[4], *before);
        now |= stick(port[5], port[6], *before >> bits::C_SHIFT) << bits::C_SHIFT;
        now |= if port[7] >= TRIGGER { bits::L } else { 0 } | if port[8] >= TRIGGER { bits::R } else { 0 };
        *before = now;
        all |= now;
    }
    Some((controllers, all))
}

/// The main stick tilted furthest of all ports, -100 to 100 (right and up are positive), for what moves smoothly (the
/// theme's colour wheel). Zero near its middle, so that a stick at rest tells the page nothing.
#[cfg_attr(not(windows), allow(dead_code))]
fn tilt_of(report: &[u8]) -> (i8, i8) {
    if report.len() < REPORT_LEN || report[0] != 0x21 {
        return (0, 0);
    }
    let from_middle = |raw: u8| (i32::from(raw) - 128).clamp(-100, 100);
    let far = |(x, y): (i32, i32)| x * x + y * y;
    let (x, y) = report[1..REPORT_LEN]
        .chunks_exact(9)
        .filter(|port| port[0] & 0x30 != 0)
        .map(|port| (from_middle(port[3]), from_middle(port[4])))
        .max_by_key(|&stick| far(stick))
        .filter(|&stick| far(stick) >= STICK_REST * STICK_REST)
        .unwrap_or_default();
    (x as i8, y as i8)
}

#[cfg(windows)]
mod reader {
    use super::*;
    use futures::StreamExt;
    use nusb::hotplug::{HotplugEvent, HotplugWatch};
    use nusb::transfer::{Control, ControlType, Direction, EndpointType, Queue, Recipient, RequestBuffer};
    use nusb::{DeviceInfo, Interface};
    use ppo_common::controller_gate::AdapterHeld;
    use ppo_core::Scope;
    use std::time::{Duration, Instant};

    const LOG: Scope = Scope::new("controllers");
    /// A program that just closed may still have the adapter: it is asked for this often after it was in use, this many
    /// times; then only when the launcher comes to the front again, or the adapter is plugged in again.
    const ASK_AGAIN: Duration = Duration::from_secs(1);
    const ASK_TIMES: u32 = 3;
    const TILT_EVERY: Duration = Duration::from_millis(8);

    fn is_adapter(device: &DeviceInfo) -> bool {
        device.vendor_id() == 0x057e && device.product_id() == 0x0337
    }

    /// Returns once the adapter must not be held here: the mode is off, another window is in front, or a game starts.
    async fn must_let_go() {
        let mut wanted = WANTED.subscribe();
        tokio::select! {
            _ = wanted.wait_for(|w| !(w.on && w.focused)) => {}
            () = CONTROLLERS.until_game_open(true) => {}
        }
    }

    pub async fn run() {
        loop {
            let _ = WANTED.subscribe().wait_for(|w| w.on && w.focused).await;
            if CONTROLLERS.game_open() {
                note("paused, a game is open".to_owned());
            }
            CONTROLLERS.until_game_open(false).await;
            session().await;
            tell(|state| state.clear());
        }
    }

    enum Opened {
        Yes(Box<(Interface, u8, u8, AdapterHeld<'static>)>),
        InUse,
        /// A game starts just now.
        NotNow,
    }

    /// From the moment the adapter may be held until it no longer may.
    async fn session() {
        let stop = must_let_go();
        tokio::pin!(stop);
        let mut plugs = match nusb::watch_devices() {
            Ok(plugs) => plugs,
            Err(err) => {
                LOG.warn(format!("Can't hear of USB devices plugged in: {err}"));
                stop.await;
                return;
            }
        };
        let mut asked = 0;
        loop {
            let found = tokio::task::spawn_blocking(|| nusb::list_devices().ok().and_then(|mut all| all.find(is_adapter))).await.ok().flatten();
            let Some(device) = found else {
                note("no GameCube adapter in Wii U mode is plugged in".to_owned());
                tell(|state| state.clear());
                asked = 0;
                tokio::select! {
                    () = &mut stop => return,
                    () = plugged(&mut plugs) => continue,
                }
            };
            match tokio::task::spawn_blocking(move || open(&device)).await.unwrap_or_else(|err| Err(std::io::Error::other(err))) {
                Ok(Opened::Yes(opened)) => {
                    asked = 0;
                    let (interface, input, output, held) = *opened;
                    tell(|state| state.adapter = Adapter::Reading);
                    let stopped = read(interface, input, output, stop.as_mut()).await;
                    // (Closed by now: a game that waits for it starts.)
                    drop(held);
                    if stopped {
                        return;
                    }
                    tell(|state| state.clear());
                    // Unplugged, most likely: Windows takes a moment to say so.
                    tokio::select! {
                        () = &mut stop => return,
                        () = tokio::time::sleep(ASK_AGAIN) => {}
                    }
                }
                Ok(Opened::NotNow) => {
                    stop.await;
                    return;
                }
                other => {
                    let in_use = matches!(other, Ok(Opened::InUse));
                    if let Err(err) = other {
                        LOG.warn(format!("The GameCube adapter can't be read for controller mode: {err}"));
                    }
                    if in_use {
                        note("another program has the GameCube adapter".to_owned());
                    }
                    tell(|state| state.adapter = if in_use { Adapter::InUse } else { Adapter::None });
                    asked += 1;
                    let again = async {
                        if in_use && asked <= ASK_TIMES {
                            tokio::time::sleep(ASK_AGAIN).await;
                        } else {
                            std::future::pending::<()>().await;
                        }
                    };
                    tokio::select! {
                        () = &mut stop => return,
                        () = plugged(&mut plugs) => {}
                        () = again => {}
                    }
                }
            }
        }
    }

    /// Returns once an adapter is plugged in.
    async fn plugged(plugs: &mut HotplugWatch) {
        while let Some(event) = plugs.next().await {
            if matches!(event, HotplugEvent::Connected(device) if is_adapter(&device)) {
                return;
            }
        }
        std::future::pending::<()>().await;
    }

    /// Opens the adapter, unless another program has it (Windows then says "access denied").
    fn open(device: &DeviceInfo) -> std::io::Result<Opened> {
        let Some(held) = CONTROLLERS.take() else { return Ok(Opened::NotNow) };
        let interface = match device.open()?.claim_interface(0) {
            Ok(interface) => interface,
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => return Ok(Opened::InUse),
            Err(err) => return Err(err),
        };
        // Which endpoints: Nintendo's adapter has 0x81 and 0x02, others their own (GC Pocket+: 0x82 and 0x01).
        let mut ends = (None, None);
        for alt in interface.descriptors().take(1) {
            for end in alt.endpoints().filter(|end| end.transfer_type() == EndpointType::Interrupt) {
                let slot = if end.direction() == Direction::In { &mut ends.0 } else { &mut ends.1 };
                slot.get_or_insert(end.address());
            }
        }
        let (Some(input), Some(output)) = ends else {
            return Err(std::io::Error::other("it has no interrupt endpoints"));
        };
        // Nyko's adapters send nothing without this, and Mayflash's refuse it (as Dolphin does, GCAdapter.cpp).
        let _ = interface.control_out_blocking(
            Control { control_type: ControlType::Class, recipient: Recipient::Interface, request: 11, value: 1, index: 0 },
            &[],
            Duration::from_millis(200),
        );
        Ok(Opened::Yes(Box::new((interface, input, output, held))))
    }

    /// Reads the adapter until `stop` (true) or until it is gone (false). It is closed when this returns.
    async fn read(interface: Interface, input: u8, output: u8, mut stop: std::pin::Pin<&mut impl std::future::Future<Output = ()>>) -> bool {
        let mut outs: Queue<Vec<u8>> = interface.interrupt_out_queue(output);
        let mut ins: Queue<RequestBuffer> = interface.interrupt_in_queue(input);
        // It sends its reports once asked to.
        outs.submit(vec![0x13]);
        for _ in 0..2 {
            ins.submit(RequestBuffer::new(REPORT_LEN));
        }
        let mut before = [0; 4];
        let mut seen = None;
        let mut tilt_told = Instant::now();
        let stopped = loop {
            tokio::select! {
                biased;
                () = &mut stop => break true,
                sent = async { outs.next_complete().await }, if outs.pending() > 0 => {
                    if let Err(err) = sent.status {
                        note(format!("the GameCube adapter did not take the request for its reports: {err}"));
                        break false;
                    }
                }
                report = ins.next_complete() => {
                    if let Err(err) = report.status {
                        note(format!("the GameCube adapter stopped answering: {err}"));
                        break false;
                    }
                    if let Some((controllers, buttons)) = buttons_of(&report.data, &mut before) {
                        if seen.replace(controllers) != Some(controllers) {
                            note(format!("reading the GameCube adapter, {controllers} controller(s) in it"));
                        }
                        // (The tilt at most every 8 ms: an overclocked adapter reports a thousand times a second.)
                        let tilt = (tilt_told.elapsed() >= TILT_EVERY).then(|| tilt_of(&report.data));
                        tell(|state| {
                            (state.controllers, state.buttons) = (controllers, buttons);
                            if let Some(tilt) = tilt {
                                (state.stick_x, state.stick_y) = tilt;
                            }
                        });
                        if tilt.is_some() {
                            tilt_told = Instant::now();
                        }
                    }
                    ins.submit(RequestBuffer::reuse(report.data, REPORT_LEN));
                }
            }
        };
        // A transfer under way keeps the adapter open: each is ended before it counts as closed.
        ins.cancel_all();
        outs.cancel_all();
        let ended = tokio::time::timeout(Duration::from_millis(500), async {
            while ins.pending() > 0 {
                let _ = ins.next_complete().await;
            }
            while outs.pending() > 0 {
                let _ = outs.next_complete().await;
            }
        });
        if ended.await.is_err() {
            LOG.warn("The GameCube adapter's last reads did not end in time");
        }
        stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(ports: [[u8; 9]; 4]) -> Vec<u8> {
        std::iter::once(0x21).chain(ports.into_iter().flatten()).collect()
    }
    const EMPTY: [u8; 9] = [0x04, 0, 0, 0, 0, 0, 0, 0, 0];
    /// A controller at rest: sticks near their middles, triggers a little in.
    const REST: [u8; 9] = [0x14, 0, 0, 130, 125, 127, 131, 36, 33];

    fn with(changes: &[(usize, u8)]) -> [u8; 9] {
        let mut port = REST;
        for (at, value) in changes {
            port[*at] = *value;
        }
        port
    }

    #[test]
    fn an_empty_adapter_has_no_controllers_and_other_reports_are_left_out() {
        let mut before = [0; 4];
        assert_eq!(buttons_of(&report([EMPTY; 4]), &mut before), Some((0, 0)));
        assert_eq!(buttons_of(&[0x21, 0x10], &mut before), None);
        assert_eq!(buttons_of(&[0; 37], &mut before), None);
    }

    #[test]
    fn the_buttons_of_every_port_are_read() {
        let mut before = [0; 4];
        assert_eq!(buttons_of(&report([REST, EMPTY, EMPTY, EMPTY]), &mut before), Some((1, 0)));
        // A and D-pad up on port 1, Start and Z on port 3 (a WaveBird).
        let wavebird = { let mut port = with(&[(2, 0b0011)]); port[0] = 0x22; port };
        assert_eq!(buttons_of(&report([with(&[(1, 0b1000_0001)]), EMPTY, wavebird, EMPTY]), &mut before), Some((2, bits::A | bits::UP | bits::START | bits::Z)));
        assert_eq!(buttons_of(&report([with(&[(1, 0b0111_1110)]), EMPTY, EMPTY, EMPTY]), &mut before), Some((1, bits::B | bits::X | bits::Y | bits::LEFT | bits::RIGHT | bits::DOWN)));
    }

    #[test]
    fn a_stick_is_one_direction_and_holds_it_until_it_is_near_its_middle() {
        let mut before = [0; 4];
        let mut hold = |x: u8, y: u8| buttons_of(&report([with(&[(3, x), (4, y)]), EMPTY, EMPTY, EMPTY]), &mut before).unwrap().1;
        assert_eq!(hold(128 + 40, 128), 0);
        assert_eq!(hold(128 + 60, 128 + 50), bits::RIGHT);
        assert_eq!(hold(128 + 40, 128), bits::RIGHT);
        assert_eq!(hold(128 + 20, 128), 0);
        assert_eq!(hold(128, 128 - 90), bits::DOWN);
    }

    #[test]
    fn the_tilt_is_the_furthest_sticks_and_none_at_rest() {
        assert_eq!(tilt_of(&report([REST, EMPTY, EMPTY, EMPTY])), (0, 0));
        assert_eq!(tilt_of(&report([with(&[(3, 128 + 12), (4, 128 - 12)]), EMPTY, EMPTY, EMPTY])), (0, 0));
        assert_eq!(tilt_of(&report([with(&[(3, 128 + 30), (4, 128)]), with(&[(3, 128 - 60), (4, 128 + 50)]), EMPTY, EMPTY])), (-60, 50));
        assert_eq!(tilt_of(&report([with(&[(3, 0), (4, 255)]), EMPTY, EMPTY, EMPTY])), (-100, 100));
        assert_eq!(tilt_of(&[0; 37]), (0, 0));
    }

    #[test]
    fn the_c_stick_and_the_triggers() {
        let mut before = [0; 4];
        let port = with(&[(6, 20), (7, 200)]);
        assert_eq!(buttons_of(&report([port, EMPTY, EMPTY, EMPTY]), &mut before), Some((1, bits::DOWN << bits::C_SHIFT | bits::L)));
    }
}
