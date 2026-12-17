//! The window moved by dragging the page's empty space (bug report #778). The window has no title
//! bar on macOS (window.rs: the page up to its top, the three buttons over it), and WebKit has no
//! `-webkit-app-region`, which made that space drag the window under Electron. So the page marks
//! the space with `data-window-drag` and the bridge tells of a press there
//! (src/tauri/bridge/window_drag.ts); the window's drag then starts here as a title bar's does
//! (`performWindowDragWithEvent:`), from a press made at the pointer: the page's own press went to
//! WebKit, and AppKit's current event by now may be another. Nothing once the button is up again.
//! A double click there does what one on a title bar does ([`double_click`]).

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSPoint, NSString};

/// `NSEventTypeLeftMouseDown`.
const LEFT_MOUSE_DOWN: usize = 1;

/// Starts dragging the main window, while the left button is still held.
pub fn start() {
    let Some((app, _)) = crate::window::app() else { return };
    let Some(window) = crate::window::main_window(app) else { return };
    let started = super::on_main(move |mtm| {
        let Some(ns_window) = super::ns_window(&window, mtm) else { return false };
        // SAFETY: AppKit calls on the main thread with objects made here.
        unsafe {
            let buttons: usize = msg_send![objc2::class!(NSEvent), pressedMouseButtons];
            if buttons & 1 == 0 {
                return true;
            }
            let position: NSPoint = msg_send![ns_window, mouseLocationOutsideOfEventStream];
            let window_number: isize = msg_send![ns_window, windowNumber];
            let process: Retained<AnyObject> = msg_send![objc2::class!(NSProcessInfo), processInfo];
            let timestamp: f64 = msg_send![&*process, systemUptime];
            let nil: *const AnyObject = std::ptr::null();
            let event: Option<Retained<AnyObject>> = msg_send![
                objc2::class!(NSEvent),
                mouseEventWithType: LEFT_MOUSE_DOWN,
                location: position,
                modifierFlags: 0usize,
                timestamp: timestamp,
                windowNumber: window_number,
                context: nil,
                eventNumber: 0isize,
                clickCount: 1isize,
                pressure: 1.0f32
            ];
            let Some(event) = event else { return false };
            let _: () = msg_send![ns_window, performWindowDragWithEvent: &*event];
            true
        }
    });
    if started != Some(true) {
        log::warn!("The window could not be dragged");
    }
}

/// A double click on the page's empty space: what the system does with one on a title bar
/// (Desktop & Dock, "Double-click a window's title bar to": zoom or fill, minimize, or nothing).
pub fn double_click() {
    let Some((app, _)) = crate::window::app() else { return };
    let Some(window) = crate::window::main_window(app) else { return };
    super::on_main(move |mtm| {
        let Some(ns_window) = super::ns_window(&window, mtm) else { return };
        // SAFETY: AppKit calls on the main thread.
        unsafe {
            let defaults: Option<Retained<AnyObject>> = msg_send![objc2::class!(NSUserDefaults), standardUserDefaults];
            let action: Option<Retained<NSString>> = match defaults {
                Some(defaults) => msg_send![&*defaults, stringForKey: &*NSString::from_str("AppleActionOnDoubleClick")],
                None => None,
            };
            let nil: *const AnyObject = std::ptr::null();
            match action.map(|action| action.to_string()).as_deref() {
                Some("Minimize") => {
                    let _: () = msg_send![ns_window, performMiniaturize: nil];
                }
                Some("None") => {}
                _ => {
                    let _: () = msg_send![ns_window, performZoom: nil];
                }
            }
        }
    });
}
