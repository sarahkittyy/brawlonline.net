//! Native Wii U / Switch GameCube adapter (WUP-028, VID 0x057e / PID 0x0337) reader for launcher menu navigation.
//!
//! Only holds the USB interface while the launcher window is focused so Dolphin can always claim
//! the adapter exclusively when a game is running or focused.

use nusb::transfer::RequestBuffer;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::WebviewWindow;

const WUP028_VID: u16 = 0x057e;
const WUP028_PID: u16 = 0x0337;
const EP_OUT: u8 = 0x02;
const EP_IN: u8 = 0x81;
const INIT_CMD: [u8; 1] = [0x13];
const REPORT_LEN: usize = 37;
const STICK_DEADZONE: i16 = 40;
const TRIGGER_THRESHOLD: u8 = 160;

static STARTED: AtomicBool = AtomicBool::new(false);
static FOCUSED: AtomicBool = AtomicBool::new(true);
static STOPPING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct PortState {
    port: u8,
    connected: bool,
    dir: Option<&'static str>,
    #[serde(rename = "cDir")]
    c_dir: Option<&'static str>,
    #[serde(rename = "stickX")]
    stick_x: i8,
    #[serde(rename = "stickY")]
    stick_y: i8,
    confirm: bool,
    back: bool,
    friends: bool,
    menu: bool,
    #[serde(rename = "prevTab")]
    prev_tab: bool,
    #[serde(rename = "nextTab")]
    next_tab: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct AdapterState {
    connected: bool,
    ports: Vec<PortState>,
}

impl AdapterState {
    fn disconnected() -> Self {
        Self { connected: false, ports: Vec::new() }
    }
}

pub fn set_focused(focused: bool) {
    FOCUSED.store(focused, Ordering::SeqCst);
}

pub fn stop() {
    STOPPING.store(true, Ordering::SeqCst);
}

pub fn start(window: WebviewWindow) {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    STOPPING.store(false, Ordering::SeqCst);
    FOCUSED.store(window.is_focused().unwrap_or(true), Ordering::SeqCst);

    let _ = std::thread::Builder::new().name("gamecube-adapter".into()).spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_time().build() else {
            return;
        };
        let mut last_emitted = AdapterState::disconnected();

        while !STOPPING.load(Ordering::SeqCst) {
            if !FOCUSED.load(Ordering::SeqCst) {
                emit_if_changed(&window, &mut last_emitted, AdapterState::disconnected());
                std::thread::sleep(Duration::from_millis(150));
                continue;
            }

            let Some(info) = nusb::list_devices()
                .ok()
                .and_then(|iter| iter.into_iter().find(|d| d.vendor_id() == WUP028_VID && d.product_id() == WUP028_PID))
            else {
                emit_if_changed(&window, &mut last_emitted, AdapterState::disconnected());
                std::thread::sleep(Duration::from_millis(1200));
                continue;
            };

            let Ok(device) = info.open() else {
                emit_if_changed(&window, &mut last_emitted, AdapterState::disconnected());
                std::thread::sleep(Duration::from_millis(1200));
                continue;
            };

            let Ok(iface) = device.claim_interface(0) else {
                emit_if_changed(&window, &mut last_emitted, AdapterState::disconnected());
                std::thread::sleep(Duration::from_millis(1200));
                continue;
            };

            let init_ok = rt.block_on(async {
                tokio::time::timeout(Duration::from_millis(500), iface.bulk_out(EP_OUT, INIT_CMD.to_vec()))
                    .await
                    .ok()
                    .and_then(|c| c.into_result().ok())
                    .is_some()
            });
            if !init_ok {
                drop(iface);
                drop(device);
                emit_if_changed(&window, &mut last_emitted, AdapterState::disconnected());
                std::thread::sleep(Duration::from_millis(1200));
                continue;
            }

            log::info!("GameCube adapter (Wii U mode 057e:0337) connected for launcher menu navigation");

            while !STOPPING.load(Ordering::SeqCst) && FOCUSED.load(Ordering::SeqCst) {
                let report = rt.block_on(async {
                    tokio::time::timeout(Duration::from_millis(120), iface.bulk_in(EP_IN, RequestBuffer::new(REPORT_LEN)))
                        .await
                });
                match report {
                    Ok(completion) => match completion.into_result() {
                        Ok(data) if data.len() >= REPORT_LEN && data[0] == 0x21 => {
                            let state = decode_report(&data);
                            emit_if_changed(&window, &mut last_emitted, state);
                        }
                        Ok(_) => {}
                        Err(_) => break,
                    },
                    Err(_) => {
                        // Timed out: loop re-checks FOCUSED / STOPPING so we release quickly on blur.
                        continue;
                    }
                }
                std::thread::sleep(Duration::from_millis(8));
            }

            // Dropping iface & device releases WinUSB immediately for Dolphin.
            drop(iface);
            drop(device);
            emit_if_changed(&window, &mut last_emitted, AdapterState::disconnected());
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

fn decode_report(data: &[u8]) -> AdapterState {
    let mut ports = Vec::with_capacity(4);
    for port in 0u8..4 {
        let off = 1 + (port as usize) * 9;
        let status = data[off];
        let connected = (status & 0x30) != 0;
        if !connected {
            continue;
        }
        let b0 = data[off + 1];
        let b1 = data[off + 2];
        let stick_x = data[off + 3] as i16 - 128;
        let stick_y = data[off + 4] as i16 - 128;
        let c_x = data[off + 5] as i16 - 128;
        let c_y = data[off + 6] as i16 - 128;
        let trig_l = data[off + 7];
        let trig_r = data[off + 8];

        let dir = if (b0 & 0x80) != 0 || stick_y > STICK_DEADZONE {
            Some("up")
        } else if (b0 & 0x40) != 0 || stick_y < -STICK_DEADZONE {
            Some("down")
        } else if (b0 & 0x10) != 0 || stick_x < -STICK_DEADZONE {
            Some("left")
        } else if (b0 & 0x20) != 0 || stick_x > STICK_DEADZONE {
            Some("right")
        } else {
            None
        };

        let c_dir = if c_y > STICK_DEADZONE {
            Some("up")
        } else if c_y < -STICK_DEADZONE {
            Some("down")
        } else if c_x < -STICK_DEADZONE {
            Some("left")
        } else if c_x > STICK_DEADZONE {
            Some("right")
        } else {
            None
        };

        let norm_axis = |raw: i16| -> i8 {
            if raw.abs() < 14 {
                0
            } else {
                // Quantize slightly so resting sensor noise does not spam IPC events.
                let scaled = (raw as f32 / 100.0).clamp(-1.0, 1.0);
                let pct = (scaled * 100.0).round() as i8;
                (pct / 3) * 3
            }
        };
        let norm_x = norm_axis(stick_x);
        let norm_y = norm_axis(stick_y);

        let confirm = (b0 & 0x01) != 0; // A
        let back = (b0 & 0x02) != 0; // B
        let friends = (b0 & 0x08) != 0; // Y
        let menu = (b1 & 0x01) != 0; // Start
        let prev_tab = (b1 & 0x08) != 0 || trig_l > TRIGGER_THRESHOLD; // L
        let next_tab = (b1 & 0x04) != 0 || (b1 & 0x02) != 0 || trig_r > TRIGGER_THRESHOLD; // R or Z

        ports.push(PortState {
            port,
            connected,
            dir,
            c_dir,
            stick_x: norm_x,
            stick_y: norm_y,
            confirm,
            back,
            friends,
            menu,
            prev_tab,
            next_tab,
        });
    }
    AdapterState { connected: !ports.is_empty(), ports }
}

fn emit_if_changed(window: &WebviewWindow, last: &mut AdapterState, next: AdapterState) {
    if *last == next {
        return;
    }
    *last = next.clone();
    if let Ok(json) = serde_json::to_string(&next) {
        let js = format!("window.dispatchEvent(new CustomEvent('ppo-gamecube-adapter', {{ detail: {json} }}));");
        let _ = window.eval(&js);
    }
}
