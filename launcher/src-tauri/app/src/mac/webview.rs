//! The launcher's WKWebView on macOS, set up to act as the launcher does on every platform
//! (webview_windows.rs and linux/webview.rs are the other systems'). What Tauri and wry leave at
//! WebKit's defaults and the launcher wants otherwise is set here:
//!
//! - The data store: the page's storage (localStorage, IndexedDB, cookies) belongs to the profile;
//!   WKWebView ignores Tauri's `data_directory` and keeps one store per app in
//!   ~/Library/WebKit/<bundle id>. On macOS 14 and later each profile gets a store of its own
//!   (`dataStoreForIdentifier`, its id made from the profile's path: [`store_identifier`]), so a
//!   test profile never sees a player's storage; macOS 11 to 13 have the app's one store.
//! - No context menu: WebKit's own (Reload, Back...) is emptied before it opens; development builds
//!   keep its "Inspect Element" item.
//! - Files dropped on the page: the page cannot read a dropped File's path
//!   (`window.launcher.utils.getFilePath`); the drop's file URLs are kept here so the bridge's
//!   question can be answered ([`file_posted`], as on Linux).
//! - A test run's look into the page (`PPO_TEST_PAGE_PROBE`), which has no DevTools protocol here.
//! - Typing: what is typed stays as typed, as in Chromium ([`typing_as_typed`]); WebKit would
//!   otherwise follow the system's text settings (smart quotes and dashes, text replacement and
//!   with it spelling correction) and turn ' into ’, which the launcher's Brawl font draws a whole
//!   cell wide (bug report #778).
//!
//! What WKWebView already does as the launcher wants: it grants the camera and microphone without asking
//! the player (wry's UI delegate grants media capture when no handler is set; macOS asks once for
//! the app, with the bundle's usage texts), plays sound without a click (on macOS no media type
//! needs a user action by default), has no pinch zoom (`allowsMagnification` off) and no back or
//! forward swipes.

use crate::host::Host;
use md5::{Digest, Md5};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{msg_send, sel};
use objc2_foundation::NSString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once, OnceLock};
use tauri::WebviewWindow;

/// Which window the web view is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The launcher's own page (app://launcher/).
    Page,
    /// A web page opened from it (browser_windows.rs).
    External,
    /// The hand-over window (no script, nothing to click).
    HandOver,
}

/// The id of the profile's data store: a name-based UUID (version 3, MD5) of the profile folder's
/// path, so the same profile finds its store again and two profiles never share one.
pub fn store_identifier(user_data_dir: &Path) -> [u8; 16] {
    let mut hasher = Md5::new();
    hasher.update(b"net.brawlonline.launcher profile ");
    hasher.update(user_data_dir.to_string_lossy().as_bytes());
    let mut id: [u8; 16] = hasher.finalize().into();
    id[6] = (id[6] & 0x0f) | 0x30;
    id[8] = (id[8] & 0x3f) | 0x80;
    id
}

/// WebKit's typing substitutions off for the app: smart quotes and dashes, text replacement and
/// spelling correction. WebKit (TextCheckerMac.mm) reads each from the app's own default
/// (`WebAutomaticQuoteSubstitutionEnabled`...) and, when there is none, from the system's setting
/// (Keyboard > Text Input, "Use smart quotes and dashes" on by default), once per process. Set as
/// registered defaults (nothing written to the app's preferences) before the first web view.
pub fn typing_as_typed() {
    const KEYS: [&str; 4] = [
        "WebAutomaticQuoteSubstitutionEnabled",
        "WebAutomaticDashSubstitutionEnabled",
        "WebAutomaticTextReplacementEnabled",
        "WebAutomaticSpellingCorrectionEnabled",
    ];
    // SAFETY: Foundation's user defaults and plain objects made here.
    unsafe {
        let defaults: Option<Retained<AnyObject>> = msg_send![objc2::class!(NSUserDefaults), standardUserDefaults];
        let Some(defaults) = defaults else { return };
        let off: Retained<AnyObject> = msg_send![objc2::class!(NSNumber), numberWithBool: objc2::runtime::Bool::NO];
        let values: Retained<AnyObject> = msg_send![objc2::class!(NSMutableDictionary), dictionary];
        for key in KEYS {
            let _: () = msg_send![&*values, setObject: &*off, forKey: &*NSString::from_str(key)];
        }
        let _: () = msg_send![&*defaults, registerDefaults: &*values];
    }
}

/// Whether WKWebView can keep a store per profile (macOS 14, `dataStoreForIdentifier`).
pub fn stores_per_profile() -> bool {
    // SAFETY: a class method that answers whether the class answers a selector.
    unsafe {
        AnyClass::get(c"WKWebsiteDataStore")
            .is_some_and(|class| msg_send![class, respondsToSelector: sel!(dataStoreForIdentifier:)])
    }
}

/// Development builds keep WebKit's "Inspect Element" in the context menu; set once, before the
/// first web view.
static KEEP_INSPECT: OnceLock<bool> = OnceLock::new();

/// Sets up the window's web view. On the main thread, after the window is built.
pub fn attach(window: &WebviewWindow, host: Arc<Host>, kind: Kind) -> anyhow::Result<()> {
    let _ = KEEP_INSPECT.set(host.env.development);
    if kind == Kind::Page && !stores_per_profile() {
        log::warn!("This macOS keeps one web storage for the app (a store per profile needs macOS 14): every profile shares the page's localStorage");
    }
    window
        .with_webview(move |webview| {
            let view = webview.inner() as *mut AnyObject;
            // SAFETY: wry's WKWebView, alive while its window is.
            let Some(view) = (unsafe { view.as_ref() }) else { return };
            hook_class(view);
            if kind == Kind::Page {
                page_probe(view, &host);
            }
        })
        .map_err(|err| anyhow::anyhow!("the web view: {err}"))
}

/// wry's own `performDragOperation:` of its web view class, called through.
static PERFORM_DRAG: OnceLock<usize> = OnceLock::new();

/// Puts this module's methods on the web view's class (wry's WryWebView), once.
fn hook_class(view: &AnyObject) {
    static HOOKED: Once = Once::new();
    HOOKED.call_once(|| {
        let class = view.class();
        // SAFETY: methods added to and swapped on wry's subclass with the signatures AppKit calls
        // them with; wry's own methods are called through.
        unsafe {
            // willOpenMenu:withEvent: (NSView's), on the subclass: WKWebView's own is called first.
            let added = objc2::ffi::class_addMethod(
                class as *const AnyClass as *mut AnyClass,
                sel!(willOpenMenu:withEvent:),
                std::mem::transmute::<unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, *const AnyObject), Imp>(will_open_menu),
                c"v@:@@".as_ptr(),
            );
            if !added.as_bool() {
                log::warn!("The web view's context menu could not be taken off");
            }
            let method = objc2::ffi::class_getInstanceMethod(class, sel!(performDragOperation:));
            if method.is_null() {
                log::warn!("The web view has no drop handler: dropped files' paths are not known");
            } else {
                let original = objc2::ffi::method_setImplementation(
                    method as *mut _,
                    std::mem::transmute::<unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> objc2::runtime::Bool, Imp>(perform_drag_operation),
                );
                if let Some(original) = original {
                    let _ = PERFORM_DRAG.set(original as usize);
                }
            }
        }
    });
}

/// `-[WryWebView willOpenMenu:withEvent:]`: WebKit's menu, emptied (but for "Inspect Element" in
/// development) before AppKit shows it; an empty menu is not shown.
unsafe extern "C-unwind" fn will_open_menu(this: &AnyObject, cmd: Sel, menu: &AnyObject, event: *const AnyObject) {
    // WKWebView's own first.
    let superclass = this.class().superclass();
    if let Some(superclass) = superclass {
        let method = objc2::ffi::class_getInstanceMethod(superclass, cmd);
        let imp = if method.is_null() { None } else { objc2::ffi::method_getImplementation(method) };
        if let Some(imp) = imp {
            let call: unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, *const AnyObject) = std::mem::transmute(imp);
            call(this, cmd, menu, event);
        }
    }
    let keep_inspect = KEEP_INSPECT.get().copied().unwrap_or(false);
    let count: isize = msg_send![menu, numberOfItems];
    for index in (0..count).rev() {
        let item: Retained<AnyObject> = msg_send![menu, itemAtIndex: index];
        let identifier: Option<Retained<NSString>> = msg_send![&*item, identifier];
        let inspect = identifier.is_some_and(|id| id.to_string() == "WKMenuItemIdentifierInspectElement");
        if !(keep_inspect && inspect) {
            let _: () = msg_send![menu, removeItemAtIndex: index];
        }
    }
}

/// Files dropped on the page lately: their paths, newest drop last.
static DROPS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// `-[WryWebView performDragOperation:]`: the drop's file URLs kept, then wry's own (which hands the
/// drop to WebKit, and so to the page).
unsafe extern "C-unwind" fn perform_drag_operation(this: &AnyObject, cmd: Sel, info: &AnyObject) -> objc2::runtime::Bool {
    let paths = dropped_paths(info);
    if !paths.is_empty() {
        let mut drops = DROPS.lock().unwrap();
        drops.extend(paths);
        // A few drops back is enough: the page asks right after the drop.
        let excess = drops.len().saturating_sub(256);
        drops.drain(..excess);
    }
    match PERFORM_DRAG.get() {
        Some(original) => {
            let call: unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> objc2::runtime::Bool = std::mem::transmute(*original);
            call(this, cmd, info)
        }
        None => objc2::runtime::Bool::NO,
    }
}

/// The file URLs on a drop's pasteboard, as paths.
unsafe fn dropped_paths(info: &AnyObject) -> Vec<PathBuf> {
    let pasteboard: Option<Retained<AnyObject>> = msg_send![info, draggingPasteboard];
    let Some(pasteboard) = pasteboard else { return Vec::new() };
    let classes = objc2_foundation::NSArray::from_slice(&[objc2::class!(NSURL)]);
    let yes = objc2_foundation::NSNumber::new_bool(true);
    let key = NSString::from_str("NSPasteboardURLReadingFileURLsOnlyKey");
    let options = objc2_foundation::NSDictionary::from_slices(&[&*key], &[&*yes]);
    let urls: Option<Retained<objc2_foundation::NSArray<AnyObject>>> = msg_send![&*pasteboard, readObjectsForClasses: &*classes, options: &*options];
    let Some(urls) = urls else { return Vec::new() };
    urls.iter()
        .filter_map(|url| {
            let path: Option<Retained<NSString>> = msg_send![&*url, path];
            path.map(|p| PathBuf::from(p.to_string()))
        })
        .collect()
}

/// The bridge's `ppo:filePathPosted` with the File's name, size and modification time (added by
/// `DROPPED_FILE_SHIM`): its path is the latest dropped file of that name and size.
pub fn file_posted(args: &[serde_json::Value], host: &Host) {
    let Some(id) = args.first().and_then(|id| id.as_str()) else { return };
    let file = args.get(1).cloned().unwrap_or_default();
    let name = file["name"].as_str().unwrap_or_default();
    let size = file["size"].as_u64();
    let path = DROPS
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|path| {
            path.file_name().is_some_and(|n| n.to_string_lossy() == name)
                && size.is_none_or(|size| std::fs::metadata(path).map(|m| m.len() == size).unwrap_or(false))
        })
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    host.dropped_files.put(id.to_string(), path);
}

/// What the page needs before the bridge so that a dropped File can be handed over as on Windows:
/// the line the page's bridge (src/tauri/bridge/host.ts, `sendWithObjects`) looks for (WebView2's
/// `postMessageWithAdditionalObjects`), which here posts the same call through Tauri's own line
/// with the File's name, size and time. The page sees `window.chrome` as an object, as on Windows.
/// (The same as linux/webview.rs's.)
pub const DROPPED_FILE_SHIM: &str = r#"(function () {
  if (window.chrome && window.chrome.webview) return;
  var line = {
    postMessageWithAdditionalObjects: function (message, objects) {
      try {
        var call = JSON.parse(message);
        var file = objects && objects[0];
        if (file && call && call.payload && Array.isArray(call.payload.args)) {
          call.payload.args.push({ name: String(file.name), size: Number(file.size), lastModified: Number(file.lastModified) });
        }
        window.ipc.postMessage(JSON.stringify(call));
      } catch (err) {
        console.error(err);
      }
    },
  };
  var chrome = window.chrome || {};
  Object.defineProperty(chrome, "webview", { value: line, enumerable: false, configurable: true });
  if (!window.chrome) Object.defineProperty(window, "chrome", { value: chrome, writable: true, enumerable: true, configurable: true });
})();
"#;

/// A test run's look into the page (`PPO_TEST_PAGE_PROBE`: a file with the body of an async
/// function): run `PPO_TEST_PAGE_PROBE_DELAY_MS` (3000) after the window is made, and again every
/// `PPO_TEST_PAGE_PROBE_EVERY_MS` when that is set, its answer printed on stderr as
/// "[page-probe] <JSON>". Test mode only; how packaging/mac/README.md's checks were made.
fn page_probe(view: &AnyObject, host: &Host) {
    if !host.env.test_mode {
        return;
    }
    let Some(file) = std::env::var_os("PPO_TEST_PAGE_PROBE") else { return };
    let Ok(body) = std::fs::read_to_string(&file) else { return };
    let delay_ms: u64 = std::env::var("PPO_TEST_PAGE_PROBE_DELAY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
    let every_ms: Option<u64> = std::env::var("PPO_TEST_PAGE_PROBE_EVERY_MS").ok().and_then(|v| v.parse().ok());
    // The view is used on the main thread only, through Tauri's loop; its address crosses threads.
    let view = view as *const AnyObject as usize;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        loop {
            let source = format!("return JSON.stringify(await (async () => {{ {body} }})());");
            let posted = super::on_main(move |_| {
                // SAFETY: the window's WKWebView on the main thread (the launcher's window lives as
                // long as the launcher; a test closes nothing before its probes).
                unsafe { run_probe(&*(view as *const AnyObject), &source) }
            });
            if posted.is_none() {
                return;
            }
            match every_ms {
                Some(every) => std::thread::sleep(std::time::Duration::from_millis(every)),
                None => return,
            }
        }
    });
}

/// `callAsyncJavaScript:arguments:inFrame:inContentWorld:completionHandler:` (macOS 11) in the
/// page's world.
unsafe fn run_probe(view: &AnyObject, source: &str) {
    let arguments = objc2_foundation::NSDictionary::<NSString, AnyObject>::new();
    let world: Retained<AnyObject> = msg_send![objc2::class!(WKContentWorld), pageWorld];
    let nil: *const AnyObject = std::ptr::null();
    let done = block2::RcBlock::new(|result: *mut AnyObject, error: *mut AnyObject| {
        use std::io::Write;
        let text = if !error.is_null() {
            let description: Option<Retained<NSString>> = msg_send![&*error, localizedDescription];
            format!("{{\"error\":{}}}", serde_json::Value::String(description.map(|d| d.to_string()).unwrap_or_default()))
        } else if let Some(string) = result.as_ref().and_then(|r| r.downcast_ref::<NSString>()) {
            string.to_string()
        } else {
            "null".to_string()
        };
        let _ = writeln!(std::io::stderr(), "[page-probe] {text}");
    });
    let _: () = msg_send![
        view,
        callAsyncJavaScript: &*NSString::from_str(source),
        arguments: &*arguments,
        inFrame: nil,
        inContentWorld: &*world,
        completionHandler: &*done
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_has_its_own_store_and_finds_it_again() {
        let a = store_identifier(Path::new("/Users/x/Library/Application Support/Brawl Online"));
        let b = store_identifier(Path::new("/Users/x/code/test-profile"));
        assert_ne!(a, b);
        assert_eq!(a, store_identifier(Path::new("/Users/x/Library/Application Support/Brawl Online")));
        // A version 3 UUID of the RFC 4122 variant.
        assert_eq!(a[6] >> 4, 3);
        assert_eq!(a[8] >> 6, 2);
    }
}
