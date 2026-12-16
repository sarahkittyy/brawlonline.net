//! What system.txt reads of the Mac (host/system.rs), read as Node's `os` and V8's `Date` read it,
//! so system.txt's lines keep their form:
//!
//! - `os.cpus()`: libuv 1.46 (`uv_cpu_info`, src/unix/darwin.c) takes the model from the sysctl
//!   `machdep.cpu.brand_string` ("Apple M4 Max") and one entry per processor the kernel counts
//!   (`hw.ncpu`); system.txt writes the first one's model and the count.
//! - `os.totalmem()`: the sysctl `hw.memsize`.
//! - The zone's name in `new Date().toString()`: V8 asks ICU for the zone's long name in English,
//!   standard or daylight ("Eastern Standard Time"). Foundation's `NSTimeZone` reads the same CLDR
//!   names (through the system's ICU) for the same zone (`TZ` first, as V8 reads it).
//! - The displays: `NSScreen.screens` in their order, each its frame in points (DIPs),
//!   its backing scale and its refresh rate (`maximumFramesPerSecond`, macOS 12+), its id the
//!   display's `NSScreenNumber` (Chromium's display id on macOS). The window's own screen is its
//!   NSWindow's.

use crate::host::system::DisplayLike;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, sel};
use objc2_app_kit::NSScreen;
use objc2_foundation::{NSLocale, NSNumber, NSString, NSTimeZone, NSTimeZoneNameStyle};
use std::ffi::CString;

/// `sysctlbyname` of a string value.
fn sysctl_string(name: &str) -> Option<String> {
    let name = CString::new(name).ok()?;
    let mut size: libc::size_t = 0;
    // SAFETY: the size query (no buffer), then a buffer of that size.
    unsafe {
        if libc::sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) != 0 || size == 0 {
            return None;
        }
        let mut buffer = vec![0u8; size];
        if libc::sysctlbyname(name.as_ptr(), buffer.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) != 0 {
            return None;
        }
        buffer.truncate(size);
        while buffer.last() == Some(&0) {
            buffer.pop();
        }
        Some(String::from_utf8_lossy(&buffer).into_owned())
    }
}

/// `sysctlbyname` of a number (any integer width the kernel gives).
fn sysctl_number(name: &str) -> Option<u64> {
    let name = CString::new(name).ok()?;
    let mut value = [0u8; 8];
    let mut size: libc::size_t = value.len();
    // SAFETY: an 8-byte buffer and its size.
    let read = unsafe { libc::sysctlbyname(name.as_ptr(), value.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) };
    match (read, size) {
        (0, 4) => Some(u64::from(u32::from_ne_bytes([value[0], value[1], value[2], value[3]]))),
        (0, 8) => Some(u64::from_ne_bytes(value)),
        _ => None,
    }
}

/// `os.cpus()`: the first one's model and how many there are.
pub fn cpus() -> (Option<String>, usize) {
    let count = sysctl_number("hw.ncpu").unwrap_or(0) as usize;
    if count == 0 {
        return (None, 0);
    }
    (Some(sysctl_string("machdep.cpu.brand_string").unwrap_or_default()), count)
}

/// `os.totalmem()`.
pub fn total_memory() -> f64 {
    sysctl_number("hw.memsize").unwrap_or(0) as f64
}

/// The zone's long name for now, as `new Date().toString()` ends: "(Eastern Standard Time)".
pub fn zone_name() -> String {
    let zone = NSTimeZone::localTimeZone();
    let style = if zone.isDaylightSavingTime() { NSTimeZoneNameStyle::DaylightSaving } else { NSTimeZoneNameStyle::Standard };
    let locale = NSLocale::localeWithLocaleIdentifier(&NSString::from_str("en_US"));
    zone.localizedName_locale(style, Some(&locale)).map(|name| name.to_string()).unwrap_or_else(|| zone.name().to_string())
}

/// A screen as system.txt lists it.
fn display_like(screen: &NSScreen) -> DisplayLike {
    let frame = screen.frame();
    let description = screen.deviceDescription();
    let id = description
        .objectForKey(&NSString::from_str("NSScreenNumber"))
        .and_then(|number| number.downcast::<NSNumber>().ok())
        .map(|number| number.unsignedIntValue())
        .unwrap_or(0);
    // `maximumFramesPerSecond` is macOS 12's.
    // SAFETY: a selector check, then the method it names (no arguments, an NSInteger).
    let rate = unsafe {
        let responds: bool = msg_send![screen, respondsToSelector: sel!(maximumFramesPerSecond)];
        responds.then(|| {
            let rate: isize = msg_send![screen, maximumFramesPerSecond];
            rate
        })
    };
    DisplayLike {
        id: f64::from(id),
        width: frame.size.width,
        height: frame.size.height,
        scale_factor: screen.backingScaleFactor(),
        display_frequency: rate.filter(|r| *r > 0).map(|r| r as f64),
    }
}

/// Every display, and the main window's screen. Read on the main thread.
pub fn displays(_window: Option<isize>) -> Option<(Vec<DisplayLike>, Option<DisplayLike>)> {
    super::on_main(|mtm| {
        let all: Vec<DisplayLike> = NSScreen::screens(mtm).iter().map(|screen| display_like(&screen)).collect();
        let own = crate::window::app()
            .and_then(|(app, _)| crate::window::main_window(app))
            .and_then(|window| {
                let ns_window = super::ns_window(&window, mtm)?;
                ns_window.screen().map(|screen| display_like(&screen))
            });
        (all, own)
    })
}

/// The WebKit the page runs in, system.txt's web view version ("WebKit 621.1.15").
pub fn webkit_version() -> Option<String> {
    // SAFETY: NSBundle's class methods and an Info.plist value read as a string.
    unsafe {
        let class = objc2::class!(NSBundle);
        let bundle: Option<Retained<AnyObject>> = msg_send![class, bundleWithIdentifier: &*NSString::from_str("com.apple.WebKit")];
        let bundle = bundle?;
        let version: Option<Retained<AnyObject>> = msg_send![&*bundle, objectForInfoDictionaryKey: &*NSString::from_str("CFBundleVersion")];
        let version = version?.downcast::<NSString>().ok()?;
        Some(format!("WebKit {version}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cpu_and_memory_are_the_kernels() {
        let (model, count) = cpus();
        assert!(count > 0);
        assert!(!model.unwrap().is_empty());
        assert!(total_memory() > 1e9);
    }

    #[test]
    fn the_zone_has_the_long_english_name_new_york_has() {
        // The process's TZ is read once by Foundation; the test runs under mac.sh's TZ=America/New_York.
        if std::env::var("TZ").as_deref() == Ok("America/New_York") {
            let name = zone_name();
            assert!(name == "Eastern Standard Time" || name == "Eastern Daylight Time", "{name}");
        }
    }

    #[test]
    fn the_webkit_version_is_read() {
        assert!(webkit_version().unwrap().starts_with("WebKit "));
    }
}
