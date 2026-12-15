//! Files dragged out of the window on macOS (file_drag.rs), as Electron's `startDrag` does there
//! (shell/browser/ui/drag_util_mac.mm `DragFileItems`): one dragging item per file (its file URL
//! on the pasteboard), each drawn with the picture given (a transparent one: nothing under the
//! pointer) centred on the pointer; the drag starts from the window's view with a mouse-dragged
//! event made at the pointer ("we don't have access to the actual event that initiated a drag"),
//! and the receiver may copy or link the files.

use anyhow::{anyhow, Result};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{define_class, msg_send, AllocAnyThread, MainThreadMarker};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};
use std::sync::OnceLock;
use tauri::AppHandle;

/// `NSDragOperationCopy | NSDragOperationLink`.
const OPERATIONS: usize = 1 | 2;
/// `NSEventTypeLeftMouseDragged`.
const LEFT_MOUSE_DRAGGED: usize = 6;

define_class!(
    // The drag's source: what the files may be (copied or linked), wherever they are dropped.
    #[unsafe(super(NSObject))]
    #[name = "PPOFileDragSource"]
    struct Source;

    impl Source {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn operations(&self, _session: &AnyObject, _context: isize) -> usize {
            OPERATIONS
        }
    }
);

/// The one source, kept for the life of the process (a drag session does not keep its source).
fn source() -> &'static AnyObject {
    static SOURCE: OnceLock<usize> = OnceLock::new();
    let pointer = *SOURCE.get_or_init(|| {
        // SAFETY: a plain object of the class above, never released.
        let source: Retained<Source> = unsafe { msg_send![Source::alloc(), init] };
        Retained::into_raw(source) as usize
    });
    // SAFETY: kept above.
    unsafe { &*(pointer as *const AnyObject) }
}

pub fn drag(app: &AppHandle, files: &[String]) -> Result<()> {
    let mtm = MainThreadMarker::new().ok_or_else(|| anyhow!("not on the main thread"))?;
    let window = crate::window::main_window(app).ok_or_else(|| anyhow!("the window is closed"))?;
    let ns_window = super::ns_window(&window, mtm).ok_or_else(|| anyhow!("the window has no NSWindow"))?;
    let view = ns_window.contentView().ok_or_else(|| anyhow!("the window has no view"))?;
    // SAFETY: AppKit calls on the main thread with objects made here.
    unsafe {
        let position: NSPoint = msg_send![ns_window, mouseLocationOutsideOfEventStream];
        // The picture: a transparent one, as main/setup.ts gives Electron.
        let image: Retained<AnyObject> = msg_send![msg_send![objc2::class!(NSImage), alloc], initWithSize: NSSize::new(1.0, 1.0)];
        let frame = NSRect::new(NSPoint::new(position.x - 0.5, position.y - 0.5), NSSize::new(1.0, 1.0));
        let mut items: Vec<Retained<AnyObject>> = Vec::new();
        for file in files {
            let url: Retained<AnyObject> = msg_send![objc2::class!(NSURL), fileURLWithPath: &*NSString::from_str(file)];
            let item: Retained<AnyObject> = msg_send![msg_send![objc2::class!(NSDraggingItem), alloc], initWithPasteboardWriter: &*url];
            let _: () = msg_send![&*item, setDraggingFrame: frame, contents: &*image];
            items.push(item);
        }
        let items = NSArray::from_retained_slice(&items);
        let current: Option<Retained<AnyObject>> = msg_send![objc2::class!(NSApplication), sharedApplication];
        let timestamp: f64 = match current {
            Some(app) => {
                let event: Option<Retained<AnyObject>> = msg_send![&*app, currentEvent];
                event.map(|event| msg_send![&*event, timestamp]).unwrap_or(0.0)
            }
            None => 0.0,
        };
        let window_number: isize = msg_send![ns_window, windowNumber];
        let nil: *const AnyObject = std::ptr::null();
        let event: Option<Retained<AnyObject>> = msg_send![
            objc2::class!(NSEvent),
            mouseEventWithType: LEFT_MOUSE_DRAGGED,
            location: position,
            modifierFlags: 0usize,
            timestamp: timestamp,
            windowNumber: window_number,
            context: nil,
            eventNumber: 0isize,
            clickCount: 1isize,
            pressure: 1.0f32
        ];
        let event = event.ok_or_else(|| anyhow!("no mouse event could be made"))?;
        let session: Option<Retained<AnyObject>> = msg_send![&*view, beginDraggingSessionWithItems: &*items, event: &*event, source: source()];
        session.map(|_| ()).ok_or_else(|| anyhow!("AppKit started no drag"))
    }
}
