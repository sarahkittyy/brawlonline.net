//! The zoom keys on macOS (interface_zoom.rs): Cmd or Ctrl with + = - _ or 0 changes the Interface
//! Size. They are read from the app's key presses before any window gets them (an `NSEvent` local
//! monitor), so they work wherever the keyboard is in the launcher's window, and the page never
//! sees them. In another window (a web page opened from the launcher) they are left alone.

use crate::interface_zoom::{interface_zoom_key, KeyInput};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, MainThreadMarker};
use objc2_foundation::NSString;

/// `NSEventMaskKeyDown`.
const KEY_DOWN: u64 = 1 << 10;
// `NSEventModifierFlags`.
const SHIFT: usize = 1 << 17;
const CONTROL: usize = 1 << 18;
const OPTION: usize = 1 << 19;
const COMMAND: usize = 1 << 20;

/// Follows the keys from now until the launcher ends. Once, on the main thread.
pub fn follow() {
    let pressed = RcBlock::new(|event: *mut AnyObject| -> *mut AnyObject {
        // SAFETY: AppKit gives the monitor a key press that lives through the call, on the main thread.
        if unsafe { event.as_ref() }.is_some_and(taken) {
            std::ptr::null_mut()
        } else {
            event
        }
    });
    // SAFETY: a class method of NSEvent, which copies the block.
    let monitor: Option<Retained<AnyObject>> =
        unsafe { msg_send![objc2::class!(NSEvent), addLocalMonitorForEventsMatchingMask: KEY_DOWN, handler: &*pressed] };
    match monitor {
        // Kept for good: the keys work as long as the launcher runs.
        Some(monitor) => std::mem::forget(monitor),
        None => log::warn!("The Interface Size keys could not be followed"),
    }
}

/// Whether a key press was a zoom key in the launcher's window, which it then did.
fn taken(event: &AnyObject) -> bool {
    // SAFETY: getters of a key press's NSEvent.
    let (flags, typed): (usize, Option<Retained<NSString>>) =
        unsafe { (msg_send![event, modifierFlags], msg_send![event, charactersIgnoringModifiers]) };
    let input = KeyInput {
        key_down: true,
        // (Shift still counts in it: "+" for Shift and =.)
        key: typed.map(|typed| typed.to_string()).unwrap_or_default(),
        control: flags & CONTROL != 0,
        meta: flags & COMMAND != 0,
        alt: flags & OPTION != 0,
        shift: flags & SHIFT != 0,
    };
    let Some(zoom) = interface_zoom_key(&input, true) else { return false };
    if !in_main_window(event) {
        return false;
    }
    crate::window::zoom_key(zoom);
    true
}

fn in_main_window(event: &AnyObject) -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let Some((app, _)) = crate::window::app() else { return false };
    let Some(window) = crate::window::main_window(app) else { return false };
    let Some(main) = super::ns_window(&window, mtm) else { return false };
    // SAFETY: a getter; the window is only compared.
    let pressed_in: *const AnyObject = unsafe { msg_send![event, window] };
    std::ptr::eq(pressed_in.cast(), main)
}
